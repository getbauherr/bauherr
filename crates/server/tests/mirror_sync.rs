#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use bauherr_forge::fake::{Failure, FakeOptions, Op};
use bauherr_forge::{Budget, ForgeError, ForgeWrite, NewIssue};
use bauherr_server::mirror::map::{CheckRow, item_from_issue};
use bauherr_server::mirror::store::{ItemContext, upsert_checks, upsert_item};
use bauherr_server::mirror::{SyncResult, sync_sources};
use chrono::TimeDelta;
use common::{NOW, REPO, at, ticket_source};
use mirror_support::Mirror;
use serde_json::{Value, json};
use sqlx::PgPool;

const OTHER: &str = "acme/other";

fn result(synced: u32, failed: u32, paused: u32) -> SyncResult {
    SyncResult {
        synced,
        failed,
        paused,
    }
}

fn failure(op: Op, error: ForgeError) -> Failure {
    Failure {
        op,
        error,
        repo: Some(REPO.to_owned()),
        number: None,
        times: None,
        after_effect: false,
    }
}

fn rejected(message: &str) -> ForgeError {
    ForgeError::Rejected {
        message: message.to_owned(),
        status: 422,
    }
}

#[sqlx::test]
async fn a_large_repository_is_imported_in_runs_of_at_most_50_items(pool: PgPool) {
    let m = Mirror::new(pool).await;
    for n in 1..=120 {
        m.issue(&format!("issue {n}")).await;
    }
    let imported = async || m.source(m.world.source).await["imported_at"].clone();

    m.sync().await;
    assert_eq!(m.numbers(REPO).await.len(), 50);
    assert_eq!(imported().await, Value::Null);
    m.sync().await;
    assert_eq!(m.numbers(REPO).await.len(), 100);
    m.sync().await;
    assert_eq!(m.numbers(REPO).await.len(), 120);
    assert_eq!(imported().await, Value::Null);
    m.sync().await;
    assert_ne!(imported().await, Value::Null);
    assert_eq!(m.numbers(REPO).await, (1..=120).collect::<Vec<i64>>());
    assert_eq!(m.neighbours.relations.lock().unwrap().len(), 120);
}

#[sqlx::test]
async fn an_issue_is_stored_as_the_forge_tells_it(pool: PgPool) {
    let options = FakeOptions {
        user: Some("jo".to_owned()),
        trusted: Some(vec!["jo".to_owned()]),
        bots: vec!["robot".to_owned()],
        ..FakeOptions::default()
    };
    let m = Mirror::with_forge(pool, options).await;
    let crash = NewIssue {
        title: "Crash".to_owned(),
        body: "It crashes".to_owned(),
        labels: vec!["bug".to_owned()],
    };
    let first = m.forge().create_issue(REPO, crash).await.unwrap();
    m.forge().assign(REPO, first.number, "jo").unwrap();
    let spam = NewIssue {
        title: "Spam".to_owned(),
        body: String::new(),
        labels: Vec::new(),
    };
    m.forge().create_issue_as(REPO, "robot", spam);

    m.sync().await;

    let items = m.items().await;
    let picked = |item: &Value, keys: &[&str]| -> Value {
        keys.iter().map(|key| (*key, item[key].clone())).collect()
    };
    let keys = [
        "kind",
        "title",
        "body",
        "state",
        "author",
        "author_trusted",
        "author_is_bot",
        "labels",
        "assignees",
        "product_id",
        "workspace_id",
        "head_sha",
        "gone_at",
    ];
    assert_eq!(
        picked(&items[0], &keys),
        json!({
            "kind": "issue", "title": "Crash", "body": "It crashes", "state": "open", "author": "jo",
            "author_trusted": true, "author_is_bot": false, "labels": ["bug"], "assignees": ["jo"],
            "product_id": m.world.product, "workspace_id": m.world.workspace, "head_sha": null,
            "gone_at": null,
        })
    );
    assert_eq!(
        picked(&items[1], &["author", "author_trusted", "author_is_bot"]),
        json!({ "author": "robot", "author_trusted": false, "author_is_bot": true })
    );
}

#[sqlx::test]
async fn a_second_run_of_the_same_state_changes_nothing(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let issue = m.issue("a").await;
    m.forge()
        .comment_on_issue(REPO, issue.number, "hello")
        .await
        .unwrap();
    m.settle().await;
    let snapshot = async || {
        let comments = m
            .rows("SELECT to_jsonb(c) FROM mirror_comments c ORDER BY id")
            .await;
        (m.items().await, comments)
    };
    let before = snapshot().await;
    assert_eq!((before.0.len(), before.1.len()), (1, 1));

    m.later(TimeDelta::minutes(1));
    m.sync().await;

    assert_eq!(snapshot().await, before);
}

