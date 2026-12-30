//! Finished Tickets with a past: the figures of the Insights page and one Retro.

use anyhow::Context;
use bauherr_core::insights::range::Range;
use bauherr_core::record::schema::RecordType;
use bauherr_core::retro::prompt::MessageRole;
use bauherr_core::retro::schema::{Parts, Proposal};
use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::db::{CURSOR, Db, Mirror, titled};
use super::engine::Rig;
use crate::retro::opening::build_opening;
use crate::retro::store::{NewRetro, add_message, create_retro, load_retro, save_agreed};
use crate::store::events::{NewEvent, append_event};

struct Run {
    stage: &'static str,
    role: &'static str,
    created: i64,
    started: i64,
    finished: i64,
    cost_micro_usd: Option<i64>,
}

struct Shape {
    number: i64,
    title: &'static str,
    done_days_ago: i64,
    /// Minute after the start, event type and data.
    events: Vec<(i64, &'static str, Value)>,
    runs: Vec<Run>,
}

fn run(stage: &'static str, role: &'static str, at: [i64; 3], cost_micro_usd: Option<i64>) -> Run {
    let [created, started, finished] = at;
    Run {
        stage,
        role,
        created,
        started,
        finished,
        cost_micro_usd,
    }
}

fn shipped(accepted: i64, later: i64) -> Vec<(i64, &'static str, Value)> {
    let patch = json!({ "runId": "1", "patchId": "p1", "headSha": "abc", "pr": 5 });
    vec![
        (60 + later, "build.submitted", patch),
        (
            70 + later,
            "verify.passed",
            json!({ "runId": "2", "patchId": "p1", "headSha": "abc" }),
        ),
        (71 + later, "ship.merged", json!({ "sha": "m1" })),
        (accepted + later, "result.accepted", json!({})),
    ]
}

fn ruled() -> Vec<(i64, &'static str, Value)> {
    vec![
        (5, "intake.accepted", json!({})),
        (5, "brief.approved", json!({ "by": "rule" })),
    ]
}

fn insight_shapes() -> Vec<Shape> {
    let first = [
        (6, "intake.accepted", json!({})),
        (20, "brief.submitted", json!({ "runId": "1" })),
        (50, "brief.approved", json!({ "by": "owner" })),
    ];
    let second = [
        (10, "intake.accepted", json!({})),
        (10, "brief.approved", json!({ "by": "rule" })),
    ];
    let again = [
        (
            100,
            "result.sent-back",
            json!({ "note": "The year is still wrong." }),
        ),
        (
            160,
            "build.submitted",
            json!({ "runId": "3", "patchId": "p2", "headSha": "def", "pr": 5 }),
        ),
        (
            170,
            "verify.passed",
            json!({ "runId": "4", "patchId": "p2", "headSha": "def" }),
        ),
        (171, "ship.merged", json!({ "sha": "m2" })),
        (240, "result.accepted", json!({})),
    ];
    vec![
        Shape {
            number: 1,
            title: "Add target-year check",
            done_days_ago: 2,
            events: first.into_iter().chain(shipped(200, 100)).collect(),
            runs: vec![
                run("intake", "builder", [0, 2, 6], Some(400_000)),
                run("brief", "builder", [6, 8, 20], Some(1_300_000)),
                run("build", "builder", [50, 55, 155], Some(2_500_000)),
                run("verify", "reviewer", [160, 161, 171], Some(1_100_000)),
                run("verify", "verifier", [172, 173, 183], Some(1_500_000)),
            ],
        },
        Shape {
            number: 2,
            title: "Fix date format",
            done_days_ago: 5,
            events: second
                .into_iter()
                .chain(shipped(90, 0))
                .chain(again)
                .collect(),
            runs: vec![
                run("build", "builder", [10, 12, 60], Some(2_200_000)),
                run("build", "builder", [101, 103, 160], Some(1_800_000)),
                run("verify", "verifier", [161, 162, 170], Some(600_000)),
            ],
        },
        Shape {
            number: 3,
            title: "Import skips empty rows",
            done_days_ago: 12,
            events: ruled().into_iter().chain(shipped(120, 0)).collect(),
            runs: vec![run("build", "builder", [5, 7, 60], None)],
        },
    ]
}

fn retro_shapes() -> Vec<Shape> {
    let calm = |number, title, done_days_ago| Shape {
        number,
        title,
        done_days_ago,
        events: ruled().into_iter().chain(shipped(120, 0)).collect(),
        runs: vec![run("build", "builder", [5, 7, 60], None)],
    };
    let changes = || json!({ "runId": "2", "patchId": "p1" });
    let mut far = ruled();
    far.extend([
        (
            60,
            "build.submitted",
            json!({ "runId": "1", "patchId": "p1", "headSha": "abc", "pr": 5 }),
        ),
        (70, "verify.changes", changes()),
        (80, "verify.changes", changes()),
        (90, "verify.changes", changes()),
        (
            100,
            "result.sent-back",
            json!({ "note": "The dialog is not what I asked for." }),
        ),
        (110, "result.sent-back", json!({ "note": "Still wrong." })),
        (
            200,
            "build.submitted",
            json!({ "runId": "2", "patchId": "p2", "headSha": "def", "pr": 5 }),
        ),
        (
            210,
            "verify.passed",
            json!({ "runId": "3", "patchId": "p2", "headSha": "def" }),
        ),
        (211, "ship.merged", json!({ "sha": "m2" })),
        (260, "result.accepted", json!({})),
    ]);
    vec![
        calm(11, "Show the year in the header", 3),
        calm(12, "Round totals to one decimal", 4),
        calm(13, "Link the report from the list", 6),
        Shape {
            number: 20,
            title: "Rebuild the export dialog",
            done_days_ago: 2,
            events: far,
            runs: vec![run("build", "builder", [5, 7, 60], None)],
        },
    ]
}

async fn ticket(db: &Db, mirror: &Mirror, shape: Shape) -> anyhow::Result<()> {
    let rig = Rig::new(db, mirror.workspace, mirror.product);
    let id = rig
        .create("insights/app", shape.number, RecordType::Bug, None)
        .await?
        .id;
    let last = shape.events.last().map_or(0, |event| event.0);
    let base = Utc::now() - Duration::days(shape.done_days_ago) - Duration::minutes(last);
    let at = |minute| base + Duration::minutes(minute);
    sqlx::query(
        "UPDATE records SET created_at = $2, stage = 'done', waiting_on = 'nobody' WHERE id = $1",
    )
    .bind(id)
    .bind(at(0))
    .execute(&db.pool)
    .await?;
    for (minute, kind, data) in shape.events {
        let new = NewEvent {
            event: bauherr_core::events::parse_event(kind, Some(&data))?,
            actor: bauherr_core::events::Actor::Factory,
            actor_id: None,
        };
        let stored = append_event(&db.pool, id, &new).await?;
        sqlx::query("UPDATE events SET created_at = $2 WHERE id = $1")
            .bind(stored.id)
            .bind(at(minute))
            .execute(&db.pool)
            .await?;
    }
    for run in shape.runs {
        sqlx::query(
            "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, cost_micro_usd,
               cost_source, started_at, finished_at, created_at)
             VALUES ($1, $2, $3, $4, 'submitted', $5, $6, $7, $8, $9, $10)",
        )
        .bind(mirror.workspace)
        .bind(id)
        .bind(run.stage)
        .bind(run.role)
        .bind(format!("insights-{}-{}", shape.number, run.created))
        .bind(run.cost_micro_usd)
        .bind(run.cost_micro_usd.map(|_| "gateway"))
        .bind(at(run.started))
        .bind(at(run.finished))
        .bind(at(run.created))
        .execute(&db.pool)
        .await?;
    }
    mirror.item(db, shape.number, titled(shape.title)).await?;
    Ok(())
}

