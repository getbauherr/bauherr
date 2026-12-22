mod defs;
mod render;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Headers a gateway key may arrive in; the gateway strips them before a request goes upstream.
pub const KEY_HEADERS: [&str; 3] = ["x-agw-key", "x-api-key", "x-goog-api-key"];

/// Connection settings of an LLM provider: `baseUrl`, `awsRegion`, `vertexProject`, `vertexRegion`,
/// `azureResource`, `azureTenant`, `azureClient`.
pub type ProviderConfig = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    Anthropic,
    Openai,
    Gemini,
    Greenpt,
    Mistral,
    Bedrock,
    Vertex,
    Foundry,
    AnthropicCompatible,
    OpenaiCompatible,
    BedrockIam,
    FoundryEntra,
    BedrockAmbient,
    VertexAmbient,
    FoundryAmbient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// The key is a file the gateway reads.
    File,
    /// The secret is written into the gateway config itself.
    Inline,
    /// The gateway's own identity; no secret.
    Ambient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretExt {
    Key,
    Json,
}

impl SecretExt {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Json => "json",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Def {
    pub auth: Auth,
    pub required: &'static [&'static str],
    pub secret_ext: SecretExt,
    pub hint: &'static str,
    /// Whether the price catalog lists the provider's models in USD.
    pub catalog: bool,
    /// Models of the cheap, standard and strong tier.
    pub default_models: Option<[&'static str; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    #[error("the provider config has no {0}")]
    MissingField(&'static str),
    #[error("bedrock-iam secret is not valid IAM key JSON")]
    InvalidIamSecret,
}

#[derive(Clone, PartialEq, Eq)]
pub struct IamSecret {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
}

impl std::fmt::Debug for IamSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IamSecret")
            .field("access_key_id", &self.access_key_id)
            .finish_non_exhaustive()
    }
}

impl Preset {
    pub const ALL: [Self; 15] = [
        Self::Anthropic,
        Self::Openai,
        Self::Gemini,
        Self::Greenpt,
        Self::Mistral,
        Self::Bedrock,
        Self::Vertex,
        Self::Foundry,
        Self::AnthropicCompatible,
        Self::OpenaiCompatible,
        Self::BedrockIam,
        Self::FoundryEntra,
        Self::BedrockAmbient,
        Self::VertexAmbient,
        Self::FoundryAmbient,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::Openai => "openai",
            Self::Gemini => "gemini",
            Self::Greenpt => "greenpt",
            Self::Mistral => "mistral",
            Self::Bedrock => "bedrock",
            Self::Vertex => "vertex",
            Self::Foundry => "foundry",
            Self::AnthropicCompatible => "anthropic-compatible",
            Self::OpenaiCompatible => "openai-compatible",
            Self::BedrockIam => "bedrock-iam",
            Self::FoundryEntra => "foundry-entra",
            Self::BedrockAmbient => "bedrock-ambient",
            Self::VertexAmbient => "vertex-ambient",
            Self::FoundryAmbient => "foundry-ambient",
        }
    }

    /// The preset a stored provider name stands for; `anthropic` when the name is empty. `None` for a name
    /// no preset has.
    #[must_use]
    pub fn of(provider: Option<&str>) -> Option<Self> {
        match provider.filter(|name| !name.is_empty()) {
            None => Some(Self::Anthropic),
            Some(name) => Self::ALL.into_iter().find(|preset| preset.as_str() == name),
        }
    }
    /// The names of `required` fields `config` leaves empty.
    #[must_use]
    pub fn missing_fields(self, config: &ProviderConfig) -> Vec<&'static str> {
        self.def()
            .required
            .iter()
            .copied()
            .filter(|key| config.get(*key).is_none_or(String::is_empty))
            .collect()
    }
}

/// The IAM key pair of a `bedrock-iam` secret, `None` when it is not JSON of the documented shape.
#[must_use]
pub fn parse_iam_secret(secret: &str) -> Option<IamSecret> {
    let parsed: serde_json::Value = serde_json::from_str(secret).ok()?;
    let object = parsed.as_object()?;
    let text = |key: &str| {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|v| !v.is_empty())
    };
    let session_token = match object.get("sessionToken") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(token)) => Some(token.clone()),
        Some(_) => return None,
    };
    Some(IamSecret {
        access_key_id: text("accessKeyId")?.to_owned(),
        secret_access_key: text("secretAccessKey")?.to_owned(),
        session_token,
    })
}

fn is_guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && [8, 4, 4, 4, 12]
            .iter()
            .zip(&groups)
            .all(|(len, group)| group.len() == *len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_domain(text: &str) -> bool {
    let labels: Vec<&str> = text.split('.').collect();
    let Some((tld, rest)) = labels.split_last() else {
        return false;
    };
    !rest.is_empty()
        && rest.iter().all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

/// The Azure fields of `config` that would not make a safe hostname or GUID, in field order.
#[must_use]
pub fn invalid_fields(config: &ProviderConfig) -> Vec<&'static str> {
    type Check = fn(&str) -> bool;
    let checks: [(&str, Check); 3] = [
        ("azureResource", |v| {
            (1..=63).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }),
        ("azureTenant", |v| is_guid(v) || is_domain(v)),
        ("azureClient", is_guid),
    ];
    checks
        .into_iter()
        .filter(|(key, check)| config.get(*key).is_some_and(|v| !v.is_empty() && !check(v)))
        .map(|(key, _)| key)
        .collect()
}
