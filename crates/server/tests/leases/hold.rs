use bauherr_core::events::Stage;
use bauherr_core::runs::steps::{CheckStatus, CriteriaChecks, StepInput};
use bauherr_server::runs::leases::{
    EXPIRY_REASON, Expired, Heartbeat, LEASE, authorize, expire, heartbeat, release, release_live,
};
use bauherr_server::store::StoreError;
use bauherr_server::store::records::{WaitingOn, set_projection};
use bauherr_server::store::runs::{Run, RunStatus, read_run};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use crate::common::World;
use crate::support::refusal;
use crate::{claim_builder, claimed, later, queued, status_of, t0};

fn step(text: &str) -> StepInput {
    StepInput::Text(text.to_owned())
}

async fn beat(
    pool: &PgPool,
    run: i64,
    token: &str,
    now: DateTime<Utc>,
    step: Option<&StepInput>,
) -> Result<Run, StoreError> {
    let mut conn = pool.acquire().await.unwrap();
    heartbeat(
        &mut conn,
        run,
        token,
        Heartbeat {
            now,
            step,
            criteria: None,
        },
    )
    .await
}

fn ticks(pairs: &[(&str, &str)]) -> CriteriaChecks {
    pairs
        .iter()
        .map(|(id, status)| ((*id).to_owned(), CheckStatus::from_word(status).unwrap()))
        .collect()
}

fn checks(pairs: &[(&str, &str)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(id, status)| ((*id).to_owned(), json!(status)))
        .collect()
}

#[sqlx::test]
async fn a_heartbeat_extends_the_lease_and_notes_the_step(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;
    let reading = step("reading");

    let first = beat(
        &pool,
        held.run.id,
        held.token.expose(),
        later(60_000),
        Some(&reading),
    )
    .await
    .unwrap();
    let plain = beat(
        &pool,
        held.run.id,
        held.token.expose(),
        later(120_000),
        None,
    )
    .await
    .unwrap();

    assert_eq!(first.lease_expires_at, Some(later(60_000) + LEASE));
    assert_eq!(
        first.steps,
        [json!({ "at": "2026-11-19T10:01:00.000Z", "text": "reading" })]
    );
    assert_eq!(plain.lease_expires_at, Some(later(120_000) + LEASE));
    assert_eq!(plain.steps, first.steps);
}

#[sqlx::test]
async fn a_heartbeat_lays_its_criterion_checks_over_the_stored_ones(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(held.run.criteria_checks, Map::new());

    for ticked in [
        ticks(&[("c1", "met"), ("c2", "open")]),
        ticks(&[("c2", "met"), ("c3", "open")]),
    ] {
        let now = Heartbeat {
            now: t0(),
            step: None,
            criteria: Some(&ticked),
        };
        heartbeat(&mut conn, held.run.id, held.token.expose(), now)
            .await
            .unwrap();
    }

    let run = read_run(&pool, held.run.id).await.unwrap();
    assert_eq!(
        run.criteria_checks,
        checks(&[("c1", "met"), ("c2", "met"), ("c3", "open")])
    );
}

#[sqlx::test]
async fn a_run_keeps_its_newest_50_steps(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;

    for n in 1..=52 {
        let noted = step(&format!("s{n}"));
        beat(
            &pool,
            held.run.id,
            held.token.expose(),
            later(n),
            Some(&noted),
        )
        .await
        .unwrap();
    }

    let steps = read_run(&pool, held.run.id).await.unwrap().steps;
    assert_eq!(steps.len(), 50);
    assert_eq!(
        (&steps[0]["text"], &steps[49]["text"]),
        (&json!("s3"), &json!("s52"))
    );
}

#[sqlx::test]
async fn a_wrong_token_is_refused_and_leaves_the_run_alone(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;
    let (_, other) = claimed(&pool, &world, 1002).await;
    let run = held.run.id;
    let sentence = format!(
        "WrongLeaseToken: The lease token does not belong to run {run}: use the token next_work returned."
    );
    let mut conn = pool.acquire().await.unwrap();

    for token in ["nope", other.token.expose()] {
        let noted = step("x");
        assert_eq!(
            refusal(beat(&pool, run, token, later(5), Some(&noted)).await),
            sentence
        );
        assert_eq!(
            refusal(release(&mut conn, run, token, t0()).await),
            sentence
        );
        assert_eq!(refusal(authorize(&mut conn, run, token).await), sentence);
    }

    assert_eq!(read_run(&pool, run).await.unwrap(), held.run);
}

#[sqlx::test]
async fn the_token_holds_the_run_even_past_the_lease_until_it_is_expired(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;
    let mut conn = pool.acquire().await.unwrap();

    assert_eq!(
        authorize(&mut conn, held.run.id, held.token.expose())
            .await
            .unwrap(),
        held.run
    );
    let late = beat(
        &pool,
        held.run.id,
        held.token.expose(),
        t0() + LEASE * 2,
        None,
    )
    .await
    .unwrap();

    assert_eq!(late.lease_expires_at, Some(t0() + LEASE * 3));
}

