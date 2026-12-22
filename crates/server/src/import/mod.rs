//! `bauherr import`: copies an old Payload database into the new schema. The rules: `port/design/schema.md` 5.

mod report;
mod tables;
mod validate;

use std::future::poll_fn;
use std::pin::Pin;

use futures_core::Stream;
use sqlx::{Connection, FromRow, PgConnection, PgPool};

use crate::config::{Keys, Secret};
use crate::db;
use crate::secrets;

pub use report::{Count, Failure, ImportError, Report};
use tables::{TABLES, Table};

const SNAPSHOT: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";
const COPY_BUFFER: usize = 1 << 20;

const PRESENT: &str =
    "SELECT tablename::text FROM pg_tables WHERE schemaname = current_schema() ORDER BY 1";
const MIGRATIONS: &str = "_sqlx_migrations";

const FILLED: &str = "SELECT 'workspaces' WHERE EXISTS (SELECT FROM workspaces)
    UNION ALL SELECT 'accounts' WHERE EXISTS (SELECT FROM accounts)
    UNION ALL SELECT 'memory_document_versions' WHERE EXISTS (SELECT FROM memory_document_versions)
    UNION ALL SELECT 'instance_state' WHERE EXISTS (SELECT FROM instance_state)
    UNION ALL SELECT 'human_touches' WHERE EXISTS (SELECT FROM human_touches)";

const FINDINGS: &str = concat!(include_str!("kept.sql"), include_str!("checks.sql"));

const SECRETS: &str = concat!(
    include_str!("kept.sql"),
    "SELECT 'workspaces.gateway_key' AS field, id::bigint AS id, gateway_key AS value FROM workspaces
       WHERE gateway_key <> ''
     UNION ALL SELECT 'connections.secret', id, secret FROM connections JOIN k_connections USING (id)
       WHERE secret <> ''
     UNION ALL SELECT 'connections.webhook_secret', id, webhook_secret FROM connections JOIN k_connections USING (id)
       WHERE webhook_secret <> ''
     UNION ALL SELECT 'products.incident_secret', id, incident_secret FROM products JOIN k_products USING (id)
       WHERE incident_secret <> ''
     ORDER BY 1, 2"
);

const KNOWLEDGE_CONNECTIONS: &str = concat!(
    include_str!("kept.sql"),
    "SELECT t.id::bigint AS workspace_id, k.id::bigint AS connection_id
     FROM workspaces t JOIN k_connections k ON k.id = t.knowledge_connection_id ORDER BY 1"
);

#[derive(FromRow)]
struct Finding {
    fatal: bool,
    line: String,
}

#[derive(FromRow)]
struct StoredSecret {
    field: String,
    id: i64,
    value: String,
}

#[derive(FromRow)]
struct KnowledgeConnection {
    workspace_id: i64,
    connection_id: i64,
}

async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    poll_fn(|context| Pin::new(&mut *stream).poll_next(context)).await
}

fn keys(encryption_key: &Secret) -> Keys {
    Keys {
        secret_key: Secret::new(""),
        encryption_key: encryption_key.clone(),
    }
}

/// Copies every product table of the old Payload database behind `old` into the new schema behind `new`, in one
/// transaction: either everything arrives or nothing. `new` must be a database without tables, which gets the
/// schema first, or hold the schema without rows; any other target is refused untouched. `old` is only read.
/// A secret that the old database holds unencrypted is sealed with `encryption_key`.
pub async fn run(
    old: &mut PgConnection,
    new: &PgPool,
    encryption_key: Option<&Secret>,
) -> Result<Report, ImportError> {
    prepare(new).await?;
    let mut old = old.begin_with(SNAPSHOT).await?;
    let report = db::transaction(new, async |new: &mut PgConnection| {
        let secrets: Vec<StoredSecret> = sqlx::query_as(SECRETS).fetch_all(&mut *old).await?;
        let (sealed, plain): (Vec<StoredSecret>, Vec<StoredSecret>) = secrets
            .into_iter()
            .partition(|secret| secrets::is_encrypted(&secret.value));
        let notes = check(&mut old, &plain, &sealed, encryption_key).await?;
        let mut counts = Vec::with_capacity(TABLES.len());
        for table in &TABLES {
            counts.push(copy(&mut old, new, table).await?);
        }
        link_knowledge(&mut old, new).await?;
        if let Some(key) = encryption_key {
            seal(new, &plain, key).await?;
        }
        for sequence in TABLES.iter().filter_map(|table| table.sequence) {
            sqlx::query(sequence).execute(&mut *new).await?;
        }
        Ok::<_, ImportError>(Report {
            tables: counts,
            sealed: plain.len(),
            notes,
        })
    })
    .await?;
    old.rollback().await?;
    Ok(report)
}

