use serde_json::json;
use sqlx::PgPool;

use crate::common::{account, membership, workspace};
use crate::mcp_support::{Mcp, call, personal_key};

#[sqlx::test]
async fn a_question_ends_the_run_and_the_answer_of_the_owner_reaches_the_next_run(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({})).await;
    let work = mcp.work(&session).await;
    let ask = async |options: [&str; 2]| {
        let question = json!({ "question": "Which API?", "options": options });
        call(mcp.app(), &mcp.agent, "ask", work.with(question)).await
    };

    assert_eq!(
        ask(["Back to Brief", "v2"]).await.unwrap_err(),
        "Option \"Back to Brief\" promises a move an answer cannot make: Back to Brief is already on the card. \
         Write options as answers for your next run."
    );
    let suggested = json!({
        "question": "Which API?", "options": ["v1", "v2"], "suggestion": { "choice": "back-to-brief" },
    });
    assert_eq!(
        mcp.refused("ask", work.with(suggested)).await,
        "back-to-brief is not possible at this stage: suggest another action or ask in plain options."
    );
    assert_eq!(mcp.run_status(work.run).await, "claimed");

    assert_eq!(
        ask(["v1", "v2"]).await.unwrap(),
        json!({ "status": "asked" })
    );
    let view = mcp.rig.view(id).await;
    assert_eq!(
        view.at(),
        ("intake", "owner", Some("question:agent".to_owned()))
    );
    assert_eq!(view.options(), ["v1", "v2"]);
    assert_eq!(view.card.unwrap().shown.text.as_deref(), Some("Which API?"));
    assert_eq!(mcp.run_status(work.run).await, "released");

    let seq = mcp.rig.seq(id).await;
    let decide = async |choice: &str, seq: u32| {
        let decision =
            json!({ "record": id, "ask": "question:agent", "choice": choice, "seq": seq });
        mcp.decide(decision).await
    };
    assert_eq!(
        decide("v3", seq).await.unwrap_err(),
        "v3 is not an option of question:agent: pick one of its options."
    );
    assert_eq!(
        decide("v2", seq + 1).await.unwrap_err(),
        "The ticket is not asking question:agent (question:agent): reload and decide again."
    );
    assert_eq!(
        decide("v2", seq).await.unwrap(),
        json!({ "status": "decided" })
    );
    assert_eq!(
        mcp.work(&session).await.context["note"],
        "Question: Which API?\nAnswer: v2"
    );
}

#[sqlx::test]
async fn decide_is_refused_for_a_person_who_does_not_work_in_the_workspace_of_the_record(
    pool: PgPool,
) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let question = json!({ "question": "Which API?", "options": ["v1", "v2"] });
    mcp.ok("ask", mcp.claimed().await.with(question)).await;
    let beta = workspace(mcp.pool(), "beta").await;
    let stranger = account(mcp.pool(), "bo@example.com", "bauherr").await;
    membership(mcp.pool(), stranger, beta, "workspace").await;
    let key = personal_key(mcp.app(), stranger).await;
    let seq = mcp.rig.seq(id).await;
    let decision = json!({ "record": id, "ask": "question:agent", "choice": "v1", "seq": seq });

    let refused = call(mcp.app(), &key, "decide", decision.clone()).await;

    assert_eq!(
        refused.unwrap_err(),
        format!("Person {stranger} may not decide on record {id}: ask a Bauherr of it.")
    );
    assert_eq!(mcp.rig.seq(id).await, seq);
    assert_eq!(
        mcp.decide(json!({ "record": 999, "ask": "x", "choice": "y", "seq": 0 }))
            .await
            .unwrap_err(),
        "Record 999 does not exist: check the id."
    );
}
