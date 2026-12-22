//! Production alerts as Tickets: Grafana, Alertmanager or plain `{title, fingerprint}` bodies posted with a
//! Product's secret open one Ticket per alert, comment on it while it is open, and are capped at 20 new Tickets
//! an hour.

mod limit;
mod parse;
mod receive;
mod route;
mod store;
mod text;

pub use self::limit::{ALERTS_PER_MINUTE, AlertLimits};
pub use self::parse::{Alert, MAX_ALERTS, Severity, fingerprint_hash, parse_alerts, severity_of};
pub use self::receive::{ALERT_REPORTER, NEW_TICKETS_PER_HOUR, receive_alert};
pub use self::route::{
    AlertDeps, AlertReply, AlertResult, MAX_ALERT_BYTES, authorise, bearer_fits, handle_alert,
};
pub use self::store::{
    AlertState, AlertTarget, OpenAlert, alert_state, alert_target, create_alert_secret,
};

use crate::error::ApiError;
use crate::forge_io::writer::WriteError;
use crate::requests::RequestsError;
use crate::secrets::SecretError;
use crate::store::StoreError;

/// What one alert did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Opened,
    Commented,
    Ignored,
}

#[derive(Debug, thiserror::Error)]
pub enum AlertError {
    /// The forge refused a write: the sender gets 502 with the sentence.
    #[error(transparent)]
    Write(#[from] WriteError),
    #[error(transparent)]
    Source(#[from] RequestsError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<AlertError> for ApiError {
    fn from(error: AlertError) -> Self {
        Self::Internal(Box::new(error))
    }
}
