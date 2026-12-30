use bauherr_core::intake::{ItemKind, ItemState};
use serde::Serialize;
use ts_rs::TS;

use crate::mirror::search;

/// A mirrored issue or pull request that matches a search.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ItemHit {
    pub id: i64,
    pub repo: String,
    pub number: i64,
    #[ts(type = "\"issue\" | \"pr\"")]
    pub kind: ItemKind,
    pub title: String,
    #[ts(type = "\"open\" | \"closed\" | \"merged\"")]
    pub state: ItemState,
    pub url: String,
    pub rank: f64,
}

impl From<search::ItemHit> for ItemHit {
    fn from(hit: search::ItemHit) -> Self {
        Self {
            id: hit.id,
            repo: hit.repo,
            number: hit.number,
            kind: hit.kind,
            title: hit.title,
            state: hit.state,
            url: hit.url,
            rank: hit.rank,
        }
    }
}
