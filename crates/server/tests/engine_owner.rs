#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;

use bauherr_core::decisions::Person;
use bauherr_core::events::{Actor, AppEvent, Closed, Stage, SuggestedChoice, Suggestion};
use bauherr_core::record::schema::{Adopted, RecordType};
use bauherr_forge::{ForgeRead, ForgeWrite, IssueState};
use bauherr_server::engine::{AgentQuestion, STOP_TEXT, Unwired};
use bauherr_server::store::events::read_events;
use bauherr_server::store::records::{NewRecord, create_record};
use common::REPO;
use engine_support::{BUILDER, REVIEWER, Rig, VERIFIER, Wiring, refusal, review};
use sqlx::PgPool;
use writer_support::{pull_request, source};

fn question(suggestion: Option<Suggestion>) -> AgentQuestion {
    AgentQuestion {
        text: "Should the email criteria stay?".to_owned(),
        options: vec!["Keep them".to_owned(), "Not sure".to_owned()],
        suggestion,
    }
}

fn suggest(choice: SuggestedChoice, criteria: Option<&[&str]>) -> Suggestion {
    let criteria = criteria.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect());
    Suggestion { choice, criteria }
}

fn product_owner(rig: &Rig) -> Person {
    Person {
        role: "product-owner".to_owned(),
        ..rig.owner()
    }
}

#[sqlx::test]
async fn an_agent_question_ends_the_run_and_shows_a_card_with_the_ways_out_of_verify(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let (id, pull) = rig.to_verify().await;
    rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    let claimed = rig.claim(VERIFIER, "x").await;
    let (run, token) = (claimed.run.id, claimed.token.expose());

    let drop = SuggestedChoice::DropCriteria;
    let refused = [
        (
            suggest(SuggestedChoice::AcceptAnyway, Some(&["c1"])),
            "SuggestionRefused: Only drop-criteria names criteria: leave criteria out of accept-anyway.",
        ),
        (
            suggest(drop, Some(&["c9"])),
            "InvalidDecision: drop-criteria needs distinct ids of active criteria (c1, c2, c3): pick from them.",
        ),
        (
            suggest(drop, None),
            "InvalidDecision: drop-criteria needs distinct ids of active criteria (c1, c2, c3): pick from them.",
        ),
        (
            suggest(drop, Some(&["c1", "c2", "c3"])),
            "InvalidDecision: Dropping every criterion leaves nothing to verify: keep at least one.",
        ),
    ];
    for (suggestion, sentence) in refused {
        let asked = rig
            .engine
            .ask_owner(run, token, question(Some(suggestion)))
            .await;
        assert_eq!(refusal(asked), sentence);
    }
    assert_eq!(rig.view(id).await.card, None);

    let suggested = suggest(drop, Some(&["c2", "c3"]));
    let asked = rig
        .engine
        .ask_owner(run, token, question(Some(suggested.clone())));
    asked.await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        ("verify", "owner", Some("question:agent".to_owned()))
    );
    assert_eq!(
        view.options(),
        ["Keep them", "Not sure", "drop-criteria", "accept-anyway"]
    );
    assert_eq!(view.card.unwrap().shown.suggestion, Some(suggested));
    assert_eq!(rig.run_statuses(id).await.last().unwrap(), "released");
    let events = read_events(rig.pool(), id).await.unwrap();
    let actors: Vec<Actor> = events[events.len() - 2..].iter().map(|e| e.actor).collect();
    assert_eq!(actors, [Actor::Agent, Actor::Factory]);
    assert_eq!(
        view.types[view.types.len() - 2..],
        ["question.asked", "run.released"]
    );

    rig.answer(id, "question:agent", "accept-anyway")
        .await
        .unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.count("verify.overridden"), 1);
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
}

#[sqlx::test]
async fn a_suggestion_is_refused_outside_the_stage_it_works_in(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.fresh().await;
    let claimed = rig.claim(BUILDER, "x").await;
    let (run, token) = (claimed.run.id, claimed.token.expose());
    let cases = [
        (
            SuggestedChoice::BackToBrief,
            "SuggestionRefused: back-to-brief is not possible at this stage: suggest another action or ask in plain options.",
        ),
        (
            SuggestedChoice::AcceptAnyway,
            "SuggestionRefused: accept-anyway is only possible in Verify with a pull request: suggest another action.",
        ),
    ];
    for (choice, sentence) in cases {
        let asked = rig
            .engine
            .ask_owner(run, token, question(Some(suggest(choice, None))));
        assert_eq!(refusal(asked.await), sentence);
    }

    rig.engine
        .ask_owner(run, token, question(None))
        .await
        .unwrap();
    assert_eq!(rig.view(id).await.options(), ["Keep them", "Not sure"]);
    assert_eq!(
        refusal(rig.answer(id, "question:agent", "accept-anyway").await),
        "InvalidDecision: accept-anyway is not an option of question:agent: pick one of its options."
    );
}

