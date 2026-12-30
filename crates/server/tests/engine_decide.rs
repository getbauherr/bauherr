#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;

use bauherr_core::decisions::Person;
use bauherr_core::events::{Actor, AppEvent};
use bauherr_forge::{ForgeRead, ForgeWrite, IssueState};
use bauherr_server::engine::{Decision, Unwired};
use bauherr_server::store::events::read_events;
use bauherr_server::store::records::read_record;
use common::REPO;
use engine_support::{BUILDER, Pull, Rig, Wiring, brief, build, choose, intake, refusal};
use serde_json::json;
use sqlx::PgPool;

fn answers(pairs: &[(&str, &str)]) -> bauherr_core::decisions::Answers {
    let owned = |(id, answer): &(&str, &str)| ((*id).to_owned(), (*answer).to_owned());
    pairs.iter().map(owned).collect()
}

fn noted(ask: &str, choice: &str, note: &str) -> Decision {
    Decision {
        note: Some(note.to_owned()),
        ..choose(ask, choice)
    }
}

#[sqlx::test]
async fn a_decision_is_refused_with_the_sentence_that_names_the_fix(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(true).await;
    let before = rig.view(id).await.types.len();
    let approve = || Decision {
        answers: Some(answers(&[("d1", "a")])),
        ..choose("brief", "approve")
    };
    let cases = [
        (
            choose("result", "accept"),
            "StaleDecision: The ticket is not asking result (brief): reload and decide again.",
        ),
        (
            choose("brief", "bogus"),
            "InvalidDecision: bogus is not an option of brief: pick one of its options.",
        ),
        (
            choose("brief", "request-changes"),
            "InvalidDecision: The note of request-changes must have 1 to 1000 characters: fix it.",
        ),
        (
            Decision {
                note: Some("x".repeat(1001)),
                ..approve()
            },
            "InvalidDecision: The note of approve must have 1 to 1000 characters: fix it.",
        ),
        (
            Decision {
                answers: Some(answers(&[("d1", "a")])),
                ..noted("brief", "request-changes", "shorter")
            },
            "InvalidDecision: Only approving a Brief takes answers: leave answers out of request-changes.",
        ),
        (
            Decision {
                drop_relations: vec![0],
                ..noted("brief", "request-changes", "shorter")
            },
            "InvalidDecision: Only approving a Brief drops relations: leave dropRelations out of request-changes.",
        ),
        (
            choose("brief", "approve"),
            "InvalidDecision: Decision d1 is open: answer it with one of its options.",
        ),
        (
            Decision {
                drop_relations: vec![0],
                ..approve()
            },
            "InvalidDecision: dropRelations names a relation this Brief does not propose: drop only listed ones.",
        ),
        (
            Decision {
                drop_relations: vec![-1],
                ..approve()
            },
            "InvalidDecision: dropRelations names a relation this Brief does not propose: drop only listed ones.",
        ),
        (
            Decision {
                criteria: vec!["c1".to_owned()],
                ..approve()
            },
            "InvalidDecision: Only drop-criteria names criteria: leave criteria out of approve.",
        ),
    ];
    for (decision, sentence) in cases {
        assert_eq!(refusal(rig.decide(id, decision).await), sentence);
    }

    let stale = Decision {
        seq: rig.seq(id).await + 1,
        ..approve()
    };
    assert_eq!(
        refusal(rig.engine.decide(id, &rig.owner(), &stale).await),
        "StaleDecision: The ticket is not asking brief (brief): reload and decide again."
    );
    let outsider = Person {
        workspace_ids: Vec::new(),
        ..rig.owner()
    };
    let person = &outsider.id;
    assert_eq!(
        refusal(rig.engine.decide(id, &outsider, &approve()).await),
        format!(
            "NotAllowedToDecide: Person {person} may not decide on record {id}: ask a Bauherr of it."
        )
    );
    assert_eq!(
        rig.view(id).await.types.len(),
        before,
        "a refusal writes nothing"
    );

    let waiting = rig.fresh().await;
    assert_eq!(
        refusal(rig.decide(waiting, approve()).await),
        "StaleDecision: The ticket is not asking brief (nothing): reload and decide again."
    );
}

#[sqlx::test]
async fn of_two_identical_decisions_at_once_exactly_one_goes_through(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(true).await;
    let same = Decision {
        seq: rig.seq(id).await,
        answers: Some(answers(&[("d1", "a")])),
        ..choose("brief", "approve")
    };
    let owner = rig.owner();
    let (one, two) = tokio::join!(
        rig.engine.decide(id, &owner, &same),
        rig.engine.decide(id, &owner, &same)
    );
    let refused = if one.is_ok() { two } else { one };
    assert!(refusal(refused).starts_with("StaleDecision: "));
    let view = rig.view(id).await;
    assert_eq!(
        (view.count("brief.approved"), view.count("run.started")),
        (1, 3)
    );
}

