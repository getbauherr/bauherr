//! LLM provider Connections: what the Payload hooks `validateConnection`, `publishConnection`,
//! `refuseDeleteWhileUsedByTier` and `unpublishConnection` did.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};

use super::connections::{self, Connection};
use super::guards::NOT_IN_WORKSPACE;
use super::workspaces::{TIERS, Workspace, key_workspace, lock_ambient, workspace_columns};
use super::{Error, FieldError, Result, Services, unique_violation};
use crate::config::Secret;
use crate::db;
use crate::gateway::default_model;
use crate::gateway::files::{remove_provider, write_provider};
use crate::gateway::providers::{
    Auth, Preset, ProviderConfig, SecretExt, invalid_fields, parse_iam_secret,
};
use crate::secrets::{decrypt, is_encrypted, seal};
use crate::state::Tier;

/// The settings a preset takes besides its secret.
pub const PRESET_FIELDS: [&str; 7] = [
    "baseUrl",
    "awsRegion",
    "vertexProject",
    "vertexRegion",
    "azureResource",
    "azureTenant",
    "azureClient",
];

pub const AMBIENT_ONE_WORKSPACE: &str = "ambient identity is shared by the whole gateway: allowed only while the instance has exactly one Workspace";
pub const IAM_SECRET_SHAPE: &str = "must be JSON {\"accessKeyId\":\"...\",\"secretAccessKey\":\"...\",\"sessionToken\":\"...\"} (sessionToken optional)";

const TIER_ENUM: [Tier; 3] = [Tier::Cheap, Tier::Standard, Tier::Strong];

#[derive(Debug, Clone, FromRow)]
pub struct LlmRow {
    pub id: i64,
    pub slug: String,
    pub provider: Option<String>,
}

pub async fn llm_connections(db: impl PgExecutor<'_>, workspace: i64) -> Result<Vec<LlmRow>> {
    Ok(sqlx::query_as(
        "SELECT id, slug, provider FROM connections
         WHERE workspace_id = $1 AND kind = 'llm-provider' ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(db)
    .await?)
}

/// `usd` when every Connection's preset has a USD price catalog, else `tokens`.
#[must_use]
pub fn unit_of(rows: &[LlmRow]) -> &'static str {
    let priced = rows
        .iter()
        .all(|row| Preset::of(row.provider.as_deref()).is_some_and(|p| p.def().catalog));
    if priced { "usd" } else { "tokens" }
}

/// The Connection form of an LLM provider. `fields` holds only the preset fields the form sent.
#[derive(Debug, Clone, Default)]
pub struct LlmInput {
    pub id: Option<i64>,
    pub name: String,
    pub provider: String,
    pub fields: BTreeMap<String, String>,
    pub writes_mockups: Option<String>,
    pub secret: Secret,
    /// Only at create; later it must stay as it is.
    pub slug: Option<String>,
}

fn field(path: &str, message: &str) -> Error {
    Error::field(path, message)
}

fn strings(config: &Map<String, Value>) -> ProviderConfig {
    config
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
        .collect()
}

fn default_slug(base: &str, taken: &[String]) -> String {
    let mut slug = base.to_owned();
    let mut n = 2;
    while taken.contains(&slug) {
        slug = format!("{base}-{n}");
        n += 1;
    }
    slug
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn slug_of(
    input: &LlmInput,
    original: Option<&Original>,
    preset: Preset,
    others: &[String],
) -> Result<String> {
    let original_slug = original.and_then(|o| o.slug.as_deref());
    let slug = input
        .slug
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(original_slug)
        .map_or_else(|| default_slug(preset.as_str(), others), str::to_owned);
    if original_slug.is_some_and(|before| before != slug) {
        return Err(field("slug", "cannot change after create"));
    }
    if others.contains(&slug) {
        return Err(field(
            "slug",
            "already used by another Connection of this Workspace",
        ));
    }
    if !valid_slug(&slug) {
        return Err(field("slug", "only a-z, 0-9 and -"));
    }
    Ok(slug)
}

fn assert_complete(preset: Preset, config: &ProviderConfig, secret: &str) -> Result<()> {
    let bad = invalid_fields(config);
    if !bad.is_empty() {
        return Err(Error::Fields(
            bad.into_iter()
                .map(|path| FieldError {
                    path: path.to_owned(),
                    message: "malformed value".to_owned(),
                })
                .collect(),
        ));
    }
    if preset == Preset::BedrockIam
        && !secret.is_empty()
        && !is_encrypted(secret)
        && parse_iam_secret(secret).is_none()
    {
        return Err(field("secret", IAM_SECRET_SHAPE));
    }
    let missing = preset.missing_fields(config);
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Error::Fields(
            missing
                .into_iter()
                .map(|path| FieldError {
                    path: path.to_owned(),
                    message: format!("required for {}", preset.as_str()),
                })
                .collect(),
        ))
    }
}

