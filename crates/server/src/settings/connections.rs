//! Connection rows, forge Connections, their secrets and verification. LLM provider Connections add the
//! rules of `llm`.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};

use super::guards::{NOT_IN_WORKSPACE, blocked_by_connection};
use super::{Error, FieldError, Result, Services, llm};
use crate::auth::hex;
use crate::config::Keys;
use crate::config::Secret;
use crate::secrets::{decrypt, seal};

macro_rules! connection_columns {
    () => {
        "id, workspace_id, name, kind, provider, slug, config,
    secret IS NOT NULL AS has_secret, webhook_secret IS NOT NULL AS has_webhook_secret,
    webhook_delivered_at, capabilities, created_at, updated_at"
    };
}

/// A Connection row. Its secrets are never part of it.
#[derive(Debug, Clone, FromRow)]
pub struct Connection {
    pub id: i64,
    pub workspace_id: i64,
    pub name: String,
    pub kind: String,
    pub provider: Option<String>,
    pub slug: Option<String>,
    pub config: Json<Value>,
    pub has_secret: bool,
    pub has_webhook_secret: bool,
    pub webhook_delivered_at: Option<DateTime<Utc>>,
    pub capabilities: Option<Json<Value>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub async fn find(db: impl PgExecutor<'_>, id: i64) -> Result<Option<Connection>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        connection_columns!(),
        " FROM connections WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?)
}

pub async fn list(db: impl PgExecutor<'_>, workspace: i64) -> Result<Vec<Connection>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        connection_columns!(),
        " FROM connections WHERE workspace_id = $1 ORDER BY id"
    ))
    .bind(workspace)
    .fetch_all(db)
    .await?)
}

/// What the forge code needs of a Connection: the decrypted secret and the stored settings.
#[derive(Debug, Clone)]
pub struct ConnectionInput {
    pub id: i64,
    pub kind: String,
    pub config: Value,
    pub secret: Option<Secret>,
    pub capabilities: Value,
}

pub async fn connection_input(
    db: impl PgExecutor<'_>,
    keys: &Keys,
    id: i64,
) -> Result<ConnectionInput> {
    let (kind, config, secret, capabilities): (
        String,
        Json<Value>,
        Option<String>,
        Option<Json<Value>>,
    ) = sqlx::query_as("SELECT kind, config, secret, capabilities FROM connections WHERE id = $1")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(Error::NotFound)?;
    Ok(ConnectionInput {
        id,
        kind,
        config: config.0,
        secret: secret
            .map(|stored| decrypt(keys, &stored).map(Secret::new))
            .transpose()?,
        capabilities: capabilities.map_or_else(|| json!({}), |c| c.0),
    })
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::Bool(flag)) => *flag,
        _ => false,
    }
}

/// A GitHub Connection that authenticates as an App rather than with a token.
#[must_use]
pub fn is_github_app(kind: &str, config: &Value) -> bool {
    kind == "github" && truthy(config.get("appId")) && truthy(config.get("installationId"))
}

#[must_use]
pub fn credential_name(kind: &str, config: &Value) -> &'static str {
    if is_github_app(kind, config) {
        "the App credentials"
    } else {
        "the token"
    }
}

/// The web address of the forge: `https://github.com`, or the GitLab base URL without a trailing slash.
pub fn web_origin(kind: &str, config: &Value) -> Result<String> {
    if kind != "gitlab" {
        return Ok("https://github.com".to_owned());
    }
    let base = config
        .get("baseUrl")
        .and_then(Value::as_str)
        .filter(|base| !base.is_empty())
        .unwrap_or("https://gitlab.com");
    let url = reqwest::Url::parse(base).map_err(|_| Error::refused("Invalid URL"))?;
    if url.scheme() != "https" {
        return Err(Error::refused("the GitLab base URL must be https"));
    }
    Ok(format!(
        "{}{}",
        url.origin().ascii_serialization(),
        url.path().trim_end_matches('/')
    ))
}

