#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod gateway_support;

use bauherr_server::api::extract::{Account, Role};
use bauherr_server::config::Keys;
use bauherr_server::gateway::Gateway;
use bauherr_server::settings::Services;
use bauherr_server::settings::archive::{
    ADMIN_ONLY, RESTORE_DAYS, archive, archived_workspaces, delete_impact, purge, purge_due,
    restore,
};
use bauherr_server::settings::audit::load_audit;
use bauherr_server::settings::workspaces::{self};
use chrono::TimeDelta;
use common::{NOW, account, at, membership, product, workspace};
use gateway_support::{gateway, keys};
use serde_json::json;
use sqlx::PgPool;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sv<'a>(pool: &'a PgPool, keys: &'a Keys, gw: &'a Gateway, minutes: i64) -> Services<'a> {
    Services {
        pool,
        keys,
        gateway: gw,
        now: at(NOW) + TimeDelta::minutes(minutes),
    }
}

fn actor(id: i64, role: Role) -> Account {
    Account {
        id,
        email: format!("a{id}@x.test"),
        role,
        github_login: None,
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn archive_restore_and_purge_follow_the_state_machine(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let admin_id = account(&pool, "a@x.test", "admin").await;
    let admin = Account {
        id: admin_id,
        email: "a@x.test".into(),
        role: Role::Admin,
        github_login: None,
    };
    let owner = actor(admin_id, Role::ProductOwner);
    let (a, b) = (workspace(&pool, "a").await, workspace(&pool, "b").await);
    sqlx::query("UPDATE workspaces SET gateway_key = 'enc:v1:x' WHERE id = $1")
        .bind(a)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO agent_sessions (workspace_id, public_id, role, connected_at) VALUES ($1, 's1', 'builder', $2)",
    )
    .bind(a)
    .bind(at(NOW))
    .execute(&pool)
    .await
    .unwrap();
    product(&pool, a, "p").await;
    let impact = delete_impact(&pool, a).await.unwrap();
    assert_eq!(
        (impact.products, impact.sessions, impact.connections),
        (1, 1, 0)
    );

    let s0 = sv(&pool, &keys, &gw, 0);
    assert_eq!(
        archive(&s0, &owner, a, "a").await.unwrap_err().to_string(),
        ADMIN_ONLY
    );
    assert_eq!(
        restore(&s0, &owner, a).await.unwrap_err().to_string(),
        ADMIN_ONLY
    );
    assert_eq!(
        restore(&s0, &admin, a).await.unwrap_err().to_string(),
        "This Workspace cannot be restored."
    );
    assert_eq!(
        archive(&s0, &admin, a + 99, "a")
            .await
            .unwrap_err()
            .to_string(),
        "Workspace not found."
    );

    assert_eq!(
        archive(&s0, &admin, a, "wrong")
            .await
            .unwrap_err()
            .to_string(),
        "Type the Workspace name to confirm."
    );
    archive(&s0, &admin, a, "a").await.unwrap();
    let row = workspaces::find(&pool, a).await.unwrap().unwrap();
    assert_eq!(row.archived_at, Some(at(NOW)));
    assert_eq!(row.purge_at, Some(at(NOW) + TimeDelta::days(RESTORE_DAYS)));
    let (key, ended, reason): (Option<String>, bool, Option<String>) = sqlx::query_as(
        "SELECT (SELECT gateway_key FROM workspaces WHERE id = $1), disconnected_at IS NOT NULL, end_reason
         FROM agent_sessions WHERE workspace_id = $1",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (key, ended, reason.as_deref()),
        (None, true, Some("disconnect"))
    );
    assert_eq!(
        archive(&s0, &admin, a, "a").await.unwrap_err().to_string(),
        "Workspace not found."
    );
    assert_eq!(
        archive(&s0, &admin, b, "b").await.unwrap_err().to_string(),
        "You cannot delete your last Workspace."
    );
    assert_eq!(archived_workspaces(&pool).await.unwrap().len(), 1);

    restore(&s0, &admin, a).await.unwrap();
    assert!(
        workspaces::find(&pool, a)
            .await
            .unwrap()
            .unwrap()
            .archived_at
            .is_none()
    );
    archive(&s0, &admin, a, "a").await.unwrap();
    let due = RESTORE_DAYS * 24 * 60;
    assert_eq!(
        restore(&sv(&pool, &keys, &gw, due), &admin, a)
            .await
            .unwrap_err()
            .to_string(),
        "This Workspace cannot be restored."
    );
    assert!(!purge(&sv(&pool, &keys, &gw, due - 1), a).await.unwrap());
    assert!(!purge(&s0, b).await.unwrap());
    assert_eq!(
        purge_due(&sv(&pool, &keys, &gw, due - 1)).await.unwrap(),
        Vec::<i64>::new()
    );

    membership(&pool, admin_id, a, "workspace").await;
    let kinds = |rows: Vec<bauherr_server::settings::audit::AuditRow>| {
        rows.into_iter().map(|r| r.kind).collect::<Vec<_>>()
    };
    assert_eq!(
        kinds(load_audit(&pool, a, None).await.unwrap()),
        ["workspace:restore"]
    );
    assert_eq!(purge_due(&sv(&pool, &keys, &gw, due)).await.unwrap(), [a]);

    let left: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM workspaces WHERE id = $1), (SELECT count(*) FROM products),
                (SELECT count(*) FROM accounts WHERE id = $2)",
    )
    .bind(a)
    .bind(admin_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 0, 1));
    let touches: Vec<(String, Option<i64>, String)> =
        sqlx::query_as("SELECT kind, workspace_id, actor FROM human_touches ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        touches,
        [
            ("workspace:delete".to_owned(), None, "a@x.test".to_owned()),
            ("workspace:restore".to_owned(), None, "a@x.test".to_owned()),
            ("workspace:delete".to_owned(), None, "a@x.test".to_owned()),
            ("workspace:purge".to_owned(), None, "system".to_owned()),
        ]
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn a_failing_purge_changes_nothing(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let (a, _b) = (workspace(&pool, "a").await, workspace(&pool, "b").await);
    product(&pool, a, "p").await;
    sqlx::query("INSERT INTO human_touches (workspace_id, kind, actor, at) VALUES ($1, 'ticket:move', 'x', $2)")
        .bind(a)
        .bind(at(NOW))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE workspaces SET archived_at = $2, purge_at = $2 WHERE id = $1")
        .bind(a)
        .bind(at(NOW))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'refused'; END $$",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER refuse BEFORE DELETE ON products FOR EACH ROW EXECUTE FUNCTION refuse()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let s = sv(&pool, &keys, &gw, 0);
    assert!(purge(&s, a).await.is_err());
    assert_eq!(purge_due(&s).await.unwrap(), Vec::<i64>::new());
    let kept: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM workspaces WHERE id = $1), (SELECT count(*) FROM products),
                (SELECT count(*) FROM human_touches WHERE kind = 'ticket:move')",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, (1, 1, 1));
}

