//! One row per Ticket: the record document under an optimistic version, and the projection beside it.

use bauherr_core::events::Stage;
use bauherr_core::record::guard::{PatchBy, RecordError, RecordPatch, check_writes, patched};
use bauherr_core::record::schema::{
    RecordField, RecordSource, RecordType, TicketRecord, describe_issue, empty_record, parse_record,
};
use bauherr_core::state::Card;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgConnection, PgExecutor, Row};
use ts_rs::TS;

use super::{Result, word_of, words};

words! {
    pub enum WaitingOn {
        Owner = "owner",
        Agents = "agents",
        Reporter = "reporter",
        Author = "author",
        Nobody = "nobody",
    }
}

/// The card the owner sees. `seq` is the number of events when it was raised: a decision names it, so an
/// answer to an earlier card is told apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StoredCard {
    #[serde(flatten)]
    pub shown: Card,
    pub seq: u32,
}

/// The card to store: one that is already shown keeps its `seq`, a new or changed one gets `seq`.
pub fn raised(held: Option<&StoredCard>, card: Option<Card>, seq: u32) -> Option<StoredCard> {
    let shown = card?;
    let seq = held
        .filter(|held| held.shown == shown)
        .map_or(seq, |held| held.seq);
    Some(StoredCard { shown, seq })
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredRecord {
    pub id: i64,
    pub workspace: i64,
    pub version: i32,
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub rank: f64,
    pub card: Option<StoredCard>,
    pub parked: Option<String>,
    pub record: TicketRecord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRecord {
    pub workspace: i64,
    pub product: i64,
    pub source: RecordSource,
    pub kind: RecordType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatchInput {
    pub expected_version: i32,
    /// The fields the writer declared; the patch may set no other.
    pub writes: Vec<RecordField>,
    pub patch: RecordPatch,
    pub by: PatchBy,
}

fn not_found(id: i64) -> RecordError {
    RecordError::RecordNotFound(format!("Record {id} does not exist: check the id."))
}

fn corrupt(id: i64, issue: &str) -> RecordError {
    RecordError::CorruptRecord(format!(
        "Record {id} does not parse at {issue}: repair the stored data."
    ))
}

struct RecordRow {
    id: i64,
    workspace: i64,
    version: i32,
    stage: Stage,
    waiting_on: WaitingOn,
    rank: f64,
    card: Option<Value>,
    parked: Option<String>,
    data: Value,
}

impl FromRow<'_, PgRow> for RecordRow {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            workspace: row.try_get("workspace_id")?,
            version: row.try_get("version")?,
            stage: word_of(row, "stage", Stage::from_word)?,
            waiting_on: word_of(row, "waiting_on", WaitingOn::from_word)?,
            rank: row.try_get("rank")?,
            card: row.try_get("card")?,
            parked: row.try_get("parked")?,
            data: row.try_get("data")?,
        })
    }
}

fn stored(row: RecordRow) -> Result<StoredRecord> {
    let id = row.id;
    let card = match row.card {
        None | Some(Value::Null) => None,
        Some(card) => Some(
            serde_json::from_value(card).map_err(|error| corrupt(id, &format!("card: {error}")))?,
        ),
    };
    let record = parse_record(&row.data).map_err(|issues| corrupt(id, &describe_issue(&issues)))?;
    Ok(StoredRecord {
        id,
        workspace: row.workspace,
        version: row.version,
        stage: row.stage,
        waiting_on: row.waiting_on,
        rank: row.rank,
        card,
        parked: row.parked,
        record,
    })
}

