use std::path::Path;

use serde_yaml_ng::{Mapping, Value};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};
use tokio::sync::Mutex;

use super::files::{provider_file, write_private};
use super::providers::{Auth, KEY_HEADERS, Preset, ProviderConfig};
use super::yaml::object_at;
use super::{Gateway, GatewayError};
use crate::config::Keys;
use crate::secrets::decrypt;

pub const KEY_LOCATION: &str = "coalesce(request.headers[\"x-agw-key\"], request.headers[\"x-api-key\"], \
     request.headers[\"x-goog-api-key\"], request.headers[\"authorization\"].stripPrefix(\"Bearer \"))";
const OLD_KEY_LOCATION: &str = "coalesce(request.headers[\"x-agw-key\"], request.headers[\"authorization\"].stripPrefix(\"Bearer \"))";

/// The `user` the gateway logs for a request: the key's owner, else its name.
pub const KEY_NAME_AS_USER_V17_DEFAULT: &str = "coalesce(apiKey[\"agentgateway.dev/owner\"], apiKey.user, \
     apiKey.name, apiKey.owner, jwt.sub, jwt.email, basicAuth.username, \
     source.identity.namespace + \"/\" + source.identity.serviceAccount, source.subjectCn, null)";

/// Columns the gateway's access log gets from the headers our agents send.
pub const SESSION_LOG_FIELDS: [(&str, &str); 3] = [
    ("session", "request.headers[\"x-bauherr-session\"]"),
    ("role", "request.headers[\"x-bauherr-role\"]"),
    (
        "client",
        "coalesce(request.headers[\"x-bauherr-client\"], request.headers[\"user-agent\"])",
    ),
];

static CONFIG_LOCK: Mutex<()> = Mutex::const_new(());

fn is_unset(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => true,
        Some(Value::String(text)) => text.is_empty(),
        Some(_) => false,
    }
}

fn model_named<'a>(models: &'a [Value], name: &str) -> Option<(usize, &'a Value)> {
    models
        .iter()
        .enumerate()
        .find(|(_, model)| model.get("name").and_then(Value::as_str) == Some(name))
}

fn add_session_log_fields(root: &mut Mapping) {
    let Some(frontend) = object_at(root, "frontendPolicies") else {
        return;
    };
    let Some(log) = object_at(frontend, "accessLog") else {
        return;
    };
    let Some(database) = object_at(log, "database") else {
        return;
    };
    let Some(add) = object_at(database, "add") else {
        return;
    };
    for (key, expression) in SESSION_LOG_FIELDS {
        if add.get(key).is_none_or(Value::is_null) {
            add.insert(key.into(), expression.into());
        }
    }
}

fn upgrade_key_location(llm: &mut Mapping) {
    let expression = llm
        .get_mut("policies")
        .and_then(|policies| policies.get_mut("apiKey"))
        .and_then(|key| key.get_mut("location"))
        .and_then(|location| location.get_mut("expression"));
    if let Some(expression) = expression
        && expression.as_str() == Some(OLD_KEY_LOCATION)
    {
        *expression = KEY_LOCATION.into();
    }
}

fn strip_key_headers(models: &mut [Value]) {
    for model in models.iter_mut().filter_map(Value::as_mapping_mut) {
        if model.get("name").and_then(Value::as_str) != Some("sub/*") {
            continue;
        }
        let Some(headers) = object_at(model, "requestHeaders") else {
            continue;
        };
        let mut remove: Vec<Value> = headers
            .get("remove")
            .and_then(Value::as_sequence)
            .cloned()
            .unwrap_or_default();
        for header in KEY_HEADERS {
            if !remove.iter().any(|known| known.as_str() == Some(header)) {
                remove.push(header.into());
            }
        }
        headers.insert("remove".into(), Value::Sequence(remove));
    }
}

fn add_claude_model(models: &mut Vec<Value>) {
    if model_named(models, "claude-*").is_some() {
        return;
    }
    let Some((at, Value::Mapping(sub))) = model_named(models, "sub/*") else {
        return;
    };
    let mut copy = sub.clone();
    copy.remove("transformation");
    copy.insert("name".into(), "claude-*".into());
    models.insert(at + 1, Value::Mapping(copy));
}

fn pin_user_attribute(root: &mut Mapping) {
    let Some(config) = object_at(root, "config") else {
        return;
    };
    let Some(attributes) = object_at(config, "standardAttributes") else {
        return;
    };
    if is_unset(attributes.get("user")) {
        attributes.insert("user".into(), KEY_NAME_AS_USER_V17_DEFAULT.into());
    }
}

/// Brings a gateway config up to what the server relies on: the session log fields, every key header
/// accepted and stripped, the `claude-*` model next to `sub/*`, the key name as logged user, and the
/// price catalog files. Idempotent; returns whether `cfg` changed. Keys it does not know stay as they are.
pub fn ensure_managed(cfg: &mut Value, config_dir: &Path, catalog_files: &[String]) -> bool {
    let Some(root) = cfg.as_mapping_mut() else {
        return false;
    };
    let before = root.clone();
    add_session_log_fields(root);
    if let Some(llm) = root.get_mut("llm").and_then(Value::as_mapping_mut) {
        upgrade_key_location(llm);
        if let Some(models) = llm.get_mut("models").and_then(Value::as_sequence_mut) {
            strip_key_headers(models);
            add_claude_model(models);
        }
    }
    pin_user_attribute(root);
    if !catalog_files.is_empty()
        && let Some(config) = object_at(root, "config")
    {
        let files = catalog_files
            .iter()
            .map(|file| {
                let path = config_dir.join("catalogs").join(file);
                super::yaml::map([("file", path.to_string_lossy().as_ref().into())])
            })
            .collect();
        config.insert("modelCatalog".into(), Value::Sequence(files));
    }
    *root != before
}

