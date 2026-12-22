#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_forge::fake::{Failure, Op};
use bauherr_forge::{ForgeError, ForgeKind, ForgeRead, PullState};
use bauherr_server::clock::Clock;
use bauherr_server::forge_io::limits::{PauseReason, hold_of};
use bauherr_server::forge_io::writer::{WriteError, is_fixable_refusal};
use bauherr_server::state::{Merge, MergeError, MergeTarget};
use chrono::TimeDelta;
use common::{NOW, REPO, at};
use sqlx::PgPool;
use writer_support::{ISSUE, PULL, Setup, failing, github, setup};

fn target(s: &Setup, head_sha: &str) -> MergeTarget {
    MergeTarget {
        record_id: s.record.id,
        repo: REPO.to_owned(),
        pr: PULL,
        head_sha: head_sha.to_owned(),
    }
}

fn merge_calls(s: &Setup) -> usize {
    let calls = s.bench.app.forge.calls();
    calls
        .iter()
        .filter(|call| call.op == Op::MergePullRequest)
        .count()
}

async fn connection_kind(s: &Setup, kind: &str) {
    sqlx::query("UPDATE connections SET kind = $2 WHERE id = $1")
        .bind(s.bench.world.connection)
        .bind(kind)
        .execute(&s.bench.app.pool)
        .await
        .unwrap();
}

#[sqlx::test]
async fn merge_takes_only_the_expected_head_commit(pool: PgPool) {
    let s = setup(pool).await;
    let w = &s.bench.writer;

    let moved = w.merge_pull_request(s.pull, "stale").await.unwrap_err();
    assert!(matches!(moved, WriteError::HeadMoved(_)), "{moved:?}");
    assert_eq!(
        moved.to_string(),
        format!("acme/app#2 head is {}, not stale.", s.sha)
    );
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.failed"]
    );

    let merged = w.merge_pull_request(s.pull, &s.sha).await.unwrap();
    let pull = s
        .bench
        .app
        .forge
        .get_pull_request(REPO, PULL)
        .await
        .unwrap();
    assert_eq!(pull.state, PullState::Merged);
    assert_eq!(pull.merge_sha, Some(merged));
    assert_eq!(
        s.bench.mirrored(PULL, "state").await.as_deref(),
        Some("merged")
    );
    assert_eq!(
        s.bench.mirrored(PULL, "closed_at").await.as_deref(),
        Some("2026-11-19 10:00:00+00")
    );
}

#[sqlx::test]
async fn a_draft_pull_request_is_marked_ready_before_it_merges(pool: PgPool) {
    let s = setup(pool).await;
    s.bench.app.forge.set_draft(REPO, PULL, true).unwrap();

    s.bench
        .writer
        .merge_pull_request(s.pull, &s.sha)
        .await
        .unwrap();

    let merged = s
        .bench
        .app
        .forge
        .get_pull_request(REPO, PULL)
        .await
        .unwrap();
    assert_eq!((merged.state, merged.draft), (PullState::Merged, false));
}

#[sqlx::test]
async fn the_merge_of_the_engine_merges_the_mirrored_pull_request_at_its_head(pool: PgPool) {
    let s = setup(pool).await;

    let sha = s.bench.writer.merge(&target(&s, &s.sha)).await.unwrap();

    let pull = s
        .bench
        .app
        .forge
        .get_pull_request(REPO, PULL)
        .await
        .unwrap();
    assert_eq!((pull.state, pull.merge_sha), (PullState::Merged, Some(sha)));
    assert_eq!(
        s.bench.mirrored(PULL, "state").await.as_deref(),
        Some("merged")
    );
}