pub async fn read_record(db: impl PgExecutor<'_>, id: i64) -> Result<StoredRecord> {
    let row: Option<RecordRow> = sqlx::query_as(
        "SELECT id, workspace_id, version, stage, waiting_on, rank, card, parked, data FROM records WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    stored(row.ok_or_else(|| not_found(id))?)
}

/// The record of a ticket source, created empty at intake when it is new. Safe to call twice and at once:
/// the source has one record per Workspace.
pub async fn create_record(conn: &mut PgConnection, new: &NewRecord) -> Result<StoredRecord> {
    let source = &new.source;
    let created: Option<i64> = sqlx::query_scalar(
        "INSERT INTO records
           (workspace_id, product_id, source_forge, source_repo, source_number, stage, waiting_on, rank, version, data)
         VALUES ($1, $2, $3, $4, $5, 'intake', 'agents', 0, 1, $6)
         ON CONFLICT (workspace_id, source_forge, source_repo, source_number) DO NOTHING
         RETURNING id",
    )
    .bind(new.workspace)
    .bind(new.product)
    .bind(source.forge.as_str())
    .bind(&source.repo)
    .bind(source.number)
    .bind(empty_record(source.clone(), new.kind).to_value())
    .fetch_optional(&mut *conn)
    .await?;
    let id = match created {
        Some(id) => id,
        None => {
            sqlx::query_scalar(
                "SELECT id FROM records
                 WHERE workspace_id = $1 AND source_forge = $2 AND source_repo = $3 AND source_number = $4",
            )
            .bind(new.workspace)
            .bind(source.forge.as_str())
            .bind(&source.repo)
            .bind(source.number)
            .fetch_one(&mut *conn)
            .await?
        }
    };
    read_record(conn, id).await
}

/// Writes the patch when the record is still at `expected_version` and returns the new version. Of two
/// writers that read the same version exactly one wins; the other gets `VersionConflict`.
pub async fn patch_record(conn: &mut PgConnection, id: i64, input: PatchInput) -> Result<i32> {
    let PatchInput {
        expected_version,
        writes,
        patch,
        by,
    } = input;
    check_writes(&patch, &writes)?;
    let current = read_record(&mut *conn, id).await?;
    if current.version != expected_version {
        return Err(RecordError::VersionConflict(format!(
            "Record {id} is at version {}, not {expected_version}: read it again.",
            current.version
        ))
        .into());
    }
    let merged = patched(id, &current.record, patch, &by)?;
    let version: Option<i32> = sqlx::query_scalar(
        "UPDATE records SET data = $2, version = version + 1, updated_at = now()
         WHERE id = $1 AND version = $3
         RETURNING version",
    )
    .bind(id)
    .bind(merged.to_value())
    .bind(expected_version)
    .fetch_optional(conn)
    .await?;
    version.ok_or_else(|| {
        RecordError::VersionConflict(format!(
            "Record {id} changed since version {expected_version}: read it again."
        ))
        .into()
    })
}

fn touched(id: i64, found: Option<i64>) -> Result<()> {
    found.map(|_| ()).ok_or_else(|| not_found(id).into())
}

/// Where the Ticket stands and who it waits for. Like card, parked and rank it leaves the version alone:
/// the version guards the record document only.
pub async fn set_projection(
    db: impl PgExecutor<'_>,
    id: i64,
    stage: Stage,
    waiting_on: WaitingOn,
) -> Result<()> {
    let found = sqlx::query_scalar(
        "UPDATE records SET stage = $2, waiting_on = $3, updated_at = now() WHERE id = $1 RETURNING id",
    )
    .bind(id)
    .bind(stage.as_str())
    .bind(waiting_on.as_str())
    .fetch_optional(db)
    .await?;
    touched(id, found)
}

pub async fn set_card(db: impl PgExecutor<'_>, id: i64, card: Option<&StoredCard>) -> Result<()> {
    let found = sqlx::query_scalar(
        "UPDATE records SET card = $2, updated_at = now() WHERE id = $1 RETURNING id",
    )
    .bind(id)
    .bind(card.map(sqlx::types::Json))
    .fetch_optional(db)
    .await?;
    touched(id, found)
}

/// The reason why nothing runs on the Ticket, in words for the owner; `None` when it is not parked.
pub async fn set_parked(db: impl PgExecutor<'_>, id: i64, reason: Option<&str>) -> Result<()> {
    let found = sqlx::query_scalar(
        "UPDATE records SET parked = $2, updated_at = now() WHERE id = $1 RETURNING id",
    )
    .bind(id)
    .bind(reason)
    .fetch_optional(db)
    .await?;
    touched(id, found)
}

pub async fn set_rank(db: impl PgExecutor<'_>, id: i64, rank: f64) -> Result<()> {
    if !rank.is_finite() {
        return Err(RecordError::InvalidPatch(format!(
            "The rank of record {id} is not a number: send a finite number."
        ))
        .into());
    }
    let found = sqlx::query_scalar(
        "UPDATE records SET rank = $2, updated_at = now() WHERE id = $1 RETURNING id",
    )
    .bind(id)
    .bind(rank)
    .fetch_optional(db)
    .await?;
    touched(id, found)
}
