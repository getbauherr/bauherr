#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use bauherr_forge::fake::Op;
use bauherr_forge::{CloseReason, Deployment, DeploymentState, ForgeRead, ForgeWrite};
use bauherr_server::mirror::store::pulls_awaiting_checks;
use chrono::TimeDelta;
use common::REPO;
use mirror_support::{Mirror, check};
use serde_json::{Value, json};
use sqlx::PgPool;

const DAY_AND_MORE: TimeDelta = TimeDelta::hours(25);

fn fields(row: &Value, keys: &[&str]) -> Value {
    keys.iter().map(|key| (*key, row[key].clone())).collect()
}

async fn comment_bodies(m: &Mirror) -> Vec<Value> {
    m.rows("SELECT to_jsonb(body) FROM mirror_comments ORDER BY forge_id")
        .await
}

async fn stored_checks(m: &Mirror) -> Vec<Value> {
    m.rows(
        "SELECT jsonb_build_array(name, status, conclusion) FROM mirror_checks
         ORDER BY sha, name COLLATE \"C\"",
    )
    .await
}

/// A Ticket of issue 1 whose build opened pull request `pr` at `sha`.
async fn built(m: &Mirror, pr: i64, sha: &str) -> i64 {
    let record = m.ticket(1).await;
    let data = json!({ "runId": "1", "patchId": "p1", "headSha": sha, "pr": pr });
    m.append(record, "build.submitted", data).await;
    record
}

async fn set(m: &Mirror, sql: &'static str) {
    sqlx::query(sql).execute(&m.app.pool).await.unwrap();
}

#[sqlx::test]
async fn a_comment_edit_is_followed_in_place(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let issue = m.issue("a").await.number;
    let first = m
        .forge()
        .comment_on_issue(REPO, issue, "first")
        .await
        .unwrap();
    m.forge()
        .comment_on_issue(REPO, issue, "other")
        .await
        .unwrap();
    m.settle().await;
    assert_eq!(comment_bodies(&m).await, [json!("first"), json!("other")]);

    m.forge()
        .update_issue_comment(REPO, issue, &first.id, "edited")
        .await
        .unwrap();
    m.sync().await;
    assert_eq!(comment_bodies(&m).await, [json!("edited"), json!("other")]);

    m.forge()
        .comment_on_issue(REPO, issue, "third")
        .await
        .unwrap();
    m.sync().await;
    assert_eq!(
        comment_bodies(&m).await,
        [json!("edited"), json!("other"), json!("third")]
    );
}

#[sqlx::test]
async fn a_closed_issue_is_stored_closed_with_its_closing_time_and_not_gone(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let issue = m.issue("a").await.number;
    m.settle().await;
    let keys = ["state", "forge_closed_at"];
    assert_eq!(
        fields(&m.items().await[0], &keys),
        json!({ "state": "open", "forge_closed_at": null })
    );

    m.forge()
        .close_issue(REPO, issue, CloseReason::Completed)
        .await
        .unwrap();
    m.later(DAY_AND_MORE);
    m.sync().await;

    let row = m.items().await.remove(0);
    assert_eq!(
        fields(&row, &["state", "gone_at"]),
        json!({ "state": "closed", "gone_at": null })
    );
    assert_ne!(row["forge_closed_at"], Value::Null);
}

#[sqlx::test]
async fn an_item_that_vanished_from_the_forge_is_gone_until_it_returns(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("keeps").await;
    let vanishes = m.issue("vanishes").await.number;
    m.settle().await;
    let gone = async || {
        m.rows("SELECT jsonb_build_array(title, gone_at IS NOT NULL) FROM mirror_items ORDER BY number")
            .await
    };
    let both_there = [json!(["keeps", false]), json!(["vanishes", false])];
    assert_eq!(gone().await, both_there);

    m.forge().hide_ticket(REPO, vanishes, true);
    m.later(DAY_AND_MORE);
    m.sync().await;
    assert_eq!(
        gone().await,
        [json!(["keeps", false]), json!(["vanishes", true])]
    );

    m.forge().hide_ticket(REPO, vanishes, false);
    m.later(DAY_AND_MORE);
    m.sync().await;
    assert_eq!(gone().await, both_there);
}

