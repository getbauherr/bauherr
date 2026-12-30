use bauherr_core::events::{Stage, SuggestedChoice, Suggestion};
use bauherr_core::lifecycle::CardKind;
use bauherr_core::record::schema::RecordType;
use bauherr_core::state::Card;
use bauherr_server::store::records::{
    NewRecord, StoredCard, WaitingOn, create_record, raised, read_record, set_card, set_parked,
    set_projection, set_rank,
};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::{self, World};
use crate::support::{fresh, new_record, refusal, until_blocked};

async fn rows_of(pool: &PgPool, workspace: i64, number: i64) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM records WHERE workspace_id = $1 AND source_number = $2",
    )
    .bind(workspace)
    .bind(number)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn question(reason: &str) -> Card {
    Card {
        card: CardKind::Question,
        reason: reason.to_owned(),
        options: vec!["retry".to_owned(), "discard".to_owned()],
        text: None,
        suggestion: None,
    }
}

#[sqlx::test]
async fn a_new_record_is_empty_at_intake_with_version_1(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;

    assert_eq!(
        (row.workspace, row.version, row.stage, row.waiting_on),
        (world.workspace, 1, Stage::Intake, WaitingOn::Agents)
    );
    assert_eq!((row.card.clone(), row.parked.clone()), (None, None));
    assert_eq!(
        row.record.to_value(),
        json!({
            "v": 1, "goal": "", "type": "bug",
            "source": {
                "forge": "github", "repo": "acme/app", "number": 1001, "reporter": "jo",
                "external": false, "backlog": false,
            },
            "criteria": [], "dropped": [], "constraints": [], "outOfScope": [], "visible": false,
            "risk": null, "decisions": [], "plan": { "steps": [] }, "relations": [], "shape": "",
            "flow": "", "stateTable": [], "findings": [], "handoff": "", "result": null,
        })
    );
    assert_eq!(read_record(&pool, row.id).await.unwrap(), row);
    let rank: f64 = sqlx::query_scalar("SELECT rank FROM records WHERE id = $1")
        .bind(row.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(rank.abs() < f64::EPSILON);
}

#[sqlx::test]
async fn a_source_has_one_record_per_workspace(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    let mut conn = pool.acquire().await.unwrap();
    let input = new_record(world.workspace, world.product, 5);

    let first = create_record(&mut conn, &input).await.unwrap();
    let again = NewRecord {
        kind: RecordType::Change,
        ..input.clone()
    };
    let second = create_record(&mut conn, &again).await.unwrap();
    let other = new_record(elsewhere, world.product, 5);
    let third = create_record(&mut conn, &other).await.unwrap();

    assert_eq!(second, first);
    assert_eq!(rows_of(&pool, world.workspace, 5).await, 1);
    assert_ne!(third.id, first.id);
}

#[sqlx::test]
async fn a_create_that_races_another_for_the_same_source_answers_the_record_that_won(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut first = pool.begin().await.unwrap();
    let won = create_record(&mut first, &new_record(world.workspace, world.product, 6))
        .await
        .unwrap();
    let second = tokio::spawn({
        let pool = pool.clone();
        async move { fresh(&pool, &world, 6).await }
    });

    until_blocked(&pool).await;
    first.commit().await.unwrap();

    assert_eq!(second.await.unwrap(), won);
    assert_eq!(rows_of(&pool, world.workspace, 6).await, 1);
}

#[sqlx::test]
async fn a_stored_document_that_does_not_parse_names_the_record_and_the_path(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;
    sqlx::query(
        "UPDATE records SET data = jsonb_set(data, '{source,number}', '\"seven\"') WHERE id = $1",
    )
    .bind(row.id)
    .execute(&pool)
    .await
    .unwrap();

    let sentence = refusal(read_record(&pool, row.id).await);

    assert!(
        sentence.starts_with(&format!(
            "CorruptRecord: Record {} does not parse at source.number: ",
            row.id
        )),
        "{sentence}"
    );
    assert!(
        sentence.ends_with(": repair the stored data."),
        "{sentence}"
    );
}

#[sqlx::test]
async fn a_stored_card_that_does_not_parse_is_a_corrupt_record(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;
    sqlx::query("UPDATE records SET card = '{\"card\": \"brief\", \"seq\": -1}' WHERE id = $1")
        .bind(row.id)
        .execute(&pool)
        .await
        .unwrap();

    let sentence = refusal(read_record(&pool, row.id).await);

    assert!(
        sentence.starts_with(&format!(
            "CorruptRecord: Record {} does not parse at card: ",
            row.id
        )),
        "{sentence}"
    );
}

#[sqlx::test]
async fn a_record_that_does_not_exist_is_refused_by_every_function(pool: PgPool) {
    let sentence = "RecordNotFound: Record 987654 does not exist: check the id.";

    assert_eq!(refusal(read_record(&pool, 987_654).await), sentence);
    assert_eq!(
        refusal(set_projection(&pool, 987_654, Stage::Build, WaitingOn::Owner).await),
        sentence
    );
    assert_eq!(refusal(set_card(&pool, 987_654, None).await), sentence);
    assert_eq!(
        refusal(set_parked(&pool, 987_654, Some("x")).await),
        sentence
    );
    assert_eq!(refusal(set_rank(&pool, 987_654, 1.0).await), sentence);
}

#[sqlx::test]
async fn projection_card_parked_and_rank_are_written_without_a_version_bump(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;
    let card = StoredCard {
        shown: question("stopped"),
        seq: 3,
    };

    set_projection(&pool, row.id, Stage::Build, WaitingOn::Owner)
        .await
        .unwrap();
    set_rank(&pool, row.id, 4.5).await.unwrap();
    set_parked(&pool, row.id, Some("Waiting for #12 to merge first"))
        .await
        .unwrap();
    set_card(&pool, row.id, Some(&card)).await.unwrap();

    let read = read_record(&pool, row.id).await.unwrap();
    assert_eq!(
        (read.version, read.stage, read.waiting_on, read.record),
        (1, Stage::Build, WaitingOn::Owner, row.record)
    );
    assert!((read.rank - 4.5).abs() < f64::EPSILON);
    assert_eq!(
        read.parked.as_deref(),
        Some("Waiting for #12 to merge first")
    );
    assert_eq!(read.card, Some(card));

    set_parked(&pool, row.id, None).await.unwrap();
    set_card(&pool, row.id, None).await.unwrap();
    let cleared = read_record(&pool, row.id).await.unwrap();
    assert_eq!(
        (cleared.parked, cleared.card, cleared.version),
        (None, None, 1)
    );
}

#[sqlx::test]
async fn a_rank_that_is_not_a_number_is_refused(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;

    for rank in [f64::NAN, f64::INFINITY] {
        let sentence = refusal(set_rank(&pool, row.id, rank).await);
        assert_eq!(
            sentence,
            format!(
                "InvalidPatch: The rank of record {} is not a number: send a finite number.",
                row.id
            )
        );
    }
}

#[sqlx::test]
async fn a_card_is_stored_in_the_shape_the_ui_reads(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;
    let shown = Card {
        text: Some("Which one?".to_owned()),
        suggestion: Some(Suggestion {
            choice: SuggestedChoice::DropCriteria,
            criteria: Some(vec!["c2".to_owned()]),
        }),
        ..question("agent")
    };

    set_card(&pool, row.id, Some(&StoredCard { shown, seq: 7 }))
        .await
        .unwrap();

    let stored: Value = sqlx::query_scalar("SELECT card FROM records WHERE id = $1")
        .bind(row.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        stored,
        json!({
            "card": "question", "reason": "agent", "options": ["retry", "discard"],
            "text": "Which one?", "suggestion": { "choice": "drop-criteria", "criteria": ["c2"] },
            "seq": 7,
        })
    );
}

#[test]
fn a_card_keeps_its_seq_while_it_is_shown_and_gets_a_new_one_when_it_changes() {
    let held = StoredCard {
        shown: question("stopped"),
        seq: 4,
    };
    let cases = [
        ("no card to show", Some(&held), None, None),
        ("first card", None, Some(question("stopped")), Some(9)),
        (
            "same card again",
            Some(&held),
            Some(question("stopped")),
            Some(4),
        ),
        (
            "another card",
            Some(&held),
            Some(question("parked")),
            Some(9),
        ),
    ];
    for (name, held, card, seq) in cases {
        let stored = raised(held, card.clone(), 9);
        assert_eq!(stored.as_ref().map(|card| card.seq), seq, "{name}");
        assert_eq!(stored.map(|card| card.shown), card, "{name}");
    }
}
