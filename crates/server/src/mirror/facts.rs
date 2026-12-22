//! What a repository says about itself: default branch, protection, required checks, `AGENTS.md`, issue
//! forms and the size of its instruction files. Read at the first sync and once a day.

use bauherr_core::limits::{utf16_len, utf16_prefix};
use bauherr_forge::{FileListing, ForgeRead};
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool};

use super::map::error_text;
use super::sources::SourceRow;
use super::{MirrorError, Neighbours};

/// Longest text of `AGENTS.md` the facts keep, in UTF-16 units.
pub const AGENTS_FILE_MAX: usize = 12_000;
pub const INSTRUCTION_FILE_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchProtection {
    Yes,
    No,
    Unknown,
}

impl BranchProtection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentsFile {
    pub text: String,
    pub cut: bool,
}

/// The text as the facts keep it: a longer one is cut at the last line break inside the limit.
pub fn cut_agents_file(text: &str) -> AgentsFile {
    if utf16_len(text) <= AGENTS_FILE_MAX {
        return AgentsFile {
            text: text.to_owned(),
            cut: false,
        };
    }
    let head = utf16_prefix(text, AGENTS_FILE_MAX);
    let kept = match head.rfind('\n') {
        Some(line_end) if line_end > 0 => &head[..line_end],
        _ => head,
    };
    AgentsFile {
        text: kept.to_owned(),
        cut: true,
    }
}

