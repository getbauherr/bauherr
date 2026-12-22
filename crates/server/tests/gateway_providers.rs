#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use bauherr_server::gateway::providers::{
    Auth, Preset, ProviderConfig, RenderError, invalid_fields, parse_iam_secret,
};
use serde_json::{Value, json};

const FILE: &str = "/gateway/providers/ws-acme.key";

fn full() -> ProviderConfig {
    [
        ("baseUrl", "https://up.example/v1"),
        ("awsRegion", "us-east-1"),
        ("vertexProject", "p"),
        ("vertexRegion", "europe-west1"),
        ("azureResource", "res"),
        ("azureTenant", "tn"),
        ("azureClient", "cl"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

fn secret_of(preset: Preset) -> Option<String> {
    match preset {
        Preset::BedrockIam => Some(
            json!({"accessKeyId": "AKIA", "secretAccessKey": "s3cret", "sessionToken": "tok"})
                .to_string(),
        ),
        Preset::FoundryEntra => Some("s3cret".to_owned()),
        _ => None,
    }
}

fn expected(preset: Preset) -> Value {
    let file = json!({ "apiKey": { "file": FILE } });
    match preset {
        Preset::Anthropic => json!({"provider": "anthropic", "params": file}),
        Preset::Openai => json!({"provider": "openAI", "params": file}),
        Preset::Gemini => json!({"provider": "gemini", "params": file}),
        Preset::Greenpt => json!({
            "provider": {"custom": {"formats": [{"type": "completions"}], "providerOverride": "greenpt"}},
            "params": {"apiKey": {"file": FILE}, "baseUrl": "https://api.greenpt.ai/v1"},
        }),
        Preset::Mistral => json!({
            "provider": {"custom": {"formats": [{"type": "completions"}], "providerOverride": "mistral"}},
            "params": {"apiKey": {"file": FILE}, "baseUrl": "https://api.mistral.ai/v1"},
            "overrides": {"metadata": {}, "thinking": {"type": "disabled"}},
        }),
        Preset::Bedrock => {
            json!({"provider": "bedrock", "params": {"apiKey": {"file": FILE}, "awsRegion": "us-east-1"}})
        }
        Preset::Vertex => json!({
            "provider": "vertex",
            "params": {"vertexProject": "p", "vertexRegion": "europe-west1"},
            "auth": {"gcp": {"credential": {"file": FILE}}},
        }),
        Preset::Foundry => json!({
            "provider": "anthropic",
            "params": {"apiKey": {"file": FILE}, "baseUrl": "https://res.services.ai.azure.com/anthropic"},
        }),
        Preset::BedrockIam => json!({
            "provider": "bedrock",
            "params": {"awsRegion": "us-east-1"},
            "auth": {"aws": {"accessKeyId": "AKIA", "secretAccessKey": "s3cret", "sessionToken": "tok"}},
        }),
        Preset::FoundryEntra => json!({
            "provider": "anthropic",
            "params": {"baseUrl": "https://res.services.ai.azure.com/anthropic"},
            "auth": {"azure": {"explicitConfig": {"clientSecret": {
                "tenant_id": "tn", "client_id": "cl", "client_secret": "s3cret"
            }}}},
        }),
        Preset::BedrockAmbient => {
            json!({"provider": "bedrock", "params": {"awsRegion": "us-east-1"}})
        }
        Preset::VertexAmbient => {
            json!({"provider": "vertex", "params": {"vertexProject": "p", "vertexRegion": "europe-west1"}})
        }
        Preset::FoundryAmbient => json!({
            "provider": "anthropic",
            "params": {"baseUrl": "https://res.services.ai.azure.com/anthropic"},
        }),
        Preset::AnthropicCompatible => json!({
            "provider": {"custom": {"formats": [{"type": "messages"}]}},
            "params": {"apiKey": {"file": FILE}, "baseUrl": "https://up.example/v1"},
        }),
        Preset::OpenaiCompatible => json!({
            "provider": {"custom": {"formats": [{"type": "completions"}]}},
            "params": {"apiKey": {"file": FILE}, "baseUrl": "https://up.example/v1"},
        }),
    }
}

#[test]
fn every_preset_renders_its_entry_and_only_inline_ones_carry_the_secret() {
    for preset in Preset::ALL {
        let def = preset.def();
        let secret = secret_of(preset);
        let rendered = preset
            .render(
                "acme",
                &full(),
                FILE,
                secret.as_deref().filter(|_| def.auth == Auth::Inline),
            )
            .unwrap();
        let mut want = json!({
            "name": "ws-acme/*",
            "requestHeaders": {"remove": ["x-agw-key", "x-api-key", "x-goog-api-key"]},
            "transformation": {"model": "llmRequest.model.stripPrefix(\"ws-acme/\")"},
        });
        want.as_object_mut()
            .unwrap()
            .extend(expected(preset).as_object().unwrap().clone());
        assert_eq!(
            rendered,
            serde_yaml_ng::to_value(&want).unwrap(),
            "{}",
            preset.as_str()
        );
        let text = serde_json::to_string(&rendered).unwrap();
        assert_eq!(
            text.contains(FILE),
            def.auth == Auth::File,
            "{}",
            preset.as_str()
        );
        assert_eq!(
            text.contains("s3cret"),
            def.auth == Auth::Inline,
            "{}",
            preset.as_str()
        );
    }
}

#[test]
fn an_entry_lists_its_keys_in_the_order_the_gateway_docs_use() {
    let rendered = Preset::Vertex.render("acme", &full(), FILE, None).unwrap();
    let keys: Vec<&str> = rendered
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "name",
            "provider",
            "params",
            "auth",
            "requestHeaders",
            "transformation"
        ]
    );
}

#[test]
fn bedrock_iam_omits_an_absent_or_empty_session_token() {
    for secret in [
        r#"{"accessKeyId":"a","secretAccessKey":"b"}"#,
        r#"{"accessKeyId":"a","secretAccessKey":"b","sessionToken":null}"#,
        r#"{"accessKeyId":"a","secretAccessKey":"b","sessionToken":""}"#,
    ] {
        let entry = Preset::BedrockIam
            .render("acme", &full(), FILE, Some(secret))
            .unwrap();
        assert_eq!(
            entry["auth"],
            serde_yaml_ng::to_value(json!({"aws": {"accessKeyId": "a", "secretAccessKey": "b"}}))
                .unwrap(),
            "{secret}"
        );
    }
}

#[test]
fn a_config_without_its_required_fields_is_reported_and_refused() {
    for preset in Preset::ALL {
        assert_eq!(
            preset.missing_fields(&ProviderConfig::new()),
            preset.def().required,
            "{}",
            preset.as_str()
        );
        assert!(preset.missing_fields(&full()).is_empty());
    }
    let mut empty_field = full();
    empty_field.insert("awsRegion".to_owned(), String::new());
    assert_eq!(Preset::Bedrock.missing_fields(&empty_field), ["awsRegion"]);
    assert_eq!(
        Preset::Bedrock.render("acme", &ProviderConfig::new(), FILE, None),
        Err(RenderError::MissingField("awsRegion"))
    );
}

#[test]
fn the_provider_name_picks_the_preset_and_defaults_to_anthropic() {
    assert_eq!(Preset::of(None), Some(Preset::Anthropic));
    assert_eq!(Preset::of(Some("")), Some(Preset::Anthropic));
    assert_eq!(Preset::of(Some("vertex")), Some(Preset::Vertex));
    assert_eq!(Preset::of(Some("nope")), None);
    for preset in Preset::ALL {
        assert_eq!(Preset::of(Some(preset.as_str())), Some(preset));
        assert_eq!(
            serde_json::to_value(preset).unwrap(),
            json!(preset.as_str())
        );
    }
}

#[test]
fn the_presets_know_their_default_models_and_catalogs() {
    assert_eq!(
        Preset::Anthropic.def().default_models,
        Some(["claude-haiku-5-5", "claude-sonnet-5-5", "claude-opus-5-5"])
    );
    assert_eq!(
        Preset::Greenpt.def().default_models,
        Some(["glm-5.3-flash", "glm-5.3", "kimi-k3"])
    );
    assert_eq!(Preset::Bedrock.def().default_models, None);
    let priced: Vec<_> = Preset::ALL
        .into_iter()
        .filter(|p| p.def().catalog)
        .map(Preset::as_str)
        .collect();
    assert_eq!(
        priced,
        ["anthropic", "openai", "gemini", "greenpt", "mistral"]
    );
}

#[test]
fn an_iam_secret_must_be_json_with_both_keys_and_never_echoes_what_was_pasted() {
    let raw = "AKIARAWKEYPASTEDHERE+s3cr3t/value";
    for bad in [
        raw,
        r#""str""#,
        "null",
        "[]",
        r#"{"accessKeyId":"a"}"#,
        r#"{"accessKeyId":"","secretAccessKey":"b"}"#,
        r#"{"accessKeyId":"a","secretAccessKey":"b","sessionToken":5}"#,
    ] {
        assert_eq!(parse_iam_secret(bad), None, "{bad}");
    }
    let error = Preset::BedrockIam
        .render("acme", &full(), FILE, Some(raw))
        .unwrap_err();
    assert_eq!(error, RenderError::InvalidIamSecret);
    assert!(!error.to_string().contains("AKIARAWKEY"));
    let ok = parse_iam_secret(
        r#"{"accessKeyId":"a","secretAccessKey":"b","sessionToken":"t","extra":1}"#,
    )
    .unwrap();
    assert_eq!(ok.session_token.as_deref(), Some("t"));
}

#[test]
fn azure_fields_are_checked_before_they_reach_a_base_url() {
    let entra = |field: &str, value: &str| {
        let mut config: ProviderConfig = [
            ("azureResource", "res-1"),
            ("azureTenant", "contoso.onmicrosoft.com"),
            ("azureClient", "11111111-2222-3333-4444-555555555555"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        config.insert(field.to_owned(), value.to_owned());
        invalid_fields(&config)
    };
    assert!(entra("azureResource", "res-1").is_empty());
    for (field, bad) in [
        ("azureResource", "evil.com/x?"),
        ("azureResource", &"a".repeat(64)),
        ("azureTenant", "x/../y"),
        ("azureTenant", "no-dot"),
        ("azureTenant", "a..com"),
        ("azureTenant", "host.c0m"),
        ("azureClient", "not-a-guid"),
        ("azureClient", "11111111-2222-3333-4444-55555555555g"),
    ] {
        assert_eq!(entra(field, bad), [field], "{field}={bad}");
    }
    for (field, good) in [
        ("azureTenant", "11111111-2222-3333-4444-555555555555"),
        ("azureTenant", "A-b.Example.COM"),
        ("azureResource", "R"),
        ("azureResource", &"a".repeat(63)),
    ] {
        assert!(entra(field, good).is_empty(), "{field}={good}");
    }
    assert!(invalid_fields(&ProviderConfig::new()).is_empty());
}
