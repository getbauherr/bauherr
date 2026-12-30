use std::collections::BTreeMap;
use std::error::Error;

use chrono::{DateTime, SecondsFormat, TimeDelta};
use sqlx::types::Json;
use sqlx::{PgConnection, PgExecutor};

use super::Knowledge;
use super::chunk::{chunk, layer_of};
use crate::db::transaction;
use crate::forge_io::reader::reader_for;

const BACKOFF: TimeDelta = TimeDelta::minutes(10);

type Indexed = BTreeMap<String, String>;

#[derive(sqlx::FromRow)]
#[allow(clippy::struct_field_names)]
struct WorkspaceRow {
    knowledge_repo: Option<String>,
    knowledge_connection_id: Option<i64>,
    knowledge_indexed: Option<Json<Indexed>>,
}

#[derive(sqlx::FromRow)]
struct ProductRow {
    id: i64,
    slug: String,
    repo: Option<String>,
    connection_id: Option<i64>,
}

struct Target {
    key: String,
    source: String,
    repo: String,
    connection_id: i64,
    slug: Option<String>,
}

impl Target {
    fn fail_key(&self) -> String {
        if self.key == "git" {
            "gitFailed".to_owned()
        } else {
            format!("{}:failed", self.key)
        }
    }
}

struct Progress {
    indexed: Indexed,
    changed: bool,
}

#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn is_markdown(path: &str) -> bool {
    path.ends_with(".md")
}

#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn is_doc(path: &str) -> bool {
    path == "README.md" || (path.starts_with("docs/") && path.ends_with(".md"))
}

async fn product_targets(
    db: impl PgExecutor<'_>,
    workspace_id: i64,
    knowledge_repo: Option<&str>,
) -> Result<Vec<Target>, sqlx::Error> {
    let products: Vec<ProductRow> = sqlx::query_as(
        "SELECT p.id, p.slug,
           (SELECT r.full_name FROM repositories r WHERE r.product_id = p.id ORDER BY r.id LIMIT 1) AS repo,
           (SELECT s.connection_id FROM ticket_sources s WHERE s.product_id = p.id ORDER BY s.id LIMIT 1)
             AS connection_id
         FROM products p WHERE p.workspace_id = $1 ORDER BY p.id",
    )
    .bind(workspace_id)
    .fetch_all(db)
    .await?;
    Ok(products
        .into_iter()
        .filter_map(|product| {
            let (repo, connection_id) = (product.repo?, product.connection_id?);
            (Some(repo.as_str()) != knowledge_repo).then(|| Target {
                key: format!("product:{}", product.id),
                source: format!("{repo}#{}", product.id),
                repo,
                connection_id,
                slug: Some(product.slug),
            })
        })
        .collect())
}

async fn save(
    db: impl PgExecutor<'_>,
    workspace_id: i64,
    indexed: &Indexed,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspaces SET knowledge_indexed = $2, updated_at = now() WHERE id = $1")
        .bind(workspace_id)
        .bind(Json(indexed))
        .execute(db)
        .await?;
    Ok(())
}

async fn replace_source(
    db: &mut PgConnection,
    workspace_id: i64,
    target: &Target,
    commit: &str,
    files: &[(String, String)],
) -> Result<(), sqlx::Error> {
    let mut columns: [Vec<Option<String>>; 5] = Default::default();
    let [layers, paths, logicals, products, headings] = &mut columns;
    let mut texts = Vec::new();
    for (path, text) in files {
        let placed = layer_of(path, target.slug.as_deref());
        for piece in chunk(text, is_markdown(path)) {
            layers.push(Some(placed.layer.as_str().to_owned()));
            paths.push(Some(path.clone()));
            logicals.push(Some(placed.logical.clone()));
            products.push(placed.product.clone());
            headings.push(Some(piece.heading));
            texts.push(piece.text);
        }
    }
    sqlx::query("DELETE FROM knowledge_chunks WHERE workspace_id = $1 AND source = $2")
        .bind(workspace_id)
        .bind(&target.source)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "INSERT INTO knowledge_chunks (workspace_id, source, layer, path, logical, product, heading, text, commit)
         SELECT $1, $2, layer, path, logical, product, heading, text, $3
         FROM unnest($4::text[], $5::text[], $6::text[], $7::text[], $8::text[], $9::text[])
           AS t(layer, path, logical, product, heading, text)",
    )
    .bind(workspace_id)
    .bind(&target.source)
    .bind(commit)
    .bind(layers.as_slice())
    .bind(paths.as_slice())
    .bind(logicals.as_slice())
    .bind(products.as_slice())
    .bind(headings.as_slice())
    .bind(&texts)
    .execute(db)
    .await?;
    Ok(())
}

