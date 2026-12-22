use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::record::schema::{
    Criterion, CriterionStatus, Finding, FindingStatus, RecordField, StateRow, TicketRecord,
};
use bauherr_core::stages::{
    ApplyContext, HOME_PATH, ModuleKey, NO_SHAPE, Question, StageResult, Texts, apply,
    brief_problems, module_key, parse_result, state_table_problems,
};
use bauherr_core::state::State;
use serde_json::{Value, json};

use crate::support::{arg, config, out, replay, replay_as, thrown, vectors};

struct TsTexts;

impl Texts for TsTexts {
    fn questions_body(&self, round: i64, questions: &[Question]) -> String {
        let numbered = questions
            .iter()
            .enumerate()
            .map(|(i, q)| format!("{}. {}\n   Suggested: {}", i + 1, q.text, q.suggested));
        let last =
            "Answer \"yes\" to accept every suggestion, or reply with a number and your answer."
                .to_owned();
        let parts: Vec<String> = std::iter::once(format!("Questions, round {round}"))
            .chain(numbered)
            .chain([last])
            .collect();
        parts.join("\n\n")
    }

    fn review_text(&self, head_sha: &str, findings: &[Finding], criteria: &[Criterion]) -> String {
        let open = findings.iter().filter(|f| f.status == FindingStatus::Open);
        let unmet = criteria.iter().filter(|c| {
            matches!(
                c.status,
                CriterionStatus::Open | CriterionStatus::Partial | CriterionStatus::Missing
            )
        });
        let head = format!(
            "Verification of {} asks for changes:",
            &head_sha[..head_sha.len().min(7)]
        );
        let lines: Vec<String> = std::iter::once(head)
            .chain(
                open.map(|f| format!("- {} ({}: {})", f.text, f.evidence.kind, f.evidence.pointer)),
            )
            .chain(unmet.map(|c| format!("- {} ({})", c.text, c.status)))
            .collect();
        lines.join("\n")
    }
}

const KEYS: [ModuleKey; 5] = [
    ModuleKey::Intake,
    ModuleKey::Brief,
    ModuleKey::Build,
    ModuleKey::Review,
    ModuleKey::Verify,
];

fn problems(result: Result<StageResult, Vec<bauherr_core::stages::Problem>>) -> Value {
    match result {
        Ok(result) => out(result),
        Err(found) => {
            let pairs: Vec<Value> = found
                .iter()
                .map(|problem| json!([problem.path, problem.message]))
                .collect();
            json!({ "issues": pairs })
        }
    }
}

#[test]
fn reads_results_and_names_problems_like_the_typescript_modules() {
    for key in KEYS {
        replay(&format!("result_{key}"), |row| {
            problems(parse_result(key, &row["args"][0]))
        });
    }
}

fn without_empty_effects(mut answer: Value) -> Value {
    if let Some(applied) = answer.get_mut("out").and_then(Value::as_object_mut)
        && applied
            .get("effects")
            .is_none_or(|effects| effects == &json!([]))
    {
        applied.remove("effects");
    }
    answer
}

#[test]
fn applies_results_to_the_same_patch_events_and_effects() {
    for key in KEYS {
        replay_as(&format!("apply_{key}"), without_empty_effects, |row| {
            let record: TicketRecord = arg(row, 0);
            let result = parse_result(key, &row["args"][1]).unwrap();
            let state: State = serde_json::from_value(row["args"][3]["state"].clone()).unwrap();
            let config = config(&row["args"][3]["config"]);
            let context = ApplyContext {
                config: &config,
                state: &state,
                texts: &TsTexts,
            };
            match apply(&record, &result, arg(row, 2), &context) {
                Ok(applied) => {
                    json!({ "out": { "patch": applied.patch, "events": applied.events, "effects": applied.effects } })
                }
                Err(error) => thrown(&error),
            }
        });
    }
}

