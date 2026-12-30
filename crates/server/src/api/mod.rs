pub mod alerts;
pub mod auth;
pub mod board;
pub mod changes;
pub mod csrf;
pub mod extract;
#[cfg(feature = "fake-forge")]
pub mod fake_forge;
pub mod files;
pub mod forms;
pub mod health;
pub mod hooks;
pub mod insights;
pub mod memory;
pub mod refs;
pub mod releases;
pub mod requests;
pub mod retro;
pub mod settings;
pub mod shell;
pub mod tickets;

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use chrono::{DateTime, SecondsFormat, Utc};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::state::AppState;

const JSON_BODY_LIMIT: usize = 1024 * 1024;

/// The HTTP surface: the JSON API under `/api`, built assets under `/assets`, the SPA for every other path.
pub fn router(state: AppState) -> Router {
    let dist = state.config.web_dist.clone();
    Router::new()
        .nest("/api", api(&state))
        .nest("/auth/oidc", auth::oidc_routes())
        .merge(crate::mcp::routes())
        .nest_service("/assets", ServeDir::new(dist.join("assets")))
        .fallback_service(spa(&dist))
        .with_state(state)
}

fn api(state: &AppState) -> Router<AppState> {
    session_routes()
        .layer(from_fn_with_state(state.clone(), csrf::guard))
        .merge(open_routes())
        .merge(files::raw_routes(state))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(DefaultBodyLimit::max(JSON_BODY_LIMIT))
        .layer(SetResponseHeaderLayer::if_not_present(
            CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
}

/// Routes that authenticate by the session cookie. Every unsafe method on them passes `csrf::guard`.
fn session_routes() -> Router<AppState> {
    Router::new()
        .merge(auth::routes())
        .merge(board::routes())
        .merge(changes::routes())
        .merge(refs::routes())
        .merge(releases::routes())
        .merge(tickets::routes())
        .merge(files::routes())
        .merge(requests::routes())
        .merge(retro::routes())
        .merge(memory::routes())
        .merge(insights::routes())
        .merge(settings::routes())
        .merge(shell::routes(Arc::new(shell::ViewsSidebar)))
}

/// Routes that authenticate by token, signature or bearer key, or not at all.
fn open_routes() -> Router<AppState> {
    let routes = Router::new()
        .route("/health", get(health::get))
        .merge(files::token_routes())
        .merge(hooks::routes())
        .merge(alerts::routes());
    #[cfg(feature = "fake-forge")]
    let routes = routes.merge(fake_forge::routes());
    routes
}

fn spa(dist: &Path) -> ServeDir<ServeFile> {
    ServeDir::new(dist).fallback(ServeFile::new(dist.join("index.html")))
}

/// A timestamp as the API writes it: `2026-11-19T10:00:00.000Z`.
pub fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}