#[sqlx::test]
async fn a_merge_that_can_not_be_tried_says_why(pool: PgPool) {
    let s = setup(pool).await;
    let writer = &s.bench.writer;

    let moved = writer.merge(&target(&s, "stale")).await.unwrap_err();
    assert!(is_fixable_refusal(&moved));
    assert_eq!(
        moved.to_string(),
        format!("acme/app#2 head is {}, not stale.", s.sha)
    );

    let unmirrored = MergeTarget {
        pr: 99,
        ..target(&s, &s.sha)
    };
    assert_eq!(
        writer.merge(&unmirrored).await.unwrap_err(),
        MergeError::NotReady(
            "Pull request acme/app#99 is not in the mirror yet: wait for the next sync.".to_owned()
        )
    );

    s.bench.set_product_state("observing").await;
    let observing = writer.merge(&target(&s, &s.sha)).await.unwrap_err();
    assert_eq!(
        observing,
        MergeError::NotReady("Product p is observing: nothing is written to the forge.".to_owned())
    );
    assert!(!is_fixable_refusal(&observing));
    assert_eq!(merge_calls(&s), 0);
}

fn lost_answer(error: ForgeError) -> Failure {
    Failure {
        after_effect: true,
        ..failing(Op::MergePullRequest, error, Some(1))
    }
}

#[sqlx::test]
async fn a_merge_github_answered_with_a_server_error_but_did_counts_as_merged(pool: PgPool) {
    let s = setup(pool).await;
    let forge = &s.bench.app.forge;
    forge.fail(lost_answer(github("PUT", 502, "Bad Gateway")));

    let sha = s.bench.writer.merge(&target(&s, &s.sha)).await.unwrap();

    let pull = forge.get_pull_request(REPO, PULL).await.unwrap();
    assert_eq!(pull.merge_sha, Some(sha));
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.done"]
    );
    let now = at(NOW);
    let held = hold_of(&s.bench.app.pool, s.bench.world.connection, now).await;
    assert_eq!(held.unwrap(), None);
}

#[sqlx::test]
async fn a_merge_still_in_progress_is_pending_and_merges_on_the_next_try(pool: PgPool) {
    let s = setup(pool).await;
    let busy = github("PUT", 405, "Merge already in progress").into_merge_refusal();
    s.bench
        .app
        .forge
        .fail(failing(Op::MergePullRequest, busy, Some(1)));
    let writer = &s.bench.writer;

    let pending = writer.merge(&target(&s, &s.sha)).await.unwrap_err();
    assert!(
        matches!(&pending, MergeError::Forge(ForgeError::MergePending { message })
            if message.contains("Merge already in progress")),
        "{pending:?}"
    );
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.failed"]
    );

    writer.merge(&target(&s, &s.sha)).await.unwrap();
    assert_eq!(merge_calls(&s), 2);
}

#[sqlx::test]
async fn any_other_refusal_of_the_merge_is_passed_on_as_it_is(pool: PgPool) {
    let s = setup(pool).await;
    let refusals = [
        github("PUT", 422, "At least 1 approving review is required").into_merge_refusal(),
        github("PUT", 405, "Head branch is out of date").into_merge_refusal(),
        github("PUT", 404, "Not Found"),
    ];
    for refusal in refusals {
        s.bench
            .app
            .forge
            .fail(failing(Op::MergePullRequest, refusal.clone(), Some(1)));
        let error = s.bench.writer.merge(&target(&s, &s.sha)).await.unwrap_err();
        assert_eq!(error, MergeError::Forge(refusal));
    }
}

#[sqlx::test]
async fn only_github_merges_are_read_again(pool: PgPool) {
    let s = setup(pool).await;
    connection_kind(&s, "gitlab").await;
    let lost = github("PUT", 502, "Bad Gateway");
    s.bench.app.forge.fail(lost_answer(lost.clone()));

    let error = s.bench.writer.merge(&target(&s, &s.sha)).await.unwrap_err();
    assert_eq!(error, MergeError::Forge(lost));

    let pending = ForgeError::MergePending {
        message: "GitLab is still merging".to_owned(),
    };
    s.bench.app.clock.advance(TimeDelta::minutes(3));
    s.bench
        .app
        .forge
        .fail(failing(Op::MergePullRequest, pending, Some(1)));
    let error = s.bench.writer.merge(&target(&s, &s.sha)).await.unwrap_err();
    assert_eq!(
        error,
        MergeError::NotReady("GitLab is still merging".to_owned())
    );
}

