#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty
)]

mod common;
mod views_support;

use bauherr_core::insights::figures::{FIGURE_KEYS, FigureKey};
use bauherr_core::insights::outliers::TicketMetric;
use bauherr_core::insights::range::Range;
use bauherr_server::insights::{FigureFilter, load_range_report};
use chrono::{DateTime, Duration, TimeDelta, Utc};
use common::{NOW, TestApp, at, event};
use serde_json::json;
use sqlx::PgPool;
use views_support::{Seeded, Spec, record, seed};

fn ago(days: i64) -> DateTime<Utc> {
    at(NOW) - Duration::days(days)
}

#[derive(Clone, Default)]
struct Sample {
    done_at: Option<DateTime<Utc>>,
    started_minutes_before: Option<i64>,
    rounds: usize,
    send_backs: usize,
    questions: usize,
    runs: Vec<(&'static str, Option<f64>)>,
    findings: Vec<&'static str>,
    other_product: bool,
}

fn sample(days: i64) -> Sample {
    Sample {
        done_at: Some(ago(days)),
        ..Sample::default()
    }
}

fn event_types(sample: &Sample) -> Vec<&'static str> {
    let mut types = vec!["intake.accepted"];
    types.extend(std::iter::repeat_n("verify.changes", sample.rounds));
    types.extend(std::iter::repeat_n("question.asked", sample.questions));
    for _ in 0..sample.send_backs {
        types.extend(["result.sent-back", "result.accepted"]);
    }
    if sample.send_backs == 0 {
        types.push("result.accepted");
    }
    types
}

async fn seed_ticket(app: &TestApp, world: &Seeded, number: i32, sample: &Sample) {
    let spec = Spec::new(number, "done", "nobody");
    let spec = if sample.other_product {
        spec.product(world.other_product, "acme/other")
    } else {
        spec
    };
    let id = record(&app.pool, &world.alpha, spec).await;
    let types = event_types(sample);
    let end = sample.done_at.unwrap();
    let begin = end - TimeDelta::minutes(sample.started_minutes_before.unwrap_or(60));
    let span = (end - begin).num_milliseconds() as f64;
    let step = span / (types.len().saturating_sub(1).max(1)) as f64;
    for (index, kind) in types.iter().enumerate() {
        let when = if index == types.len() - 1 {
            end
        } else {
            begin + TimeDelta::milliseconds((step * index as f64).round() as i64)
        };
        event(
            &app.pool,
            world.alpha.workspace,
            id,
            when,
            kind,
            "factory",
            &json!({}),
        )
        .await;
    }
    for (index, (status, cost)) in sample.runs.iter().enumerate() {
        sqlx::query(
            "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, steps, \
               cost_micro_usd, cost_source, created_at, updated_at) \
             VALUES ($1, $2, 'build', 'builder', $3, $4, '[]'::jsonb, $5, $6, $7, $7)",
        )
        .bind(world.alpha.workspace)
        .bind(id)
        .bind(status)
        .bind(format!("fp-{id}-{index}"))
        .bind(cost.map(|usd| (usd * 1_000_000.0).round() as i64))
        .bind(cost.map(|_| "gateway"))
        .bind(end)
        .execute(&app.pool)
        .await
        .unwrap();
    }
    let findings: Vec<_> = sample
        .findings
        .iter()
        .enumerate()
        .map(|(index, axis)| json!({ "id": format!("f{}", index + 1), "axis": axis }))
        .collect();
    sqlx::query("UPDATE records SET data = jsonb_set(data, '{findings}', $2::jsonb) WHERE id = $1")
        .bind(id)
        .bind(json!(findings))
        .execute(&app.pool)
        .await
        .unwrap();
}

