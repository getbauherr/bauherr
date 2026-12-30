use std::cell::Cell;
use std::fmt;

use serde::de::{DeserializeSeed, EnumAccess, Error, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde_yaml_ng::{Deserializer, Mapping, Value};

/// How many values one workflow file may hold once its aliases are written out. A file of a customer
/// repository can repeat an anchor so often that a few kilobytes become gigabytes: such a file is refused.
pub const MAX_VALUES: usize = 100_000;

/// What a workflow file says about the release: its environments, the inputs a run takes and whether it
/// deploys staging on every change of the default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    pub path: String,
    pub environments: Vec<String>,
    pub inputs: Vec<String>,
    pub staging_on_default: bool,
}

#[derive(Clone, Copy)]
struct Counted<'a>(&'a Cell<usize>);

impl Counted<'_> {
    fn spend<E: Error>(self) -> Result<(), E> {
        let left = self
            .0
            .get()
            .checked_sub(1)
            .ok_or_else(|| E::custom("the file holds too many values"))?;
        self.0.set(left);
        Ok(())
    }

    fn scalar<E: Error>(self, value: Value) -> Result<Value, E> {
        self.spend()?;
        Ok(value)
    }
}

impl<'de> DeserializeSeed<'de> for Counted<'_> {
    type Value = Value;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Counted<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a YAML value")
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        self.scalar(Value::Bool(value))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        self.scalar(Value::Number(value.into()))
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        self.scalar(Value::Number(value.into()))
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        self.scalar(Value::Number(value.into()))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        self.scalar(Value::String(value.to_owned()))
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        self.scalar(Value::Null)
    }

    fn visit_none<E: Error>(self) -> Result<Value, E> {
        self.scalar(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        self.spend()?;
        let mut found = Vec::new();
        while let Some(item) = items.next_element_seed(self)? {
            found.push(item);
        }
        Ok(Value::Sequence(found))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        self.spend()?;
        let mut found = Mapping::new();
        while let Some(key) = entries.next_key_seed(self)? {
            found.insert(key, entries.next_value_seed(self)?);
        }
        Ok(Value::Mapping(found))
    }

    fn visit_enum<A: EnumAccess<'de>>(self, tagged: A) -> Result<Value, A::Error> {
        let (_, value) = tagged.variant::<String>()?;
        value.newtype_variant_seed(self)
    }
}

fn mapping(value: Option<&Value>) -> Option<&Mapping> {
    value.and_then(Value::as_mapping)
}

fn field<'a>(value: Option<&'a Value>, name: &str) -> Option<&'a Value> {
    mapping(value).and_then(|found| found.get(name))
}

fn key_text(key: &Value) -> Option<String> {
    match key {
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
    let strings = |value: &Value| value.as_str().map(str::to_owned);
    match value {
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
    if matches!(on, Some(Value::String(_) | Value::Sequence(_))) {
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
        field(rule, "when").and_then(Value::as_str),
        Some("never" | "manual")
    ) {
        return false;
    }
    match field(rule, "if").and_then(Value::as_str) {
        Some(condition) => condition.contains(branch) || condition.contains("CI_DEFAULT_BRANCH"),
        None => true,
    }
}

fn job_runs_on_default(job: Option<&Value>, branch: &str) -> bool {
    if let Some(Value::Sequence(rules)) = field(job, "rules") {
        return rules
            .iter()
            .any(|rule| starts_on_default(Some(rule), branch));
    }
    if field(job, "when").and_then(Value::as_str) == Some("manual") {
        return false;
    }
    let Some(only) = field(job, "only") else {
        return true;
    };
    let refs = match only {
        Value::Sequence(_) | Value::String(_) => list(Some(only)),
        _ => list(field(Some(only), "refs")),
    };
    refs.iter().any(|name| name == "branches") || matches_branch(&refs, branch)
}

fn environment_name(job: Option<&Value>) -> Option<String> {
    match field(job, "environment")? {
        Value::String(name) => Some(name.clone()),
        other => field(Some(other), "name")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// Reads a GitHub workflow or a GitLab pipeline file; every document of the file counts. A tag on a value
/// (`!reference [..]`) is dropped, of a key written twice the last one counts.
///
/// # Errors
///
/// When the file is not valid YAML, or holds more than [`MAX_VALUES`] values.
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
    let left = Cell::new(MAX_VALUES);
    for document in Deserializer::from_str(source) {
        let document = Counted(&left).deserialize(document)?;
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
        let list_of_jobs = jobs.filter(|jobs| !jobs.is_null()).or(document);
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
