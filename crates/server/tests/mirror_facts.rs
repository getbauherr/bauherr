#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use bauherr_forge::ForgeError;
use bauherr_forge::fake::{Failure, Op};
use bauherr_server::mirror::SyncResult;
use bauherr_server::mirror::facts::{AGENTS_FILE_MAX, cut_agents_file, is_instruction_path};
use chrono::TimeDelta;
use common::REPO;
use mirror_support::Mirror;
use serde_json::{Value, json};
use sqlx::PgPool;

const HOUR: TimeDelta = TimeDelta::hours(1);
const DAY: TimeDelta = TimeDelta::hours(24);
const FACT_CALLS: [Op; 5] = [
    Op::GetRepository,
    Op::IsBranchProtected,
    Op::RequiredChecks,
    Op::FileExists,
    Op::CountIssueForms,
];

async fn prepared(pool: PgPool) -> Mirror {
    let m = Mirror::new(pool).await;
    m.forge().set_branch_protected(REPO, Some(true));
    let required = vec!["ci".to_owned(), "lint".to_owned()];
    m.forge().set_required_checks(REPO, required);
    commit(&m, "AGENTS.md", "rules");
    commit(&m, ".github/ISSUE_TEMPLATE/bug.yml", "x");
    commit(&m, ".github/ISSUE_TEMPLATE/config.yml", "x");
    commit(&m, ".github/ISSUE_TEMPLATE/idea.yaml", "x");
    m
}

fn commit(m: &Mirror, path: &str, content: &str) {
    m.forge().commit(REPO, "main", path, content).unwrap();
}

fn facts_fail(m: &Mirror, op: Op, message: &str) {
    m.forge().fail(Failure {
        op,
        error: ForgeError::Rejected {
            message: message.to_owned(),
            status: 422,
        },
        repo: None,
        number: None,
        times: None,
        after_effect: false,
    });
}

async fn facts(m: &Mirror, keys: &[&str]) -> Value {
    let source = m.source(m.world.source).await;
    keys.iter().map(|key| (*key, source[key].clone())).collect()
}

fn fact_calls(m: &Mirror) -> usize {
    let calls = m.forge().calls();
    calls
        .iter()
        .filter(|call| FACT_CALLS.contains(&call.op))
        .count()
}

const SYNCED: SyncResult = SyncResult {
    synced: 1,
    failed: 0,
    paused: 0,
};

#[sqlx::test]
async fn the_facts_are_stored_when_the_source_is_first_synced(pool: PgPool) {
    let m = prepared(pool).await;

    m.sync().await;

    let keys = [
        "default_branch",
        "branch_protected",
        "required_check_names",
        "has_agents_file",
        "issue_form_count",
        "agents_file",
        "agents_file_cut",
        "facts_at",
    ];
    assert_eq!(
        facts(&m, &keys).await,
        json!({
            "default_branch": "main", "branch_protected": "yes", "required_check_names": ["ci", "lint"],
            "has_agents_file": true, "issue_form_count": 2, "agents_file": "rules",
            "agents_file_cut": false, "facts_at": "2026-11-19T10:00:00+00:00",
        })
    );
    let listed = m.neighbours.suggested.lock().unwrap().clone();
    assert_eq!(listed.len(), 1);
    assert!(
        listed[0]
            .as_ref()
            .unwrap()
            .contains(&"AGENTS.md".to_owned())
    );
}

#[sqlx::test]
async fn a_long_agents_file_is_cut_at_a_line_break_and_flagged(pool: PgPool) {
    let m = prepared(pool).await;
    commit(&m, "AGENTS.md", &format!("{}tail", "line\n".repeat(3000)));

    m.sync().await;

    let source = m.source(m.world.source).await;
    let text = source["agents_file"].as_str().unwrap();
    assert_eq!(source["agents_file_cut"], json!(true));
    assert_eq!(text.len(), AGENTS_FILE_MAX - 1);
    assert!(text.ends_with("line"));
}

#[test]
fn an_agents_file_is_cut_only_beyond_the_limit_and_whole_when_it_has_no_line_break() {
    let fits = "x".repeat(AGENTS_FILE_MAX);
    assert_eq!(
        (
            cut_agents_file(&fits).text.len(),
            cut_agents_file(&fits).cut
        ),
        (AGENTS_FILE_MAX, false)
    );
    let long = "x".repeat(AGENTS_FILE_MAX + 1);
    assert_eq!(
        (
            cut_agents_file(&long).text.len(),
            cut_agents_file(&long).cut
        ),
        (AGENTS_FILE_MAX, true)
    );
}

#[sqlx::test]
async fn a_bare_repository_has_no_protection_and_unknown_when_the_forge_cannot_say(pool: PgPool) {
    let m = Mirror::new(pool).await;
    m.sync().await;
    let keys = [
        "branch_protected",
        "required_check_names",
        "has_agents_file",
        "issue_form_count",
        "agents_file",
        "agents_file_cut",
    ];
    assert_eq!(
        facts(&m, &keys).await,
        json!({
            "branch_protected": "no", "required_check_names": [], "has_agents_file": false,
            "issue_form_count": 0, "agents_file": null, "agents_file_cut": false,
        })
    );

    m.forge().set_branch_protected(REPO, None);
    m.later(DAY + HOUR);
    m.settle().await;

    assert_eq!(
        facts(&m, &["branch_protected"]).await,
        json!({ "branch_protected": "unknown" })
    );
}

