#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod runner_server_support;
mod writer_support;

use std::sync::Arc;

use bauherr_runner::{Checkout, Server, Work};
use bauherr_server::runs::runner::RunnerServer;
use bauherr_server::store::runs::RunStatus;
use chrono::TimeDelta;
use common::{NOW, REPO, at};
use engine_support::{REVIEWER, VERIFIER, review, verify};
use runner_server_support::{Desk, GATEWAY_KEY, GIT_TOKEN};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn set_rank(desk: &Desk, record: i64, rank: f64) {
    sqlx::query("UPDATE records SET rank = $2 WHERE id = $1")
        .bind(record)
        .bind(rank)
        .execute(desk.pool())
        .await
        .unwrap();
}

async fn set_executor(desk: &Desk, executor: &str) {
    sqlx::query("UPDATE products SET executor = $2 WHERE id = $1")
        .bind(desk.rig.bench.world.product)
        .bind(executor)
        .execute(desk.pool())
        .await
        .unwrap();
}

fn checkout(branch: &str, from: Option<&str>, push: Option<&str>) -> Checkout {
    Checkout {
        remote: format!("https://github.com/{REPO}.git"),
        user: "x-access-token".to_owned(),
        default_branch: "main".to_owned(),
        branch: branch.to_owned(),
        from: from.map(str::to_owned),
        push: push.map(str::to_owned),
    }
}

#[sqlx::test]
async fn the_runner_gets_the_runs_of_its_products_lowest_rank_first(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let first = desk.rig.fresh().await;
    let second = desk.rig.fresh().await;
    set_rank(&desk, first, 2.0).await;
    set_rank(&desk, second, 1.0).await;

    set_executor(&desk, "session").await;
    assert!(
        desk.server.claim().await.unwrap().is_none(),
        "a Product worked by sessions is left alone"
    );
    assert_eq!(desk.last_run(first).await.status, RunStatus::Queued);

    set_executor(&desk, "runner").await;
    let work = desk.claim().await;
    assert_eq!(work.record_id, second);
    let run = desk.run(&work.lease).await;
    assert_eq!(
        (run.status, run.leased_by.as_deref()),
        (RunStatus::Claimed, Some("runner-builder"))
    );
    assert_eq!(run.lease_expires_at, Some(at(NOW) + TimeDelta::minutes(30)));
    assert_eq!(desk.claim().await.record_id, first);
    assert!(desk.server.claim().await.unwrap().is_none());
}

#[sqlx::test]
async fn an_intake_run_reads_only_and_gets_the_pack_as_files(pool: PgPool) {
    let desk = Desk::new(pool).await;
    *desk.tools.skill.lock().unwrap() = Some("Sort the ticket.".to_owned());
    desk.rig.fresh().await;
    let work = desk.claim().await;
    let run = work.lease.run_id;
    assert_eq!(
        (work.stage.as_str(), work.role.as_str(), work.read_only),
        ("intake", "builder", true)
    );
    assert_eq!(
        (work.model.as_str(), work.gateway_key.as_str()),
        ("ws-alpha/std", GATEWAY_KEY)
    );
    assert_eq!(
        work.checkout,
        checkout(&format!("bauherr/intake-{run}"), None, None)
    );
    assert_eq!(work.criteria, Vec::<String>::new());
    let names: Vec<&str> = work.files.keys().map(String::as_str).collect();
    assert_eq!(names, ["SKILL.md", "context.json", "result.schema.json"]);
    assert_eq!(work.files["SKILL.md"], "Sort the ticket.");
    let context = &work.files["context.json"];
    assert!(context.ends_with("}\n") && context.contains("\n  \"runId\""));
    assert_eq!(
        serde_json::from_str::<Value>(context).unwrap(),
        json!({ "runId": run, "stage": "intake", "newComments": [] }),
        "the skill and the result schema have their own files"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&work.files["result.schema.json"]).unwrap(),
        json!({ "type": "object", "properties": { "summary": {} }, "required": ["summary"] }),
        "the fields the Runner fills in are not asked of the agent"
    );
}

#[sqlx::test]
async fn a_pack_without_a_skill_says_so_in_the_skill_file(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    assert_eq!(
        desk.claim().await.files["SKILL.md"],
        "No skill text is installed for this stage: do what the record and the result schema ask for."
    );
}

async fn work_at_verify(desk: &Desk) -> (i64, engine_support::Pull, Work) {
    let (id, pull) = desk.rig.to_verify().await;
    (id, pull, desk.claim().await)
}

#[sqlx::test]
async fn a_build_pushes_a_new_branch_named_after_the_issue_and_the_run(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.to_brief(false).await;
    let work = desk.claim().await;
    let run = work.lease.run_id;
    assert_eq!(
        (work.stage.as_str(), work.role.as_str(), work.read_only),
        ("build", "builder", false)
    );
    assert_eq!(
        work.checkout,
        checkout(
            &format!("bauherr/1-{run}"),
            None,
            Some("Show the rows in the list (#1)")
        )
    );
    assert_eq!(work.criteria, ["c1", "c2", "c3"]);
}

