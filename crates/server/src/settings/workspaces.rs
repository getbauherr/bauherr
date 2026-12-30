use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};

use super::{Error, Result, Services, unique_violation};
use crate::db;
use crate::gateway::admin::{KeyWorkspace, new_key};
use crate::gateway::providers::{Auth, Preset};
use crate::secrets::encrypt;

pub const TIERS: [&str; 3] = ["cheap", "standard", "strong"];
pub const AMBIENT_LOCK: i32 = 143;
pub const AMBIENT_WORKSPACE_TAKEN: &str = "a Connection uses the gateway ambient identity, shared by the whole gateway: no second Workspace allowed";

macro_rules! workspace_columns {
    () => {
        "id, name, slug, budget_unit, budget_micro_usd_30d, budget_tokens_30d, model_by_tier,
    knowledge_connection_id, knowledge_repo, archived_at, purge_at, created_at, updated_at"
    };
}
pub(crate) use workspace_columns;

/// A Workspace row. The gateway key is never part of it.
#[derive(Debug, Clone, FromRow)]
pub struct Workspace {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub budget_unit: String,
    pub budget_micro_usd_30d: Option<i64>,
    pub budget_tokens_30d: Option<i64>,
    pub model_by_tier: Json<BTreeMap<String, String>>,
    pub knowledge_connection_id: Option<i64>,
    pub knowledge_repo: Option<String>,
    pub archived_at: Option<DateTime<Utc>>,
    pub purge_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub async fn find(db: impl PgExecutor<'_>, id: i64) -> Result<Option<Workspace>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        workspace_columns!(),
        " FROM workspaces WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?)
}

/// Lower case, every run of other characters a dash, no dash at either end.
#[must_use]
pub fn slug_of(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

pub(crate) async fn lock_ambient(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(AMBIENT_LOCK)
        .execute(conn)
        .await?;
    Ok(())
}

fn ambient_presets() -> Vec<String> {
    Preset::ALL
        .into_iter()
        .filter(|preset| preset.def().auth == Auth::Ambient)
        .map(|preset| preset.as_str().to_owned())
        .collect()
}

pub(crate) async fn key_workspace(conn: &mut PgConnection, id: i64) -> Result<KeyWorkspace> {
    Ok(sqlx::query_as(
        "SELECT id, slug, gateway_key, budget_unit, budget_micro_usd_30d, budget_tokens_30d
         FROM workspaces WHERE id = $1",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Creates a Workspace for `creator`, who becomes its member, with its own gateway key and, when the gateway is on, registers the key there.
/// Refused while a Connection uses the gateway's ambient identity.
pub async fn create(sv: &Services<'_>, creator: i64, name: &str, slug: &str) -> Result<Workspace> {
    let name = name.trim();
    let slug = slug_of(if slug.trim().is_empty() { name } else { slug });
    if name.is_empty() {
        return Err(Error::refused("Name is required."));
    }
    if slug.is_empty() {
        return Err(Error::field("slug", "Use letters or digits"));
    }
    db::transaction(sv.pool, async |conn: &mut PgConnection| {
        lock_ambient(conn).await?;
        let ambient: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM connections
                            WHERE kind = 'llm-provider' AND provider = ANY($1))",
        )
        .bind(ambient_presets())
        .fetch_one(&mut *conn)
        .await?;
        if ambient {
            return Err(Error::field("name", AMBIENT_WORKSPACE_TAKEN));
        }
        let sealed = encrypt(sv.keys, &new_key()?)?;
        let workspace: Workspace = sqlx::query_as(concat!(
            "INSERT INTO workspaces (name, slug, gateway_key, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $4) RETURNING ",
            workspace_columns!()
        ))
        .bind(name)
        .bind(&slug)
        .bind(sealed)
        .bind(sv.now)
        .fetch_one(&mut *conn)
        .await
        .map_err(|error| {
            if unique_violation(&error, "workspaces_slug_key") {
                Error::field("slug", "Value must be unique")
            } else {
                error.into()
            }
        })?;
        sqlx::query(
            "INSERT INTO memberships (account_id, workspace_id, created_at) VALUES ($1, $2, $3)",
        )
        .bind(creator)
        .bind(workspace.id)
        .bind(sv.now)
        .execute(&mut *conn)
        .await?;
        if sv.gateway.enabled() {
            let key = key_workspace(conn, workspace.id).await?;
            sv.gateway.ensure_key(sv.keys, &key).await?;
        }
        Ok(workspace)
    })
    .await
}

/// Renames a Workspace.
pub async fn rename(
    db: impl PgExecutor<'_>,
    id: i64,
    name: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::field("name", "This field is required."));
    }
    sqlx::query("UPDATE workspaces SET name = $2, updated_at = $3 WHERE id = $1")
        .bind(id)
        .bind(name)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

/// The first LLM provider Connection decides the preset the model tiers are read against.
#[derive(Debug, Clone)]
pub struct PresetFor {
    pub preset: Preset,
    pub slugs: Vec<String>,
}

pub async fn preset_for(db: impl PgExecutor<'_>, workspace: i64) -> Result<PresetFor> {
    let rows: Vec<(Option<String>, String)> = sqlx::query_as(
        "SELECT provider, slug FROM connections
         WHERE workspace_id = $1 AND kind = 'llm-provider' ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(db)
    .await?;
    let preset = rows
        .first()
        .and_then(|(provider, _)| Preset::of(provider.as_deref()))
        .unwrap_or(Preset::Anthropic);
    Ok(PresetFor {
        preset,
        slugs: rows.into_iter().map(|(_, slug)| slug).collect(),
    })
}

/// The budget and model tier form of the Workspace settings: raw strings as the form holds them.
#[derive(Debug, Clone, Default)]
pub struct ModelsInput {
    pub budget_unit: String,
    pub budget_amount: String,
    pub cheap: String,
    pub standard: String,
    pub strong: String,
}

fn amount_error(unit: &str, message: &str) -> Error {
    let path = if unit == "usd" {
        "budgetUsd30d"
    } else {
        "budgetTokens30d"
    };
    Error::field(path, message)
}

#[allow(clippy::cast_possible_truncation)]
fn parse_amount(unit: &str, text: &str) -> Result<Option<i64>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let Some(value) = text.parse::<f64>().ok().filter(|value| value.is_finite()) else {
        return Err(amount_error(unit, "Please enter a valid number."));
    };
    if value < 0.0 {
        return Err(amount_error(
            unit,
            &format!("{value} is less than the min allowed Value of 0."),
        ));
    }
    let scaled = if unit == "usd" {
        value * 1_000_000.0
    } else {
        value
    };
    Ok(Some(scaled.round() as i64))
}

fn tier_models(
    slugs: &[String],
    preset: Preset,
    input: &ModelsInput,
) -> Result<BTreeMap<String, String>> {
    let defaults = preset.def().default_models;
    let asked = [&input.cheap, &input.standard, &input.strong];
    let missing: Vec<_> = TIERS
        .iter()
        .zip(asked)
        .filter(|(_, model)| model.trim().is_empty() && defaults.is_none())
        .map(|(tier, _)| super::FieldError {
            path: format!("tier_{tier}"),
            message: "This provider has no default; set a model id".to_owned(),
        })
        .collect();
    if !missing.is_empty() {
        return Err(Error::Fields(missing));
    }
    let qualify = |model: &str| {
        if slugs.is_empty()
            || slugs
                .iter()
                .any(|slug| model.starts_with(&format!("{slug}/")))
        {
            model.to_owned()
        } else {
            format!("{}/{model}", slugs[0])
        }
    };
    Ok(TIERS
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            let model = asked[index].trim();
            let model = if model.is_empty() {
                defaults.map_or("", |all| all[index])
            } else {
                model
            };
            ((*tier).to_owned(), qualify(model))
        })
        .collect())
}

