use std::collections::BTreeMap;
use ts_rs::TS;

use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const MAX_RATE: f64 = 10_000.0;
const SERVICE_TIERS: [&str; 4] = ["standard", "flex", "priority", "reserved"];
const FIRST_PARTY: [&str; 6] = [
    "anthropic",
    "openai",
    "gcp.gemini",
    "mistral",
    "xai",
    "deepseek",
];
pub const MIN_MODELS: usize = 300;
pub const MIN_KEPT: f64 = 0.7;
pub const MAX_FACTOR: f64 = 10.0;

/// Prices per million tokens as the gateway's catalog file writes them: decimal strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rates {
    pub input: String,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_details: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceTier {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_over: Option<serde_json::Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    pub rates: Rates,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub rates: Rates,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<PriceTier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub generated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    pub models: BTreeMap<String, Model>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub metadata: Metadata,
    pub providers: BTreeMap<String, Provider>,
}

/// A model of the catalog for the settings dropdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedModel {
    pub provider: String,
    pub id: String,
    pub name: String,
    pub deprecated: bool,
}

/// A price that moved for a model in use: `[before, after]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PriceChange {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub input: Option<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub catalog: Catalog,
    pub list: Vec<ListedModel>,
}

fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && text.chars().count() <= 120
        && chars.all(|c| c.is_ascii_alphanumeric() || "._:/@+-".contains(c))
}

fn rate(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let (whole, fraction) = text
        .split_once('.')
        .map_or((text, None), |(w, f)| (w, Some(f)));
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (digits(whole)
        && fraction.is_none_or(digits)
        && text.parse::<f64>().is_ok_and(|n| n <= MAX_RATE))
    .then(|| text.to_owned())
}

fn rates_of(value: Option<&Value>) -> Option<Rates> {
    let object = value?.as_object()?;
    let details = object
        .get("cacheWriteDetails")
        .and_then(Value::as_object)
        .map(|details| {
            details
                .iter()
                .filter(|(key, _)| *key == "1h" || *key == "12h")
                .filter_map(|(key, value)| Some((key.clone(), rate(Some(value))?)))
                .collect::<BTreeMap<_, _>>()
        })
        .filter(|details| !details.is_empty());
    Some(Rates {
        input: rate(object.get("input"))?,
        output: rate(object.get("output"))?,
        cache_read: rate(object.get("cacheRead")),
        cache_write: rate(object.get("cacheWrite")),
        cache_write_details: details,
    })
}

fn convert_tier(value: &Value) -> Option<PriceTier> {
    let object = value.as_object()?;
    let rates = rates_of(object.get("rates"))?;
    let context_over = object.get("contextOver").and_then(|v| match v {
        Value::Number(number) => Some(number.clone()),
        _ => None,
    });
    let service_tier = object
        .get("serviceTier")
        .and_then(Value::as_str)
        .filter(|tier| SERVICE_TIERS.contains(tier))
        .map(str::to_owned);
    let allowed = if object.contains_key("serviceTier") {
        service_tier.is_some()
    } else {
        context_over.is_some()
    };
    allowed.then_some(PriceTier {
        context_over,
        service_tier,
        rates,
    })
}

fn convert_provider(
    provider: &str,
    models: &Map<String, Value>,
) -> (BTreeMap<String, Model>, Vec<ListedModel>) {
    let mut converted = BTreeMap::new();
    let mut list = Vec::new();
    for (id, value) in models {
        let Some(object) = value.as_object().filter(|_| is_name(id)) else {
            continue;
        };
        let Some(rates) = rates_of(object.get("rates")) else {
            continue;
        };
        let tiers = object
            .get("tiers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(convert_tier)
            .collect();
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| id.clone(), |name| name.chars().take(120).collect());
        list.push(ListedModel {
            provider: provider.to_owned(),
            id: id.clone(),
            name: name.clone(),
            deprecated: object.get("status").and_then(Value::as_str) == Some("deprecated"),
        });
        converted.insert(
            id.clone(),
            Model {
                name: Some(name),
                rates,
                tiers,
            },
        );
    }
    (converted, list)
}

fn is_date(text: &str) -> bool {
    DateTime::parse_from_rfc3339(text).is_ok()
        || NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok()
        || NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").is_ok()
}

