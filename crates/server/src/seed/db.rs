//! Rows the fixtures write directly, in the stored shape.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::config::Keys;
use crate::secrets;

pub(super) const CURSOR: &str = "2026-10-30T09:00:00Z";
const DUMMY_SECRET: &str = "e2e-dummy-secret";

pub(super) struct Db {
    pub pool: PgPool,
    pub keys: Arc<Keys>,
    password_hash: String,
}

/// One account: every one signs in with the seeded password.
#[derive(Default)]
pub(super) struct Account<'a> {
    pub email: &'a str,
    pub role: &'a str,
    pub github_login: Option<&'a str>,
    pub oidc_subject: Option<&'a str>,
    /// Workspaces the account is a member of.
    pub member_of: &'a [i64],
    /// A Workspace and the Products in it the account is assigned to.
    pub assigned: Option<(i64, &'a [i64])>,
}

/// A mirrored issue or pull request; `Item::default()` is an open trusted issue of `jo`.
pub(super) struct Item<'a> {
    pub kind: &'a str,
    pub title: Option<&'a str>,
    pub author: &'a str,
    pub trusted: bool,
    pub state: &'a str,
    pub labels: &'a [&'a str],
    pub assignees: &'a [&'a str],
    pub closes: &'a [i64],
    pub updated: Option<DateTime<Utc>>,
    pub head: &'a str,
}

impl Default for Item<'_> {
    fn default() -> Self {
        Self {
            kind: "issue",
            title: None,
            author: "jo",
            trusted: true,
            state: "open",
            labels: &[],
            assignees: &[],
            closes: &[],
            updated: None,
            head: "",
        }
    }
}

pub(super) fn titled(title: &str) -> Item<'_> {
    Item {
        title: Some(title),
        ..Item::default()
    }
}

pub(super) fn pull<'a>(head: &'a str, title: &'a str) -> Item<'a> {
    Item {
        kind: "pr",
        head,
        ..titled(title)
    }
}

/// The mirrored side of one repository of a Product.
#[derive(Debug, Clone)]
pub(super) struct Mirror {
    pub workspace: i64,
    pub product: i64,
    pub source: i64,
    pub repo: String,
}

impl Mirror {
    pub async fn item(&self, db: &Db, number: i64, item: Item<'_>) -> anyhow::Result<i64> {
        let title = item
            .title
            .map_or_else(|| format!("Ticket {number}"), str::to_owned);
        let path = if item.kind == "pr" { "pull/" } else { "" };
        let id = sqlx::query_scalar(
            "INSERT INTO mirror_items (workspace_id, source_id, product_id, repo, number, kind, title, body, state,
               author, author_trusted, labels, assignees, url, forge_created_at, forge_updated_at, head_sha, closes,
               synced_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'body', $8, $9, $10, $11, $12, $13, now() - interval '1 day',
               coalesce($14, now()), $15, $16, now())
             RETURNING id",
        )
        .bind(self.workspace)
        .bind(self.source)
        .bind(self.product)
        .bind(&self.repo)
        .bind(number)
        .bind(item.kind)
        .bind(title)
        .bind(item.state)
        .bind(item.author)
        .bind(item.trusted)
        .bind(json!(item.labels))
        .bind(json!(item.assignees))
        .bind(format!("https://forge/{path}{number}"))
        .bind(item.updated)
        .bind(item.head)
        .bind(json!(item.closes))
        .fetch_one(&db.pool)
        .await?;
        Ok(id)
    }
}

impl Db {
    pub fn new(pool: PgPool, keys: Arc<Keys>, password_hash: String) -> Self {
        Self {
            pool,
            keys,
            password_hash,
        }
    }

    pub async fn workspace(&self, name: &str, slug: &str) -> anyhow::Result<i64> {
        let id =
            sqlx::query_scalar("INSERT INTO workspaces (name, slug) VALUES ($1, $2) RETURNING id")
                .bind(name)
                .bind(slug)
                .fetch_one(&self.pool)
                .await?;
        Ok(id)
    }

