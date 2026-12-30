//! The ticket page: one record with its events, runs, proofs, pictures, pull requests and timing.

use bauherr_core::events::{AppEvent, Closed, EventType, Stage};
use bauherr_core::fold::fold;
use bauherr_core::intake::{IntakeFacts, ItemKind, StoredEvent as IntakeEvent, question_posted_at};
use bauherr_core::lifecycle::pairs::{Pair, pairs_of};
use bauherr_core::lifecycle::{can_archive, can_go_back};
use bauherr_core::record::guard::RecordError;
use bauherr_core::record::schema::TicketRecord;
use bauherr_core::refine::{RefinementView, refinement_of};
use bauherr_core::requests::{RequestComment, comments_of};
use bauherr_core::state::FoldOptions;
use bauherr_core::views::activity::{EventView, LoggedEvent, activity_of};
use bauherr_core::views::cost_view::{TicketCost, cost_of};
use bauherr_core::views::decision::{DecisionView, decision_of, unmet_accepted};
use bauherr_core::views::failures::{FailureView, failures_of};
use bauherr_core::views::positions::{Positions, RunRef, positions_of};
use bauherr_core::views::run_feed::{CommentRef, SteerView, steering_of};
use bauherr_core::views::stages::{Ended, TERMINAL_EVENTS, closed_as_of, ended_of};
use bauherr_core::views::status::{StatusInput, TicketStatus, WaitingOn, status_of};
use bauherr_core::views::time_split::TicketTime;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use super::attachments::{AttachmentView, load_mockups};
use super::item_hit::ItemHit;
use super::messages::CommentFileView;
use super::rows::{Adopted, ClosedAs, NoSession};
use super::sql::no_session_sql;
use super::ticket_parts::{
    OtherPull, ProofGroup, RunView, closed_by_adopted_pull, load_item, load_proofs, load_runs,
};
use super::ticket_pull::{
    DeployView, PullView, StagingView, deploy_of, pulls_of, staging_of, verify_since_of,
};
use super::time_load::load_tickets;
use crate::attachments::pairs::load_shots;
use crate::conversations::store::comment_files_of;
use crate::intake::load_intake_facts;
use crate::mirror::search::similar_items;
use crate::readiness::{NotStarted, NotStartedFilter, load_not_started, product_of_record};
use crate::requests::load_comment_files;
use crate::store::Result;
use crate::store::events::{StoredEvent, read_events};
use crate::store::records::{StoredCard, StoredRecord, WaitingOn as StoredWaitingOn, read_record};

/// How many similar issues the page lists.
pub const SIMILAR_LIMIT: i64 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TicketSource {
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub body: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Timing {
    pub time: TicketTime,
    pub cost: TicketCost,
}

/// A before and after pair of one screen with its mockup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenPair {
    #[serde(flatten)]
    pub pair: Pair,
    pub mockup: AttachmentView,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketView {
    pub record_id: i64,
    pub number: i64,
    pub title: String,
    pub status: TicketStatus,
    pub no_session: Option<NoSession>,
    pub closed_as: Option<ClosedAs>,
    pub ended: Option<Ended>,
    #[ts(type = "import(\"../../core/intake/facts\").IntakeFacts | null")]
    pub facts: Option<IntakeFacts>,
    pub version: i32,
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub parked: Option<String>,
    #[ts(type = "import(\"../../core/record/store\").StoredCard | null")]
    pub card: Option<StoredCard>,
    pub decision: Option<DecisionView>,
    pub accepted_unmet: Vec<String>,
    #[ts(type = "import(\"../../core/record/schema\").TicketRecord")]
    pub record: TicketRecord,
    pub source: Option<TicketSource>,
    pub from_readiness: Option<i64>,
    pub checks_not_started: Option<NotStarted>,
    pub events: Vec<EventView>,
    pub runs: Vec<RunView>,
    pub failures: Vec<FailureView>,
    pub proofs: Vec<ProofGroup>,
    pub mockups: Vec<AttachmentView>,
    #[ts(type = "import(\"../../core/refine/view\").RefinementView")]
    pub refinement: RefinementView,
    pub comment_files: Vec<CommentFileView>,
    #[ts(type = "Array<import(\"../../core/requests/comments\").RequestComment>")]
    pub comments: Vec<RequestComment>,
    pub steering: Vec<SteerView>,
    pub no_mockup: bool,
    #[ts(
        type = "Array<import(\"../../core/attachments/pairs\").Pair & { mockup: import(\"./AttachmentView\").AttachmentView }>"
    )]
    pub pairs: Vec<ScreenPair>,
    pub pull_request: Option<PullView>,
    pub verify_since: Option<String>,
    pub similar_items: Vec<ItemHit>,
    pub adopted: Option<Adopted>,
    pub other_pulls: Vec<OtherPull>,
    pub deploy: Option<DeployView>,
    pub staging: Option<StagingView>,
    pub deploy_unconfirmed: bool,
    pub positions: Option<Positions>,
    pub can_go_back: bool,
    pub can_archive: bool,
    pub archived: bool,
    pub restorable: bool,
    pub timing: Timing,
}

