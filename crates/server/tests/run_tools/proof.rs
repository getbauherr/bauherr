use serde_json::{Value, json};
use sqlx::PgPool;

use crate::mcp_support::{Mcp, Work};

/// A build run of a record with the criteria c1 to c3.
async fn building(pool: PgPool) -> (Mcp, i64, Work) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.to_brief(false).await;
    let work = mcp.claimed().await;
    assert_eq!(work.context["stage"], "build");
    (mcp, id, work)
}

fn picture(kind: &str, caption: &str, more: Value) -> Value {
    let mut fields =
        json!({ "kind": kind, "upload": { "contentType": "image/png", "caption": caption } });
    if let (Some(fields), Value::Object(more)) = (fields.as_object_mut(), more) {
        fields.extend(more);
    }
    fields
}

async fn mockups(mcp: &Mcp, captions: &[&str]) {
    for caption in captions {
        sqlx::query(
            "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
               byte_size, content, token_hash, lease_hash, expires_at)
             SELECT workspace_id, record_id, id, 'brief', 'mockup', $1, 'image/png', 1, '\\x00', $1, 'l', now()
             FROM stage_runs WHERE stage = 'brief' AND status = 'submitted'",
        )
        .bind(caption)
        .execute(mcp.pool())
        .await
        .unwrap();
    }
}

type Proof = (
    i64,
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
);

type Stored = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i32>,
);

async fn attachments(mcp: &Mcp, run: i64) -> Vec<Stored> {
    sqlx::query_as(
        "SELECT kind, caption, content_type, criterion, proof_sha, screen, width FROM attachments
         WHERE run_id = $1 ORDER BY id",
    )
    .bind(run)
    .fetch_all(mcp.pool())
    .await
    .unwrap()
}

#[sqlx::test]
async fn a_proof_in_words_or_a_link_is_stored_for_a_criterion_of_the_record(pool: PgPool) {
    let (mcp, id, work) = building(pool).await;
    let proof = |fields: Value| work.with(fields);

    let output =
        json!({ "criterion": "c1", "kind": "output", "sha": "abc123", "body": "3 passed" });
    let link = json!({ "criterion": "c2", "kind": "link", "sha": "abc123", "url": "  https://ci.example/run/1 " });
    let first = mcp.ok("attach_proof", proof(output)).await;
    let second = mcp.ok("attach_proof", proof(link)).await;

    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM proofs ORDER BY id")
        .fetch_all(mcp.pool())
        .await
        .unwrap();
    assert_eq!(
        (first, second),
        (json!({ "proofId": ids[0] }), json!({ "proofId": ids[1] }))
    );
    let stored: Vec<Proof> =
        sqlx::query_as(
            "SELECT workspace_id, record_id, criterion, kind, source, sha, body, url FROM proofs ORDER BY id",
        )
        .fetch_all(mcp.pool())
        .await
        .unwrap();
    let ws = mcp.world().workspace;
    let row = |criterion: &str, kind: &str, body: Option<&str>, url: Option<&str>| {
        (
            ws,
            id,
            criterion.to_owned(),
            kind.to_owned(),
            "session".to_owned(),
            "abc123".to_owned(),
            body.map(str::to_owned),
            url.map(str::to_owned),
        )
    };
    assert_eq!(
        stored,
        [
            row("c1", "output", Some("3 passed"), None),
            row("c2", "link", None, Some("https://ci.example/run/1")),
        ]
    );

    for (fields, sentence) in [
        (
            json!({ "kind": "output", "sha": "abc123", "body": "ok" }),
            "Give the criterion and the sha of the proof.".to_owned(),
        ),
        (
            json!({ "kind": "output", "criterion": "c1", "body": "ok" }),
            "Give the criterion and the sha of the proof.".to_owned(),
        ),
        (
            json!({ "kind": "output", "criterion": "c9", "sha": "abc123", "body": "ok" }),
            format!("Record {id} has no criterion c9: use an id from the record."),
        ),
        (
            picture(
                "screenshot",
                "The page",
                json!({ "criterion": "c9", "sha": "abc123" }),
            ),
            format!("Record {id} has no criterion c9: use an id from the record."),
        ),
    ] {
        assert_eq!(
            mcp.refused("attach_proof", proof(fields.clone())).await,
            sentence,
            "{fields}"
        );
    }
    assert_eq!(ids.len(), 2);
}

