//! The core query: one row per Ticket with its stage entry, run, card facts and counts.

use bauherr_core::events::{EventType, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::views::card_meta::StageMove;
use bauherr_core::views::stages::{Ended, ended_of};
use bauherr_core::views::status::WaitingOn;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::QueryAs;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor, Postgres, Row};
use ts_rs::TS;

use crate::store::records::StoredCard;
use crate::store::word_of;

pub use bauherr_core::events::Closed as ClosedAs;
pub use bauherr_core::views::stages::closed_as_of;

/// How far back ended Tickets are still listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum History {
    /// Live Tickets and those updated in the last seven days (not archived ones).
    #[default]
    Week,
    All,
}

/// What `rows_sql!` selects. The statement binds, in this order: Workspace, Product, now, history is all,
/// `ids`, `without`; `bind_filter` does that, a caller adds its own parameters from `$7`.
#[derive(Debug, Clone, PartialEq)]
pub struct RowFilter {
    pub workspace: i64,
    pub product: Option<i64>,
    pub now: DateTime<Utc>,
    pub history: History,
    /// Only these records; an empty list selects none.
    pub ids: Option<Vec<i64>>,
    pub without: Vec<i64>,
}

impl RowFilter {
    pub fn new(workspace: i64, now: DateTime<Utc>) -> Self {
        Self {
            workspace,
            product: None,
            now,
            history: History::Week,
            ids: None,
            without: Vec::new(),
        }
    }

    #[must_use]
    pub fn product(self, product: i64) -> Self {
        Self {
            product: Some(product),
            ..self
        }
    }

    #[must_use]
    pub fn with_ids(self, ids: Vec<i64>) -> Self {
        Self {
            ids: Some(ids),
            ..self
        }
    }
}

/// A queued run no session of its role is connected to take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct NoSession {
    pub role: Role,
    pub since: String,
}

/// The live run of a Ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveRun {
    pub role: Role,
    pub leased_by: Option<String>,
    pub step: Option<String>,
    pub plan_step: Option<i64>,
    pub silent_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Adopted {
    pub pr: i64,
    pub author: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Criteria {
    pub met: i64,
    pub total: i64,
}

/// A Ticket as the board, inbox, holds, stats and portal read it.
#[derive(Debug, Clone, PartialEq)]
pub struct TicketRow {
    pub record_id: i64,
    pub product_id: i64,
    pub product_name: String,
    pub repo: String,
    pub number: i64,
    /// `done` once the Ticket is not live.
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub rank: f64,
    pub card: Option<StoredCard>,
    pub parked: Option<String>,
    /// The mirrored issue title, else `#<number>`.
    pub title: String,
    pub entered_at: DateTime<Utc>,
    pub verify_rounds: i64,
    pub reporter_round: Option<i64>,
    /// True unless a question write finished after the last ask (the name is the TypeScript's, inverted).
    pub question_drafted: bool,
    pub ended: Option<Ended>,
    pub closed_as: Option<ClosedAs>,
    pub criteria: Criteria,
    pub adopted: Option<Adopted>,
    pub ended_at: Option<DateTime<Utc>>,
    /// The record type word: `bug`, `change`, ...
    pub kind: String,
    pub reporter: String,
    pub created_at: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
    pub plan_steps: i64,
    pub moves: Vec<StageMove>,
    pub run: Option<LiveRun>,
    pub no_session: Option<(Role, DateTime<Utc>)>,
}

impl TicketRow {
    /// Somebody waits on it or it is parked.
    pub fn is_live(&self) -> bool {
        self.ended.is_none()
    }

    pub fn no_session_view(&self) -> Option<NoSession> {
        self.no_session.map(|(role, since)| NoSession {
            role,
            since: bauherr_core::views::iso::iso(&since),
        })
    }
}

/// A stage-moving event as the API writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct MoveView {
    #[serde(rename = "type")]
    #[ts(rename = "type")]
    pub kind: EventType,
    pub at: String,
}