pub(super) async fn insights(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Insights", "insights").await?;
    let product = db
        .product(workspace, "Insights App", "insights-app", "observing")
        .await?;
    let mirror = db.mirror(workspace, product, "insights/app").await?;
    for shape in insight_shapes() {
        ticket(db, &mirror, shape).await?;
    }
    Ok(())
}

pub(super) async fn retro(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Retro", "retro").await?;
    let connection = db.github(workspace, "GitHub Retro").await?;
    let product = db
        .product(workspace, "Retro App", "retro-app", "active")
        .await?;
    db.source(workspace, product, connection, "retro/app", Some(CURSOR))
        .await?;
    db.bauherr("retro-bauherr@example.com", workspace).await?;
    let mirror = db.mirror(workspace, product, "insights/app").await?;
    for shape in retro_shapes() {
        ticket(db, &mirror, shape).await?;
    }
    let range = Range {
        from: Utc::now() - Duration::days(30),
        to: Utc::now() + Duration::days(1),
    };
    let mut conn = db.pool.acquire().await?;
    let opening = build_opening(&mut conn, workspace, product, range).await?;
    let evidence: Vec<i64> = opening
        .tickets
        .iter()
        .take(1)
        .map(|t| t.record_id)
        .collect();
    let new = NewRetro {
        workspace,
        product,
        from: range.from,
        to: range.to,
        label: "Seeded range".to_owned(),
        created_by: "seed".to_owned(),
        opening,
    };
    let id = create_retro(&mut *conn, &new).await?;
    let retro = load_retro(&mut *conn, workspace, id)
        .await?
        .context("the seeded Retro vanished")?;
    let proposal: Proposal = serde_json::from_value(json!({
        "id": "p1",
        "level": "product",
        "title": "Should a change that is sent back twice get a mockup before Build?",
        "cause": "The far-off ticket was built without a mockup and came back several times.",
        "evidence": evidence,
        "confidence": "high",
        "change": { "section": "Brief", "remove": null, "add": "- A change a user sees gets a mockup before Build." }
    }))?;
    let parts = Parts {
        proposals: vec![proposal],
        raw: "{}".to_owned(),
    };
    let message = "The export dialog stands out. What went well from your side, and what did not?";
    add_message(
        &mut *conn,
        &retro,
        MessageRole::Assistant,
        message,
        Some(&parts),
    )
    .await?;
    save_agreed(&mut *conn, id, &["p1".to_owned()]).await?;
    Ok(())
}
