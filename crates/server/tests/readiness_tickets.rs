#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::decisions::Person;
use bauherr_core::readiness::{CheckId, Status};
use bauherr_forge::{ForgeRead, IssueState};
use bauherr_server::clock::Clock;
use bauherr_server::readiness::{
    FactsFilter, OpenTicket, ReadinessError, open_readiness_ticket, open_ticket_of, opened_tickets,
    product_of_record, readiness,
};
use common::{NewRecord, REPO, event, record};
use serde_json::json;
use sqlx::PgPool;
use writer_support::Bench;

const CHECK: CheckId = CheckId::AgentsFile;

fn owner(bench: &Bench) -> Person {
    Person {
        id: "u7".to_owned(),
        role: "bauherr".to_owned(),
        workspace_ids: vec![bench.world.workspace],
        name: None,
    }
}

/// A Product whose repository was read: no AGENTS.md, two issue forms.
async fn read_repository(pool: PgPool) -> Bench {
    let bench = Bench::new(pool).await;
    sqlx::query(
        "UPDATE ticket_sources SET facts_at = now(), has_agents_file = false, issue_form_count = 2, \
           branch_protected = 'yes'",
    )
    .execute(&bench.app.pool)
    .await
    .unwrap();
    bench
}

async fn press(bench: &Bench, check: CheckId) -> Result<i64, ReadinessError> {
    open_readiness_ticket(
        &bench.app.pool,
        &bench.writer,
        &owner(bench),
        bench.world.workspace,
        bench.world.product,
        check,
        bench.app.clock.now(),
    )
    .await
}

async fn open_tickets_of(bench: &Bench, check: CheckId) -> Option<OpenTicket> {
    let opened = opened_tickets(&bench.app.pool, bench.world.product)
        .await
        .unwrap();
    open_ticket_of(&opened, check)
}

async fn issues(bench: &Bench) -> usize {
    bench.app.forge.list_open_issues(REPO).await.unwrap().len()
}

fn message(error: &ReadinessError) -> String {
    error.to_string()
}

#[sqlx::test]
async fn a_press_opens_one_issue_with_the_ask_and_keeps_its_number_on_the_product(pool: PgPool) {
    let bench = read_repository(pool).await;

    let number = press(&bench, CHECK).await.unwrap();

    let issue = bench.app.forge.get_issue(REPO, number).await.unwrap();
    assert_eq!(
        issue.title,
        "Add an AGENTS.md with the build and test commands"
    );
    assert!(
        issue
            .body
            .contains("No AGENTS.md. Agents learn the build and test commands")
    );
    assert!(issue.body.contains("## The ask"));
    assert!(issue.body.contains(&format!(
        "Reference: bauherr-readiness-{}-agents-file",
        bench.world.product
    )));
    assert_eq!(issue.state, IssueState::Open);
    assert_eq!(issues(&bench).await, 1);
    let filter = FactsFilter {
        workspace: bench.world.workspace,
        product: bench.world.product,
        now: bench.app.clock.now(),
    };
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let view = readiness(&mut conn, &filter).await.unwrap().unwrap();
    let item = view
        .items
        .iter()
        .find(|item| item.finding.id == CHECK)
        .unwrap();
    assert_eq!(
        item.ticket,
        Some(OpenTicket {
            number,
            record_id: None
        })
    );
    let gaps = view
        .items
        .iter()
        .filter(|item| item.finding.status == Status::Gap)
        .count();
    assert_eq!(view.gaps, gaps);
}

#[sqlx::test]
async fn a_second_press_while_the_ticket_is_open_opens_no_second_issue(pool: PgPool) {
    let bench = read_repository(pool).await;
    let number = press(&bench, CHECK).await.unwrap();

    let refused = press(&bench, CHECK).await.unwrap_err();

    assert_eq!(
        message(&refused),
        format!("Ticket #{number} is open for this gap: wait for it.")
    );
    assert_eq!(issues(&bench).await, 1);
}

#[sqlx::test]
async fn two_presses_at_once_open_one_issue_and_the_other_is_refused(pool: PgPool) {
    let bench = read_repository(pool).await;

    let presses = tokio::join!(press(&bench, CHECK), press(&bench, CHECK));

    let presses = [presses.0, presses.1];
    let numbers: Vec<i64> = presses
        .iter()
        .filter_map(|press| press.as_ref().ok().copied())
        .collect();
    assert_eq!(numbers.len(), 1, "{presses:?}");
    let refused = presses
        .iter()
        .find_map(|press| press.as_ref().err())
        .unwrap();
    assert_eq!(
        message(refused),
        format!("Ticket #{} is open for this gap: wait for it.", numbers[0])
    );
    assert_eq!(issues(&bench).await, 1);
}

