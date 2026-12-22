#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use std::collections::BTreeMap;

use bauherr_core::events::Stage;
use bauherr_core::text::disclosure::{DISCLOSURE, disclosed};
use bauherr_forge::fake::Op;
use bauherr_forge::{CloseReason, DeployStart, ForgeWrite, NewRelease};
use bauherr_server::forge_io::writer::{NewIssue, ProductTarget, Target, WriteError};
use bauherr_server::store::records::{NewRecord, create_record};
use chrono::TimeDelta;
use common::{REPO, at, product};
use sqlx::PgPool;
use writer_support::{ISSUE, Setup, pull_request, setup, source};

fn memory(reference: &str) -> NewIssue {
    NewIssue {
        title: "Prevent by a check: x".to_owned(),
        body: "The memory.".to_owned(),
        reference: reference.to_owned(),
    }
}

fn release() -> NewRelease {
    NewRelease {
        tag: "v1.0.0".to_owned(),
        sha: "sha1".to_owned(),
        name: "v1.0.0".to_owned(),
        body: "notes".to_owned(),
    }
}

fn deploy() -> DeployStart {
    DeployStart {
        workflow: ".github/workflows/deploy.yml".to_owned(),
        git_ref: "v1.0.0".to_owned(),
        inputs: BTreeMap::from([("version".to_owned(), "1.0.0".to_owned())]),
    }
}

/// Every write of the writer once, each with the error it ended in.
async fn every_write(s: &Setup) -> Vec<(&'static str, Option<WriteError>)> {
    let w = &s.bench.writer;
    let at = s.bench.product();
    vec![
        (
            "set_stage_label",
            w.set_stage_label(s.issue, Stage::Brief).await.err(),
        ),
        (
            "upsert_status_comment",
            w.upsert_status_comment(s.issue, "status").await.err(),
        ),
        (
            "post_question",
            w.post_question(s.issue, "why?").await.err(),
        ),
        (
            "comment_on_ticket",
            w.comment_on_ticket(s.issue, "k", "note").await.err(),
        ),
        (
            "merge_pull_request",
            w.merge_pull_request(s.pull, &s.sha).await.err(),
        ),
        (
            "update_pull_request_branch",
            w.update_pull_request_branch(s.pull, false).await.err(),
        ),
        (
            "close_issue",
            w.close_issue(s.issue, CloseReason::Completed).await.err(),
        ),
        ("reopen_issue", w.reopen_issue(s.issue).await.err()),
        (
            "review_pull_request",
            w.review_pull_request(s.pull, "findings").await.err(),
        ),
        (
            "open_pull_request",
            w.open_pull_request(s.issue, pull_request("t", "b", "fix"))
                .await
                .err(),
        ),
        (
            "open_issue",
            w.open_issue(at, &memory("bauherr-memory-1")).await.err(),
        ),
        (
            "comment_on_issue",
            w.comment_on_issue(at, ISSUE, "seen again").await.err(),
        ),
        ("draft_release", w.draft_release(at, release()).await.err()),
        (
            "publish_release",
            w.publish_release(at, "1", "notes").await.err(),
        ),
        ("start_deploy", w.start_deploy(at, deploy()).await.err()),
    ]
}

#[sqlx::test]
async fn an_observing_product_causes_no_forge_call_and_no_event_for_any_write(pool: PgPool) {
    let s = setup(pool).await;
    s.bench.set_product_state("observing").await;
    let calls = s.bench.app.forge.calls().len();

    for (name, error) in every_write(&s).await {
        let Some(WriteError::ProductObserving(sentence)) = error else {
            panic!("{name} was not refused as observing: {error:?}");
        };
        assert_eq!(
            sentence,
            "Product p is observing: nothing is written to the forge."
        );
    }

    assert_eq!(s.bench.app.forge.calls().len(), calls);
    assert_eq!(s.bench.write_events(s.record.id).await, Vec::<&str>::new());
}