#[test]
fn a_refusal_is_fixable_when_it_names_a_stale_or_conflicting_branch() {
    let refused = |status: u16, detail: &str| {
        MergeError::Forge(github("PUT", status, detail).into_merge_refusal())
    };
    let cases = [
        (
            refused(
                405,
                "Head branch is out of date. Review and try the merge again.",
            ),
            true,
        ),
        (refused(405, "Pull Request is not mergeable"), true),
        (refused(409, "Head branch was modified"), true),
        (refused(409, "SHA does not match"), true),
        (refused(422, "This branch is 2 commits behind main"), true),
        (
            MergeError::Forge(ForgeError::merge_refused(
                "merge commit cannot be cleanly created",
            )),
            true,
        ),
        (
            MergeError::NotReady("the branch has a Conflict".to_owned()),
            true,
        ),
        (
            refused(405, "At least 1 approving review is required"),
            false,
        ),
        (refused(422, "the check left the others behindhand"), false),
        (MergeError::Forge(github("PUT", 404, "Not Found")), false),
    ];
    for (error, fixable) in cases {
        assert_eq!(is_fixable_refusal(&error), fixable, "{error}");
    }
}

fn rate_limited(reset_in: TimeDelta) -> ForgeError {
    let reset_at = at(NOW) + reset_in;
    ForgeError::rate_limited(ForgeKind::Github, "PUT", "/x", 403, 60_000, reset_at)
}

#[sqlx::test]
async fn a_forge_answer_of_a_used_up_limit_or_an_outage_holds_the_connection(pool: PgPool) {
    let s = setup(pool).await;
    let (pool, connection) = (&s.bench.app.pool, s.bench.world.connection);
    let (writer, forge, clock) = (&s.bench.writer, &s.bench.app.forge, &s.bench.app.clock);

    forge.fail(failing(
        Op::CommentOnIssue,
        github("POST", 422, "no"),
        Some(1),
    ));
    writer.post_question(s.issue, "why?").await.unwrap_err();
    assert_eq!(hold_of(pool, connection, clock.now()).await.unwrap(), None);

    forge.fail(failing(
        Op::CommentOnIssue,
        github("POST", 503, "down"),
        Some(1),
    ));
    writer.post_question(s.issue, "why?").await.unwrap_err();
    let outage = hold_of(pool, connection, clock.now())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (outage.reason, outage.until),
        (PauseReason::Outage, at(NOW) + TimeDelta::minutes(2))
    );

    clock.advance(TimeDelta::minutes(3));
    forge.fail(failing(
        Op::MergePullRequest,
        rate_limited(TimeDelta::minutes(30)),
        Some(1),
    ));
    let limited = writer.merge(&target(&s, &s.sha)).await.unwrap_err();
    assert!(matches!(
        limited,
        MergeError::Forge(ForgeError::RateLimited { .. })
    ));
    let hold = hold_of(pool, connection, clock.now())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (hold.reason, hold.until),
        (PauseReason::RateLimit, at(NOW) + TimeDelta::minutes(30))
    );

    let waiting = writer.merge(&target(&s, &s.sha)).await.unwrap_err();
    assert_eq!(
        waiting,
        MergeError::Forge(ForgeError::MergePending {
            message: hold.message
        })
    );
    assert_eq!(merge_calls(&s), 1);
}

#[sqlx::test]
async fn a_write_without_a_record_holds_the_connection_too(pool: PgPool) {
    let s = setup(pool).await;
    s.bench.app.forge.fail(failing(
        Op::CommentOnIssue,
        rate_limited(TimeDelta::minutes(5)),
        Some(1),
    ));
    let (writer, at) = (&s.bench.writer, s.bench.product());

    let limited = writer.comment_on_issue(at, ISSUE, "again").await;
    assert!(matches!(
        limited,
        Err(WriteError::Forge(ForgeError::RateLimited { .. }))
    ));
    let held = writer.comment_on_issue(at, ISSUE, "again").await;
    assert!(matches!(held, Err(WriteError::Held(_))), "{held:?}");
}
