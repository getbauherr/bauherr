use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::{account, workspace};
use crate::mcp_support::{Mcp, agent_key, call};

fn lease_tools() -> [(&'static str, Value); 7] {
    [
        ("heartbeat", json!({})),
        ("search", json!({ "query": "list" })),
        (
            "attach_proof",
            json!({ "kind": "output", "criterion": "c1", "sha": "abc", "body": "ok" }),
        ),
        ("fetch_file", json!({ "fileId": 1 })),
        (
            "ask",
            json!({ "question": "Which?", "options": ["a", "b"] }),
        ),
        ("submit", json!({ "result": {} })),
        ("release", json!({})),
    ]
}

#[sqlx::test]
async fn a_run_of_another_workspace_does_not_exist_for_a_key(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    mcp.rig.fresh().await;
    let work = mcp.claimed().await;
    let beta = workspace(mcp.pool(), "beta").await;
    let admin = account(mcp.pool(), "beta@example.com", "admin").await;
    let stranger = agent_key(mcp.app(), admin, beta).await;

    for (tool, more) in lease_tools() {
        for run in [work.run, 999] {
            let mut fields = work.with(more.clone());
            fields["runId"] = json!(run);
            let refused = call(mcp.app(), &stranger, tool, fields).await;
            assert_eq!(
                refused.unwrap_err(),
                format!("Run {run} does not exist: check the id."),
                "{tool}"
            );
        }
    }
    assert_eq!(mcp.run_status(work.run).await, "claimed");
}

#[sqlx::test]
async fn a_lease_token_opens_only_its_own_run(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({ "capacity": 2 })).await;
    let (work, other) = (mcp.work(&session).await, mcp.work(&session).await);

    for (tool, more) in lease_tools() {
        let mut fields = work.with(more);
        fields["leaseToken"] = json!(other.token);
        assert_eq!(
            mcp.refused(tool, fields).await,
            format!(
                "The lease token does not belong to run {}: use the token next_work returned.",
                work.run
            ),
            "{tool}"
        );
    }
    assert_eq!(mcp.run_status(work.run).await, "claimed");
    assert_eq!(mcp.rig.view(id).await.types.last(), Some(&"run.started"));
}
