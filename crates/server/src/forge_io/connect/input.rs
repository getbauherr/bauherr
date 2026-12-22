use bauherr_forge::ForgeKind;
use reqwest::Url;
use serde_json::{Map, Value};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};

use super::ConnectError;
use crate::config::{Keys, Secret};
use crate::secrets;

/// A forge Connection as the forge code needs it: the secret is decrypted.
#[derive(Debug, Clone)]
pub struct ConnectionInput {
    pub id: i64,
    pub kind: ForgeKind,
    pub config: Map<String, Value>,
    pub secret: Option<Secret>,
    pub capabilities: Map<String, Value>,
}

/// One input of the Connection form that does not validate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub path: &'static str,
    pub message: &'static str,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    kind: String,
    config: Json<Map<String, Value>>,
    secret: Option<String>,
    capabilities: Option<Json<Map<String, Value>>>,
}

/// The forge Connection `id` with its secret opened; `None` when there is none, or it is a model provider.
pub async fn connection_input(
    db: impl PgExecutor<'_>,
    keys: &Keys,
    id: i64,
) -> Result<Option<ConnectionInput>, ConnectError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, kind, config, secret, capabilities FROM connections
         WHERE id = $1 AND kind IN ('github', 'gitlab')",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.map(|row| {
        let secret = row
            .secret
            .filter(|raw| !raw.is_empty())
            .map(|raw| secrets::decrypt(keys, &raw).map(Secret::new))
            .transpose()?;
        Ok(ConnectionInput {
            id: row.id,
            kind: if row.kind == "gitlab" {
                ForgeKind::Gitlab
            } else {
                ForgeKind::Github
            },
            config: row.config.0,
            secret,
            capabilities: row.capabilities.map(|c| c.0).unwrap_or_default(),
        })
    })
    .transpose()
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(_) => true,
    }
}

fn text<'a>(config: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    config.get(key).and_then(Value::as_str)
}

/// The GitLab web origin plus an optional path prefix, no trailing slash; `https://github.com` for GitHub.
pub fn web_origin(kind: ForgeKind, config: &Map<String, Value>) -> Result<String, ConnectError> {
    if kind != ForgeKind::Gitlab {
        return Ok("https://github.com".to_owned());
    }
    let base = text(config, "baseUrl")
        .filter(|base| !base.is_empty())
        .unwrap_or("https://gitlab.com");
    let url = Url::parse(base).map_err(|_| ConnectError::BaseUrl("Invalid URL"))?;
    if url.scheme() != "https" {
        return Err(ConnectError::BaseUrl("the GitLab base URL must be https"));
    }
    Ok(format!(
        "{}{}",
        url.origin().ascii_serialization(),
        url.path().trim_end_matches('/')
    ))
}

#[must_use]
pub fn is_github_app(kind: ForgeKind, config: &Map<String, Value>) -> bool {
    kind == ForgeKind::Github && truthy(config.get("appId")) && truthy(config.get("installationId"))
}

/// What the Admin entered in the Connection form: "the App credentials" or "the token".
#[must_use]
pub fn credential_name(kind: ForgeKind, config: &Map<String, Value>) -> &'static str {
    if is_github_app(kind, config) {
        "the App credentials"
    } else {
        "the token"
    }
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn app_errors(field: &impl Fn(&str) -> String, keeps_key: bool) -> Vec<FieldError> {
    let mut errors: Vec<FieldError> = [("appId", "appId"), ("installationId", "installationId")]
        .into_iter()
        .filter(|(name, _)| !digits(&field(name)))
        .map(|(_, path)| FieldError {
            path,
            message: "Enter the number shown in GitHub.",
        })
        .collect();
    if !keeps_key && field("secret").is_empty() {
        errors.push(FieldError {
            path: "secret",
            message: "Paste the App private key.",
        });
    }
    errors
}

/// The `config` of a forge Connection from the form. `before` is the stored Connection when it is edited.
pub fn forge_config(
    before: Option<&ConnectionInput>,
    kind: ForgeKind,
    field: impl Fn(&str) -> String,
) -> Result<Map<String, Value>, ConnectError> {
    if kind == ForgeKind::Gitlab {
        let given = Map::from_iter([("baseUrl".to_owned(), Value::String(field("baseUrl")))]);
        let origin = web_origin(kind, &given)?;
        return Ok(Map::from_iter([(
            "baseUrl".to_owned(),
            Value::String(origin),
        )]));
    }
    let mut config = Map::new();
    if let Some(api_url) = before.and_then(|b| text(&b.config, "apiUrl")) {
        config.insert("apiUrl".to_owned(), Value::String(api_url.to_owned()));
    }
    let keeps_key = before.is_some_and(|b| is_github_app(b.kind, &b.config));
    if field("auth") != "app" {
        if keeps_key && field("secret").is_empty() {
            return Err(ConnectError::Fields(vec![FieldError {
                path: "secret",
                message: "Enter a personal access token.",
            }]));
        }
        return Ok(config);
    }
    let errors = app_errors(&field, keeps_key);
    if !errors.is_empty() {
        return Err(ConnectError::Fields(errors));
    }
    config.insert("appId".to_owned(), Value::String(field("appId")));
    config.insert(
        "installationId".to_owned(),
        Value::String(field("installationId")),
    );
    Ok(config)
}
