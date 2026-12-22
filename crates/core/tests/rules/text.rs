use bauherr_core::events::Stage;
use bauherr_core::record::schema::{Criterion, Finding, TicketRecord};
use bauherr_core::text::disclosure::{
    DISCLOSURE, assert_namespaced, disclosed, hash_body, plan_stage_labels, stage_label,
};
use bauherr_core::text::pull::{pull_description, pull_title};
use bauherr_core::text::review::review_text;
use bauherr_core::text::status::{StatusInput, conflict_note, render_status};
use serde_json::json;

use crate::support::{from, same, strings, vectors};

#[test]
fn renders_the_status_comment_like_the_typescript() {
    for row in vectors("status") {
        let input = &row["input"];
        let record: TicketRecord = from(&input["record"]);
        let stage: Stage = from(&input["stage"]);
        let changed_at = input["changedAt"].as_str();
        let text = render_status(&StatusInput {
            record: &record,
            stage,
            pr: input["pr"].as_i64(),
            changed_at,
            conflict: input["conflict"].as_str(),
        });
        assert_eq!(text, row["text"].as_str().unwrap(), "{input}");
    }
}

#[test]
fn says_what_is_not_there_yet() {
    let record: TicketRecord = from(&vectors("status")[1]["input"]["record"]);
    let text = render_status(&StatusInput {
        record: &record,
        stage: Stage::Build,
        pr: None,
        changed_at: None,
        conflict: None,
    });
    insta::assert_snapshot!(text, @r"
    **Goal:** not written yet

    **Stage:** intake › brief › **build** › verify › ship › done

    **Criteria:** 0 of 0 met

    **Pull request:** none yet

    **Last change:** none yet
    ");
}

#[test]
fn names_the_conflict_in_the_status_and_asks_the_builder_to_rebase() {
    let record: TicketRecord = from(&vectors("status")[3]["input"]["record"]);
    let text = render_status(&StatusInput {
        record: &record,
        stage: Stage::Verify,
        pr: Some(3),
        changed_at: None,
        conflict: Some("main"),
    });
    assert!(text.ends_with("**Waiting on the author:** the branch conflicts with main."));
    assert_eq!(
        conflict_note("main"),
        "The pull request conflicts with main. Rebase onto it, resolve the conflicts, run the checks and \
         submit again. Do not change anything else."
    );
}

#[test]
fn titles_and_describes_the_pull_request_like_the_typescript() {
    for row in vectors("pull") {
        let record: TicketRecord = from(&row["record"]);
        assert_eq!(pull_title(&record), row["title"].as_str().unwrap());
        assert_eq!(
            pull_description(&record),
            row["description"].as_str().unwrap()
        );
    }
}

#[test]
fn describes_a_pull_request_with_goal_criteria_scope_and_closing_line() {
    let record: TicketRecord = from(&vectors("pull")[0]["record"]);
    insta::assert_snapshot!(pull_description(&record), @r"
    ## Goal
    Show the rows

    ## Acceptance criteria
    - criterion 1
    - criterion 2

    ## Out of scope
    - export

    Closes #7
    ");
}

#[test]
fn writes_the_review_comment_like_the_typescript() {
    for row in vectors("review") {
        let findings: Vec<Finding> = from(&row["findings"]);
        let criteria: Vec<Criterion> = from(&row["criteria"]);
        let text = review_text(row["headSha"].as_str().unwrap(), &findings, &criteria);
        assert_eq!(text, row["text"].as_str().unwrap(), "{row}");
    }
}

#[test]
fn lists_open_findings_first_and_then_the_unmet_criteria() {
    let row = &vectors("review")[1];
    let findings: Vec<Finding> = from(&row["findings"]);
    let criteria: Vec<Criterion> = from(&row["criteria"]);
    insta::assert_snapshot!(review_text("abcdef1234", &findings, &criteria), @r"
    Verification of abcdef1 asks for changes:
    - finding f1 (test: tests/f1.test.ts)
    - criterion 2 (partial)
    - criterion 3 (open)
    ");
}

fn section(name: &str) -> serde_json::Value {
    vectors("disclosure")
        .into_iter()
        .find_map(|group| group.get(name).cloned())
        .unwrap()
}

#[test]
fn puts_the_disclosure_line_first_exactly_once() {
    for row in section("disclosed").as_array().unwrap() {
        assert_eq!(
            disclosed(row["body"].as_str().unwrap()),
            row["out"].as_str().unwrap(),
            "{row}"
        );
    }
    assert_eq!(disclosed("hello"), format!("{DISCLOSURE}\n\nhello"));
}

#[test]
fn hashes_a_body_as_sha256_hex() {
    for row in section("hash").as_array().unwrap() {
        assert_eq!(
            hash_body(row["body"].as_str().unwrap()),
            row["out"].as_str().unwrap()
        );
    }
}

#[test]
fn plans_the_stage_labels_like_the_typescript() {
    for row in section("plans").as_array().unwrap() {
        let current = strings(&row["current"]);
        let stage: Stage = from(&row["stage"]);
        let plan = plan_stage_labels(&current, stage);
        same(
            &json!({ "add": plan.add, "remove": plan.remove, "next": plan.next }),
            &row["out"],
            row,
        );
    }
}

#[test]
fn swaps_the_stage_label_and_leaves_every_other_label_alone() {
    let current = strings(&json!([
        "bug",
        "bauherr:stage:intake",
        "bauherr:approved:plan",
        "stage:other"
    ]));
    let plan = plan_stage_labels(&current, Stage::Brief);
    assert_eq!(plan.add, ["bauherr:stage:brief"]);
    assert_eq!(plan.remove, ["bauherr:stage:intake"]);
    assert_eq!(
        plan.next,
        [
            "bug",
            "bauherr:approved:plan",
            "stage:other",
            "bauherr:stage:brief"
        ]
    );
    let only = strings(&json!(["bug", "bauherr:stage:build"]));
    let plan = plan_stage_labels(&only, Stage::Build);
    assert!(plan.add.is_empty() && plan.remove.is_empty());
    assert_eq!(plan.next, only);
}

#[test]
fn refuses_a_label_outside_the_bauherr_namespace() {
    let refused = assert_namespaced(&strings(&json!(["bauherr:stage:build", "bug"]))).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Label bug is not in the bauherr: namespace: Bauherr never touches it."
    );
    assert!(assert_namespaced(&strings(&json!(["bauherr:stage:build"]))).is_ok());
}

#[test]
fn names_the_stage_label() {
    assert_eq!(stage_label("build"), "bauherr:stage:build");
}
