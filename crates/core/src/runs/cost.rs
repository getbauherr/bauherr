//! Which gateway requests belong to which run, and what costs nothing a run can be charged for.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use fancy_regex::Regex;

use super::pattern;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunLink {
    /// A run an MCP session worked on, matched by the session and the time.
    Session(String),
    /// A Runner run, matched by the run id the proxy sent.
    Run,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostRun {
    pub id: i64,
    pub link: RunLink,
    pub claimed_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayRequest {
    pub at: DateTime<Utc>,
    pub cost: Option<f64>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub session: Option<String>,
    pub run: Option<String>,
    pub model: Option<String>,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelMeasure {
    pub model: String,
    pub connection: Option<String>,
    pub requests: f64,
    pub failed: f64,
    pub cost_usd: Option<f64>,
    pub input_tokens: f64,
    pub output_tokens: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub cost_usd: Option<f64>,
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub models: Vec<ModelMeasure>,
}

static WORKSPACE_MODEL: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"^ws-[^/]+/([^/]+)/(.+)$"));
static SUBSCRIPTION_MODEL: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^sub/(.+)$"));

fn captured(regex: &LazyLock<Option<Regex>>, name: &str) -> Option<Vec<String>> {
    let captures = regex.as_ref()?.captures(name).ok().flatten()?;
    Some(
        captures
            .iter()
            .skip(1)
            .map(|group| group.map_or_else(String::new, |found| found.as_str().to_owned()))
            .collect(),
    )
}

/// The model and the connection a gateway model name stands for: `ws-<ws>/<connection>/<model>`, `sub/<model>`, or the name.
pub fn split_model(name: Option<&str>) -> (String, Option<String>) {
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return ("unknown".to_owned(), None);
    };
    if let Some(parts) = captured(&WORKSPACE_MODEL, name)
        && let [connection, model] = parts.as_slice()
        && !connection.is_empty()
        && !model.is_empty()
    {
        return (model.clone(), Some(connection.clone()));
    }
    let model = captured(&SUBSCRIPTION_MODEL, name)
        .and_then(|parts| parts.into_iter().next())
        .unwrap_or_else(|| name.to_owned());
    (model, None)
}

fn holds(run: &CostRun, session: &str, at: DateTime<Utc>) -> bool {
    matches!(&run.link, RunLink::Session(held) if held == session)
        && run.claimed_at <= at
        && at < run.ended_at
}

fn holders<'a>(runs: &'a [CostRun], request: &GatewayRequest) -> Vec<&'a CostRun> {
    if let Some(named) = &request.run {
        return runs
            .iter()
            .filter(|run| run.link == RunLink::Run && run.id.to_string() == *named)
            .collect();
    }
    match &request.session {
        Some(session) => runs
            .iter()
            .filter(|run| holds(run, session, request.at))
            .collect(),
        None => Vec::new(),
    }
}

fn add_request(row: &mut ModelMeasure, request: &GatewayRequest, share: f64) {
    let unpriced = request.cost.is_none() && !request.failed;
    row.requests += share;
    if request.failed {
        row.failed += share;
    }
    row.cost_usd = if unpriced {
        None
    } else {
        row.cost_usd
            .map(|so_far| so_far + request.cost.unwrap_or(0.0) * share)
    };
    #[allow(clippy::cast_precision_loss)]
    {
        row.input_tokens += request.input_tokens as f64 * share;
        row.output_tokens += request.output_tokens as f64 * share;
    }
}

fn measured_of(models: Vec<ModelMeasure>) -> Measured {
    let cost_usd = if models.iter().any(|row| row.cost_usd.is_none()) {
        None
    } else {
        Some(crate::views::fsum(
            models.iter().map(|row| row.cost_usd.unwrap_or(0.0)),
        ))
    };
    Measured {
        cost_usd,
        input_tokens: models.iter().map(|row| row.input_tokens).sum(),
        output_tokens: models.iter().map(|row| row.output_tokens).sum(),
        models,
    }
}

/// What each run cost: a request is split evenly over the runs holding it. A run without requests has no entry.
pub fn attribute(runs: &[CostRun], requests: &[GatewayRequest]) -> BTreeMap<i64, Measured> {
    let mut per_run: BTreeMap<i64, Vec<(String, ModelMeasure)>> = BTreeMap::new();
    for request in requests {
        let held = holders(runs, request);
        let (model, connection) = split_model(request.model.as_deref());
        let key = format!("{}/{model}", connection.as_deref().unwrap_or(""));
        #[allow(clippy::cast_precision_loss)]
        let share = 1.0 / held.len() as f64;
        for run in held {
            let models = per_run.entry(run.id).or_default();
            let at = models
                .iter()
                .position(|(known, _)| *known == key)
                .unwrap_or_else(|| {
                    models.push((
                        key.clone(),
                        ModelMeasure {
                            model: model.clone(),
                            connection: connection.clone(),
                            requests: 0.0,
                            failed: 0.0,
                            cost_usd: Some(0.0),
                            input_tokens: 0.0,
                            output_tokens: 0.0,
                        },
                    ));
                    models.len() - 1
                });
            add_request(&mut models[at].1, request, share);
        }
    }
    per_run
        .into_iter()
        .map(|(id, models)| {
            (
                id,
                measured_of(models.into_iter().map(|(_, row)| row).collect()),
            )
        })
        .collect()
}

/// Priced cost per day that no run holds: session requests outside every run of the session.
pub fn outside_runs(runs: &[CostRun], requests: &[GatewayRequest]) -> BTreeMap<String, f64> {
    let mut days: BTreeMap<String, f64> = BTreeMap::new();
    for request in requests {
        let Some(cost) = request.cost else { continue };
        if request.run.is_some() || request.session.is_none() || !holders(runs, request).is_empty()
        {
            continue;
        }
        let day = request.at.format("%Y-%m-%d").to_string();
        *days.entry(day).or_insert(0.0) += cost;
    }
    days
}