#[derive(FromRow)]
struct Original {
    id: i64,
    kind: String,
    slug: Option<String>,
    provider: Option<String>,
    config: Json<Value>,
    secret: Option<String>,
}

/// Where a saved Connection stands after the transaction: what the gateway has to learn about it.
struct Written {
    workspace: i64,
    workspace_slug: String,
    connection: i64,
    slug: String,
    preset: Preset,
    secret: Option<String>,
    tiers: BTreeMap<String, String>,
}

fn tiers_for(
    current: &BTreeMap<String, String>,
    slugs: &[String],
    slug: &str,
    preset: Preset,
    update: bool,
) -> BTreeMap<String, String> {
    let defaults = preset.def().default_models;
    TIERS
        .iter()
        .zip(TIER_ENUM)
        .enumerate()
        .map(|(index, (name, tier))| {
            let value = current.get(*name).map(String::as_str);
            let own = value.filter(|v| v.starts_with(&format!("{slug}/")));
            let chosen = match own {
                Some(_) if update && defaults.is_some() => {
                    format!("{slug}/{}", defaults.map_or("", |all| all[index]))
                }
                Some(own) => own.to_owned(),
                None => {
                    let elsewhere = slugs
                        .iter()
                        .any(|other| value.is_some_and(|v| v.starts_with(&format!("{other}/"))));
                    if elsewhere {
                        value.unwrap_or_default().to_owned()
                    } else {
                        let model = defaults
                            .map(|all| all[index])
                            .or(value)
                            .unwrap_or_else(|| default_model(tier));
                        format!("{slug}/{model}")
                    }
                }
            };
            ((*name).to_owned(), chosen)
        })
        .collect()
}

async fn write(
    sv: &Services<'_>,
    conn: &mut PgConnection,
    workspace: i64,
    input: &LlmInput,
) -> Result<Written> {
    let ws: Workspace = sqlx::query_as(concat!(
        "SELECT ",
        workspace_columns!(),
        " FROM workspaces WHERE id = $1 FOR UPDATE"
    ))
    .bind(workspace)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::NotFound)?;
    let original: Option<Original> = match input.id {
        None => None,
        Some(id) => {
            let found: Original = sqlx::query_as(
                "SELECT id, kind, slug, provider, config, secret FROM connections
                 WHERE id = $1 AND workspace_id = $2 FOR UPDATE",
            )
            .bind(id)
            .bind(workspace)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
            if found.kind != "llm-provider" {
                return Err(Error::refused("A Connection cannot change its kind."));
            }
            Some(found)
        }
    };
    let name = input.name.trim();
    if name.is_empty() {
        return Err(field("name", "This field is required."));
    }
    let provider = [
        input.provider.as_str(),
        original
            .as_ref()
            .and_then(|o| o.provider.as_deref())
            .unwrap_or_default(),
        "anthropic",
    ]
    .into_iter()
    .find(|p| !p.is_empty())
    .unwrap_or("anthropic");
    let preset = Preset::ALL
        .into_iter()
        .find(|preset| preset.as_str() == provider)
        .ok_or_else(|| field("provider", "This field has an invalid selection."))?;
    let mut config = original
        .as_ref()
        .and_then(|o| o.config.0.as_object().cloned())
        .unwrap_or_default();
    if let Some(mockups) = &input.writes_mockups {
        config.insert("writesMockups".to_owned(), json!(mockups));
    }
    for (key, value) in &input.fields {
        if PRESET_FIELDS.contains(&key.as_str()) {
            config.insert(key.clone(), json!(value));
        }
    }
    let others: Vec<String> = llm_connections(&mut *conn, workspace)
        .await?
        .into_iter()
        .filter(|row| Some(row.id) != input.id)
        .map(|row| row.slug)
        .collect();
    let slug = slug_of(input, original.as_ref(), preset, &others)?;
    assert_complete(preset, &strings(&config), input.secret.expose())?;
    if preset.def().auth == Auth::Ambient {
        lock_ambient(conn).await?;
        let workspaces: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
            .fetch_one(&mut *conn)
            .await?;
        if workspaces != 1 {
            return Err(field("provider", AMBIENT_ONE_WORKSPACE));
        }
    }
    let sealed = if input.secret.expose().is_empty() {
        None
    } else {
        Some(seal(sv.keys, input.secret.expose())?)
    };
    let stored = save_row(
        sv,
        conn,
        workspace,
        input.id,
        (name, preset, &slug),
        &config,
        sealed.as_deref(),
    )
    .await?;
    let mut unit_changed = false;
    let rows = llm_connections(&mut *conn, workspace).await?;
    let slugs: Vec<String> = rows.iter().map(|row| row.slug.clone()).collect();
    let before_preset = original
        .as_ref()
        .and_then(|o| Preset::of(o.provider.as_deref()));
    let tiers = if original.is_none() || before_preset != Some(preset) {
        let tiers = tiers_for(
            &ws.model_by_tier.0,
            &slugs,
            &slug,
            preset,
            original.is_some(),
        );
        let unit = unit_of(&rows);
        if ws.budget_unit != unit || ws.model_by_tier.0 != tiers {
            unit_changed = ws.budget_unit != unit;
            sqlx::query(
                "UPDATE workspaces SET budget_unit = $2, model_by_tier = $3, updated_at = $4 WHERE id = $1",
            )
            .bind(workspace)
            .bind(unit)
            .bind(Json(&tiers))
            .bind(sv.now)
            .execute(&mut *conn)
            .await?;
        }
        tiers
    } else {
        ws.model_by_tier.0.clone()
    };
    let written = Written {
        workspace,
        workspace_slug: ws.slug,
        connection: stored,
        slug,
        preset,
        secret: sealed.or_else(|| original.and_then(|o| o.secret)),
        tiers,
    };
    if sv.gateway.enabled() {
        if unit_changed {
            update_key(sv, conn, workspace).await?;
        }
        publish_files(sv, &mut *conn, &written).await?;
    }
    Ok(written)
}