#[sqlx::test]
async fn a_connection_on_hold_is_not_called_and_leaves_no_event(pool: PgPool) {
    let s = setup(pool).await;
    let until = at(common::NOW) + TimeDelta::minutes(10);
    sqlx::query("UPDATE connections SET forge_limits = $2 WHERE id = $1")
        .bind(s.bench.world.connection)
        .bind(serde_json::json!({ "pausedUntil": until, "pauseReason": "rate-limit" }))
        .execute(&s.bench.app.pool)
        .await
        .unwrap();
    let calls = s.bench.app.forge.calls().len();

    for (name, error) in every_write(&s).await {
        let Some(WriteError::Held(hold)) = error else {
            panic!("{name} was not held: {error:?}");
        };
        assert_eq!(hold.message, "GitHub limit reached, resumes at 10:10 UTC");
    }
    assert_eq!(s.bench.app.forge.calls().len(), calls);
    assert_eq!(s.bench.write_events(s.record.id).await, Vec::<&str>::new());

    s.bench.app.clock.advance(TimeDelta::minutes(11));
    s.bench.writer.post_question(s.issue, "why?").await.unwrap();
}

#[sqlx::test]
async fn a_write_refuses_an_item_of_the_wrong_kind(pool: PgPool) {
    let s = setup(pool).await;
    let w = &s.bench.writer;
    let on_pull = "acme/app#2 is a pr: this write needs a issue.";
    let on_issue = "acme/app#1 is a issue: this write needs a pr.";
    let cases = [
        (w.set_stage_label(s.pull, Stage::Brief).await.err(), on_pull),
        (w.post_question(s.pull, "why?").await.err(), on_pull),
        (
            w.open_pull_request(s.pull, pull_request("t", "b", "fix"))
                .await
                .err(),
            on_pull,
        ),
        (
            w.review_pull_request(s.issue, "findings").await.err(),
            on_issue,
        ),
        (w.merge_pull_request(s.issue, &s.sha).await.err(), on_issue),
    ];
    for (error, sentence) in cases {
        let Some(WriteError::WrongItemKind(refusal)) = error else {
            panic!("not refused for its kind: {error:?}");
        };
        assert_eq!(refusal, sentence);
    }
    assert_eq!(s.bench.write_events(s.record.id).await, Vec::<&str>::new());
}

fn listings(s: &Setup) -> usize {
    let calls = s.bench.app.forge.calls();
    calls
        .iter()
        .filter(|call| matches!(call.op, Op::ListOpenIssues | Op::PollIssues))
        .count()
}

#[sqlx::test]
async fn one_issue_is_opened_with_the_disclosure_line_on_top_and_the_reference_at_the_end(
    pool: PgPool,
) {
    let s = setup(pool).await;
    let before = s.bench.app.forge.issues(REPO).len();

    let issue = s
        .bench
        .writer
        .open_issue(s.bench.product(), &memory("bauherr-memory-1"))
        .await
        .unwrap();

    assert_eq!(listings(&s), 0);
    assert_eq!(issue.title, "Prevent by a check: x");
    assert_eq!(
        issue.body,
        format!("{DISCLOSURE}\n\nThe memory.\n\nReference: bauherr-memory-1")
    );
    assert_eq!(s.bench.app.forge.issues(REPO).len(), before + 1);
    let mirrored: (String, String, String) =
        sqlx::query_as("SELECT kind, title, state FROM mirror_items WHERE id = $1")
            .bind(s.bench.item(issue.number).await)
            .fetch_one(&s.bench.app.pool)
            .await
            .unwrap();
    assert_eq!(
        mirrored,
        (
            "issue".to_owned(),
            "Prevent by a check: x".to_owned(),
            "open".to_owned()
        )
    );
    assert_eq!(s.bench.write_events(s.record.id).await, Vec::<&str>::new());
}

