use bauherr_core::events::AppEvent;
use bauherr_core::lifecycle::auto_accept::{
    AutoAcceptFacts, History, ResultGate, auto_accepted_of, is_early_blocked, is_outsider,
    result_gate,
};
use bauherr_core::lifecycle::deploy::{
    commit_checks_url, deploy_overdue, names_of, starts_deploy_wait,
};
use bauherr_core::lifecycle::gate::{GateFacts, gate, review_gate};
use bauherr_core::lifecycle::pairs::{Pair, Shot, pair_problems, pairs_of, screen_of};
use bauherr_core::record::schema::{Door, Finding, TicketRecord};
use bauherr_core::stages::{ModuleKey, Problem, StageResult, parse_result};
use bauherr_core::state::Checks;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::support::{arg, briefed, out, replay, samples, text, vectors};

fn outcome(refusals: &[Problem]) -> Value {
    if refusals.is_empty() {
        json!({ "out": { "accepted": true } })
    } else {
        json!({ "out": { "accepted": false, "refusals": refusals } })
    }
}

/// The TypeScript tests hand the gate a blank evidence pointer, which no read result holds: the
/// result is read with a stand-in and the blank is put back on the typed findings.
fn read_keeping_blank_pointers(key: ModuleKey, mut raw: Value) -> (StageResult, Vec<Finding>) {
    let mut blanks = Vec::new();
    for (index, finding) in raw["findings"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        let pointer = &mut finding["evidence"]["pointer"];
        if pointer.as_str().unwrap().trim().is_empty() {
            blanks.push((index, pointer.as_str().unwrap().to_owned()));
            *pointer = json!("stand-in");
        }
    }
    let result = parse_result(key, &raw).unwrap();
    let mut findings = match &result {
        StageResult::Verify(result) => result.findings.clone(),
        StageResult::Review(result) => result.findings.clone(),
        other => panic!("{other:?}"),
    };
    for (index, blank) in blanks {
        findings[index].evidence.pointer = blank;
    }
    (result, findings)
}

#[test]
fn gates_verdicts_with_the_same_refusals() {
    let part = |row: &Value, key: &str| row["args"][0][key].clone();
    replay("gate", |row| {
        let record: TicketRecord = serde_json::from_value(part(row, "record")).unwrap();
        let facts: GateFacts = serde_json::from_value(part(row, "facts")).unwrap();
        match read_keeping_blank_pointers(ModuleKey::Verify, part(row, "result")) {
            (StageResult::Verify(mut result), findings) => {
                result.findings = findings;
                outcome(&gate(&result, &record, &facts))
            }
            other => panic!("{other:?}"),
        }
    });
    replay("reviewGate", |row| {
        let facts: GateFacts = serde_json::from_value(part(row, "facts")).unwrap();
        match read_keeping_blank_pointers(ModuleKey::Review, part(row, "result")) {
            (StageResult::Review(mut result), findings) => {
                result.findings = findings;
                outcome(&review_gate(&result, &facts))
            }
            other => panic!("{other:?}"),
        }
    });
}

#[test]
fn pairs_before_and_after_pictures() {
    replay("pairsOf", |row| {
        out(pairs_of(
            &arg::<Vec<String>>(row, 0),
            &arg::<Vec<Shot>>(row, 1),
        ))
    });
    replay("pairProblems", |row| {
        out(pair_problems(&arg::<Vec<Pair>>(row, 0), &text(row, 1)))
    });
    replay("screenOf", |row| out(screen_of(&text(row, 0))));
}

fn facts(value: &Value) -> AutoAcceptFacts {
    let count = |value: &Value| usize::try_from(value.as_u64().unwrap()).unwrap();
    let flag = |key: &str| value[key].as_bool().unwrap();
    AutoAcceptFacts {
        max_send_back: value["maxSendBack"].as_f64().unwrap(),
        door: value["door"]
            .as_str()
            .map(|door| Door::from_word(door).unwrap()),
        criteria_met: value["criteria"]["met"].as_i64().unwrap(),
        criteria_total: value["criteria"]["total"].as_i64().unwrap(),
        dropped: count(&value["dropped"]),
        overridden: flag("overridden"),
        checks: Checks::from_word(value["checks"].as_str().unwrap()).unwrap(),
        required_checks: count(&value["requiredChecks"]),
        outsider: flag("outsider"),
        open_pictures: count(&value["openPictures"]),
        needs_owner: flag("needsOwner"),
        history: value["history"].as_object().map(|history| History {
            done: history["done"].as_i64().unwrap(),
            sent_back: history["sentBack"].as_i64().unwrap(),
        }),
    }
}