    pub async fn account(&self, account: Account<'_>) -> anyhow::Result<()> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (email, role, github_login, oidc_subject, password_hash)
             VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(account.email)
        .bind(account.role)
        .bind(account.github_login)
        .bind(account.oidc_subject)
        .bind(&self.password_hash)
        .fetch_one(&self.pool)
        .await?;
        let member =
            "INSERT INTO memberships (account_id, workspace_id, scope) VALUES ($1, $2, $3)";
        for workspace in account.member_of {
            sqlx::query(member)
                .bind(id)
                .bind(workspace)
                .bind("workspace")
                .execute(&self.pool)
                .await?;
        }
        if let Some((workspace, products)) = account.assigned {
            sqlx::query(member)
                .bind(id)
                .bind(workspace)
                .bind("products")
                .execute(&self.pool)
                .await?;
            for product in products {
                sqlx::query(
                    "INSERT INTO assignments (account_id, workspace_id, product_id) VALUES ($1, $2, $3)",
                )
                .bind(id)
                .bind(workspace)
                .bind(product)
                .execute(&self.pool)
                .await?;
            }
        }
        Ok(())
    }

    /// A Bauherr who is a member of one Workspace.
    pub async fn bauherr(&self, email: &str, workspace: i64) -> anyhow::Result<()> {
        self.account(Account {
            email,
            role: "bauherr",
            member_of: &[workspace],
            ..Account::default()
        })
        .await
    }

    pub async fn product(
        &self,
        workspace: i64,
        name: &str,
        slug: &str,
        state: &str,
    ) -> anyhow::Result<i64> {
        let id = sqlx::query_scalar(
            "INSERT INTO products (workspace_id, name, slug, state) VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(workspace)
        .bind(name)
        .bind(slug)
        .bind(state)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// A forge Connection; `secret` seals the dummy token the fake forge never reads.
    pub async fn connection(
        &self,
        workspace: i64,
        name: &str,
        kind: &str,
        config: Value,
        secret: bool,
    ) -> anyhow::Result<i64> {
        let sealed = secret
            .then(|| secrets::encrypt(&self.keys, DUMMY_SECRET))
            .transpose()?;
        let id = sqlx::query_scalar(
            "INSERT INTO connections (workspace_id, name, kind, config, secret) VALUES ($1, $2, $3, $4, $5)
             RETURNING id",
        )
        .bind(workspace)
        .bind(name)
        .bind(kind)
        .bind(config)
        .bind(sealed)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn github(&self, workspace: i64, name: &str) -> anyhow::Result<i64> {
        self.connection(workspace, name, "github", json!({}), true)
            .await
    }

    pub async fn repository(
        &self,
        workspace: i64,
        product: i64,
        full_name: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO repositories (workspace_id, product_id, full_name) VALUES ($1, $2, $3)",
        )
        .bind(workspace)
        .bind(product)
        .bind(full_name)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn source(
        &self,
        workspace: i64,
        product: i64,
        connection: i64,
        repo: &str,
        cursor: Option<&str>,
    ) -> anyhow::Result<i64> {
        let id = sqlx::query_scalar(
            "INSERT INTO ticket_sources (workspace_id, product_id, connection_id, repo, cursor)
             VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(workspace)
        .bind(product)
        .bind(connection)
        .bind(repo)
        .bind(cursor)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// The ticket source of `repo` in the Workspace, behind a bare GitHub Connection when it is new.
    pub async fn mirror(&self, workspace: i64, product: i64, repo: &str) -> anyhow::Result<Mirror> {
        let known: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM ticket_sources WHERE workspace_id = $1 AND repo = $2",
        )
        .bind(workspace)
        .bind(repo)
        .fetch_optional(&self.pool)
        .await?;
        let source = match known {
            Some(source) => source,
            None => {
                let connection = self
                    .connection(workspace, "gh", "github", json!({}), false)
                    .await?;
                self.source(workspace, product, connection, repo, None)
                    .await?
            }
        };
        Ok(Mirror {
            workspace,
            product,
            source,
            repo: repo.to_owned(),
        })
    }

    pub async fn relation(
        &self,
        workspace: i64,
        from: i64,
        to: i64,
        kind: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO ticket_relations (workspace_id, from_item_id, to_item_id, type) VALUES ($1, $2, $3, $4)",
        )
        .bind(workspace)
        .bind(from)
        .bind(to)
        .bind(kind)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