fn six() -> Vec<Sample> {
    vec![
        Sample {
            started_minutes_before: Some(120),
            rounds: 1,
            runs: vec![("submitted", Some(1.5)), ("failed", None)],
            findings: vec!["spec", "spec"],
            ..sample(1)
        },
        Sample {
            started_minutes_before: Some(60),
            rounds: 1,
            send_backs: 1,
            questions: 1,
            runs: vec![("submitted", Some(2.0))],
            findings: vec!["security"],
            ..sample(2)
        },
        Sample {
            started_minutes_before: Some(180),
            runs: vec![("failed", None), ("failed", Some(0.5))],
            ..sample(3)
        },
        Sample {
            started_minutes_before: Some(30),
            rounds: 2,
            questions: 2,
            runs: vec![("submitted", Some(1.0))],
            findings: vec!["standards", "spec"],
            ..sample(4)
        },
        Sample {
            started_minutes_before: Some(90),
            rounds: 1,
            send_backs: 2,
            findings: vec!["standards"],
            ..sample(5)
        },
        Sample {
            started_minutes_before: Some(240),
            rounds: 1,
            runs: vec![("submitted", Some(0.25))],
            findings: vec!["security", "security", "spec"],
            ..sample(6)
        },
    ]
}

fn before() -> Vec<Sample> {
    vec![
        Sample {
            rounds: 1,
            runs: vec![("submitted", Some(1.0))],
            ..sample(12)
        },
        Sample {
            rounds: 3,
            send_backs: 1,
            runs: vec![("submitted", Some(3.0))],
            findings: vec!["spec"],
            ..sample(15)
        },
    ]
}

async fn seed_all(app: &TestApp, world: &Seeded, samples: Vec<Sample>) {
    for (index, sample) in samples.iter().enumerate() {
        seed_ticket(app, world, 5000 + i32::try_from(index).unwrap(), sample).await;
    }
}

async fn base(app: &TestApp) -> Seeded {
    let world = seed(app).await;
    sqlx::query("DELETE FROM records WHERE id = $1")
        .bind(world.tickets.done)
        .execute(&app.pool)
        .await
        .unwrap();
    let mut samples = six();
    samples.extend(before());
    samples.push(Sample {
        rounds: 9,
        other_product: true,
        ..sample(1)
    });
    samples.push(Sample {
        rounds: 9,
        done_at: Some(at(NOW)),
        ..Sample::default()
    });
    samples.push(Sample {
        rounds: 9,
        done_at: Some(ago(-1)),
        ..Sample::default()
    });
    seed_all(app, &world, samples).await;
    world
}

fn filter(world: &Seeded, product: Option<i64>, range: Range) -> FigureFilter {
    FigureFilter {
        workspace: world.alpha.workspace,
        product,
        range,
    }
}

fn last_ten_days() -> Range {
    Range {
        from: ago(10),
        to: at(NOW),
    }
}

#[sqlx::test]
async fn six_sample_tickets_match_a_hand_count(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = base(&app).await;
    let mut db = app.pool.acquire().await.unwrap();
    let report = load_range_report(
        &mut db,
        &filter(&world, Some(world.alpha.product), last_ten_days()),
    )
    .await
    .unwrap();
    let value = |key: FigureKey| {
        let at = FIGURE_KEYS.iter().position(|other| *other == key).unwrap();
        report.figures[at]
    };
    let expected = [
        (FigureKey::TicketsAccepted, 6.0),
        (FigureKey::FirstTryShare, 4.0 / 6.0),
        (FigureKey::SendBacks, 3.0),
        (FigureKey::VerifyRoundsPerTicket, 1.0),
        (FigureKey::FailedRuns, 3.0),
        (FigureKey::Questions, 3.0),
        (FigureKey::SecondsToAccepted, 105.0 * 60.0),
        (FigureKey::CostUsd, 5.25),
        (FigureKey::FindingsSpec, 4.0),
        (FigureKey::FindingsStandards, 2.0),
        (FigureKey::FindingsSecurity, 3.0),
        (FigureKey::CorrectionsCameBack, 1.0),
    ];
    for (key, wanted) in expected {
        let got = value(key).value.unwrap_or(f64::NAN);
        assert!((got - wanted).abs() < 1e-9, "{key:?}: {got} != {wanted}");
    }
    let previous = |key: FigureKey| value(key).previous.unwrap();
    assert_eq!(previous(FigureKey::TicketsAccepted), 2.0);
    assert_eq!(previous(FigureKey::SendBacks), 1.0);
    assert_eq!(previous(FigureKey::VerifyRoundsPerTicket), 2.0);
    assert_eq!(previous(FigureKey::FirstTryShare), 0.5);
    assert_eq!(previous(FigureKey::CostUsd), 4.0);
    assert_eq!(previous(FigureKey::FindingsSpec), 1.0);
    assert_eq!(previous(FigureKey::CorrectionsCameBack), 2.0);
}