async fn save_row(
    sv: &Services<'_>,
    conn: &mut PgConnection,
    workspace: i64,
    id: Option<i64>,
    (name, preset, slug): (&str, Preset, &str),
    config: &Map<String, Value>,
    secret: Option<&str>,
) -> Result<i64> {
    let taken = |error: sqlx::Error| {
        if unique_violation(&error, "connections_workspace_id_slug_key") {
            field(
                "slug",
                "already used by another Connection of this Workspace",
            )
        } else {
            error.into()
        }
    };
    let saved: i64 = match id {
        Some(id) => sqlx::query_scalar(
            "UPDATE connections SET name = $2, provider = $3, slug = $4, config = $5,
               secret = COALESCE($6, secret), updated_at = $7 WHERE id = $1 RETURNING id",
        )
        .bind(id)
        .bind(name)
        .bind(preset.as_str())
        .bind(slug)
        .bind(Json(config))
        .bind(secret)
        .bind(sv.now)
        .fetch_one(conn)
        .await
        .map_err(taken)?,
        None => sqlx::query_scalar(
            "INSERT INTO connections
               (workspace_id, name, kind, provider, slug, config, secret, created_at, updated_at)
             VALUES ($1, $2, 'llm-provider', $3, $4, $5, $6, $7, $7) RETURNING id",
        )
        .bind(workspace)
        .bind(name)
        .bind(preset.as_str())
        .bind(slug)
        .bind(Json(config))
        .bind(secret)
        .bind(sv.now)
        .fetch_one(conn)
        .await
        .map_err(taken)?,
    };
    Ok(saved)
}

async fn update_key(sv: &Services<'_>, conn: &mut PgConnection, workspace: i64) -> Result<()> {
    let key = key_workspace(conn, workspace).await?;
    sv.gateway.ensure_key(sv.keys, &key).await?;
    Ok(())
}

async fn publish_files(
    sv: &Services<'_>,
    db: impl PgExecutor<'_>,
    written: &Written,
) -> Result<()> {
    let dir = sv.gateway.config_dir();
    let def = written.preset.def();
    if def.auth == Auth::File
        && let Some(stored) = &written.secret
    {
        write_provider(
            &dir,
            &written.workspace_slug,
            &written.slug,
            &decrypt(sv.keys, stored)?,
            def.secret_ext,
        )
        .await?;
    }
    let stale = match (def.auth, def.secret_ext) {
        (Auth::File, SecretExt::Key) => vec![SecretExt::Json],
        (Auth::File, SecretExt::Json) => vec![SecretExt::Key],
        _ => vec![SecretExt::Key, SecretExt::Json],
    };
    remove_provider(&dir, &written.workspace_slug, &written.slug, &stale).await?;
    sv.gateway.render_models(db, sv.keys).await?;
    Ok(())
}

async fn verify_if_on(sv: &Services<'_>, written: &Written) -> Result<()> {
    if sv.gateway.enabled() && sv.gateway.config.url.is_some() {
        verify(sv, written).await?;
    }
    Ok(())
}

