use bauherr_core::events::Stage;
use bauherr_core::readiness::{
    Change, CheckId, Finding, Fix, HELD_UP_DAYS, NOT_STARTED_AFTER_MS, RELEASE_CHECK_IDS,
    ReadinessFacts, SettingTarget, Status, Stay, agents_file, branch_protection, check_id_of,
    checks_not_started, ci_runs, describe_change, evaluate, format_path_sets, held_up, issue_forms,
    names_test_command, parse_path_sets, proposed_change, release_blocked, required_checks,
    risk_areas, sessions, setting_data,
};
use serde_json::{Value, json};

use crate::support::{answer, from, same, to_json, vectors};

fn section(file: &str, name: &str) -> Vec<Value> {
    vectors(file)
        .into_iter()
        .find_map(|group| group.get(name).and_then(|rows| rows.as_array().cloned()))
        .unwrap()
}

#[test]
fn evaluates_every_check_like_the_typescript() {
    for row in vectors("readiness") {
        let facts: ReadinessFacts = from(&row["facts"]);
        let found = evaluate(&facts);
        same(&to_json(&found), &row["evaluate"], &row["facts"]);
        assert_eq!(
            release_blocked(&found),
            row["blocked"].as_bool().unwrap(),
            "{}",
            row["facts"]
        );
        let singles = &row["singles"];
        let each: [(&str, Value); 8] = [
            ("requiredChecks", to_json(&required_checks(&facts))),
            ("ciRuns", to_json(&ci_runs(&facts))),
            ("riskAreas", to_json(&risk_areas(&facts))),
            ("agentsFile", to_json(&agents_file(&facts))),
            ("issueForms", to_json(&issue_forms(&facts))),
            ("sessions", to_json(&sessions(&facts))),
            ("branchProtection", to_json(&branch_protection(&facts))),
            ("checksNotStarted", to_json(&checks_not_started(&facts))),
        ];
        for (name, got) in each {
            same(
                &got,
                &singles[name],
                &json!({ "check": name, "facts": row["facts"] }),
            );
        }
    }
}

fn facts(change: impl FnOnce(&mut Value)) -> ReadinessFacts {
    let mut value = vectors("readiness")[0]["facts"].clone();
    change(&mut value);
    from(&value)
}

#[test]
fn proposes_to_require_the_checks_seen_on_the_pull_requests() {
    let found = required_checks(&facts(|f| f["requiredChecks"] = json!([])));
    assert_eq!(
        (found.status, found.title.as_str()),
        (Status::Gap, "No required checks")
    );
    assert!(found.detail.contains("lint, test"));
    assert_eq!(
        found.fix,
        Some(Fix::Setting {
            label: "Require these 2".to_owned(),
            change: Change::RequiredChecks {
                names: vec!["lint".to_owned(), "test".to_owned()]
            },
        })
    );
}

#[test]
fn lists_the_checks_in_the_order_of_the_screen_without_duplicates() {
    let ids: Vec<CheckId> = evaluate(&facts(|_| {})).iter().map(|f| f.id).collect();
    let words: Vec<&str> = ids.iter().map(|id| id.as_str()).collect();
    assert_eq!(
        words,
        [
            "required-checks",
            "ci-runs",
            "risk-areas",
            "agents-file",
            "issue-forms",
            "sessions",
            "branch-protection",
            "checks-not-started"
        ]
    );
}

#[test]
fn leaves_the_session_check_out_for_a_runner_product_and_release_gaps_for_direct_merges() {
    let runner = facts(|f| f["executor"] = json!("runner"));
    assert!(sessions(&runner).is_none());
    assert!(!evaluate(&runner).iter().any(|f| f.id == CheckId::Sessions));
    assert!(
        !evaluate(&facts(|_| {}))
            .iter()
            .any(|f| RELEASE_CHECK_IDS.contains(&f.id))
    );
}

