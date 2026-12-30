use bauherr_core::events::{Actor, AppEvent, CommentRole};
use bauherr_core::record::schema::SourceForge;
use bauherr_core::requests::{
    DraftState, RequestError, body_of, reference_of, request_source, sendable_type, title_of,
};
use sqlx::{PgConnection, PgPool};

use super::store::{DraftChange, files_of, load_draft_for_update, save_draft};
use super::{RequestsError, Result};
use crate::config::Keys;
use crate::db;
use crate::forge_io::writer::{ForgeWriter, NewIssue, ProductTarget};
use crate::secrets::public_file_url;
use crate::store::events::{NewEvent, append_event, read_events};
use crate::store::records::{NewRecord, create_record};

/// Who sends which draft.
#[derive(Debug, Clone, Copy)]
pub struct SendInput<'a> {
    pub conversation_id: i64,
    pub reporter: &'a str,
    pub role: CommentRole,
}

/// The issue and the Ticket a request became.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    pub issue_number: i64,
    pub record_id: i64,
}

/// The forge and repository of the Product's first ticket source.
pub async fn source_of(
    db: &mut PgConnection,
    workspace: i64,
    product: i64,
) -> Result<(SourceForge, String)> {
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT c.kind, s.repo FROM ticket_sources s JOIN connections c ON c.id = s.connection_id
         WHERE s.product_id = $1 AND s.workspace_id = $2 ORDER BY s.id LIMIT 1",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(db)
    .await?;
    let known =
        found.and_then(|(kind, repo)| SourceForge::from_word(&kind).map(|forge| (forge, repo)));
    known.ok_or_else(|| {
        RequestError::Invalid("This product has no repository yet: connect one first.".to_owned())
            .into()
    })
}

/// Files the issue of the request and creates its Ticket, once: a second call for the same draft returns the
/// first result. The draft is locked for the whole send; the forge dedupes the issue by its reference.
pub async fn send_request(
    pool: &PgPool,
    writer: &ForgeWriter,
    keys: &Keys,
    origin: &str,
    input: &SendInput<'_>,
) -> Result<Sent> {
    db::transaction(pool, async |conn: &mut PgConnection| {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('request'), hashtext($1::text))")
            .bind(input.conversation_id)
            .execute(&mut *conn)
            .await?;
        let draft = load_draft_for_update(conn, input.conversation_id)
            .await?
            .ok_or_else(|| RequestError::Invalid("This request does not exist.".to_owned()))?;
        if let (DraftState::Sent, Some(issue), Some(record)) =
            (draft.state.0, draft.issue_number, draft.record_id)
        {
            return Ok(Sent {
                issue_number: i64::from(issue),
                record_id: record,
            });
        }
        let kind = sendable_type(draft.state.0, &draft.data)?;
        let files = files_of(conn, draft.conversation_id).await?;
        let body = body_of(&draft.data, &files, input.role, |file| {
            public_file_url(origin, keys, draft.conversation_id, file.id)
        })?;
        let target = ProductTarget {
            workspace: draft.workspace_id,
            product: draft.product_id,
        };
        let issue = writer
            .open_issue(
                target,
                &NewIssue {
                    title: title_of(&draft.data),
                    body,
                    reference: reference_of(draft.conversation_id),
                },
            )
            .await?;
        let (forge, repo) = source_of(conn, draft.workspace_id, draft.product_id).await?;
        let stored = create_record(
            conn,
            &NewRecord {
                workspace: draft.workspace_id,
                product: draft.product_id,
                source: request_source(forge, &repo, issue.number, input.reporter, input.role),
                kind,
            },
        )
        .await?;
        if read_events(&mut *conn, stored.id).await?.is_empty() {
            let accepted = NewEvent {
                event: AppEvent::IntakeAccepted {},
                actor: Actor::Factory,
                actor_id: None,
            };
            append_event(&mut *conn, stored.id, &accepted).await?;
        }
        let change = DraftChange {
            state: Some(DraftState::Sent),
            issue_number: Some(issue.number),
            record_id: Some(stored.id),
            ..DraftChange::default()
        };
        save_draft(&mut *conn, draft.conversation_id, change).await?;
        Ok::<_, RequestsError>(Sent {
            issue_number: issue.number,
            record_id: stored.id,
        })
    })
    .await
}