/// A `TicketRow` as the API writes it (api.md `TicketRow`): the Product nested, the type word as `type`,
/// instants as ISO strings.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketRowView {
    pub record_id: i64,
    pub product: ProductRef,
    pub repo: String,
    pub number: i64,
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub rank: f64,
    #[ts(type = "import(\"../../core/record/store\").StoredCard | null")]
    pub card: Option<StoredCard>,
    pub parked: Option<String>,
    pub title: String,
    pub entered_at: String,
    pub verify_rounds: i64,
    pub reporter_round: Option<i64>,
    pub question_drafted: bool,
    pub ended: Option<Ended>,
    pub closed_as: Option<ClosedAs>,
    pub criteria: Criteria,
    pub adopted: Option<Adopted>,
    pub ended_at: Option<String>,
    #[serde(rename = "type")]
    #[ts(rename = "type")]
    pub kind: String,
    pub reporter: String,
    pub created_at: String,
    pub changed_at: String,
    pub plan_steps: i64,
    pub moves: Vec<MoveView>,
    pub run: Option<LiveRun>,
    pub no_session: Option<NoSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProductRef {
    pub id: i64,
    pub name: String,
}

impl From<&TicketRow> for TicketRowView {
    fn from(row: &TicketRow) -> Self {
        let iso = bauherr_core::views::iso::iso;
        Self {
            record_id: row.record_id,
            product: ProductRef {
                id: row.product_id,
                name: row.product_name.clone(),
            },
            repo: row.repo.clone(),
            number: row.number,
            stage: row.stage,
            waiting_on: row.waiting_on,
            rank: row.rank,
            card: row.card.clone(),
            parked: row.parked.clone(),
            title: row.title.clone(),
            entered_at: iso(&row.entered_at),
            verify_rounds: row.verify_rounds,
            reporter_round: row.reporter_round,
            question_drafted: row.question_drafted,
            ended: row.ended,
            closed_as: row.closed_as,
            criteria: row.criteria,
            adopted: row.adopted.clone(),
            ended_at: row.ended_at.as_ref().map(iso),
            kind: row.kind.clone(),
            reporter: row.reporter.clone(),
            created_at: iso(&row.created_at),
            changed_at: iso(&row.changed_at),
            plan_steps: row.plan_steps,
            moves: row
                .moves
                .iter()
                .map(|entry| MoveView {
                    kind: entry.kind,
                    at: iso(&entry.at),
                })
                .collect(),
            run: row.run.clone(),
            no_session: row.no_session_view(),
        }
    }
}

#[derive(Deserialize)]
struct MoveJson {
    #[serde(rename = "type")]
    kind: String,
    at: DateTime<Utc>,
}

fn decode<T>(column: &'static str, error: impl std::fmt::Display) -> sqlx::Result<T> {
    Err(sqlx::Error::ColumnDecode {
        index: column.to_owned(),
        source: error.to_string().into(),
    })
}

