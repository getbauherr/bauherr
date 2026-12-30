//! What the pack directory says about a run: the skill of its stage and the model tier of its role.

use std::path::Path;

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::runs::schema::{DEFAULT_TIER, Tier};
use bauherr_core::runs::tiers::{PackTiers, tier_in};
use bauherr_core::stages::module_key;
use tokio::fs::read_to_string;

async fn skill(pack_dir: &Path, name: &str) -> std::io::Result<String> {
    read_to_string(pack_dir.join("skills").join(format!("{name}.md"))).await
}

/// The skill of the module that takes the runs of `stage` and `role`, or `None` when no module does or the
/// pack has no file for it.
pub async fn skill_for(pack_dir: &Path, stage: Stage, role: Role) -> Option<String> {
    let key = module_key(stage, role)?;
    skill(pack_dir, key.as_str()).await.ok()
}

/// The model tier `pack.yaml` names for the role; the default when the file is missing or does not parse.
pub async fn tier_for(pack_dir: &Path, role: Role) -> Tier {
    let Ok(text) = read_to_string(pack_dir.join("pack.yaml")).await else {
        return DEFAULT_TIER;
    };
    serde_yaml_ng::from_str::<PackTiers>(&text).map_or(DEFAULT_TIER, |pack| tier_in(&pack, role))
}

pub async fn retro_skill(pack_dir: &Path) -> std::io::Result<String> {
    skill(pack_dir, "retro").await
}

pub async fn request_skill(pack_dir: &Path) -> std::io::Result<String> {
    skill(pack_dir, "request").await
}
