use serde_json::{Value, json};
use sqlx::PgPool;

use crate::engine_support::{brief, intake};
use crate::mcp_support::{Mcp, agent_key, call};

type Session = (Option<String>, i32, String, Option<String>, String);

async fn stored_session(mcp: &Mcp, session: &Value) -> Session {
    sqlx::query_as(
        "SELECT label, capacity, client_session, model, client_key FROM agent_sessions WHERE public_id = $1",
    )
    .bind(session.as_str().unwrap())
    .fetch_one(mcp.pool())
    .await
    .unwrap()
}

#[sqlx::test]
async fn connect_keeps_one_session_per_key_role_and_instance_and_refreshes_it(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let connect = async |fields: Value| mcp.ok("connect", fields).await;
    let key: i64 = sqlx::query_scalar("SELECT max(id) FROM agent_keys")
        .fetch_one(mcp.pool())
        .await
        .unwrap();

    let first = connect(
        json!({ "role": "builder", "clientSession": "session-aaaa", "label": "one", "model": "opus" }),
    )
    .await;
    let again = connect(
        json!({ "role": "builder", "clientSession": "session-bbbb", "label": "two", "capacity": 3 }),
    )
    .await;
    let reviewer = connect(json!({ "role": "reviewer", "clientSession": "session-aaaa" })).await;
    let second =
        connect(json!({ "role": "builder", "clientSession": "session-aaaa", "instance": "i2" }))
            .await;

    let session = first["session"].clone();
    assert_eq!(session.as_str().unwrap().len(), 36);
    assert_eq!(
        first,
        json!({ "session": session, "role": "builder", "capacity": 1 })
    );
    assert_eq!(
        again,
        json!({ "session": session, "role": "builder", "capacity": 3 })
    );
    assert_ne!(reviewer["session"], session);
    assert_ne!(second["session"], session);
    assert_ne!(second["session"], reviewer["session"]);
    assert_eq!(
        stored_session(&mcp, &session).await,
        (
            Some("two".to_owned()),
            3,
            "session-bbbb".to_owned(),
            Some("opus".to_owned()),
            format!("key-{key}:builder")
        )
    );
    assert_eq!(
        stored_session(&mcp, &second["session"]).await.4,
        format!("key-{key}:builder:i2")
    );
}

#[sqlx::test]
async fn connect_keeps_the_capacity_between_one_and_four_and_needs_the_client_session(
    pool: PgPool,
) {
    let mcp = Mcp::new(pool).await;

    for (asked, capacity) in [
        (json!(null), 1),
        (json!(0), 1),
        (json!(-3), 1),
        (json!(3), 3),
        (json!(9), 4),
    ] {
        let mut fields = json!({ "role": "builder", "clientSession": "session-aaaa" });
        if !asked.is_null() {
            fields["capacity"] = asked.clone();
        }
        assert_eq!(
            mcp.ok("connect", fields).await["capacity"],
            capacity,
            "{asked}"
        );
    }
    assert_eq!(
        mcp.refused("connect", json!({ "role": "builder" })).await,
        "Pass clientSession: run printenv CLAUDE_CODE_SESSION_ID in your shell and call connect again with its \
         value."
    );
}

#[sqlx::test]
async fn next_work_answers_idle_and_refuses_a_session_the_key_does_not_hold(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let session = mcp.session("builder", json!({})).await;
    let other = agent_key(mcp.app(), mcp.world().account, mcp.world().workspace).await;
    let polling = json!({ "session": session });

    assert_eq!(
        mcp.ok("next_work", polling.clone()).await,
        json!({ "status": "idle" })
    );
    assert_eq!(
        mcp.refused("next_work", json!({ "session": "nope" })).await,
        "Session nope is unknown or closed: call connect again."
    );
    assert_eq!(
        call(mcp.app(), &other, "next_work", polling.clone())
            .await
            .unwrap_err(),
        format!("Session {session} is unknown or closed: call connect again.")
    );

    mcp.rig.fresh().await;
    mcp.rig
        .set_product("UPDATE products SET executor = 'runner' WHERE id = $1")
        .await;
    assert_eq!(
        mcp.ok("next_work", polling).await,
        json!({ "status": "idle" }),
        "the runs of a runner Product are not for sessions"
    );
}

#[sqlx::test]
async fn next_work_hands_out_runs_up_to_the_capacity_of_the_session(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    for _ in 0..3 {
        mcp.rig.fresh().await;
    }
    let session = mcp.session("builder", json!({ "capacity": 2 })).await;
    let polling = json!({ "session": session });

    let (first, second) = (mcp.work(&session).await, mcp.work(&session).await);
    let full = mcp.ok("next_work", polling.clone()).await;
    let released = mcp.ok("release", first.lease()).await;
    let third = mcp.work(&session).await;

    assert_eq!(
        full,
        json!({ "status": "at_capacity", "holding": [first.run, second.run], "capacity": 2 })
    );
    assert_eq!(released, json!({ "status": "released" }));
    assert_eq!(
        mcp.ok("next_work", polling).await["holding"],
        json!([second.run, third.run])
    );
    let leased: (String, String) =
        sqlx::query_as("SELECT leased_by, client_session FROM stage_runs WHERE id = $1")
            .bind(second.run)
            .fetch_one(mcp.pool())
            .await
            .unwrap();
    assert_eq!(leased, (session, "test-session-1".to_owned()));
}

