use axum::Json;
use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bauherr_core::limits::is_js_space;
use constant_time_eq::constant_time_eq;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use ts_rs::TS;

use super::limit::AlertLimits;
use super::parse::parse_alerts;
use super::receive::receive_alert;
use super::store::{AlertTarget, alert_target};
use super::{AlertError, Outcome};
use crate::clock::Clock;
use crate::config::Keys;
use crate::forge_io::writer::{ForgeWriter, ProductTarget};
use crate::requests::is_forge_refusal;

/// The most a sender may post in one request.
pub const MAX_ALERT_BYTES: usize = 256 * 1024;

const BAD_BODY: &str = "Send Grafana or Alertmanager JSON, or {title, fingerprint}.";

/// What one request of alerts did, alert by alert.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct AlertResult {
    pub opened: u32,
    pub commented: u32,
    pub ignored: u32,
}

/// What the receiving route answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertReply {
    /// No such Product, intake is off, no secret yet or a wrong secret: all four look the same.
    NotFound,
    TooMany,
    TooLarge,
    BadBody,
    Accepted(AlertResult),
    /// The forge refused a write.
    Failed(String),
}

impl IntoResponse for AlertReply {
    fn into_response(self) -> Response {
        match self {
            Self::NotFound => StatusCode::NOT_FOUND.into_response(),
            Self::TooMany => (
                StatusCode::TOO_MANY_REQUESTS,
                [(RETRY_AFTER, HeaderValue::from_static("60"))],
            )
                .into_response(),
            Self::TooLarge => StatusCode::PAYLOAD_TOO_LARGE.into_response(),
            Self::BadBody => {
                (StatusCode::BAD_REQUEST, Json(json!({ "error": BAD_BODY }))).into_response()
            }
            Self::Accepted(result) => (StatusCode::ACCEPTED, Json(result)).into_response(),
            Self::Failed(error) => {
                (StatusCode::BAD_GATEWAY, Json(json!({ "error": error }))).into_response()
            }
        }
    }
}

/// What the route needs; the same limits are shared by every request of the process.
#[derive(Clone, Copy)]
pub struct AlertDeps<'a> {
    pub pool: &'a PgPool,
    pub writer: &'a ForgeWriter,
    pub keys: &'a Keys,
    pub clock: &'a dyn Clock,
    pub limits: &'a AlertLimits,
}

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

/// Whether the `Authorization` header is `Bearer <secret>`.
pub fn bearer_fits(header: Option<&str>, secret: &str) -> bool {
    let given = header
        .and_then(|header| header.strip_prefix("Bearer "))
        .filter(|rest| !rest.is_empty() && !rest.chars().any(is_js_space))
        .unwrap_or("");
    constant_time_eq(&digest(given), &digest(secret)) && !given.is_empty()
}

/// The Product's alert target when intake is on and the header carries its secret. The route calls this before
/// it reads the body: anyone else gets 404 without a byte read.
pub async fn authorise(
    deps: &AlertDeps<'_>,
    product: i64,
    authorization: Option<&str>,
) -> Result<Option<AlertTarget>, AlertError> {
    if product <= 0 {
        return Ok(None);
    }
    let target = alert_target(deps.pool, deps.keys, product).await?;
    Ok(target.filter(|target| {
        target.enabled
            && target.secret.as_ref().is_some_and(|secret| {
                !secret.expose().is_empty() && bearer_fits(authorization, secret.expose())
            })
    }))
}

/// Receives the alerts of one authorised request. `body` is `None` when it was larger than `MAX_ALERT_BYTES`:
/// the route stops reading at the cap. An error that is no forge refusal is the caller's 500.
pub async fn handle_alert(
    deps: &AlertDeps<'_>,
    product: i64,
    target: &AlertTarget,
    body: Option<&[u8]>,
) -> Result<AlertReply, AlertError> {
    let json: Option<Value> = body
        .map(|bytes| serde_json::from_str(&String::from_utf8_lossy(bytes)).unwrap_or(Value::Null));
    let alerts = json.as_ref().and_then(parse_alerts);
    let count = alerts
        .as_ref()
        .map_or(1, |alerts| u32::try_from(alerts.len()).unwrap_or(u32::MAX));
    let now = deps.clock.now();
    if !deps.limits.allow(product, now, count) {
        return Ok(AlertReply::TooMany);
    }
    if body.is_none() {
        return Ok(AlertReply::TooLarge);
    }
    let Some(alerts) = alerts else {
        return Ok(AlertReply::BadBody);
    };
    let at = ProductTarget {
        workspace: target.workspace,
        product,
    };
    let mut result = AlertResult::default();
    for alert in &alerts {
        match receive_alert(deps.pool, deps.writer, at, now, alert).await {
            Ok(Outcome::Opened) => result.opened += 1,
            Ok(Outcome::Commented) => result.commented += 1,
            Ok(Outcome::Ignored) => result.ignored += 1,
            Err(AlertError::Write(error)) if is_forge_refusal(&error) => {
                return Ok(AlertReply::Failed(error.to_string()));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(AlertReply::Accepted(result))
}