#[sqlx::test]
async fn review_and_verify_start_from_the_pull_request_and_push_nothing(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let (id, pull, work) = work_at_verify(&desk).await;
    let run = work.lease.run_id;
    assert_eq!(
        (work.stage.as_str(), work.role.as_str()),
        ("verify", "reviewer")
    );
    assert_eq!(work.model, "ws-alpha/big");
    assert_eq!(
        work.checkout,
        checkout(&format!("bauherr/verify-{run}"), Some("fix"), None)
    );
    desk.server.release(&work.lease).await.unwrap();
    desk.rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    let work = desk.claim().await;
    assert_eq!(
        (work.stage.as_str(), work.role.as_str()),
        ("verify", "verifier")
    );
    assert_eq!(work.checkout.from.as_deref(), Some("fix"));
}

#[sqlx::test]
async fn a_build_that_was_sent_back_starts_from_its_pull_request_and_pushes_there(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let (id, pull) = desk.rig.to_verify().await;
    desk.rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    let proofs = desk.rig.proofs(id).await;
    desk.rig
        .accepted(id, VERIFIER, &verify(&pull, "p1", &proofs, false))
        .await;
    let work = desk.claim().await;
    let run = work.lease.run_id;
    assert_eq!(work.stage, "build");
    assert_eq!(
        work.checkout,
        checkout(
            &format!("bauherr/1-{run}"),
            Some("fix"),
            Some("Show the rows in the list (#1)")
        )
    );
}

async fn on_gitlab(desk: &Desk) {
    sqlx::query("UPDATE connections SET kind = 'gitlab', config = $2 WHERE id = $1")
        .bind(desk.rig.bench.world.connection)
        .bind(json!({ "baseUrl": "https://gitlab.example.com/git/" }))
        .execute(desk.pool())
        .await
        .unwrap();
}

fn address(work: &Work) -> (&str, &str) {
    (work.checkout.remote.as_str(), work.checkout.user.as_str())
}

#[sqlx::test]
async fn a_gitlab_repository_is_cloned_from_the_address_of_its_connection_as_oauth2(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    on_gitlab(&desk).await;
    let work = desk.claim().await;
    assert_eq!(
        address(&work),
        ("https://gitlab.example.com/git/acme/app.git", "oauth2")
    );
    assert_eq!(
        desk.server.git_token(&work.lease).await.as_deref(),
        Ok(GIT_TOKEN)
    );
}

#[sqlx::test]
async fn the_git_base_url_of_the_config_replaces_the_address_of_the_forge(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    on_gitlab(&desk).await;
    let mut state = desk.rig.bench.app.state.clone();
    let mut config = (*state.config).clone();
    config.git_base_url = Some("http://127.0.0.1:8418".to_owned());
    state.config = Arc::new(config);
    let server = RunnerServer::new(&state, desk.parts());
    let work = server.claim().await.unwrap().unwrap();
    assert_eq!(
        address(&work),
        ("http://127.0.0.1:8418/acme/app.git", "oauth2")
    );
}

async fn failed_start(desk: &Desk, record: i64) -> String {
    assert!(desk.server.claim().await.unwrap().is_none());
    let failed: (String, Option<String>) = sqlx::query_as(
        "SELECT status, error FROM stage_runs WHERE record_id = $1 AND status <> 'queued'
         ORDER BY id DESC LIMIT 1",
    )
    .bind(record)
    .fetch_one(desk.pool())
    .await
    .unwrap();
    assert_eq!(failed.0, "failed");
    failed.1.unwrap()
}

#[sqlx::test]
async fn a_run_whose_pack_cannot_be_read_fails_with_the_reason(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    *desk.tools.pack_error.lock().unwrap() = Some("the pack could not be read".to_owned());
    assert_eq!(
        failed_start(&desk, record).await,
        "the pack could not be read"
    );
    assert_eq!(desk.rig.view(record).await.count("run.failed"), 1);
}

#[sqlx::test]
async fn a_verify_run_on_a_record_without_a_patch_fails_with_the_way_out(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    sqlx::query("UPDATE stage_runs SET stage = 'verify', role = 'reviewer' WHERE record_id = $1")
        .bind(record)
        .execute(desk.pool())
        .await
        .unwrap();
    assert_eq!(
        failed_start(&desk, record).await,
        "The record has no patch to verify: send it back to Build."
    );
}

#[sqlx::test]
async fn a_run_on_a_pull_request_the_mirror_does_not_have_fails_with_the_reason(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let (record, pull) = desk.rig.to_verify().await;
    sqlx::query("UPDATE mirror_items SET head_ref = NULL WHERE workspace_id = $1 AND number = $2")
        .bind(desk.rig.bench.world.workspace)
        .bind(pull.number)
        .execute(desk.pool())
        .await
        .unwrap();
    assert_eq!(
        failed_start(&desk, record).await,
        format!(
            "Pull request #{} is not in the mirror yet: wait for the next sync.",
            pull.number
        )
    );
}

#[sqlx::test]
async fn a_workspace_without_a_gateway_key_or_a_ticket_source_starts_no_run(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let world = desk.rig.bench.world;
    let record = desk.rig.fresh().await;
    sqlx::query("UPDATE workspaces SET gateway_key = NULL WHERE id = $1")
        .bind(world.workspace)
        .execute(desk.pool())
        .await
        .unwrap();
    assert_eq!(
        failed_start(&desk, record).await,
        "Workspace alpha has no gateway key"
    );
    sqlx::query("UPDATE ticket_sources SET repo = 'acme/other' WHERE id = $1")
        .bind(world.source)
        .execute(desk.pool())
        .await
        .unwrap();
    assert_eq!(
        failed_start(&desk, record).await,
        format!("Record {record} has no ticket source: connect the repository first.")
    );
}
