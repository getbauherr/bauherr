use serde_yaml_ng::Value;

use super::{KEY_HEADERS, Preset, ProviderConfig, RenderError, parse_iam_secret};
use crate::gateway::yaml::{map, strings};

impl Preset {
    /// The gateway model entry `ws-<slug>/*` for a Connection. `slug` is `<workspace>/<connection>`; `file`
    /// is where the key file lives; `secret` is the decrypted secret of an inline preset.
    pub fn render(
        self,
        slug: &str,
        config: &ProviderConfig,
        file: &str,
        secret: Option<&str>,
    ) -> Result<Value, RenderError> {
        let field = |key: &'static str| -> Result<Value, RenderError> {
            config
                .get(key)
                .map(|v| Value::from(v.as_str()))
                .ok_or(RenderError::MissingField(key))
        };
        let key_file = || map([("file", Value::from(file))]);
        let foundry_url = || -> Result<Value, RenderError> {
            let resource = config
                .get("azureResource")
                .ok_or(RenderError::MissingField("azureResource"))?;
            Ok(Value::from(format!(
                "https://{resource}.services.ai.azure.com/anthropic"
            )))
        };
        let vertex_params = || -> Result<Value, RenderError> {
            Ok(map([
                ("vertexProject", field("vertexProject")?),
                ("vertexRegion", field("vertexRegion")?),
            ]))
        };
        Ok(match self {
            Self::Anthropic => entry(
                slug,
                "anthropic".into(),
                map([("apiKey", key_file())]),
                vec![],
            ),
            Self::Openai => entry(slug, "openAI".into(), map([("apiKey", key_file())]), vec![]),
            Self::Gemini => entry(slug, "gemini".into(), map([("apiKey", key_file())]), vec![]),
            Self::Greenpt => entry(
                slug,
                custom("completions", Some("greenpt")),
                map([
                    ("apiKey", key_file()),
                    ("baseUrl", "https://api.greenpt.ai/v1".into()),
                ]),
                vec![],
            ),
            Self::Mistral => entry(
                slug,
                custom("completions", Some("mistral")),
                map([
                    ("apiKey", key_file()),
                    ("baseUrl", "https://api.mistral.ai/v1".into()),
                ]),
                vec![(
                    "overrides",
                    map([
                        ("metadata", map([])),
                        ("thinking", map([("type", "disabled".into())])),
                    ]),
                )],
            ),
            Self::Bedrock => entry(
                slug,
                "bedrock".into(),
                map([("apiKey", key_file()), ("awsRegion", field("awsRegion")?)]),
                vec![],
            ),
            Self::Vertex => entry(
                slug,
                "vertex".into(),
                vertex_params()?,
                vec![("auth", map([("gcp", map([("credential", key_file())]))]))],
            ),
            Self::Foundry => entry(
                slug,
                "anthropic".into(),
                map([("apiKey", key_file()), ("baseUrl", foundry_url()?)]),
                vec![],
            ),
            Self::AnthropicCompatible => entry(
                slug,
                custom("messages", None),
                map([("apiKey", key_file()), ("baseUrl", field("baseUrl")?)]),
                vec![],
            ),
            Self::OpenaiCompatible => entry(
                slug,
                custom("completions", None),
                map([("apiKey", key_file()), ("baseUrl", field("baseUrl")?)]),
                vec![],
            ),
            Self::BedrockIam => {
                let iam = secret
                    .and_then(parse_iam_secret)
                    .ok_or(RenderError::InvalidIamSecret)?;
                let mut aws = vec![
                    ("accessKeyId", Value::from(iam.access_key_id)),
                    ("secretAccessKey", Value::from(iam.secret_access_key)),
                ];
                if let Some(token) = iam.session_token.filter(|token| !token.is_empty()) {
                    aws.push(("sessionToken", Value::from(token)));
                }
                let aws = aws.into_iter().map(|(k, v)| (Value::from(k), v)).collect();
                entry(
                    slug,
                    "bedrock".into(),
                    map([("awsRegion", field("awsRegion")?)]),
                    vec![("auth", map([("aws", Value::Mapping(aws))]))],
                )
            }
            Self::FoundryEntra => {
                let client_secret = map([
                    ("tenant_id", field("azureTenant")?),
                    ("client_id", field("azureClient")?),
                    ("client_secret", secret.map_or(Value::Null, Value::from)),
                ]);
                entry(
                    slug,
                    "anthropic".into(),
                    map([("baseUrl", foundry_url()?)]),
                    vec![(
                        "auth",
                        map([(
                            "azure",
                            map([("explicitConfig", map([("clientSecret", client_secret)]))]),
                        )]),
                    )],
                )
            }
            Self::BedrockAmbient => entry(
                slug,
                "bedrock".into(),
                map([("awsRegion", field("awsRegion")?)]),
                vec![],
            ),
            Self::VertexAmbient => entry(slug, "vertex".into(), vertex_params()?, vec![]),
            Self::FoundryAmbient => entry(
                slug,
                "anthropic".into(),
                map([("baseUrl", foundry_url()?)]),
                vec![],
            ),
        })
    }
}

fn custom(format: &str, provider_override: Option<&str>) -> Value {
    let mut inner = vec![(
        "formats",
        Value::Sequence(vec![map([("type", format.into())])]),
    )];
    if let Some(name) = provider_override {
        inner.push(("providerOverride", name.into()));
    }
    let inner = inner
        .into_iter()
        .map(|(k, v)| (Value::from(k), v))
        .collect();
    map([("custom", Value::Mapping(inner))])
}

fn entry(slug: &str, provider: Value, params: Value, extra: Vec<(&str, Value)>) -> Value {
    let mut entry = serde_yaml_ng::Mapping::new();
    entry.insert("name".into(), format!("ws-{slug}/*").into());
    entry.insert("provider".into(), provider);
    entry.insert("params".into(), params);
    for (key, value) in extra {
        entry.insert(key.into(), value);
    }
    entry.insert(
        "requestHeaders".into(),
        map([("remove", strings(&KEY_HEADERS))]),
    );
    entry.insert(
        "transformation".into(),
        map([(
            "model",
            format!("llmRequest.model.stripPrefix(\"ws-{slug}/\")").into(),
        )]),
    );
    Value::Mapping(entry)
}