#[sqlx::test]
async fn an_upsert_of_the_same_row_changes_nothing_but_synced_at(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let row = item_from_issue(&m.issue("a").await);
    let mut context = ItemContext {
        workspace: m.world.workspace,
        product: m.world.product,
        source: m.world.source,
        repo: REPO.to_owned(),
        now: at(NOW),
        touched: Vec::new(),
    };
    let first = upsert_item(&m.app.pool, &mut context, &row).await.unwrap();
    let mut before = m.items().await.remove(0);
    context.now += TimeDelta::hours(1);
    let second = upsert_item(&m.app.pool, &mut context, &row).await.unwrap();
    let mut items = m.items().await;
    let mut after = items.remove(0);

    assert_eq!((second, items.len()), (first, 0));
    assert_eq!(context.touched, vec![first]);
    let synced = |item: &mut Value| item.as_object_mut().unwrap().remove("synced_at").unwrap();
    assert_eq!(synced(&mut before), json!("2026-11-19T10:00:00+00:00"));
    assert_eq!(synced(&mut after), json!("2026-11-19T11:00:00+00:00"));
    assert_eq!(after, before);
}

#[sqlx::test]
async fn a_failing_source_keeps_its_cursor_and_does_not_stop_a_healthy_one(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let w = m.world;
    let healthy = ticket_source(&m.app.pool, w.workspace, w.product, w.connection, OTHER).await;
    m.issue("one").await;
    m.issue("two").await;
    let ok = NewIssue {
        title: "ok".to_owned(),
        body: String::new(),
        labels: Vec::new(),
    };
    m.forge().create_issue(OTHER, ok).await.unwrap();
    let mut broken = failure(Op::GetIssue, rejected("forge says 422"));
    broken.number = Some(2);
    m.forge().fail(broken);

    assert_eq!(m.sync().await, result(1, 1, 0));
    assert_eq!(m.numbers(OTHER).await, vec![1]);
    assert_eq!(m.source(healthy).await["last_error"], Value::Null);
    let failed = m.source(w.source).await;
    assert_eq!(failed["last_error"], json!("forge says 422"));
    assert_eq!(failed["cursor"], Value::Null);

    m.forge().clear_failures();
    assert_eq!(m.sync().await, result(2, 0, 0));
    assert_eq!(m.source(w.source).await["last_error"], Value::Null);
    assert_eq!(m.numbers(REPO).await, vec![1, 2]);
}

#[sqlx::test]
async fn the_sources_of_an_archived_workspace_are_skipped(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("a").await;
    sqlx::query("UPDATE workspaces SET archived_at = now() WHERE id = $1")
        .bind(m.world.workspace)
        .execute(&m.app.pool)
        .await
        .unwrap();

    assert_eq!(m.sync().await, result(0, 0, 0));
    assert_eq!(m.numbers(REPO).await, Vec::<i64>::new());
    assert_eq!(
        m.source(m.world.source).await["last_polled_at"],
        Value::Null
    );
}

#[sqlx::test]
async fn a_connection_without_a_forge_client_is_that_sources_error(pool: PgPool) {
    struct NoForges;
    #[async_trait::async_trait]
    impl bauherr_server::state::Forges for NoForges {
        async fn forge(
            &self,
            _connection_id: i64,
        ) -> Result<std::sync::Arc<dyn bauherr_forge::Forge>, bauherr_server::error::ApiError>
        {
            Err(bauherr_server::error::ApiError::NotFound)
        }
    }
    let m = Mirror::new(pool).await;
    let mut deps = m.deps();
    deps.forges = &NoForges;

    assert_eq!(sync_sources(&deps).await.unwrap(), result(0, 1, 0));
    let source = m.source(m.world.source).await;
    assert_ne!(source["last_error"], Value::Null);
    assert_eq!(source["last_polled_at"], json!("2026-11-19T10:00:00+00:00"));
}

fn limited_for_ten_minutes() -> ForgeError {
    ForgeError::RateLimited {
        message: "rate limited".to_owned(),
        status: 403,
        reset_at: at(NOW) + TimeDelta::minutes(10),
    }
}

#[sqlx::test]
async fn a_rate_limit_a_reaction_met_after_the_poll_pauses_the_source_too(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let issue = m.issue("a").await;
    m.ticket(issue.number).await;
    let met = &m.neighbours.engine.forge_error;
    *met.lock().unwrap() = Some(limited_for_ten_minutes());

    assert_eq!(m.sync().await, result(0, 0, 1));
    assert_eq!(m.source(m.world.source).await["last_error"], Value::Null);

    *met.lock().unwrap() = None;
    m.later(TimeDelta::minutes(9));
    assert_eq!(
        m.sync().await,
        result(0, 0, 1),
        "the hold is still in force"
    );
}

