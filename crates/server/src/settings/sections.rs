//! The sections of the Product settings page: what each form may send, and the change it stands for.

use std::collections::BTreeSet;

use super::path_sets::PathSets;
use super::products::ProductChange;
use super::{Error, FieldError, Form, Result};

pub const DAYS: (i32, i32) = (1, 90);
pub const LIMIT: (i32, i32) = (1, 50);
pub const DEPLOY_MINUTES: (i32, i32) = (5, 1440);
pub const PERCENT: (i32, i32) = (0, 100);

/// Comma separated names, trimmed, empty ones dropped, the first of a repeat kept.
#[must_use]
pub fn names_in(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    text.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty() && seen.insert(*name))
        .map(str::to_owned)
        .collect()
}

#[derive(Default)]
struct Issues(Vec<FieldError>);

impl Issues {
    fn push(&mut self, path: &str, message: impl Into<String>) {
        self.0.push(FieldError {
            path: path.to_owned(),
            message: message.into(),
        });
    }

    fn whole(&mut self, form: &Form, path: &str, (min, max): (i32, i32)) -> i32 {
        let text = form.text(path).trim();
        let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        match text.parse::<i32>() {
            Ok(value) if digits && (min..=max).contains(&value) => value,
            _ => {
                self.push(path, format!("Enter a whole number from {min} to {max}."));
                min
            }
        }
    }

    fn names(&mut self, form: &Form, path: &str, what: &str) -> Vec<String> {
        let names = names_in(form.text(path));
        if names.iter().any(|name| name.chars().count() > 100) {
            self.push(path, format!("{what} is at most 100 characters."));
        }
        names
    }

    fn done(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::Fields(self.0))
        }
    }
}

fn pick(form: &Form, path: &str, choices: &[&str], sentence: &str) -> Result<String> {
    let value = form.text(path);
    if choices.contains(&value) {
        Ok(value.to_owned())
    } else {
        Err(Error::field(path, sentence))
    }
}

pub fn parse_executor(form: &Form) -> Result<ProductChange> {
    Ok(ProductChange {
        executor: Some(pick(
            form,
            "executor",
            &["session", "runner"],
            "Choose a session or the Runner.",
        )?),
        ..ProductChange::default()
    })
}

pub fn parse_release_mode(form: &Form) -> Result<ProductChange> {
    Ok(ProductChange {
        release_mode: Some(pick(
            form,
            "releaseMode",
            &["factory", "direct"],
            "Choose how releases happen.",
        )?),
        ..ProductChange::default()
    })
}

pub fn parse_intake(form: &Form) -> Result<ProductChange> {
    let mut issues = Issues::default();
    let labels = issues.names(form, "excludedLabels", "A label");
    let per_day = issues.whole(form, "outsideIssuesPerDay", LIMIT);
    let remind = issues.whole(form, "reporterRemindDays", DAYS);
    let silent = issues.whole(form, "reporterSilentDays", DAYS);
    issues.done()?;
    if silent <= remind {
        return Err(Error::field(
            "reporterSilentDays",
            "Silence counts after the reminder: use more days.",
        ));
    }
    Ok(ProductChange {
        intake_excluded_labels: Some(labels),
        outside_issues_per_day: Some(per_day),
        reporter_remind_days: Some(remind),
        reporter_silent_days: Some(silent),
        auto_close: Some(form.checked("autoClose")),
        ..ProductChange::default()
    })
}

fn is_web_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| ["http", "https"].contains(&url.scheme()))
}

pub fn parse_proof(form: &Form) -> Result<ProductChange> {
    let mut issues = Issues::default();
    let required = issues.names(form, "requiredChecks", "A check name");
    let deploy = issues.names(form, "deployChecks", "A check name");
    let minutes = issues.whole(form, "deployWaitMinutes", DEPLOY_MINUTES);
    let staging = form.text("stagingUrl").trim();
    if !staging.is_empty() && !is_web_url(staging) {
        issues.push("stagingUrl", "Enter an address starting with https://.");
    }
    issues.done()?;
    Ok(ProductChange {
        required_checks: Some(required.join(", ")),
        deploy_checks: Some(deploy.join(", ")),
        deploy_wait_minutes: Some(minutes),
        staging_url: Some(staging.to_owned()),
        ..ProductChange::default()
    })
}

pub fn parse_gates(form: &Form, path_sets: &PathSets) -> Result<ProductChange> {
    let mut issues = Issues::default();
    let limit = issues.whole(form, "backlogBriefLimit", LIMIT);
    let send_back = issues.whole(form, "autoAcceptMaxSendBack", PERCENT);
    issues.done()?;
    let chosen = form.all("riskAreas");
    let unknown: Vec<&str> = chosen
        .iter()
        .map(String::as_str)
        .filter(|name| !path_sets.contains_key(*name))
        .collect();
    if !unknown.is_empty() {
        return Err(Error::field(
            "riskAreas",
            &format!("{} is not one of the path sets.", unknown.join(", ")),
        ));
    }
    let mut seen = BTreeSet::new();
    Ok(ProductChange {
        backlog_brief_limit: Some(limit),
        auto_accept_max_send_back: Some(send_back),
        auto_accept: Some(form.checked("autoAccept")),
        risk_areas: Some(
            chosen
                .iter()
                .filter(|name| seen.insert(name.as_str()))
                .cloned()
                .collect(),
        ),
        ..ProductChange::default()
    })
}