#[sqlx::test]
async fn a_run_that_lacks_something_parks_the_ticket_until_the_owner_resumes(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(false).await;
    let claimed = rig.claim(BUILDER, "x").await;
    let need = Some("AWS Connection");
    let released = rig
        .engine
        .release_run(claimed.run.id, claimed.token.expose(), need);
    released.await.unwrap();

    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        ("build", "owner", Some("question:parked".to_owned()))
    );
    assert_eq!(view.options(), ["resume", "discard"]);
    assert_eq!(
        view.card.unwrap().shown.text.as_deref(),
        Some("AWS Connection")
    );
    assert!(!rig.run_statuses(id).await.contains(&"queued".to_owned()));

    rig.answer(id, "question:parked", "resume").await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.at(), ("build", "agents", None));
    assert_eq!(rig.claim(BUILDER, "y").await.run.stage, Stage::Build);
}

#[sqlx::test]
async fn stopping_a_run_asks_what_to_do_and_restarting_asks_nothing(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.fresh().await;
    let owner = rig.owner();
    let person = &owner.id;
    rig.claim(BUILDER, "x").await;

    let outsider = rig.engine.stop_run(id, &product_owner(&rig)).await;
    assert_eq!(
        refusal(outsider),
        format!(
            "NotAllowedToDecide: Person {person} may not stop a run of record {id}: ask a Bauherr of it."
        )
    );
    rig.engine.stop_run(id, &owner).await.unwrap();
    assert_eq!(rig.run_statuses(id).await, ["released"]);
    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        ("intake", "owner", Some("question:stopped".to_owned()))
    );
    assert_eq!(view.options(), ["retry", "discard"]);
    assert_eq!(view.card.unwrap().shown.text.as_deref(), Some(STOP_TEXT));
    let events = read_events(rig.pool(), id).await.unwrap();
    let last = &events[events.len() - 2..];
    assert!(
        last.iter()
            .all(|e| e.actor == Actor::Owner && e.actor_id.as_deref() == Some(person))
    );
    assert_eq!(
        refusal(rig.engine.stop_run(id, &owner).await),
        format!("NothingToStop: Record {id} has no run to stop: reload the page.")
    );

    rig.answer(id, "question:stopped", "retry").await.unwrap();
    assert_eq!(rig.run_statuses(id).await, ["released", "queued"]);

    rig.claim(BUILDER, "x").await;
    let outsider = rig.engine.restart_run(id, &product_owner(&rig)).await;
    assert_eq!(
        refusal(outsider),
        format!(
            "NotAllowedToDecide: Person {person} may not restart a run of record {id}: ask a Bauherr of it."
        )
    );
    rig.engine.restart_run(id, &owner).await.unwrap();
    assert_eq!(
        rig.run_statuses(id).await,
        ["released", "released", "queued"]
    );
    let view = rig.view(id).await;
    assert_eq!(
        (view.card.is_none(), view.count("question.asked")),
        (true, 1)
    );
    assert_eq!(view.count("run.released"), 2);
}

#[sqlx::test]
async fn a_stopped_build_also_offers_the_way_back_to_the_brief(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(false).await;
    rig.claim(BUILDER, "x").await;
    rig.engine.stop_run(id, &rig.owner()).await.unwrap();
    assert_eq!(
        rig.view(id).await.options(),
        ["retry", "back-to-brief", "discard"]
    );
}

async fn in_build(pool: PgPool) -> (Rig, i64) {
    let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let id = rig.to_brief(false).await;
    (rig, id)
}

async fn issue_state(rig: &Rig) -> IssueState {
    let forge = &rig.bench.app.forge;
    forge.get_issue(REPO, 1).await.unwrap().state
}

