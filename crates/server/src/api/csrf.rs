use axum::extract::{Request, State};
use axum::http::header::{CONTENT_TYPE, ORIGIN};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;
use crate::state::AppState;

/// Lets an unsafe request through only when its `Origin` is `PUBLIC_URL` and its body is declared JSON.
/// Another origin answers 404, another content type 415.
pub async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if is_safe(request.method()) {
        return next.run(request).await;
    }
    if !same_origin(&state, request.headers()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !is_json(request.headers()) {
        return ApiError::Refused(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Send the request as application/json.".to_owned(),
        )
        .into_response();
    }
    next.run(request).await
}

/// `guard` without the content type rule, for a route that takes raw bytes.
pub async fn origin_only(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if is_safe(request.method()) || same_origin(&state, request.headers()) {
        next.run(request).await
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn same_origin(state: &AppState, headers: &HeaderMap) -> bool {
    headers
        .get(ORIGIN)
        .and_then(|origin| origin.to_str().ok())
        .is_some_and(|origin| origin.eq_ignore_ascii_case(&state.config.public_origin()))
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|content_type| content_type.to_str().ok())
        .and_then(|content_type| content_type.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
}