#[sqlx::test]
async fn a_picture_gets_an_address_to_send_it_to(pool: PgPool) {
    let (mcp, _, work) = building(pool).await;
    let before = |screen: &str| {
        let fields = json!({ "sha": "abc123", "screen": screen, "width": 1280 });
        work.with(picture("before", "List before", fields))
    };

    let screenshot = picture(
        "screenshot",
        "The page",
        json!({ "criterion": "c3", "sha": "abc123" }),
    );
    let address = mcp.ok("attach_proof", work.with(screenshot)).await;
    let page =
        json!({ "kind": "mockup", "upload": { "contentType": "text/html", "caption": "List" } });
    mcp.ok("attach_proof", work.with(page)).await;
    assert_eq!(
        mcp.refused("attach_proof", before("List")).await,
        "The Brief has no mockup screen \"List\": the Brief has no mockup screens."
    );
    mockups(&mcp, &["List (desktop)", "Detail"]).await;
    assert_eq!(
        mcp.refused("attach_proof", before("Nope")).await,
        "The Brief has no mockup screen \"Nope\": use one of: List, Detail."
    );
    mcp.ok("attach_proof", before("List")).await;
    let after = json!({ "sha": "abc123", "screen": "Detail", "width": 390 });
    mcp.ok(
        "attach_proof",
        work.with(picture("after", "Detail after", after)),
    )
    .await;

    let url = address["uploadUrl"].as_str().unwrap();
    let token = url
        .strip_prefix("http://localhost:3000/api/attachments/upload/")
        .unwrap();
    assert!(
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
        "{url}"
    );
    assert_eq!(
        address,
        json!({ "uploadUrl": url, "expiresAt": "2026-11-19T10:10:00.000Z" })
    );
    let row =
        |kind: &str, caption: &str, kind_of: &str, criterion: Option<&str>, sha: Option<&str>| {
            (
                kind.to_owned(),
                caption.to_owned(),
                kind_of.to_owned(),
                criterion.map(str::to_owned),
                sha.map(str::to_owned),
            )
        };
    let stored = attachments(&mcp, work.run).await;
    let plain: Vec<_> = stored
        .iter()
        .map(|(kind, caption, content_type, criterion, sha, _, _)| {
            (
                kind.clone(),
                caption.clone(),
                content_type.clone(),
                criterion.clone(),
                sha.clone(),
            )
        })
        .collect();
    assert_eq!(
        plain,
        [
            row(
                "screenshot",
                "The page",
                "image/png",
                Some("c3"),
                Some("abc123")
            ),
            row("mockup", "List", "text/html", None, None),
            row("before", "List before", "image/png", None, Some("abc123")),
            row("after", "Detail after", "image/png", None, Some("abc123")),
        ]
    );
    let placed: Vec<_> = stored.iter().map(|row| (row.5.as_deref(), row.6)).collect();
    assert_eq!(
        placed,
        [
            (None, None),
            (None, None),
            (Some("List"), Some(1280)),
            (Some("Detail"), Some(390))
        ]
    );
}

#[sqlx::test]
async fn a_run_takes_twelve_pictures_and_a_record_thirty(pool: PgPool) {
    let (mcp, _, work) = building(pool).await;
    let mockup = || work.with(picture("mockup", "List", json!({})));

    for _ in 0..12 {
        mcp.ok("attach_proof", mockup()).await;
    }
    assert_eq!(
        mcp.refused("attach_proof", mockup()).await,
        "This run already has 12 images: attach no more."
    );

    sqlx::query("DELETE FROM attachments")
        .execute(mcp.pool())
        .await
        .unwrap();
    let captions: Vec<String> = (0..30).map(|n| format!("m{n}")).collect();
    mockups(
        &mcp,
        &captions.iter().map(String::as_str).collect::<Vec<_>>(),
    )
    .await;
    assert_eq!(
        mcp.refused("attach_proof", mockup()).await,
        "This record already has 30 images: attach no more."
    );
    assert_eq!(attachments(&mcp, work.run).await, []);
}
