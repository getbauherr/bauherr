use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_server::runs::leases::{Enqueued, NewRun, enqueue, release};
use bauherr_server::store::runs::RunStatus;
use sqlx::PgPool;

use crate::common::World;
use crate::support::{fresh, refusal, until_blocked};
use crate::{BUILD, claim_builder, queued, t0};

#[sqlx::test]
async fn a_record_has_one_live_run_and_asking_again_answers_it(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;
    let mut conn = pool.acquire().await.unwrap();

    let first = enqueue(&mut conn, record, &BUILD).await.unwrap();
    let second = enqueue(&mut conn, record, &BUILD).await.unwrap();

    let Enqueued::Created(run) = first else {
        panic!("not created");
    };
    assert_eq!(second, Enqueued::Existing(run.clone()));
    assert_eq!(
        (run.record_id, run.stage, run.role, run.status, run.attempt),
        (record, Stage::Build, Role::Builder, RunStatus::Queued, 0)
    );
    assert_eq!(
        (
            run.steps.len(),
            run.result.is_null(),
            run.fingerprint.as_str()
        ),
        (0, true, "fp1")
    );
    let others = [
        NewRun {
            fingerprint: "fp2",
            ..BUILD
        },
        NewRun {
            stage: Stage::Verify,
            ..BUILD
        },
    ];
    for other in others {
        assert_eq!(
            refusal(enqueue(&mut conn, record, &other).await),
            format!(
                "RunConflict: Record {record} has a live run for another stage or version: release it first."
            )
        );
    }
    assert_eq!(
        refusal(enqueue(&mut conn, 987_654, &BUILD).await),
        "RecordNotFound: Record 987654 does not exist: check the id."
    );
}

#[sqlx::test]
async fn a_new_run_is_queued_once_the_earlier_one_is_released(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (record, run) = queued(&pool, &world, 1001).await;
    let claimed = claim_builder(&pool, &world, t0()).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    release(&mut conn, run.id, claimed.token.expose(), t0())
        .await
        .unwrap();

    let again = enqueue(
        &mut conn,
        record,
        &NewRun {
            fingerprint: "fp2",
            ..BUILD
        },
    )
    .await
    .unwrap();

    assert!(matches!(again, Enqueued::Created(next) if next.id != run.id));
}

#[sqlx::test]
async fn a_request_that_races_another_for_the_same_record_sees_the_run_that_won(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let cases = [
        (1001, "fp1", true),
        (1002, "fp2", true),
        (1003, "fp2", false),
    ];
    for (number, fingerprint, first_commits) in cases {
        let record = fresh(&pool, &world, number).await.id;
        let mut first = pool.begin().await.unwrap();
        let Enqueued::Created(won) = enqueue(&mut first, record, &BUILD).await.unwrap() else {
            panic!("not created");
        };
        let second = tokio::spawn({
            let pool = pool.clone();
            async move {
                let mut conn = pool.acquire().await.unwrap();
                enqueue(
                    &mut conn,
                    record,
                    &NewRun {
                        fingerprint,
                        ..BUILD
                    },
                )
                .await
            }
        });

        until_blocked(&pool).await;
        if first_commits {
            first.commit().await.unwrap();
        } else {
            first.rollback().await.unwrap();
        }

        let second = second.await.unwrap();
        match (fingerprint, first_commits) {
            ("fp1", _) => assert_eq!(second.unwrap(), Enqueued::Existing(won)),
            (_, true) => assert_eq!(
                refusal(second),
                format!(
                    "RunConflict: Record {record} has a live run for another stage or version: release it first."
                )
            ),
            (_, false) => assert!(
                matches!(second.unwrap(), Enqueued::Created(run) if run.fingerprint == "fp2")
            ),
        }
        let live: i64 = sqlx::query_scalar("SELECT count(*) FROM stage_runs WHERE record_id = $1")
            .bind(record)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(live, 1, "{number}");
    }
}
