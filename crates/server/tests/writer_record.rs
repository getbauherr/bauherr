#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::events::{AppEvent, Stage, WriteKind};
use bauherr_core::text::disclosure::{DISCLOSURE, hash_body};
use bauherr_forge::fake::Op;
use bauherr_forge::{CloseReason, ForgeRead, ForgeWrite, IssueState};
use bauherr_server::forge_io::writer::WriteError;
use common::REPO;
use sqlx::PgPool;
use writer_support::{ISSUE, PULL, Setup, failing, github, pull_request, setup};

#[sqlx::test]
async fn set_stage_label_swaps_the_stage_label_keeps_a_persons_label_and_updates_the_mirror(
    pool: PgPool,
) {
    let s = setup(pool).await;
    let forge = &s.bench.app.forge;
    let human = ["needs-review", "bauherr:approved:plan"].map(str::to_owned);
    forge.add_labels(REPO, ISSUE, &human).await.unwrap();

    s.bench
        .writer
        .set_stage_label(s.issue, Stage::Brief)
        .await
        .unwrap();

    let labels = forge.get_issue(REPO, ISSUE).await.unwrap().labels;
    let mut sorted = labels.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "bauherr:approved:plan",
            "bauherr:stage:brief",
            "bug",
            "needs-review"
        ]
    );
    let mirrored: Vec<String> =
        serde_json::from_str(&s.bench.mirrored(ISSUE, "labels").await.unwrap()).unwrap();
    assert_eq!(mirrored, labels);
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.done"]
    );
}

async fn comment_bodies(s: &Setup) -> Vec<String> {
    let comments = s
        .bench
        .app
        .forge
        .list_issue_comments(REPO, ISSUE, None)
        .await
        .unwrap();
    comments.into_iter().map(|comment| comment.body).collect()
}

async fn mirrored_comments(s: &Setup) -> Vec<String> {
    sqlx::query_scalar("SELECT body FROM mirror_comments ORDER BY id")
        .fetch_all(&s.bench.app.pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn every_comment_starts_with_the_disclosure_line_once(pool: PgPool) {
    let s = setup(pool).await;
    let w = &s.bench.writer;

    w.post_question(s.issue, "Which browser?").await.unwrap();
    w.post_question(s.issue, &format!("{DISCLOSURE}\n\nAgain?"))
        .await
        .unwrap();

    let expected = [
        format!("{DISCLOSURE}\n\nWhich browser?"),
        format!("{DISCLOSURE}\n\nAgain?"),
    ];
    assert_eq!(comment_bodies(&s).await, expected);
    assert_eq!(mirrored_comments(&s).await, expected);
}

#[sqlx::test]
async fn one_status_comment_is_edited_in_place_and_an_unchanged_body_writes_nothing(pool: PgPool) {
    let s = setup(pool).await;
    let w = &s.bench.writer;

    w.upsert_status_comment(s.issue, "Working on it")
        .await
        .unwrap();
    w.upsert_status_comment(s.issue, "Working on it")
        .await
        .unwrap();
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.done"]
    );

    w.upsert_status_comment(s.issue, "Done").await.unwrap();
    let done = format!("{DISCLOSURE}\n\nDone");
    assert_eq!(comment_bodies(&s).await, std::slice::from_ref(&done));
    let stored: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT status_comment_id, status_comment_hash FROM records WHERE id = $1")
            .bind(s.record.id)
            .fetch_one(&s.bench.app.pool)
            .await
            .unwrap();
    assert_eq!(stored.0.as_deref(), Some("1-1"));
    assert_eq!(stored.1, Some(hash_body(&done)));
    assert_eq!(mirrored_comments(&s).await, [done]);
}

#[sqlx::test]
async fn a_ticket_comment_is_posted_once_per_key(pool: PgPool) {
    let s = setup(pool).await;
    let w = &s.bench.writer;

    w.comment_on_ticket(s.issue, "released-1.0.0", "Released in 1.0.0")
        .await
        .unwrap();
    w.comment_on_ticket(s.issue, "released-1.0.0", "Released in 1.0.0")
        .await
        .unwrap();
    w.comment_on_ticket(s.issue, "released-1.1.0", "Released in 1.1.0")
        .await
        .unwrap();

    let expected = [
        format!("{DISCLOSURE}\n\nReleased in 1.0.0\n\n<!-- bauherr:comment:released-1.0.0 -->"),
        format!("{DISCLOSURE}\n\nReleased in 1.1.0\n\n<!-- bauherr:comment:released-1.1.0 -->"),
    ];
    assert_eq!(comment_bodies(&s).await, expected);
    assert_eq!(mirrored_comments(&s).await, expected);
    assert_eq!(s.bench.write_events(s.record.id).await.len(), 4);
    let Some(AppEvent::ForgeWriteDone { kind, target }) = s.bench.events(s.record.id).await.pop()
    else {
        panic!("the last event is not a finished write");
    };
    assert_eq!(
        (kind, target.repo.as_str(), target.number),
        (WriteKind::Comment, REPO, ISSUE)
    );
}

#[sqlx::test]
async fn closing_and_reopening_the_issue_is_recorded_in_the_mirror(pool: PgPool) {
    let s = setup(pool).await;
    let (w, forge) = (&s.bench.writer, &s.bench.app.forge);

    w.close_issue(s.issue, CloseReason::NotPlanned)
        .await
        .unwrap();
    let closed = forge.get_issue(REPO, ISSUE).await.unwrap();
    assert_eq!(
        (closed.state, closed.close_reason),
        (IssueState::Closed, Some(CloseReason::NotPlanned))
    );
    assert_eq!(
        s.bench.mirrored(ISSUE, "state").await.as_deref(),
        Some("closed")
    );
    assert!(s.bench.mirrored(ISSUE, "closed_at").await.is_some());

    w.reopen_issue(s.issue).await.unwrap();
    assert_eq!(
        forge.get_issue(REPO, ISSUE).await.unwrap().state,
        IssueState::Open
    );
    assert_eq!(
        s.bench.mirrored(ISSUE, "state").await.as_deref(),
        Some("open")
    );
    assert_eq!(s.bench.mirrored(ISSUE, "closed_at").await, None);
}

#[sqlx::test]
async fn a_pull_request_is_opened_with_the_disclosure_line_on_top_and_mirrored(pool: PgPool) {
    let s = setup(pool).await;
    s.bench
        .app
        .forge
        .create_branch(REPO, "bauherr/1-run", None)
        .unwrap();

    let pull = s
        .bench
        .writer
        .open_pull_request(
            s.issue,
            pull_request("Fix it", "Goal\n\nCloses #1", "bauherr/1-run"),
        )
        .await
        .unwrap();

    assert_eq!(pull.body, format!("{DISCLOSURE}\n\nGoal\n\nCloses #1"));
    assert_eq!(
        s.bench.mirrored(pull.number, "head_ref").await.as_deref(),
        Some("bauherr/1-run")
    );
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.done"]
    );
}