/// Keeps what the pinned gateway understands of a downloaded catalog and drops the rest.
pub fn convert_catalog(raw: &Value) -> Result<Converted, String> {
    let providers = raw
        .get("providers")
        .and_then(Value::as_object)
        .ok_or_else(|| "not a model catalog: \"providers\" is missing".to_owned())?;
    let generated_at = raw
        .get("metadata")
        .and_then(|metadata| metadata.get("generatedAt"))
        .and_then(Value::as_str)
        .filter(|text| is_date(text))
        .ok_or_else(|| "not a model catalog: \"metadata.generatedAt\" is missing".to_owned())?;
    let mut catalog = BTreeMap::new();
    let mut list = Vec::new();
    for (name, value) in providers {
        let Some(models) = value
            .get("models")
            .and_then(Value::as_object)
            .filter(|_| is_name(name))
        else {
            continue;
        };
        let (converted, listed) = convert_provider(name, models);
        list.extend(listed);
        if !converted.is_empty() {
            catalog.insert(name.clone(), Provider { models: converted });
        }
    }
    Ok(Converted {
        catalog: Catalog {
            metadata: Metadata {
                generated_at: generated_at.to_owned(),
            },
            providers: catalog,
        },
        list,
    })
}

fn count(catalog: &Catalog) -> usize {
    catalog.providers.values().map(|p| p.models.len()).sum()
}

fn jumped(before: f64, after: f64) -> bool {
    before > 0.0 && after > 0.0 && (after / before > MAX_FACTOR || before / after > MAX_FACTOR)
}

fn number(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

fn moved_prices(prev: &Catalog, next: &Catalog) -> Vec<String> {
    let mut moved = Vec::new();
    for (provider, p) in &prev.providers {
        for (id, model) in &p.models {
            let Some(now) = next.providers.get(provider).and_then(|n| n.models.get(id)) else {
                continue;
            };
            for (before, after) in [
                (&model.rates.input, &now.rates.input),
                (&model.rates.output, &now.rates.output),
            ] {
                if jumped(number(before), number(after)) {
                    moved.push(format!("{provider}/{id}"));
                }
            }
        }
    }
    moved
}

/// Why `next` must not replace `prev`, if it must not: too few models, too many gone, or a price that
/// moved implausibly.
#[must_use]
pub fn refusal(prev: Option<&Catalog>, next: &Catalog) -> Option<String> {
    let n = count(next);
    if n < MIN_MODELS {
        return Some(format!(
            "the catalog lists only {n} models (minimum {MIN_MODELS}); kept the previous prices"
        ));
    }
    let prev = prev?;
    let was = count(prev);
    #[allow(clippy::cast_precision_loss)]
    if (n as f64) < (was as f64) * MIN_KEPT {
        return Some(format!(
            "the catalog dropped from {was} to {n} models; kept the previous prices"
        ));
    }
    let moved = moved_prices(prev, next);
    if moved.is_empty() {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for name in &moved {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    let shown = names.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    let more = if moved.len() > 3 { " and more" } else { "" };
    Some(format!(
        "prices moved by more than {MAX_FACTOR}x for {shown}{more}; kept the previous prices"
    ))
}

fn rates_for<'a>(catalog: Option<&'a Catalog>, model: &str) -> Option<&'a Rates> {
    let mut hits: Vec<(&String, &Model)> = catalog?
        .providers
        .iter()
        .filter_map(|(name, p)| Some((name, p.models.get(model)?)))
        .collect();
    hits.sort_by_key(|(name, _)| {
        FIRST_PARTY
            .iter()
            .position(|p| p == name)
            .map_or(99, |i| i + 1)
    });
    hits.first().map(|(_, found)| &found.rates)
}

/// For each of `used` models that both catalogs price: the input and output price when it changed.
#[must_use]
pub fn price_changes(prev: Option<&Catalog>, next: &Catalog, used: &[String]) -> Vec<PriceChange> {
    used.iter()
        .filter_map(|model| {
            let a = rates_for(prev, model)?;
            let b = rates_for(Some(next), model)?;
            let diff = |before: &str, after: &str| {
                let (before, after) = (number(before), number(after));
                #[allow(clippy::float_cmp)]
                (before != after).then(|| (before.to_string(), after.to_string()))
            };
            let input = diff(&a.input, &b.input);
            let output = diff(&a.output, &b.output);
            (input.is_some() || output.is_some()).then(|| PriceChange {
                model: model.clone(),
                input,
                output,
            })
        })
        .collect()
}
