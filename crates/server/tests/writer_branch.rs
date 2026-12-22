#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::events::{Actor, AppEvent, Closed};
use bauherr_forge::fake::Op;
use bauherr_forge::{ForgeRead, ForgeWrite};
use bauherr_server::forge_io::writer::{
    BranchUpdate, StackBase, WriteError, stack_base_of, stacked_on_record,
};
use bauherr_server::store::events::{NewEvent, append_event};
use bauherr_server::store::records::read_record;
use common::REPO;
use sqlx::PgPool;
use writer_support::{ISSUE, PULL, Setup, pull_request, setup};

async fn update(s: &Setup, retarget: bool) -> Result<BranchUpdate, WriteError> {
    s.bench
        .writer
        .update_pull_request_branch(s.pull, retarget)
        .await
}

#[sqlx::test]
async fn updating_the_branch_merges_the_base_in_and_says_what_happened(pool: PgPool) {
    let s = setup(pool).await;
    let forge = &s.bench.app.forge;

    let current = update(&s, false).await.unwrap();
    assert_eq!(
        current,
        BranchUpdate::Current {
            head_sha: s.sha.clone()
        }
    );

    forge.commit(REPO, "main", "b.txt", "new").unwrap();
    let BranchUpdate::Updated { head_sha } = update(&s, false).await.unwrap() else {
        panic!("the branch was not updated");
    };
    assert_ne!(head_sha, s.sha);
    let pull = forge.get_pull_request(REPO, PULL).await.unwrap();
    assert_eq!(pull.head_sha, head_sha);
    assert_eq!(s.bench.mirrored(PULL, "head_sha").await, Some(head_sha));

    forge.commit(REPO, "main", "a.txt", "theirs").unwrap();
    let conflict = update(&s, false).await.unwrap();
    assert_eq!(
        conflict,
        BranchUpdate::Conflict {
            base: "main".to_owned()
        }
    );
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.done"].repeat(3)
    );
}

/// Pull request 3 from branch `next`, stacked on the branch of pull request 2.
async fn stacked(s: &Setup) -> i64 {
    let forge = &s.bench.app.forge;
    forge.create_branch(REPO, "next", Some("fix")).unwrap();
    forge.commit(REPO, "next", "c.txt", "more").unwrap();
    let new = bauherr_forge::NewPullRequest {
        base: "fix".to_owned(),
        ..pull_request("q", "", "next")
    };
    let pull = forge.open_pull_request(REPO, new).await.unwrap();
    s.bench.sync().await;
    pull.number
}

#[sqlx::test]
async fn retargeting_moves_a_stacked_pull_request_onto_the_default_branch_first(pool: PgPool) {
    let s = setup(pool).await;
    let number = stacked(&s).await;
    let top = s.bench.target(&s.record, number).await;
    let writer = &s.bench.writer;

    writer.update_pull_request_branch(top, true).await.unwrap();

    let pull = s
        .bench
        .app
        .forge
        .get_pull_request(REPO, number)
        .await
        .unwrap();
    assert_eq!(pull.base, "main");
    let calls = s.bench.app.forge.calls();
    let retargets = calls
        .iter()
        .filter(|call| call.op == Op::RetargetPullRequest);
    assert_eq!(retargets.count(), 1);

    writer.update_pull_request_branch(top, true).await.unwrap();
    let calls = s.bench.app.forge.calls();
    let retargets = calls
        .iter()
        .filter(|call| call.op == Op::RetargetPullRequest);
    assert_eq!(retargets.count(), 1);
}

#[sqlx::test]
async fn a_pull_request_on_a_branch_that_is_gone_can_not_be_updated(pool: PgPool) {
    let s = setup(pool).await;
    let new = bauherr_forge::NewPullRequest {
        base: "gone".to_owned(),
        ..pull_request("q", "", "fix")
    };
    let pull = s
        .bench
        .app
        .forge
        .open_pull_request(REPO, new)
        .await
        .unwrap();
    s.bench.sync().await;
    let orphan = s.bench.target(&s.record, pull.number).await;

    let error = s
        .bench
        .writer
        .update_pull_request_branch(orphan, false)
        .await
        .unwrap_err();

    assert!(matches!(error, WriteError::TargetNotFound(_)), "{error:?}");
    assert_eq!(error.to_string(), "acme/app has no branch gone.");
    assert_eq!(
        s.bench.write_events(s.record.id).await,
        ["forge.write.started", "forge.write.failed"]
    );
}

async fn at_ship(s: &Setup, record: i64, pr: i64) {
    sqlx::query("UPDATE records SET pr = $2, stage = 'ship' WHERE id = $1")
        .bind(record)
        .bind(pr)
        .execute(&s.bench.app.pool)
        .await
        .unwrap();
}

#[sqlx::test]
async fn a_stacked_pull_request_knows_its_base_and_the_base_knows_what_waits_on_it(pool: PgPool) {
    let s = setup(pool).await;
    let number = stacked(&s).await;
    let pool = &s.bench.app.pool;
    let mut conn = pool.acquire().await.unwrap();
    let base = |number, open| Some(StackBase { number, open });

    assert_eq!(
        stack_base_of(&mut conn, &s.record, PULL).await.unwrap(),
        None
    );
    let own = stack_base_of(&mut conn, &s.record, number).await.unwrap();
    assert_eq!(own, base(PULL, true));

    s.bench.issues(&["next step"]).await;
    s.bench.sync().await;
    let upper = s.bench.record(number + 1).await;
    at_ship(&s, s.record.id, PULL).await;
    assert_eq!(
        stacked_on_record(pool, &s.record).await.unwrap(),
        Vec::<i64>::new()
    );
    at_ship(&s, upper.id, number).await;
    assert_eq!(
        stacked_on_record(pool, &s.record).await.unwrap(),
        [upper.id]
    );
    let lower = read_record(pool, s.record.id).await.unwrap();
    assert_eq!(
        stacked_on_record(pool, &upper).await.unwrap(),
        Vec::<i64>::new()
    );
    let ticket = stack_base_of(&mut conn, &upper, number).await.unwrap();
    assert_eq!(ticket, base(ISSUE, true));

    let closed = NewEvent {
        event: AppEvent::TicketClosed {
            reason: Closed::Discarded,
            note: None,
        },
        actor: Actor::Owner,
        actor_id: None,
    };
    append_event(pool, lower.id, &closed).await.unwrap();
    let ticket = stack_base_of(&mut conn, &upper, number).await.unwrap();
    assert_eq!(ticket, base(ISSUE, false));
}

#[sqlx::test]
async fn a_merged_base_is_no_longer_open(pool: PgPool) {
    let s = setup(pool).await;
    let number = stacked(&s).await;
    s.bench
        .writer
        .merge_pull_request(s.pull, &s.sha)
        .await
        .unwrap();
    let mut conn = s.bench.app.pool.acquire().await.unwrap();

    let base = stack_base_of(&mut conn, &s.record, number).await.unwrap();

    assert_eq!(
        base,
        Some(StackBase {
            number: PULL,
            open: false
        })
    );
}
