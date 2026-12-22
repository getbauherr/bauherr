#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod gateway_support;

use bauherr_server::settings::guards::NOT_IN_WORKSPACE;
use bauherr_server::settings::products::{
    self, NewProduct, OTHER_REPO, ProductChange, add_repository, copy_forge_checks,
    create_incident_secret, create_with_repository, forge_check_names, save_path_sets, set_state,
};
use bauherr_server::settings::{Error, Services};
use common::{NOW, at, connection, product, ticket_source, workspace};
use gateway_support::{gateway, keys};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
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
async fn product_creation_is_all_or_nothing(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let c = connection(&pool, ws, "github").await;
    let other_ws = workspace(&pool, "b").await;
    let foreign = connection(&pool, other_ws, "github").await;
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = services(&pool, &keys, &gw);
    let form = |name: &str, slug: &str, repo: &str| NewProduct {
        name: name.into(),
        slug: slug.into(),
        connection: Some(c),
        full_name: repo.into(),
        repo_other: String::new(),
    };

    let created = create_with_repository(&sv, ws, &form(" Acme Shop ", "", "acme/shop"))
        .await
        .unwrap();
    let made = products::find(&pool, ws, created.product)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (made.slug.as_str(), made.name.as_str()),
        ("acme-shop", "Acme Shop")
    );
    assert_eq!(made.connected_at, Some(at(NOW)));

    let cases = [
        (
            form("X", "acme-shop", "acme/x"),
            "slug: Another Product already uses this short name.",
        ),
        (form("X", "x", ""), "fullName: Choose a repository."),
        (
            form("X", "x", "nope"),
            "fullName: Use owner/name, for example acme/shop.",
        ),
        (
            form("X", "Bad Slug", "acme/x"),
            "slug: Use lowercase letters, digits and dashes.",
        ),
        (form("", "x", "acme/x"), "name: This field is required."),
        (
            form("X", "x", "acme/shop"),
            "fullName: Value must be unique",
        ),
        (
            NewProduct {
                connection: Some(foreign),
                ..form("X", "x", "acme/y")
            },
            NOT_IN_WORKSPACE,
        ),
        (
            NewProduct {
                connection: None,
                ..form("X", "x", "acme/y")
            },
            "connection: This field is required.",
        ),
    ];
    for (input, expected) in cases {
        let error = create_with_repository(&sv, ws, &input).await.unwrap_err();
        assert_eq!(said(&error), expected);
    }
    let other = NewProduct {
        full_name: OTHER_REPO.into(),
        repo_other: " acme/other ".into(),
        ..form("Other", "other", "")
    };
    create_with_repository(&sv, ws, &other).await.unwrap();
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM products), (SELECT count(*) FROM repositories),
                (SELECT count(*) FROM ticket_sources)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (2, 2, 2));
}

#[sqlx::test(migrations = "./migrations")]
async fn repositories_are_added_with_or_without_a_ticket_source(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let c = connection(&pool, ws, "github").await;
    let p = product(&pool, ws, "p").await;
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = services(&pool, &keys, &gw);

    assert!(
        !add_repository(&sv, ws, p, None, "acme/docs", false)
            .await
            .unwrap()
    );
    assert!(
        add_repository(&sv, ws, p, Some(c), "acme/app", true)
            .await
            .unwrap()
    );
    assert!(
        !add_repository(&sv, ws, p, Some(c), "acme/api", true)
            .await
            .unwrap()
    );
    let error = add_repository(&sv, ws, p, Some(c), "acme/app", true)
        .await
        .unwrap_err();
    assert_eq!(said(&error), "fullName: Value must be unique");
    let error = add_repository(&sv, ws, p, Some(c), "", true)
        .await
        .unwrap_err();
    assert_eq!(said(&error), "fullName: This field is required.");
    let error = add_repository(&sv, ws, p + 99, None, "a/b", false)
        .await
        .unwrap_err();
    assert_eq!(said(&error), NOT_IN_WORKSPACE);
    let rows: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM repositories), (SELECT count(*) FROM ticket_sources)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rows, (3, 2));
}