fn not_found(id: i64) -> RecordError {
    RecordError::RecordNotFound(format!("Record {id} does not exist: check the id."))
}

fn reason_of(event: &AppEvent) -> Option<&'static str> {
    match event {
        AppEvent::IntakeClosed { reason } | AppEvent::TicketClosed { reason, .. } => {
            Some(reason.as_str())
        }
        _ => None,
    }
}

/// How the ticket ended: nothing while somebody waits on it or it is parked.
fn end_of(stored: &StoredRecord, events: &[StoredEvent]) -> (Option<Ended>, Option<ClosedAs>) {
    if stored.waiting_on != StoredWaitingOn::Nobody || stored.parked.is_some() {
        return (None, None);
    }
    let last = events
        .iter()
        .rfind(|stored| TERMINAL_EVENTS.contains(&stored.event.kind()));
    let kind = last.map(|stored| stored.event.kind());
    let ended = ended_of(kind).unwrap_or(Ended::Closed);
    let closed_as = if ended == Ended::Closed {
        closed_as_of(kind, last.and_then(|stored| reason_of(&stored.event)))
    } else {
        None
    };
    (Some(ended), closed_as)
}

#[derive(FromRow)]
struct WaitingRun {
    role: String,
    since: DateTime<Utc>,
}

/// The oldest queued run that no connected session of its role would take.
async fn no_session_of(
    db: &mut PgConnection,
    record_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<NoSession>> {
    let row: Option<WaitingRun> = sqlx::query_as(concat!(
        "SELECT s.role, s.created_at AS since FROM stage_runs s \
         JOIN records r ON r.id = s.record_id JOIN products p ON p.id = r.product_id \
         WHERE s.record_id = $1 AND s.status = 'queued' AND ",
        no_session_sql!("$2"),
        " ORDER BY s.id LIMIT 1"
    ))
    .bind(record_id)
    .bind(now)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|row| {
        Some(NoSession {
            role: bauherr_core::lifecycle::Role::from_word(&row.role)?,
            since: bauherr_core::views::iso::iso(&row.since),
        })
    }))
}

fn status_for(
    stored: &StoredRecord,
    runs: &[RunView],
    events: &[IntakeEvent],
    ended: Option<Ended>,
    no_session: bool,
) -> TicketStatus {
    let live = runs.iter().find(|run| run.status.is_live());
    status_of(&StatusInput {
        stage: stored.stage,
        waiting_on: views_waiting(stored.waiting_on),
        card: stored.card.as_ref().map(|card| &card.shown),
        parked: stored.parked.as_deref(),
        has_run: live.is_some(),
        reviewer: live.is_some_and(|run| run.role == bauherr_core::lifecycle::Role::Reviewer),
        claimed: live
            .is_some_and(|run| run.status == bauherr_core::runs::schema::RunStatus::Claimed),
        no_session,
        question_drafted: question_posted_at(events).is_none(),
        ended,
    })
}

pub(crate) fn views_waiting(waiting: StoredWaitingOn) -> WaitingOn {
    WaitingOn::from_word(waiting.as_str()).unwrap_or(WaitingOn::Nobody)
}

async fn pairs_for(
    db: &mut PgConnection,
    record: &TicketRecord,
    record_id: i64,
    mockups: &[AttachmentView],
) -> sqlx::Result<Vec<ScreenPair>> {
    if !record.visible {
        return Ok(Vec::new());
    }
    let screens: Vec<String> = mockups.iter().map(|mockup| mockup.screen.clone()).collect();
    let shots = load_shots(db, record_id).await?;
    Ok(pairs_of(&screens, &shots)
        .into_iter()
        .filter_map(|pair| {
            let mockup = mockups.iter().find(|mockup| mockup.screen == pair.screen)?;
            Some(ScreenPair {
                mockup: mockup.clone(),
                pair,
            })
        })
        .collect())
}

