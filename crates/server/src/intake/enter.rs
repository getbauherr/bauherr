use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::intake::{Action, adopted_source, pull_adopted};
use bauherr_core::record::schema::RecordType;
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool};

use super::adopt::{Adoptable, load_adoptions};
use super::candidates::{Classified, classified_all};
use super::{IntakeError, Result};
use crate::db::transaction;
use crate::engine::Engine;
use crate::mirror::{Engine as Reactions, react_to_items};
use crate::store::events::{NewEvent, append_event, read_events};
use crate::store::records::{NewRecord, create_record};

fn factory(event: AppEvent) -> NewEvent {
    NewEvent {
        event,
        actor: Actor::Factory,
        actor_id: None,
    }
}

async fn adopt(pool: &PgPool, adoptable: &Adoptable) -> Result<i64> {
    let candidate = &adoptable.candidate;
    let new = NewRecord {
        workspace: adoptable.workspace,
        product: adoptable.product,
        source: adopted_source(candidate),
        kind: RecordType::Change,
    };
    transaction(pool, async |conn: &mut PgConnection| {
        let stored = create_record(&mut *conn, &new).await?;
        if read_events(&mut *conn, stored.id).await?.is_empty() {
            append_event(&mut *conn, stored.id, &factory(pull_adopted(candidate))).await?;
        }
        Ok::<_, IntakeError>(stored.id)
    })
    .await
}

async fn enter(pool: &PgPool, classified: &Classified) -> Result<i64> {
    let candidate = &classified.candidate;
    let new = NewRecord {
        workspace: classified.workspace,
        product: candidate.product,
        source: candidate.source(),
        kind: RecordType::Change,
    };
    transaction(pool, async |conn: &mut PgConnection| {
        let stored = create_record(&mut *conn, &new).await?;
        if candidate.asked_by_factory() && read_events(&mut *conn, stored.id).await?.is_empty() {
            let accepted = factory(AppEvent::IntakeAccepted {});
            append_event(&mut *conn, stored.id, &accepted).await?;
        }
        Ok::<_, IntakeError>(stored.id)
    })
    .await
}

/// Creates a Ticket for every open issue intake lets in and for every pull request that takes over an issue,
/// then advances it. Only sources whose first import finished enter. Returns the Ticket ids.
pub async fn enter_issues(pool: &PgPool, engine: &Engine, now: DateTime<Utc>) -> Result<Vec<i64>> {
    let mut entered = Vec::new();
    let mut conn = pool.acquire().await?;
    let adoptions = load_adoptions(&mut conn, None, None).await?;
    drop(conn);
    for adoptable in adoptions.iter().filter(|adoptable| adoptable.imported) {
        let id = adopt(pool, adoptable).await?;
        engine.advance(id).await?;
        entered.push(id);
    }
    let mut conn = pool.acquire().await?;
    let classified = classified_all(&mut conn, now).await?;
    drop(conn);
    for classified in classified
        .iter()
        .filter(|classified| classified.is(Action::Enter) && classified.candidate.imported)
    {
        let id = enter(pool, classified).await?;
        engine.advance(id).await?;
        entered.push(id);
    }
    Ok(entered)
}

/// What follows a sync that stored `items`: enter new issues, then let the Tickets of the items react.
pub async fn after_stored(
    pool: &PgPool,
    engine: &Engine,
    reactions: &dyn Reactions,
    now: DateTime<Utc>,
    items: &[i64],
) -> Result<()> {
    enter_issues(pool, engine, now).await?;
    react_to_items(pool, reactions, now, items).await?;
    Ok(())
}