#[sqlx::test]
async fn a_later_brief_card_refuses_the_seq_of_the_earlier_one(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(true).await;
    let earlier = rig.seq(id).await;
    rig.decide(id, noted("brief", "request-changes", "shorter"))
        .await
        .unwrap();
    rig.accepted(id, BUILDER, &brief(true)).await;
    let later = rig.seq(id).await;
    assert!(later > earlier);

    let stale = Decision {
        seq: earlier,
        answers: Some(answers(&[("d1", "a")])),
        ..choose("brief", "approve")
    };
    let refused = rig.engine.decide(id, &rig.owner(), &stale).await;
    assert!(refusal(refused).starts_with("StaleDecision: "));
    assert_eq!(rig.view(id).await.count("brief.approved"), 0);
    rig.decide(id, stale).await.unwrap();
    assert_eq!(rig.view(id).await.count("brief.approved"), 1);
}

/// A Brief on the owner's card that proposes to be blocked by tickets 2 and 3.
async fn related_brief(rig: &Rig) -> i64 {
    let id = rig.fresh().await;
    rig.bench.issues(&["the other one", "a third"]).await;
    rig.bench.sync().await;
    rig.accepted(id, BUILDER, &intake()).await;
    let mut related = brief(true);
    related["relations"] = json!([
        { "type": "blocked-by", "ticket": 2, "reason": "same page" },
        { "type": "blocked-by", "ticket": 3, "reason": "same list" },
    ]);
    rig.accepted(id, BUILDER, &related).await;
    id
}

#[sqlx::test]
async fn approving_a_brief_takes_an_own_answer_and_keeps_only_the_relations_left(pool: PgPool) {
    let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let id = related_brief(&rig).await;

    let approve = Decision {
        own_answers: Some(answers(&[("d1", "  my way  ")])),
        drop_relations: vec![0],
        ..choose("brief", "approve")
    };
    rig.decide(id, approve).await.unwrap();
    let record = read_record(rig.pool(), id).await.unwrap().record;
    let decision = &record.decisions[0];
    assert_eq!(decision.answer.as_deref(), Some("own-answer"));
    assert_eq!(decision.text.as_deref(), Some("my way"));
    let kept: Vec<i64> = record.relations.iter().map(|r| r.ticket).collect();
    assert_eq!(kept, [3]);
    let third = rig.bench.item(3).await;
    let edges = rig.bench.edges().await;
    assert_eq!(edges.len(), 1, "{edges:?}");
    assert!(edges[0].0 == third || edges[0].1 == third);
}

#[sqlx::test]
async fn a_decision_that_approves_no_brief_empties_the_proposed_relations(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = related_brief(&rig).await;
    let version = read_record(rig.pool(), id).await.unwrap().version;

    rig.decide(id, noted("brief", "request-changes", "shorter"))
        .await
        .unwrap();

    let stored = read_record(rig.pool(), id).await.unwrap();
    assert_eq!(stored.record.relations, []);
    assert_eq!(stored.version, version + 1);
}

#[sqlx::test]
async fn a_note_is_measured_in_characters_not_in_utf16_units(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(true).await;
    let smileys = |count: usize| noted("brief", "request-changes", &"\u{1F642}".repeat(count));

    assert_eq!(
        refusal(rig.decide(id, smileys(1001)).await),
        "InvalidDecision: The note of request-changes must have 1 to 1000 characters: fix it."
    );
    rig.decide(id, smileys(1000)).await.unwrap();
    assert_eq!(rig.view(id).await.count("brief.changes-requested"), 1);
}

async fn at_rounds_question(rig: &Rig) -> (i64, Pull) {
    let (id, mut pull) = rig.to_verify().await;
    for n in 1..=3 {
        rig.verdict(id, &pull, &format!("p{n}"), false).await;
        if n < 3 {
            pull.sha = rig.push("fix").await;
            rig.accepted(id, BUILDER, &build(&pull, &format!("p{}", n + 1)))
                .await;
        }
    }
    (id, pull)
}

#[sqlx::test]
async fn dropping_the_last_unmet_criterion_passes_the_patch_without_a_new_run(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let (id, _) = at_rounds_question(&rig).await;
    let builds = rig.view(id).await.count("build.submitted");
    let drop = Decision {
        criteria: vec!["c1".to_owned()],
        ..noted("question:verify-rounds", "drop-criteria", "not needed")
    };
    rig.decide(id, drop).await.unwrap();

    let record = read_record(rig.pool(), id).await.unwrap().record;
    let active: Vec<&str> = record.criteria.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(active, ["c2", "c3"]);
    assert_eq!(
        serde_json::to_value(&record.dropped).unwrap(),
        json!([{ "id": "c1", "text": "The list shows its rows", "note": "not needed" }])
    );
    let events = read_events(rig.pool(), id).await.unwrap();
    let passed = events.iter().rfind(|stored| {
        matches!(&stored.event, AppEvent::VerifyPassed { run_id, .. } if run_id == "dropped-criteria")
    });
    let passed = passed.expect("the settled patch passes on the owner's word");
    assert_eq!(passed.actor, Actor::Owner);
    let view = rig.view(id).await;
    assert_eq!(view.count("build.submitted"), builds);
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
    assert!(!rig.run_statuses(id).await.contains(&"queued".to_owned()));
}

