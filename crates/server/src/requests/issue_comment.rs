use bauherr_core::events::{Actor, AppEvent, Target as Place, WriteKind};
use bauherr_core::requests::{Link, issue_comment_body};
use sqlx::PgPool;

use super::Result;
use super::comments::{NewComment, post_comment};
use crate::clock::Clock;
use crate::config::Keys;
use crate::engine::mirror_item;
use crate::forge_io::writer::{ForgeWriter, Target};
use crate::secrets::{public_file_url, public_picture_url};
use crate::store::events::{NewEvent, append_event};
use crate::store::records::read_record;
use crate::views::request_story::{StoryKind, request_story};

/// What a comment needs to reach the forge. Without a `writer` a comment stays in Bauherr.
#[derive(Clone, Copy)]
pub struct CommentDeps<'a> {
    pub pool: &'a PgPool,
    pub writer: Option<&'a ForgeWriter>,
    pub clock: &'a dyn Clock,
    pub keys: &'a Keys,
    pub origin: &'a str,
}

async fn files_of_message(deps: &CommentDeps<'_>, message_id: i64) -> sqlx::Result<Vec<Link>> {
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT id, conversation_id, name FROM conversation_files WHERE message_id = $1 ORDER BY id",
    )
    .bind(message_id)
    .fetch_all(deps.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, conversation, name)| Link {
            name,
            url: public_file_url(deps.origin, deps.keys, conversation, id),
        })
        .collect())
}

/// The first picture of the latest plan or ready step of the request's story.
async fn picture_of(deps: &CommentDeps<'_>, comment: &NewComment) -> Result<Option<Link>> {
    let mut conn = deps.pool.acquire().await?;
    let story = request_story(
        &mut conn,
        comment.workspace,
        comment.record_id,
        deps.clock.now(),
    )
    .await?;
    let latest = story.and_then(|story| {
        story.events.into_iter().rev().find_map(|event| {
            let shown = matches!(event.kind, StoryKind::Plan | StoryKind::Ready);
            event.images.into_iter().next().filter(|_| shown)
        })
    });
    Ok(latest.map(|image| Link {
        name: image.caption,
        url: public_picture_url(deps.origin, deps.keys, comment.record_id, image.id),
    }))
}

/// Writes the comment to the issue, once per message. A failed write is recorded on the Ticket and the next
/// try reuses the message as its key.
pub async fn send_to_issue(
    deps: &CommentDeps<'_>,
    comment: &NewComment,
    message_id: i64,
) -> Result<()> {
    let Some(writer) = deps.writer else {
        return Ok(());
    };
    let stored = read_record(deps.pool, comment.record_id).await?;
    let source = &stored.record.source;
    let Some(item_id) = mirror_item(deps.pool, &stored, "issue", source.number).await? else {
        return Ok(());
    };
    let files = files_of_message(deps, message_id).await?;
    let picture = picture_of(deps, comment).await?;
    let body = issue_comment_body(comment.role, &comment.text, &files, picture.as_ref());
    let target = Target {
        record_id: comment.record_id,
        item_id,
    };
    if let Err(error) = writer
        .comment_on_ticket(target, &message_id.to_string(), &body)
        .await
    {
        let said = error.to_string();
        let said = said.trim();
        let failed = NewEvent {
            event: AppEvent::ForgeWriteFailed {
                kind: WriteKind::Comment,
                target: Place {
                    repo: source.repo.clone(),
                    number: source.number,
                },
                reason: format!(
                    "Comment message {message_id}: {}",
                    if said.is_empty() { "WriteError" } else { said }
                ),
            },
            actor: Actor::Factory,
            actor_id: None,
        };
        append_event(deps.pool, comment.record_id, &failed).await?;
    }
    Ok(())
}

/// Stores the comment, then writes it to the issue.
pub async fn comment_on_request(deps: &CommentDeps<'_>, comment: &NewComment) -> Result<()> {
    let posted = post_comment(deps.pool, comment).await?;
    send_to_issue(deps, comment, posted.message_id).await
}