impl FromRow<'_, PgRow> for TicketRow {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let waiting_on = word_of(row, "waiting_on", WaitingOn::from_word)?;
        let parked: Option<String> = row.try_get("parked")?;
        let live = waiting_on != WaitingOn::Nobody || parked.is_some();
        let stage = word_of(row, "stage", Stage::from_word)?;
        let terminal: Option<String> = row.try_get("terminal_type")?;
        let terminal = match terminal.as_deref() {
            None => None,
            Some(word) => match EventType::from_word(word) {
                Some(kind) => Some(kind),
                None => return decode("terminal_type", format!("unknown event {word:?}")),
            },
        };
        let ended = ended_of(terminal);
        let reason: Option<String> = row.try_get("terminal_reason")?;
        let number: i64 = row.try_get("source_number")?;
        let title: Option<String> = row.try_get("title")?;
        let role: Option<String> = row.try_get("role")?;
        let role = match role.as_deref() {
            None => None,
            Some(word) => match Role::from_word(word) {
                Some(role) => Some(role),
                None => return decode("role", format!("unknown role {word:?}")),
            },
        };
        let queued_at: Option<DateTime<Utc>> = row.try_get("run_queued_at")?;
        let no_session: bool = row.try_get("no_session")?;
        let adopted_pr: Option<i64> = row.try_get("adopted_pr")?;
        let adopted_by: Option<String> = row.try_get("adopted_by")?;
        let moves: Option<Json<Vec<MoveJson>>> = row.try_get("moves")?;
        let mut stage_moves = Vec::new();
        for entry in moves.map(|moves| moves.0).unwrap_or_default() {
            let Some(kind) = EventType::from_word(&entry.kind) else {
                return decode("moves", format!("unknown event {:?}", entry.kind));
            };
            stage_moves.push(StageMove { kind, at: entry.at });
        }
        let card: Option<Json<Option<StoredCard>>> = row.try_get("card")?;
        Ok(Self {
            record_id: row.try_get("id")?,
            product_id: row.try_get("product_id")?,
            product_name: row.try_get("product_name")?,
            repo: row.try_get("source_repo")?,
            number,
            stage: if live { stage } else { Stage::Done },
            waiting_on,
            rank: row.try_get("rank")?,
            card: card.and_then(|card| card.0),
            parked,
            title: title.unwrap_or_else(|| format!("#{number}")),
            entered_at: row.try_get("entered_at")?,
            verify_rounds: row.try_get("verify_rounds")?,
            reporter_round: row.try_get("reporter_round")?,
            question_drafted: row.try_get("question_drafted")?,
            ended: if live {
                None
            } else {
                Some(ended.unwrap_or(Ended::Closed))
            },
            closed_as: if !live && ended == Some(Ended::Closed) {
                closed_as_of(terminal, reason.as_deref())
            } else {
                None
            },
            criteria: Criteria {
                met: row.try_get("criteria_met")?,
                total: row.try_get("criteria_total")?,
            },
            adopted: adopted_pr.map(|pr| Adopted {
                pr,
                author: adopted_by.unwrap_or_default(),
            }),
            ended_at: row.try_get("terminal_at")?,
            kind: row.try_get("type")?,
            reporter: row.try_get("reporter")?,
            created_at: row.try_get("created_at")?,
            changed_at: row.try_get("changed_at")?,
            plan_steps: row.try_get("plan_steps")?,
            moves: stage_moves,
            run: role
                .map(|role| {
                    Ok::<_, sqlx::Error>(LiveRun {
                        role,
                        leased_by: row.try_get("leased_by")?,
                        step: row.try_get("step")?,
                        plan_step: row.try_get("plan_step")?,
                        silent_ms: row.try_get("silent_ms")?,
                    })
                })
                .transpose()?,
            no_session: match (role, queued_at, no_session) {
                (Some(role), Some(since), true) => Some((role, since)),
                _ => None,
            },
        })
    }
}

