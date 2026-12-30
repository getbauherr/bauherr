use bauherr_forge::{Budget, ForgeError, ForgeKind};
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};
use ts_rs::TS;

/// How long forge work waits after the forge did not answer.
pub const OUTAGE_PAUSE: TimeDelta = TimeDelta::minutes(2);
/// Below this share of the budget left, polling slows down.
pub const LOW_BUDGET: f64 = 0.2;
/// Shortest time between two polls of a ticket source on a low budget.
pub const LOW_BUDGET_POLL: TimeDelta = TimeDelta::minutes(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "kebab-case")]
pub enum PauseReason {
    RateLimit,
    Outage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub until: DateTime<Utc>,
    pub reason: PauseReason,
    pub message: String,
}

/// What `connections.forge_limits` holds; every key may be missing.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase", default)]
pub struct ForgeLimits {
    #[ts(optional)]
    pub limit: Option<f64>,
    #[ts(optional)]
    pub remaining: Option<f64>,
    #[ts(optional = nullable)]
    pub reset_at: Option<DateTime<Utc>>,
    #[ts(optional)]
    pub observed_at: Option<DateTime<Utc>>,
    #[ts(optional)]
    pub paused_until: Option<DateTime<Utc>>,
    #[ts(optional)]
    pub pause_reason: Option<PauseReason>,
}

/// The limits of one connection with its kind (`github` when the connection does not exist).
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionLimits {
    pub kind: String,
    pub limits: ForgeLimits,
}

/// A ticket source as the poller asks about it.
#[derive(Debug, Clone, Copy)]
pub struct PollSource {
    pub id: i64,
    pub connection: i64,
}

#[derive(FromRow)]
struct LimitsRow {
    kind: String,
    limits: Option<Json<ForgeLimits>>,
}

impl From<LimitsRow> for ConnectionLimits {
    fn from(row: LimitsRow) -> Self {
        Self {
            kind: row.kind,
            limits: row.limits.map(|Json(limits)| limits).unwrap_or_default(),
        }
    }
}

fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn forge_name(kind: &str) -> &'static str {
    if kind == "gitlab" {
        ForgeKind::Gitlab.name()
    } else {
        ForgeKind::Github.name()
    }
}

fn message_of(kind: &str, reason: PauseReason, until: DateTime<Utc>) -> String {
    let name = forge_name(kind);
    let at = until.format("%H:%M UTC");
    match reason {
        PauseReason::RateLimit => format!("{name} limit reached, resumes at {at}"),
        PauseReason::Outage => format!("{name} is not answering, retrying at {at}"),
    }
}

fn hold_in(limits: &ConnectionLimits, now: DateTime<Utc>) -> Option<Hold> {
    let (until, reason) = (limits.limits.paused_until?, limits.limits.pause_reason?);
    (until > now).then(|| Hold {
        until,
        reason,
        message: message_of(&limits.kind, reason, until),
    })
}

/// Whether the text of a git error says the forge, not the request, is at fault.
#[must_use]
pub fn is_git_outage(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["error: 5", "http 5"]
        .iter()
        .any(|prefix| status_follows(&text, prefix))
        || [
            "could not resolve host",
            "connection reset",
            "connection timed out",
        ]
        .iter()
        .any(|needle| text.contains(needle))
}

fn status_follows(text: &str, prefix: &str) -> bool {
    text.match_indices(prefix).any(|(at, _)| {
        let rest = text.as_bytes().get(at + prefix.len()..).unwrap_or_default();
        let mut digits = rest.iter().take(2);
        digits.all(u8::is_ascii_digit)
            && rest.len() >= 2
            && rest
                .get(2)
                .is_none_or(|next| !(next.is_ascii_alphanumeric() || *next == b'_'))
    })
}

/// True when the forge, not the request, is at fault: a 5xx answer, no answer, or a git transport failure.
#[must_use]
pub fn is_forge_outage(error: &ForgeError) -> bool {
    matches!(error, ForgeError::Transient { .. }) || is_git_outage(&error.to_string())
}

pub async fn read_limits(
    db: impl PgExecutor<'_>,
    connection: i64,
) -> Result<ConnectionLimits, sqlx::Error> {
    let row: Option<LimitsRow> = sqlx::query_as(
        "SELECT kind::text AS kind, forge_limits AS limits FROM connections WHERE id = $1",
    )
    .bind(connection)
    .fetch_optional(db)
    .await?;
    Ok(row.map_or_else(
        || ConnectionLimits {
            kind: "github".to_owned(),
            limits: ForgeLimits::default(),
        },
        Into::into,
    ))
}

/// The hold on forge work of `connection`, when one is in force at `now`.
pub async fn hold_of(
    db: impl PgExecutor<'_>,
    connection: i64,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    Ok(hold_in(&read_limits(db, connection).await?, now))
}

async fn merge(
    db: impl PgExecutor<'_>,
    connection: i64,
    patch: Value,
    touched: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE connections SET forge_limits = coalesce(forge_limits, '{}'::jsonb) || $2::jsonb,
           updated_at = CASE WHEN $3 THEN now() ELSE updated_at END
         WHERE id = $1",
    )
    .bind(connection)
    .bind(Json(patch))
    .bind(touched)
    .execute(db)
    .await?;
    Ok(())
}

/// Keeps the budget the forge last reported for `connection`; no budget, no write.
pub async fn save_budget(
    db: impl PgExecutor<'_>,
    connection: i64,
    budget: Option<Budget>,
) -> Result<(), sqlx::Error> {
    let Some(budget) = budget else {
        return Ok(());
    };
    let patch = json!({
        "limit": budget.limit,
        "remaining": budget.remaining,
        "resetAt": budget.reset_at.map(iso),
        "observedAt": iso(budget.observed_at),
    });
    merge(db, connection, patch, false).await
}

