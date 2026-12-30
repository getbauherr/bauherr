//! The areas of the product that release notes name, and which words point at which.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Area {
    Memory,
    Tickets,
    Products,
    Releases,
    Requests,
    Settings,
    Factory,
}

pub const AREAS: [Area; 7] = [
    Area::Memory,
    Area::Tickets,
    Area::Products,
    Area::Releases,
    Area::Requests,
    Area::Settings,
    Area::Factory,
];

impl Area {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Memory => "Memory",
            Self::Tickets => "Tickets",
            Self::Products => "Products",
            Self::Releases => "Releases",
            Self::Requests => "Requests",
            Self::Settings => "Settings",
            Self::Factory => "Factory",
        }
    }

    pub const fn emoji(self) -> &'static str {
        match self {
            Self::Memory => "🔖",
            Self::Tickets => "🎫",
            Self::Products => "📦",
            Self::Releases => "🚀",
            Self::Requests => "💬",
            Self::Settings => "⚙️",
            Self::Factory => "🏭",
        }
    }

    const fn words(self) -> &'static [&'static str] {
        match self {
            Self::Memory => &["memory", "retro", "document", "skill"],
            Self::Tickets => &[
                "ticket", "plan", "result", "card", "picture", "mockup", "proof",
            ],
            Self::Products => &["product", "repository", "readiness", "connection"],
            Self::Releases => &["release", "version", "staging", "production"],
            Self::Requests => &["request", "comment", "conversation", "chat"],
            Self::Settings => &[
                "setting",
                "workspace",
                "account",
                "sign-in",
                "login",
                "model",
            ],
            Self::Factory => &[],
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        AREAS.into_iter().find(|area| area.name() == name)
    }
}

/// The area the first matching word of the texts points at, else Factory.
pub fn area_of(texts: &[&str]) -> Area {
    let haystack = texts.join(" ").to_lowercase();
    AREAS
        .into_iter()
        .find(|area| area.words().iter().any(|word| haystack.contains(word)))
        .unwrap_or(Area::Factory)
}
