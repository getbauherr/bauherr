//! Runs, mirror items, relations, sessions and attachments for the view tests.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use sqlx::PgPool;

use super::{HEAD, HOUR, ago};
use crate::common::World;

/// A run to insert; times are minutes ago.
pub struct RunSpec {
    pub stage: &'static str,
    pub role: &'static str,
    pub status: &'static str,
    pub created: i64,
    pub started: Option<i64>,
    pub finished: Option<i64>,
    pub updated: i64,
    pub leased_by: Option<&'static str>,
    pub steps: Value,
    pub cost_micro_usd: Option<i64>,
}

impl RunSpec {
    pub fn new(
        stage: &'static str,
        role: &'static str,
        status: &'static str,
        created: i64,
    ) -> Self {
        Self {
            stage,
            role,
            status,
            created,
            started: None,
            finished: None,
            updated: created,
            leased_by: None,
            steps: json!([]),
            cost_micro_usd: None,
        }
    }

    #[must_use]
    pub fn span(self, started: i64, finished: i64) -> Self {
        Self {
            started: Some(started),
            finished: Some(finished),
            updated: finished,
            ..self
        }
    }

    #[must_use]
    pub fn claimed_by(self, session: &'static str, started: i64, updated: i64) -> Self {
        Self {
            leased_by: Some(session),
            started: Some(started),
            updated,
            ..self
        }
    }

    #[must_use]
    pub fn steps(self, steps: Value) -> Self {
        Self { steps, ..self }
    }

    #[must_use]
    pub fn cost(self, micro_usd: i64) -> Self {
        Self {
            cost_micro_usd: Some(micro_usd),
            ..self
        }
    }
}

pub async fn run(pool: &PgPool, world: &World, record: i64, spec: RunSpec) -> i64 {
    let live = matches!(spec.status, "queued" | "claimed");
    sqlx::query_scalar(
        "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, leased_by, \
           lease_expires_at, steps, cost_micro_usd, cost_source, input_tokens, output_tokens, started_at, \
           finished_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) RETURNING id",
    )
    .bind(world.workspace)
    .bind(record)
    .bind(spec.stage)
    .bind(spec.role)
    .bind(spec.status)
    .bind(format!("{}-{}-{}", spec.stage, spec.role, spec.created))
    .bind(spec.leased_by)
    .bind(spec.leased_by.filter(|_| live).map(|_| ago(-30)))
    .bind(&spec.steps)
    .bind(spec.cost_micro_usd)
    .bind(spec.cost_micro_usd.map(|_| "gateway"))
    .bind(spec.cost_micro_usd.map(|_| 1000_i64))
    .bind(spec.cost_micro_usd.map(|_| 200_i64))
    .bind(spec.started.map(ago))
    .bind(spec.finished.map(ago))
    .bind(ago(spec.created))
    .bind(ago(spec.updated))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A mirrored issue (`kind` `issue`) or pull request (`pr`) of the ticket source `source`.
pub struct Item {
    pub number: i32,
    pub kind: &'static str,
    pub title: &'static str,
    pub state: &'static str,
    pub closes: Vec<i32>,
    pub author: &'static str,
    pub head_sha: Option<&'static str>,
    pub gone: bool,
}

impl Item {
    pub fn issue(number: i32, title: &'static str) -> Self {
        Self {
            number,
            kind: "issue",
            title,
            state: "open",
            closes: Vec::new(),
            author: "rita",
            head_sha: None,
            gone: false,
        }
    }

    pub fn pull(number: i32, title: &'static str, closes: Vec<i32>) -> Self {
        Self {
            kind: "pr",
            closes,
            author: "bob",
            head_sha: Some(HEAD),
            ..Self::issue(number, title)
        }
    }

    #[must_use]
    pub fn state(self, state: &'static str) -> Self {
        Self { state, ..self }
    }

    #[must_use]
    pub fn gone(self) -> Self {
        Self { gone: true, ..self }
    }
}

pub async fn mirror_item(
    pool: &PgPool,
    world: &World,
    source: i64,
    product: i64,
    repo: &str,
    item: Item,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO mirror_items (workspace_id, source_id, product_id, repo, number, kind, title, state, \
           author, closes, head_sha, url, gone_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING id",
    )
    .bind(world.workspace)
    .bind(source)
    .bind(product)
    .bind(repo)
    .bind(item.number)
    .bind(item.kind)
    .bind(item.title)
    .bind(item.state)
    .bind(item.author)
    .bind(json!(item.closes))
    .bind(item.head_sha)
    .bind(format!("https://forge.test/{repo}/{}", item.number))
    .bind(item.gone.then(|| ago(HOUR)))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `kind` is `blocks`, `part-of` or `relates-to`; `from` and `to` are mirror item ids.
pub async fn relation(pool: &PgPool, world: &World, kind: &str, from: i64, to: i64) {
    sqlx::query(
        "INSERT INTO ticket_relations (workspace_id, from_item_id, to_item_id, type) VALUES ($1, $2, $3, $4)",
    )
    .bind(world.workspace)
    .bind(from)
    .bind(to)
    .bind(kind)
    .execute(pool)
    .await
    .unwrap();
}

/// An agent session of `role`, last seen `seen_ago` minutes before now.
pub async fn agent_session(
    pool: &PgPool,
    world: &World,
    public_id: &str,
    role: &str,
    seen_ago: i64,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO agent_sessions (workspace_id, public_id, owner_id, role, label, capacity, connected_at, \
           last_seen_at) VALUES ($1, $2, $3, $4, $2, 2, $5, $6) RETURNING id",
    )
    .bind(world.workspace)
    .bind(public_id)
    .bind(world.account)
    .bind(role)
    .bind(ago(seen_ago + HOUR))
    .bind(ago(seen_ago))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The first bytes of a PNG: enough for the sniffing of `read_image`.
pub const PNG: [u8; 12] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 1];

/// An uploaded attachment of `run`; `bytes` become its content.
pub async fn attachment(
    pool: &PgPool,
    world: &World,
    record: i64,
    run: i64,
    kind: &str,
    caption: &str,
    bytes: &[u8],
) -> i64 {
    let html = bytes.starts_with(b"<");
    sqlx::query_scalar(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type, \
           byte_size, content, token_hash, lease_hash, expires_at) \
         VALUES ($1, $2, $3, 'brief', $4, $5, $6, $7, $8, $9, 'lease', $10) RETURNING id",
    )
    .bind(world.workspace)
    .bind(record)
    .bind(run)
    .bind(kind)
    .bind(caption)
    .bind(if html { "text/html" } else { "image/png" })
    .bind(i32::try_from(bytes.len()).unwrap())
    .bind(bytes)
    .bind(format!("token-{record}-{run}-{caption}"))
    .bind(ago(-HOUR))
    .fetch_one(pool)
    .await
    .unwrap()
}
