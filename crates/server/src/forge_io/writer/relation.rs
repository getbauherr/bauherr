use bauherr_core::events::WriteKind;
use bauherr_core::relations::{
    Edge, RELATION_TYPES, RelationRefused, RelationType, TicketIs, normalised, type_of,
};
use bauherr_forge::Forge;

use super::session::ISSUE;
use super::store::{ProductRow, forge_kind};
use super::{ForgeWriter, Result, Target, WriteError};
use crate::relations::forge_link::{Change, Link, sync_forge_link};
use crate::relations::relate::check_new_relation;
use crate::relations::store::{ItemFacts, delete_edge, insert_edge, item_facts};

struct Ends {
    relation: &'static RelationType,
    edge: Edge,
    from: ItemFacts,
    to: ItemFacts,
}

impl Ends {
    /// The link on the forge, with the issue that holds it first; `None` for a type kept in the factory only.
    fn link(&self) -> Option<(&ItemFacts, Link)> {
        let forge = self.relation.forge?;
        let (mine, other) = match forge.ticket_is {
            TicketIs::To => (&self.to, &self.from),
            TicketIs::From => (&self.from, &self.to),
        };
        let link = Link {
            field: forge.field,
            mine: mine.number,
            other: other.number,
        };
        Some((mine, link))
    }
}

impl ForgeWriter {
    async fn relation_ends(&self, input: Edge) -> Result<Ends> {
        let relation = type_of(&input.kind, &RELATION_TYPES)?;
        let edge = normalised(input, relation);
        let facts = item_facts(&self.pool, &[edge.from, edge.to]).await?;
        let (Some(from), Some(to)) = (facts.get(&edge.from), facts.get(&edge.to)) else {
            return Err(WriteError::TargetNotFound(format!(
                "Tickets {} and {} must both be mirrored.",
                edge.from, edge.to
            )));
        };
        Ok(Ends {
            relation,
            from: from.clone(),
            to: to.clone(),
            edge,
        })
    }

    async fn check_new(&self, ends: &Ends) -> Result<()> {
        let mut conn = self.pool.acquire().await?;
        check_new_relation(&mut conn, ends.from.workspace, ends.edge.clone()).await?;
        Ok(())
    }

    async fn save(&self, ends: &Ends, change: Change) -> Result<()> {
        match change {
            Change::Add => insert_edge(&self.pool, ends.from.workspace, &ends.edge).await?,
            Change::Remove => delete_edge(&self.pool, &ends.edge).await?,
        }
        Ok(())
    }

    async fn change_relation(&self, record_id: i64, input: Edge, change: Change) -> Result<()> {
        let ends = self.relation_ends(input).await?;
        if change == Change::Add {
            self.check_new(&ends).await?;
        }
        let Some((mine, link)) = ends.link() else {
            return self.save(&ends, change).await;
        };
        if ends.from.repo != ends.to.repo {
            return Err(RelationRefused(format!(
                "\"{}\" is kept on the forge, which links tickets of one repository only.",
                ends.relation.key
            ))
            .into());
        }
        let target = Target {
            record_id,
            item_id: mine.id,
        };
        let session = self.open(target, ISSUE).await?;
        let kind = match change {
            Change::Add => WriteKind::RelationAdd,
            Change::Remove => WriteKind::RelationRemove,
        };
        let call = sync_forge_link(
            session.forge.as_ref(),
            forge_kind(&session.row.connection_kind),
            &session.row.repo,
            ends.relation,
            link,
            change,
        );
        self.perform(target, kind, &session, call).await?;
        self.save(&ends, change).await
    }

    /// Relates two mirrored tickets. A type the forge keeps is written there first, as a write of
    /// `record_id`, then stored.
    pub async fn add_relation(&self, record_id: i64, edge: Edge) -> Result<()> {
        self.change_relation(record_id, edge, Change::Add).await
    }

    pub async fn remove_relation(&self, record_id: i64, edge: Edge) -> Result<()> {
        self.change_relation(record_id, edge, Change::Remove).await
    }

    /// Relates two issues the factory just filed: no record, so no event.
    pub(super) async fn link_series(
        &self,
        row: &ProductRow,
        forge: &dyn Forge,
        input: Edge,
    ) -> Result<()> {
        let ends = self.relation_ends(input).await?;
        self.check_new(&ends).await?;
        if let Some((_, link)) = ends.link() {
            let kind = forge_kind(&row.connection_kind);
            let linked =
                sync_forge_link(forge, kind, &row.repo, ends.relation, link, Change::Add).await;
            self.noted(row.connection, linked).await?;
        }
        self.save(&ends, Change::Add).await
    }
}
