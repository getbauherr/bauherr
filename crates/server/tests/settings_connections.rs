#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod gateway_support;

use bauherr_server::config::Secret;
use bauherr_server::settings::connections::{self, ForgeInput};
use bauherr_server::settings::guards::NOT_IN_WORKSPACE;
use bauherr_server::settings::views::webhook_states;
use bauherr_server::settings::{Error, Services};
use common::{NOW, at, connection, product, ticket_source, workspace};
use gateway_support::{gateway, keys};
use serde_json::json;
use sqlx::PgPool;
fn services<'a>(
    pool: &'a PgPool,
    keys: &'a bauherr_server::config::Keys,
    gw: &'a bauherr_server::gateway::Gateway,
) -> Services<'a> {
    Services {
        pool,
        keys,
        gateway: gw,
        now: at(NOW),
    }
}

fn said(error: &Error) -> String {
    match error {
        Error::Fields(fields) => fields
            .iter()
            .map(|f| format!("{}: {}", f.path, f.message))
            .collect::<Vec<_>>()
            .join("; "),
        other => other.to_string(),
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn forge_secrets_are_sealed_and_never_returned(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let other = workspace(&pool, "b").await;
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = services(&pool, &keys, &gw);
    let input = ForgeInput {
        kind: "github".into(),
        name: "GitHub".into(),
        auth: "token".into(),
        secret: Secret::new("ghp_plain"),
        ..ForgeInput::default()
    };
    assert!(!format!("{input:?}").contains("ghp_plain"));
    let made = connections::save_forge(&sv, ws, &input).await.unwrap();
    assert!(made.has_secret);
    let stored: String = sqlx::query_scalar("SELECT secret FROM connections WHERE id = $1")
        .bind(made.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(stored.starts_with("enc:v1:") && !stored.contains("ghp_plain"));
    assert!(!format!("{made:?}").contains("ghp_plain") && !format!("{made:?}").contains(&stored));
    let loaded = connections::connection_input(&pool, &keys, made.id)
        .await
        .unwrap();
    assert_eq!(
        loaded.secret.as_ref().map(Secret::expose),
        Some("ghp_plain")
    );

    connections::record_verification(&pool, made.id, &Ok(at(NOW)), at(NOW))
        .await
        .unwrap();
    let verified = connections::find(&pool, made.id).await.unwrap().unwrap();
    assert!(verified.capabilities.unwrap().0.get("verifiedAt").is_some());

    let rename = ForgeInput {
        id: Some(made.id),
        name: "Renamed".into(),
        secret: Secret::default(),
        ..input.clone()
    };
    let renamed = connections::save_forge(&sv, ws, &rename).await.unwrap();
    assert!(renamed.has_secret && renamed.capabilities.unwrap().0.get("verifiedAt").is_some());
    let reseal = ForgeInput {
        secret: Secret::new("ghp_new"),
        ..rename.clone()
    };
    let resealed = connections::save_forge(&sv, ws, &reseal).await.unwrap();
    assert_eq!(resealed.capabilities.unwrap().0.get("verifiedAt"), None);

    for (workspace, form, expected) in [
        (other, rename.clone(), NOT_IN_WORKSPACE),
        (
            ws,
            ForgeInput {
                kind: "gitlab".into(),
                base_url: "https://g.x".into(),
                ..rename.clone()
            },
            "A Connection cannot change its kind.",
        ),
        (
            ws,
            ForgeInput {
                id: None,
                name: " ".into(),
                ..input.clone()
            },
            "name: This field is required.",
        ),
        (
            ws,
            ForgeInput {
                id: None,
                kind: "svn".into(),
                ..input.clone()
            },
            "kind: This field has an invalid selection.",
        ),
    ] {
        assert_eq!(
            said(
                &connections::save_forge(&sv, workspace, &form)
                    .await
                    .unwrap_err()
            ),
            expected
        );
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn webhook_secret_and_connection_delete(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let forge = connection(&pool, ws, "github").await;
    let p = product(&pool, ws, "p").await;
    let llm =
        gateway_support::llm_connection(&pool, ws, "anthropic", "anthropic", &json!({}), None)
            .await;
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = services(&pool, &keys, &gw);

    let shown = connections::create_webhook_secret(&sv, ws, forge)
        .await
        .unwrap();
    let stored: String = sqlx::query_scalar("SELECT webhook_secret FROM connections WHERE id = $1")
        .bind(forge)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(stored.starts_with("enc:v1:") && !stored.contains(&shown));
    assert_eq!(
        connections::create_webhook_secret(&sv, ws, llm)
            .await
            .unwrap_err()
            .to_string(),
        "Only forge Connections have a webhook."
    );
    let states = webhook_states(&pool, ws).await.unwrap();
    assert!(states[&forge].has_secret);

    ticket_source(&pool, ws, p, forge, "acme/app").await;
    assert_eq!(
        connections::delete(&sv, ws, forge)
            .await
            .unwrap_err()
            .to_string(),
        "Still referenced by 1 ticket sources."
    );
    sqlx::query("DELETE FROM ticket_sources")
        .execute(&pool)
        .await
        .unwrap();
    connections::delete(&sv, ws, forge).await.unwrap();
    assert!(connections::find(&pool, forge).await.unwrap().is_none());
}