#[sqlx::test]
async fn criteria_drop_on_the_result_card_and_the_card_stays(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_result().await;
    let card = rig.view(id).await.card;
    let before = rig.view(id).await.types.len();
    let drop = |criteria: &[&str]| Decision {
        criteria: criteria.iter().map(|id| (*id).to_owned()).collect(),
        ..noted("result", "drop-criteria", "later")
    };
    let distinct = "InvalidDecision: drop-criteria needs distinct ids of active criteria (c1, c2, c3): pick from them.";
    for wrong in [&["c9"][..], &["c1", "c1"], &[]] {
        assert_eq!(refusal(rig.decide(id, drop(wrong)).await), distinct);
    }
    assert_eq!(
        refusal(rig.decide(id, drop(&["c1", "c2", "c3"])).await),
        "InvalidDecision: Dropping every criterion leaves nothing to verify: keep at least one."
    );
    assert_eq!(rig.view(id).await.types.len(), before);

    rig.decide(id, drop(&["c3"])).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.card, card);
    assert_eq!(view.count("criteria.dropped"), 1);
    assert_eq!(
        view.count("verify.passed"),
        1,
        "a Result is not passed again"
    );
    let dropped = read_record(rig.pool(), id).await.unwrap().record.dropped;
    assert_eq!(dropped.len(), 1);
}

#[sqlx::test]
async fn a_build_that_finds_the_ticket_done_asks_and_closes_it_as_completed(pool: PgPool) {
    let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let id = rig.to_brief(false).await;
    let done = json!({ "alreadyDone": { "by": "#9", "evidence": "src/list.ts already returns the rows" } });
    rig.accepted(id, BUILDER, &done).await;
    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        ("build", "owner", Some("question:already-done".to_owned()))
    );
    assert_eq!(view.options(), ["close-as-done", "re-run-build"]);

    rig.answer(id, "question:already-done", "close-as-done")
        .await
        .unwrap();
    let forge = &rig.bench.app.forge;
    let comments = forge.list_issue_comments(REPO, 1, None).await.unwrap();
    let closing = "Closing as already done by #9: src/list.ts already returns the rows";
    assert!(comments.iter().any(|c| c.body.ends_with(closing)));
    assert_eq!(
        forge.get_issue(REPO, 1).await.unwrap().state,
        IssueState::Closed
    );
    let view = rig.view(id).await;
    assert_eq!((view.stage, view.waiting_on), ("done", "nobody"));
    assert!(
        !rig.run_statuses(id)
            .await
            .iter()
            .any(|s| s == "queued" || s == "claimed")
    );
}

#[sqlx::test]
async fn going_back_to_the_brief_ends_the_build_run_and_hands_the_note_on(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(false).await;
    let building = rig.claim(BUILDER, "x").await;
    let missing = refusal(rig.answer(id, "working", "back-to-brief").await);
    assert_eq!(
        missing,
        "InvalidDecision: The note of back-to-brief must have 1 to 1000 characters: fix it."
    );

    rig.decide(id, noted("working", "back-to-brief", "split it in two"))
        .await
        .unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.at(), ("brief", "agents", None));
    assert_eq!(rig.run_statuses(id).await[2..], ["released", "queued"]);
    let late = rig.submit(&building, &json!({})).await;
    assert!(refusal(late).starts_with("RunNotClaimed: "));

    rig.accepted(id, BUILDER, &brief(false)).await;
    let view = rig.view(id).await;
    assert_eq!(
        view.at().2.as_deref(),
        Some("brief:sent-back"),
        "a returned Brief goes to the owner even when the rule would approve it"
    );
}

#[sqlx::test]
async fn sending_a_merged_result_back_reopens_the_issue(pool: PgPool) {
    let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let id = rig.to_result().await;
    let forge = &rig.bench.app.forge;
    let done = bauherr_forge::CloseReason::Completed;
    forge.close_issue(REPO, 1, done).await.unwrap();
    rig.bench.sync().await;

    rig.decide(id, noted("result", "send-back", "the last row is missing"))
        .await
        .unwrap();
    assert_eq!(
        forge.get_issue(REPO, 1).await.unwrap().state,
        IssueState::Open
    );
    assert_eq!(rig.view(id).await.count("result.sent-back"), 1);
}
