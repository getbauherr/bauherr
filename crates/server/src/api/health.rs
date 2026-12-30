use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use ts_rs::TS;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::api::iso;
use crate::error::Result;
use crate::jobs;
use crate::state::AppState;

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct HealthBody {
    pub ok: bool,
    /// Names of the stale schedules; only with 503.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stale: Option<Vec<&'static str>>,
    pub version: String,
    pub commit: String,
    pub started_at: String,
}

/// `GET /api/health`: 200, or 503 while a schedule is stale.
pub async fn get(State(state): State<AppState>) -> Result<Response> {
    let stale = jobs::stale_schedules(&state.pool, state.clock.now()).await?;
    let ok = stale.is_empty();
    let body = HealthBody {
        ok,
        stale: (!ok).then_some(stale),
        version: state.config.version().to_owned(),
        commit: state.config.commit().to_owned(),
        started_at: iso(state.started_at),
    };
    let status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    Ok((status, Json(body)).into_response())
}

/// Asks the server on this machine for its health: `true` when it answers at all. A stale schedule answers
/// 503 and is the worker's trouble, not a reason to restart the server.
pub fn probe(port: u16) -> std::io::Result<bool> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, PROBE_TIMEOUT)?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT))?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT))?;
    stream
        .write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status_line = String::new();
    BufReader::new(stream).read_line(&mut status_line)?;
    Ok(status_line.starts_with("HTTP/"))
}