async fn verify(sv: &Services<'_>, written: &Written) -> Result<()> {
    let prefix = format!("{}/", written.slug);
    let cheapest = TIERS
        .iter()
        .filter_map(|tier| written.tiers.get(*tier))
        .find(|value| value.starts_with(&prefix))
        .cloned()
        .unwrap_or_else(|| {
            let model = written
                .preset
                .def()
                .default_models
                .map_or_else(|| default_model(Tier::Cheap), |all| all[0]);
            format!("{prefix}{model}")
        });
    let stored: Option<String> =
        sqlx::query_scalar("SELECT gateway_key FROM workspaces WHERE id = $1")
            .bind(written.workspace)
            .fetch_one(sv.pool)
            .await?;
    let key = decrypt(
        sv.keys,
        &stored
            .ok_or_else(|| crate::gateway::GatewayError::NoKey(written.workspace_slug.clone()))?,
    )?;
    let outcome = sv
        .gateway
        .verify_provider(&written.workspace_slug, &key, &cheapest, sv.now)
        .await;
    connections::record_verification(sv.pool, written.connection, &outcome, sv.now).await
}

/// Creates or changes an LLM provider Connection of `workspace`. The tiers and the budget unit follow
/// the preset; the gateway gets the key file and the model list and is asked once whether the key works.
pub async fn save(sv: &Services<'_>, workspace: i64, input: &LlmInput) -> Result<Connection> {
    let written = db::transaction(sv.pool, async |conn: &mut PgConnection| {
        write(sv, conn, workspace, input).await
    })
    .await?;
    verify_if_on(sv, &written).await?;
    connections::find(sv.pool, written.connection)
        .await?
        .ok_or(Error::NotFound)
}

/// Writes the key file again, renders the models and checks the key, without changing the row.
pub async fn republish(sv: &Services<'_>, workspace: i64, id: i64) -> Result<Connection> {
    let row: Original = sqlx::query_as(
        "SELECT id, kind, slug, provider, config, secret FROM connections
         WHERE id = $1 AND workspace_id = $2",
    )
    .bind(id)
    .bind(workspace)
    .fetch_optional(sv.pool)
    .await?
    .filter(|row: &Original| row.kind == "llm-provider")
    .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let slug = row.slug.ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let ws = super::workspaces::find(sv.pool, workspace)
        .await?
        .ok_or(Error::NotFound)?;
    let written = Written {
        workspace,
        workspace_slug: ws.slug,
        connection: row.id,
        slug,
        preset: Preset::of(row.provider.as_deref()).unwrap_or(Preset::Anthropic),
        secret: row.secret,
        tiers: ws.model_by_tier.0,
    };
    if sv.gateway.enabled() {
        publish_files(sv, sv.pool, &written).await?;
    }
    verify_if_on(sv, &written).await?;
    connections::find(sv.pool, id).await?.ok_or(Error::NotFound)
}

/// Deletes an LLM provider Connection no tier points at; its key file and model entries go with it.
pub async fn delete(sv: &Services<'_>, workspace: i64, id: i64) -> Result<()> {
    db::transaction(sv.pool, async |conn: &mut PgConnection| {
        let ws: Workspace = sqlx::query_as(concat!(
            "SELECT ",
            workspace_columns!(),
            " FROM workspaces WHERE id = $1 FOR UPDATE"
    ))
        .bind(workspace)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(Error::NotFound)?;
        let slug: String = sqlx::query_scalar(
            "SELECT slug FROM connections WHERE id = $1 AND workspace_id = $2 AND kind = 'llm-provider'",
        )
        .bind(id)
        .bind(workspace)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
        let prefix = format!("{slug}/");
        let used: Vec<&str> = TIERS
            .iter()
            .copied()
            .filter(|tier| ws.model_by_tier.0.get(*tier).is_some_and(|v| v.starts_with(&prefix)))
            .collect();
        if !used.is_empty() {
            return Err(Error::refused(format!(
                "Connection \"{slug}\" is used by the tier(s) {}; point them at another Connection first",
                used.join(", ")
            )));
        }
        sqlx::query("DELETE FROM connections WHERE id = $1")
            .bind(id)
            .execute(&mut *conn)
            .await?;
        let rows = llm_connections(&mut *conn, workspace).await?;
        let unit_changed = !rows.is_empty() && ws.budget_unit != unit_of(&rows);
        if unit_changed {
            sqlx::query("UPDATE workspaces SET budget_unit = $2, updated_at = $3 WHERE id = $1")
                .bind(workspace)
                .bind(unit_of(&rows))
                .bind(sv.now)
                .execute(&mut *conn)
                .await?;
        }
        if sv.gateway.enabled() {
            if unit_changed {
                update_key(sv, conn, workspace).await?;
            }
            remove_provider(&sv.gateway.config_dir(), &ws.slug, &slug, &[]).await?;
            sv.gateway.render_models(&mut *conn, sv.keys).await?;
        }
        Ok(())
    })
    .await
}
