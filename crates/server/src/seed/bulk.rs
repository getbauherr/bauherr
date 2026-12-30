//! The large Product: 2,806 Tickets for the board and performance tests.

use bauherr_core::record::schema::{RecordSource, RecordType, SourceForge, empty_record};
use serde_json::{Value, json};

use super::db::{Account, CURSOR, Db};

const TICKETS: i32 = 2806;
const REPO: &str = "bulk/app";

/// The stage and who is waited for of Ticket `n`.
fn standing(n: i32) -> (&'static str, &'static str) {
    let (stage, waiting_on) = match n % 20 {
        0..=10 => ("done", "nobody"),
        11 => ("intake", "agents"),
        12 => ("brief", "reporter"),
        13 => ("brief", "agents"),
        14 => ("build", "agents"),
        15 => ("build", "reporter"),
        16 => ("verify", "agents"),
        17 => ("verify", "author"),
        18 => ("ship", "reporter"),
        _ => ("intake", "reporter"),
    };
    if n % 20 > 10 && n % 19 == 0 {
        (stage, "owner")
    } else {
        (stage, waiting_on)
    }
}

fn data(n: i32) -> Value {
    let source = RecordSource {
        forge: SourceForge::Github,
        repo: REPO.to_owned(),
        number: i64::from(n),
        reporter: "bulk".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    };
    empty_record(source, RecordType::Bug).to_value()
}

pub(super) async fn seed(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Bulk", "bulk").await?;
    let product = db
        .product(workspace, "Bulk App", "bulk-app", "active")
        .await?;
    db.account(Account {
        email: "po-bulk@example.com",
        role: "product-owner",
        github_login: Some("bulk"),
        assigned: Some((workspace, &[product])),
        ..Account::default()
    })
    .await?;
    let connection = db.github(workspace, "GitHub Bulk").await?;
    db.repository(workspace, product, REPO).await?;
    db.source(workspace, product, connection, REPO, Some(CURSOR))
        .await?;

    let numbers: Vec<i32> = (1..=TICKETS).collect();
    let (stages, waiting): (Vec<_>, Vec<_>) = numbers.iter().map(|&n| standing(n)).unzip();
    let records: Vec<Value> = numbers.iter().map(|&n| data(n)).collect();
    sqlx::query(
        "INSERT INTO records (workspace_id, product_id, source_forge, source_repo, source_number, stage, waiting_on,
           card, data, updated_at, created_at)
         SELECT $1, $2, 'github', $3, n, stage, waiting_on, CASE WHEN waiting_on = 'owner' THEN $4::jsonb END, data,
           now() - n * interval '1 minute', now() - n * interval '1 minute' - interval '1 day'
         FROM unnest($5::int[], $6::text[], $7::text[], $8::jsonb[]) AS t (n, stage, waiting_on, data)",
    )
    .bind(workspace)
    .bind(product)
    .bind(REPO)
    .bind(json!({ "card": "brief", "reason": "approval", "options": [], "seq": 0 }))
    .bind(&numbers)
    .bind(&stages)
    .bind(&waiting)
    .bind(&records)
    .execute(&db.pool)
    .await?;
    sqlx::query(
        "INSERT INTO events (workspace_id, record_id, type, actor, data, created_at, updated_at)
         SELECT workspace_id, id, 'result.accepted', 'owner', '{}'::jsonb, updated_at, updated_at
         FROM records WHERE workspace_id = $1 AND stage = 'done'",
    )
    .bind(workspace)
    .execute(&db.pool)
    .await?;
    sqlx::query(
        "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint)
         SELECT workspace_id, id, stage, CASE stage WHEN 'build' THEN 'builder' ELSE 'verifier' END, 'queued', 'bulk'
         FROM records WHERE workspace_id = $1 AND waiting_on = 'agents' AND stage IN ('build', 'verify')",
    )
    .bind(workspace)
    .execute(&db.pool)
    .await?;
    Ok(())
}
