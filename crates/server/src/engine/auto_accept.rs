use bauherr_core::events::{Actor, AppEvent, AutoAccepted};
use bauherr_core::lifecycle::auto_accept::{
    AUTO_ACCEPT_ACTOR, AutoAcceptFacts, NEEDS_OWNER_LABEL, ResultGate, SEND_BACK_DAYS,
    auto_accepted_of, is_early_blocked, is_outsider, result_gate,
};
use bauherr_core::lifecycle::deploy::names_of;
use bauherr_core::lifecycle::pairs::{pair_problems, pairs_of};
use bauherr_core::record::schema::CriterionStatus;
use bauherr_core::state::State;
use sqlx::{FromRow, PgConnection};

use super::{Engine, Result, append};
use crate::attachments::pairs::load_shots;
use crate::relations::parts::unfinished_parts;
use crate::store::records::StoredRecord;

#[derive(FromRow)]
struct ProductRow {
    product_id: i64,
    auto_accept: bool,
    max_send_back: i32,
    required_checks: Option<String>,
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Engine {
    async fn needs_owner(&self, conn: &mut PgConnection, stored: &StoredRecord) -> Result<bool> {
        let source = &stored.record.source;
        let labelled: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM mirror_items
             WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'issue' AND labels ? $4",
        )
        .bind(stored.workspace)
        .bind(&source.repo)
        .bind(source.number)
        .bind(NEEDS_OWNER_LABEL)
        .fetch_optional(conn)
        .await?;
        Ok(labelled.is_some())
    }

    /// How many before and after pictures a visible change still lacks; a visible change without a mockup
    /// lacks one.
    async fn open_pictures(
        &self,
        conn: &mut PgConnection,
        stored: &StoredRecord,
        state: &State,
    ) -> Result<usize> {
        if !stored.record.visible {
            return Ok(0);
        }
        let screens = self.outside.mockup_screens(&mut *conn, stored.id).await?;
        if screens.is_empty() {
            return Ok(1);
        }
        let pairs = pairs_of(&screens, &load_shots(conn, stored.id).await?);
        let head_sha = state.patch.as_ref().map_or("", |patch| &patch.head_sha);
        Ok(pair_problems(&pairs, head_sha).len())
    }

    /// The facts of an acceptance without the owner, or `None` when the owner decides: the Product does not
    /// accept by itself, or a fact speaks against it.
    async fn auto_accept_for(
        &self,
        conn: &mut PgConnection,
        stored: &StoredRecord,
        state: &State,
    ) -> Result<Option<AutoAccepted>> {
        let row: Option<ProductRow> = sqlx::query_as(
            "SELECT p.id AS product_id, p.auto_accept, p.auto_accept_max_send_back AS max_send_back,
               p.required_checks
             FROM records r JOIN products p ON p.id = r.product_id WHERE r.id = $1",
        )
        .bind(stored.id)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(row) = row.filter(|row| row.auto_accept) else {
            return Ok(None);
        };
        let record = &stored.record;
        let met = |status: CriterionStatus| status == CriterionStatus::Met;
        let mut facts = AutoAcceptFacts {
            max_send_back: f64::from(row.max_send_back),
            door: record.risk.as_ref().map(|risk| risk.door),
            criteria_met: count(record.criteria.iter().filter(|c| met(c.status)).count()),
            criteria_total: count(record.criteria.len()),
            dropped: record.dropped.len(),
            overridden: state.overridden,
            checks: state.checks,
            required_checks: names_of(row.required_checks.as_deref()).len(),
            outsider: is_outsider(&record.source),
            open_pictures: self.open_pictures(&mut *conn, stored, state).await?,
            needs_owner: self.needs_owner(&mut *conn, stored).await?,
            history: None,
        };
        if is_early_blocked(&facts) {
            return Ok(None);
        }
        let history = self.outside.send_back_history(
            conn,
            stored.workspace,
            row.product_id,
            self.now(),
            SEND_BACK_DAYS,
        );
        facts.history = Some(history.await?);
        Ok(auto_accepted_of(&facts))
    }

    /// What happens to a Result that is ready. An acceptance without the owner is logged here.
    pub(super) async fn gate_result(
        &self,
        stored: &StoredRecord,
        state: &State,
    ) -> Result<ResultGate> {
        let mut conn = self.conn().await?;
        let open = unfinished_parts(&mut conn, stored.id).await?;
        if !open.is_empty() {
            return Ok(result_gate(&open, None));
        }
        let auto = self.auto_accept_for(&mut conn, stored, state).await?;
        if let Some(auto) = &auto {
            let accepted = AppEvent::ResultAccepted {
                auto: Some(auto.clone()),
            };
            let actor = Some(AUTO_ACCEPT_ACTOR);
            append(&mut *conn, stored.id, accepted, Actor::Factory, actor).await?;
        }
        Ok(result_gate(&open, auto.as_ref()))
    }
}
