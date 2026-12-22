#![allow(clippy::unwrap_used, clippy::expect_used)]

mod gateway_support;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use bauherr_server::gateway::files::{
    provider_file, remove_provider, remove_workspace_providers, write_provider,
};
use bauherr_server::gateway::managed::{
    KEY_LOCATION, KEY_NAME_AS_USER_V17_DEFAULT, LlmConnection, ensure_managed, render_entry,
};
use bauherr_server::gateway::providers::{Preset, SecretExt};
use gateway_support::{gateway, keys, llm_connection, seal, workspace};
use serde_json::json;
use serde_yaml_ng::Value;
use sqlx::PgPool;
use sqlx::types::Json;

fn yaml(value: serde_json::Value) -> Value {
    serde_yaml_ng::to_value(value).unwrap()
}

fn parse(text: &str) -> Value {
    serde_yaml_ng::from_str(text).unwrap()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn names(cfg: &Value) -> Vec<String> {
    cfg["llm"]["models"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|model| model["name"].as_str().unwrap().to_owned())
        .collect()
}

fn older_config() -> Value {
    yaml(json!({
        "config": {"modelCatalog": [{"file": "/gateway/catalogs/anthropic.json"}]},
        "frontendPolicies": {"accessLog": {"database": {
            "llm": "metadata", "add": {"run": "request.headers[\"x-bauherr-run\"]"}
        }}},
        "llm": {
            "policies": {"apiKey": {"location": {"expression":
                "coalesce(request.headers[\"x-agw-key\"], request.headers[\"authorization\"].stripPrefix(\"Bearer \"))"
            }}},
            "models": [
                {"name": "sub/*", "provider": "anthropic", "transformation": {"model": "x"},
                 "requestHeaders": {"remove": ["x-agw-key"]}},
                {"name": "ws-a/anthropic/*", "provider": "anthropic"},
            ],
        },
    }))
}

#[test]
fn an_older_config_is_brought_up_to_date_once() {
    let mut cfg = older_config();
    let files = ["anthropic.json".to_owned(), "base-costs.json".to_owned()];
    assert!(ensure_managed(&mut cfg, Path::new("/gateway"), &files));

    let log: Vec<&str> = cfg["frontendPolicies"]["accessLog"]["database"]["add"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(log, ["run", "session", "role", "client"]);
    assert_eq!(
        cfg["llm"]["policies"]["apiKey"]["location"]["expression"],
        Value::from(KEY_LOCATION)
    );
    assert_eq!(names(&cfg), ["sub/*", "claude-*", "ws-a/anthropic/*"]);
    let claude = &cfg["llm"]["models"][1];
    assert_eq!(claude["transformation"], Value::Null);
    assert_eq!(
        claude["requestHeaders"]["remove"],
        yaml(json!(["x-agw-key", "x-api-key", "x-goog-api-key"]))
    );
    assert_eq!(
        cfg["config"]["modelCatalog"],
        yaml(
            json!([{"file": "/gateway/catalogs/anthropic.json"}, {"file": "/gateway/catalogs/base-costs.json"}])
        )
    );
    assert_eq!(
        cfg["config"]["standardAttributes"]["user"],
        Value::from(KEY_NAME_AS_USER_V17_DEFAULT)
    );

    assert!(!ensure_managed(&mut cfg, Path::new("/gateway"), &files));
}

#[test]
fn a_user_expression_for_the_logged_user_is_kept_and_unknown_keys_survive() {
    let mut cfg = yaml(json!({
        "config": {"standardAttributes": {"user": "apiKey.user"}, "adminAddr": "0.0.0.0:15000"},
        "custom": {"kept": [1, 2]},
        "llm": {"models": []},
    }));
    ensure_managed(&mut cfg, Path::new("/gateway"), &[]);
    assert_eq!(
        cfg["config"]["standardAttributes"]["user"],
        Value::from("apiKey.user")
    );
    assert_eq!(cfg["config"]["adminAddr"], Value::from("0.0.0.0:15000"));
    assert_eq!(cfg["custom"], yaml(json!({"kept": [1, 2]})));
    assert_eq!(cfg["config"].get("modelCatalog"), None);
}

#[test]
fn a_file_that_is_no_mapping_is_not_touched() {
    let mut cfg = Value::Null;
    assert!(!ensure_managed(&mut cfg, Path::new("/gateway"), &[]));
    assert_eq!(cfg, Value::Null);
}

#[test]
fn the_shipped_template_with_a_preset_entry_each_is_a_valid_managed_config() {
    let template = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/gateway/config.yaml.tmpl"
    ))
    .unwrap()
    .replace("__GATEWAY_DATABASE_URL__", "postgres://u:p@db:5432/gw");
    let mut cfg = parse(&template);
    assert!(
        !ensure_managed(
            &mut cfg,
            Path::new("/gateway"),
            &["anthropic.json".to_owned()]
        ),
        "the template must already be what ensure_managed makes of it"
    );
    let models = cfg["llm"]["models"].as_sequence_mut().unwrap();
    let config = [
        ("baseUrl", "https://up.example/v1"),
        ("awsRegion", "us-east-1"),
        ("vertexProject", "p"),
        ("vertexRegion", "r"),
        ("azureResource", "res"),
        ("azureTenant", "tn"),
        ("azureClient", "cl"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    for preset in Preset::ALL {
        let secret = match preset {
            Preset::BedrockIam => {
                r#"{"accessKeyId":"AKIAXXXXXXXXXXXXXXXX","secretAccessKey":"dummy"}"#
            }
            _ => "dummy",
        };
        models.push(
            preset
                .render(preset.as_str(), &config, "/cfg/key", Some(secret))
                .unwrap(),
        );
    }
    for multi in ["multi/a", "multi/b"] {
        models.push(
            Preset::Anthropic
                .render(multi, &config, "/cfg/key", None)
                .unwrap(),
        );
    }
    let all = names(&cfg);
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), all.len());
    assert_eq!(
        all.iter().filter(|n| n.starts_with("ws-")).count(),
        Preset::ALL.len() + 2
    );
    assert_eq!(all[..2], ["sub/*", "claude-*"]);
    let text = serde_yaml_ng::to_string(&cfg).unwrap();
    assert!(!text.contains("__GATEWAY"));
    assert_eq!(parse(&text), cfg);
    for owner_only in ["sub/*", "claude-*"] {
        let model = cfg["llm"]["models"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|m| m["name"] == owner_only)
            .unwrap();
        assert_eq!(
            model["authorization"],
            yaml(json!({"rules": [{"allow": "apiKey.kind == \"owner-session\""}]}))
        );
        for header in ["x-agw-key", "x-api-key", "x-goog-api-key"] {
            assert!(
                model["requestHeaders"]["remove"]
                    .as_sequence()
                    .unwrap()
                    .contains(&Value::from(header))
            );
        }
    }
}

