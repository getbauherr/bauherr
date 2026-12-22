use std::cmp::Ordering;
use std::collections::BTreeMap;

use bauherr_core::limits::{js_trim, utf16_prefix};
use serde_json::Value;

use crate::auth::sha256_hex;

pub const MAX_ALERTS: usize = 20;
const TITLE_MAX: usize = 200;
const DESCRIPTION_MAX: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Critical,
    High,
    Normal,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Normal => "normal",
        }
    }

    /// The rank the Ticket gets: critical alerts come first.
    pub const fn rank(self) -> f64 {
        match self {
            Self::Critical => -2.0,
            Self::High => -1.0,
            Self::Normal => 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub description: String,
    pub severity: Severity,
    pub fingerprint: String,
    pub url: Option<String>,
    pub resolved: bool,
}

/// Critical, page and fatal are critical; high and error are high; anything else is normal.
pub fn severity_of(word: &str) -> Severity {
    match js_trim(word).to_lowercase().as_str() {
        "critical" | "page" | "fatal" => Severity::Critical,
        "high" | "error" => Severity::High,
        _ => Severity::Normal,
    }
}

/// The key one alert is deduped by: the sha256 of its fingerprint, in hex.
pub fn fingerprint_hash(fingerprint: &str) -> String {
    sha256_hex(fingerprint)
}

fn link_of(value: Option<&str>) -> Option<String> {
    let url = reqwest::Url::parse(value?).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

fn collation_key(text: &str) -> Vec<(u8, char)> {
    text.chars()
        .map(|c| {
            let class = if c.is_alphabetic() {
                2
            } else {
                u8::from(c.is_numeric())
            };
            (class, c.to_lowercase().next().unwrap_or(c))
        })
        .collect()
}

fn locale_compare(a: &str, b: &str) -> Ordering {
    collation_key(a)
        .cmp(&collation_key(b))
        .then_with(|| b.cmp(a))
}

fn label_fingerprint(labels: &BTreeMap<String, String>) -> String {
    let mut entries: Vec<(&String, &String)> = labels.iter().collect();
    entries.sort_by(|(a, _), (b, _)| locale_compare(a, b));
    serde_json::to_string(&entries).unwrap_or_default()
}

#[allow(clippy::option_option)]
fn text(value: Option<&Value>) -> Option<Option<&str>> {
    match value {
        None => Some(None),
        Some(Value::String(text)) => Some(Some(text)),
        Some(_) => None,
    }
}

fn texts(value: Option<&Value>) -> Option<BTreeMap<String, String>> {
    match value {
        None => Some(BTreeMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, item)| Some((key.clone(), item.as_str()?.to_owned())))
            .collect(),
        Some(_) => None,
    }
}

fn from_group(body: &Value) -> Option<Vec<Alert>> {
    let list = body
        .get("alerts")?
        .as_array()
        .filter(|list| !list.is_empty())?;
    let mut alerts = Vec::new();
    for item in list {
        let item = item.as_object()?;
        let status = text(item.get("status"))?;
        let labels = texts(item.get("labels"))?;
        let annotations = texts(item.get("annotations"))?;
        let given = text(item.get("fingerprint"))?;
        let generator = text(item.get("generatorURL"))?;
        let panel = text(item.get("panelURL"))?;
        let title = annotations
            .get("summary")
            .or_else(|| labels.get("alertname"))
            .map_or("Production alert", String::as_str);
        let fingerprint = match given.map(js_trim).filter(|given| !given.is_empty()) {
            Some(given) => given.to_owned(),
            None => label_fingerprint(&labels),
        };
        alerts.push(Alert {
            title: utf16_prefix(title, TITLE_MAX).to_owned(),
            description: utf16_prefix(
                annotations.get("description").map_or("", String::as_str),
                DESCRIPTION_MAX,
            )
            .to_owned(),
            severity: severity_of(labels.get("severity").map_or("", String::as_str)),
            fingerprint,
            url: link_of(generator.or(panel)),
            resolved: status == Some("resolved"),
        });
    }
    alerts.truncate(MAX_ALERTS);
    Some(alerts)
}

fn from_generic(body: &Value) -> Option<Vec<Alert>> {
    let title = js_trim(body.get("title")?.as_str()?);
    let fingerprint = js_trim(body.get("fingerprint")?.as_str()?);
    let description = text(body.get("description"))?.unwrap_or("");
    let severity = text(body.get("severity"))?.unwrap_or("");
    let url = text(body.get("url"))?;
    let status = text(body.get("status"))?;
    if title.is_empty() || fingerprint.is_empty() {
        return None;
    }
    Some(vec![Alert {
        title: utf16_prefix(title, TITLE_MAX).to_owned(),
        description: utf16_prefix(description, DESCRIPTION_MAX).to_owned(),
        severity: severity_of(severity),
        fingerprint: fingerprint.to_owned(),
        url: link_of(url),
        resolved: status == Some("resolved"),
    }])
}

/// The alerts of a Grafana or Alertmanager payload (at most 20) or of one `{title, fingerprint}` body; `None`
/// when the body is neither.
pub fn parse_alerts(body: &Value) -> Option<Vec<Alert>> {
    from_group(body).or_else(|| from_generic(body))
}