#[sqlx::test]
async fn the_issue_of_an_interrupted_write_is_found_instead_of_opening_a_second_one(pool: PgPool) {
    let s = setup(pool).await;
    let half = bauherr_forge::NewIssue {
        title: "Prevent by a check: x".to_owned(),
        body: disclosed("The memory.\n\nReference: bauherr-memory-1"),
        labels: Vec::new(),
    };
    let half = s.bench.app.forge.create_issue(REPO, half).await.unwrap();
    s.bench.sync().await;
    let before = s.bench.app.forge.issues(REPO).len();
    let w = &s.bench.writer;

    let found = w
        .open_issue(s.bench.product(), &memory("bauherr-memory-1"))
        .await
        .unwrap();
    w.open_issue(s.bench.product(), &memory("bauherr-memory-1"))
        .await
        .unwrap();

    assert_eq!(listings(&s), 0);
    assert_eq!(found.number, half.number);
    assert_eq!(s.bench.app.forge.issues(REPO).len(), before);
}

#[sqlx::test]
async fn another_reference_opens_a_new_issue_and_memory_1_is_not_memory_12(pool: PgPool) {
    let s = setup(pool).await;
    let (w, at) = (&s.bench.writer, s.bench.product());

    let twelfth = w
        .open_issue(at, &memory("bauherr-memory-12"))
        .await
        .unwrap();
    let first = w.open_issue(at, &memory("bauherr-memory-1")).await.unwrap();
    let second = w.open_issue(at, &memory("bauherr-memory-2")).await.unwrap();
    let percent = w.open_issue(at, &memory("100%_done")).await.unwrap();
    let wild = w.open_issue(at, &memory("100%xdone")).await.unwrap();
    let again = w.open_issue(at, &memory("100%_done")).await.unwrap();

    let numbers = [first.number, twelfth.number, second.number];
    assert_eq!(numbers, [4, 3, 5]);
    assert_eq!((percent.number, wild.number, again.number), (6, 7, 6));
}

#[sqlx::test]
async fn releases_and_deploys_go_to_the_first_repository_of_the_product(pool: PgPool) {
    let s = setup(pool).await;
    let (w, at, forge) = (&s.bench.writer, s.bench.product(), &s.bench.app.forge);

    let draft = w.draft_release(at, release()).await.unwrap();
    assert!(draft.draft);
    let published = w
        .publish_release(at, &draft.id, "final notes")
        .await
        .unwrap();
    assert_eq!(
        (
            published.tag.as_str(),
            published.body.as_str(),
            published.draft
        ),
        ("v1.0.0", "final notes", false)
    );
    w.start_deploy(at, deploy()).await.unwrap();
    assert_eq!(forge.deploy_starts(REPO), [deploy()]);

    let other = product(&s.bench.app.pool, s.bench.world.workspace, "empty").await;
    let nowhere = ProductTarget {
        workspace: s.bench.world.workspace,
        product: other,
    };
    let refused = w.draft_release(nowhere, release()).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        format!("Product {other} has no repository in this Workspace: connect one first.")
    );
    assert!(matches!(refused, WriteError::TargetNotFound(_)));
}

#[sqlx::test]
async fn a_write_never_changes_a_record_of_another_product(pool: PgPool) {
    let s = setup(pool).await;
    let other = product(&s.bench.app.pool, s.bench.world.workspace, "q").await;
    let mut conn = s.bench.app.pool.acquire().await.unwrap();
    let foreign = create_record(
        &mut conn,
        &NewRecord {
            workspace: s.bench.world.workspace,
            product: other,
            source: source("x/y", 1),
            kind: bauherr_core::record::schema::RecordType::Bug,
        },
    )
    .await
    .unwrap();
    let calls = s.bench.app.forge.calls().len();
    let target = Target {
        record_id: foreign.id,
        item_id: s.issue.item_id,
    };

    let error = s
        .bench
        .writer
        .close_issue(target, CloseReason::Completed)
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "Item {} of record {} does not exist: pass the record and an item of its Product.",
            target.item_id, target.record_id
        )
    );
    assert!(matches!(error, WriteError::TargetNotFound(_)));
    assert_eq!(s.bench.app.forge.calls().len(), calls);
}
