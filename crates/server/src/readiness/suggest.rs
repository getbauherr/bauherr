use bauherr_core::readiness::RiskSuggestion;
use sqlx::types::Json;
use sqlx::{PgConnection, PgExecutor};

use crate::mirror::BoxError;

pub(super) const SUGGESTIONS_KEY: &str = "risk-suggestions:";
const MAX_SUGGESTIONS: usize = 8;
const AREAS: [&str; 7] = [
    "security",
    "permission",
    "payment",
    "billing",
    "migration",
    "infra",
    "deploy",
];

fn is_area(name: &str) -> bool {
    let lower = name.to_lowercase();
    AREAS.iter().any(|area| lower.starts_with(area))
        || lower
            .strip_prefix("auth")
            .is_some_and(|rest| !rest.starts_with("or"))
}

fn directories_of(paths: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for path in paths {
        let mut parts: Vec<&str> = path.split('/').collect();
        parts.pop();
        let tops = [
            parts.first().map(|first| (*first).to_owned()),
            parts.get(1).map(|second| format!("{}/{second}", parts[0])),
        ];
        for dir in tops.into_iter().flatten() {
            if !found.contains(&dir) {
                found.push(dir);
            }
        }
    }
    found.retain(|dir| !dir.chars().any(char::is_whitespace));
    found.sort();
    found
}

fn name_of(last: &str) -> String {
    let mut slug = String::new();
    for c in last.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

/// Risk areas the directories of a repository suggest: one set per area name, at most eight, by name.
pub fn suggest_risk_areas(paths: &[String]) -> Vec<RiskSuggestion> {
    let mut sets: Vec<RiskSuggestion> = Vec::new();
    for directory in directories_of(paths) {
        let last = directory.rsplit('/').next().unwrap_or(&directory);
        let name = name_of(last);
        if !is_area(last) || !name.starts_with(|c: char| c.is_ascii_lowercase()) {
            continue;
        }
        let glob = format!("{directory}/**");
        match sets.iter_mut().find(|set| set.name == name) {
            Some(set) => set.paths.push(glob),
            None => sets.push(RiskSuggestion {
                name,
                paths: vec![glob],
            }),
        }
    }
    sets.sort_by(|a, b| a.name.cmp(&b.name));
    sets.truncate(MAX_SUGGESTIONS);
    sets
}

/// Keeps the suggestions of a ticket source; `None` forgets them.
pub async fn save_suggestions(
    db: impl PgExecutor<'_>,
    source: i64,
    sets: Option<&[RiskSuggestion]>,
) -> sqlx::Result<()> {
    let key = format!("{SUGGESTIONS_KEY}{source}");
    match sets {
        None => {
            sqlx::query("DELETE FROM instance_state WHERE key = $1")
                .bind(key)
                .execute(db)
                .await?;
        }
        Some(sets) => {
            sqlx::query(
                "INSERT INTO instance_state (key, value) VALUES ($1, $2) \
                 ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
            )
            .bind(key)
            .bind(Json(sets))
            .execute(db)
            .await?;
        }
    }
    Ok(())
}

/// What `mirror::Neighbours::save_risk_suggestions` asks: suggests from the file paths of the repository,
/// `None` (no listing) forgets the suggestions.
pub async fn save_risk_suggestions(
    conn: &mut PgConnection,
    source: i64,
    paths: Option<&[String]>,
) -> Result<(), BoxError> {
    let sets = paths.map(suggest_risk_areas);
    save_suggestions(conn, source, sets.as_deref()).await?;
    Ok(())
}
