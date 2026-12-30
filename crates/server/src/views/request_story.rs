//! The story of one request as its sender reads it: what was sent, the plan, the answer, comments and
//! the release.

use bauherr_core::events::{AppEvent, ApprovedBy, CommentRole};
use bauherr_core::intake::StoredEvent as CoreEvent;
use bauherr_core::lifecycle::pairs::{Pair, pairs_of};
use bauherr_core::record::guard::RecordError;
use bauherr_core::record::schema::{RecordType, TicketRecord};
use bauherr_core::requests::{RequestComment, comment_file_url, comments_of};
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_core::views::stages::Ended;
use bauherr_core::views::status::{StatusInput, TicketStatus, status_of};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use super::attachments::{AttachmentView, load_mockups, load_run_mockups};
use super::rows::{History, RowFilter, TicketRow, load_rows};
use super::story_loads::{load_forge_comments, load_product};

use crate::api::iso;
use crate::attachments::pairs::load_shots;
pub use crate::releases::LiveVersion;
use crate::releases::live_version_of;
use crate::requests::load_comment_files;
use crate::store::events::{StoredEvent, read_events};
use crate::store::records::read_record;
use crate::store::{Result, StoreError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StoryImage {
    pub id: i64,
    pub caption: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StoryFile {
    pub name: String,
    pub url: String,
    pub image: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StoryList {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum StoryKind {
    Sent,
    Plan,
    Approved,
    Comment,
    Ready,
    Live,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StoryEvent {
    pub id: String,
    pub kind: StoryKind,
    pub at: String,
    pub who: String,
    pub title: String,
    pub text: String,
    pub images: Vec<StoryImage>,
    pub files: Vec<StoryFile>,
    pub lists: Vec<StoryList>,
    pub seen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StoryAbout {
    #[serde(rename = "type")]
    #[ts(rename = "type")]
    pub kind: String,
    pub by: String,
    pub created: String,
    pub product: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StoryLinks {
    pub issue: Option<String>,
    pub staging: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RequestStory {
    pub record_id: i64,
    pub number: i64,
    pub title: String,
    pub status: TicketStatus,
    pub ended: Option<Ended>,
    pub live: Option<LiveVersion>,
    pub events: Vec<StoryEvent>,
    pub about: StoryAbout,
    pub links: StoryLinks,
}

fn event(id: String, kind: StoryKind, at: String, who: &str, title: &str) -> StoryEvent {
    StoryEvent {
        id,
        kind,
        at,
        who: who.to_owned(),
        title: title.to_owned(),
        text: String::new(),
        images: Vec::new(),
        files: Vec::new(),
        lists: Vec::new(),
        seen: None,
    }
}

fn author_of(record: &TicketRecord) -> String {
    let source = &record.source;
    match source.reporter_role {
        Some(CommentRole::Bauherr) => format!("{} (Bauherr)", source.reporter),
        Some(CommentRole::ProductOwner) => format!("{} (Product owner)", source.reporter),
        None => source.reporter.clone(),
    }
}

const fn type_word(kind: RecordType) -> &'static str {
    match kind {
        RecordType::Bug => "Problem",
        RecordType::Question => "Question",
        RecordType::Change => "Change",
        RecordType::Chore => "Upkeep",
    }
}

fn status_of_row(row: &TicketRow) -> TicketStatus {
    status_of(&StatusInput {
        stage: row.stage,
        waiting_on: row.waiting_on,
        card: row.card.as_ref().map(|stored| &stored.shown),
        parked: row.parked.as_deref(),
        has_run: row.run.is_some(),
        reviewer: row
            .run
            .as_ref()
            .is_some_and(|run| run.role == bauherr_core::lifecycle::Role::Reviewer),
        claimed: row.run.as_ref().is_some_and(|run| run.leased_by.is_some()),
        no_session: row.no_session.is_some(),
        question_drafted: row.question_drafted,
        ended: row.ended,
    })
}

fn close_title(event: &AppEvent) -> Option<&'static str> {
    match event {
        AppEvent::ResultAccepted { .. } => Some("Closed: accepted"),
        AppEvent::BriefDiscarded {} => Some("Closed: the plan was discarded"),
        AppEvent::TicketDoneElsewhere {} => Some("Closed: the work was already done"),
        AppEvent::TicketClosed { .. } => Some("Closed"),
        AppEvent::IntakeClosed { .. } => Some("Closed: not taken on"),
        _ => None,
    }
}

/// The screens with a mockup and the pictures taken of them; empty when the Ticket shows nothing.
async fn screen_pairs(
    db: &mut PgConnection,
    record: &TicketRecord,
    record_id: i64,
    mockups: &[AttachmentView],
) -> Result<Vec<Pair>> {
    if !record.visible {
        return Ok(Vec::new());
    }
    let screens: Vec<String> = mockups.iter().map(|mockup| mockup.screen.clone()).collect();
    let shots = load_shots(&mut *db, record_id).await?;
    Ok(pairs_of(&screens, &shots)
        .into_iter()
        .filter(|pair| mockups.iter().any(|mockup| mockup.screen == pair.screen))
        .collect())
}

fn ready_event(
    stored: &StoredEvent,
    latest: bool,
    pairs: &[Pair],
    record: &TicketRecord,
) -> StoryEvent {
    let ready = event(
        format!("event-{}", stored.id),
        StoryKind::Ready,
        iso(stored.created_at),
        "Factory",
        "Ready to try",
    );
    if !latest {
        return ready;
    }
    let mut images = Vec::new();
    for pair in pairs {
        for (label, shot) in [("Before", &pair.before), ("After", &pair.after)] {
            if let Some(shot) = shot {
                images.push(StoryImage {
                    id: shot.id,
                    caption: format!("{label}: {}, {} px", pair.screen, pair.width),
                });
            }
        }
    }
    let items = record
        .criteria
        .iter()
        .map(|criterion| {
            let mark = if criterion.status == bauherr_core::record::schema::CriterionStatus::Met {
                "✓"
            } else {
                "–"
            };
            format!("{mark} {}", criterion.text)
        })
        .collect();
    StoryEvent {
        images,
        lists: vec![StoryList {
            heading: "What was checked".to_owned(),
            items,
        }],
        ..ready
    }
}

async fn plan_event(
    db: &mut PgConnection,
    stored: &StoredEvent,
    run_id: &str,
    position: (usize, bool),
    record: &TicketRecord,
) -> Result<StoryEvent> {
    let (version, latest) = position;
    let pictures = match run_id.parse::<i64>() {
        Ok(run) => load_run_mockups(&mut *db, run).await?,
        Err(_) => Vec::new(),
    };
    let mut lists = Vec::new();
    if latest {
        lists.push(StoryList {
            heading: "What will be checked".to_owned(),
            items: record.criteria.iter().map(|c| c.text.clone()).collect(),
        });
        if !record.out_of_scope.is_empty() {
            lists.push(StoryList {
                heading: "Not part of it".to_owned(),
                items: record.out_of_scope.clone(),
            });
        }
    }
    Ok(StoryEvent {
        text: if latest {
            record.goal.clone()
        } else {
            String::new()
        },
        images: pictures
            .into_iter()
            .filter(|shot| !shot.html)
            .map(|shot| StoryImage {
                id: shot.id,
                caption: shot.caption,
            })
            .collect(),
        lists,
        ..event(
            format!("event-{}", stored.id),
            StoryKind::Plan,
            iso(stored.created_at),
            "Factory",
            if version == 1 {
                "The plan"
            } else {
                "Plan updated"
            },
        )
    })
}

async fn log_events(
    db: &mut PgConnection,
    stored: &[StoredEvent],
    pairs: &[Pair],
    record: &TicketRecord,
) -> Result<Vec<StoryEvent>> {
    let plans: Vec<&StoredEvent> = stored
        .iter()
        .filter(|e| matches!(e.event, AppEvent::BriefSubmitted { .. }))
        .collect();
    let readies: Vec<&StoredEvent> = stored
        .iter()
        .filter(|e| matches!(e.event, AppEvent::VerifyPassed { .. }))
        .collect();
    let mut story = Vec::new();
    for entry in stored {
        let id = || format!("event-{}", entry.id);
        match &entry.event {
            AppEvent::BriefSubmitted { run_id } => {
                let version = plans
                    .iter()
                    .position(|p| p.id == entry.id)
                    .map_or(1, |at| at + 1);
                let latest = plans.last().is_some_and(|p| p.id == entry.id);
                story.push(plan_event(&mut *db, entry, run_id, (version, latest), record).await?);
            }
            AppEvent::BriefApproved { by } => {
                let who = if *by == ApprovedBy::Owner {
                    "Bauherr"
                } else {
                    "Factory"
                };
                story.push(event(
                    id(),
                    StoryKind::Approved,
                    iso(entry.created_at),
                    who,
                    "Plan approved",
                ));
            }
            AppEvent::VerifyPassed { .. } => {
                let latest = readies.last().is_some_and(|r| r.id == entry.id);
                story.push(ready_event(entry, latest, pairs, record));
            }
            other => {
                if let Some(title) = close_title(other) {
                    story.push(event(
                        id(),
                        StoryKind::Closed,
                        iso(entry.created_at),
                        "Factory",
                        title,
                    ));
                }
            }
        }
    }
    Ok(story)
}

fn request_comment_event(comment: &RequestComment, stored: &[StoredEvent]) -> StoryEvent {
    let seen = stored.iter().find(|entry| {
        matches!(&entry.event, AppEvent::RunCommentsDelivered { through, .. } if *through >= comment.id)
    });
    StoryEvent {
        seen: seen.map(|entry| iso(entry.created_at)),
        text: comment.text.clone(),
        files: comment
            .files
            .iter()
            .map(|file| StoryFile {
                name: file.name.clone(),
                url: comment_file_url(file),
                image: file.content_type.starts_with("image/"),
            })
            .collect(),
        ..event(
            format!("request-comment-{}", comment.id),
            StoryKind::Comment,
            comment.at.clone(),
            &comment.author,
            "Comment",
        )
    }
}

fn instant(at: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(at).map_or(DateTime::UNIX_EPOCH, |at| at.with_timezone(&Utc))
}

/// The story of a request of the Workspace, `None` when the record is not there or in another Workspace.
pub async fn request_story(
    db: &mut PgConnection,
    workspace: i64,
    record_id: i64,
    now: DateTime<Utc>,
) -> Result<Option<RequestStory>> {
    let stored_record = match read_record(&mut *db, record_id).await {
        Ok(stored) => stored,
        Err(StoreError::Record(RecordError::RecordNotFound(_))) => return Ok(None),
        Err(error) => return Err(error),
    };
    if stored_record.workspace != workspace {
        return Ok(None);
    }
    let mut filter = RowFilter::new(workspace, now).with_ids(vec![record_id]);
    filter.history = History::All;
    let Some(row) = load_rows(&mut *db, &filter).await?.into_iter().next() else {
        return Ok(None);
    };
    let record = &stored_record.record;
    let stored = read_events(&mut *db, record_id).await?;
    let (product, staging) = load_product(&mut *db, record_id).await?;
    let first = stored.first().map_or(now, |entry| entry.created_at);
    let mockups = load_mockups(&mut *db, record_id).await?;
    let pairs = screen_pairs(&mut *db, record, record_id, &mockups).await?;
    let by = author_of(record);
    let mut sent = event(
        "sent".to_owned(),
        StoryKind::Sent,
        iso(first),
        &by,
        "Request sent",
    );
    sent.text.clone_from(&row.title);
    let core_events: Vec<CoreEvent> = stored
        .iter()
        .map(|entry| CoreEvent {
            id: entry.id,
            created_at: entry.created_at,
            event: entry.event.clone(),
        })
        .collect();
    let files = load_comment_files(&mut *db, record_id).await?;
    let mut events = vec![sent];
    events.extend(log_events(&mut *db, &stored, &pairs, record).await?);
    for comment in load_forge_comments(&mut *db, workspace, &record.source.repo, row.number).await?
    {
        let body = comment.body.unwrap_or_default();
        if bauherr_core::limits::js_trim(&body).starts_with(DISCLOSURE) {
            continue;
        }
        let at = iso(comment.at);
        let author = comment.author.clone();
        events.push(StoryEvent {
            text: body,
            ..event(
                format!("comment-{at}-{}", author.as_deref().unwrap_or("null")),
                StoryKind::Comment,
                at,
                author.as_deref().unwrap_or_default(),
                "Comment",
            )
        });
    }
    events.extend(
        comments_of(&core_events, &files)
            .iter()
            .map(|comment| request_comment_event(comment, &stored)),
    );
    let live = live_version_of(&mut *db, workspace, record_id).await?;
    if let Some(live) = &live {
        events.push(StoryEvent {
            files: live
                .notes
                .iter()
                .map(|notes| StoryFile {
                    name: format!("Notes of {}", live.version),
                    url: notes.clone(),
                    image: false,
                })
                .collect(),
            ..event(
                format!("live-{}", live.version),
                StoryKind::Live,
                live.at.clone(),
                "Factory",
                &format!("Live in {}", live.version),
            )
        });
    }
    events.sort_by_key(|entry| instant(&entry.at));
    Ok(Some(RequestStory {
        record_id,
        number: row.number,
        title: row.title.clone(),
        status: status_of_row(&row),
        ended: row.ended,
        live,
        events,
        about: StoryAbout {
            kind: type_word(record.kind).to_owned(),
            by,
            created: iso(first),
            product,
        },
        links: StoryLinks {
            issue: item_url(&mut *db, workspace, &record.source.repo, row.number).await?,
            staging,
        },
    }))
}

async fn item_url(
    db: &mut PgConnection,
    workspace: i64,
    repo: &str,
    number: i64,
) -> Result<Option<String>> {
    let found: Option<Option<String>> = sqlx::query_scalar(
        "SELECT url FROM mirror_items WHERE workspace_id = $1 AND repo = $2 AND number = $3",
    )
    .bind(workspace)
    .bind(repo)
    .bind(number)
    .fetch_optional(db)
    .await?;
    Ok(found.map(Option::unwrap_or_default))
}
