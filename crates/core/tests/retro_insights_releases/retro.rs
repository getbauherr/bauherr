use std::collections::HashMap;

use bauherr_core::decisions::Person;
use bauherr_core::events::Stage;
use bauherr_core::insights::figures::{Figure, TicketFacts};
use bauherr_core::insights::outliers::{FarOffTicket, TicketMetric};
use bauherr_core::insights::range::Range;
use bauherr_core::insights::report::RangeReport;
use bauherr_core::lifecycle::Role;
use bauherr_core::retro::changes::{apply_change, apply_kept, undecided_count};
use bauherr_core::retro::history::{file_excerpt, note_of};
use bauherr_core::retro::memory::{MemoryStage, parts_for, run_stage_of, sections_of};
use bauherr_core::retro::opening::{SHOWN_FIGURES, build_opening};
use bauherr_core::retro::outcome::{
    build_outcome, check_person, decide_change, decide_ticket, edit_change, ensure_decided,
    issue_of, kept_documents, ready_to_apply,
};
use bauherr_core::retro::prompt::{
    ChatTurn, Message, MessageRole, RetroContext, TurnRole, opening_turn, parse_reply,
    proposals_of, retry_turns, turns_of, with_agreed,
};
use bauherr_core::retro::schema::{
    Decision, DocumentChange, Opening, Outcome, OutcomeChange, OutcomeDocument, Parts, Proposal,
    RetroError, RetroState,
};
use serde_json::{Value, json};

use crate::support::{date, vectors};

