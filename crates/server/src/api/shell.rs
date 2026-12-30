use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::extract::{Bauherr, ProductOwner, Role, WORKSPACE_COOKIE, WorkspaceRef};
use crate::auth::cookies::{self, SetCookie};
use crate::config::Config;
use crate::error::Result;
use crate::state::AppState;
use crate::views::holds::{Hold, StageQueued, no_agent_connected};
use crate::views::owner::waiting_on_owner;

const WORKSPACE_COOKIE_MAX_AGE_S: i64 = 31_536_000;

/// Queued work of a role no agent session is connected for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoAgentHold {
    #[ts(type = "\"no-agent-connected\"")]
    kind: &'static str,
    pub role: String,
    pub queued: i64,
    pub by_stage: Vec<StageQueued>,
}

impl NoAgentHold {
    #[must_use]
    pub fn new(role: String, queued: i64, by_stage: Vec<StageQueued>) -> Self {
        Self {
            kind: "no-agent-connected",
            role,
            queued,
            by_stage,
        }
    }
}

/// What the sidebar counts in a Workspace.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sidebar {
    /// Tickets that wait on the Bauherr.
    pub waiting_on_you: i64,
    pub holds: Vec<NoAgentHold>,
}

/// Where `GET /api/me` gets the counts of the current Workspace from.
#[async_trait]
pub trait SidebarSource: Send + Sync {
    async fn sidebar(&self, state: &AppState, workspace_id: i64) -> Result<Sidebar>;
}

/// Counts with the views of the board: the Tickets that wait on the owner, the queued runs no session takes.
pub struct ViewsSidebar;

#[async_trait]
impl SidebarSource for ViewsSidebar {
    async fn sidebar(&self, state: &AppState, workspace_id: i64) -> Result<Sidebar> {
        let now = state.clock.now();
        let mut conn = state.pool.acquire().await?;
        let waiting_on_you = waiting_on_owner(&mut *conn, workspace_id, now).await?;
        let holds = no_agent_connected(&mut conn, workspace_id, now)
            .await?
            .into_iter()
            .filter_map(|hold| match hold {
                Hold::NoAgentConnected {
                    role,
                    queued,
                    by_stage,
                } => Some(NoAgentHold::new(role, queued, by_stage)),
                _ => None,
            })
            .collect();
        Ok(Sidebar {
            waiting_on_you,
            holds,
        })
    }
}

#[derive(Serialize, TS)]
#[ts(export, rename = "WorkspaceRef")]
struct WorkspaceItem {
    id: i64,
    slug: String,
    name: String,
}

