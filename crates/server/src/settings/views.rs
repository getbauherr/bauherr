//! The settings pages as plain row reads: what the Products, Connections, Workspace and health pages show.

use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{FromRow, PgPool};

use super::guards::{blocked_by_product, record_count_of};
use super::path_sets::format_path_sets;
use super::workspaces::{Workspace, find, preset_for};
use super::{Error, Result, connections, products};
use crate::api::iso;
use crate::gateway::catalog::ListedModel;
use crate::gateway::prices::load_model_list;
use crate::gateway::providers::Preset;
use crate::gateway::{Gateway, default_model};
use crate::state::Tier;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow, TS)]
#[ts(export, rename = "Named")]
pub struct Named {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryRef {
    pub id: i64,
    pub full_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct SourceRow {
    pub id: i64,
    pub repo: String,
    pub connection: String,
    pub cursor: String,
    #[serde(rename = "polledAt")]
    pub polled_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct SetupRow {
    pub id: &'static str,
    pub label: &'static str,
    pub word: &'static str,
    #[ts(type = "\"ok\" | \"warn\" | \"muted\"")]
    pub tone: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Setup {
    pub rows: Vec<SetupRow>,
    pub open: usize,
}

/// The steps a Product still needs: a repository that is read, and a staging address.
#[must_use]
pub fn setup_of(repositories: usize, sources: usize, staging_url: &str) -> Setup {
    let rows: Vec<SetupRow> = [
        (
            "repository",
            "Repository and tickets",
            repositories > 0 && sources > 0,
        ),
        ("staging", "Staging", !staging_url.is_empty()),
    ]
    .into_iter()
    .map(|(id, label, done)| SetupRow {
        id,
        label,
        word: if done { "Done" } else { "Needs setup" },
        tone: if done { "ok" } else { "warn" },
    })
    .collect();
    let open = rows.iter().filter(|row| row.word == "Needs setup").count();
    Setup { rows, open }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "ProductDeploy")]
pub struct Deploy {
    #[serde(rename = "stagingUrl")]
    pub staging_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ProductRow {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub deploy: Deploy,
    pub path_sets_text: String,
    pub state: &'static str,
    pub tickets: i64,
    pub blocked: String,
    pub repositories: Vec<RepositoryRef>,
    pub sources: Vec<SourceRow>,
    pub setup: Setup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProductsView {
    pub connections: Vec<Named>,
    pub products: Vec<ProductRow>,
}

#[derive(FromRow)]
struct SourceRecord {
    id: i64,
    product_id: i64,
    repo: String,
    connection: Option<String>,
    cursor: Option<String>,
    updated_at: DateTime<Utc>,
}

/// The forge Connections a Product can read through, and every Product with its repositories and sources.
pub async fn load_products(pool: &PgPool, workspace: i64) -> Result<ProductsView> {
    let rows: Vec<products::Product> = sqlx::query_as(concat!(
        "SELECT ",
        products::product_columns!(),
        " FROM products WHERE workspace_id = $1 ORDER BY id"
    ))
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    let repositories: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT id, product_id, full_name FROM repositories WHERE workspace_id = $1 ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    let sources: Vec<SourceRecord> = sqlx::query_as(
        "SELECT s.id, s.product_id, s.repo, c.name AS connection, s.cursor, s.updated_at
         FROM ticket_sources s LEFT JOIN connections c ON c.id = s.connection_id
         WHERE s.workspace_id = $1 ORDER BY s.id",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    let forges: Vec<Named> = sqlx::query_as(
        "SELECT id, name FROM connections
         WHERE workspace_id = $1 AND kind IN ('github', 'gitlab') ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for product in rows {
        let own_repositories: Vec<RepositoryRef> = repositories
            .iter()
            .filter(|(_, owner, _)| *owner == product.id)
            .map(|(id, _, full_name)| RepositoryRef {
                id: *id,
                full_name: full_name.clone(),
            })
            .collect();
        let own_sources: Vec<SourceRow> = sources
            .iter()
            .filter(|source| source.product_id == product.id)
            .map(|source| SourceRow {
                id: source.id,
                repo: source.repo.clone(),
                connection: source.connection.clone().unwrap_or_default(),
                cursor: source.cursor.clone().unwrap_or_default(),
                polled_at: iso(source.updated_at),
            })
            .collect();
        let staging = product.staging_url.clone().unwrap_or_default();
        out.push(ProductRow {
            id: product.id,
            name: product.name.clone(),
            slug: product.slug.clone(),
            path_sets_text: format_path_sets(&product.path_sets.0),
            state: if product.state == "active" {
                "active"
            } else {
                "observing"
            },
            tickets: record_count_of(pool, product.id).await?,
            blocked: blocked_by_product(pool, product.id).await?,
            setup: setup_of(own_repositories.len(), own_sources.len(), &staging),
            deploy: Deploy {
                staging_url: staging,
            },
            repositories: own_repositories,
            sources: own_sources,
        });
    }
    Ok(ProductsView {
        connections: forges,
        products: out,
    })
}

const CONNECTION_CONFIG_KEYS: [&str; 7] = [
    "baseUrl",
    "appId",
    "installationId",
    "awsRegion",
    "vertexProject",
    "vertexRegion",
    "azureResource",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRow {
    pub in_use: bool,
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub provider: String,
    pub config: BTreeMap<String, String>,
    #[ts(type = "\"failed\" | \"ok\" | \"none\"")]
    pub status: &'static str,
    pub detail: String,
}

fn config_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// The Connections of a Workspace. `in_use`: a ticket source reads through it without an error; `status`
/// and `detail` come from the last verification.
pub async fn load_connections(pool: &PgPool, workspace: i64) -> Result<Vec<ConnectionRow>> {
    let polled: BTreeSet<i64> = sqlx::query_scalar(
        "SELECT DISTINCT connection_id FROM ticket_sources
         WHERE workspace_id = $1 AND last_polled_at IS NOT NULL AND last_error IS NULL",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    Ok(connections::list(pool, workspace)
        .await?
        .into_iter()
        .map(|c| {
            let caps = c.capabilities.as_ref().map(|c| &c.0);
            let text = |key: &str| caps.and_then(|c| c.get(key)).and_then(Value::as_str);
            let (status, detail) = match (text("lastError"), text("verifiedAt")) {
                (Some(error), _) => ("failed", error),
                (None, Some(at)) => ("ok", at),
                (None, None) => ("none", ""),
            };
            ConnectionRow {
                in_use: polled.contains(&c.id),
                provider: if c.kind == "llm-provider" {
                    Preset::of(c.provider.as_deref())
                        .map_or_else(String::new, |p| p.as_str().to_owned())
                } else {
                    String::new()
                },
                config: CONNECTION_CONFIG_KEYS
                    .iter()
                    .map(|key| ((*key).to_owned(), config_text(c.config.0.get(key))))
                    .collect(),
                id: c.id,
                name: c.name,
                kind: c.kind,
                status,
                detail: detail.to_owned(),
            }
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct WebhookState {
    pub has_secret: bool,
    pub delivered_at: Option<String>,
}

/// Whether each Connection has a webhook secret and when a delivery last arrived.
pub async fn webhook_states(pool: &PgPool, workspace: i64) -> Result<BTreeMap<i64, WebhookState>> {
    let rows: Vec<(i64, bool, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT id, webhook_secret IS NOT NULL, webhook_delivered_at FROM connections WHERE workspace_id = $1",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, has_secret, at)| {
            (
                id,
                WebhookState {
                    has_secret,
                    delivered_at: at.map(iso),
                },
            )
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PresetInfo {
    pub required: Vec<&'static str>,
    pub hint: &'static str,
}

/// What each provider preset asks for, by preset name.
#[must_use]
pub fn connection_presets() -> BTreeMap<&'static str, PresetInfo> {
    Preset::ALL
        .into_iter()
        .map(|preset| {
            let def = preset.def();
            (
                preset.as_str(),
                PresetInfo {
                    required: def.required.to_vec(),
                    hint: def.hint,
                },
            )
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "AssignableWorkspace")]
pub struct Assignable {
    pub id: i64,
    pub name: String,
    pub products: Vec<Named>,
}

/// The Products of each Workspace a Product owner could be assigned to, by name.
pub async fn load_assignable(
    pool: &PgPool,
    workspaces: &[(i64, String)],
) -> Result<Vec<Assignable>> {
    let ids: Vec<i64> = workspaces.iter().map(|(id, _)| *id).collect();
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT workspace_id, id, name FROM products WHERE workspace_id = ANY($1) ORDER BY name, id",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    Ok(workspaces
        .iter()
        .map(|(id, name)| Assignable {
            id: *id,
            name: name.clone(),
            products: rows
                .iter()
                .filter(|(owner, _, _)| owner == id)
                .map(|(_, id, name)| Named {
                    id: *id,
                    name: name.clone(),
                })
                .collect(),
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ForgeHealth {
    pub name: String,
    #[ts(as = "crate::forge_io::limits::ForgeLimits")]
    pub limits: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct SourceHealth {
    pub repo: String,
    #[serde(rename = "polledAt")]
    pub polled_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub queued: i64,
    pub running: i64,
    pub failed: i64,
    pub oldest_queued: Option<String>,
    pub forges: Vec<ForgeHealth>,
    pub sources: Vec<SourceHealth>,
}

/// The job counts of the last 24 hours (the oldest queued job is looked for over 7 days), the forge
/// Connections with their rate limits and the ticket sources with their last poll.
pub async fn load_health(pool: &PgPool, workspace: i64, now: DateTime<Utc>) -> Result<Health> {
    let (queued, running, failed): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'queued'), count(*) FILTER (WHERE status = 'running'),
                count(*) FILTER (WHERE status = 'failed')
         FROM jobs WHERE created_at >= $1",
    )
    .bind(now - TimeDelta::days(1))
    .fetch_one(pool)
    .await?;
    let oldest: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT min(created_at) FROM jobs WHERE status = 'queued' AND created_at >= $1",
    )
    .bind(now - TimeDelta::days(7))
    .fetch_one(pool)
    .await?;
    let forges: Vec<(String, Option<Json<Value>>)> = sqlx::query_as(
        "SELECT name, forge_limits FROM connections
         WHERE workspace_id = $1 AND kind IN ('github', 'gitlab') ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    let sources: Vec<(String, Option<DateTime<Utc>>, Option<String>)> = sqlx::query_as(
        "SELECT repo, last_polled_at, last_error FROM ticket_sources WHERE workspace_id = $1 ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(pool)
    .await?;
    Ok(Health {
        queued,
        running,
        failed,
        oldest_queued: oldest.map(iso),
        forges: forges
            .into_iter()
            .map(|(name, limits)| ForgeHealth {
                name,
                limits: limits.map_or_else(|| Value::Object(serde_json::Map::default()), |l| l.0),
            })
            .collect(),
        sources: sources
            .into_iter()
            .map(|(repo, polled, error)| SourceHealth {
                repo,
                polled_at: polled.map(iso),
                error,
            })
            .collect(),
    })
}

/// A model choice of the tier dropdowns: a bare id, or an id with its label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(untagged)]
pub enum ModelChoice {
    Id(String),
    Labeled(String, String),
}

fn catalog_provider(preset: Preset) -> Option<&'static str> {
    match preset {
        Preset::Anthropic => Some("anthropic"),
        Preset::Openai => Some("openai"),
        Preset::Gemini => Some("gcp.gemini"),
        _ => None,
    }
}

/// The models the tier dropdowns offer for `preset`: its defaults, then the catalog's current models,
/// then models in use that the catalog dropped. `None` when there is nothing to offer.
#[must_use]
pub fn model_options(
    preset: Preset,
    defaults: &[&str],
    listed: &[ListedModel],
    current: &[String],
) -> Option<Vec<ModelChoice>> {
    let wanted = catalog_provider(preset);
    let mine: Vec<&ListedModel> = listed
        .iter()
        .filter(|model| Some(model.provider.as_str()) == wanted)
        .collect();
    let known: Vec<(&str, &str)> = mine
        .iter()
        .filter(|model| !model.deprecated)
        .map(|model| (model.id.as_str(), model.name.as_str()))
        .collect();
    let mut ids: Vec<&str> = Vec::new();
    for id in defaults
        .iter()
        .copied()
        .chain(known.iter().map(|(id, _)| *id))
    {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut gone: Vec<&str> = Vec::new();
    for value in current.iter().map(String::as_str) {
        if !value.is_empty() && !mine.is_empty() && !ids.contains(&value) && !gone.contains(&value)
        {
            gone.push(value);
        }
    }
    let all: Vec<ModelChoice> = ids
        .into_iter()
        .map(
            |id| match known.iter().find(|(known_id, _)| *known_id == id) {
                Some((_, name)) if !name.is_empty() && *name != id => {
                    ModelChoice::Labeled(id.to_owned(), format!("{name} ({id})"))
                }
                _ => ModelChoice::Id(id.to_owned()),
            },
        )
        .chain(gone.into_iter().map(|value| {
            ModelChoice::Labeled(
                value.to_owned(),
                format!("{value} (no longer in the price catalog)"),
            )
        }))
        .collect();
    (!all.is_empty()).then_some(all)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Spend {
    pub spent_usd: f64,
    pub limit_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Placeholders {
    pub cheap: String,
    pub standard: String,
    pub strong: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSettings {
    pub name: String,
    pub slug: String,
    pub budget_unit: String,
    pub budget_usd30d: Option<f64>,
    pub budget_tokens30d: Option<i64>,
    pub model_by_tier: BTreeMap<String, String>,
    pub model_choices: Option<Vec<ModelChoice>>,
    pub placeholders: Placeholders,
    pub tiers_required: bool,
    pub spend: Option<Spend>,
    pub gateway_on: bool,
}

/// The Models settings of a Workspace. The tiers of the first Connection show as bare model ids.
pub async fn load_workspace_settings(
    pool: &PgPool,
    gateway: &Gateway,
    id: i64,
) -> Result<WorkspaceSettings> {
    let ws: Workspace = find(pool, id).await?.ok_or(Error::NotFound)?;
    let preset = preset_for(pool, id).await?;
    let first = preset.slugs.first().map(|slug| format!("{slug}/"));
    let bare = |value: &str| match &first {
        Some(prefix) => value
            .strip_prefix(prefix.as_str())
            .unwrap_or(value)
            .to_owned(),
        None => value.to_owned(),
    };
    let defaults = preset.preset.def().default_models;
    let current: Vec<String> = ws.model_by_tier.0.values().map(|v| bare(v)).collect();
    let choices = model_options(
        preset.preset,
        defaults.as_ref().map_or(&[][..], |all| &all[..]),
        &load_model_list(pool).await?,
        &current,
    );
    let spend = if gateway.enabled() && gateway.has_request_log() {
        gateway
            .budget_status(&ws.slug)
            .await
            .ok()
            .map(|status| Spend {
                spent_usd: status.spent_usd,
                limit_usd: status.limit_usd,
            })
    } else {
        None
    };
    let placeholder = |index: usize, tier: Tier| {
        defaults
            .map_or_else(|| default_model(tier), |all| all[index])
            .to_owned()
    };
    Ok(WorkspaceSettings {
        name: ws.name,
        slug: ws.slug,
        budget_unit: ws.budget_unit,
        #[allow(clippy::cast_precision_loss)]
        budget_usd30d: ws
            .budget_micro_usd_30d
            .map(|micro| micro as f64 / 1_000_000.0),
        budget_tokens30d: ws.budget_tokens_30d,
        model_by_tier: ws
            .model_by_tier
            .0
            .iter()
            .map(|(tier, value)| (tier.clone(), bare(value)))
            .collect(),
        model_choices: choices,
        placeholders: Placeholders {
            cheap: placeholder(0, Tier::Cheap),
            standard: placeholder(1, Tier::Standard),
            strong: placeholder(2, Tier::Strong),
        },
        tiers_required: defaults.is_none(),
        spend,
        gateway_on: gateway.enabled(),
    })
}