/// One row per record of `$1` (Workspace), `$2` (Product or null), as of `$3` (now); `$4` lists every ended
/// Ticket, `$5` limits to those ids (null: no limit), `$6` leaves some out.
macro_rules! rows_sql {
    () => {
        concat!(
            "SELECT r.id, r.product_id, p.name AS product_name, r.source_repo, r.source_number::bigint AS source_number, \
             r.stage, r.waiting_on, r.rank, r.card, r.parked, i.title, \
             date_trunc('milliseconds', ev.entered_at) AS entered_at, ev.verify_rounds, ev.reporter_round, \
             ev.question_drafted, ev.terminal_type, ev.terminal_at, s.role, s.leased_by, ev.moves, \
             s.created_at AS run_queued_at, ",
            $crate::views::sql::no_session_sql!("$3"),
            " AS no_session, \
             s.steps -> -1 ->> 'text' AS step, ",
            $crate::views::sql::plan_step_sql!(),
            " AS plan_step, ",
            $crate::views::sql::silent_sql!("$3"),
            " AS silent_ms, \
             jsonb_array_length(coalesce(r.data -> 'plan' -> 'steps', '[]'::jsonb))::bigint AS plan_steps, \
             ev.terminal_reason, \
             jsonb_array_length(coalesce(r.data -> 'criteria', '[]'::jsonb))::bigint AS criteria_total, \
             (SELECT count(*) FROM jsonb_array_elements(coalesce(r.data -> 'criteria', '[]'::jsonb)) c \
               WHERE c ->> 'status' = 'met') AS criteria_met, \
             (r.data -> 'source' -> 'adopted' ->> 'pr')::bigint AS adopted_pr, \
             r.data ->> 'type' AS type, r.data -> 'source' ->> 'reporter' AS reporter, r.created_at, \
             date_trunc('milliseconds', greatest(r.created_at, ev.changed_at)) AS changed_at, \
             (SELECT a.author FROM mirror_items a WHERE a.workspace_id = r.workspace_id \
               AND a.repo = r.source_repo AND a.kind = 'pr' \
               AND a.number = (r.data -> 'source' -> 'adopted' ->> 'pr')::integer) AS adopted_by \
             FROM records r \
             JOIN products p ON p.id = r.product_id \
             LEFT JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
               AND i.number = r.source_number \
             LEFT JOIN stage_runs s ON ",
            $crate::views::sql::live_run_sql!(),
            " LEFT JOIN LATERAL ( \
               SELECT coalesce(max(e.created_at) FILTER (WHERE m.stage = CASE WHEN ",
            $crate::views::sql::live_sql!(),
            " THEN r.stage ELSE 'done' END), r.created_at) AS entered_at, \
                 count(*) FILTER (WHERE e.type = 'verify.changes') AS verify_rounds, \
                 (max((e.data ->> 'round')::integer) FILTER (WHERE e.type = 'intake.asked'))::bigint \
                   AS reporter_round, \
                 NOT coalesce(max(e.id) FILTER (WHERE e.type = 'forge.write.done' AND e.data ->> 'kind' = 'question') \
                   > max(e.id) FILTER (WHERE e.type = 'intake.asked'), false) AS question_drafted, \
                 (array_agg(e.type ORDER BY e.id DESC) FILTER (WHERE e.type IN (",
            $crate::views::sql::terminal_list!(),
            ")))[1] AS terminal_type, \
                 (array_agg(e.data ->> 'reason' ORDER BY e.id DESC) FILTER (WHERE e.type IN (",
            $crate::views::sql::terminal_list!(),
            ")))[1] AS terminal_reason, \
                 max(e.created_at) FILTER (WHERE e.type IN (",
            $crate::views::sql::terminal_list!(),
            ")) AS terminal_at, \
                 max(e.created_at) AS changed_at, \
                 jsonb_agg(jsonb_build_object('type', e.type, 'at', e.created_at) ORDER BY e.id) \
                   FILTER (WHERE e.type IN (",
            $crate::views::sql::move_list!(),
            ")) AS moves \
               FROM events e LEFT JOIN ",
            $crate::views::sql::entry_table!(),
            " ON m.type = e.type WHERE e.record_id = r.id \
             ) ev ON true \
             WHERE ",
            $crate::views::sql::scope_sql!("$1", "$2"),
            " AND ($5::bigint[] IS NULL OR r.id = ANY($5)) AND NOT (r.id = ANY($6)) \
             AND (",
            $crate::views::sql::live_sql!(),
            " OR $4 OR (r.updated_at >= ",
            $crate::views::sql::ago_sql!("$3", "168 hours"),
            " AND ev.terminal_reason IS DISTINCT FROM 'archived'))"
        )
    };
}

/// Row order: `rank`, `entered_at`, `id`, over the columns of `rows_sql!`.
macro_rules! row_order {
    () => {
        "rank, entered_at, id"
    };
}

#[allow(unused_imports)]
pub(crate) use {row_order, rows_sql};

/// Binds the six parameters of `rows_sql!` onto `sql`; add the caller's own from `$7`.
pub fn bind_filter<'q, O>(
    sql: &'static str,
    filter: &RowFilter,
) -> QueryAs<'q, Postgres, O, PgArguments>
where
    O: for<'r> FromRow<'r, PgRow>,
{
    sqlx::query_as(sql)
        .bind(filter.workspace)
        .bind(filter.product)
        .bind(filter.now)
        .bind(filter.history == History::All)
        .bind(filter.ids.clone())
        .bind(filter.without.clone())
}

/// Every row of the filter in board order.
pub async fn load_rows(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
) -> sqlx::Result<Vec<TicketRow>> {
    bind_filter(
        concat!(
            "SELECT q.* FROM (",
            rows_sql!(),
            ") q ORDER BY ",
            row_order!()
        ),
        filter,
    )
    .fetch_all(db)
    .await
}
