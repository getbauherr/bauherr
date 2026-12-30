//! The Workspaces of the settings, connect, memory, readiness and relation tests.

use chrono::{Duration, Utc};
use serde_json::json;

use super::db::{Account, CURSOR, Db, Item, Mirror, pull, titled};
use crate::secrets;

pub(super) fn admin(email: &str) -> Account<'_> {
    Account {
        email,
        role: "admin",
        ..Account::default()
    }
}

/// Workspaces `acme`, `zeta`, `settingsco` and `hooks` with the accounts of the sign-in and settings tests;
/// returns `acme`.
pub(super) async fn accounts_and_settings(db: &Db, email: &str) -> anyhow::Result<i64> {
    db.account(admin(email)).await?;
    for worker in [1, 2] {
        let worker = email.replace('@', &format!("-w{worker}@"));
        db.account(admin(&worker)).await?;
    }
    db.account(admin("signout-shell@example.com")).await?;
    let acme = db.workspace("Acme", "acme").await?;
    let zeta = db.workspace("Zeta", "zeta").await?;
    let settingsco = db.workspace("Settingsco", "settingsco").await?;
    for email in [
        "member@example.com",
        "guard-bauherr@example.com",
        "members-edit@example.com",
    ] {
        db.bauherr(email, acme).await?;
    }
    db.bauherr("solo@example.com", zeta).await?;
    db.account(Account {
        email: "duo@example.com",
        role: "bauherr",
        member_of: &[acme, zeta],
        ..Account::default()
    })
    .await?;
    let web = acme_products(db, acme).await?;
    db.product(zeta, "Zeta App", "zeta-app", "observing")
        .await?;
    db.account(Account {
        email: "owner@example.com",
        role: "product-owner",
        assigned: Some((acme, &[web])),
        ..Account::default()
    })
    .await?;
    db.product(acme, "Acme Bare", "acme-bare", "observing")
        .await?;

    db.github(settingsco, "GitHub Settingsco").await?;
    let app = db
        .product(settingsco, "Settings App", "settingsco-app", "observing")
        .await?;
    staging(db, app).await?;
    db.repository(settingsco, app, "settingsco/app").await?;
    hooks(db).await?;
    Ok(acme)
}

pub(super) async fn staging(db: &Db, product: i64) -> anyhow::Result<()> {
    sqlx::query("UPDATE products SET staging_url = 'https://staging.example.com' WHERE id = $1")
        .bind(product)
        .execute(&db.pool)
        .await?;
    Ok(())
}

pub(super) async fn acme_products(db: &Db, acme: i64) -> anyhow::Result<i64> {
    let github = db.github(acme, "GitHub Acme").await?;
    let web = db
        .product(acme, "Acme Web", "acme-web", "observing")
        .await?;
    staging(db, web).await?;
    db.product(acme, "Acme Shop", "acme-shop", "observing")
        .await?;
    db.repository(acme, web, "acme/web").await?;
    db.source(acme, web, github, "acme/web", Some(CURSOR))
        .await?;
    let checks = db
        .product(acme, "Acme Checks", "acme-checks", "observing")
        .await?;
    db.repository(acme, checks, "acme/checks").await?;
    db.source(acme, checks, github, "acme/checks", Some(CURSOR))
        .await?;
    Ok(web)
}

pub(super) async fn hooks(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Hooks", "hooks").await?;
    db.github(workspace, "GitHub Hooks").await?;
    let config = json!({ "baseUrl": "https://gitlab.com" });
    let gitlab = db
        .connection(workspace, "GitLab Delivered", "gitlab", config, true)
        .await?;
    sqlx::query(
        "UPDATE connections SET webhook_secret = $2, webhook_delivered_at = '2026-11-19T10:00:00Z' WHERE id = $1",
    )
    .bind(gitlab)
    .bind(secrets::encrypt(&db.keys, "e2e-literal-hook-secret")?)
    .execute(&db.pool)
    .await?;
    Ok(())
}