/// The full page of a ticket of the Workspace, as of `now`. A record of another Workspace reads as missing.
pub async fn ticket(
    db: &mut PgConnection,
    workspace: i64,
    record_id: i64,
    now: DateTime<Utc>,
) -> Result<TicketView> {
    let stored = read_record(&mut *db, record_id).await?;
    if stored.workspace != workspace {
        return Err(not_found(record_id).into());
    }
    let source = &stored.record.source;
    let events = read_events(&mut *db, stored.id).await?;
    let issue = load_item(&mut *db, workspace, &source.repo, source.number).await?;
    let runs = load_runs(&mut *db, stored.id).await?;
    let (ended, closed_as) = end_of(&stored, &events);
    let waiting = no_session_of(db, stored.id, now).await?;
    let intake_events: Vec<IntakeEvent> = events
        .iter()
        .map(|stored| IntakeEvent {
            id: stored.id,
            created_at: stored.created_at,
            event: stored.event.clone(),
        })
        .collect();
    let status = status_for(&stored, &runs, &intake_events, ended, waiting.is_some());
    let app_events: Vec<&AppEvent> = events.iter().map(|stored| &stored.event).collect();
    let folded = fold(app_events.iter().copied(), FoldOptions::default());
    let pulls = pulls_of(db, &stored, &events).await?;
    let mockups = load_mockups(&mut *db, stored.id).await?;
    let comment_rows = if events
        .iter()
        .any(|stored| stored.event.kind() == EventType::RequestCommented)
    {
        load_comment_files(&mut *db, stored.id).await?
    } else {
        Vec::new()
    };
    let comments = comments_of(&intake_events, &comment_rows);
    let logged: Vec<LoggedEvent> = events
        .iter()
        .map(|stored| LoggedEvent {
            id: stored.id,
            event: stored.event.clone(),
            actor: stored.actor,
            created_at: stored.created_at,
        })
        .collect();
    let refs: Vec<CommentRef> = comments
        .iter()
        .map(|comment| CommentRef {
            id: comment.id,
            at: comment.at.clone(),
            author: comment.author.clone(),
            role: comment.role,
            text: comment.text.clone(),
        })
        .collect();
    let facts = if stored.stage == Stage::Intake {
        Some(load_intake_facts(&mut *db, &stored).await?)
    } else {
        None
    };
    let from_readiness = if stored.record.source.readiness.is_some() {
        product_of_record(&mut *db, stored.id).await?
    } else {
        None
    };
    let not_started = NotStartedFilter {
        workspace,
        now,
        product: None,
        record: Some(stored.id),
    };
    let checks_not_started = load_not_started(&mut *db, &not_started)
        .await?
        .into_iter()
        .next();
    let (staging, deploy_unconfirmed) =
        staging_of(db, &stored, &events, pulls.pull_request.as_ref()).await?;
    let run_refs: Vec<RunRef> = runs
        .iter()
        .map(|run| RunRef {
            id: run.id,
            stage: run.stage,
            status: run.status,
        })
        .collect();
    let kinds: Vec<EventType> = events.iter().map(|stored| stored.event.kind()).collect();
    let archived = folded.closed == Some(Closed::Archived);
    let restorable = archived
        || (folded.closed == Some(Closed::ClosedOnForge)
            && !closed_by_adopted_pull(&mut *db, &stored).await?);
    let timing = load_tickets(db, &[stored.id], now)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| not_found(record_id))?;
    let similar = match &issue {
        Some(issue) => similar_items(db, issue.id, SIMILAR_LIMIT, Some(ItemKind::Issue))
            .await?
            .into_iter()
            .map(ItemHit::from)
            .collect(),
        None => Vec::new(),
    };
    Ok(TicketView {
        record_id: stored.id,
        number: source.number,
        title: issue.as_ref().map_or_else(
            || format!("#{}", source.number),
            |issue| issue.title.clone(),
        ),
        status,
        no_session: waiting.filter(|_| status == TicketStatus::WaitingForSession),
        closed_as,
        ended,
        facts,
        version: stored.version,
        stage: if ended.is_some() {
            Stage::Done
        } else {
            stored.stage
        },
        waiting_on: views_waiting(stored.waiting_on),
        parked: stored.parked.clone(),
        decision: decision_of(
            stored.card.as_ref().map(|card| &card.shown),
            &stored.record,
            &folded,
        ),
        accepted_unmet: unmet_accepted(&stored.record, &folded),
        from_readiness,
        checks_not_started,
        source: issue.as_ref().map(|issue| TicketSource {
            repo: source.repo.clone(),
            number: source.number,
            title: issue.title.clone(),
            body: issue.body.clone(),
            url: issue.url.clone(),
        }),
        events: activity_of(&logged),
        failures: failures_of(
            &app_events
                .iter()
                .map(|event| (*event).clone())
                .collect::<Vec<_>>(),
            usize::try_from(folded.failed_runs).unwrap_or(0),
        ),
        proofs: load_proofs(&mut *db, stored.id).await?,
        refinement: refinement_of(&intake_events),
        comment_files: comment_files_of(&mut *db, stored.id)
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
        comments,
        steering: steering_of(&refs, &logged),
        no_mockup: stored.record.visible && mockups.is_empty(),
        pairs: pairs_for(db, &stored.record, stored.id, &mockups).await?,
        mockups,
        verify_since: verify_since_of(&events),
        similar_items: similar,
        adopted: pulls.adopted,
        other_pulls: pulls.other_pulls,
        deploy: deploy_of(&stored, &events, pulls.pull_request.as_ref()),
        pull_request: pulls.pull_request,
        staging,
        deploy_unconfirmed,
        positions: positions_of(
            stored.card.as_ref().map(|card| &card.shown),
            &stored.record,
            &run_refs,
            &kinds,
        ),
        can_go_back: can_go_back(&folded),
        can_archive: can_archive(&folded),
        archived,
        restorable,
        timing: Timing {
            cost: cost_of(&timing.runs),
            time: timing.time,
        },
        card: stored.card,
        record: stored.record,
        runs,
    })
}