async fn prepare(new: &PgPool) -> Result<(), ImportError> {
    let present: Vec<String> = sqlx::query_scalar(PRESENT).fetch_all(new).await?;
    if present.iter().any(|table| table == MIGRATIONS) {
        let filled: Vec<String> = sqlx::query_scalar(FILLED).fetch_all(new).await?;
        if !filled.is_empty() {
            return Err(ImportError::NotEmpty(filled));
        }
    } else if !present.is_empty() {
        return Err(ImportError::Foreign(present));
    }
    db::migrate(new).await?;
    Ok(())
}

async fn check(
    old: &mut PgConnection,
    plain: &[StoredSecret],
    sealed: &[StoredSecret],
    encryption_key: Option<&Secret>,
) -> Result<Vec<String>, ImportError> {
    let findings: Vec<Finding> = sqlx::query_as(FINDINGS).fetch_all(&mut *old).await?;
    let (fatal, notes): (Vec<Finding>, Vec<Finding>) =
        findings.into_iter().partition(|finding| finding.fatal);
    let lines = |findings: Vec<Finding>| {
        let mut lines: Vec<String> = findings.into_iter().map(|finding| finding.line).collect();
        lines.sort();
        lines
    };
    let mut problems = lines(fatal);
    match encryption_key {
        None => problems.extend(plain.iter().map(|secret| {
            format!(
                "{} of row {} is stored unencrypted: set ENCRYPTION_KEY or ENCRYPTION_KEY_FILE so that the \
                 import can seal it",
                secret.field, secret.id
            )
        })),
        Some(key) if !plain.is_empty() && !sealed.is_empty() => {
            let keys = keys(key);
            if !sealed
                .iter()
                .any(|secret| secrets::decrypt(&keys, &secret.value).is_ok())
            {
                problems.push(format!(
                    "ENCRYPTION_KEY opens none of the {} encrypted secrets of the old database: pass the key they \
                     were sealed with, or the server cannot read the secrets this import seals",
                    sealed.len()
                ));
            }
        }
        Some(_) => {}
    }
    let failures = validate::failures(old).await?;
    if problems.is_empty() && failures.is_empty() {
        Ok(lines(notes))
    } else {
        Err(ImportError::Refused { problems, failures })
    }
}

async fn copy(
    old: &mut PgConnection,
    new: &mut PgConnection,
    table: &Table,
) -> Result<Count, ImportError> {
    let source: i64 = sqlx::query_scalar(table.count).fetch_one(&mut *old).await?;
    let imported = pipe(old, new, table)
        .await
        .map_err(|source| ImportError::Copy {
            table: table.name,
            source,
        })?;
    Ok(Count {
        table: table.name,
        source,
        imported: i64::try_from(imported).unwrap_or(i64::MAX),
    })
}

async fn pipe(
    old: &mut PgConnection,
    new: &mut PgConnection,
    table: &Table,
) -> Result<u64, sqlx::Error> {
    let mut rows = old.copy_out_raw(table.copy_out).await?;
    let mut sink = new.copy_in_raw(table.copy_in).await?;
    let mut buffer = Vec::with_capacity(COPY_BUFFER);
    while let Some(chunk) = next(&mut rows).await {
        buffer.extend_from_slice(&chunk?);
        if buffer.len() >= COPY_BUFFER {
            sink.send(buffer.as_slice()).await?;
            buffer.clear();
        }
    }
    sink.send(buffer.as_slice()).await?;
    sink.finish().await
}

async fn link_knowledge(old: &mut PgConnection, new: &mut PgConnection) -> Result<(), sqlx::Error> {
    let links: Vec<KnowledgeConnection> = sqlx::query_as(KNOWLEDGE_CONNECTIONS)
        .fetch_all(&mut *old)
        .await?;
    for link in links {
        sqlx::query("UPDATE workspaces SET knowledge_connection_id = $2 WHERE id = $1")
            .bind(link.workspace_id)
            .bind(link.connection_id)
            .execute(&mut *new)
            .await?;
    }
    Ok(())
}

async fn seal(
    new: &mut PgConnection,
    plain: &[StoredSecret],
    key: &Secret,
) -> Result<(), ImportError> {
    let keys = keys(key);
    for secret in plain {
        let statement = match secret.field.as_str() {
            "workspaces.gateway_key" => "UPDATE workspaces SET gateway_key = $2 WHERE id = $1",
            "connections.secret" => "UPDATE connections SET secret = $2 WHERE id = $1",
            "connections.webhook_secret" => {
                "UPDATE connections SET webhook_secret = $2 WHERE id = $1"
            }
            _ => "UPDATE products SET incident_secret = $2 WHERE id = $1",
        };
        sqlx::query(statement)
            .bind(secret.id)
            .bind(secrets::encrypt(&keys, &secret.value)?)
            .execute(&mut *new)
            .await?;
    }
    Ok(())
}
