use bauherr_core::events::{Actor, AppEvent, Target, WriteKind};
use bauherr_core::record::schema::ProposedRelation;
use bauherr_core::relations::edge_of;
use sqlx::PgPool;

use super::store::items_by_number;
use crate::forge_io::writer::{ForgeWriter, WriteError};
use crate::store::Result;
use crate::store::events::{NewEvent, append_event};
use crate::store::records::read_record;

fn is_refusal(error: &WriteError) -> bool {
    matches!(
        error,
        WriteError::Relation(_)
            | WriteError::ProductObserving(_)
            | WriteError::TargetNotFound(_)
            | WriteError::WrongItemKind(_)
            | WriteError::Held(_)
    )
}

async fn record_refusal(
    pool: &PgPool,
    record_id: i64,
    target: Target,
    error: &WriteError,
) -> Result<()> {
    if !is_refusal(error) {
        return Ok(());
    }
    let event = AppEvent::ForgeWriteFailed {
        kind: WriteKind::RelationAdd,
        target,
        reason: error.to_string(),
    };
    let new = NewEvent {
        event,
        actor: Actor::Factory,
        actor_id: None,
    };
    append_event(pool, record_id, &new).await?;
    Ok(())
}

/// Writes the relations an approved Brief kept, to the forge and the store. A relation the rules, the
/// Product or a Connection on hold refuse leaves a `forge.write.failed` event on the record; the others are
/// still written.
pub async fn create_kept(
    writer: &ForgeWriter,
    pool: &PgPool,
    record_id: i64,
    relations: &[ProposedRelation],
) -> Result<()> {
    if relations.is_empty() {
        return Ok(());
    }
    let stored = read_record(pool, record_id).await?;
    let source = &stored.record.source;
    let numbers: Vec<i64> = std::iter::once(source.number)
        .chain(relations.iter().map(|relation| relation.ticket))
        .collect();
    let ids = items_by_number(pool, stored.workspace, &source.repo, &numbers).await?;
    for relation in relations {
        let written = match (ids.get(&source.number), ids.get(&relation.ticket)) {
            (Some(own), Some(other)) => {
                let edge = edge_of(relation.kind, *own, *other);
                writer.add_relation(record_id, edge).await
            }
            _ => Err(WriteError::TargetNotFound(format!(
                "#{} and #{} must both be mirrored: sync the repository first.",
                relation.ticket, source.number
            ))),
        };
        if let Err(error) = written {
            let target = Target {
                repo: source.repo.clone(),
                number: source.number,
            };
            record_refusal(pool, record_id, target, &error).await?;
        }
    }
    Ok(())
}
