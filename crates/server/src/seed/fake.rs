//! The fake forge of an end-to-end build: the same repositories in the seed and in the server it feeds.

use std::sync::{Arc, LazyLock, OnceLock};

use bauherr_forge::fake::{FakeForge, FakeOptions};
use bauherr_forge::{Check, ForgeWrite, Issue, IssueState, NewIssue, NewPullRequest};
use chrono::{DateTime, Utc};
use futures_util::FutureExt;
use sqlx::PgPool;
use sqlx::types::Json;

pub const RELATION_REPO: &str = "rel/app";

pub static RELATION_TITLES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let named = [
        "Box subject",
        "Box parent",
        "Box blocker",
        "Box dependent",
        "Box peer",
        "Box newcomer",
        "Box remover",
        "Box old blocker",
        "Box ancient blocker",
    ];
    let fillers = (1..=210).map(|n| format!("Box filler {n}"));
    named
        .map(str::to_owned)
        .into_iter()
        .chain(fillers)
        .collect()
});

/// The process's one fake forge and the number of calls building it took.
static SHARED: OnceLock<(Arc<FakeForge>, usize)> = OnceLock::new();

fn entry() -> &'static (Arc<FakeForge>, usize) {
    SHARED.get_or_init(|| {
        let forge = build();
        let calls = forge.calls().len();
        (Arc::new(forge), calls)
    })
}

pub fn shared() -> Arc<FakeForge> {
    entry().0.clone()
}

#[derive(sqlx::FromRow)]
struct Mirrored {
    repo: String,
    number: i32,
    title: String,
    body: Option<String>,
    state: String,
    author: Option<String>,
    labels: Json<Vec<String>>,
    assignees: Json<Vec<String>>,
    forge_created_at: Option<DateTime<Utc>>,
    forge_updated_at: Option<DateTime<Utc>>,
    forge_closed_at: Option<DateTime<Utc>>,
}

/// Gives the shared fake the issues of the database: the seed is another process, and its Tickets
/// stand on issues only the Mirror holds. The first Workspace that mirrors a number wins.
pub async fn load(pool: &PgPool) -> sqlx::Result<()> {
    let rows: Vec<Mirrored> = sqlx::query_as(
        "SELECT repo, number, title, body, state, author, labels, assignees, forge_created_at,
           forge_updated_at, forge_closed_at
         FROM mirror_items WHERE kind = 'issue' AND gone_at IS NULL ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let forge = shared();
    for row in rows {
        let number = i64::from(row.number);
        let created_at = row.forge_created_at.unwrap_or_else(Utc::now);
        let issue = Issue {
            number,
            url: String::new(),
            title: row.title,
            body: row.body.unwrap_or_default(),
            state: if row.state == "open" {
                IssueState::Open
            } else {
                IssueState::Closed
            },
            labels: row.labels.0,
            assignees: row.assignees.0,
            author: row.author.unwrap_or_else(|| "fake".to_owned()),
            author_trusted: true,
            author_is_bot: false,
            created_at,
            updated_at: row.forge_updated_at.unwrap_or(created_at),
            closed_at: row.forge_closed_at,
            close_reason: None,
            parent: None,
            blocked_by: Vec::new(),
        };
        forge.put_issue(&row.repo, issue);
    }
    Ok(())
}

/// How many forge calls were made since the fake was built.
pub fn calls() -> usize {
    let (forge, built) = entry();
    forge.calls().len() - built
}

/// The fake answers at once, so its futures are run without an executor. A refusal cannot happen on the
/// repositories built here.
fn ready(call: impl Future) {
    let _ = call.now_or_never();
}

fn commit(forge: &FakeForge, repo: &str, branch: &str, path: &str, content: &str) -> String {
    forge
        .commit(repo, branch, path, content)
        .unwrap_or_default()
}

fn issue(title: &str, body: &str) -> NewIssue {
    NewIssue {
        title: title.to_owned(),
        body: body.to_owned(),
        labels: Vec::new(),
    }
}

fn passed(forge: &FakeForge, repo: &str, sha: &str, names: &[&str]) {
    let checks = names
        .iter()
        .map(|&name| Check {
            name: name.to_owned(),
            status: "completed".to_owned(),
            conclusion: Some("success".to_owned()),
            ..Check::default()
        })
        .collect();
    forge.set_checks(repo, sha, checks);
}

/// A branch `button` with one commit and its pull request; returns the commit.
fn open_pull(forge: &FakeForge, repo: &str, title: &str) -> String {
    commit(forge, repo, "main", "README.md", &format!("# {repo}\n"));
    let _ = forge.create_branch(repo, "button", None);
    let sha = commit(forge, repo, "button", "src/button.ts", "export {}\n");
    let pull = NewPullRequest {
        title: title.to_owned(),
        body: String::new(),
        head: "button".to_owned(),
        base: "main".to_owned(),
    };
    ready(forge.open_pull_request(repo, pull));
    sha
}

fn relation_tickets(forge: &FakeForge) {
    let repo = RELATION_REPO;
    commit(forge, repo, "main", "README.md", "# Relations\n");
    for title in RELATION_TITLES.iter() {
        forge.create_issue_as(repo, "fake", issue(title, title));
    }
    ready(forge.add_sub_issue(repo, 2, 1));
    for (number, blocker) in [(1, 3), (4, 1), (7, 8)] {
        ready(forge.add_blocked_by(repo, number, blocker));
    }
}

fn build() -> FakeForge {
    let forge = FakeForge::new(FakeOptions {
        users: Some(vec!["fake".to_owned(), "e2e-admin".to_owned()]),
        wall_clock: true,
        ..FakeOptions::default()
    });
    for (repo, name) in [
        ("acme/web", "Web"),
        ("acme/picker", "Picker"),
        ("check/app", "Check"),
        ("requests/app", "Requests"),
        ("switch/alpha", "Alpha"),
        ("switch/beta", "Beta"),
        ("ready/app", "Ready"),
    ] {
        commit(&forge, repo, "main", "README.md", &format!("# {name}\n"));
    }
    commit(
        &forge,
        "ready/app",
        "main",
        "src/auth/login.ts",
        "export {}\n",
    );
    let sha = open_pull(&forge, "ready/app", "Add a button");
    passed(&forge, "ready/app", &sha, &["lint", "test"]);
    forge.create_issue_as(
        "ready/wait",
        "fake",
        issue("Add a button", "The page needs a button."),
    );
    open_pull(&forge, "ready/wait", "Add a button");
    relation_tickets(&forge);
    let checks = commit(&forge, "acme/checks", "main", "README.md", "# Checks\n");
    passed(
        &forge,
        "acme/checks",
        &checks,
        &["deploy-production", "lint"],
    );
    forge
}
