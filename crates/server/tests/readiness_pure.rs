#![allow(clippy::unwrap_used, clippy::expect_used)]

use bauherr_core::readiness::RiskSuggestion;
use bauherr_server::readiness::suggest::suggest_risk_areas;
use bauherr_server::readiness::workflow::{MAX_VALUES, workflow_of};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn set(name: &str, paths: &[&str]) -> RiskSuggestion {
    RiskSuggestion {
        name: name.to_owned(),
        paths: strings(paths),
    }
}

#[test]
fn risk_areas_come_from_top_and_second_level_directories_named_like_a_risky_area() {
    let tree = strings(&[
        "README.md",
        "src/auth/login.ts",
        "src/auth/session/token.ts",
        "src/ui/button.ts",
        "db/migrations/001.sql",
        "db/migrations/002.sql",
        "infra/main.tf",
        "packages/billing/index.ts",
        "src/lib/deploy/run.ts",
        "src/deep/er/auth/x.ts",
        "docs/author-notes/a.md",
        "my dir/security/x.ts",
    ]);
    assert_eq!(
        suggest_risk_areas(&tree),
        [
            set("auth", &["src/auth/**"]),
            set("billing", &["packages/billing/**"]),
            set("infra", &["infra/**"]),
            set("migrations", &["db/migrations/**"]),
        ]
    );
}

#[test]
fn a_tree_without_risky_directories_suggests_nothing() {
    assert_eq!(
        suggest_risk_areas(&strings(&["README.md", "src/app/main.ts"])),
        []
    );
    assert_eq!(suggest_risk_areas(&[]), []);
}

#[test]
fn directories_of_one_name_merge_into_one_set() {
    assert_eq!(
        suggest_risk_areas(&strings(&["auth/a.ts", "src/auth/b.ts"])),
        [set("auth", &["auth/**", "src/auth/**"])]
    );
}

#[test]
fn author_is_no_auth_area_but_authz_and_a_capital_are() {
    let tree = strings(&[
        "Authz/a.ts",
        "authorize/b.ts",
        "AUTHOR/c.ts",
        "1deploy/d.ts",
    ]);
    assert_eq!(suggest_risk_areas(&tree), [set("authz", &["Authz/**"])]);
}

#[test]
fn at_most_eight_areas_are_suggested_by_name() {
    let names = [
        "security",
        "permissions",
        "payments",
        "billing",
        "migrations",
        "infra",
        "deploy",
        "auth",
        "authn",
    ];
    let tree: Vec<String> = names.iter().map(|name| format!("{name}/x.ts")).collect();
    let found = suggest_risk_areas(&tree);
    assert_eq!(found.len(), 8);
    assert_eq!(found[0].name, "auth");
    assert!(found.iter().all(|found| found.name != "security"));
}

const JOB: &str = "\njobs:\n  deploy:\n    environment: staging\n";

fn staging_on(source: &str) -> bool {
    workflow_of("w.yml", source, "main")
        .unwrap()
        .staging_on_default
}

#[test]
fn a_github_staging_job_reads_its_trigger() {
    let cases = [
        (
            "push in the map form without a filter",
            format!("on:\n  push:{JOB}"),
            true,
        ),
        ("push in the string form", format!("on: push{JOB}"), true),
        (
            "push in the list form",
            format!("on: [pull_request, push]{JOB}"),
            true,
        ),
        (
            "push to a branch filter that includes the default branch",
            format!("on:\n  push:\n    branches: [main]{JOB}"),
            true,
        ),
        (
            "only workflow_dispatch",
            format!("on:\n  workflow_dispatch:{JOB}"),
            false,
        ),
        (
            "push to another branch only",
            format!("on:\n  push:\n    branches: [develop]{JOB}"),
            false,
        ),
        (
            "push that ignores the default branch",
            format!("on:\n  push:\n    branches-ignore: [main]{JOB}"),
            false,
        ),
        ("no trigger at all", JOB.trim_start().to_owned(), false),
    ];
    for (name, source, expected) in cases {
        assert_eq!(staging_on(&source), expected, "{name}");
    }
}

#[test]
fn a_gitlab_staging_job_reads_its_trigger() {
    let rule = |condition: &str, extra: &str| {
        let extra = if extra.is_empty() {
            String::new()
        } else {
            format!("      {extra}\n")
        };
        format!("deploy:\n  environment: staging\n  rules:\n    - if: {condition}\n{extra}")
    };
    let cases = [
        (
            "a plain job",
            "deploy:\n  environment: staging\n".to_owned(),
            true,
        ),
        (
            "a manual job",
            "deploy:\n  environment: staging\n  when: manual\n".to_owned(),
            false,
        ),
        (
            "only on the default branch",
            "deploy:\n  environment: staging\n  only: [main]\n".to_owned(),
            true,
        ),
        (
            "only on another branch",
            "deploy:\n  environment: staging\n  only: [develop]\n".to_owned(),
            false,
        ),
        (
            "a rule for the default branch",
            rule("$CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH", ""),
            true,
        ),
        (
            "a manual rule",
            rule("$CI_COMMIT_BRANCH == \"main\"", "when: manual"),
            false,
        ),
        (
            "a rule for another branch",
            rule("$CI_COMMIT_BRANCH == \"develop\"", ""),
            false,
        ),
    ];
    for (name, source, expected) in cases {
        assert_eq!(staging_on(&source), expected, "{name}");
    }
}

#[test]
fn environments_and_inputs_of_every_document_are_collected() {
    let source = "on:\n  workflow_dispatch:\n    inputs:\n      version:\n        required: true\n\
                  jobs:\n  deploy:\n    environment:\n      name: production\n    variables:\n      TAG: x\n\
                  ---\nspec:\n  inputs:\n    sha: {}\n";
    let workflow = workflow_of(".gitlab-ci.yml", source, "main").unwrap();
    assert_eq!(workflow.environments, ["production"]);
    assert_eq!(workflow.inputs, ["version", "TAG", "sha"]);
    assert!(!workflow.staging_on_default);
}

#[test]
fn a_file_that_is_no_yaml_is_an_error_and_an_empty_one_has_nothing() {
    assert!(workflow_of("w.yml", "a: [", "main").is_err());
    let empty = workflow_of("w.yml", "", "main").unwrap();
    assert!(empty.environments.is_empty() && !empty.staging_on_default);
}

#[test]
fn a_file_whose_aliases_multiply_into_too_many_values_is_refused() {
    let repeated = |item: &str| item.repeat(1000);
    let bomb = format!("a: &a [{}]\nb: [{}]\n", repeated("x,"), repeated("*a,"));
    assert!(bomb.len() < 6000);
    let error = workflow_of("w.yml", &bomb, "main").unwrap_err();
    assert!(error.to_string().contains("too many values"), "{error}");

    let documents = "---\n".repeat(MAX_VALUES + 1);
    assert!(workflow_of("w.yml", &documents, "main").is_err());
}

#[test]
fn anchors_tags_and_a_key_written_twice_still_read() {
    let source = "staging:\n  environment: &env staging\n  rules: !reference [.rules, rules]\n\
                  again:\n  environment: *env\n  when: manual\n\
                  again:\n  environment: production\n  variables:\n    TAG: x\n";
    let workflow = workflow_of(".gitlab-ci.yml", source, "main").unwrap();
    assert_eq!(workflow.environments, ["staging", "production"]);
    assert_eq!(workflow.inputs, ["TAG"]);
    assert!(workflow.staging_on_default);
}
