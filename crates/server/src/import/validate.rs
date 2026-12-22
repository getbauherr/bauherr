use bauherr_core::events::parse_event;
use bauherr_core::limits::read::Issue;
use bauherr_core::record::schema::parse_record;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};

use super::next;
use super::report::Failure;

const EVENTS: &str = concat!(
    include_str!("kept.sql"),
    "SELECT t.id::bigint AS id, t.type AS kind, t.data FROM events t JOIN k_events k USING (id) ORDER BY t.id"
);
const RECORDS: &str = concat!(
    include_str!("kept.sql"),
    "SELECT t.id::bigint AS id, 'record' AS kind, t.data FROM records t JOIN k_records k USING (id) ORDER BY t.id"
);

#[derive(FromRow)]
struct Stored {
    id: i64,
    kind: String,
    data: Value,
}

fn problem(issues: &[Issue]) -> String {
    let lines: Vec<String> = issues
        .iter()
        .map(|issue| match issue.path_text() {
            path if path.is_empty() => format!("(root): {}", issue.message),
            path => format!("{path}: {}", issue.message),
        })
        .collect();
    lines.join("; ")
}

async fn refused(
    old: &mut PgConnection,
    statement: &'static str,
    issues_of: impl Fn(&Stored) -> Option<Vec<Issue>>,
    failures: &mut Vec<Failure>,
) -> Result<(), sqlx::Error> {
    let mut rows = sqlx::query_as::<_, Stored>(statement).fetch(old);
    while let Some(row) = next(&mut rows).await {
        let row = row?;
        if let Some(issues) = issues_of(&row) {
            failures.push(Failure {
                id: row.id,
                kind: row.kind,
                problem: problem(&issues),
            });
        }
    }
    Ok(())
}

/// Every event and record of the old database that the strict parsers refuse, events first, by id.
pub async fn failures(old: &mut PgConnection) -> Result<Vec<Failure>, sqlx::Error> {
    let mut failures = Vec::new();
    let event = |row: &Stored| {
        parse_event(&row.kind, Some(&row.data))
            .err()
            .map(|error| error.issues)
    };
    refused(old, EVENTS, event, &mut failures).await?;
    let record = |row: &Stored| parse_record(&row.data).err();
    refused(old, RECORDS, record, &mut failures).await?;
    Ok(failures)
}
