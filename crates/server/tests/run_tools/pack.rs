use bauherr_server::runs::tools::Deps;
use bauherr_server::runs::tools::pack::context_pack;
use bauherr_server::store::runs::{Run, read_run};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::{NewRecord, record};
use crate::engine_support::intake;
use crate::mcp_support::{Mcp, post, rpc};

/// The pack of the run as it stands now, without handing its comments over.
async fn repacked(mcp: &Mcp, run: &Run) -> Value {
    let deps = Deps {
        state: &mcp.app().state,
        engine: &mcp.rig.engine,
    };
    serde_json::to_value(context_pack(&deps, run, false).await.unwrap()).unwrap()
}

async fn run_of(mcp: &Mcp, run: i64) -> Run {
    read_run(mcp.pool(), run).await.unwrap()
}

/// Intake accepted through the engine: the Brief run is queued.
async fn briefing(mcp: &Mcp) -> i64 {
    let id = mcp.rig.fresh().await;
    mcp.rig
        .accepted(id, bauherr_core::lifecycle::Role::Builder, &intake())
        .await;
    id
}

#[sqlx::test]
async fn the_pack_of_an_intake_run_names_the_issue_and_the_schema_of_its_result(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({})).await;

    let params = json!({ "name": "next_work", "arguments": { "session": session } });
    let reply = mcp
        .app()
        .send(post(&mcp.agent, rpc("tools/call", &params)))
        .await;

    let text = reply.json()["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut rest = text.as_str();
    for key in [
        "status",
        "runId",
        "leaseToken",
        "context",
        "runId",
        "stage",
        "role",
        "model",
        "record",
        "resultSchema",
        "note",
        "commentFiles",
        "newComments",
        "skill",
        "facts",
        "source",
        "agentsFile",
        "memory",
        "similar",
    ] {
        let at = rest
            .find(&format!("\"{key}\":"))
            .unwrap_or_else(|| panic!("{key} is out of order"));
        rest = &rest[at + key.len()..];
    }
    let next: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(next["leaseToken"].as_str().unwrap().len(), 64);
    insta::assert_snapshot!(serde_json::to_string_pretty(&next["context"]).unwrap());
}

#[sqlx::test]
async fn a_brief_run_gets_three_similar_tickets_chosen_once_and_shown_as_they_stand(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let bench = &mcp.rig.bench;
    bench
        .issues(&[
            "the list is empty on mobile",
            "an empty list after login",
            "list empty in the export",
            "empty list for guests",
            "the logo is blurry",
        ])
        .await;
    bench.sync().await;
    let seeded = async |number: i32, waiting_on: &'static str, events: &[(&str, &str, Value)]| {
        let new = NewRecord {
            number,
            stage: "done",
            waiting_on,
            data: json!({ "goal": format!("goal {number}") }),
            events,
        };
        record(mcp.pool(), &mcp.world(), mcp.app().state.clock.now(), new).await;
    };
    seeded(
        2,
        "nobody",
        &[("ticket.closed", "owner", json!({ "reason": "duplicate" }))],
    )
    .await;
    seeded(3, "agents", &[]).await;
    let intake_id = mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({})).await;
    let first = mcp.work(&session).await;
    assert_eq!(
        first.context["similar"],
        json!([]),
        "only a Brief run gets them"
    );
    mcp.ok("submit", first.with(json!({ "result": intake() })))
        .await;

    let work = mcp.work(&session).await;

    let similar = |number: i64, title: &str, record: Value| {
        json!({
            "number": number, "title": title, "state": "open", "record": record,
            "url": "",
        })
    };
    let chosen = json!([
        similar(4, "empty list for guests", json!(null)),
        similar(
            3,
            "list empty in the export",
            json!({ "goal": "goal 3", "outcome": "open", "reason": null })
        ),
        similar(
            2,
            "an empty list after login",
            json!({ "goal": "goal 2", "outcome": "closed", "reason": "duplicate" }),
        ),
    ]);
    assert_eq!(work.context["stage"], "brief");
    assert_eq!(work.context["similar"], chosen);

    seeded(4, "nobody", &[("result.accepted", "owner", json!({}))]).await;
    bench.issues(&["list is empty again"]).await;
    bench.sync().await;
    let later = repacked(&mcp, &run_of(&mcp, work.run).await).await;

    let mut shown = chosen;
    shown[0]["record"] = json!({ "goal": "goal 4", "outcome": "accepted", "reason": null });
    assert_eq!(later["similar"], shown);
    assert_eq!(mcp.rig.view(intake_id).await.stage, "brief");
}

