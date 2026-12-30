//! A run row as the rest of the code sees it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::events::Stage;
use crate::lifecycle::Role;
use crate::limits::read::words;

use super::steps::{CriteriaChecks, StoredStep};

words! {
    pub enum RunStatus {
        Queued = "queued",
        Claimed = "claimed",
        Submitted = "submitted",
        Failed = "failed",
        Released = "released",
        Expired = "expired",
    }
}

words! {
    pub enum Tier {
        Cheap = "cheap",
        Standard = "standard",
        Strong = "strong",
    }
}

words! {
    pub enum DocumentScope {
        Factory = "factory",
        Workspace = "workspace",
        Product = "product",
    }
}

pub const MAX_STEPS: usize = 50;
pub const MAX_CAPACITY: i64 = 4;
pub const DEFAULT_TIER: Tier = Tier::Standard;
/// How long a claim lasts without a heartbeat.
pub const LEASE_MS: i64 = 30 * 60_000;
pub const EXPIRY_REASON: &str = "no heartbeat for 30 minutes";

impl RunStatus {
    /// Queued and claimed runs are the live ones: a record has at most one.
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Queued | Self::Claimed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StoredMemory {
    pub scope: DocumentScope,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentsFile {
    pub given: bool,
    pub cut: bool,
}

/// The context parts selected once for a run and frozen in `stage_runs.context`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct StoredContext {
    pub similar: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory: Option<Vec<StoredMemory>>,
    pub agents_file: AgentsFile,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: i64,
    pub record_id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    pub fingerprint: String,
    /// 0 until the result was refused once, then 1.
    pub attempt: u8,
    pub leased_by: Option<String>,
    pub lease_expires_at: Option<String>,
    pub steps: Vec<StoredStep>,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub cost_usd: Option<f64>,
    pub context: Option<StoredContext>,
    pub model: Option<String>,
    pub criteria_checks: CriteriaChecks,
}