pub(super) async fn connect_items(db: &Db, mirror: &Mirror, full: bool) -> anyhow::Result<()> {
    let year_ago = Utc::now() - Duration::days(400);
    let mut items = vec![
        (1, titled("Export fails for large files")),
        (
            2,
            Item {
                assignees: &["jo"],
                ..titled("Report shows the wrong year")
            },
        ),
        (
            3,
            Item {
                updated: Some(year_ago),
                ..titled("Old request")
            },
        ),
    ];
    if full {
        items.extend([
            (
                4,
                Item {
                    author: "stranger",
                    trusted: false,
                    ..titled("Please add a dark theme")
                },
            ),
            (
                5,
                Item {
                    state: "closed",
                    ..titled("Closed long ago")
                },
            ),
            (
                101,
                Item {
                    closes: &[1],
                    ..pull("abc1010", "Fix the export")
                },
            ),
            (102, pull("", "Bump a dependency")),
            (103, pull("", "Refactor the importer")),
        ]);
    }
    for (number, item) in items {
        mirror.item(db, number, item).await?;
    }
    Ok(())
}

pub(super) async fn connect(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Connect", "connect").await?;
    let shapes = [
        ("connect-look", "Look App", true, None),
        ("connect-switch", "Switch App", true, None),
        ("connect-copy", "Copy App", true, None),
        ("connect-importing", "Importing App", false, None),
        (
            "connect-broken",
            "Broken App",
            false,
            Some("GitHub answered 401: Bad credentials"),
        ),
    ];
    for (slug, name, imported, error) in shapes {
        let product = db.product(workspace, name, slug, "observing").await?;
        sqlx::query(
            "UPDATE products SET path_sets = $2, risk_areas = '[\"security\"]', backlog_brief_limit = 4,
               connected_at = now() WHERE id = $1",
        )
        .bind(product)
        .bind(json!({ "security": ["src/auth/**", "src/billing/**"], "ui": ["src/app/**"] }))
        .execute(&db.pool)
        .await?;
        let repo = format!("connect/{slug}");
        let mirror = db.mirror(workspace, product, &repo).await?;
        db.repository(workspace, product, &repo).await?;
        connect_items(db, &mirror, imported).await?;
        sqlx::query(
            "UPDATE ticket_sources SET imported_at = CASE WHEN $2 THEN now() END, last_polled_at = now(),
               last_error = $3, default_branch = CASE WHEN $2 THEN 'main' END,
               branch_protected = CASE WHEN $2 THEN 'yes' END,
               required_check_names = CASE WHEN $2 THEN '[\"test\",\"lint\"]'::jsonb END,
               has_agents_file = CASE WHEN $2 THEN false END, issue_form_count = CASE WHEN $2 THEN 0 END,
               facts_at = CASE WHEN $2 THEN now() END
             WHERE id = $1",
        )
        .bind(mirror.source)
        .bind(imported)
        .bind(error)
        .execute(&db.pool)
        .await?;
    }
    Ok(())
}

pub(super) async fn someday(db: &Db) -> anyhow::Result<()> {
    const LABEL: &str = "bauherr:someday";
    let workspace = db.workspace("Someday", "someday").await?;
    for (slug, name, repo, gitlab) in [
        ("someday-hub", "Someday Hub", "someday/hub", false),
        ("someday-lab", "Someday Lab", "someday/lab", true),
    ] {
        let product = db.product(workspace, name, slug, "observing").await?;
        let mirror = db.mirror(workspace, product, repo).await?;
        let parked = Item {
            labels: &[LABEL],
            ..titled("Parked idea")
        };
        mirror.item(db, 1, parked).await?;
        let another = Item {
            labels: &[LABEL, "idea"],
            ..titled("Another parked idea")
        };
        mirror.item(db, 2, another).await?;
        let closed = Item {
            labels: &[LABEL],
            state: "closed",
            ..titled("Closed idea")
        };
        mirror.item(db, 3, closed).await?;
        if gitlab {
            sqlx::query(
                "UPDATE connections SET kind = 'gitlab', config = $2
                 WHERE id = (SELECT connection_id FROM ticket_sources WHERE id = $1)",
            )
            .bind(mirror.source)
            .bind(json!({ "baseUrl": "https://git.example.com" }))
            .execute(&db.pool)
            .await?;
        }
    }
    Ok(())
}