/// `AGENTS.md` and `CLAUDE.md` anywhere, the rule, skill and agent folders, and the Copilot instructions.
pub fn is_instruction_path(path: &str) -> bool {
    let named = |name: &str| {
        path.strip_suffix(name)
            .is_some_and(|before| before.is_empty() || before.ends_with('/'))
    };
    let under = |folder: &str| path.len() > folder.len() && path.starts_with(folder);
    named("AGENTS.md")
        || named("CLAUDE.md")
        || [
            ".ai/rules/",
            ".claude/skills/",
            ".claude/agents/",
            ".cursor/rules/",
        ]
        .into_iter()
        .any(under)
        || path == ".github/copilot-instructions.md"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionFile {
    pub path: String,
    pub lines: usize,
    /// Length in UTF-16 units.
    pub chars: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionFiles {
    pub commit: String,
    pub files: Vec<InstructionFile>,
}

fn lines_of(content: &str) -> usize {
    if content.is_empty() {
        0
    } else {
        content
            .strip_suffix('\n')
            .unwrap_or(content)
            .split('\n')
            .count()
    }
}

/// The size of the first [`INSTRUCTION_FILE_LIMIT`] instruction files of the listing, by path.
pub async fn read_instruction_files(
    repo: &str,
    forge: &dyn ForgeRead,
    listing: &FileListing,
    git_ref: &str,
) -> Result<InstructionFiles, MirrorError> {
    let mut paths: Vec<&String> = listing
        .paths
        .iter()
        .filter(|path| is_instruction_path(path))
        .collect();
    paths.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut files = Vec::new();
    for path in paths.into_iter().take(INSTRUCTION_FILE_LIMIT) {
        let content = forge.get_file(repo, path, Some(git_ref)).await?;
        files.push(InstructionFile {
            path: path.clone(),
            lines: lines_of(&content),
            chars: utf16_len(&content),
        });
    }
    Ok(InstructionFiles {
        commit: listing.commit.clone(),
        files,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFacts {
    pub default_branch: String,
    pub branch_protected: BranchProtection,
    pub required_check_names: Vec<String>,
    pub has_agents_file: bool,
    pub agents_file: Option<AgentsFile>,
    pub issue_form_count: u32,
    pub instruction_files: Option<InstructionFiles>,
    /// The file paths of the default branch; `None` when the forge could not list them.
    pub paths: Option<Vec<String>>,
}

/// Reads the facts of `repo`. The file listing and the instruction files may fail without failing the read.
pub async fn read_facts(repo: &str, forge: &dyn ForgeRead) -> Result<SourceFacts, MirrorError> {
    let default_branch = forge.get_repository(repo).await?.default_branch;
    let branch = default_branch.as_str();
    let has_agents_file = forge.file_exists(repo, "AGENTS.md", branch).await?;
    let agents_file = if has_agents_file {
        let content = forge.get_file(repo, "AGENTS.md", Some(branch)).await?;
        Some(cut_agents_file(&content))
    } else {
        None
    };
    let listing = forge.list_files(repo, Some(branch)).await.ok();
    let branch_protected = match forge.is_branch_protected(repo, branch).await? {
        None => BranchProtection::Unknown,
        Some(true) => BranchProtection::Yes,
        Some(false) => BranchProtection::No,
    };
    let required_check_names = forge.required_checks(repo, branch).await?;
    let issue_form_count = forge.count_issue_forms(repo, branch).await?;
    let instruction_files = match &listing {
        Some(listing) => read_instruction_files(repo, forge, listing, branch)
            .await
            .ok(),
        None => None,
    };
    Ok(SourceFacts {
        default_branch,
        branch_protected,
        required_check_names,
        has_agents_file,
        agents_file,
        issue_form_count,
        instruction_files,
        paths: listing.map(|listing| listing.paths),
    })
}

async fn save_instruction_files(
    conn: &mut PgConnection,
    source: &SourceRow,
    found: &InstructionFiles,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM repo_instruction_files WHERE workspace_id = $1 AND product_id = $2 AND repo = $3",
    )
    .bind(source.workspace)
    .bind(source.product)
    .bind(&source.repo)
    .execute(&mut *conn)
    .await?;
    for file in &found.files {
        sqlx::query(
            "INSERT INTO repo_instruction_files (workspace_id, product_id, repo, path, lines, chars, commit, synced_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(source.workspace)
        .bind(source.product)
        .bind(&source.repo)
        .bind(&file.path)
        .bind(i64::try_from(file.lines).unwrap_or(i64::MAX))
        .bind(i64::try_from(file.chars).unwrap_or(i64::MAX))
        .bind(&found.commit)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn save_facts(
    conn: &mut PgConnection,
    source: &SourceRow,
    facts: &SourceFacts,
    neighbours: &dyn Neighbours,
    now: DateTime<Utc>,
) -> Result<(), MirrorError> {
    sqlx::query(
        "UPDATE ticket_sources SET
           default_branch = $2,
           branch_protected = $3,
           required_check_names = $4,
           has_agents_file = $5,
           agents_file = $6,
           agents_file_cut = $7,
           issue_form_count = $8,
           facts_at = $9,
           updated_at = now()
         WHERE id = $1",
    )
    .bind(source.id)
    .bind(&facts.default_branch)
    .bind(facts.branch_protected.as_str())
    .bind(Json(&facts.required_check_names))
    .bind(facts.has_agents_file)
    .bind(facts.agents_file.as_ref().map(|file| file.text.as_str()))
    .bind(facts.agents_file.as_ref().is_some_and(|file| file.cut))
    .bind(i64::from(facts.issue_form_count))
    .bind(now)
    .execute(&mut *conn)
    .await?;
    neighbours
        .save_risk_suggestions(conn, source.id, facts.paths.as_deref())
        .await
        .map_err(MirrorError::Outside)?;
    if let Some(found) = &facts.instruction_files {
        save_instruction_files(conn, source, found, now).await?;
    }
    Ok(())
}

/// Reads and stores the facts of the source. A failure keeps the stored facts and comes back as its text.
pub async fn refresh_facts(
    pool: &PgPool,
    source: &SourceRow,
    forge: &dyn ForgeRead,
    neighbours: &dyn Neighbours,
    now: DateTime<Utc>,
) -> Option<String> {
    let saved = async {
        let facts = read_facts(&source.repo, forge).await?;
        let mut conn = pool.acquire().await?;
        save_facts(&mut conn, source, &facts, neighbours, now).await
    };
    saved.await.err().map(|error| error_text(&error))
}
