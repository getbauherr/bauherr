use std::sync::Arc;

use bauherr_core::events::{Actor, AppEvent, Target as Place, WriteKind};
use bauherr_forge::Forge;

use super::error::{assert_active, error_text};
use super::store::{ProductRow, WriteRow, load_product_row, load_write_row};
use super::{ForgeWriter, ProductTarget, Result, Target, WriteError};
use crate::forge_io::limits;
use crate::store::events::{NewEvent, append_event};

pub(super) const ISSUE: &str = "issue";
pub(super) const PR: &str = "pr";

/// One write to one mirrored item: the row it was checked against and the forge of its Connection.
pub(super) struct Session {
    pub row: WriteRow,
    pub forge: Arc<dyn Forge>,
}

impl ForgeWriter {
    /// The forge of a Connection, unless the Connection is on hold.
    async fn connect(&self, connection: i64) -> Result<Arc<dyn Forge>> {
        if let Some(hold) = limits::hold_of(&self.pool, connection, self.clock.now()).await? {
            return Err(WriteError::Held(hold));
        }
        Ok(self.forges.forge(connection).await?)
    }

    /// Puts the Connection on hold when the forge answered with a used-up rate limit or not at all.
    pub(super) async fn noted<T>(&self, connection: i64, answer: Result<T>) -> Result<T> {
        if let Err(WriteError::Forge(error)) = &answer {
            let mut conn = self.pool.acquire().await?;
            limits::hold_for_error(&mut conn, connection, error, self.clock.now()).await?;
        }
        answer
    }

    pub(super) async fn open(&self, target: Target, kind: &str) -> Result<Session> {
        let row = load_write_row(&self.pool, target).await?;
        assert_active(&row.product_state, &row.product_name)?;
        if row.kind != kind {
            return Err(WriteError::WrongItemKind(format!(
                "{}#{} is a {}: this write needs a {kind}.",
                row.repo, row.number, row.kind
            )));
        }
        let forge = self.connect(row.connection).await?;
        Ok(Session { row, forge })
    }

    pub(super) async fn open_product(
        &self,
        target: ProductTarget,
    ) -> Result<(ProductRow, Arc<dyn Forge>)> {
        let row = load_product_row(&self.pool, target).await?;
        assert_active(&row.product_state, &row.product_name)?;
        let forge = self.connect(row.connection).await?;
        Ok((row, forge))
    }

    async fn append(&self, record_id: i64, event: AppEvent) -> Result<()> {
        let new = NewEvent {
            event,
            actor: Actor::Factory,
            actor_id: None,
        };
        append_event(&self.pool, record_id, &new).await?;
        Ok(())
    }

    /// Runs `call` between `forge.write.started` and `forge.write.done`; a failure leaves
    /// `forge.write.failed` with its reason. The caller copies the result into the Mirror afterwards.
    pub(super) async fn perform<T>(
        &self,
        target: Target,
        kind: WriteKind,
        session: &Session,
        call: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let place = || Place {
            repo: session.row.repo.clone(),
            number: session.row.number,
        };
        let record = target.record_id;
        let started = AppEvent::ForgeWriteStarted {
            kind,
            target: place(),
        };
        self.append(record, started).await?;
        let answer = self.noted(session.row.connection, call.await).await;
        let event = match &answer {
            Ok(_) => AppEvent::ForgeWriteDone {
                kind,
                target: place(),
            },
            Err(error) => AppEvent::ForgeWriteFailed {
                kind,
                target: place(),
                reason: error_text(error),
            },
        };
        self.append(record, event).await?;
        answer
    }
}
