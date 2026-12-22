#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use api_settings_support::{Desk, assert_error, assert_field, assert_saved};
use common::{connection, ticket_source, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;

type Refusal = (&'static str, Value, Vec<(&'static str, String)>);

const NOT_IN_WORKSPACE: &str = "Not in this Workspace";

fn product_path(id: i64, tail: &str) -> String {
    format!("/api/settings/products/{id}/{tail}")
}

async fn count(desk: &Desk, table: &str, product: i64) -> i64 {
    let sql = match table {
        "repositories" => "SELECT count(*) FROM repositories WHERE product_id = $1",
        _ => "SELECT count(*) FROM ticket_sources WHERE product_id = $1",
    };
    sqlx::query_scalar(sql)
        .bind(product)
        .fetch_one(&desk.pool)
        .await
        .unwrap()
}

async fn row(desk: &Desk, product: i64) -> Value {
    sqlx::query_scalar("SELECT to_jsonb(p) FROM products p WHERE id = $1")
        .bind(product)
        .fetch_one(&desk.pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_product_is_created_with_its_repository_and_ticket_source(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let github = connection(&pool, desk.workspace, "github").await;
    let body = |extra: Value| {
        let mut body = json!({
            "name": " Shop ", "connection": github.to_string(), "fullName": "acme/shop"
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let state = desk.admin("/api/settings/products", body(json!({}))).await;
    assert_saved(&state);
    let (id, slug, connected): (i64, String, bool) = sqlx::query_as(
        "SELECT id, slug, connected_at IS NOT NULL FROM products WHERE name = 'Shop'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((slug.as_str(), connected), ("shop", true));
    assert_eq!(
        (
            count(&desk, "repositories", id).await,
            count(&desk, "ticket_sources", id).await
        ),
        (1, 1)
    );

    let opened = desk
        .admin(
            "/api/settings/products",
            body(json!({"name": "Blog", "fullName": "__other", "repoOther": "acme/blog", "open": "1"})),
        )
        .await;
    let blog: i64 = sqlx::query_scalar("SELECT id FROM products WHERE slug = 'blog'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        opened,
        json!({"saved": true, "redirect": format!("/settings/products/{blog}/connect")})
    );
}

#[sqlx::test]
async fn a_new_product_names_each_field_that_needs_attention(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let github = connection(&pool, desk.workspace, "github").await;
    desk.product("shop").await;
    let ok = json!({"name": "N", "connection": github.to_string(), "fullName": "acme/n"});
    let with = |key: &str, value: &str| {
        let mut body = ok.clone();
        body[key] = json!(value);
        body
    };
    let cases = [
        (
            with("slug", "shop"),
            "slug",
            "Another Product already uses this short name.",
        ),
        (
            with("slug", "Bad Slug"),
            "slug",
            "Use lowercase letters, digits and dashes.",
        ),
        (with("fullName", ""), "fullName", "Choose a repository."),
        (
            with("fullName", "no-slash"),
            "fullName",
            "Use owner/name, for example acme/shop.",
        ),
        (
            {
                let mut body = with("name", " ");
                body["slug"] = json!("blank");
                body
            },
            "name",
            "This field is required.",
        ),
        (
            with("connection", "0"),
            "connection",
            "This field is required.",
        ),
    ];
    for (body, path, message) in cases {
        assert_field(
            &desk.admin("/api/settings/products", body).await,
            path,
            message,
        );
    }
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test]
async fn a_repository_is_added_and_the_first_source_sends_the_owner_to_connect(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let github = connection(&pool, desk.workspace, "github").await;
    let product = desk.product("shop").await;
    let path = product_path(product, "repositories");
    let plain = desk.admin(&path, json!({"fullName": "acme/docs"})).await;
    assert_saved(&plain);
    assert_eq!(
        (
            count(&desk, "repositories", product).await,
            count(&desk, "ticket_sources", product).await
        ),
        (1, 0)
    );
    let first = desk
        .admin(
            &path,
            json!({"connection": github.to_string(), "fullName": "acme/shop", "readTickets": "on"}),
        )
        .await;
    assert_eq!(
        first,
        json!({"saved": true, "redirect": format!("/settings/products/{product}/connect")})
    );
    let second = desk
        .admin(
            &path,
            json!({"connection": github.to_string(), "fullName": "acme/more", "readTickets": "on"}),
        )
        .await;
    assert_saved(&second);
    assert_field(
        &desk
            .admin(
                &path,
                json!({"connection": github.to_string(), "fullName": "acme/more", "readTickets": "on"}),
            )
            .await,
        "fullName",
        "Value must be unique",
    );
    assert_error(
        &desk
            .admin(
                &product_path(999_999, "repositories"),
                json!({"fullName": "a/b"}),
            )
            .await,
        NOT_IN_WORKSPACE,
    );
}

#[sqlx::test]
async fn path_sets_are_saved_and_a_bad_line_lands_on_the_sets_field(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let path = product_path(product, "path-sets");
    assert_saved(
        &desk
            .admin(&path, json!({"sets": "core: src/**, lib/**\ndocs:"}))
            .await,
    );
    let sets = row(&desk, product).await["path_sets"].clone();
    assert_eq!(sets, json!({"core": ["src/**", "lib/**"], "docs": []}));
    assert_field(
        &desk.admin(&path, json!({"sets": "Core: src"})).await,
        "sets",
        "\"Core\" is not a set name: use lowercase letters, digits and dashes, then a colon and the paths.",
    );
    assert_error(
        &desk
            .admin(&product_path(999_999, "path-sets"), json!({"sets": ""}))
            .await,
        NOT_IN_WORKSPACE,
    );
}

#[sqlx::test]
async fn a_product_switches_between_observing_and_active(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let path = product_path(product, "state");
    let set = |state: &str| desk.admin_with_engine(&path, json!({"state": state}));
    assert_saved(&set("observing").await);
    assert_eq!(row(&desk, product).await["state"], "observing");
    assert_saved(&set("active").await);
    assert_eq!(row(&desk, product).await["state"], "active");
    assert_error(&set("paused").await, "Choose observing or active.");
    assert_error(
        &desk
            .admin_with_engine(&product_path(999_999, "state"), json!({"state": "active"}))
            .await,
        NOT_IN_WORKSPACE,
    );
}

#[sqlx::test]
async fn each_settings_section_saves_its_fields(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    assert_saved(
        &desk
            .admin(
                &product_path(product, "path-sets"),
                json!({"sets": "core: src/**"}),
            )
            .await,
    );

    assert_saved(
        &desk
            .admin(
                &product_path(product, "executor"),
                json!({"executor": "runner"}),
            )
            .await,
    );
    assert_saved(
        &desk
            .admin(
                &product_path(product, "release-mode"),
                json!({"releaseMode": "direct"}),
            )
            .await,
    );
    let intake = json!({
        "outsideIssuesPerDay": "5", "reporterRemindDays": "3", "reporterSilentDays": "7",
        "excludedLabels": "wontfix, dup ,wontfix", "autoClose": "on"
    });
    assert_saved(&desk.admin(&product_path(product, "intake"), intake).await);
    let gates = json!({
        "backlogBriefLimit": "4", "autoAcceptMaxSendBack": "20", "riskAreas": ["core"], "autoAccept": "on"
    });
    assert_saved(&desk.admin(&product_path(product, "gates"), gates).await);
    let proof = json!({
        "requiredChecks": "ci, lint", "deployChecks": "deploy", "deployWaitMinutes": "30",
        "stagingUrl": "https://staging.example.com"
    });
    assert_saved(&desk.admin(&product_path(product, "proof"), proof).await);

    let row: Value = sqlx::query_scalar("SELECT to_jsonb(p) FROM products p WHERE id = $1")
        .bind(product)
        .fetch_one(&pool)
        .await
        .unwrap();
    for (key, expected) in [
        ("executor", json!("runner")),
        ("release_mode", json!("direct")),
        ("outside_issues_per_day", json!(5)),
        ("reporter_remind_days", json!(3)),
        ("reporter_silent_days", json!(7)),
        ("intake_excluded_labels", json!(["wontfix", "dup"])),
        ("auto_close", json!(true)),
        ("backlog_brief_limit", json!(4)),
        ("auto_accept_max_send_back", json!(20)),
        ("risk_areas", json!(["core"])),
        ("auto_accept", json!(true)),
        ("required_checks", json!("ci, lint")),
        ("deploy_checks", json!("deploy")),
        ("deploy_wait_minutes", json!(30)),
        ("staging_url", json!("https://staging.example.com")),
    ] {
        assert_eq!(row[key], expected, "{key}");
    }
}

#[sqlx::test]
async fn each_settings_section_refuses_with_the_old_sentences(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let whole = "Enter a whole number from";
    let cases: [Refusal; 8] = [
        (
            "executor",
            json!({"executor": "cloud"}),
            vec![("executor", "Choose a session or the Runner.".into())],
        ),
        (
            "release-mode",
            json!({}),
            vec![("releaseMode", "Choose how releases happen.".into())],
        ),
        (
            "intake",
            json!({"outsideIssuesPerDay": "5", "reporterRemindDays": "7", "reporterSilentDays": "7"}),
            vec![(
                "reporterSilentDays",
                "Silence counts after the reminder: use more days.".into(),
            )],
        ),
        (
            "intake",
            json!({"outsideIssuesPerDay": "0", "reporterRemindDays": "1x", "reporterSilentDays": "91"}),
            vec![
                ("outsideIssuesPerDay", format!("{whole} 1 to 50.")),
                ("reporterRemindDays", format!("{whole} 1 to 90.")),
                ("reporterSilentDays", format!("{whole} 1 to 90.")),
            ],
        ),
        (
            "gates",
            json!({"backlogBriefLimit": "5", "autoAcceptMaxSendBack": "101", "riskAreas": ["nope"]}),
            vec![("autoAcceptMaxSendBack", format!("{whole} 0 to 100."))],
        ),
        (
            "gates",
            json!({"backlogBriefLimit": "5", "autoAcceptMaxSendBack": "10", "riskAreas": ["nope", "ghost"]}),
            vec![(
                "riskAreas",
                "nope, ghost is not one of the path sets.".into(),
            )],
        ),
        (
            "proof",
            json!({"deployWaitMinutes": "4", "stagingUrl": "ftp://x"}),
            vec![
                ("deployWaitMinutes", format!("{whole} 5 to 1440.")),
                (
                    "stagingUrl",
                    "Enter an address starting with https://.".into(),
                ),
            ],
        ),
        (
            "proof",
            json!({"requiredChecks": "x".repeat(101), "deployWaitMinutes": "5"}),
            vec![(
                "requiredChecks",
                "A check name is at most 100 characters.".into(),
            )],
        ),
    ];
    for (section, body, fields) in cases {
        let state = desk.admin(&product_path(product, section), body).await;
        let expected: serde_json::Map<String, Value> = fields
            .into_iter()
            .map(|(path, message)| (path.to_owned(), json!(message)))
            .collect();
        let count = expected.len();
        assert_eq!(state["fields"], Value::Object(expected), "{section}");
        let sentence = if count == 1 {
            "1 field needs attention".to_owned()
        } else {
            format!("{count} fields need attention")
        };
        assert_eq!(state["error"], sentence, "{section}");
        assert!(state.get("saved").is_none());
    }
    for section in ["executor", "release-mode", "intake", "gates", "proof"] {
        assert_error(
            &desk.admin(&product_path(999_999, section), json!({})).await,
            NOT_IN_WORKSPACE,
        );
    }
}

#[sqlx::test]
async fn forge_checks_are_copied_once_and_only_when_the_forge_requires_some(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let github = connection(&pool, desk.workspace, "github").await;
    let product = desk.product("shop").await;
    let path = product_path(product, "forge-checks/copy");
    assert_error(
        &desk.admin(&path, json!({})).await,
        "The forge does not require any checks.",
    );
    let source = ticket_source(&pool, desk.workspace, product, github, "acme/shop").await;
    sqlx::query("UPDATE ticket_sources SET required_check_names = $2 WHERE id = $1")
        .bind(source)
        .bind(json!(["lint", "build"]))
        .execute(&pool)
        .await
        .unwrap();
    assert_saved(&desk.admin(&path, json!({})).await);
    assert_eq!(row(&desk, product).await["required_checks"], "build, lint");
    assert_error(
        &desk.admin(&path, json!({})).await,
        "Required checks are already set.",
    );
}

#[sqlx::test]
async fn incident_intake_is_switched_and_the_secret_is_shown_once(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    assert_saved(
        &desk
            .admin(
                &product_path(product, "alerts"),
                json!({"incidentIntake": "on"}),
            )
            .await,
    );
    assert_eq!(row(&desk, product).await["incident_intake"], true);
    assert_saved(
        &desk
            .admin(&product_path(product, "alerts"), json!({}))
            .await,
    );
    assert_eq!(row(&desk, product).await["incident_intake"], false);

    let state = desk
        .admin(&product_path(product, "alerts/secret"), json!({}))
        .await;
    let secret = state["notice"].as_str().unwrap();
    assert!(secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()));
    let stored = row(&desk, product).await["incident_secret"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(stored.starts_with("enc:v1:") && !stored.contains(secret));
    for tail in ["alerts", "alerts/secret"] {
        assert_error(
            &desk.admin(&product_path(999_999, tail), json!({})).await,
            NOT_IN_WORKSPACE,
        );
    }
}

#[sqlx::test]
async fn rows_are_removed_behind_the_guards_of_their_kind(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let github = connection(&pool, desk.workspace, "github").await;
    let product = desk.product("shop").await;
    let source = ticket_source(&pool, desk.workspace, product, github, "acme/shop").await;
    let repository = common::repository(&pool, desk.workspace, product, "acme/shop").await;
    let remove =
        |collection: &str, id: i64| json!({"collection": collection, "id": id.to_string()});
    let path = "/api/settings/remove";

    assert_error(
        &desk.admin(path, remove("products", product)).await,
        "Still referenced by 1 repositories, 1 ticket sources.",
    );
    assert_saved(&desk.admin(path, remove("ticket_sources", source)).await);
    assert_saved(&desk.admin(path, remove("repositories", repository)).await);
    let redirect = desk.admin(path, remove("products", product)).await;
    assert_eq!(
        redirect,
        json!({"saved": true, "redirect": "/settings/products"})
    );

    assert_error(
        &desk.admin(path, remove("accounts", 1)).await,
        "Unknown collection.",
    );
    assert_error(
        &desk.admin(path, remove("bauherren", desk.admin)).await,
        "You cannot remove yourself.",
    );
    assert_error(
        &desk.admin(path, remove("bauherren", 999_999)).await,
        "Not Found",
    );
    assert_saved(&desk.admin(path, remove("bauherren", desk.bauherr)).await);
    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts WHERE id = $1")
        .bind(desk.bauherr)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(gone, 0);

    let other = workspace(&pool, "other").await;
    let theirs = common::product(&pool, other, "theirs").await;
    assert_error(
        &desk.admin(path, remove("products", theirs)).await,
        NOT_IN_WORKSPACE,
    );
    assert_error(
        &desk
            .admin(path, json!({"collection": "products", "id": "x"}))
            .await,
        NOT_IN_WORKSPACE,
    );
}

#[sqlx::test]
async fn a_product_with_tickets_cannot_be_removed(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let world = common::World {
        workspace: desk.workspace,
        account: desk.admin,
        product,
        connection: 0,
        repository: 0,
        source: 0,
    };
    let new = common::NewRecord {
        number: 1,
        stage: "intake",
        waiting_on: "nobody",
        data: json!({}),
        events: &[],
    };
    common::record(&pool, &world, desk.app.state.clock.now(), new).await;
    let state = desk
        .admin(
            "/api/settings/remove",
            json!({"collection": "products", "id": product.to_string()}),
        )
        .await;
    assert_error(&state, "This Product has 1 ticket and cannot be deleted.");
}

#[sqlx::test]
async fn a_product_turning_active_sends_its_deferred_writes_and_staying_active_does_not(
    pool: PgPool,
) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let record: i64 = sqlx::query_scalar(
        "INSERT INTO records (workspace_id, product_id, source_forge, source_repo, source_number, stage, waiting_on, data)
         VALUES ($1, $2, 'github', 'acme/shop', 1, 'intake', 'nobody', '{}') RETURNING id",
    )
    .bind(desk.workspace)
    .bind(product)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO events (workspace_id, record_id, type, actor, data)
         VALUES ($1, $2, 'forge.write.deferred', 'factory', '{}')",
    )
    .bind(desk.workspace)
    .bind(record)
    .execute(&pool)
    .await
    .unwrap();
    let path = product_path(product, "state");
    let set = |state: &str| desk.admin_with_engine(&path, json!({"state": state}));

    assert_saved(&set("active").await);
    assert_saved(&set("observing").await);
    let refused = set("active").await;
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|sentence| sentence.contains("is no deferred write")),
        "{refused}"
    );
    assert_eq!(row(&desk, product).await["state"], "active");
}

#[sqlx::test]
async fn the_state_route_without_an_engine_layer_answers_500(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let product = desk.product("shop").await;
    let reply = desk
        .app
        .post_as(
            &desk.admin_cookie,
            &product_path(product, "state"),
            &json!({"state": "observing"}),
        )
        .await;
    assert_eq!(reply.status, 500);
}