#[sqlx::test]
async fn the_facts_are_read_once_a_day_with_five_forge_calls(pool: PgPool) {
    let m = prepared(pool).await;
    m.settle().await;
    m.sync().await;
    let before = fact_calls(&m);
    m.forge().set_branch_protected(REPO, Some(false));
    m.forge().set_required_checks(REPO, Vec::new());

    for _ in 0..4 {
        m.later(HOUR);
        m.sync().await;
    }
    assert_eq!(fact_calls(&m), before);
    let keys = ["branch_protected", "required_check_names"];
    assert_eq!(facts(&m, &keys).await["branch_protected"], json!("yes"));

    m.later(DAY);
    m.sync().await;
    assert_eq!(fact_calls(&m) - before, 5);
    assert_eq!(
        facts(&m, &keys).await,
        json!({ "branch_protected": "no", "required_check_names": [] })
    );
}

#[sqlx::test]
async fn unreadable_facts_keep_the_old_ones_note_the_error_and_still_sync_issues(pool: PgPool) {
    let m = prepared(pool).await;
    m.settle().await;
    m.sync().await;
    let keys = ["branch_protected", "required_check_names", "facts_at"];
    let stored = facts(&m, &keys).await;
    m.issue("later").await;
    m.later(DAY + HOUR);
    facts_fail(&m, Op::IsBranchProtected, "facts denied");

    assert_eq!(m.sync().await, SYNCED);
    assert_eq!(m.numbers(REPO).await, [1]);
    assert_eq!(facts(&m, &keys).await, stored);
    let error = facts(&m, &["last_error"]).await["last_error"].clone();
    assert!(error.as_str().unwrap().contains("facts denied"), "{error}");

    m.forge().clear_failures();
    m.later(HOUR);
    m.sync().await;
    assert_eq!(
        facts(&m, &["last_error"]).await,
        json!({ "last_error": null })
    );
}

#[sqlx::test]
async fn a_failed_first_read_stores_no_facts_but_all_issues(pool: PgPool) {
    let m = prepared(pool).await;
    m.issue("one").await;
    facts_fail(&m, Op::IsBranchProtected, "facts denied");

    m.sync().await;

    assert_eq!(m.numbers(REPO).await, [1]);
    assert_eq!(
        facts(&m, &["branch_protected", "facts_at"]).await,
        json!({ "branch_protected": null, "facts_at": null })
    );
}

#[sqlx::test]
async fn a_sync_error_stays_in_place_of_the_facts_error(pool: PgPool) {
    let m = prepared(pool).await;
    facts_fail(&m, Op::IsBranchProtected, "facts denied");
    facts_fail(&m, Op::PollIssues, "poll failed");

    let result = m.sync().await;

    assert_eq!((result.synced, result.failed), (0, 1));
    assert_eq!(
        facts(&m, &["last_error"]).await,
        json!({ "last_error": "poll failed" })
    );
}

#[test]
fn instruction_paths_are_the_files_agents_are_told_to_read() {
    let cases = [
        ("AGENTS.md", true),
        ("docs/AGENTS.md", true),
        ("CLAUDE.md", true),
        ("docs/CLAUDE.md", true),
        ("MYAGENTS.md", false),
        (".ai/rules/index.md", true),
        (".ai/rules/", false),
        ("x/.ai/rules/index.md", false),
        (".claude/skills/review/SKILL.md", true),
        (".claude/agents/a.md", true),
        (".cursor/rules/style.mdc", true),
        (".github/copilot-instructions.md", true),
        ("docs/.github/copilot-instructions.md", false),
        ("src/index.ts", false),
    ];
    for (path, expected) in cases {
        assert_eq!(is_instruction_path(path), expected, "{path}");
    }
}

#[sqlx::test]
async fn instruction_files_are_stored_with_their_size_and_replaced_per_sync(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let lines = |n: usize| vec!["line"; n].join("\n");
    commit(&m, "AGENTS.md", &lines(10));
    commit(&m, "docs/CLAUDE.md", &format!("{}\n", lines(3)));
    commit(&m, ".cursor/rules/style.mdc", "");
    commit(&m, "src/index.ts", "export {}");
    let stored = async || {
        m.rows(
            "SELECT jsonb_build_array(path, lines, chars) FROM repo_instruction_files
             ORDER BY path COLLATE \"C\"",
        )
        .await
    };

    m.sync().await;
    assert_eq!(
        stored().await,
        [
            json!([".cursor/rules/style.mdc", 0, 0]),
            json!(["AGENTS.md", 10, 49]),
            json!(["docs/CLAUDE.md", 3, 15]),
        ]
    );

    commit(&m, "AGENTS.md", "short");
    m.forge().commit(REPO, "main", "CLAUDE.md", "new").unwrap();
    m.later(DAY + HOUR);
    m.settle().await;
    let paths: Vec<Value> = stored().await.iter().map(|row| row[0].clone()).collect();
    assert_eq!(
        paths,
        [
            json!(".cursor/rules/style.mdc"),
            json!("AGENTS.md"),
            json!("CLAUDE.md"),
            json!("docs/CLAUDE.md"),
        ]
    );
    assert_eq!(stored().await[1], json!(["AGENTS.md", 1, 5]));
}
