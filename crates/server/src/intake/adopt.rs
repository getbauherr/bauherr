use bauherr_core::intake::{
    AdoptRow, AdoptablePull, AdoptionCandidate, ItemState, LinkedIssue, adoptions,
};
use bauherr_core::record::schema::SourceForge;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};

/// An open pull request that closes one issue and may become its Ticket, with where it belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adoptable {
    pub workspace: i64,
    pub product: i64,
    pub imported: bool,
    pub candidate: AdoptionCandidate,
}

#[derive(Deserialize)]
struct LinkedJson {
    number: i64,
    state: ItemState,
    gone: bool,
    labels: Vec<String>,
    author: Option<String>,
    author_trusted: bool,
    created_at: Option<DateTime<Utc>>,
    has_record: bool,
}

#[derive(FromRow)]
struct PullRow {
    workspace_id: i64,
    product_id: i64,
    forge: String,
    repo: String,
    number: i64,
    head_sha: Option<String>,
    state: String,
    draft: bool,
    gone: bool,
    author_is_bot: bool,
    author_trusted: bool,
    created_at: DateTime<Utc>,
    connected_at: Option<DateTime<Utc>>,
    imported: bool,
    excluded: Json<Vec<String>>,
    linked: Json<Vec<LinkedJson>>,
}

fn corrupt(what: &str, word: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("unknown {what} {word:?}").into())
}

impl PullRow {
    fn adopt_row(&self) -> sqlx::Result<AdoptRow> {
        let state =
            ItemState::from_word(&self.state).ok_or_else(|| corrupt("state", &self.state))?;
        Ok(AdoptRow {
            workspace: self.workspace_id,
            repo: self.repo.clone(),
            pull: AdoptablePull {
                state,
                draft: self.draft,
                gone: self.gone,
                author_is_bot: self.author_is_bot,
                author_trusted: self.author_trusted,
                created_at: self.created_at,
                connected_at: self.connected_at,
                head_sha: self.head_sha.clone().unwrap_or_default(),
            },
            linked: self
                .linked
                .0
                .iter()
                .map(|issue| LinkedIssue {
                    number: issue.number,
                    state: issue.state,
                    gone: issue.gone,
                    labels: issue.labels.clone(),
                    has_record: issue.has_record,
                })
                .collect(),
            excluded_labels: self.excluded.0.clone(),
        })
    }

    fn adoptable(self, issue: i64) -> sqlx::Result<Adoptable> {
        let forge =
            SourceForge::from_word(&self.forge).ok_or_else(|| corrupt("forge", &self.forge))?;
        let linked = self.linked.0.iter().find(|linked| linked.number == issue);
        let candidate = AdoptionCandidate {
            forge,
            repo: self.repo.clone(),
            pr: self.number,
            head_sha: self.head_sha.clone().unwrap_or_default(),
            issue,
            issue_author: linked
                .and_then(|linked| linked.author.clone())
                .unwrap_or_default(),
            issue_trusted: linked.is_some_and(|linked| linked.author_trusted),
            issue_created_at: linked
                .and_then(|linked| linked.created_at)
                .unwrap_or(self.created_at),
            connected_at: self.connected_at,
        };
        Ok(Adoptable {
            workspace: self.workspace_id,
            product: self.product_id,
            imported: self.imported,
            candidate,
        })
    }
}

/// The pull requests that take over the one open issue they close, oldest first; of several pull requests for
/// one issue the oldest wins. `workspace` and `product` narrow the search.
pub async fn load_adoptions(
    conn: &mut PgConnection,
    workspace: Option<i64>,
    product: Option<i64>,
) -> sqlx::Result<Vec<Adoptable>> {
    let rows: Vec<PullRow> = sqlx::query_as(
        "SELECT pr.workspace_id, pr.product_id, c.kind AS forge, pr.repo, pr.number::bigint AS number, pr.head_sha, \
           pr.state, pr.draft, (pr.gone_at IS NOT NULL) AS gone, pr.author_is_bot, pr.author_trusted, \
           coalesce(pr.forge_created_at, pr.created_at) AS created_at, p.connected_at, \
           (s.imported_at IS NOT NULL) AS imported, p.intake_excluded_labels AS excluded, \
           coalesce(( \
             SELECT jsonb_agg(jsonb_build_object('number', i.number, 'state', i.state, \
               'gone', i.gone_at IS NOT NULL, 'labels', i.labels, 'author', i.author, \
               'author_trusted', i.author_trusted, 'created_at', coalesce(i.forge_created_at, i.created_at), \
               'has_record', EXISTS ( \
                 SELECT 1 FROM records r WHERE r.workspace_id = i.workspace_id AND r.source_forge = c.kind \
                   AND r.source_repo = i.repo AND r.source_number = i.number))) \
             FROM jsonb_array_elements_text(pr.closes) AS n \
             JOIN mirror_items i ON i.workspace_id = pr.workspace_id AND i.repo = pr.repo \
               AND i.kind = 'issue' AND i.number = n::integer \
           ), '[]'::jsonb) AS linked \
         FROM mirror_items pr \
         JOIN workspaces w ON w.id = pr.workspace_id AND w.archived_at IS NULL \
         JOIN products p ON p.id = pr.product_id \
         JOIN ticket_sources s ON s.id = pr.source_id \
         JOIN connections c ON c.id = s.connection_id \
         WHERE pr.kind = 'pr' AND pr.state = 'open' AND pr.gone_at IS NULL AND jsonb_array_length(pr.closes) > 0 \
           AND ($1::bigint IS NULL OR pr.product_id = $1) AND ($2::bigint IS NULL OR pr.workspace_id = $2) \
         ORDER BY coalesce(pr.forge_created_at, pr.created_at), pr.id",
    )
    .bind(product)
    .bind(workspace)
    .fetch_all(conn)
    .await?;
    let adopt_rows = rows
        .iter()
        .map(PullRow::adopt_row)
        .collect::<sqlx::Result<Vec<_>>>()?;
    let chosen = adoptions(&adopt_rows);
    let mut rows: Vec<Option<PullRow>> = rows.into_iter().map(Some).collect();
    chosen
        .into_iter()
        .filter_map(|(index, issue)| rows[index].take().map(|row| row.adoptable(issue)))
        .collect()
}