#[sqlx::test]
async fn the_agents_file_and_the_memory_of_a_run_are_chosen_when_it_is_first_packed(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let rules = async |text: &'static str, cut: bool| {
        sqlx::query("UPDATE ticket_sources SET agents_file = $1, agents_file_cut = $2")
            .bind(text)
            .bind(cut)
            .execute(mcp.pool())
            .await
            .unwrap();
    };
    let document = async |scope: &'static str, body: &'static str| {
        sqlx::query(
            "INSERT INTO memory_document_versions (workspace_id, product_id, scope, body, author, reason)
             SELECT CASE WHEN $1 = 'factory' THEN NULL ELSE $3::bigint END,
               CASE WHEN $1 = 'product' THEN $4::bigint END, $1, $2, 'jo', 'edited'",
        )
        .bind(scope)
        .bind(body)
        .bind(mcp.world().workspace)
        .bind(mcp.world().product)
        .execute(mcp.pool())
        .await
        .unwrap();
    };
    let session = mcp.session("builder", json!({ "capacity": 2 })).await;

    briefing(&mcp).await;
    let bare = mcp.work(&session).await;
    rules("Use pnpm.", true).await;
    document(
        "factory",
        "## All stages\nBe kind.\n\n## Brief\nAsk early.\n\n## Build\nTest first.",
    )
    .await;
    document("product", "## Build\nUse the staging database.").await;
    document("workspace", "## Brief\nWrite German.").await;
    briefing(&mcp).await;
    let queued: i64 = sqlx::query_scalar("SELECT id FROM stage_runs WHERE status = 'queued'")
        .fetch_one(mcp.pool())
        .await
        .unwrap();
    let unpacked = run_of(&mcp, queued).await;
    let full = mcp.work(&session).await;
    rules("Use bun.", false).await;
    document("workspace", "## Brief\nWrite English.").await;

    assert_eq!(
        (&bare.context["agentsFile"], &bare.context["memory"]),
        (&json!(null), &json!([]))
    );
    let frozen = repacked(&mcp, &run_of(&mcp, bare.run).await).await;
    assert_eq!(
        (&frozen["agentsFile"], &frozen["memory"]),
        (&json!(null), &json!([]))
    );
    assert_eq!(
        full.context["agentsFile"],
        json!({ "text": "Use pnpm.", "cut": true })
    );
    let memory = json!([
        { "scope": "factory", "text": "Be kind.\n\nAsk early." },
        { "scope": "workspace", "text": "Write German." },
    ]);
    assert_eq!(full.context["memory"], memory);
    assert_eq!((unpacked.id, &unpacked.context), (full.run, &None));
    let second = repacked(&mcp, &unpacked).await;
    assert_eq!(
        second["memory"], memory,
        "a second first read answers what the first stored"
    );
    let later = repacked(&mcp, &run_of(&mcp, full.run).await).await;
    assert_eq!(later["memory"], memory, "the memory is frozen");
    assert_eq!(
        later["agentsFile"],
        json!({ "text": "Use bun.", "cut": false }),
        "the file is read anew when the run was given one"
    );
}

#[sqlx::test]
async fn a_reviewer_does_not_read_the_handoff_of_the_builder(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let (id, _) = mcp.rig.to_verify().await;
    let handoff = "Open the list page and check the rows.";
    let stored: Value = sqlx::query_scalar("SELECT data FROM records WHERE id = $1")
        .bind(id)
        .fetch_one(mcp.pool())
        .await
        .unwrap();
    assert!(stored.to_string().contains(handoff));

    let session = mcp.session("reviewer", json!({})).await;
    let work = mcp.work(&session).await;

    assert_eq!(
        (&work.context["stage"], &work.context["role"]),
        (&json!("verify"), &json!("reviewer"))
    );
    assert!(!work.context.to_string().contains(handoff));
    assert_eq!(work.context["record"]["goal"], stored["goal"]);
}

#[sqlx::test]
async fn the_skill_and_the_model_tier_come_from_the_pack_directory(pool: PgPool) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("skills")).unwrap();
    std::fs::write(
        dir.path().join("skills/intake.md"),
        "Decide whether this is work.",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("pack.yaml"),
        "roles:\n  builder: {tier: strong}\n",
    )
    .unwrap();
    let mcp = Mcp::with_flags(pool, &["--pack-dir", dir.path().to_str().unwrap()]).await;
    mcp.rig.fresh().await;

    let work = mcp.claimed().await;

    assert_eq!(work.context["skill"], "Decide whether this is work.");
    assert_eq!(work.context["model"], json!({ "tier": "strong" }));
}