#[sqlx::test]
async fn a_used_up_rate_limit_pauses_the_source_without_an_error(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("a").await;
    m.forge()
        .fail(failure(Op::PollIssues, limited_for_ten_minutes()));

    assert_eq!(m.sync().await, result(0, 0, 1));
    let source = m.source(m.world.source).await;
    assert_eq!(
        (&source["last_error"], &source["last_polled_at"]),
        (&Value::Null, &Value::Null)
    );

    m.forge().clear_failures();
    m.later(TimeDelta::minutes(9));
    assert_eq!(
        m.sync().await,
        result(0, 0, 1),
        "the hold is still in force"
    );
    m.later(TimeDelta::minutes(2));
    assert_eq!(m.sync().await, result(1, 0, 0));
}

#[sqlx::test]
async fn an_outage_fails_the_source_and_holds_the_connection_for_two_minutes(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let outage = ForgeError::Transient {
        message: "forge says 502".to_owned(),
        status: Some(502),
    };
    m.forge().fail(failure(Op::PollIssues, outage));

    assert_eq!(m.sync().await, result(0, 1, 0));
    assert_eq!(
        m.source(m.world.source).await["last_error"],
        json!("forge says 502")
    );
    m.forge().clear_failures();
    m.later(TimeDelta::seconds(119));
    assert_eq!(m.sync().await, result(0, 0, 1));
    m.later(TimeDelta::seconds(2));
    assert_eq!(m.sync().await, result(1, 0, 0));
}

#[sqlx::test]
async fn the_budget_the_forge_reported_is_saved_and_a_low_one_slows_the_poll(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.forge().set_budget(Some(Budget {
        limit: 5000,
        remaining: 10,
        reset_at: Some(at(NOW) + TimeDelta::hours(1)),
        observed_at: at(NOW),
    }));

    assert_eq!(m.sync().await, result(1, 0, 0));
    let limits: Value = sqlx::query_scalar("SELECT forge_limits FROM connections WHERE id = $1")
        .bind(m.world.connection)
        .fetch_one(&m.app.pool)
        .await
        .unwrap();
    assert_eq!(limits["remaining"], json!(10));

    m.later(TimeDelta::minutes(4));
    assert_eq!(m.sync().await, result(0, 0, 1));
    m.later(TimeDelta::minutes(1));
    assert_eq!(m.sync().await, result(1, 0, 0));
}

#[sqlx::test]
async fn deleting_a_source_removes_its_mirror_and_no_row_of_another(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let w = m.world;
    ticket_source(&m.app.pool, w.workspace, w.product, w.connection, OTHER).await;
    for repo in [REPO, OTHER] {
        let issue = NewIssue {
            title: "a".to_owned(),
            body: String::new(),
            labels: Vec::new(),
        };
        let issue = m.forge().create_issue(repo, issue).await.unwrap();
        m.forge()
            .comment_on_issue(repo, issue.number, "hello")
            .await
            .unwrap();
    }
    m.sync().await;
    let counts = async || -> Vec<Value> {
        m.rows(
            "SELECT jsonb_build_array(i.repo, count(DISTINCT i.id), count(c.id)) FROM mirror_items i
             LEFT JOIN mirror_comments c ON c.item_id = i.id GROUP BY i.repo ORDER BY i.repo",
        )
        .await
    };
    assert_eq!(
        counts().await,
        vec![json!([REPO, 1, 1]), json!([OTHER, 1, 1])]
    );

    sqlx::query("DELETE FROM ticket_sources WHERE id = $1")
        .bind(w.source)
        .execute(&m.app.pool)
        .await
        .unwrap();

    assert_eq!(counts().await, vec![json!([OTHER, 1, 1])]);
}

#[sqlx::test]
async fn a_check_row_moves_its_updated_at_only_when_the_check_changed(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.issue("a").await;
    m.sync().await;
    let item: i64 = m.items().await[0]["id"].as_i64().unwrap();
    let write = async |conclusion: Option<&str>| -> Value {
        let row = CheckRow {
            sha: "h1".to_owned(),
            name: "ci".to_owned(),
            status: "completed".to_owned(),
            conclusion: conclusion.map(str::to_owned),
            url: None,
            forge_updated_at: None,
        };
        let mut conn = m.app.pool.acquire().await.unwrap();
        upsert_checks(&mut conn, m.world.workspace, item, &[row])
            .await
            .unwrap();
        sqlx::query_scalar(
            "UPDATE mirror_checks SET created_at = created_at RETURNING to_jsonb(updated_at)",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap()
    };
    write(Some("failure")).await;
    sqlx::query("UPDATE mirror_checks SET updated_at = '2026-01-01T00:00:00Z'")
        .execute(&m.app.pool)
        .await
        .unwrap();

    assert_eq!(
        write(Some("failure")).await,
        json!("2026-01-01T00:00:00+00:00")
    );
    assert_ne!(
        write(Some("success")).await,
        json!("2026-01-01T00:00:00+00:00")
    );
}