#[sqlx::test(migrations = "./migrations")]
async fn every_table_of_a_workspace_goes_with_it(pool: PgPool) {
    let rules: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT c.conrelid::regclass::text, a.attname,
                CASE c.confdeltype WHEN 'c' THEN 'cascade' WHEN 'n' THEN 'set null' ELSE 'other' END
         FROM pg_constraint c
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = ANY (c.conkey)
         WHERE c.contype = 'f' AND c.confrelid = 'workspaces'::regclass
           AND (c.conrelid::regclass::text <> 'products' OR a.attname = 'workspace_id')
         ORDER BY 1, 2",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(rules.len() > 20, "{rules:?}");
    let others: Vec<_> = rules
        .iter()
        .filter(|(_, _, rule)| rule != "cascade")
        .collect();
    assert_eq!(
        others,
        [&(
            "human_touches".to_owned(),
            "workspace_id".to_owned(),
            "set null".to_owned()
        )]
    );
}

fn admin_account(id: i64) -> Account {
    Account {
        id,
        email: "a@x.test".into(),
        role: Role::Admin,
        github_login: None,
    }
}

async fn key_server(delete_status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"resources": [
                {"id": "k1", "value": {"metadata": {"name": "workspace-a"}}},
                {"id": "k2", "value": {"metadata": {"name": "workspace-a-session"}}},
                {"id": "k3", "value": {"metadata": {"name": "workspace-b"}}},
            ]})),
        )
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(delete_status).set_body_json(json!({})))
        .mount(&server)
        .await;
    server
}