async fn last_comment(rig: &Rig) -> String {
    let forge = &rig.bench.app.forge;
    let comments = forge.list_issue_comments(REPO, 1, None).await.unwrap();
    let mut questions = comments.iter().filter(|c| !c.body.contains("**Stage:**"));
    questions.next_back().unwrap().body.clone()
}

#[sqlx::test]
async fn archiving_ends_the_run_closes_the_issue_and_restoring_takes_it_up_again(pool: PgPool) {
    let (rig, id) = in_build(pool).await;
    let owner = rig.owner();
    let outsider = Person {
        workspace_ids: Vec::new(),
        ..rig.owner()
    };
    let person = &owner.id;
    assert_eq!(
        refusal(rig.engine.archive(id, &outsider, None).await),
        format!(
            "NotAllowedToDecide: Person {person} may not decide on record {id}: ask a Bauherr of it."
        )
    );
    assert_eq!(
        refusal(rig.engine.restore(id, &owner).await),
        "InvalidDecision: Only an archived or forge-closed ticket can be restored: reload the page."
    );

    rig.engine.archive(id, &owner, None).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!((view.waiting_on, view.card.is_none()), ("nobody", true));
    assert_eq!(rig.run_statuses(id).await.last().unwrap(), "released");
    assert_eq!(view.count("run.released"), 1);
    let closed = AppEvent::TicketClosed {
        reason: Closed::Archived,
        note: None,
    };
    assert!(rig.bench.events(id).await.contains(&closed));
    assert!(last_comment(&rig).await.ends_with("Archived by Jo."));
    assert_eq!(issue_state(&rig).await, IssueState::Closed);
    assert_eq!(
        refusal(rig.engine.archive(id, &owner, None).await),
        "InvalidDecision: Only a ticket before Ship that is still open can be archived: reload the page."
    );
    assert_eq!(
        refusal(rig.engine.discard(id, &owner, None).await),
        "InvalidDecision: Only a ticket before Ship that is still open can be discarded: reload the page."
    );

    rig.engine.restore(id, &owner).await.unwrap();
    assert_eq!(issue_state(&rig).await, IssueState::Open);
    let view = rig.view(id).await;
    assert_eq!((view.stage, view.waiting_on), ("build", "agents"));
    assert_eq!(rig.claim(BUILDER, "y").await.run.stage, Stage::Build);
}

#[sqlx::test]
async fn discarding_names_who_did_it_and_why(pool: PgPool) {
    let (rig, id) = in_build(pool).await;
    let note = Some("no longer needed");
    rig.engine.discard(id, &rig.owner(), note).await.unwrap();
    let closed = AppEvent::TicketClosed {
        reason: Closed::Discarded,
        note: note.map(str::to_owned),
    };
    assert!(rig.bench.events(id).await.contains(&closed));
    assert!(
        last_comment(&rig)
            .await
            .ends_with("Discarded by Jo: no longer needed.")
    );
    assert_eq!(issue_state(&rig).await, IssueState::Closed);
}

#[sqlx::test]
async fn a_ticket_whose_adopted_pull_request_was_closed_is_not_restored(pool: PgPool) {
    let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let forge = &rig.bench.app.forge;
    rig.bench.issues(&["list is empty"]).await;
    forge.create_branch(REPO, "fix", None).unwrap();
    forge.commit(REPO, "fix", "a.txt", "x").unwrap();
    let opened = forge.open_pull_request(REPO, pull_request("fix", "", "fix"));
    let pull = opened.await.unwrap().number;
    forge.close_pull_request(REPO, pull).unwrap();
    rig.mirror().await;
    let new = NewRecord {
        workspace: rig.bench.world.workspace,
        product: rig.bench.world.product,
        source: bauherr_core::record::schema::RecordSource {
            adopted: Some(Adopted { pr: pull }),
            ..source(REPO, 1)
        },
        kind: RecordType::Bug,
    };
    let mut conn = rig.pool().acquire().await.unwrap();
    let id = create_record(&mut conn, &new).await.unwrap().id;
    let closed = AppEvent::TicketClosed {
        reason: Closed::ClosedOnForge,
        note: None,
    };
    rig.append(id, closed).await;

    assert_eq!(
        refusal(rig.engine.restore(id, &rig.owner()).await),
        "InvalidDecision: The pull request was closed on the forge: reopen it there and the ticket follows."
    );
    assert_eq!(rig.view(id).await.count("ticket.restored"), 0);
}
