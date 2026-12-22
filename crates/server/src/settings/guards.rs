use sqlx::PgExecutor;

use super::{Error, Result};

pub const NOT_IN_WORKSPACE: &str = "Not in this Workspace";

/// The settings rows that belong to one Workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owned {
    Products,
    Connections,
    Repositories,
    TicketSources,
}

impl Owned {
    fn count_sql(self) -> &'static str {
        match self {
            Self::Products => {
                "SELECT count(*) FROM products WHERE id = ANY($1) AND workspace_id = $2"
            }
            Self::Connections => {
                "SELECT count(*) FROM connections WHERE id = ANY($1) AND workspace_id = $2"
            }
            Self::Repositories => {
                "SELECT count(*) FROM repositories WHERE id = ANY($1) AND workspace_id = $2"
            }
            Self::TicketSources => {
                "SELECT count(*) FROM ticket_sources WHERE id = ANY($1) AND workspace_id = $2"
            }
        }
    }
}

/// Refuses with `NOT_IN_WORKSPACE` unless every id is a row of `workspace`.
pub async fn assert_in_workspace(
    db: impl PgExecutor<'_>,
    owned: Owned,
    ids: &[i64],
    workspace: i64,
) -> Result<()> {
    let mut wanted = ids.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        return Ok(());
    }
    let found: i64 = sqlx::query_scalar(owned.count_sql())
        .bind(&wanted)
        .bind(workspace)
        .fetch_one(db)
        .await?;
    if usize::try_from(found).ok() == Some(wanted.len()) {
        Ok(())
    } else {
        Err(Error::refused(NOT_IN_WORKSPACE))
    }
}

fn why(parts: [(i64, &str); 2]) -> String {
    parts
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What still points at a Product, as `1 repositories, 2 ticket sources`; empty when nothing does.
pub async fn blocked_by_product(db: impl PgExecutor<'_>, product: i64) -> Result<String> {
    let (repositories, sources): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM repositories WHERE product_id = $1),
                (SELECT count(*) FROM ticket_sources WHERE product_id = $1)",
    )
    .bind(product)
    .fetch_one(db)
    .await?;
    Ok(why([
        (repositories, "repositories"),
        (sources, "ticket sources"),
    ]))
}

/// What still points at a Connection, as `2 ticket sources`; empty when nothing does.
pub async fn blocked_by_connection(db: impl PgExecutor<'_>, connection: i64) -> Result<String> {
    let sources: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ticket_sources WHERE connection_id = $1")
            .bind(connection)
            .fetch_one(db)
            .await?;
    Ok(why([(sources, "ticket sources"), (0, "")]))
}

pub async fn record_count_of(db: impl PgExecutor<'_>, product: i64) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM records WHERE product_id = $1")
            .bind(product)
            .fetch_one(db)
            .await?,
    )
}

#[must_use]
pub fn tickets_message(tickets: i64) -> String {
    let noun = if tickets == 1 { "ticket" } else { "tickets" };
    format!("This Product has {tickets} {noun} and cannot be deleted.")
}

/// Refuses with `tickets_message` while the Product has tickets.
pub async fn assert_no_tickets(db: impl PgExecutor<'_>, product: i64) -> Result<()> {
    match record_count_of(db, product).await? {
        0 => Ok(()),
        tickets => Err(Error::refused(tickets_message(tickets))),
    }
}
