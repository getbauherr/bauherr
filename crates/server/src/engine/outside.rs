use async_trait::async_trait;
use bauherr_core::events::Stage;
use bauherr_core::lifecycle::auto_accept::History;
use bauherr_core::state::Checks;
use chrono::{DateTime, Utc};
use sqlx::PgConnection;

use super::{Check, Outside};
use crate::intake;
use crate::mirror::react::{ReactCheck, checks_state};
use crate::store::StoreError;
use crate::store::records::StoredRecord;
use crate::views::attachments::load_mockups;
use crate::views::time_load::done_tickets;

/// The `Outside` of a running server: intake paces the backlog Briefs, the Mirror judges the checks, the
/// views read the mockups and the send-back history.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wired;

fn count(items: usize) -> i64 {
    i64::try_from(items).unwrap_or(i64::MAX)
}

#[async_trait]
impl Outside for Wired {
    async fn start_refusal(
        &self,
        conn: &mut PgConnection,
        stored: &StoredRecord,
        stage: Stage,
    ) -> sqlx::Result<Option<String>> {
        intake::start_refusal(conn, stored, stage).await
    }

    async fn parked_near(&self, conn: &mut PgConnection, record_id: i64) -> sqlx::Result<Vec<i64>> {
        intake::parked_near(conn, record_id).await
    }

    fn checks_state(&self, checks: &[Check], required: &[String]) -> Checks {
        let checks: Vec<ReactCheck> = checks
            .iter()
            .map(|check| ReactCheck {
                name: check.name.clone(),
                status: check.status.clone(),
                conclusion: check.conclusion.clone(),
            })
            .collect();
        checks_state(&checks, required)
    }

    async fn mockup_screens(
        &self,
        conn: &mut PgConnection,
        record_id: i64,
    ) -> sqlx::Result<Vec<String>> {
        let mockups = load_mockups(conn, record_id).await?;
        Ok(mockups.into_iter().map(|mockup| mockup.screen).collect())
    }

    async fn send_back_history(
        &self,
        conn: &mut PgConnection,
        workspace: i64,
        product: i64,
        now: DateTime<Utc>,
        days: i64,
    ) -> sqlx::Result<History> {
        let tickets = done_tickets(conn, workspace, Some(product), now, days)
            .await
            .map_err(|error| match error {
                StoreError::Db(error) => error,
                other => sqlx::Error::Decode(Box::new(other)),
            })?;
        let sent_back = tickets.iter().filter(|ticket| ticket.time.sent_back > 0);
        Ok(History {
            done: count(tickets.len()),
            sent_back: count(sent_back.count()),
        })
    }
}
