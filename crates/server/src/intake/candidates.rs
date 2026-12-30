use std::collections::HashMap;

use bauherr_core::intake::{
    Action, Admitted, Candidate, DAY_MS, IntakeItem, IntakeSettings, ItemKind, ItemState,
    Selection, classify,
};
use bauherr_core::record::schema::SourceForge;
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};

/// Which open issues to classify.
#[derive(Debug, Clone, Copy)]
pub struct ClassifyFilter {
    pub workspace: i64,
    pub product: Option<i64>,
    pub now: DateTime<Utc>,
}

/// An issue with its intake decision and what the board shows of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classified {
    pub workspace: i64,
    pub item_id: i64,
    pub title: String,
    pub url: String,
    pub candidate: Candidate,
    pub selection: Selection,
}

impl Classified {
    pub fn is(&self, action: Action) -> bool {
        self.selection.action == action
    }
}

#[derive(FromRow)]
struct CandidateRow {
    item_id: i64,
    workspace_id: i64,
    product_id: i64,
    forge: String,
    repo: String,
    number: i64,
    title: String,
    url: Option<String>,
    created_at: DateTime<Utc>,
    connected_at: Option<DateTime<Utc>>,
    imported: bool,
    readiness_check: Option<String>,
    state: String,
    gone: bool,
    author: Option<String>,
    author_trusted: bool,
    author_is_bot: bool,
    labels: Json<Vec<String>>,
    assignees: Json<Vec<String>>,
    excluded: Json<Vec<String>>,
    per_day: i32,
}

#[derive(FromRow)]
struct AdmittedRow {
    product_id: i64,
    author: String,
    admitted: i64,
}

fn corrupt(what: &str, word: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("unknown {what} {word:?}").into())
}

impl CandidateRow {
    fn into_listed(self) -> sqlx::Result<(i64, i64, String, String, Candidate)> {
        let forge =
            SourceForge::from_word(&self.forge).ok_or_else(|| corrupt("forge", &self.forge))?;
        let state =
            ItemState::from_word(&self.state).ok_or_else(|| corrupt("state", &self.state))?;
        let candidate = Candidate {
            product: self.product_id,
            forge,
            repo: self.repo,
            number: self.number,
            created_at: self.created_at,
            connected_at: self.connected_at,
            imported: self.imported,
            readiness: self.readiness_check,
            item: IntakeItem {
                kind: ItemKind::Issue,
                state,
                gone: self.gone,
                author: self.author.unwrap_or_default(),
                author_trusted: self.author_trusted,
                author_is_bot: self.author_is_bot,
                labels: self.labels.0,
                assignees: self.assignees.0,
            },
            settings: IntakeSettings {
                excluded_labels: self.excluded.0,
                outside_issues_per_day: i64::from(self.per_day),
            },
        };
        Ok((
            self.item_id,
            self.workspace_id,
            self.title,
            self.url.unwrap_or_default(),
            candidate,
        ))
    }
}

async fn load_candidates(
    conn: &mut PgConnection,
    workspace: Option<i64>,
    product: Option<i64>,
) -> sqlx::Result<Vec<(i64, i64, String, String, Candidate)>> {
    let rows: Vec<CandidateRow> = sqlx::query_as(
        "SELECT i.id AS item_id, i.workspace_id, i.product_id, c.kind AS forge, i.repo, i.number::bigint AS number, \
           i.title, i.url, coalesce(i.forge_created_at, i.created_at) AS created_at, p.connected_at, \
           (s.imported_at IS NOT NULL) AS imported, \
           (SELECT k.key FROM instance_state st CROSS JOIN LATERAL jsonb_each_text(st.value) k \
             WHERE st.key = 'readiness-tickets:' || i.product_id::text AND k.value = i.number::text \
             LIMIT 1) AS readiness_check, \
           i.state, (i.gone_at IS NOT NULL) AS gone, i.author, i.author_trusted, i.author_is_bot, \
           i.labels, i.assignees, p.intake_excluded_labels AS excluded, p.outside_issues_per_day AS per_day \
         FROM mirror_items i \
         JOIN workspaces w ON w.id = i.workspace_id AND w.archived_at IS NULL \
         JOIN products p ON p.id = i.product_id \
         JOIN ticket_sources s ON s.id = i.source_id \
         JOIN connections c ON c.id = s.connection_id \
         LEFT JOIN records r ON r.workspace_id = i.workspace_id AND r.source_forge = c.kind \
           AND r.source_repo = i.repo AND r.source_number = i.number \
         WHERE r.id IS NULL AND i.kind = 'issue' AND i.state = 'open' AND i.gone_at IS NULL \
           AND ($1::bigint IS NULL OR i.product_id = $1) AND ($2::bigint IS NULL OR i.workspace_id = $2) \
         ORDER BY coalesce(i.forge_created_at, i.created_at), i.id",
    )
    .bind(product)
    .bind(workspace)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(CandidateRow::into_listed).collect()
}

async fn admitted_today(
    conn: &mut PgConnection,
    workspace: Option<i64>,
    now: DateTime<Utc>,
) -> sqlx::Result<Admitted> {
    let rows: Vec<AdmittedRow> = sqlx::query_as(
        "SELECT product_id, coalesce(data -> 'source' ->> 'reporter', '') AS author, count(*) AS admitted \
         FROM records \
         WHERE created_at >= $1 AND (data -> 'source' ->> 'external')::boolean \
           AND ($2::bigint IS NULL OR workspace_id = $2) \
         GROUP BY product_id, data -> 'source' ->> 'reporter'",
    )
    .bind(now - TimeDelta::milliseconds(DAY_MS))
    .bind(workspace)
    .fetch_all(conn)
    .await?;
    let mut admitted: Admitted = HashMap::new();
    for row in rows {
        admitted
            .entry(row.product_id)
            .or_default()
            .insert(row.author, row.admitted);
    }
    Ok(admitted)
}

pub(super) async fn classify_where(
    conn: &mut PgConnection,
    workspace: Option<i64>,
    product: Option<i64>,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Classified>> {
    let admitted = admitted_today(conn, workspace, now).await?;
    let loaded = load_candidates(conn, workspace, product).await?;
    let (extras, candidates): (Vec<_>, Vec<_>) = loaded
        .into_iter()
        .map(|(item_id, workspace, title, url, candidate)| {
            ((item_id, workspace, title, url), candidate)
        })
        .unzip();
    Ok(extras
        .into_iter()
        .zip(classify(candidates, admitted))
        .map(
            |((item_id, workspace, title, url), (candidate, selection))| Classified {
                workspace,
                item_id,
                title,
                url,
                candidate,
                selection,
            },
        )
        .collect())
}

/// Every open issue without a Ticket of the Workspace (and Product) with its intake decision, oldest first.
pub async fn classified_in(
    conn: &mut PgConnection,
    filter: &ClassifyFilter,
) -> sqlx::Result<Vec<Classified>> {
    classify_where(conn, Some(filter.workspace), filter.product, filter.now).await
}

/// The same for every Workspace.
pub async fn classified_all(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Classified>> {
    classify_where(conn, None, None, now).await
}