fn app_errors(form: &ForgeInput, keeps_secret: bool) -> Vec<FieldError> {
    let mut errors: Vec<FieldError> = [
        ("appId", &form.app_id),
        ("installationId", &form.installation_id),
    ]
    .into_iter()
    .filter(|(_, value)| value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()))
    .map(|(path, _)| FieldError {
        path: path.to_owned(),
        message: "Enter the number shown in GitHub.".to_owned(),
    })
    .collect();
    if !keeps_secret && form.secret.expose().is_empty() {
        errors.push(FieldError {
            path: "secret".to_owned(),
            message: "Paste the App private key.".to_owned(),
        });
    }
    errors
}

/// The `config` a forge Connection form stands for. `before` is the stored config of the Connection the
/// form changes: an `apiUrl` it holds is kept, and an App Connection keeps its private key.
pub fn forge_config(before: Option<&Value>, form: &ForgeInput) -> Result<Value> {
    if form.kind == "gitlab" {
        let origin = web_origin("gitlab", &json!({ "baseUrl": form.base_url }))?;
        return Ok(json!({ "baseUrl": origin }));
    }
    let mut config = Map::new();
    if let Some(api_url) = before.and_then(|b| b.get("apiUrl")).and_then(Value::as_str) {
        config.insert("apiUrl".to_owned(), json!(api_url));
    }
    let keeps = before.is_some_and(|b| is_github_app("github", b));
    if form.auth != "app" {
        if keeps && form.secret.expose().is_empty() {
            return Err(Error::field("secret", "Enter a personal access token."));
        }
        return Ok(Value::Object(config));
    }
    let errors = app_errors(form, keeps);
    if !errors.is_empty() {
        return Err(Error::Fields(errors));
    }
    config.insert("appId".to_owned(), json!(form.app_id));
    config.insert("installationId".to_owned(), json!(form.installation_id));
    Ok(Value::Object(config))
}

/// The Connection form of a forge: `kind` is `github` or `gitlab`.
#[derive(Debug, Clone, Default)]
pub struct ForgeInput {
    pub id: Option<i64>,
    pub kind: String,
    pub name: String,
    pub auth: String,
    pub base_url: String,
    pub app_id: String,
    pub installation_id: String,
    pub secret: Secret,
}

/// Creates or changes a forge Connection of `workspace`. A new secret is stored sealed and clears the
/// last verification.
pub async fn save_forge(
    sv: &Services<'_>,
    workspace: i64,
    form: &ForgeInput,
) -> Result<Connection> {
    if !["github", "gitlab"].contains(&form.kind.as_str()) {
        return Err(Error::field("kind", "This field has an invalid selection."));
    }
    let name = form.name.trim();
    if name.is_empty() {
        return Err(Error::field("name", "This field is required."));
    }
    let sealed = if form.secret.expose().is_empty() {
        None
    } else {
        Some(seal(sv.keys, form.secret.expose())?)
    };
    let id = match form.id {
        None => {
            let config = forge_config(None, form)?;
            sqlx::query_scalar(
                "INSERT INTO connections (workspace_id, name, kind, config, secret, created_at, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $6) RETURNING id",
            )
            .bind(workspace)
            .bind(name)
            .bind(&form.kind)
            .bind(Json(config))
            .bind(sealed)
            .bind(sv.now)
            .fetch_one(sv.pool)
            .await?
        }
        Some(id) => {
            let (kind, before, capabilities): (String, Json<Value>, Option<Json<Value>>) =
                sqlx::query_as(
                    "SELECT kind, config, capabilities FROM connections WHERE id = $1 AND workspace_id = $2",
                )
                .bind(id)
                .bind(workspace)
                .fetch_optional(sv.pool)
                .await?
                .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
            if kind != form.kind {
                return Err(Error::refused("A Connection cannot change its kind."));
            }
            let config = forge_config(Some(&before.0), form)?;
            let capabilities = capabilities.map(|c| c.0);
            let capabilities = match (&sealed, capabilities) {
                (Some(_), Some(Value::Object(mut caps))) => {
                    caps.remove("verifiedAt");
                    caps.remove("lastError");
                    Some(Value::Object(caps))
                }
                (_, other) => other,
            };
            sqlx::query(
                "UPDATE connections SET name = $2, config = $3, secret = COALESCE($4, secret),
                   capabilities = $5, updated_at = $6 WHERE id = $1",
            )
            .bind(id)
            .bind(name)
            .bind(Json(config))
            .bind(sealed)
            .bind(capabilities.map(Json))
            .bind(sv.now)
            .execute(sv.pool)
            .await?;
            id
        }
    };
    find(sv.pool, id).await?.ok_or(Error::NotFound)
}