fn connection(provider: &str, slug: Option<&str>, secret: Option<&str>) -> LlmConnection {
    LlmConnection {
        workspace_slug: "acme".to_owned(),
        slug: slug.map(str::to_owned),
        provider: Some(provider.to_owned()),
        config: Json(json!({"awsRegion": "us-east-1", "provider": provider})),
        secret: secret.map(seal),
    }
}

#[test]
fn a_connection_without_a_saved_key_is_left_out_so_its_missing_file_cannot_stop_the_gateway() {
    let dir = Path::new("/gateway");
    for provider in ["anthropic", "openai-compatible"] {
        assert_eq!(
            render_entry(dir, &keys(), &connection(provider, Some(provider), None)).unwrap(),
            None
        );
    }
    assert_eq!(
        render_entry(dir, &keys(), &connection("anthropic", None, Some("k"))).unwrap(),
        None
    );
    let (name, entry) = render_entry(
        dir,
        &keys(),
        &connection("bedrock-ambient", Some("amb"), None),
    )
    .unwrap()
    .unwrap();
    assert_eq!(name, "acme/amb");
    assert_eq!(entry["name"], Value::from("ws-acme/amb/*"));
}

#[test]
fn a_file_preset_points_at_the_provider_file_of_its_connection() {
    let (_, entry) = render_entry(
        Path::new("/gw"),
        &keys(),
        &connection("anthropic", Some("main"), Some("k")),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        entry["params"]["apiKey"]["file"],
        Value::from(
            provider_file(Path::new("/gw"), "acme", "main", SecretExt::Key)
                .to_str()
                .unwrap()
        )
    );
    assert_eq!(
        entry["params"]["apiKey"]["file"],
        Value::from("/gw/providers/ws-acme.main.key")
    );
}

#[tokio::test]
async fn the_config_is_only_written_when_it_changes_and_only_the_owner_can_read_it() {
    let dir = tempfile::tempdir().unwrap();
    let gateway = gateway(dir.path(), &[]);
    assert!(
        !gateway.sync_managed_config().await.unwrap(),
        "no file, nothing to do"
    );
    assert!(!dir.path().join("config.yaml").exists());

    let path = dir.path().join("config.yaml");
    std::fs::write(&path, serde_yaml_ng::to_string(&older_config()).unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::create_dir(dir.path().join("catalogs")).unwrap();
    for file in ["base-costs.json", "anthropic.json", "notes.txt"] {
        std::fs::write(dir.path().join("catalogs").join(file), "{}").unwrap();
    }
    assert!(gateway.sync_managed_config().await.unwrap());
    assert_eq!(mode(&path), 0o600);
    let cfg = parse(&std::fs::read_to_string(&path).unwrap());
    assert_eq!(names(&cfg), ["sub/*", "claude-*", "ws-a/anthropic/*"]);
    let catalog: Vec<&str> = cfg["config"]["modelCatalog"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|entry| entry["file"].as_str().unwrap().rsplit('/').next().unwrap())
        .collect();
    assert_eq!(catalog, ["anthropic.json", "base-costs.json"]);

    let written = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert!(!gateway.sync_managed_config().await.unwrap());
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        written
    );
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| Path::new(name).extension().is_some_and(|ext| ext == "tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn a_broken_config_is_an_error_and_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.yaml");
    std::fs::write(&path, "llm: [unclosed").unwrap();
    assert!(
        gateway(dir.path(), &[])
            .sync_managed_config()
            .await
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "llm: [unclosed");
}