impl Knowledge<'_> {
    /// Brings the index of the Workspace in line with its Knowledge repository and the repositories of its
    /// Products. A source is read again only when its default branch moved; a source that failed is left
    /// alone for ten minutes and keeps its old chunks. True when the index state was saved.
    pub async fn resync(&self, workspace_id: i64) -> Result<bool, sqlx::Error> {
        let ws: WorkspaceRow = sqlx::query_as(
            "SELECT knowledge_repo, knowledge_connection_id, knowledge_indexed FROM workspaces WHERE id = $1",
        )
        .bind(workspace_id)
        .fetch_one(self.pool)
        .await?;
        let mut state = Progress {
            indexed: ws
                .knowledge_indexed
                .map(|Json(indexed)| indexed)
                .unwrap_or_default(),
            changed: false,
        };
        let targets =
            product_targets(self.pool, workspace_id, ws.knowledge_repo.as_deref()).await?;
        let mut keep = vec![ws.knowledge_repo.clone().unwrap_or_default()];
        keep.extend(targets.iter().map(|target| target.source.clone()));
        sqlx::query("DELETE FROM knowledge_chunks WHERE workspace_id = $1 AND source <> ALL($2)")
            .bind(workspace_id)
            .bind(&keep)
            .execute(self.pool)
            .await?;
        state.indexed.retain(|key, _| {
            let stale = key.starts_with("product:")
                && !targets
                    .iter()
                    .any(|target| *key == target.key || *key == target.fail_key());
            state.changed |= stale;
            !stale
        });

        match (ws.knowledge_repo, ws.knowledge_connection_id) {
            (Some(repo), Some(connection_id)) => {
                let target = Target {
                    key: "git".to_owned(),
                    source: repo.clone(),
                    repo,
                    connection_id,
                    slug: None,
                };
                self.sync_source(workspace_id, &mut state, &target, is_markdown)
                    .await?;
            }
            _ => {
                for key in ["git", "gitFailed"] {
                    state.changed |= state
                        .indexed
                        .remove(key)
                        .is_some_and(|value| !value.is_empty());
                }
            }
        }
        for target in &targets {
            self.sync_source(workspace_id, &mut state, target, is_doc)
                .await?;
        }
        if state.changed {
            save(self.pool, workspace_id, &state.indexed).await?;
        }
        Ok(state.changed)
    }

    async fn sync_source(
        &self,
        workspace_id: i64,
        state: &mut Progress,
        target: &Target,
        pick: fn(&str) -> bool,
    ) -> Result<(), sqlx::Error> {
        let fail_key = target.fail_key();
        let failed_at = state
            .indexed
            .get(&fail_key)
            .and_then(|failure| failure.strip_prefix(&format!("{}|", target.repo)))
            .and_then(|at| DateTime::parse_from_rfc3339(at).ok());
        let now = self.clock.now();
        if failed_at.is_some_and(|at| now - at.to_utc() < BACKOFF) {
            return Ok(());
        }
        match self.index_source(workspace_id, state, target, pick).await {
            Ok(()) => {
                state.changed |= state.indexed.remove(&fail_key).is_some();
            }
            Err(error) => {
                tracing::error!(%error, workspace = workspace_id, repo = %target.repo, "knowledge resync failed");
                state.indexed.insert(
                    fail_key,
                    format!(
                        "{}|{}",
                        target.repo,
                        now.to_rfc3339_opts(SecondsFormat::Millis, true)
                    ),
                );
                save(self.pool, workspace_id, &state.indexed).await?;
            }
        }
        Ok(())
    }

    async fn index_source(
        &self,
        workspace_id: i64,
        state: &mut Progress,
        target: &Target,
        pick: fn(&str) -> bool,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let forge = reader_for(self.forges, target.connection_id).await?;
        let listing = forge.list_files(&target.repo, None).await?;
        let marker = format!("{}@{}", target.repo, listing.commit);
        if state.indexed.get(&target.key) == Some(&marker) {
            return Ok(());
        }
        if listing.truncated {
            tracing::warn!(
                workspace = workspace_id,
                repo = %target.repo,
                "tree truncated by the forge; indexing the files returned"
            );
        }
        let mut files = Vec::new();
        for path in listing.paths.iter().filter(|path| pick(path)) {
            let text = forge
                .get_file(&target.repo, path, Some(&listing.commit))
                .await?;
            files.push((path.clone(), text));
        }
        transaction(self.pool, async |tx: &mut PgConnection| {
            replace_source(tx, workspace_id, target, &listing.commit, &files).await
        })
        .await?;
        state.indexed.insert(target.key.clone(), marker);
        state.changed = true;
        Ok(())
    }
}
