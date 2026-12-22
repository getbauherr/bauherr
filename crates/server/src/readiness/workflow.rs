use serde::Deserialize;
use serde_yaml_ng::{Deserializer, Mapping, Value};

/// What a workflow file says about the release: its environments, the inputs a run takes and whether it
/// deploys staging on every change of the default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    pub path: String,
    pub environments: Vec<String>,
    pub inputs: Vec<String>,
    pub staging_on_default: bool,
}

fn plain(value: &Value) -> &Value {
    match value {
        Value::Tagged(tagged) => plain(&tagged.value),
        other => other,
    }
}

fn mapping(value: Option<&Value>) -> Option<&Mapping> {
    value.map(plain).and_then(Value::as_mapping)
}

fn field<'a>(value: Option<&'a Value>, name: &str) -> Option<&'a Value> {
    mapping(value).and_then(|found| found.get(name))
}

fn key_text(key: &Value) -> Option<String> {
    match plain(key) {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn keys(value: Option<&Value>) -> Vec<String> {
    mapping(value)
        .map(|found| found.keys().filter_map(key_text).collect())
        .unwrap_or_default()
}

fn list(value: Option<&Value>) -> Vec<String> {
    let strings = |value: &Value| plain(value).as_str().map(str::to_owned);
    match value.map(plain) {
        Some(Value::Sequence(items)) => items.iter().filter_map(strings).collect(),
        Some(single) => strings(single).into_iter().collect(),
        None => Vec::new(),
    }
}

fn matches_branch(patterns: &[String], branch: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| pattern == branch || pattern == "*" || pattern == "**")
}

fn pushes_to_default(on: Option<&Value>, branch: &str) -> bool {
    if matches!(on.map(plain), Some(Value::String(_) | Value::Sequence(_))) {
        return list(on).iter().any(|trigger| trigger == "push");
    }
    let Some(triggers) = mapping(on) else {
        return false;
    };
    let Some(push) = triggers.get("push") else {
        return false;
    };
    let push = Some(push);
    if let Some(branches) = field(push, "branches")
        && !matches_branch(&list(Some(branches)), branch)
    {
        return false;
    }
    !field(push, "branches-ignore")
        .is_some_and(|ignored| matches_branch(&list(Some(ignored)), branch))
}

fn starts_on_default(rule: Option<&Value>, branch: &str) -> bool {
    if matches!(
        field(rule, "when").map(plain).and_then(Value::as_str),
        Some("never" | "manual")
    ) {
        return false;
    }
    match field(rule, "if").map(plain).and_then(Value::as_str) {
        Some(condition) => condition.contains(branch) || condition.contains("CI_DEFAULT_BRANCH"),
        None => true,
    }
}

fn job_runs_on_default(job: Option<&Value>, branch: &str) -> bool {
    if let Some(Value::Sequence(rules)) = field(job, "rules").map(plain) {
        return rules
            .iter()
            .any(|rule| starts_on_default(Some(rule), branch));
    }
    if field(job, "when").map(plain).and_then(Value::as_str) == Some("manual") {
        return false;
    }
    let Some(only) = field(job, "only") else {
        return true;
    };
    let refs = match plain(only) {
        Value::Sequence(_) | Value::String(_) => list(Some(only)),
        _ => list(field(Some(only), "refs")),
    };
    refs.iter().any(|name| name == "branches") || matches_branch(&refs, branch)
}

fn environment_name(job: Option<&Value>) -> Option<String> {
    let environment = field(job, "environment").map(plain)?;
    match environment {
        Value::String(name) => Some(name.clone()),
        other => field(Some(other), "name")
            .map(plain)
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// Reads a GitHub workflow or a GitLab pipeline file; every document of the file counts.
///
/// # Errors
///
/// When the file is not valid YAML.
pub fn workflow_of(
    path: &str,
    source: &str,
    default_branch: &str,
) -> Result<Workflow, serde_yaml_ng::Error> {
    let mut workflow = Workflow {
        path: path.to_owned(),
        environments: Vec::new(),
        inputs: Vec::new(),
        staging_on_default: false,
    };
    for document in Deserializer::from_str(source) {
        let document = Value::deserialize(document)?;
        let document = Some(&document);
        let on = field(document, "on");
        workflow
            .inputs
            .extend(keys(field(field(on, "workflow_dispatch"), "inputs")));
        workflow
            .inputs
            .extend(keys(field(field(document, "spec"), "inputs")));
        let jobs = field(document, "jobs");
        let github = jobs.is_some();
        let list_of_jobs = jobs.filter(|jobs| !plain(jobs).is_null()).or(document);
        for job in mapping(list_of_jobs).into_iter().flat_map(Mapping::values) {
            let job = Some(job);
            let Some(name) = environment_name(job) else {
                continue;
            };
            workflow.inputs.extend(keys(field(job, "variables")));
            let staging = name == "staging";
            workflow.environments.push(name);
            if staging {
                workflow.staging_on_default = workflow.staging_on_default
                    || if github {
                        pushes_to_default(on, default_branch)
                    } else {
                        job_runs_on_default(job, default_branch)
                    };
            }
        }
    }
    Ok(workflow)
}
