use std::collections::BTreeMap;

use thiserror::Error;

use super::{Change, CheckId, Finding, Fix, Status};

/// A readiness request that cannot be answered, with the sentence the person sees.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ReadinessInvalid(pub String);

/// The Product settings a fix writes into.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingTarget {
    pub path_sets: BTreeMap<String, Vec<String>>,
    pub risk_areas: Vec<String>,
}

/// The Product fields a fix sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingData {
    RequiredChecks(String),
    RiskAreas {
        path_sets: BTreeMap<String, Vec<String>>,
        risk_areas: Vec<String>,
    },
}

pub fn check_id_of(value: &str) -> Result<CheckId, ReadinessInvalid> {
    CheckId::from_word(value)
        .ok_or_else(|| ReadinessInvalid("Unknown readiness check: reload the page.".to_owned()))
}

/// The new value of the setting a change proposes; an existing set of the same name stays as it is.
pub fn setting_data(change: &Change, product: &SettingTarget) -> SettingData {
    match change {
        Change::RequiredChecks { names } => SettingData::RequiredChecks(names.join(", ")),
        Change::RiskAreas { sets } => {
            let mut path_sets: BTreeMap<String, Vec<String>> = sets
                .iter()
                .map(|set| (set.name.clone(), set.paths.clone()))
                .collect();
            path_sets.extend(product.path_sets.clone());
            let mut risk_areas: Vec<String> = Vec::new();
            for name in product
                .risk_areas
                .iter()
                .chain(sets.iter().map(|set| &set.name))
            {
                if !risk_areas.contains(name) {
                    risk_areas.push(name.clone());
                }
            }
            SettingData::RiskAreas {
                path_sets,
                risk_areas,
            }
        }
    }
}

/// The change a finding proposes, or why there is none any more.
pub fn proposed_change(finding: Option<&Finding>) -> Result<&Change, ReadinessInvalid> {
    match finding {
        Some(Finding {
            status: Status::Gap,
            fix: Some(Fix::Setting { change, .. }),
            ..
        }) => Ok(change),
        _ => Err(ReadinessInvalid(
            "This gap is gone or has no proposal any more: reload the page.".to_owned(),
        )),
    }
}