#[sqlx::test]
async fn a_range_counts_every_product_unless_one_is_named(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = base(&app).await;
    let mut db = app.pool.acquire().await.unwrap();
    let all = load_range_report(&mut db, &filter(&world, None, last_ten_days()))
        .await
        .unwrap();
    assert_eq!(all.tickets.len(), 7);
    let second = load_range_report(
        &mut db,
        &filter(&world, Some(world.other_product), last_ten_days()),
    )
    .await
    .unwrap();
    assert_eq!(second.tickets.len(), 1);
    let beta = FigureFilter {
        workspace: world.beta.workspace,
        ..filter(&world, None, last_ten_days())
    };
    assert!(
        load_range_report(&mut db, &beta)
            .await
            .unwrap()
            .tickets
            .is_empty()
    );
}

#[sqlx::test]
async fn the_first_range_has_no_previous_and_an_empty_one_has_no_value(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = base(&app).await;
    let mut db = app.pool.acquire().await.unwrap();
    let first = Range {
        from: ago(20),
        to: ago(10),
    };
    let report = load_range_report(&mut db, &filter(&world, Some(world.alpha.product), first))
        .await
        .unwrap();
    assert_eq!(report.tickets.len(), 2);
    assert!(
        report
            .figures
            .iter()
            .all(|figure| figure.previous.is_none())
    );
    assert_eq!(report.figures[0].value, Some(2.0));

    let empty = Range {
        from: ago(90),
        to: ago(80),
    };
    let none = load_range_report(&mut db, &filter(&world, Some(world.alpha.product), empty))
        .await
        .unwrap();
    assert_eq!(none.figures[0].value, Some(0.0));
    assert_eq!(none.figures[1].value, None);
    assert_eq!(none.figures[6].value, None);
}

#[sqlx::test]
async fn the_report_names_what_is_far_off_the_earlier_ranges(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = base(&app).await;
    let mut db = app.pool.acquire().await.unwrap();
    let first = load_range_report(
        &mut db,
        &filter(&world, Some(world.alpha.product), last_ten_days()),
    )
    .await
    .unwrap();
    assert!(first.far_off_tickets.is_empty());
    let again = load_range_report(
        &mut db,
        &filter(&world, Some(world.alpha.product), last_ten_days()),
    )
    .await
    .unwrap();
    assert_eq!(first.far_off_figures, again.far_off_figures);
    assert_eq!(
        first.far_off_figures,
        [
            FigureKey::TicketsAccepted,
            FigureKey::SendBacks,
            FigureKey::FindingsSpec
        ]
    );

    let mut more: Vec<Sample> = [99, 98, 97, 96, 95]
        .into_iter()
        .map(|days| Sample {
            rounds: 1,
            ..sample(days)
        })
        .collect();
    more.push(Sample {
        rounds: 6,
        ..sample(94)
    });
    more.extend([107, 106].into_iter().map(|days| Sample {
        rounds: 1,
        ..sample(days)
    }));
    for (index, extra) in more.iter().enumerate() {
        seed_ticket(&app, &world, 6000 + i32::try_from(index).unwrap(), extra).await;
    }
    let week = Range {
        from: ago(100),
        to: ago(93),
    };
    let report = load_range_report(&mut db, &filter(&world, Some(world.alpha.product), week))
        .await
        .unwrap();
    assert_eq!(report.far_off_tickets.len(), 1);
    let ticket = report.far_off_tickets[0];
    assert_eq!(
        (ticket.metric, ticket.value, ticket.limit),
        (TicketMetric::VerifyRounds, 6, 2)
    );
    assert!(report.far_off_figures.contains(&FigureKey::TicketsAccepted));
}
