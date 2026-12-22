use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Connection, FromRow, PgConnection};

use super::{Gateway, GatewayError};

/// One request of the gateway's log.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayRequest {
    pub at: DateTime<Utc>,
    /// USD; `None` when the gateway had no price for the model.
    pub cost: Option<f64>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub session: Option<String>,
    pub run: Option<String>,
    pub model: Option<String>,
    pub failed: bool,
}

/// Requests of one Workspace key (`user`) between `from` and `to` that carry one of the `sessions` or
/// `runs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestQuery {
    pub user: String,
    pub sessions: Vec<String>,
    pub runs: Vec<String>,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

/// Where cost measurement reads the gateway's requests from.
#[async_trait]
pub trait RequestLog: Send + Sync {
    async fn requests(&self, query: &RequestQuery) -> Result<Vec<GatewayRequest>, GatewayError>;
}

#[derive(FromRow)]
struct Row {
    started_at: DateTime<Utc>,
    cost: Option<f64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    session: Option<String>,
    run: Option<String>,
    model: Option<String>,
    http_status: Option<i64>,
}

impl Gateway {
    pub(crate) async fn connect_request_log(&self) -> Result<PgConnection, GatewayError> {
        let url = self
            .config
            .database_url
            .as_ref()
            .ok_or(GatewayError::NoRequestLog)?;
        Ok(PgConnection::connect(url.expose()).await?)
    }

    /// Deletes requests older than the retention (`BAUHERR_REQUEST_LOG_RETENTION_DAYS`, 180 by default);
    /// returns how many.
    pub async fn prune_request_logs(&self) -> Result<u64, GatewayError> {
        let mut log = self.connect_request_log().await?;
        let days = i32::try_from(self.config.request_log_retention_days).unwrap_or(i32::MAX);
        let done = sqlx::query(
            "DELETE FROM request_logs WHERE started_at < now() - make_interval(days => $1)",
        )
        .bind(days)
        .execute(&mut log)
        .await;
        log.close().await?;
        Ok(done?.rows_affected())
    }
}

#[async_trait]
impl RequestLog for Gateway {
    async fn requests(&self, query: &RequestQuery) -> Result<Vec<GatewayRequest>, GatewayError> {
        if query.sessions.is_empty() && query.runs.is_empty() {
            return Ok(Vec::new());
        }
        let mut log = self.connect_request_log().await?;
        let rows: Result<Vec<Row>, _> = sqlx::query_as(
            "SELECT started_at, cost::float8 AS cost, input_tokens::bigint AS input_tokens,
                output_tokens::bigint AS output_tokens,
                attributes_json->>'agentgateway.session' AS session, attributes_json->>'run' AS run,
                gen_ai_request_model AS model, http_status::bigint AS http_status
             FROM request_logs
             WHERE agentgateway_user = $1 AND started_at >= $2 AND started_at <= $3
               AND (attributes_json->>'agentgateway.session' = ANY($4::text[])
                    OR attributes_json->>'run' = ANY($5::text[]))
             ORDER BY started_at",
        )
        .bind(&query.user)
        .bind(query.from)
        .bind(query.to)
        .bind(&query.sessions)
        .bind(&query.runs)
        .fetch_all(&mut log)
        .await;
        log.close().await?;
        Ok(rows?
            .into_iter()
            .map(|row| GatewayRequest {
                at: row.started_at,
                cost: row.cost,
                input_tokens: row.input_tokens.unwrap_or(0),
                output_tokens: row.output_tokens.unwrap_or(0),
                session: row.session,
                run: row.run,
                model: row.model,
                failed: row.http_status.unwrap_or(200) >= 400,
            })
            .collect())
    }
}