impl From<WorkspaceRef> for WorkspaceItem {
    fn from(workspace: WorkspaceRef) -> Self {
        Self {
            id: workspace.id,
            slug: workspace.slug,
            name: workspace.name,
        }
    }
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct Me {
    id: i64,
    email: String,
    #[ts(type = "\"admin\" | \"bauherr\" | \"product-owner\"")]
    role: Role,
    admin: bool,
    product_owner: bool,
    github_login: Option<String>,
    workspaces: Vec<WorkspaceItem>,
    current: Option<WorkspaceItem>,
    waiting_on_you: i64,
    holds: Option<Vec<NoAgentHold>>,
    version: String,
    public_url: String,
}

#[derive(Deserialize, TS)]
#[ts(export)]
struct SelectWorkspaceRequest {
    slug: String,
}

/// Mounted under `/api`, behind the CSRF guard.
pub fn routes(sidebar: Arc<dyn SidebarSource>) -> Router<AppState> {
    Router::new()
        .route("/me", get(me))
        .route("/workspace/select", post(select_workspace))
        .layer(Extension(sidebar))
}

async fn me(
    State(state): State<AppState>,
    Extension(sidebar): Extension<Arc<dyn SidebarSource>>,
    ProductOwner(access): ProductOwner,
) -> Result<Json<Me>> {
    let account = access.account;
    let product_owner = account.role == Role::ProductOwner;
    let counted = match &access.current {
        Some(current) if !product_owner => Some(sidebar.sidebar(&state, current.id).await?),
        _ => None,
    };
    let (waiting_on_you, holds) = match counted {
        Some(sidebar) => (sidebar.waiting_on_you, Some(sidebar.holds)),
        None => (0, None),
    };
    let workspaces = if product_owner {
        Vec::new()
    } else {
        access.workspaces.into_iter().map(Into::into).collect()
    };
    Ok(Json(Me {
        id: account.id,
        email: account.email,
        role: account.role,
        admin: account.role == Role::Admin,
        product_owner,
        github_login: account.github_login,
        workspaces,
        current: access.current.map(Into::into),
        waiting_on_you,
        holds,
        version: app_version(&state.config),
        public_url: state.config.public_url().to_owned(),
    }))
}

async fn select_workspace(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    body: std::result::Result<Json<SelectWorkspaceRequest>, JsonRejection>,
) -> Result<Response> {
    let chosen = body.ok().and_then(|Json(request)| {
        access
            .workspaces
            .into_iter()
            .find(|workspace| workspace.slug == request.slug)
    });
    let Some(workspace) = chosen else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let cookie = SetCookie {
        name: WORKSPACE_COOKIE,
        value: &workspace.slug,
        path: "/",
        max_age: WORKSPACE_COOKIE_MAX_AGE_S,
        http_only: false,
    };
    let cookie = cookies::set(&state.config, &cookie)?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}

fn built_at(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .map(|at| at.to_utc())
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%MZ").map(|at| at.and_utc()))
        .ok()
}

/// The version line of the footer: `v1.2.3 · 2026-11-11` for a release, `dev · 2026-11-11 16:42 UTC · 5a1112f`
/// or `dev+5a1112f` for anything else.
pub fn app_version(config: &Config) -> String {
    let built = config.build_date.as_deref().and_then(built_at);
    let version = config.version();
    if version != "dev" {
        return match built {
            Some(at) => format!("v{version} · {}", at.format("%Y-%m-%d")),
            None => format!("v{version}"),
        };
    }
    let revision = Some(config.commit()).filter(|commit| *commit != "unknown");
    match (built, revision) {
        (Some(at), Some(revision)) => {
            format!("dev · {} UTC · {revision}", at.format("%Y-%m-%d %H:%M"))
        }
        (Some(at), None) => format!("dev · {} UTC", at.format("%Y-%m-%d %H:%M")),
        (None, Some(revision)) => format!("dev+{revision}"),
        (None, None) => "dev".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn the_version_line_follows_the_build() {
        let cases: [(&[&str], &str); 7] = [
            (
                &["--bauherr-version", "0.2.0", "--revision", "abcdef1234"],
                "v0.2.0",
            ),
            (&["--bauherr-version", "", "--revision", ""], "dev"),
            (
                &["--bauherr-version", "dev", "--revision", "6857912abc"],
                "dev+6857912",
            ),
            (
                &[
                    "--bauherr-version",
                    "1.2.3",
                    "--build-date",
                    "2026-11-11T16:42:10Z",
                ],
                "v1.2.3 · 2026-11-11",
            ),
            (
                &[
                    "--revision",
                    "5a1112f9999",
                    "--build-date",
                    "2026-11-11T16:42Z",
                ],
                "dev · 2026-11-11 16:42 UTC · 5a1112f",
            ),
            (
                &["--revision", "", "--build-date", "2026-11-11T16:42Z"],
                "dev · 2026-11-11 16:42 UTC",
            ),
            (
                &["--revision", "6857912abc", "--build-date", "yesterday"],
                "dev+6857912",
            ),
        ];
        for (flags, line) in cases {
            let required = ["bauherr", "--database-url", "postgres://unused"];
            let config = Config::try_parse_from(required.iter().chain(flags))
                .unwrap()
                .normalized();
            assert_eq!(app_version(&config), line, "{flags:?}");
        }
    }

    #[test]
    fn a_hold_is_written_as_the_sidebar_reads_it() {
        let by_stage = vec![StageQueued {
            stage: bauherr_core::events::Stage::Build,
            queued: 3,
        }];
        let hold = NoAgentHold::new("builder".to_owned(), 3, by_stage);
        assert_eq!(
            serde_json::to_string(&hold).unwrap(),
            r#"{"kind":"no-agent-connected","role":"builder","queued":3,"byStage":[{"stage":"build","queued":3}]}"#
        );
    }
}