#[sqlx::test]
async fn a_run_that_is_not_claimed_tells_its_agent_to_stop(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (record, run) = queued(&pool, &world, 1001).await;
    let run = run.id;
    let mut conn = pool.acquire().await.unwrap();
    let stop = |status: &str| {
        format!("RunNotClaimed: Run {run} is {status}, not claimed: stop working on it.")
    };

    assert_eq!(
        refusal(beat(&pool, run, "x", t0(), None).await),
        stop("queued")
    );
    let held = claim_builder(&pool, &world, t0()).await.unwrap();
    let released = release(&mut conn, run, held.token.expose(), later(7))
        .await
        .unwrap();
    assert_eq!(released.status, RunStatus::Released);
    let finished: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT finished_at FROM stage_runs WHERE id = $1")
            .bind(run)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(finished, Some(later(7)));

    assert_eq!(
        refusal(beat(&pool, run, held.token.expose(), t0(), None).await),
        stop("released")
    );
    assert_eq!(
        refusal(release(&mut conn, run, held.token.expose(), t0()).await),
        stop("released")
    );
    assert_eq!(
        refusal(authorize(&mut conn, run, held.token.expose()).await),
        stop("released")
    );

    set_projection(&pool, record, Stage::Brief, WaitingOn::Agents)
        .await
        .unwrap();
    assert_eq!(
        refusal(beat(&pool, run, held.token.expose(), t0(), None).await),
        format!(
            "RunNotClaimed: Run {run} was ended: the ticket went back to Brief. Stop working on it."
        )
    );
    assert_eq!(
        refusal(authorize(&mut conn, 987_654, "x").await),
        "RunNotFound: Run 987654 does not exist: check the id."
    );
}

#[sqlx::test]
async fn a_brief_run_that_ended_while_the_ticket_is_at_brief_reads_as_ended_only(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (record, run) = queued(&pool, &world, 1001).await;
    sqlx::query("UPDATE stage_runs SET stage = 'brief' WHERE id = $1")
        .bind(run.id)
        .execute(&pool)
        .await
        .unwrap();
    set_projection(&pool, record, Stage::Brief, WaitingOn::Agents)
        .await
        .unwrap();

    assert_eq!(
        refusal(beat(&pool, run.id, "x", t0(), None).await),
        format!(
            "RunNotClaimed: Run {} is queued, not claimed: stop working on it.",
            run.id
        )
    );
}

#[sqlx::test]
async fn only_claimed_runs_whose_lease_ran_out_expire(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (record, a) = queued(&pool, &world, 1001).await;
    let (_, b) = queued(&pool, &world, 1002).await;
    let (_, c) = queued(&pool, &world, 1003).await;
    let first = claim_builder(&pool, &world, t0()).await.unwrap();
    claim_builder(&pool, &world, later(20 * 60_000))
        .await
        .unwrap();
    assert_eq!(first.run.id, a.id);

    assert_eq!(expire(&pool, t0() + LEASE).await.unwrap(), []);
    let expired = expire(&pool, later(LEASE.num_milliseconds() + 1))
        .await
        .unwrap();

    assert_eq!(
        expired,
        [Expired {
            run_id: a.id,
            record_id: record,
            stage: Stage::Build
        }]
    );
    let gone = read_run(&pool, a.id).await.unwrap();
    assert_eq!(
        (gone.status, gone.error.as_deref()),
        (RunStatus::Expired, Some("no heartbeat for 30 minutes"))
    );
    assert_eq!(EXPIRY_REASON, "no heartbeat for 30 minutes");
    assert_eq!(status_of(&pool, b.id).await, RunStatus::Claimed);
    assert_eq!(status_of(&pool, c.id).await, RunStatus::Queued);
    assert_eq!(
        refusal(beat(&pool, a.id, first.token.expose(), t0(), None).await),
        format!(
            "RunNotClaimed: Run {} is expired, not claimed: stop working on it.",
            a.id
        )
    );
}

#[sqlx::test]
async fn of_the_runs_of_one_session_only_the_silent_one_expires(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut held = Vec::new();
    for number in 1001..1004 {
        held.push(claimed(&pool, &world, number).await.1);
    }
    let before_the_end = later(LEASE.num_milliseconds() - 60_000);
    for alive in &held[..2] {
        beat(
            &pool,
            alive.run.id,
            alive.token.expose(),
            before_the_end,
            None,
        )
        .await
        .unwrap();
    }

    let expired = expire(&pool, later(LEASE.num_milliseconds() + 1000))
        .await
        .unwrap();

    assert_eq!(
        expired.iter().map(|run| run.run_id).collect::<Vec<_>>(),
        [held[2].run.id]
    );
    let mut statuses = Vec::new();
    for run in &held {
        statuses.push(status_of(&pool, run.run.id).await);
    }
    assert_eq!(
        statuses,
        [RunStatus::Claimed, RunStatus::Claimed, RunStatus::Expired]
    );
}

#[sqlx::test]
async fn the_live_run_of_a_record_is_released_without_a_token(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (working, held) = claimed(&pool, &world, 1001).await;
    let (waiting, queued_run) = queued(&pool, &world, 1002).await;
    let (untouched, other) = queued(&pool, &world, 1003).await;

    assert_eq!(
        release_live(&pool, working, later(5), Some(Stage::Verify))
            .await
            .unwrap(),
        []
    );
    let mut ended = release_live(&pool, waiting, later(5), None).await.unwrap();
    ended.extend(
        release_live(&pool, working, later(5), Some(Stage::Build))
            .await
            .unwrap(),
    );

    let seen: Vec<_> = ended
        .iter()
        .map(|run| (run.id, run.record_id, run.status))
        .collect();
    assert_eq!(
        seen,
        [
            (queued_run.id, waiting, RunStatus::Released),
            (held.run.id, working, RunStatus::Released)
        ]
    );
    assert_eq!(
        release_live(&pool, working, later(6), None).await.unwrap(),
        []
    );
    assert_eq!(status_of(&pool, other.id).await, RunStatus::Queued);
    assert_eq!(
        refusal(beat(&pool, held.run.id, held.token.expose(), later(7), None).await),
        format!(
            "RunNotClaimed: Run {} is released, not claimed: stop working on it.",
            held.run.id
        )
    );
    assert_eq!(
        claim_builder(&pool, &world, later(8))
            .await
            .map(|next| next.run.record_id),
        Some(untouched)
    );
}
