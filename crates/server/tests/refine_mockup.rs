#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod refine_support;
mod writer_support;

use bauherr_core::refine::PinInput;
use bauherr_server::refine::{
    HtmlMockup, RefineOutcome, add_mockup_version, latest_html_mockup, pin_comment, writes_mockups,
};
use refine_support::{Bed, PAGE, reply};
use serde_json::json;
use sqlx::PgPool;

async fn attach(bed: &Bed, id: i64, token: &str) -> HtmlMockup {
    let run: i64 = sqlx::query_scalar(
        "SELECT id FROM stage_runs WHERE record_id = $1 AND stage = 'brief' ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(bed.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
           byte_size, content, token_hash, lease_hash, expires_at)
         VALUES ($1, $2, $3, 'brief', 'mockup', 'Export page', 'text/html', 10, $4, $5, 'seed', now())",
    )
    .bind(bed.workspace())
    .bind(id)
    .bind(run)
    .bind(PAGE.as_bytes())
    .bind(token)
    .execute(bed.pool())
    .await
    .unwrap();
    latest_html_mockup(bed.pool(), id).await.unwrap().unwrap()
}

fn pin(id: i64, attachment: i64, text: &str) -> PinInput {
    PinInput {
        record_id: id,
        attachment,
        x: 40.0,
        y: 60.0,
        text: text.to_owned(),
    }
}

async fn connect(bed: &Bed, slug: &str, writes: Option<&str>) {
    let config = writes.map_or_else(|| json!({}), |value| json!({ "writesMockups": value }));
    sqlx::query(
        "INSERT INTO connections (workspace_id, name, kind, provider, slug, config)
         VALUES ($1, $2, 'llm-provider', 'anthropic', $2, $3)",
    )
    .bind(bed.workspace())
    .bind(slug)
    .bind(config)
    .execute(bed.pool())
    .await
    .unwrap();
}

#[sqlx::test]
async fn a_pin_is_numbered_and_the_model_may_bring_a_new_version_of_the_page(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let latest = attach(&bed, id, "seed-1").await;
    assert_eq!(latest.html, PAGE);

    let from = pin_comment(
        bed.pool(),
        &bed.owner(),
        &pin(id, latest.id, "Which address?"),
    )
    .await
    .unwrap();
    assert_eq!(from.pin.as_ref().map(|pin| pin.n), Some(1));
    let page = PAGE.replace("Export", "Export, mails to you@example.com");
    let patch = json!({ "status": "done", "patch": { "mockup": page } });
    bed.llm().answer(reply(&patch));
    let outcome = bed.turn(id, from).await;
    assert!(
        matches!(outcome, RefineOutcome::Refined { .. }),
        "{outcome:?}"
    );

    let next = latest_html_mockup(bed.pool(), id).await.unwrap().unwrap();
    assert!(next.id > latest.id);
    assert!(next.html.contains("you@example.com"));
    assert_eq!(
        (next.run_id, next.caption.as_str()),
        (latest.run_id, "Export page")
    );
    let view = bed.view(id).await;
    assert_eq!(view.pins.len(), 1);
    assert_eq!(
        (
            view.pins[0].n,
            view.pins[0].attachment,
            view.pins[0].text.as_str()
        ),
        (1, latest.id, "Which address?")
    );
    assert_eq!(view.turns[0].refs[0], "pin1");
    assert_eq!(view.changes, ["Changed: Mockup"]);

    let second = pin_comment(bed.pool(), &bed.owner(), &pin(id, next.id, "And here?"))
        .await
        .unwrap();
    assert_eq!(second.pin.as_ref().map(|pin| pin.n), Some(2));
}

#[sqlx::test]
async fn new_html_is_ignored_when_the_connection_does_not_write_mockups(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    connect(&bed, "anthropic", Some("0")).await;
    let latest = attach(&bed, id, "seed-1").await;
    let from = pin_comment(bed.pool(), &bed.owner(), &pin(id, latest.id, "Bigger?"))
        .await
        .unwrap();
    bed.llm().answer(reply(
        &json!({ "status": "done", "patch": { "mockup": PAGE } }),
    ));
    bed.turn(id, from).await;
    assert_eq!(
        latest_html_mockup(bed.pool(), id)
            .await
            .unwrap()
            .unwrap()
            .id,
        latest.id
    );
    assert!(
        bed.llm().calls()[0]
            .system
            .contains("Visual mockups are off")
    );
}

#[sqlx::test]
async fn a_comment_on_a_version_that_is_not_the_latest_is_refused(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let latest = attach(&bed, id, "seed-1").await;
    let newer = PAGE.replace("Export", "Export 2");
    add_mockup_version(bed.pool(), id, &latest, &newer)
        .await
        .unwrap();
    let error = pin_comment(bed.pool(), &bed.owner(), &pin(id, latest.id, "Old"))
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "That mockup has a newer version: reload the page and comment on it."
    );
}

#[sqlx::test]
async fn a_ticket_without_a_mockup_has_no_latest_page(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    assert_eq!(latest_html_mockup(bed.pool(), id).await.unwrap(), None);
    let error = pin_comment(bed.pool(), &bed.owner(), &pin(id, 1, "Hm"))
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("That mockup has a newer version")
    );
}

#[sqlx::test]
async fn the_mockup_setting_is_read_from_the_connection_the_standard_model_names(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let mut conn = bed.pool().acquire().await.unwrap();
    assert!(writes_mockups(&mut conn, bed.workspace()).await.unwrap());

    connect(&bed, "first", Some("0")).await;
    connect(&bed, "second", Some("1")).await;
    assert!(
        !writes_mockups(&mut conn, bed.workspace()).await.unwrap(),
        "the first one"
    );

    let set = |model: &'static str| {
        sqlx::query("UPDATE workspaces SET model_by_tier = jsonb_set(model_by_tier, '{standard}', to_jsonb($2::text)) WHERE id = $1")
            .bind(bed.workspace())
            .bind(model)
            .execute(bed.pool())
    };
    set("second/claude-sonnet-5-5").await.unwrap();
    assert!(
        writes_mockups(&mut conn, bed.workspace()).await.unwrap(),
        "the named one"
    );
    set("first/claude-sonnet-5-5").await.unwrap();
    assert!(!writes_mockups(&mut conn, bed.workspace()).await.unwrap());
    set("gone/claude-sonnet-5-5").await.unwrap();
    assert!(
        !writes_mockups(&mut conn, bed.workspace()).await.unwrap(),
        "falls back to the first"
    );
}