/// Every tier must name a model of one of the Workspace's LLM provider Connections.
fn assert_tiers_name_connections(slugs: &[String], tiers: &BTreeMap<String, String>) -> Result<()> {
    if slugs.is_empty() {
        return Ok(());
    }
    let bad: Vec<_> = tiers
        .iter()
        .filter(|(_, model)| {
            !slugs
                .iter()
                .any(|slug| model.starts_with(&format!("{slug}/")) && model.len() > slug.len() + 1)
        })
        .map(|(tier, _)| super::FieldError {
            path: tier.clone(),
            message: format!(
                "must be <connection>/<model>, connection one of: {}",
                slugs.join(", ")
            ),
        })
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(Error::Fields(bad))
    }
}

/// Saves the budget and the model tiers. A tier without a model takes the default of the first
/// Connection's preset; a bare model name is prefixed with that Connection. When a budget field changed
/// the Workspace key is updated at the gateway.
pub async fn save_models(sv: &Services<'_>, id: i64, input: &ModelsInput) -> Result<()> {
    let unit = if input.budget_unit == "tokens" {
        "tokens"
    } else {
        "usd"
    };
    let amount = parse_amount(unit, &input.budget_amount)?;
    db::transaction(sv.pool, async |conn: &mut PgConnection| {
        let before = sqlx::query_as::<_, Workspace>(concat!(
            "SELECT ",
            workspace_columns!(),
            " FROM workspaces WHERE id = $1 FOR UPDATE"
        ))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(Error::NotFound)?;
        let PresetFor { preset, slugs } = preset_for(&mut *conn, id).await?;
        let tiers = tier_models(&slugs, preset, input)?;
        assert_tiers_name_connections(&slugs, &tiers)?;
        let after: Workspace = sqlx::query_as(concat!(
            "UPDATE workspaces SET budget_unit = $2,
               budget_micro_usd_30d = CASE WHEN $2 = 'usd' THEN $3 ELSE budget_micro_usd_30d END,
               budget_tokens_30d = CASE WHEN $2 = 'tokens' THEN $3 ELSE budget_tokens_30d END,
               model_by_tier = $4, updated_at = $5
             WHERE id = $1 RETURNING ",
            workspace_columns!()
        ))
        .bind(id)
        .bind(unit)
        .bind(amount)
        .bind(Json(&tiers))
        .bind(sv.now)
        .fetch_one(&mut *conn)
        .await?;
        let budget = |w: &Workspace| {
            (
                w.budget_unit.clone(),
                w.budget_micro_usd_30d,
                w.budget_tokens_30d,
            )
        };
        if sv.gateway.enabled() && budget(&before) != budget(&after) {
            let key = key_workspace(conn, id).await?;
            sv.gateway.ensure_key(sv.keys, &key).await?;
        }
        Ok(())
    })
    .await
}
