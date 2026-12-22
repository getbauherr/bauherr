use bauherr_core::events::Stage;
use bauherr_core::record::diff::{diff_lines, drift_of};
use bauherr_core::record::drop::{DROP_WRITES, drop_criteria, dropped_by};
use bauherr_core::record::guard::{
    PatchBy, RecordError, RecordPatch, carry_over_verdicts, check_patch, check_writes, patched,
};
use bauherr_core::record::schema::{
    Criterion, CriterionStatus, Finding, RecordField, RecordType, TicketRecord, brief_ready,
    describe_issue, empty_record, merge_findings, parse_record,
};
use serde_json::{Value, json};

use crate::support::{arg, briefed, issues, out, replay, text, thrown, to_json};

fn checked(result: Result<(), RecordError>) -> Value {
    result.map_or_else(|error| thrown(&error), |()| json!({ "out": null }))
}

#[test]
fn reads_records_exactly_like_the_typescript_schema() {
    replay("recordSchema", |row| {
        parse_record(&row["args"][0]).map_or_else(|found| issues(&found), out)
    });
    replay("briefReady", |row| {
        brief_ready(&row["args"][0]).map_or_else(|found| issues(&found), out)
    });
}

#[test]
fn has_the_19_fields_and_an_empty_record_that_reads_back() {
    assert_eq!(RecordField::WORDS.len(), 19);
    let empty = empty_record(briefed().source, RecordType::Chore);
    let stored = empty.to_value();
    assert_eq!(stored.as_object().unwrap().keys().count(), 19);
    assert_eq!(parse_record(&stored).unwrap(), empty);
    assert_eq!(
        serde_json::from_value::<TicketRecord>(stored).unwrap(),
        empty
    );
    let error = serde_json::from_value::<TicketRecord>(json!({ "v": 2 })).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("v: Invalid input: expected 1"),
        "{error}"
    );
    assert_eq!(
        describe_issue(&parse_record(&json!(null)).unwrap_err()),
        "(root): Invalid input: expected object, received null"
    );
    assert_eq!(describe_issue(&[]), "unknown");
}

#[test]
fn guards_criteria_by_the_stage_that_patches() {
    replay("checkPatch", |row| {
        let (current, next, by): (TicketRecord, TicketRecord, PatchBy) =
            (arg(row, 0), arg(row, 1), arg(row, 2));
        checked(check_patch(&current, &next, &by))
    });
    replay("carryOverVerdicts", |row| {
        let (before, after): (Vec<Criterion>, Vec<Criterion>) = (arg(row, 0), arg(row, 1));
        out(carry_over_verdicts(&before, after))
    });
}

#[test]
fn refuses_fields_outside_the_writes() {
    replay("checkWrites", |row| {
        let given = |key: &str| row["args"][0].get(key).is_some();
        let patch = RecordPatch {
            goal: given("goal").then(String::new),
            criteria: given("criteria").then(Vec::new),
            handoff: given("handoff").then(String::new),
            result: given("result").then_some(None),
            ..RecordPatch::default()
        };
        let writes: Vec<String> = arg(row, 1);
        let writes: Vec<RecordField> = writes
            .iter()
            .map(|word| RecordField::from_word(word).unwrap())
            .collect();
        checked(check_writes(&patch, &writes))
    });
}

fn by(stage: Stage) -> PatchBy {
    PatchBy {
        stage,
        run_id: "9".to_owned(),
    }
}

#[test]
fn patches_a_record_and_names_the_field_that_breaks_it() {
    let record = briefed();
    let goal = RecordPatch {
        goal: Some("  A new goal  ".to_owned()),
        ..RecordPatch::default()
    };
    assert_eq!(
        patched(4, &record, goal, &by(Stage::Brief)).unwrap().goal,
        "A new goal"
    );

    let long = RecordPatch {
        goal: Some("g".repeat(301)),
        ..RecordPatch::default()
    };
    let refused = patched(4, &record, long, &by(Stage::Brief)).unwrap_err();
    let sentence = "The patch makes record 4 invalid at goal: Too big: expected string to have <=300 characters: fix that field.";
    assert_eq!(refused, RecordError::InvalidPatch(sentence.to_owned()));
    assert!(refused.is_refusal());
    assert!(!RecordError::VersionConflict(String::new()).is_refusal());

    let cleared = RecordPatch {
        risk: Some(None),
        ..RecordPatch::default()
    };
    assert_eq!(
        patched(4, &record, cleared, &by(Stage::Brief))
            .unwrap()
            .risk,
        None
    );
    assert_eq!(
        patched(4, &record, RecordPatch::default(), &by(Stage::Build)).unwrap(),
        record
    );
}

#[test]
fn keeps_verdicts_of_unchanged_criteria_when_the_brief_is_rewritten() {
    let mut record = briefed();
    record.criteria[0].status = CriterionStatus::Met;
    record.criteria[0].proof = vec!["11".to_owned()];
    let open = |id: &str, from: &Criterion| Criterion {
        id: id.to_owned(),
        status: CriterionStatus::Open,
        proof: Vec::new(),
        ..from.clone()
    };
    let rewritten = vec![
        open("c1", &record.criteria[1]),
        open("c2", &record.criteria[0]),
    ];
    let patch = || RecordPatch {
        criteria: Some(rewritten.clone()),
        ..RecordPatch::default()
    };
    let merged = patched(1, &record, patch(), &by(Stage::Brief)).unwrap();
    assert_eq!(merged.criteria[1].status, CriterionStatus::Met);
    assert_eq!(merged.criteria[1].proof, ["11"]);
    assert_eq!(merged.criteria[0].status, CriterionStatus::Open);
    let refused = patched(1, &record, patch(), &by(Stage::Build)).unwrap_err();
    assert!(
        matches!(refused, RecordError::CriteriaEditNotAllowed(_)),
        "{refused}"
    );
}

#[test]
fn drops_criteria_into_the_dropped_list_as_the_owner() {
    let record = briefed();
    let patch = drop_criteria(&record, &["c2".to_owned()], "not needed");
    assert_eq!(patch.fields(), DROP_WRITES);
    assert!(check_writes(&patch, &DROP_WRITES).is_ok());
    let after = patched(1, &record, patch, &dropped_by()).unwrap();
    assert_eq!(
        after
            .criteria
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["c1", "c3"]
    );
    assert_eq!(
        to_json(&after.dropped),
        json!([{ "id": "c2", "text": "criterion 2", "note": "not needed" }])
    );
    assert_eq!(
        dropped_by(),
        PatchBy {
            stage: Stage::Brief,
            run_id: "owner".to_owned()
        }
    );
}

#[test]
fn reads_diff_lines_and_the_drift_from_the_plan() {
    replay("diffLines", |row| out(diff_lines(&text(row, 0))));
    replay("driftOf", |row| out(drift_of(&text(row, 0), &text(row, 1))));
}

#[test]
fn merges_reported_findings_into_the_record() {
    replay("mergeFindings", |row| {
        let (record, reported): (TicketRecord, Vec<Finding>) = (arg(row, 0), arg(row, 1));
        out(merge_findings(&record, &reported))
    });
}