fn document_change(value: &Value) -> DocumentChange {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn applying_a_change_answers_like_the_typescript() {
    for row in vectors("apply_change") {
        let change = document_change(&row["change"]);
        let body = row["body"].as_str().unwrap();
        assert_eq!(
            apply_change(body, &change),
            row["result"].as_str().unwrap(),
            "{row}"
        );
    }
}

#[test]
fn sections_answer_like_the_typescript() {
    for row in vectors("sections") {
        let body = row["body"].as_str().unwrap();
        let found: HashMap<String, String> = sections_of(body)
            .into_iter()
            .map(|(section, text)| (section.as_str().to_owned(), text))
            .collect();
        assert_eq!(json!(found), row["sections"], "{row}");
        for (stage, word) in [
            (MemoryStage::Brief, "brief"),
            (MemoryStage::Build, "build"),
            (MemoryStage::Review, "review"),
            (MemoryStage::Verify, "verify"),
        ] {
            assert_eq!(
                parts_for(body, stage),
                row["parts"][word].as_str().unwrap(),
                "{word} {row}"
            );
        }
    }
}

#[test]
fn a_reviewer_in_verify_reads_the_review_section() {
    assert_eq!(
        run_stage_of(Stage::Verify, Role::Reviewer),
        Some(MemoryStage::Review)
    );
    assert_eq!(
        run_stage_of(Stage::Verify, Role::Verifier),
        Some(MemoryStage::Verify)
    );
    assert_eq!(
        run_stage_of(Stage::Build, Role::Builder),
        Some(MemoryStage::Build)
    );
    assert_eq!(
        run_stage_of(Stage::Brief, Role::Builder),
        Some(MemoryStage::Brief)
    );
    assert_eq!(run_stage_of(Stage::Ship, Role::Builder), None);
    assert_eq!(run_stage_of(Stage::Intake, Role::Builder), None);
}

#[test]
fn replies_are_read_like_the_typescript() {
    for row in vectors("reply") {
        let raw = row["raw"].as_str().unwrap();
        match parse_reply(raw) {
            Ok(reply) => {
                assert!(row["error"].is_null(), "{raw} should fail");
                assert_eq!(serde_json::to_value(&reply).unwrap(), row["reply"], "{raw}");
            }
            Err(error) => {
                assert_eq!(
                    error.to_string(),
                    row["error"].as_str().unwrap_or("<ok>"),
                    "{raw}"
                );
            }
        }
    }
}

#[test]
fn the_opening_turn_carries_the_context_as_json() {
    let row = &vectors("opening_turn")[0];
    let context: RetroContext = serde_json::from_value(row["context"].clone()).unwrap();
    let turn = opening_turn(&context).unwrap();
    assert_eq!(turn.content, row["turn"]["content"].as_str().unwrap());
    assert_eq!(turn.role, TurnRole::User);
}

fn kept(id: &str, add: &str) -> OutcomeChange {
    OutcomeChange {
        id: id.to_owned(),
        title: id.to_owned(),
        section: bauherr_core::retro::memory::Section::Build,
        remove: None,
        add: add.to_owned(),
        decision: Decision::Keep,
    }
}

#[test]
fn only_kept_changes_are_applied_in_order() {
    let mut discarded = kept("b", "- b");
    discarded.decision = Decision::Discard;
    assert_eq!(
        apply_kept("", &[kept("a", "- a"), discarded, kept("c", "- c")]),
        "## Build\n- a\n- c\n"
    );
}

fn proposal(value: Value) -> Proposal {
    serde_json::from_value(value).unwrap()
}

fn doc_proposal(id: &str, level: &str, add: &str) -> Proposal {
    proposal(
        json!({"id": id, "level": level, "title": id, "change": {"section": "Build", "add": add}}),
    )
}

fn ticket_proposal(id: &str) -> Proposal {
    proposal(
        json!({"id": id, "level": "ticket", "title": id, "ticket": {"title": "T", "body": "B", "repo": "factory"}}),
    )
}

fn known(proposals: &[Proposal]) -> HashMap<String, Proposal> {
    proposals
        .iter()
        .map(|p| (p.id.clone(), p.clone()))
        .collect()
}

fn bases() -> [String; 3] {
    ["F".to_owned(), "W".to_owned(), "P".to_owned()]
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn an_outcome_places_agreed_proposals_by_level_and_ignores_unknown_ids() {
    let proposals = [
        doc_proposal("a", "product", "- a"),
        doc_proposal("b", "factory", "- b"),
        ticket_proposal("t"),
    ];
    let outcome = build_outcome(
        RetroState::Open,
        &ids(&["t", "gone", "b", "a"]),
        &known(&proposals),
        &bases(),
        None,
    )
    .unwrap();
    let scopes: Vec<(&str, Vec<&str>)> = outcome
        .documents
        .iter()
        .map(|d| {
            (
                d.scope.as_str(),
                d.changes.iter().map(|c| c.id.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        scopes,
        [
            ("factory", vec!["b"]),
            ("workspace", vec![]),
            ("product", vec!["a"])
        ]
    );
    assert_eq!(outcome.documents[2].base, "P");
    assert_eq!(
        outcome.documents[0].changes[0].decision,
        Decision::Undecided
    );
    assert_eq!(outcome.tickets.len(), 1);
    assert_eq!(
        (outcome.tickets[0].id.as_str(), outcome.tickets[0].number),
        ("t", None)
    );
    assert!(outcome.saved.is_empty());
}

#[test]
fn a_rebuilt_outcome_keeps_decisions_edits_numbers_and_saved_scopes() {
    let proposals = [doc_proposal("a", "product", "- a"), ticket_proposal("t")];
    let mut first = build_outcome(
        RetroState::Open,
        &ids(&["a", "t"]),
        &known(&proposals),
        &bases(),
        None,
    )
    .unwrap();
    first.documents[2].changes[0].decision = Decision::Keep;
    first.documents[2].changes[0].add = "- edited".to_owned();
    first.tickets[0].decision = Decision::Keep;
    first.tickets[0].number = Some(41);
    first.saved = vec![bauherr_core::retro::memory::DocumentScope::Product];
    let revised = [
        doc_proposal("a", "product", "- revised"),
        doc_proposal("c", "product", "- c"),
        ticket_proposal("t"),
    ];
    let again = build_outcome(
        RetroState::Outcome,
        &ids(&["a", "c", "t"]),
        &known(&revised),
        &["F2".into(), "W2".into(), "P2".into()],
        Some(&first),
    )
    .unwrap();
    let product = &again.documents[2];
    assert_eq!(product.base, "P2");
    assert_eq!(
        (product.changes[0].add.as_str(), product.changes[0].decision),
        ("- edited", Decision::Keep)
    );
    assert_eq!(
        (product.changes[1].add.as_str(), product.changes[1].decision),
        ("- c", Decision::Undecided)
    );
    assert_eq!(
        (again.tickets[0].decision, again.tickets[0].number),
        (Decision::Keep, Some(41))
    );
    assert_eq!(again.saved, first.saved);
}

fn outcome_with(decision: Decision) -> Outcome {
    let mut change = kept("a", "- a");
    change.decision = decision;
    Outcome {
        documents: vec![OutcomeDocument {
            scope: bauherr_core::retro::memory::DocumentScope::Product,
            base: String::new(),
            changes: vec![change],
        }],
        tickets: vec![bauherr_core::retro::schema::OutcomeTicket {
            id: "t".into(),
            title: "t".into(),
            body: "b".into(),
            repo: bauherr_core::retro::schema::Repo::Product,
            decision: Decision::Undecided,
            number: None,
        }],
        saved: vec![],
    }
}

#[test]
fn undecided_changes_and_tickets_are_counted() {
    assert_eq!(undecided_count(&outcome_with(Decision::Undecided)), 2);
    assert_eq!(undecided_count(&outcome_with(Decision::Keep)), 1);
    let error = ensure_decided(&outcome_with(Decision::Keep)).unwrap_err();
    assert_eq!(
        error,
        RetroError::Undecided("Keep or discard every change first.".to_owned())
    );
    let mut decided = outcome_with(Decision::Keep);
    decided.tickets[0].decision = Decision::Discard;
    assert_eq!(ensure_decided(&decided), Ok(()));
}

#[test]
fn deciding_and_editing_refuse_without_an_outcome_or_after_applying() {
    let outcome = outcome_with(Decision::Undecided);
    let kept_change =
        decide_change(RetroState::Outcome, Some(&outcome), "a", Decision::Keep).unwrap();
    assert_eq!(kept_change.documents[0].changes[0].decision, Decision::Keep);
    let discarded =
        decide_ticket(RetroState::Open, Some(&outcome), "t", Decision::Discard).unwrap();
    assert_eq!(discarded.tickets[0].decision, Decision::Discard);
    let edited = edit_change(RetroState::Outcome, Some(&outcome), "a", "  - new  ").unwrap();
    assert_eq!(edited.documents[0].changes[0].add, "- new");
    assert_eq!(
        decide_change(RetroState::Outcome, None, "a", Decision::Keep),
        Err(RetroError::NotFound(
            "This Retro has no outcome yet.".to_owned()
        ))
    );
    assert_eq!(
        decide_ticket(RetroState::Applied, Some(&outcome), "t", Decision::Keep),
        Err(RetroError::Invalid(
            "This Retro is already applied.".to_owned()
        ))
    );
    assert_eq!(
        edit_change(RetroState::Outcome, Some(&outcome), "a", "  "),
        Err(RetroError::Invalid(
            "A change cannot be empty: discard it instead.".to_owned()
        ))
    );
    let untouched =
        decide_change(RetroState::Outcome, Some(&outcome), "other", Decision::Keep).unwrap();
    assert_eq!(untouched, outcome);
}

#[test]
fn applying_an_applied_retro_asks_nothing_and_a_missing_outcome_fails() {
    let outcome = outcome_with(Decision::Keep);
    assert_eq!(
        ready_to_apply(RetroState::Applied, Some(&outcome)),
        Ok(None)
    );
    assert_eq!(
        ready_to_apply(RetroState::Outcome, Some(&outcome)),
        Ok(Some(&outcome))
    );
    assert_eq!(
        ready_to_apply(RetroState::Open, None),
        Err(RetroError::NotFound(
            "This Retro has no outcome yet.".to_owned()
        ))
    );
}

fn person(role: &str, workspaces: &[i64]) -> Person {
    Person {
        id: "u1".into(),
        role: role.into(),
        workspace_ids: workspaces.to_vec(),
        name: None,
    }
}

#[test]
fn only_an_admin_keeps_a_factory_change() {
    let mut factory = outcome_with(Decision::Keep);
    factory.documents[0].scope = bauherr_core::retro::memory::DocumentScope::Factory;
    let admin = person("admin", &[1]);
    let bauherr = person("bauherr", &[1]);
    assert_eq!(check_person(&admin, 1, &factory), Ok(()));
    assert_eq!(
        check_person(&bauherr, 1, &factory),
        Err(RetroError::NotAllowedToChangeMemory(
            "Only an Admin applies a change to the Factory document.".to_owned()
        ))
    );
    assert_eq!(
        check_person(&bauherr, 1, &outcome_with(Decision::Keep)),
        Ok(())
    );
    factory.documents[0].changes[0].decision = Decision::Discard;
    assert_eq!(check_person(&bauherr, 1, &factory), Ok(()));
    let stranger = check_person(&person("bauherr", &[2]), 1, &factory).unwrap_err();
    assert_eq!(
        stranger,
        RetroError::Invalid("Only a Bauherr of this Workspace holds a Retro.".to_owned())
    );
    assert!(check_person(&person("tester", &[1]), 1, &factory).is_err());
}

#[test]
fn kept_documents_and_the_issue_of_a_ticket() {
    let outcome = outcome_with(Decision::Keep);
    assert_eq!(kept_documents(&outcome).count(), 1);
    assert_eq!(kept_documents(&outcome_with(Decision::Discard)).count(), 0);
    let (body, reference) = issue_of(&outcome.tickets[0], 12, "2026-11-19");
    assert_eq!(body, "b\n\nFrom the Retro of 2026-11-19.");
    assert_eq!(reference, "bauherr-retro-12-t");
}

fn message(id: i64, role: MessageRole, body: &str, proposals: Vec<Proposal>, raw: &str) -> Message {
    let parts = (role == MessageRole::Assistant).then(|| Parts {
        proposals,
        raw: raw.to_owned(),
    });
    Message {
        id,
        role,
        body: body.to_owned(),
        parts,
    }
}

#[test]
fn a_later_message_overrides_an_earlier_proposal_with_the_same_id() {
    let messages = [
        message(
            1,
            MessageRole::Assistant,
            "m",
            vec![doc_proposal("a", "product", "- old")],
            "{}",
        ),
        message(2, MessageRole::Owner, "ok", vec![], ""),
        message(
            3,
            MessageRole::Assistant,
            "m",
            vec![
                doc_proposal("a", "product", "- new"),
                doc_proposal("b", "product", "- b"),
            ],
            "{}",
        ),
    ];
    let latest = proposals_of(&messages);
    assert_eq!(latest.len(), 2);
    assert_eq!(latest["a"].change.as_ref().unwrap().add, "- new");
}

#[test]
fn the_model_sees_the_opening_then_every_message_and_one_retry() {
    let row = &vectors("opening_turn")[0];
    let context: RetroContext = serde_json::from_value(row["context"].clone()).unwrap();
    let messages = [
        message(
            1,
            MessageRole::Assistant,
            "shown",
            vec![],
            "{\"message\":\"raw\"}",
        ),
        message(2, MessageRole::Owner, "my answer", vec![], ""),
    ];
    let turns = turns_of(&context, &messages).unwrap();
    let roles: Vec<(TurnRole, &str)> = turns
        .iter()
        .skip(1)
        .map(|t| (t.role, t.content.as_str()))
        .collect();
    assert_eq!(
        roles,
        [
            (TurnRole::Assistant, "{\"message\":\"raw\"}"),
            (TurnRole::User, "my answer")
        ]
    );
    let again = retry_turns(&turns, "oops");
    assert_eq!(again.len(), 5);
    assert_eq!(
        again[3],
        ChatTurn {
            role: TurnRole::Assistant,
            content: "oops".to_owned()
        }
    );
    assert_eq!(
        again[4].content,
        "Answer again as the one JSON object described in your instructions, and nothing else."
    );
}

#[test]
fn agreed_points_are_added_once_and_only_when_something_changes() {
    assert_eq!(with_agreed(&ids(&["a"]), &ids(&["a"])), None);
    assert_eq!(
        with_agreed(&ids(&["a"]), &ids(&["b", "a", "b"])),
        Some(ids(&["a", "b"]))
    );
    assert_eq!(with_agreed(&[], &[]), None);
}

#[test]
fn notes_of_an_event_join_its_words_and_cut_to_300() {
    assert_eq!(
        note_of(&json!({"note": "n", "reason": "r", "text": 5, "option": "o", "other": "x"})),
        "n | r | o"
    );
    assert_eq!(note_of(&json!([1])), "");
    assert_eq!(note_of(&json!({"note": "x".repeat(400)})).len(), 300);
    assert_eq!(file_excerpt(&"y".repeat(5000)).len(), 4000);
}

fn range_report_of(tickets: Vec<TicketFacts>, far_off: Vec<FarOffTicket>) -> RangeReport {
    let figure = |value: f64, previous: Option<f64>| Figure {
        value: Some(value),
        previous,
    };
    let mut figures = [figure(0.0, None); 12];
    figures[0] = figure(f64::from(u8::try_from(tickets.len()).unwrap()), Some(3.0));
    figures[6] = Figure {
        value: None,
        previous: None,
    };
    RangeReport {
        range: Range {
            from: date("2026-03-01T00:00:00Z"),
            to: date("2026-03-10T00:00:00Z"),
        },
        tickets,
        figures,
        far_off_figures: vec![bauherr_core::insights::figures::FigureKey::FailedRuns],
        far_off_tickets: far_off,
    }
}

fn slow(id: i64) -> TicketFacts {
    TicketFacts {
        record_id: id,
        done_at: date("2026-03-02T00:00:00Z"),
        send_backs: 1,
        verify_rounds: 6,
        failed_runs: 2,
        questions: 3,
        seconds: 1.0,
        cost_usd: 1.0,
        findings: [0; 3],
    }
}

#[test]
fn an_opening_groups_far_off_tickets_and_keeps_the_history_of_earlier_retros() {
    let far = |id, metric| FarOffTicket {
        record_id: id,
        metric,
        value: 6,
        limit: 2,
    };
    let report = range_report_of(
        vec![slow(7), slow(8)],
        vec![
            far(7, TicketMetric::VerifyRounds),
            far(8, TicketMetric::VerifyRounds),
            far(7, TicketMetric::Questions),
            far(99, TicketMetric::SendBacks),
        ],
    );
    let titles = HashMap::from([(7, "Slow ticket".to_owned())]);
    let earlier_opening = |value: f64| -> Option<Opening> {
        let mut opening = build_opening(&range_report_of(vec![], vec![]), &HashMap::new(), 0, &[]);
        opening.figures[0].value = Some(value);
        Some(opening)
    };
    let earlier = [
        earlier_opening(5.0),
        None,
        earlier_opening(3.0),
        earlier_opening(2.0),
        earlier_opening(1.0),
        earlier_opening(0.0),
    ];
    let opening = build_opening(&report, &titles, 11, &earlier);
    assert_eq!(
        (
            opening.counts.accepted,
            opening.counts.runs,
            opening.counts.questions
        ),
        (2, 11, 6)
    );
    assert_eq!(opening.figures.len(), SHOWN_FIGURES.len());
    let accepted = &opening.figures[0];
    assert_eq!(accepted.key, "ticketsAccepted");
    assert_eq!(
        accepted.history,
        [Some(2.0), Some(3.0), None, Some(5.0), Some(2.0)].map(|v| v)
    );
    assert_eq!(
        (accepted.value, accepted.previous, accepted.far_off),
        (Some(2.0), Some(3.0), false)
    );
    assert!(opening.figures[4].far_off);
    let tickets: Vec<(i64, &str, Vec<&str>)> = opening
        .tickets
        .iter()
        .map(|t| {
            (
                t.record_id,
                t.title.as_str(),
                t.off.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        tickets,
        [
            (
                7,
                "Slow ticket",
                vec!["Many verify rounds", "Many questions"]
            ),
            (8, "Ticket 8", vec!["Many verify rounds"]),
        ]
    );
}

#[test]
fn the_stored_json_of_an_opening_writes_whole_numbers_without_fraction() {
    let report = range_report_of(vec![slow(7)], vec![]);
    let opening = build_opening(&report, &HashMap::new(), 4, &[]);
    let text = serde_json::to_string(&opening.figures[0]).unwrap();
    assert_eq!(
        text,
        r#"{"key":"ticketsAccepted","value":1,"previous":3,"history":[1],"farOff":false}"#
    );
    let again: Opening = serde_json::from_str(&serde_json::to_string(&opening).unwrap()).unwrap();
    assert_eq!(again, opening);
}

#[test]
fn an_applied_retro_refuses_a_new_outcome() {
    assert_eq!(
        build_outcome(RetroState::Applied, &[], &HashMap::new(), &bases(), None),
        Err(RetroError::Invalid(
            "This Retro is already applied.".to_owned()
        ))
    );
}
