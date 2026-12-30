#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use api_settings_support::{Desk, assert_error, assert_field, assert_saved};
use bauherr_server::auth::password::{self, Verdict};
use chrono::TimeDelta;
use common::{connection, workspace};
use serde_json::json;
use sqlx::PgPool;

const BAUHERREN: &str = "/api/settings/people/bauherren";
const OWNERS: &str = "/api/settings/people/product-owners";
const NOT_IN_WORKSPACE: &str = "Not in this Workspace";

async fn id_of(desk: &Desk, email: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM accounts WHERE email = $1")
        .bind(email)
        .fetch_one(&desk.pool)
        .await
        .unwrap()
}

async fn workspaces_of(desk: &Desk, account: i64) -> Vec<i64> {
    sqlx::query_scalar("SELECT workspace_id FROM memberships WHERE account_id = $1 ORDER BY 1")
        .bind(account)
        .fetch_all(&desk.pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_new_bauherr_gets_a_temporary_password_shown_once(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let ws = desk.workspace.to_string();
    let state = desk
        .admin(
            BAUHERREN,
            json!({"email": " New@Example.com ", "role": "admin", "workspaces": [ws]}),
        )
        .await;
    let notice = state["notice"].as_str().unwrap();
    let password = notice
        .strip_prefix("Temporary password (shown once): ")
        .unwrap();
    assert_eq!(password.len(), 16);
    let id = id_of(&desk, "new@example.com").await;
    let (role, hash): (String, String) =
        sqlx::query_as("SELECT role, password_hash FROM accounts WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(role, "admin");
    assert_eq!(password::verify(password, &hash, None), Verdict::Right);
    assert_eq!(workspaces_of(&desk, id).await, [desk.workspace]);
}

#[sqlx::test]
async fn a_new_bauherr_is_refused_with_the_sentence_of_the_rule_it_breaks(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let ws = desk.workspace.to_string();
    let form = |email: &str, role: &str, workspaces: &[String]| json!({"email": email, "role": role, "workspaces": workspaces});
    assert_error(
        &desk
            .admin(
                BAUHERREN,
                form("a@b.de", "product-owner", std::slice::from_ref(&ws)),
            )
            .await,
        "Choose Admin or Bauherr.",
    );
    assert_error(
        &desk
            .admin(BAUHERREN, form("a@b.de", "bauherr", &["999999".into()]))
            .await,
        NOT_IN_WORKSPACE,
    );
    assert_error(
        &desk
            .admin(BAUHERREN, form("a@b.de", "bauherr", &["many".into()]))
            .await,
        NOT_IN_WORKSPACE,
    );
    assert_field(
        &desk
            .admin(
                BAUHERREN,
                form("not-an-email", "bauherr", std::slice::from_ref(&ws)),
            )
            .await,
        "email",
        "Please enter a valid email address.",
    );
    assert_field(
        &desk
            .admin(BAUHERREN, form("Bauherr@example.com", "bauherr", &[ws]))
            .await,
        "email",
        "A user with the given email is already registered.",
    );
}

#[sqlx::test]
async fn a_new_product_owner_holds_one_assignment(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let (p1, p2) = (desk.product("one").await, desk.product("two").await);
    let state = desk
        .admin(
            OWNERS,
            json!({
                "email": "po@example.com", "workspace": desk.workspace.to_string(),
                "scope": "products", "products": [p1.to_string(), p2.to_string(), p1.to_string()]
            }),
        )
        .await;
    assert!(
        state["notice"]
            .as_str()
            .unwrap()
            .starts_with("Temporary password")
    );
    let id = id_of(&desk, "po@example.com").await;
    let products: Vec<i64> =
        sqlx::query_scalar("SELECT product_id FROM assignments WHERE account_id = $1 ORDER BY 1")
            .bind(id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(products, [p1, p2]);

    let all = desk
        .admin(
            OWNERS,
            json!({"email": "all@example.com", "workspace": desk.workspace.to_string(), "scope": "workspace"}),
        )
        .await;
    assert!(all["notice"].is_string());
    let scope: String = sqlx::query_scalar("SELECT scope FROM memberships WHERE account_id = $1")
        .bind(id_of(&desk, "all@example.com").await)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(scope, "workspace");
}

#[sqlx::test]
async fn a_product_owner_form_refuses_a_foreign_workspace_and_foreign_products(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let other = workspace(&pool, "other").await;
    let foreign = common::product(&pool, other, "theirs").await;
    assert_error(
        &desk
            .admin(
                OWNERS,
                json!({"email": "a@b.de", "workspace": "999999", "scope": "workspace"}),
            )
            .await,
        NOT_IN_WORKSPACE,
    );
    assert_field(
        &desk
            .admin(
                OWNERS,
                json!({
                    "email": "a@b.de", "workspace": desk.workspace.to_string(),
                    "scope": "products", "products": [foreign.to_string()]
                }),
            )
            .await,
        "assignments",
        "Products must belong to the Workspace of their assignment",
    );
}

#[sqlx::test]
async fn saving_a_bauherr_writes_role_workspaces_login_and_subject(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let path = format!("/api/settings/people/{}", desk.bauherr);
    let form = json!({
        "role": "admin", "workspaces": [desk.workspace.to_string()], "githubLogin": "@octo",
        "oidcSubject": " issuer|sub "
    });
    assert_saved(&desk.admin(&path, form).await);
    let (role, login, subject): (String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT role, github_login, oidc_subject FROM accounts WHERE id = $1")
            .bind(desk.bauherr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (role.as_str(), login.as_deref(), subject.as_deref()),
        ("admin", Some("octo"), Some("issuer|sub"))
    );
    let cleared = json!({"role": "bauherr", "workspaces": [desk.workspace.to_string()]});
    assert_saved(&desk.admin(&path, cleared).await);
    let (login, subject): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT github_login, oidc_subject FROM accounts WHERE id = $1")
            .bind(desk.bauherr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((login, subject), (None, None));
}

#[sqlx::test]
async fn saving_a_bauherr_refuses_what_the_old_form_refused(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let ws = desk.workspace.to_string();
    let bauherr = format!("/api/settings/people/{}", desk.bauherr);
    let own = format!("/api/settings/people/{}", desk.admin);
    let owner = format!("/api/settings/people/{}", desk.owner);
    let cases = [
        (
            &bauherr,
            json!({"role": "owner", "workspaces": [&ws]}),
            "Choose Admin or Bauherr.",
        ),
        (
            &bauherr,
            json!({"role": "admin", "workspaces": ["999999"]}),
            NOT_IN_WORKSPACE,
        ),
        (
            &owner,
            json!({"role": "bauherr", "workspaces": [&ws]}),
            "Use the Product owner form.",
        ),
        (
            &own,
            json!({"role": "bauherr", "workspaces": [&ws]}),
            "You cannot change your own role.",
        ),
        (
            &own,
            json!({"role": "admin", "workspaces": []}),
            "Add another Admin first",
        ),
        (
            &"/api/settings/people/999999".to_owned(),
            json!({"role": "admin"}),
            "Not Found",
        ),
    ];
    for (path, body, sentence) in cases {
        assert_error(&desk.admin(path, body).await, sentence);
    }
}

#[sqlx::test]
async fn a_changed_forge_login_must_be_known_to_the_first_github_connection(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let path = format!("/api/settings/people/{}", desk.bauherr);
    let form = |login: &str| json!({"role": "bauherr", "workspaces": [desk.workspace.to_string()], "githubLogin": login});
    assert_saved(&desk.admin(&path, form("ghost")).await);
    connection(&pool, desk.workspace, "github").await;
    assert_field(
        &desk.admin(&path, form("@spook")).await,
        "githubLogin",
        "GitHub does not know @spook. Check the spelling.",
    );
    assert_saved(&desk.admin(&path, form("fake")).await);
    assert_saved(&desk.admin(&path, form("fake")).await);
}

#[sqlx::test]
async fn a_forge_login_taken_by_another_account_is_a_field_error(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let ws = desk.workspace.to_string();
    desk.admin(
        "/api/settings/profile/login",
        json!({"githubLogin": "octo"}),
    )
    .await;
    let path = format!("/api/settings/people/{}", desk.bauherr);
    let body = json!({"role": "bauherr", "workspaces": [ws], "githubLogin": "octo"});
    assert_field(
        &desk.admin(&path, body).await,
        "githubLogin",
        "This forge login is already linked to another account",
    );
}

#[sqlx::test]
async fn an_assignment_is_replaced_or_removed_for_one_workspace(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let (p1, p2) = (desk.product("one").await, desk.product("two").await);
    desk.assign(p1).await;
    let path = format!("/api/settings/people/{}/assignment", desk.owner);
    let ws = desk.workspace.to_string();
    let products = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT product_id FROM assignments WHERE account_id = $1 ORDER BY 1",
        )
        .bind(desk.owner)
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let replace = json!({"workspace": &ws, "scope": "products", "products": [p2.to_string()]});
    assert_saved(&desk.admin(&path, replace).await);
    assert_eq!(products().await, [p2]);
    let all = json!({"workspace": &ws, "scope": "workspace"});
    assert_saved(&desk.admin(&path, all).await);
    assert_eq!(products().await, Vec::<i64>::new());
    assert_eq!(workspaces_of(&desk, desk.owner).await, [desk.workspace]);
    let none = json!({"workspace": &ws, "scope": "none"});
    assert_saved(&desk.admin(&path, none).await);
    assert_eq!(workspaces_of(&desk, desk.owner).await, Vec::<i64>::new());
}

#[sqlx::test]
async fn an_assignment_is_only_for_a_product_owner_in_a_known_workspace(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let not_owner = format!("/api/settings/people/{}/assignment", desk.bauherr);
    assert_error(
        &desk
            .admin(&not_owner, json!({"workspace": "1", "scope": "none"}))
            .await,
        "Not a Product owner.",
    );
    let path = format!("/api/settings/people/{}/assignment", desk.owner);
    assert_error(
        &desk
            .admin(&path, json!({"workspace": "999999", "scope": "workspace"}))
            .await,
        NOT_IN_WORKSPACE,
    );
}

#[sqlx::test]
async fn a_role_changes_between_bauherr_and_product_owner(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let role_of = |id| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT role FROM accounts WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let path = format!("/api/settings/people/{}/role", desk.bauherr);
    assert_saved(
        &desk
            .admin(&path, json!({"role": "product-owner", "from": "bauherr"}))
            .await,
    );
    assert_eq!(role_of(desk.bauherr).await, "product-owner");
    assert_eq!(workspaces_of(&desk, desk.bauherr).await, Vec::<i64>::new());
    assert_saved(
        &desk
            .admin(&path, json!({"role": "bauherr", "from": "product-owner"}))
            .await,
    );
    assert_eq!(role_of(desk.bauherr).await, "bauherr");
}

#[sqlx::test]
async fn a_role_change_refuses_self_stale_pages_and_bad_roles(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let bauherr = format!("/api/settings/people/{}/role", desk.bauherr);
    let own = format!("/api/settings/people/{}/role", desk.admin);
    let cases = [
        (
            &bauherr,
            json!({"role": "admin", "from": "bauherr"}),
            "Choose Bauherr or Product owner.",
        ),
        (
            &own,
            json!({"role": "bauherr", "from": "admin"}),
            "You cannot change your own role.",
        ),
        (
            &bauherr,
            json!({"role": "product-owner", "from": "product-owner"}),
            "This account changed meanwhile. Reload the page.",
        ),
    ];
    for (path, body, sentence) in cases {
        assert_error(&desk.admin(path, body).await, sentence);
    }
}

#[sqlx::test]
async fn unlocking_clears_the_lock_and_the_failed_attempts(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let until = desk.app.state.clock.now() + TimeDelta::minutes(30);
    sqlx::query("UPDATE accounts SET lock_until = $2, login_attempts = 5 WHERE id = $1")
        .bind(desk.bauherr)
        .bind(until)
        .execute(&pool)
        .await
        .unwrap();
    let path = format!("/api/settings/people/{}/unlock", desk.bauherr);
    assert_saved(&desk.admin(&path, json!({})).await);
    let (lock, attempts): (Option<chrono::DateTime<chrono::Utc>>, i32) =
        sqlx::query_as("SELECT lock_until, login_attempts FROM accounts WHERE id = $1")
            .bind(desk.bauherr)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((lock, attempts), (None, 0));
    assert_error(
        &desk
            .admin("/api/settings/people/999999/unlock", json!({}))
            .await,
        "Not Found",
    );
}

#[sqlx::test]
async fn a_taken_oidc_subject_lands_on_its_field(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    sqlx::query("UPDATE accounts SET oidc_subject = 'issuer|dup' WHERE id = $1")
        .bind(desk.owner)
        .execute(&pool)
        .await
        .unwrap();
    let form = json!({
        "role": "bauherr", "workspaces": [desk.workspace.to_string()], "oidcSubject": "issuer|dup"
    });
    assert_field(
        &desk
            .admin(&format!("/api/settings/people/{}", desk.bauherr), form)
            .await,
        "oidcSubject",
        "Value must be unique",
    );
}

#[tokio::test]
async fn a_stale_account_write_lands_on_the_id_field() {
    use axum::response::IntoResponse;
    use bauherr_server::api::forms::FormError;
    use bauherr_server::auth::people::ACCOUNT_CHANGED;
    use bauherr_server::error::ApiError;

    let response = FormError::account(ApiError::Stale(ACCOUNT_CHANGED.to_owned())).into_response();
    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let state: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_field(&state, "id", ACCOUNT_CHANGED);
}
