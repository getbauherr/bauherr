//! What a claimed run gets to work with: the files of its context pack, the checkout, the model and the
//! gateway key.

use std::collections::BTreeMap;

use bauherr_core::events::Stage;
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{Role, fold_options};
use bauherr_core::stages::module_key;
use bauherr_core::state::State;
use bauherr_core::text::pull::pull_title;
use bauherr_forge::ForgeKind;
use bauherr_runner::{Checkout, Lease, Result, RunnerError, Work};
use serde_json::{Map, Value};
use sqlx::PgExecutor;

use super::{RunnerServer, server_error};
use crate::engine::lifecycle_config;
use crate::forge_io::connect::{ConnectionInput, connection_input, web_origin};
use crate::forge_io::limits::hold_of_record;
use crate::forge_io::reader::reader_for;
use crate::gateway::admin::KeyWorkspace;
use crate::gateway::llm::tier_models;
use crate::secrets::decrypt;
use crate::state::Tier;
use crate::store::events::read_events;
use crate::store::records::{StoredRecord, read_record};
use crate::store::runs::Run;

const FACT_FIELDS: [&str; 3] = ["pr", "headSha", "patchId"];
const NO_SKILL: &str =
    "No skill text is installed for this stage: do what the record and the result schema ask for.";

/// The repository of a record and the Connection that reaches it.
pub(super) struct Source {
    pub connection: ConnectionInput,
    pub repo: String,
}

const fn tier_of(role: Role) -> (Tier, &'static str) {
    match role {
        Role::Builder => (Tier::Standard, "standard"),
        Role::Reviewer | Role::Verifier => (Tier::Strong, "strong"),
    }
}

fn pretty(value: &Value) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(value).unwrap_or_default()
    )
}

fn without_facts(schema: Value) -> Value {
    let Value::Object(mut schema) = schema else {
        return schema;
    };
    let mut properties = match schema.remove("properties") {
        Some(Value::Object(properties)) => properties,
        _ => Map::new(),
    };
    let mut required = match schema.remove("required") {
        Some(Value::Array(required)) => required,
        _ => Vec::new(),
    };
    properties.retain(|name, _| !FACT_FIELDS.contains(&name.as_str()));
    required.retain(|name| {
        !name
            .as_str()
            .is_some_and(|name| FACT_FIELDS.contains(&name))
    });
    schema.insert("properties".to_owned(), Value::Object(properties));
    schema.insert("required".to_owned(), Value::Array(required));
    Value::Object(schema)
}

/// The files of `.bauherr/`: the pack without its skill and result schema, the skill, and the schema
/// without the fields the Runner fills in itself.
fn files_of(pack: Value) -> BTreeMap<String, String> {
    let mut context = match pack {
        Value::Object(context) => context,
        _ => Map::new(),
    };
    let skill = match context.remove("skill") {
        Some(Value::String(skill)) => skill,
        _ => NO_SKILL.to_owned(),
    };
    let schema = without_facts(context.remove("resultSchema").unwrap_or(Value::Null));
    BTreeMap::from([
        ("context.json".to_owned(), pretty(&Value::Object(context))),
        ("SKILL.md".to_owned(), skill),
        ("result.schema.json".to_owned(), pretty(&schema)),
    ])
}

/// The head branch of pull request `pr` of the record's repository, as the Mirror has it.
async fn head_ref_of(db: impl PgExecutor<'_>, stored: &StoredRecord, pr: i64) -> Result<String> {
    let head: Option<Option<String>> = sqlx::query_scalar(
        "SELECT head_ref FROM mirror_items
         WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'pr'",
    )
    .bind(stored.workspace)
    .bind(&stored.record.source.repo)
    .bind(pr)
    .fetch_optional(db)
    .await
    .map_err(server_error)?;
    head.flatten().ok_or_else(|| {
        server_error(format!(
            "Pull request #{pr} is not in the mirror yet: wait for the next sync."
        ))
    })
}

struct Plan {
    branch: String,
    from: Option<String>,
    push: Option<String>,
}

impl RunnerServer {
    pub(super) async fn source_of(&self, record_id: i64) -> Result<Source> {
        let pool = &self.state.pool;
        let found: Option<(i64, String)> = sqlx::query_as(
            "SELECT s.connection_id, r.source_repo FROM records r
             JOIN ticket_sources s ON s.workspace_id = r.workspace_id AND s.product_id = r.product_id
               AND s.repo = r.source_repo
             WHERE r.id = $1",
        )
        .bind(record_id)
        .fetch_optional(pool)
        .await
        .map_err(server_error)?;
        let connection = match found {
            Some((connection, repo)) => connection_input(pool, &self.state.keys, connection)
                .await
                .map_err(server_error)?
                .map(|connection| Source { connection, repo }),
            None => None,
        };
        connection.ok_or_else(|| {
            server_error(format!(
                "Record {record_id} has no ticket source: connect the repository first."
            ))
        })
    }