async fn catalog_files(config_dir: &Path) -> Vec<String> {
    let Ok(mut entries) = tokio::fs::read_dir(config_dir.join("catalogs")).await else {
        return Vec::new();
    };
    let mut files = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        if let Some(name) = entry
            .file_name()
            .to_str()
            .filter(|name| Path::new(name).extension().is_some_and(|ext| ext == "json"))
        {
            files.push(name.to_owned());
        }
    }
    files.sort();
    files
}

async fn write_config(path: &Path, cfg: &Value) -> Result<(), GatewayError> {
    let id = super::random_hex(8)?;
    let tmp = path.with_file_name(format!("config.yaml.{id}.tmp"));
    write_private(&tmp, &serde_yaml_ng::to_string(cfg)?).await?;
    tokio::fs::rename(tmp, path).await?;
    Ok(())
}

/// A stored LLM provider Connection and the Workspace it belongs to.
#[derive(Debug, FromRow)]
pub struct LlmConnection {
    pub workspace_slug: String,
    pub slug: Option<String>,
    pub provider: Option<String>,
    pub config: Json<serde_json::Value>,
    pub secret: Option<String>,
}

fn provider_config(config: &serde_json::Value) -> ProviderConfig {
    config
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
        .collect()
}

/// The model entry of a Connection, keyed `<workspace>/<connection>`. `None` when the Connection cannot
/// be served yet: no slug, or no saved secret for a preset that needs one.
pub fn render_entry(
    config_dir: &Path,
    keys: &Keys,
    conn: &LlmConnection,
) -> Result<Option<(String, Value)>, GatewayError> {
    let preset = Preset::of(conn.provider.as_deref())
        .ok_or_else(|| GatewayError::UnknownPreset(conn.provider.clone().unwrap_or_default()))?;
    let def = preset.def();
    let secret = match (&conn.secret, def.auth) {
        (Some(stored), Auth::Inline) => Some(decrypt(keys, stored)?),
        _ => None,
    };
    let Some(slug) = conn.slug.as_deref() else {
        return Ok(None);
    };
    if def.auth != Auth::Ambient && conn.secret.is_none() {
        return Ok(None);
    }
    let name = format!("{}/{slug}", conn.workspace_slug);
    let file = provider_file(config_dir, &conn.workspace_slug, slug, def.secret_ext);
    let entry = preset.render(
        &name,
        &provider_config(&conn.config),
        &file.to_string_lossy(),
        secret.as_deref(),
    )?;
    Ok(Some((name, entry)))
}

impl Gateway {
    /// Applies [`ensure_managed`] to the gateway's `config.yaml`; writes only when something changed.
    /// A missing or empty file is left alone.
    pub async fn sync_managed_config(&self) -> Result<bool, GatewayError> {
        let _writer = CONFIG_LOCK.lock().await;
        let dir = self.config_dir();
        let path = dir.join("config.yaml");
        let text = tokio::fs::read_to_string(&path).await.unwrap_or_default();
        let mut cfg: Value = serde_yaml_ng::from_str(&text)?;
        if !cfg.is_mapping() || !ensure_managed(&mut cfg, &dir, &catalog_files(&dir).await) {
            return Ok(false);
        }
        write_config(&path, &cfg).await?;
        Ok(true)
    }

    /// Rewrites the `ws-*` models of `config.yaml` from the stored Connections of live Workspaces. A
    /// Connection whose stored config or secret is invalid is skipped and logged, the others still render.
    pub async fn render_models(
        &self,
        db: impl PgExecutor<'_>,
        keys: &Keys,
    ) -> Result<(), GatewayError> {
        let dir = self.config_dir();
        let connections: Vec<LlmConnection> = sqlx::query_as(
            "SELECT w.slug AS workspace_slug, c.slug, c.provider, c.config, c.secret
             FROM connections c JOIN workspaces w ON w.id = c.workspace_id
             WHERE c.kind = 'llm-provider' AND w.archived_at IS NULL ORDER BY c.id",
        )
        .fetch_all(db)
        .await?;
        let mut rendered = Vec::new();
        for conn in &connections {
            match render_entry(&dir, keys, conn) {
                Ok(entry) => rendered.extend(entry),
                Err(error) => tracing::error!(
                    workspace = conn.workspace_slug,
                    connection = conn.slug,
                    %error,
                    "renderModels: skipped Connection, stored provider config is invalid"
                ),
            }
        }
        rendered.sort_by(|a, b| a.0.cmp(&b.0));
        let _writer = CONFIG_LOCK.lock().await;
        let path = dir.join("config.yaml");
        let mut cfg: Value = serde_yaml_ng::from_str(&tokio::fs::read_to_string(&path).await?)?;
        let root = cfg
            .as_mapping_mut()
            .ok_or_else(|| GatewayError::Config("config.yaml is not a mapping".to_owned()))?;
        let llm = object_at(root, "llm")
            .ok_or_else(|| GatewayError::Config("config.yaml: llm is not a mapping".to_owned()))?;
        let mut models: Vec<Value> = llm
            .get("models")
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
            .filter(|model| {
                !model
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| name.starts_with("ws-"))
            })
            .cloned()
            .collect();
        models.extend(rendered.into_iter().map(|(_, entry)| entry));
        llm.insert("models".into(), Value::Sequence(models));
        ensure_managed(&mut cfg, &dir, &catalog_files(&dir).await);
        write_config(&path, &cfg).await
    }
}