/// Stores the outcome of a verification in `capabilities`: `verifiedAt` on success, `lastError` on
/// failure, the other one cleared.
pub async fn record_verification(
    db: impl PgExecutor<'_>,
    id: i64,
    outcome: &std::result::Result<DateTime<Utc>, String>,
    now: DateTime<Utc>,
) -> Result<()> {
    let (verified, failed) = match outcome {
        Ok(at) => (Some(crate::api::iso(*at)), None),
        Err(message) => (None, Some(message.clone())),
    };
    sqlx::query(
        "UPDATE connections SET
           capabilities = (COALESCE(capabilities, '{}') - 'verifiedAt' - 'lastError')
                          || jsonb_strip_nulls(jsonb_build_object('verifiedAt', $2::text, 'lastError', $3::text)),
           updated_at = $4
         WHERE id = $1",
    )
    .bind(id)
    .bind(verified)
    .bind(failed)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// The sentence for a forge that refused the credential (`refused`) or could not be asked.
#[must_use]
pub fn verification_sentence(kind: &str, config: &Value, message: &str, refused: bool) -> String {
    let lead = if refused {
        "The forge did not accept"
    } else {
        "Could not verify"
    };
    format!("{lead} {}: {message}", credential_name(kind, config))
}

/// Makes a new webhook secret for a forge Connection and returns it; it is stored sealed and shown once.
pub async fn create_webhook_secret(sv: &Services<'_>, workspace: i64, id: i64) -> Result<String> {
    let kind: String =
        sqlx::query_scalar("SELECT kind FROM connections WHERE id = $1 AND workspace_id = $2")
            .bind(id)
            .bind(workspace)
            .fetch_optional(sv.pool)
            .await?
            .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    if kind == "llm-provider" {
        return Err(Error::refused("Only forge Connections have a webhook."));
    }
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    let secret = hex(&bytes);
    sqlx::query("UPDATE connections SET webhook_secret = $2, updated_at = $3 WHERE id = $1")
        .bind(id)
        .bind(seal(sv.keys, &secret)?)
        .bind(sv.now)
        .execute(sv.pool)
        .await?;
    Ok(secret)
}

/// Deletes a Connection nothing points at. LLM provider Connections go through `llm::delete`.
pub async fn delete(sv: &Services<'_>, workspace: i64, id: i64) -> Result<()> {
    let kind: String =
        sqlx::query_scalar("SELECT kind FROM connections WHERE id = $1 AND workspace_id = $2")
            .bind(id)
            .bind(workspace)
            .fetch_optional(sv.pool)
            .await?
            .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    if kind == "llm-provider" {
        return llm::delete(sv, workspace, id).await;
    }
    let blocked = blocked_by_connection(sv.pool, id).await?;
    if !blocked.is_empty() {
        return Err(Error::refused(format!("Still referenced by {blocked}.")));
    }
    sqlx::query("DELETE FROM connections WHERE id = $1")
        .bind(id)
        .execute(sv.pool)
        .await?;
    Ok(())
}