#[test]
fn blocks_the_release_until_the_facts_are_read_and_ready() {
    let unread = evaluate(&facts(|f| f["releaseMode"] = json!("factory")));
    let release: Vec<&Finding> = unread
        .iter()
        .filter(|f| RELEASE_CHECK_IDS.contains(&f.id))
        .collect();
    assert_eq!(release.len(), 7);
    assert!(release.iter().all(|f| f.status == Status::Unknown));
    assert!(release_blocked(&unread));
}

#[test]
fn reads_a_code_span_or_a_line_in_a_code_block_as_the_test_command() {
    for row in section("readiness_text", "agents") {
        let text = row["text"].as_str().unwrap();
        assert_eq!(
            names_test_command(text),
            row["out"].as_bool().unwrap(),
            "{text:?}"
        );
    }
    assert!(names_test_command("Run `pnpm test` before a push."));
    assert!(!names_test_command(
        "We test a lot.\n```bash\npnpm build\n```"
    ));
}

#[test]
fn writes_the_new_value_of_a_setting_like_the_typescript() {
    for row in section("readiness_text", "settings") {
        let change: Change = from(&row["change"]);
        let target = SettingTarget {
            path_sets: from(&row["target"]["pathSets"]),
            risk_areas: from(&row["target"]["riskAreas"]),
        };
        assert_eq!(
            describe_change(&change),
            row["described"].as_str().unwrap(),
            "{row}"
        );
        let got = match setting_data(&change, &target) {
            bauherr_core::readiness::SettingData::RequiredChecks(names) => {
                json!({ "requiredChecks": names })
            }
            bauherr_core::readiness::SettingData::RiskAreas {
                path_sets,
                risk_areas,
            } => {
                json!({ "pathSets": path_sets, "riskAreas": risk_areas })
            }
        };
        same(&got, &row["out"], &row);
    }
}

#[test]
fn refuses_an_unknown_check_and_a_gap_that_is_gone() {
    assert_eq!(check_id_of("ci-runs").unwrap(), CheckId::CiRuns);
    assert_eq!(
        check_id_of("nonsense").unwrap_err().to_string(),
        "Unknown readiness check: reload the page."
    );
    let found = required_checks(&facts(|f| f["requiredChecks"] = json!([])));
    assert!(matches!(
        proposed_change(Some(&found)),
        Ok(Change::RequiredChecks { .. })
    ));
    let ready = required_checks(&facts(|_| {}));
    for gone in [Some(&ready), Some(&ci_runs(&facts(|_| {}))), None] {
        assert_eq!(
            proposed_change(gone).unwrap_err().to_string(),
            "This gap is gone or has no proposal any more: reload the page."
        );
    }
}

#[test]
fn reads_and_writes_path_sets_like_the_typescript() {
    for row in vectors("path_sets") {
        let text = row["text"].as_str().unwrap();
        let parsed = parse_path_sets(text);
        same(&answer(parsed.clone()), &row["parsed"], &row);
        same(
            &answer(parsed.map(|sets| format_path_sets(&sets))),
            &row["formatted"],
            &row,
        );
    }
}

#[test]
fn counts_the_wait_on_checks_of_more_than_an_hour_and_the_time_queued() {
    assert_eq!((NOT_STARTED_AFTER_MS, HELD_UP_DAYS), (3_600_000, 30));
    for row in vectors("held_up") {
        let tickets: Vec<Vec<Stay>> = row["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stays| {
                stays
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|stay| Stay {
                        stage: from::<Stage>(&stay["stage"]),
                        ci: stay["split"]["ci"].as_f64().unwrap(),
                        queued: stay["split"]["queued"].as_f64().unwrap(),
                    })
                    .collect()
            })
            .collect();
        let found = held_up(&tickets);
        let got = json!({
            "tickets": found.tickets,
            "seconds": found.seconds,
            "checks": { "tickets": found.checks.tickets, "seconds": found.checks.seconds },
            "queued": { "tickets": found.queued.tickets, "seconds": found.queued.seconds },
        });
        same(&got, &row["out"], &row["tickets"]);
    }
}
