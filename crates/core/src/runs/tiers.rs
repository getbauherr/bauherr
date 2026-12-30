//! Which model tier a role works on, as `pack/pack.yaml` says.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::lifecycle::Role;

use super::schema::{DEFAULT_TIER, Tier};

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct RoleTier {
    pub tier: Tier,
}

/// The part of `pack.yaml` that names tiers; every other key is ignored.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PackTiers {
    #[serde(default)]
    pub roles: BTreeMap<String, RoleTier>,
}

/// The tier of a role, or the default when the pack names none.
pub fn tier_in(pack: &PackTiers, role: Role) -> Tier {
    pack.roles
        .get(role.as_str())
        .map_or(DEFAULT_TIER, |entry| entry.tier)
}