async fn deleted_paths(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "DELETE")
        .map(|r| r.url.path().rsplit('/').next().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn archiving_deletes_the_gateway_keys_and_a_refusing_gateway_archives_nothing(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let admin_id = account(&pool, "a@x.test", "admin").await;
    let admin = admin_account(admin_id);
    let a = workspace(&pool, "a").await;
    workspace(&pool, "b").await;
    sqlx::query("UPDATE workspaces SET gateway_key = 'enc:v1:x' WHERE id = $1")
        .bind(a)
        .execute(&pool)
        .await
        .unwrap();

    let refusing = key_server(500).await;
    let url = refusing.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    assert!(
        archive(&sv(&pool, &keys, &gw, 0), &admin, a, "a")
            .await
            .is_err()
    );
    let row = workspaces::find(&pool, a).await.unwrap().unwrap();
    assert!(row.archived_at.is_none());
    let (key, touches): (Option<String>, i64) = sqlx::query_as(
        "SELECT gateway_key, (SELECT count(*) FROM human_touches) FROM workspaces WHERE id = $1",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((key.as_deref(), touches), (Some("enc:v1:x"), 0));

    let working = key_server(200).await;
    let url = working.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    archive(&sv(&pool, &keys, &gw, 0), &admin, a, "a")
        .await
        .unwrap();
    assert_eq!(deleted_paths(&working).await, ["k1", "k2"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn purging_removes_the_provider_files_of_the_slug_only(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let server = key_server(200).await;
    let url = server.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let (a, _b) = (workspace(&pool, "a").await, workspace(&pool, "b").await);
    let providers = dir.path().join("providers");
    std::fs::create_dir_all(&providers).unwrap();
    for name in ["ws-a.anthropic.key", "ws-b.anthropic.key"] {
        std::fs::write(providers.join(name), "k").unwrap();
    }
    sqlx::query("UPDATE workspaces SET archived_at = $2, purge_at = $2 WHERE id = $1")
        .bind(a)
        .bind(at(NOW))
        .execute(&pool)
        .await
        .unwrap();
    assert!(purge(&sv(&pool, &keys, &gw, 0), a).await.unwrap());
    assert!(!providers.join("ws-a.anthropic.key").exists());
    assert!(providers.join("ws-b.anthropic.key").exists());
}

#[sqlx::test(migrations = "./migrations")]
async fn purging_leaves_every_row_of_another_workspace_alone(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let (a, b) = (workspace(&pool, "a").await, workspace(&pool, "b").await);
    let person = account(&pool, "p@x.test", "bauherr").await;
    for ws in [a, b] {
        product(&pool, ws, "p").await;
        membership(&pool, person, ws, "workspace").await;
        for kind in ["ticket:move", "workspace:restore"] {
            sqlx::query(
                "INSERT INTO human_touches (workspace_id, kind, actor, at) VALUES ($1, $2, 'x', $3)",
            )
            .bind(ws)
            .bind(kind)
            .bind(at(NOW))
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    sqlx::query("UPDATE workspaces SET archived_at = $2, purge_at = $2 WHERE id = $1")
        .bind(a)
        .bind(at(NOW))
        .execute(&pool)
        .await
        .unwrap();
    assert!(purge(&sv(&pool, &keys, &gw, 0), a).await.unwrap());

    let kept: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM products WHERE workspace_id = $1),
                (SELECT count(*) FROM memberships WHERE workspace_id = $1),
                (SELECT count(*) FROM human_touches WHERE workspace_id = $1)",
    )
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, (1, 1, 2));
    let gone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM human_touches WHERE kind = 'ticket:move' AND workspace_id IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(gone, 1);
}