#[test]
fn registers_the_five_modules_with_their_writes_and_gates() {
    use RecordField as F;
    let table: [(ModuleKey, Stage, Role, &[RecordField], bool); 5] = [
        (
            ModuleKey::Intake,
            Stage::Intake,
            Role::Builder,
            &[F::Type],
            false,
        ),
        (
            ModuleKey::Build,
            Stage::Build,
            Role::Builder,
            &[F::Handoff, F::Findings],
            false,
        ),
        (
            ModuleKey::Review,
            Stage::Verify,
            Role::Reviewer,
            &[F::Findings],
            true,
        ),
        (
            ModuleKey::Verify,
            Stage::Verify,
            Role::Verifier,
            &[F::Criteria, F::Findings, F::Result],
            true,
        ),
        (
            ModuleKey::Brief,
            Stage::Brief,
            Role::Builder,
            &[
                F::Goal,
                F::Criteria,
                F::Dropped,
                F::Constraints,
                F::OutOfScope,
                F::Visible,
                F::Risk,
                F::Decisions,
                F::Plan,
                F::Relations,
                F::Shape,
                F::Flow,
                F::StateTable,
            ],
            false,
        ),
    ];
    for (key, stage, role, writes, gated) in table {
        let module = key.module();
        assert_eq!(
            (module.stage, module.role, module.writes, module.gated),
            (stage, role, writes, gated),
            "{key}"
        );
        assert_eq!(module_key(stage, role), Some(key));
        let schema: Value = serde_json::from_str(key.result_schema()).unwrap();
        assert!(schema.get("$schema").is_some(), "{key}");
    }
    assert_eq!(
        module_key(Stage::Build, Role::Reviewer),
        Some(ModuleKey::Review)
    );
    assert_eq!(module_key(Stage::Ship, Role::Builder), None);
    assert_eq!(module_key(Stage::Done, Role::Verifier), None);
}

#[test]
fn checks_the_state_table() {
    replay("stateTableProblems", |row| {
        out(state_table_problems(&arg::<Vec<StateRow>>(row, 0)))
    });
}

#[test]
fn asks_a_brief_for_a_shape_and_paths_a_builder_can_open() {
    let brief = |change: Value| {
        let mut raw = vectors("result_brief")[0]["args"][0].clone();
        raw.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        match parse_result(ModuleKey::Brief, &raw).unwrap() {
            StageResult::Brief(result) => brief_problems(&result)
                .into_iter()
                .map(|p| (p.path, p.message))
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        }
    };
    let no_shape = ("shape".to_owned(), NO_SHAPE.to_owned());
    let home = ("constraints".to_owned(), HOME_PATH.to_owned());
    let table = [
        (json!({ "shape": "+ src/a.ts", "stateTable": [] }), vec![]),
        (
            json!({ "shape": "  src/a.ts\n- src/b.ts", "stateTable": [] }),
            vec![],
        ),
        (
            json!({ "shape": "src/a.ts\n  + indented", "stateTable": [] }),
            vec![no_shape.clone()],
        ),
        (
            json!({ "shape": "", "stateTable": [] }),
            vec![no_shape.clone()],
        ),
        (
            json!({ "shape": "+ a", "stateTable": [], "goal": "~/designs/a.html" }),
            vec![home.clone()],
        ),
        (
            json!({ "shape": "+ a", "stateTable": [], "plan": ["see (~/a) for it"] }),
            vec![home.clone()],
        ),
        (
            json!({ "shape": "+ a", "stateTable": [], "outOfScope": ["open `~/a`"] }),
            vec![home.clone()],
        ),
        (
            json!({ "shape": "+ a", "stateTable": [], "constraints": ["keep a~/b and x/~/y"] }),
            vec![],
        ),
        (
            json!({ "shape": "~/a", "stateTable": [] }),
            vec![no_shape, home],
        ),
    ];
    for (change, want) in table {
        assert_eq!(brief(change.clone()), want, "{change}");
    }
    let row = json!({ "step": "s", "outcome": "done", "test": "t" });
    let table_problems = brief(json!({ "shape": "+ a", "stateTable": [row] }));
    assert_eq!(table_problems.len(), 1);
    assert!(
        table_problems[0]
            .1
            .starts_with("State table: step \"s\" has no row for failed, retried, given-up")
    );
}