#[test]
fn accepts_a_result_alone_only_on_the_facts_typescript_accepts() {
    replay("autoAcceptedOf", |row| {
        out(auto_accepted_of(&facts(&row["args"][0])))
    });
    let good = facts(&vectors("autoAcceptedOf")[0]["args"][0]);
    assert!(auto_accepted_of(&good).is_some());
    let early: [fn(&mut AutoAcceptFacts); 9] = [
        |f| f.outsider = true,
        |f| f.door = Some(Door::OneWay),
        |f| f.door = None,
        |f| f.required_checks = 0,
        |f| f.criteria_met -= 1,
        |f| f.overridden = true,
        |f| f.dropped = 1,
        |f| f.checks = Checks::Pending,
        |f| f.open_pictures = 1,
    ];
    assert!(!is_early_blocked(&good));
    for (index, change) in early.into_iter().enumerate() {
        let mut blocked = good.clone();
        change(&mut blocked);
        assert!(is_early_blocked(&blocked), "change {index}");
        assert_eq!(auto_accepted_of(&blocked), None, "change {index}");
    }
    let late = AutoAcceptFacts {
        history: Some(History {
            done: 10,
            sent_back: 2,
        }),
        ..good.clone()
    };
    assert!(!is_early_blocked(&late));
    assert_eq!(auto_accepted_of(&late), None);
    assert_eq!(
        auto_accepted_of(&AutoAcceptFacts {
            history: None,
            ..good
        }),
        None
    );
}

#[test]
fn holds_a_result_for_open_parts_before_it_accepts_or_asks() {
    let auto = auto_accepted_of(&facts(&vectors("autoAcceptedOf")[0]["args"][0])).unwrap();
    let waiting = |reason: &str| ResultGate::Parts {
        reason: reason.to_owned(),
    };
    let table = [
        (vec![4, 9], Some(&auto), waiting("Waiting for parts #4, #9")),
        (vec![4], None, waiting("Waiting for parts #4")),
        (vec![], Some(&auto), ResultGate::Accepted),
        (vec![], None, ResultGate::Raise),
    ];
    for (open, auto, want) in table {
        assert_eq!(result_gate(&open, auto), want, "{open:?}");
    }
}

#[test]
fn knows_an_outsider() {
    let record = briefed();
    let mut source = record.source;
    assert!(!is_outsider(&source));
    source.alert = Some("a1".to_owned());
    assert!(is_outsider(&source));
    source.alert = None;
    source.external = true;
    assert!(is_outsider(&source));
}

#[test]
fn waits_for_the_deploy_like_typescript() {
    replay("namesOf", |row| out(names_of(row["args"][0].as_str())));
    replay("commitChecksUrl", |row| {
        out(commit_checks_url(
            &text(row, 0),
            &text(row, 1),
            &text(row, 2),
        ))
    });
    replay("deployOverdue", |row| {
        let at = |index: usize| text(row, index).parse::<DateTime<Utc>>().unwrap();
        out(deploy_overdue(at(0), at(1), arg(row, 2)))
    });
    let starting: Vec<String> = samples()
        .iter()
        .filter(|event| starts_deploy_wait(event))
        .map(|event| event.kind().to_string())
        .collect();
    assert_eq!(starting, ["ship.merged", "result.accepted"]);
    assert!(starts_deploy_wait(&AppEvent::QuestionAnswered {
        option: "check-again".to_owned()
    }));
    assert!(!starts_deploy_wait(&AppEvent::QuestionAnswered {
        option: "continue".to_owned()
    }));
}