#[sqlx::test(migrations = "./migrations")]
async fn product_updates_state_checks_and_secret(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let other = workspace(&pool, "b").await;
    let c = connection(&pool, ws, "github").await;
    let p = product(&pool, ws, "p").await;
    ticket_source(&pool, ws, p, c, "acme/app").await;
    ticket_source(&pool, ws, p, c, "acme/web").await;
    sqlx::query(
        "UPDATE ticket_sources SET required_check_names = $1::jsonb WHERE repo = 'acme/app'",
    )
    .bind(json!(["lint", "ci"]).to_string())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE ticket_sources SET required_check_names = $1::jsonb WHERE repo = 'acme/web'",
    )
    .bind(json!(["ci", "e2e"]).to_string())
    .execute(&pool)
    .await
    .unwrap();
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = services(&pool, &keys, &gw);
    let mut conn = pool.acquire().await.unwrap();
    let conn: &mut PgConnection = &mut conn;

    assert_eq!(
        forge_check_names(&pool, ws, p).await.unwrap(),
        ["ci", "e2e", "lint"]
    );
    assert_eq!(
        forge_check_names(&pool, other, p).await.unwrap(),
        Vec::<String>::new()
    );
    copy_forge_checks(conn, ws, p, at(NOW)).await.unwrap();
    assert_eq!(
        products::find(&pool, ws, p)
            .await
            .unwrap()
            .unwrap()
            .required_checks
            .as_deref(),
        Some("ci, e2e, lint")
    );
    assert_eq!(
        copy_forge_checks(conn, ws, p, at(NOW))
            .await
            .unwrap_err()
            .to_string(),
        "Required checks are already set."
    );

    assert!(set_state(conn, ws, p, "observing", at(NOW)).await.is_ok());
    assert!(set_state(conn, ws, p, "active", at(NOW)).await.unwrap());
    assert!(!set_state(conn, ws, p, "active", at(NOW)).await.unwrap());
    assert_eq!(
        set_state(conn, ws, p, "paused", at(NOW))
            .await
            .unwrap_err()
            .to_string(),
        "Choose observing or active."
    );
    assert_eq!(
        set_state(conn, other, p, "active", at(NOW))
            .await
            .unwrap_err()
            .to_string(),
        NOT_IN_WORKSPACE
    );

    save_path_sets(&pool, ws, p, "auth: src/auth/**\ndocs:", at(NOW))
        .await
        .unwrap();
    let error = save_path_sets(&pool, ws, p, "Bad: x", at(NOW))
        .await
        .unwrap_err();
    assert!(said(&error).starts_with("sets: \"Bad\" is not a set name"));
    let change = ProductChange {
        executor: Some("runner".into()),
        auto_accept: Some(true),
        ..ProductChange::default()
    };
    products::update(&pool, ws, p, &change, at(NOW))
        .await
        .unwrap();
    let now = products::find(&pool, ws, p).await.unwrap().unwrap();
    assert_eq!((now.executor.as_str(), now.auto_accept), ("runner", true));
    assert_eq!(now.path_sets.0.keys().collect::<Vec<_>>(), ["auth", "docs"]);
    assert_eq!(now.deploy_wait_minutes, 60);

    assert!(!now.has_incident_secret);
    let shown = create_incident_secret(&sv, ws, p).await.unwrap();
    let stored: String = sqlx::query_scalar("SELECT incident_secret FROM products WHERE id = $1")
        .bind(p)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(shown.len(), 64);
    assert!(stored.starts_with("enc:v1:") && !stored.contains(&shown));
    assert!(
        products::find(&pool, ws, p)
            .await
            .unwrap()
            .unwrap()
            .has_incident_secret
    );
    assert!(create_incident_secret(&sv, other, p).await.is_err());
}