#[must_use]
pub fn is_low_budget(limits: &ForgeLimits, now: DateTime<Utc>) -> bool {
    let (Some(limit), Some(remaining)) = (limits.limit, limits.remaining) else {
        return false;
    };
    limit > 0.0 && remaining / limit < LOW_BUDGET && limits.reset_at.is_none_or(|reset| reset > now)
}

async fn hold(
    conn: &mut PgConnection,
    connection: i64,
    until: DateTime<Utc>,
    reason: PauseReason,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    if let Some(current) = hold_of(&mut *conn, connection, now).await?
        && current.until >= until
    {
        return Ok(Some(current));
    }
    let patch = json!({ "pausedUntil": iso(until), "pauseReason": reason });
    merge(&mut *conn, connection, patch, true).await?;
    hold_of(conn, connection, now).await
}

/// Holds forge work of `connection` after `error`: until the reset of a used-up rate limit, two minutes after an
/// outage. Any other error holds nothing. A longer hold in force stays.
pub async fn hold_for_error(
    conn: &mut PgConnection,
    connection: i64,
    error: &ForgeError,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    if let ForgeError::RateLimited { reset_at, .. } = error {
        hold(conn, connection, *reset_at, PauseReason::RateLimit, now).await
    } else if is_forge_outage(error) {
        hold(
            conn,
            connection,
            now + OUTAGE_PAUSE,
            PauseReason::Outage,
            now,
        )
        .await
    } else {
        Ok(None)
    }
}

/// Holds the forge work of a record's connection for the outage pause, after a git transport failure that
/// `is_git_outage` recognised.
pub async fn hold_for_record_outage(
    conn: &mut PgConnection,
    record_id: i64,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    match connection_of_record(&mut *conn, record_id).await? {
        Some(connection) => {
            hold(
                conn,
                connection,
                now + OUTAGE_PAUSE,
                PauseReason::Outage,
                now,
            )
            .await
        }
        None => Ok(None),
    }
}

/// The connection of the ticket source of the record's Product.
pub async fn connection_of_record(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT s.connection_id FROM records r
         JOIN ticket_sources s ON s.product_id = r.product_id
         WHERE r.id = $1 ORDER BY s.id LIMIT 1",
    )
    .bind(record_id)
    .fetch_optional(db)
    .await
}

pub async fn hold_of_record(
    conn: &mut PgConnection,
    record_id: i64,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    match connection_of_record(&mut *conn, record_id).await? {
        Some(connection) => hold_of(conn, connection, now).await,
        None => Ok(None),
    }
}

pub async fn hold_for_record_error(
    conn: &mut PgConnection,
    record_id: i64,
    error: &ForgeError,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    if !matches!(error, ForgeError::RateLimited { .. }) && !is_forge_outage(error) {
        return Ok(None);
    }
    match connection_of_record(&mut *conn, record_id).await? {
        Some(connection) => hold_for_error(conn, connection, error, now).await,
        None => Ok(None),
    }
}

/// Every hold in force on the connections of `workspace`, by connection id.
pub async fn active_holds(
    db: impl PgExecutor<'_>,
    workspace: i64,
    now: DateTime<Utc>,
) -> Result<Vec<Hold>, sqlx::Error> {
    let rows: Vec<LimitsRow> = sqlx::query_as(
        "SELECT kind::text AS kind, forge_limits AS limits FROM connections
         WHERE workspace_id = $1 AND (forge_limits->>'pausedUntil')::timestamptz > $2
         ORDER BY id",
    )
    .bind(workspace)
    .bind(now)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| hold_in(&row.into(), now))
        .collect())
}

/// Whether the poller leaves `source` alone this time: a hold is in force, or the budget is low and the
/// source was polled less than five minutes ago.
pub async fn poll_waits(
    conn: &mut PgConnection,
    source: PollSource,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let limits = read_limits(&mut *conn, source.connection).await?;
    if hold_in(&limits, now).is_some() {
        return Ok(true);
    }
    if !is_low_budget(&limits.limits, now) {
        return Ok(false);
    }
    let polled: Option<Option<DateTime<Utc>>> =
        sqlx::query_scalar("SELECT last_polled_at FROM ticket_sources WHERE id = $1")
            .bind(source.id)
            .fetch_optional(conn)
            .await?;
    Ok(polled
        .flatten()
        .is_some_and(|polled| now - polled < LOW_BUDGET_POLL))
}

/// The hold on the first ticket source of the Product.
pub async fn hold_of_product(
    conn: &mut PgConnection,
    workspace: i64,
    product: i64,
    now: DateTime<Utc>,
) -> Result<Option<Hold>, sqlx::Error> {
    let connection: Option<i64> = sqlx::query_scalar(
        "SELECT connection_id FROM ticket_sources
         WHERE workspace_id = $1 AND product_id = $2 ORDER BY id LIMIT 1",
    )
    .bind(workspace)
    .bind(product)
    .fetch_optional(&mut *conn)
    .await?;
    match connection {
        Some(connection) => hold_of(conn, connection, now).await,
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_git_error_text_is_an_outage_when_the_forge_failed() {
        let cases = [
            (
                "fatal: unable to access: The requested URL returned error: 503",
                true,
            ),
            ("remote: HTTP 502 Bad Gateway", true),
            ("error: 500", true),
            ("fatal: Could not resolve host: github.com", true),
            ("Connection reset by peer", true),
            ("ssh: connect: Connection timed out", true),
            ("error: 5000 files", false),
            ("error: 40", false),
            ("error: 404 not found", false),
            ("HTTP 5xx", false),
            ("pathspec did not match", false),
        ];
        for (text, outage) in cases {
            assert_eq!(is_git_outage(text), outage, "{text}");
        }
    }
}
