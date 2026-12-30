//! `GET /api/fake-forge`: what the end-to-end tests read back from the fake forge.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::seed::fake;
use crate::state::AppState;

#[derive(Deserialize)]
struct Asked {
    repo: Option<String>,
    number: Option<String>,
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/fake-forge", get(read))
}

/// The relations of one issue with `repo` and `number`, else the forge calls so far and the issues of `repo`.
async fn read(State(state): State<AppState>, Query(asked): Query<Asked>) -> Response {
    if !state.config.e2e_fake_forge {
        return StatusCode::NOT_FOUND.into_response();
    }
    let forge = fake::shared();
    let repo = asked.repo.filter(|repo| !repo.is_empty());
    let issues = repo
        .as_deref()
        .map(|repo| forge.issues(repo))
        .unwrap_or_default();
    if let Some(number) = asked.number.filter(|number| !number.is_empty())
        && repo.is_some()
    {
        let Some(issue) = issues.iter().find(|i| i.number.to_string() == number) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let blocked_by: Vec<String> = issue.blocked_by.iter().map(ToString::to_string).collect();
        let mut answer = json!({ "blockedBy": blocked_by });
        if let Some(parent) = issue.parent {
            answer["parent"] = json!(parent.to_string());
        }
        return Json(answer).into_response();
    }
    let shown: Vec<Value> = issues
        .iter()
        .map(|i| json!({ "number": i.number, "title": i.title, "body": i.body }))
        .collect();
    Json(json!({ "calls": fake::calls(), "issues": shown })).into_response()
}