#[sqlx::test]
async fn an_item_the_forge_showed_late_is_caught_without_moving_the_cursor_back(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let late = m.issue("late").await.number;
    m.issue("newer").await;
    m.forge().hide_ticket(REPO, late, true);
    m.settle().await;
    let cursor = m.source(m.world.source).await["cursor"].clone();
    assert!(cursor.is_string());
    assert_eq!(m.numbers(REPO).await, [2]);

    m.forge().hide_ticket(REPO, late, false);
    m.later(TimeDelta::hours(2));
    m.sync().await;

    assert_eq!(m.numbers(REPO).await, [1, 2]);
    let after = m.source(m.world.source).await;
    assert_eq!(after["cursor"], cursor);
    assert_ne!(after["lookback_at"], Value::Null);
}

#[sqlx::test]
async fn an_open_pull_request_is_mirrored_and_its_checks_refresh_only_for_a_ticket(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let issue = m.issue("bug").await.number;
    let (pull, sha) = m.pull("fix", &format!("Closes #{issue}")).await;
    m.forge()
        .set_checks(REPO, &sha, vec![check("ci", "in_progress", None)]);
    m.settle().await;

    let row = m
        .rows("SELECT to_jsonb(i) FROM mirror_items i WHERE kind = 'pr'")
        .await
        .remove(0);
    let keys = [
        "number",
        "state",
        "head_sha",
        "head_ref",
        "closes",
        "draft",
        "author_trusted",
    ];
    assert_eq!(
        fields(&row, &keys),
        json!({
            "number": pull.number, "state": "open", "head_sha": sha, "head_ref": "fix",
            "closes": [issue], "draft": false, "author_trusted": true,
        })
    );
    let running = [json!(["ci", "in_progress", null])];
    assert_eq!(stored_checks(&m).await, running);

    let passed = vec![check("ci", "completed", Some("success"))];
    m.forge().set_checks(REPO, &sha, passed);
    m.sync().await;
    assert_eq!(stored_checks(&m).await, running, "no Ticket waits for them");

    built(&m, pull.number, &sha).await;
    m.sync().await;
    assert_eq!(
        stored_checks(&m).await,
        [json!(["ci", "completed", "success"])]
    );
}

#[sqlx::test]
async fn a_merged_pull_request_is_learned_at_the_daily_reconcile(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let (pull, _) = m.pull("fix", "").await;
    m.settle().await;
    m.sync().await;
    m.forge().merge(REPO, pull.number).unwrap();
    m.sync().await;
    assert_eq!(m.items().await[0]["state"], json!("open"));

    m.later(DAY_AND_MORE);
    m.sync().await;

    assert_eq!(
        fields(&m.items().await[0], &["kind", "state", "gone_at"]),
        json!({ "kind": "pr", "state": "merged", "gone_at": null })
    );
}

#[sqlx::test]
async fn a_pull_request_awaits_checks_while_a_live_ticket_has_unfinished_ones(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("bug").await;
    let (pull, sha) = m.pull("fix", "").await;
    m.settle().await;
    let awaiting = async || -> Vec<i64> {
        let pulls = pulls_awaiting_checks(&m.app.pool, m.world.source).await;
        pulls.unwrap().into_iter().collect()
    };
    assert_eq!(awaiting().await, [0_i64; 0], "no Ticket refers to it");

    let record = built(&m, pull.number, &sha).await;
    assert_eq!(awaiting().await, [pull.number], "no check row yet");

    m.forge()
        .set_checks(REPO, &sha, vec![check("ci", "in_progress", None)]);
    m.sync().await;
    assert_eq!(awaiting().await, [pull.number], "a check still runs");

    let passed = vec![check("ci", "completed", Some("success"))];
    m.forge().set_checks(REPO, &sha, passed);
    m.sync().await;
    assert_eq!(awaiting().await, [0_i64; 0], "every check completed");

    set(&m, "UPDATE products SET required_checks = 'ci, lint'").await;
    assert_eq!(
        awaiting().await,
        [pull.number],
        "a required check is missing"
    );

    sqlx::query("UPDATE records SET waiting_on = 'nobody' WHERE id = $1")
        .bind(record)
        .execute(&m.app.pool)
        .await
        .unwrap();
    assert_eq!(awaiting().await, [0_i64; 0], "the Ticket is closed");

    set(&m, "UPDATE records SET waiting_on = 'agents'").await;
    set(
        &m,
        "UPDATE mirror_items SET state = 'merged' WHERE kind = 'pr'",
    )
    .await;
    assert_eq!(awaiting().await, [0_i64; 0], "the pull request is not open");
}

