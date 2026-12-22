use std::cmp::Ordering;

use bauherr_core::insights::range::{compare_versions, highest_version_tag};
use bauherr_core::releases::forge_text::{forge_text, nothing_visible};
use bauherr_core::releases::notes::NoteItem;
use bauherr_core::releases::run_steps::{
    ReleaseRun, RunOption, RunState, StepId, is_published, new_steps, question_of, step_label,
};
use bauherr_core::releases::version::{Bump, ChangeFacts, bump_of, next_version, valid_version};
use serde_json::{Value, json};

use crate::support::{strings, vectors};

fn bump_name(bump: Bump) -> &'static str {
    match bump {
        Bump::Major => "major",
        Bump::Minor => "minor",
        Bump::Patch => "patch",
    }
}

fn change_facts(value: &Value) -> ChangeFacts {
    ChangeFacts {
        bug: value["bug"].as_bool().unwrap(),
        tags: strings(&value["tags"]),
        breaking: value["breaking"].as_bool().unwrap(),
    }
}

#[test]
fn bump_follows_breaking_then_visible_features() {
    for row in vectors("bump") {
        let facts: Vec<ChangeFacts> = row["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(change_facts)
            .collect();
        assert_eq!(bump_name(bump_of(&facts)), row["bump"], "{}", row["input"]);
    }
}

#[test]
fn next_version_answers_like_the_typescript() {
    for row in vectors("next_version") {
        let bump = match row["bump"].as_str().unwrap() {
            "major" => Bump::Major,
            "minor" => Bump::Minor,
            _ => Bump::Patch,
        };
        let next = next_version(&strings(&row["tags"]), bump, &strings(&row["used"]));
        assert_eq!(next.as_deref(), row["next"].as_str(), "{row}");
    }
}

#[test]
fn owner_versions_are_checked_like_the_typescript() {
    for row in vectors("valid_version") {
        let name = row["name"].as_str().unwrap();
        assert_eq!(
            valid_version(name, &strings(&row["tags"])),
            row["valid"],
            "{row}"
        );
    }
}

#[test]
fn version_tags_compare_like_the_typescript() {
    for row in vectors("compare") {
        let (a, b) = (row["a"].as_str().unwrap(), row["b"].as_str().unwrap());
        match compare_versions(a, b) {
            Ok(order) => {
                let sign = match order {
                    Ordering::Less => -1,
                    Ordering::Equal => 0,
                    Ordering::Greater => 1,
                };
                assert_eq!(json!(sign), row["order"], "{row}");
            }
            Err(error) => assert_eq!(error.to_string(), row["error"].as_str().unwrap(), "{row}"),
        }
    }
}

#[test]
fn highest_tag_is_the_first_of_the_highest() {
    for row in vectors("highest") {
        let tags = strings(&row["tags"]);
        assert_eq!(
            highest_version_tag(&tags).map(String::as_str),
            row["highest"].as_str(),
            "{row}"
        );
    }
}

fn items_of(value: &Value) -> Vec<NoteItem> {
    serde_json::from_value(value.clone()).unwrap()
}

fn identity(text: &str) -> String {
    text.to_owned()
}

#[test]
fn forge_text_answers_like_the_typescript() {
    for row in vectors("forge_text") {
        let internal = usize::try_from(row["internal"].as_u64().unwrap()).unwrap();
        let text = forge_text(
            &items_of(&row["items"]),
            internal,
            row["link"].as_str().unwrap(),
            &identity,
        );
        assert_eq!(text, row["text"].as_str().unwrap(), "{row}");
    }
}

#[test]
fn nothing_visible_counts_internal_changes() {
    assert_eq!(
        nothing_visible(0),
        "Nothing visible to users in this version."
    );
    assert_eq!(
        nothing_visible(1),
        "Nothing visible to users in this version; 1 internal change not listed."
    );
    assert_eq!(
        nothing_visible(2),
        "Nothing visible to users in this version; 2 internal changes not listed."
    );
}

#[test]
fn forge_text_passes_every_text_through_the_inert_filter() {
    let items = items_of(&json!([{
        "id": "x", "kind": "new", "area": "Tickets", "title": "Plans", "text": "Thanks @someone",
        "tickets": [1], "edited": true, "added": false, "removed": false
    }]));
    let text = forge_text(&items, 0, "https://bauherr.example/releases", &|text| {
        text.replace('@', "@\u{200b}")
    });
    assert_eq!(
        text,
        "## ✨ New and improved\n\n- **Plans** (🎫 Tickets): Thanks @\u{200b}someone\n\n[Read the full release notes in Bauherr](https://bauherr.example/releases)"
    );
}

fn run_of(value: &Value) -> ReleaseRun {
    let steps = new_steps()
        .into_iter()
        .map(|mut step| {
            if step.id == StepId::Publish && value["steps"][0]["status"] == "done" {
                step.status = bauherr_core::releases::run_steps::StepStatus::Done;
            }
            step
        })
        .collect();
    ReleaseRun {
        id: 1,
        workspace: 1,
        product: 1,
        version: value["version"].as_str().unwrap().to_owned(),
        sha: value["sha"].as_str().unwrap().to_owned(),
        state: RunState::from_word(value["state"].as_str().unwrap()).unwrap(),
        steps,
        body: String::new(),
        tickets: vec![],
        forge_release: None,
        failure: value["failure"].as_str().map(str::to_owned),
    }
}

#[test]
fn a_failed_run_asks_what_to_do() {
    for row in vectors("questions") {
        let run = run_of(&row["run"]);
        match question_of(&run) {
            None => assert!(row["question"].is_null(), "{row}"),
            Some(question) => {
                assert_eq!(question.text, row["question"]["text"].as_str().unwrap());
                let options: Vec<&str> = question
                    .options
                    .iter()
                    .map(|option| option.as_str())
                    .collect();
                assert_eq!(json!(options), row["question"]["options"], "{row}");
            }
        }
    }
    assert!(!is_published(&new_steps()));
    assert_eq!(
        [RunOption::CheckAgain, RunOption::ReleaseFixedLater].map(RunOption::as_str),
        ["check-again", "release-fixed-later"]
    );
}

#[test]
fn step_labels_name_the_build_by_seven_characters() {
    for row in vectors("labels") {
        let id = StepId::from_word(row["id"].as_str().unwrap()).unwrap();
        assert_eq!(
            step_label(id, "v1.0.0", "0123456789abcdef"),
            row["label"].as_str().unwrap()
        );
    }
    assert_eq!(new_steps().len(), 6);
    assert!(
        new_steps()
            .iter()
            .all(|step| step.started.is_none() && step.at.is_none())
    );
}

mod ready {
    use std::collections::HashSet;

    use bauherr_core::releases::ready::{
        DoneRun, ReleaseMode, change_facts, is_breaking, is_visible, refusal_of, tags_of_product,
    };
    use bauherr_core::releases::run_steps::TicketRef;
    use serde_json::json;

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn breaking_by_title_or_label() {
        for (title, labels, breaking) in [
            (Some("feat!: x"), vec![], true),
            (Some("Fix(core)!: x"), vec![], true),
            (Some("feat(a)(b)!: x"), vec![], false),
            (Some("feat: x"), vec![], false),
            (Some("!: x"), vec![], false),
            (Some("feat !: x"), vec![], false),
            (Some("feat(scope: x)!: y"), vec![], true),
            (None, vec!["Breaking"], true),
            (None, vec!["breaking change"], false),
        ] {
            let labels = strings(&labels);
            assert_eq!(
                is_breaking(title, &labels),
                breaking,
                "{title:?} {labels:?}"
            );
        }
    }

    #[test]
    fn change_facts_read_the_record() {
        let data = json!({"type": "bug", "result": {"changes": [{"tag": "visible"}, {"tag": "internal"}]}});
        let facts = change_facts(Some(&data), true);
        assert!(facts.bug && facts.breaking);
        assert_eq!(facts.tags, ["visible", "internal"]);
        assert!(is_visible(&data));
        let broken = change_facts(Some(&json!({"result": {"changes": [{"tag": 1}]}})), false);
        assert!(!broken.bug && broken.tags.is_empty());
        assert!(!is_visible(&json!({"result": null})));
        assert!(change_facts(None, false).tags.is_empty());
    }

    #[test]
    fn a_finished_release_counts_as_the_last_one_at_once() {
        let done = [
            DoneRun {
                version: "v0.7.0".to_owned(),
                tickets: vec![TicketRef {
                    record_id: 5,
                    number: 50,
                }],
            },
            DoneRun {
                version: "v0.6.0".to_owned(),
                tickets: vec![TicketRef {
                    record_id: 4,
                    number: 40,
                }],
            },
        ];
        let tags = tags_of_product(
            &strings(&["v0.6.0", "v0.7.0-rc.1"]),
            &strings(&["v0.7.0-rc.1"]),
            &done,
            &strings(&["v0.5.0", "v0.7.0"]),
        );
        assert_eq!(tags.proposal, ["v0.6.0", "v0.7.0"]);
        assert_eq!(tags.taken, ["v0.6.0", "v0.7.0", "v0.7.0-rc.1", "v0.5.0"]);
        assert_eq!(tags.released, HashSet::from([5]));
    }

    #[test]
    fn the_first_reason_that_applies_refuses() {
        let mode = |direct, blocked| Some(ReleaseMode { direct, blocked });
        let said = |open, product, count, sha| refusal_of(open, product, count, sha);
        assert_eq!(
            said(Some("v1.0.0"), None, 0, None).unwrap(),
            "Releasing v1.0.0 is not finished yet."
        );
        assert_eq!(
            said(None, None, 3, Some("s")).unwrap(),
            "This product is not found."
        );
        assert_eq!(
            said(None, mode(true, true), 0, None).unwrap(),
            "This product releases without the factory."
        );
        assert_eq!(
            said(None, mode(false, true), 0, None).unwrap(),
            "The repository has release gaps. Fix them in the product settings first."
        );
        assert_eq!(
            said(None, mode(false, false), 0, None).unwrap(),
            "Nothing was merged since the last version."
        );
        assert_eq!(
            said(None, mode(false, false), 1, None).unwrap(),
            "Staging reports no deployment, so there is no build to release."
        );
        assert_eq!(said(None, mode(false, false), 1, Some("sha")), None);
    }
}