#[sqlx::test]
async fn rendering_replaces_the_workspace_models_and_keeps_everything_else(pool: PgPool) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.yaml");
    std::fs::write(
        &path,
        "custom: {kept: true}\nllm:\n  models:\n  - {name: 'sub/*', provider: anthropic}\n  - {name: 'ws-gone/x/*', provider: anthropic}\n",
    )
    .unwrap();
    let multi = workspace(&pool, "multi").await;
    llm_connection(&pool, multi, "greenpt", "greenpt", &json!({}), Some("k2")).await;
    llm_connection(
        &pool,
        multi,
        "anthropic",
        "anthropic",
        &json!({}),
        Some("k1"),
    )
    .await;
    llm_connection(&pool, multi, "anthropic", "no-key", &json!({}), None).await;
    let archived = workspace(&pool, "old").await;
    llm_connection(
        &pool,
        archived,
        "anthropic",
        "anthropic",
        &json!({}),
        Some("k"),
    )
    .await;
    sqlx::query("UPDATE workspaces SET archived_at = now(), purge_at = now() WHERE id = $1")
        .bind(archived)
        .execute(&pool)
        .await
        .unwrap();

    gateway(dir.path(), &[])
        .render_models(&pool, &keys())
        .await
        .unwrap();

    let cfg = parse(&std::fs::read_to_string(&path).unwrap());
    assert_eq!(
        names(&cfg),
        [
            "sub/*",
            "claude-*",
            "ws-multi/anthropic/*",
            "ws-multi/greenpt/*"
        ],
        "sorted by workspace and connection; the stale and the archived entries are gone"
    );
    assert_eq!(cfg["custom"], yaml(json!({"kept": true})));
    assert_eq!(mode(&path), 0o600);
}

#[sqlx::test]
async fn an_inline_secret_lands_in_the_config_only_and_a_corrupt_one_skips_just_its_connection(
    pool: PgPool,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.yaml");
    std::fs::write(&path, "llm:\n  models: []\n").unwrap();
    let iam = |key: &str| json!({"accessKeyId": key, "secretAccessKey": "sec-ok"}).to_string();
    let bad = workspace(&pool, "bad").await;
    let good = workspace(&pool, "good").await;
    let config = json!({"awsRegion": "us-east-1"});
    llm_connection(
        &pool,
        bad,
        "bedrock-iam",
        "bedrock-iam",
        &config,
        Some(&iam("AKIABAD")),
    )
    .await;
    llm_connection(
        &pool,
        good,
        "bedrock-iam",
        "bedrock-iam",
        &config,
        Some(&iam("AKIAGOOD")),
    )
    .await;
    sqlx::query("UPDATE connections SET secret = $1 WHERE workspace_id = $2")
        .bind(seal("AKIARAWKEYPASTEDHERE+s3cr3t/value"))
        .bind(bad)
        .execute(&pool)
        .await
        .unwrap();

    gateway(dir.path(), &[])
        .render_models(&pool, &keys())
        .await
        .unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("ws-good/bedrock-iam/*") && text.contains("AKIAGOOD"));
    assert!(!text.contains("ws-bad/bedrock-iam/*") && !text.contains("AKIARAWKEY"));
    assert!(
        !dir.path().join("providers").exists(),
        "no provider file for an inline secret"
    );
}

#[tokio::test]
async fn provider_files_are_private_complete_and_removed_per_connection_or_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let stale = root.join("providers/ws-acme.main.key.tmp");
    std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
    std::fs::write(&stale, "stale").unwrap();
    std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o644)).unwrap();

    write_provider(root, "acme", "main", "sk-1", SecretExt::Key)
        .await
        .unwrap();
    write_provider(root, "acme", "vertex", "{}", SecretExt::Json)
        .await
        .unwrap();
    write_provider(root, "acme2", "main", "sk-2", SecretExt::Key)
        .await
        .unwrap();
    let main = provider_file(root, "acme", "main", SecretExt::Key);
    assert_eq!(std::fs::read_to_string(&main).unwrap(), "sk-1");
    assert_eq!(mode(&main), 0o600);
    assert!(!stale.exists());

    remove_provider(root, "acme", "main", &[]).await.unwrap();
    remove_provider(root, "acme", "main", &[]).await.unwrap();
    assert!(!main.exists());

    std::fs::write(root.join("providers/ws-acme.notes.txt"), "keep").unwrap();
    std::fs::write(root.join("providers/ws-acme.Upper.key"), "keep").unwrap();
    remove_workspace_providers(root, "acme").await.unwrap();
    let mut left: Vec<_> = std::fs::read_dir(root.join("providers"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "ws-acme.Upper.key",
            "ws-acme.notes.txt",
            "ws-acme2.main.key"
        ]
    );
    remove_workspace_providers(&root.join("nowhere"), "acme")
        .await
        .unwrap();
}