fn pull_reads(m: &Mirror) -> usize {
    let calls = m.forge().calls();
    calls
        .iter()
        .filter(|call| call.op == Op::GetPullRequest)
        .count()
}

#[sqlx::test]
async fn mergeability_is_read_once_per_head_and_base_and_again_while_unknown(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("bug").await;
    let (pull, sha) = m.pull("fix", "").await;
    m.settle().await;
    built(&m, pull.number, &sha).await;
    set(&m, "UPDATE records SET stage = 'verify'").await;
    let syncs = async |times: usize| {
        for _ in 0..times {
            m.sync().await;
        }
        pull_reads(&m)
    };
    let mergeable = |value| m.forge().set_mergeable(REPO, pull.number, value).unwrap();

    mergeable(Some(true));
    assert_eq!(syncs(3).await, 1, "nothing moved");

    m.forge().commit(REPO, "fix", "b.txt", "y").unwrap();
    m.forge().get_pull_request(REPO, pull.number).await.unwrap();
    mergeable(Some(true));
    assert_eq!(
        syncs(2).await,
        3,
        "the test read it once, the sync once for the new head"
    );

    m.forge().commit(REPO, "main", "c.txt", "z").unwrap();
    assert_eq!(syncs(2).await, 4, "the base moved");

    mergeable(None);
    m.forge().commit(REPO, "main", "d.txt", "z").unwrap();
    assert_eq!(syncs(3).await, 7, "the forge has no answer yet");

    mergeable(Some(false));
    m.sync().await;
    let item = m
        .rows("SELECT to_jsonb(i) FROM mirror_items i WHERE kind = 'pr'")
        .await
        .remove(0);
    assert_eq!(item["conflict_sha"], item["head_sha"]);
}

#[sqlx::test]
async fn no_pull_request_is_read_for_a_ticket_outside_verify_and_ship(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("bug").await;
    let (pull, sha) = m.pull("fix", "").await;
    m.pull("other", "").await;
    m.settle().await;
    built(&m, pull.number, &sha).await;
    set(&m, "UPDATE records SET stage = 'build'").await;

    m.sync().await;
    m.sync().await;

    assert_eq!(pull_reads(&m), 0);
}

#[sqlx::test]
async fn a_ticket_waiting_for_its_deployment_gets_the_checks_of_the_merge_commit(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("bug").await;
    let (pull, sha) = m.pull("fix", "").await;
    m.settle().await;
    let record = built(&m, pull.number, &sha).await;
    let merged = m.forge().merge(REPO, pull.number).unwrap();
    m.append(record, "ship.merged", json!({ "sha": merged }))
        .await;
    set(
        &m,
        "UPDATE records SET stage = 'ship', waiting_on = 'agents'",
    )
    .await;
    set(
        &m,
        "UPDATE products SET staging_url = ' https://staging.example '",
    )
    .await;
    let deploy = vec![check("deploy", "completed", Some("success"))];
    m.forge().set_checks(REPO, &merged, deploy);
    let staging = |state| {
        let deployment = Deployment {
            sha: merged.clone(),
            url: None,
            state,
        };
        m.forge().set_deployment(REPO, "staging", Some(deployment));
    };
    let of_merge = async || -> Vec<Value> {
        let checks = stored_checks(&m).await;
        checks
            .into_iter()
            .filter(|check| check[0] != json!("ci"))
            .collect()
    };

    m.sync().await;
    assert_eq!(
        of_merge().await,
        [json!(["deploy", "completed", "success"])]
    );

    staging(DeploymentState::Pending);
    m.sync().await;
    assert_eq!(
        of_merge().await,
        [
            json!(["Staging deployment", "in_progress", null]),
            json!(["deploy", "completed", "success"]),
        ]
    );

    staging(DeploymentState::Success);
    m.forge().set_commit_endpoint(REPO, true);
    m.sync().await;
    assert_eq!(
        of_merge().await,
        [
            json!(["Staging deployment", "completed", "success"]),
            json!(["Staging version", "completed", "success"]),
            json!(["deploy", "completed", "success"]),
        ]
    );
    let url: Value = m
        .rows("SELECT to_jsonb(url) FROM mirror_checks WHERE name = 'Staging version'")
        .await
        .remove(0);
    assert_eq!(url, json!("https://staging.example"));
}