#[sqlx::test]
async fn a_review_is_one_comment_without_an_approval_and_is_mirrored(pool: PgPool) {
    let s = setup(pool).await;
    let body = "one finding\n\n- the list drops a row";

    s.bench
        .writer
        .review_pull_request(s.pull, body)
        .await
        .unwrap();

    let comments = s.bench.app.forge.pull_request_comments(REPO, PULL).unwrap();
    let bodies: Vec<&str> = comments.iter().map(|c| c.body.as_str()).collect();
    assert_eq!(bodies, [format!("{DISCLOSURE}\n\n{body}")]);
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.done"]
    );
    assert_eq!(
        mirrored_comments(&s).await,
        [format!("{DISCLOSURE}\n\n{body}")]
    );
}

#[sqlx::test]
async fn a_failed_call_leaves_forge_write_failed_with_the_reason_and_returns_the_error(
    pool: PgPool,
) {
    let s = setup(pool).await;
    let refusal = github("POST", 422, "forge said no");
    s.bench
        .app
        .forge
        .fail(failing(Op::AddLabels, refusal.clone(), None));

    let error = s
        .bench
        .writer
        .set_stage_label(s.issue, Stage::Brief)
        .await
        .unwrap_err();

    assert!(matches!(&error, WriteError::Forge(forge) if *forge == refusal));
    let events = s.bench.events(s.record.id).await;
    let Some(AppEvent::ForgeWriteFailed {
        kind,
        target,
        reason,
    }) = events.last()
    else {
        panic!("no failed event: {events:?}");
    };
    assert_eq!(*kind, WriteKind::StageLabel);
    assert_eq!((target.repo.as_str(), target.number), (REPO, ISSUE));
    assert_eq!(
        reason,
        "GitHub POST /repos/acme/app/x -> 422: forge said no"
    );
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.failed"]
    );
    assert!(
        !s.bench
            .mirrored(ISSUE, "labels")
            .await
            .unwrap()
            .contains("bauherr:stage:brief")
    );
}

#[sqlx::test]
async fn a_comment_on_an_issue_without_a_record_carries_the_disclosure_line(pool: PgPool) {
    let s = setup(pool).await;

    s.bench
        .writer
        .comment_on_issue(s.bench.product(), ISSUE, "The alert fired again.")
        .await
        .unwrap();

    assert_eq!(
        comment_bodies(&s).await,
        [format!("{DISCLOSURE}\n\nThe alert fired again.")]
    );
    assert_eq!(mirrored_comments(&s).await, Vec::<String>::new());
    assert_eq!(s.bench.write_events(s.record.id).await, Vec::<&str>::new());
}
