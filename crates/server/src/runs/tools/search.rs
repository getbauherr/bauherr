use bauherr_core::intake::{ItemKind, ItemState};
use bauherr_core::limits::js_number;
use bauherr_core::limits::read::{Bound, Text};
use serde::Serialize;
use serde_json::Value;

use super::input::{lease, read, text};
use super::{Agent, Deps, Result, own_run};
use crate::knowledge::Citation;
use crate::knowledge::Knowledge;
use crate::mirror::search::{ItemFilter, search_items};
use crate::runs::leases::authorize;

const DEFAULT_LIMIT: i64 = 10;

#[derive(Serialize)]
struct Hit {
    id: i64,
    repo: String,
    number: i64,
    kind: ItemKind,
    title: String,
    state: ItemState,
    url: String,
    #[serde(serialize_with = "js_number")]
    rank: f64,
}

#[derive(Serialize)]
pub(super) struct Found {
    items: Vec<Hit>,
    knowledge: Vec<Citation>,
}

/// Searches the mirrored issues and pull requests and the knowledge of the Product of the run.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Found> {
    let (lease, query, limit) = read(raw, &["runId", "leaseToken", "query", "limit"], |r, d| {
        let lease = lease(r, d);
        let query = text(r, d, "query", Text::ID.max(200));
        let limit = r.field(d, "limit", |r, v| {
            r.optional(v, |r, v| r.int(v, &[Bound::Min(1), Bound::Max(20)]))
        });
        Some((lease?, query?, limit?.unwrap_or(DEFAULT_LIMIT)))
    })?;
    let state = deps.state;
    own_run(&state.pool, agent, lease.run_id).await?;
    let mut conn = state.pool.acquire().await?;
    let run = authorize(&mut conn, lease.run_id, &lease.token).await?;
    let (product, slug): (i64, String) = sqlx::query_as(
        "SELECT p.id, p.slug FROM records r JOIN products p ON p.id = r.product_id WHERE r.id = $1",
    )
    .bind(run.record_id)
    .fetch_one(&mut *conn)
    .await?;
    let filter = ItemFilter {
        workspace: agent.workspace,
        product: Some(product),
        query: &query,
        kind: None,
        state: None,
        limit,
    };
    let items = search_items(&mut *conn, &filter).await?;
    drop(conn);
    let knowledge = Knowledge {
        pool: &state.pool,
        forges: state.forges.as_ref(),
        clock: state.clock.as_ref(),
    };
    Ok(Found {
        items: items
            .into_iter()
            .map(|hit| Hit {
                id: hit.id,
                repo: hit.repo,
                number: hit.number,
                kind: hit.kind,
                title: hit.title,
                state: hit.state,
                url: hit.url,
                rank: hit.rank,
            })
            .collect(),
        knowledge: knowledge
            .search(agent.workspace, &query, limit, Some(&slug))
            .await?,
    })
}
