use std::collections::BTreeMap;
use std::fmt;

use sqlx::migrate::MigrateError;
use sqlx::postgres::PgDatabaseError;

use crate::secrets::SecretError;

/// Rows of one table: what the old database holds and what arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Count {
    pub table: &'static str,
    pub source: i64,
    pub imported: i64,
}

/// What a finished import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub tables: Vec<Count>,
    /// Secrets that were stored unencrypted and are sealed now.
    pub sealed: usize,
    /// Findings that did not stop the import.
    pub notes: Vec<String>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{:<26}{:>10}{:>10}{:>10}",
            "table", "old", "imported", "skipped"
        )?;
        for count in &self.tables {
            let skipped = (count.source - count.imported).max(0);
            writeln!(
                f,
                "{:<26}{:>10}{:>10}{:>10}",
                count.table, count.source, count.imported, skipped
            )?;
        }
        if self.sealed > 0 {
            writeln!(
                f,
                "Sealed {} secrets that were stored unencrypted.",
                self.sealed
            )?;
        }
        for note in &self.notes {
            writeln!(f, "Note: {note}")?;
        }
        write!(f, "The import is complete.")
    }
}

/// A stored event or record the strict parser of `bauherr-core` refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub id: i64,
    /// The event type, or `record`.
    pub kind: String,
    pub problem: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("The target database is not empty: {} hold rows. Import into a fresh database.", .0.join(", "))]
    NotEmpty(Vec<String>),
    /// The target holds tables but not the new schema, for example the old database itself.
    #[error("The target database holds tables that are not the new schema: {}. Import into a fresh database.", some(.0))]
    Foreign(Vec<String>),
    #[error("the schema could not be brought up to date: {0}")]
    Migrate(#[from] MigrateError),
    /// Nothing was written: the old data breaks a rule of the new schema or of the strict parsers.
    #[error("{}", refusal(.problems, .failures))]
    Refused {
        problems: Vec<String>,
        failures: Vec<Failure>,
    },
    #[error("{table} could not be copied: {}", database(.source))]
    Copy {
        table: &'static str,
        source: sqlx::Error,
    },
    #[error("{}", database(.0))]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Secret(#[from] SecretError),
}

fn some(tables: &[String]) -> String {
    let shown = tables.len().min(3);
    let names = tables[..shown].join(", ");
    match tables.len() - shown {
        0 => names,
        more => format!("{names} and {more} more"),
    }
}

fn refusal(problems: &[String], failures: &[Failure]) -> String {
    let mut lines = vec!["Nothing was imported.".to_owned()];
    if !problems.is_empty() {
        lines.push(format!(
            "The old data breaks rules of the new schema ({}):",
            problems.len()
        ));
        lines.extend(problems.iter().map(|problem| format!("  {problem}")));
    }
    if !failures.is_empty() {
        lines.push(format!(
            "{} stored events and records do not pass the strict parser. By type and problem:",
            failures.len()
        ));
        let mut shapes: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for failure in failures {
            *shapes.entry((&failure.kind, &failure.problem)).or_default() += 1;
        }
        lines.extend(
            shapes
                .iter()
                .map(|((kind, problem), count)| format!("  {count} x {kind}: {problem}")),
        );
        lines.push("Each one:".to_owned());
        lines.extend(failures.iter().map(|failure| {
            let what = if failure.kind == "record" {
                "record"
            } else {
                "event"
            };
            format!(
                "  {what} {} ({}): {}",
                failure.id, failure.kind, failure.problem
            )
        }));
    }
    lines.join("\n")
}

fn database(error: &sqlx::Error) -> String {
    let Some(refused) = error
        .as_database_error()
        .and_then(|error| error.try_downcast_ref::<PgDatabaseError>())
    else {
        return error.to_string();
    };
    match refused.detail() {
        Some(detail) => format!("{}. {}", refused.message(), without_values(detail)),
        None => refused.message().to_owned(),
    }
}

fn without_values(detail: &str) -> String {
    match detail.strip_prefix("Failing row contains (") {
        Some(row) => format!(
            "The row starts with {}.",
            row.split([',', ')']).next().unwrap_or_default()
        ),
        None => detail.to_owned(),
    }
}