    pub(super) async fn default_branch(&self, record_id: i64, source: &Source) -> Result<String> {
        let reader = reader_for(self.state.forges.as_ref(), source.connection.id)
            .await
            .map_err(server_error)?;
        match reader.get_repository(&source.repo).await {
            Ok(repository) => Ok(repository.default_branch),
            Err(error) => Err(self.forge_error(record_id, &error).await),
        }
    }

    /// Where the run starts and what leaves the checkout: a Build pushes, onto the pull request it was sent
    /// back to when there is one; a Verify reads the pull request; every other stage only reads.
    async fn plan(&self, run: &Run, stored: &StoredRecord, state: &State) -> Result<Plan> {
        let pool = &self.state.pool;
        let number = stored.record.source.number;
        match run.stage {
            Stage::Build => {
                let from = match &state.patch {
                    Some(patch) => Some(head_ref_of(pool, stored, patch.pr).await?),
                    None => None,
                };
                Ok(Plan {
                    branch: format!("bauherr/{number}-{}", run.id),
                    from,
                    push: Some(format!("{} (#{number})", pull_title(&stored.record))),
                })
            }
            Stage::Verify => {
                let Some(patch) = &state.patch else {
                    return Err(server_error(
                        "The record has no patch to verify: send it back to Build.",
                    ));
                };
                Ok(Plan {
                    branch: format!("bauherr/verify-{}", run.id),
                    from: Some(head_ref_of(pool, stored, patch.pr).await?),
                    push: None,
                })
            }
            stage => Ok(Plan {
                branch: format!("bauherr/{stage}-{}", run.id),
                from: None,
                push: None,
            }),
        }
    }

    async fn checkout(&self, run: &Run, stored: &StoredRecord, state: &State) -> Result<Checkout> {
        let source = self.source_of(run.record_id).await?;
        let default_branch = self.default_branch(run.record_id, &source).await?;
        let Plan { branch, from, push } = self.plan(run, stored, state).await?;
        let Source { connection, repo } = source;
        let base = match &self.state.config.git_base_url {
            Some(base) => base.clone(),
            None => web_origin(connection.kind, &connection.config).map_err(server_error)?,
        };
        let user = match connection.kind {
            ForgeKind::Gitlab => "oauth2",
            ForgeKind::Github => "x-access-token",
        };
        Ok(Checkout {
            remote: format!("{base}/{repo}.git"),
            user: user.to_owned(),
            default_branch,
            branch,
            from,
            push,
        })
    }

    async fn model(&self, workspace: i64, role: Role) -> Result<String> {
        let models = tier_models(&self.state.pool, workspace)
            .await
            .map_err(server_error)?;
        Ok(models.get(tier_of(role).0).to_owned())
    }

    async fn gateway_key(&self, workspace: i64) -> Result<String> {
        let found = KeyWorkspace::load(&self.state.pool, workspace)
            .await
            .map_err(server_error)?
            .ok_or_else(|| server_error(format!("Workspace {workspace} does not exist")))?;
        let Some(stored) = found.gateway_key.as_deref().filter(|key| !key.is_empty()) else {
            return Err(server_error(format!(
                "Workspace {} has no gateway key",
                found.slug
            )));
        };
        decrypt(&self.state.keys, stored).map_err(server_error)
    }

    /// Everything the run needs, read once. A stage no module works and a Connection on hold answer `Held`.
    pub(super) async fn work_of(&self, run: &Run, lease: &Lease) -> Result<Work> {
        if module_key(run.stage, run.role).is_none() {
            return Err(RunnerError::Held(format!(
                "No module is registered for stage {} yet: nothing can be worked here.",
                run.stage
            )));
        }
        let pool = &self.state.pool;
        let held = {
            let mut conn = self.conn().await?;
            hold_of_record(&mut conn, run.record_id, self.now()).await
        };
        if let Some(hold) = held.map_err(server_error)? {
            return Err(RunnerError::Held(hold.message));
        }
        let pack = self.neighbours.pack(run).await.map_err(server_error)?;
        let stored = read_record(pool, run.record_id)
            .await
            .map_err(server_error)?;
        let config = lifecycle_config(pool, run.record_id)
            .await
            .map_err(server_error)?;
        let events = read_events(pool, run.record_id)
            .await
            .map_err(server_error)?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        let checkout = self.checkout(run, &stored, &state).await?;
        Ok(Work {
            lease: lease.clone(),
            record_id: run.record_id,
            stage: run.stage.as_str().to_owned(),
            role: run.role.as_str().to_owned(),
            read_only: matches!(run.stage, Stage::Intake | Stage::Brief | Stage::Done),
            model: self.model(stored.workspace, run.role).await?,
            gateway_key: self.gateway_key(stored.workspace).await?,
            checkout,
            files: files_of(pack),
            criteria: stored
                .record
                .criteria
                .iter()
                .map(|c| c.id.clone())
                .collect(),
        })
    }
}