#[sqlx::test]
async fn a_gap_that_is_not_one_is_refused(pool: PgPool) {
    let bench = read_repository(pool).await;

    let refused = press(&bench, CheckId::IssueForms).await.unwrap_err();

    assert_eq!(
        message(&refused),
        "This gap is gone or cannot become a ticket: reload the page."
    );
    assert_eq!(issues(&bench).await, 0);
}

#[sqlx::test]
async fn a_person_who_may_not_decide_is_refused(pool: PgPool) {
    let bench = read_repository(pool).await;
    let outsider = Person {
        role: "product-owner".to_owned(),
        ..owner(&bench)
    };

    let refused = open_readiness_ticket(
        &bench.app.pool,
        &bench.writer,
        &outsider,
        bench.world.workspace,
        bench.world.product,
        CHECK,
        bench.app.clock.now(),
    )
    .await
    .unwrap_err();

    assert!(matches!(refused, ReadinessError::NotAllowed(_)));
    assert_eq!(
        message(&refused),
        "Person u7 may not open a ticket here: ask a Bauherr of it."
    );
    assert_eq!(issues(&bench).await, 0);
}

#[sqlx::test]
async fn an_observing_product_is_told_to_switch_on_and_opens_nothing(pool: PgPool) {
    let bench = read_repository(pool).await;
    bench.set_product_state("observing").await;

    let refused = press(&bench, CHECK).await.unwrap_err();

    assert!(matches!(refused, ReadinessError::Invalid(_)));
    assert!(message(&refused).contains("observing: nothing is written to the forge"));
    assert!(message(&refused).ends_with("Switch the Product on in its settings, then try again."));
    assert_eq!(issues(&bench).await, 0);
}

#[sqlx::test]
async fn once_the_issue_entered_the_factory_the_gap_shows_its_record_and_a_closed_ticket_can_be_asked_again(
    pool: PgPool,
) {
    let bench = read_repository(pool).await;
    let first = press(&bench, CHECK).await.unwrap();
    let id = record(
        &bench.app.pool,
        &bench.world,
        bench.app.clock.now(),
        NewRecord {
            number: i32::try_from(first).unwrap(),
            stage: "brief",
            waiting_on: "agents",
            data: json!({ "source": { "readiness": "agents-file" } }),
            events: &[],
        },
    )
    .await;
    assert_eq!(
        open_tickets_of(&bench, CHECK).await,
        Some(OpenTicket {
            number: first,
            record_id: Some(id)
        })
    );
    assert_eq!(
        product_of_record(&bench.app.pool, id).await.unwrap(),
        Some(bench.world.product)
    );

    event(
        &bench.app.pool,
        bench.world.workspace,
        id,
        bench.app.clock.now(),
        "ticket.closed",
        "owner",
        &json!({ "reason": "discarded" }),
    )
    .await;
    assert_eq!(open_tickets_of(&bench, CHECK).await, None);
    let second = press(&bench, CHECK).await.unwrap();

    assert_ne!(second, first);
    let issue = bench.app.forge.get_issue(REPO, second).await.unwrap();
    assert!(issue.body.contains(&format!(
        "Reference: bauherr-readiness-{}-agents-file-after-{first}",
        bench.world.product
    )));
    assert_eq!(issues(&bench).await, 2);
}

#[sqlx::test]
async fn a_restored_ticket_is_open_again(pool: PgPool) {
    let bench = read_repository(pool).await;
    let number = press(&bench, CHECK).await.unwrap();
    let id = record(
        &bench.app.pool,
        &bench.world,
        bench.app.clock.now(),
        NewRecord {
            number: i32::try_from(number).unwrap(),
            stage: "done",
            waiting_on: "nobody",
            data: json!({ "source": { "readiness": "agents-file" } }),
            events: &[("ticket.closed", "owner", json!({ "reason": "discarded" }))],
        },
    )
    .await;
    assert_eq!(open_tickets_of(&bench, CHECK).await, None);

    let data = json!({});
    let now = bench.app.clock.now() + chrono::TimeDelta::minutes(1);
    event(
        &bench.app.pool,
        bench.world.workspace,
        id,
        now,
        "ticket.restored",
        "owner",
        &data,
    )
    .await;

    assert_eq!(
        open_tickets_of(&bench, CHECK).await.map(|open| open.number),
        Some(number)
    );
}

#[sqlx::test]
async fn a_ticket_without_a_record_ends_with_its_issue(pool: PgPool) {
    let bench = read_repository(pool).await;
    let number = press(&bench, CHECK).await.unwrap();
    sqlx::query("UPDATE mirror_items SET state = 'closed' WHERE number = $1")
        .bind(i32::try_from(number).unwrap())
        .execute(&bench.app.pool)
        .await
        .unwrap();

    assert_eq!(open_tickets_of(&bench, CHECK).await, None);
}
