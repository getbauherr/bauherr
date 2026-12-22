use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::runs::schema::RunStatus;
use bauherr_core::views::cost_view::{
    CostKey, RunCost, TicketData, cost_of, key_of, measured_cost, summarize_cost,
};
use bauherr_core::views::time_split::TicketTime;

use crate::support::at;

fn run(stage: Stage, role: Role, cost: Option<f64>, claimed: bool) -> RunCost {
    RunCost {
        id: 1,
        stage,
        role,
        status: RunStatus::Submitted,
        cost_usd: cost,
        cost_source: cost.map(|_| "gateway".to_owned()),
        input_tokens: None,
        output_tokens: None,
        seconds: 60.0,
        claimed,
        created_at: at(0),
    }
}

fn ticket(id: i64, runs: Vec<RunCost>) -> TicketData {
    TicketData {
        record_id: id,
        product_id: 1,
        number: id,
        title: format!("t{id}"),
        time: TicketTime {
            created_at: "2026-11-01T00:00:00.000Z".to_owned(),
            done_at: None,
            closed: false,
            seconds: 100.0,
            stays: Vec::new(),
            you: 0.0,
            verify_rounds: 0,
            sent_back: 0,
            briefs_changed: 0,
        },
        runs,
    }
}

#[test]
fn only_gateway_costs_count_as_measured() {
    assert_eq!(measured_cost(Some(1.5), Some("gateway")), Some(1.5));
    assert_eq!(measured_cost(Some(1.5), Some("estimate")), None);
    assert_eq!(measured_cost(None, Some("gateway")), None);
}

#[test]
fn a_ticket_with_no_priced_claimed_run_has_no_cost_rather_than_zero() {
    let cost = cost_of(&[
        run(Stage::Build, Role::Builder, None, true),
        run(Stage::Build, Role::Builder, Some(9.0), false),
    ]);
    assert_eq!((cost.cost_usd, cost.measured, cost.runs), (None, 0, 1));
    let cost = cost_of(&[
        run(Stage::Build, Role::Builder, Some(1.0), true),
        run(Stage::Verify, Role::Verifier, Some(2.0), true),
    ]);
    assert_eq!((cost.cost_usd, cost.measured, cost.runs), (Some(3.0), 2, 2));
}

#[test]
fn runs_land_in_their_stage_row_and_the_reviewer_has_its_own() {
    assert_eq!(key_of(Stage::Verify, Role::Reviewer), Some(CostKey::Review));
    assert_eq!(key_of(Stage::Verify, Role::Verifier), Some(CostKey::Verify));
    assert_eq!(key_of(Stage::Ship, Role::Builder), None);
}

#[test]
fn the_summary_has_rows_total_median_and_the_top_tickets() {
    let summary = summarize_cost(&[
        ticket(1, vec![run(Stage::Build, Role::Builder, Some(1.0), true)]),
        ticket(
            2,
            vec![
                run(Stage::Build, Role::Builder, Some(5.0), true),
                run(Stage::Verify, Role::Reviewer, Some(1.0), true),
            ],
        ),
        ticket(3, vec![run(Stage::Brief, Role::Builder, None, true)]),
    ]);
    let build = summary
        .rows
        .iter()
        .find(|row| row.key == CostKey::Build)
        .unwrap();
    assert_eq!(
        (build.cost_usd, build.per_ticket, build.measured),
        (6.0, Some(3.0), 2)
    );
    assert_eq!(
        (
            summary.total.cost_usd,
            summary.total.median_per_ticket,
            summary.total.runs
        ),
        (7.0, Some(3.5), 4)
    );
    assert_eq!((summary.tickets.all, summary.tickets.measured), (3, 2));
    assert_eq!(summary.top[0].number, 2);
    assert_eq!(summary.top.len(), 2);
}

#[test]
fn empty_sums_serialize_as_zero_not_negative_zero() {
    let cost = bauherr_core::views::cost_view::summarize_cost(&[]);
    let json = serde_json::to_string(&cost).unwrap();
    assert!(!json.contains("-0.0"), "{json}");
    let model = bauherr_core::views::model_cost::model_cost_view(&[], &[], 7, at(0));
    let json = serde_json::to_string(&model).unwrap();
    assert!(!json.contains("-0.0"), "{json}");
    let time = bauherr_core::views::time_split::time_of(at(0), &[], &[], at(0));
    let json = serde_json::to_string(&time).unwrap();
    assert!(!json.contains("-0.0"), "{json}");
}