#[sqlx::test]
async fn next_work_gives_back_a_run_of_a_stage_no_module_works_in(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    sqlx::query("UPDATE stage_runs SET stage = 'ship'")
        .execute(mcp.pool())
        .await
        .unwrap();
    let session = mcp.session("builder", json!({})).await;

    let refused = mcp
        .refused("next_work", json!({ "session": session }))
        .await;

    assert_eq!(
        refused,
        "No module is registered for stage ship yet: nothing can be worked here."
    );
    assert_eq!(mcp.rig.run_statuses(id).await, ["released", "queued"]);
}

#[sqlx::test]
async fn a_heartbeat_extends_the_lease_and_notes_the_step_the_checks_and_the_model(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({ "model": "opus" })).await;
    let work = mcp.work(&session).await;
    let typed = json!({ "kind": "command", "text": "cargo test", "planStep": 2, "status": "failed", "files": ["a.rs"] });

    let bare = mcp.ok("heartbeat", work.lease()).await;
    mcp.ok("heartbeat", work.with(json!({ "step": "reading" })))
        .await;
    let noted = mcp
        .ok(
            "heartbeat",
            work.with(json!({ "step": typed, "criteria": [{ "id": "c1", "status": "met" }, { "id": "c2", "status": "open" }] })),
        )
        .await;

    let answer = json!({
        "leaseExpiresAt": "2026-11-19T10:30:00.000Z",
        "referenceData": { "newComments": [] },
    });
    assert_eq!((bare, noted), (answer.clone(), answer));
    let stored: (Value, Value, Option<String>) =
        sqlx::query_as("SELECT steps, criteria_checks, model FROM stage_runs WHERE id = $1")
            .bind(work.run)
            .fetch_one(mcp.pool())
            .await
            .unwrap();
    let at = "2026-11-19T10:00:00.000Z";
    assert_eq!(
        stored,
        (
            json!([
                { "at": at, "text": "reading" },
                { "at": at, "text": "cargo test", "kind": "command", "planStep": 2, "status": "failed", "files": ["a.rs"] },
            ]),
            json!({ "c1": "met", "c2": "open" }),
            Some("opus".to_owned()),
        )
    );
}

#[sqlx::test]
async fn submit_takes_a_result_that_fits_and_gives_one_turn_to_fix_one_that_does_not(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({})).await;
    let submit = async |work: &crate::mcp_support::Work, result: Value| {
        mcp.ok("submit", work.with(json!({ "result": result })))
            .await
    };

    let first = mcp.work(&session).await;
    assert_eq!(first.context["stage"], "intake");
    assert_eq!(
        submit(&first, intake()).await,
        json!({ "status": "accepted" })
    );
    assert_eq!(mcp.run_status(first.run).await, "submitted");

    let second = mcp.work(&session).await;
    assert_eq!(second.context["stage"], "brief");
    let retry = submit(&second, json!({ "goal": "" })).await;
    assert_eq!(retry["status"], "retry");
    assert!(!retry["problems"].as_array().unwrap().is_empty(), "{retry}");
    assert_eq!(mcp.run_status(second.run).await, "claimed");
    let failed = submit(&second, json!({ "goal": "" })).await;
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["problems"], retry["problems"]);
    assert_eq!(mcp.run_status(second.run).await, "failed");

    let third = mcp.work(&session).await;
    assert_eq!(
        submit(&third, brief(false)).await,
        json!({ "status": "accepted" })
    );
    assert_eq!(mcp.rig.view(id).await.stage, "build");
}

#[sqlx::test]
async fn release_queues_the_run_again_or_parks_the_ticket_on_a_need(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({})).await;

    let first = mcp.work(&session).await;
    mcp.ok("release", first.lease()).await;
    assert_eq!(mcp.rig.run_statuses(id).await, ["released", "queued"]);

    let second = mcp.work(&session).await;
    let need = json!({ "need": "the staging password" });
    assert_eq!(
        mcp.ok("release", second.with(need)).await,
        json!({ "status": "released" })
    );
    assert_eq!(mcp.rig.run_statuses(id).await, ["released", "released"]);
    let view = mcp.rig.view(id).await;
    assert_eq!(
        view.at(),
        ("intake", "owner", Some("question:parked".to_owned()))
    );
    assert_eq!(
        view.card.unwrap().shown.text.as_deref(),
        Some("the staging password")
    );
    assert_eq!(
        mcp.ok("next_work", json!({ "session": session })).await,
        json!({ "status": "idle" })
    );
}
