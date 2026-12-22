use bauherr_core::events::{Actor, AppEvent, ApprovedBy, EventType};
use bauherr_server::db;
use bauherr_server::store::StoreError;
use bauherr_server::store::events::{NewEvent, StoredEvent, append_event, read_events};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::World;
use crate::support::{fresh, refusal};

fn by(actor: Actor, event: AppEvent) -> NewEvent {
    NewEvent {
        event,
        actor,
        actor_id: None,
    }
}

async fn append(pool: &PgPool, record: i64, event: AppEvent) -> StoredEvent {
    append_event(pool, record, &by(Actor::Factory, event))
        .await
        .unwrap()
}

async fn pr_of(pool: &PgPool, record: i64) -> Option<i32> {
    sqlx::query_scalar("SELECT pr FROM records WHERE id = $1")
        .bind(record)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn events_come_back_in_the_order_they_were_appended_with_data_and_actor(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;
    let first = [
        AppEvent::IntakeAccepted {},
        AppEvent::IntakeDisputed {},
        AppEvent::ReporterReplied {},
    ];
    for event in first.clone() {
        append(&pool, record, event).await;
    }
    let approved = NewEvent {
        event: AppEvent::BriefApproved {
            by: ApprovedBy::Owner,
        },
        actor: Actor::Owner,
        actor_id: Some("u1".to_owned()),
    };
    let appended = append_event(&pool, record, &approved).await.unwrap();

    let events = read_events(&pool, record).await.unwrap();

    let read: Vec<AppEvent> = events.iter().map(|stored| stored.event.clone()).collect();
    assert_eq!(read[..3], first);
    assert_eq!(read[3], approved.event);
    assert_eq!(events[3], appended);
    assert_eq!(
        (
            events[3].record_id,
            events[3].actor,
            events[3].actor_id.as_deref()
        ),
        (record, Actor::Owner, Some("u1"))
    );
    assert_eq!(
        (events[0].actor, events[0].actor_id.as_deref()),
        (Actor::Factory, None)
    );
    assert!(events.windows(2).all(|pair| pair[0].id < pair[1].id));
}

#[sqlx::test]
async fn events_stay_with_their_record_and_take_its_workspace(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let a = fresh(&pool, &world, 1001).await.id;
    let b = fresh(&pool, &world, 1002).await.id;

    append(&pool, a, AppEvent::IntakeAccepted {}).await;

    assert_eq!(read_events(&pool, b).await.unwrap(), []);
    let stored: (i64, String, Value) =
        sqlx::query_as("SELECT workspace_id, type, data FROM events WHERE record_id = $1")
            .bind(a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        stored,
        (world.workspace, "intake.accepted".to_owned(), json!({}))
    );
}

#[sqlx::test]
async fn an_event_is_stored_the_way_the_log_takes_it(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;

    let stored = append(
        &pool,
        record,
        AppEvent::OwnerNote {
            note: "  keep it short \n".to_owned(),
        },
    )
    .await;

    assert_eq!(
        stored.event,
        AppEvent::OwnerNote {
            note: "keep it short".to_owned()
        }
    );
    let data: Value = sqlx::query_scalar("SELECT data FROM events WHERE id = $1")
        .bind(stored.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(data, json!({ "note": "keep it short" }));
}

#[sqlx::test]
async fn bad_data_and_an_unknown_record_are_refused_and_nothing_is_stored(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;

    let bad = append_event(
        &pool,
        record,
        &by(Actor::Factory, AppEvent::IntakeAsked { round: 0 }),
    )
    .await;
    let StoreError::Event(error) = bad.unwrap_err() else {
        panic!("not an event error");
    };
    assert_eq!(error.issues[0].path_text(), "data.round");

    let nowhere = append_event(
        &pool,
        987_654,
        &by(Actor::Factory, AppEvent::IntakeAccepted {}),
    )
    .await;
    assert_eq!(
        refusal(nowhere),
        "RecordNotFound: Record 987654 does not exist: check the id."
    );
    assert_eq!(read_events(&pool, record).await.unwrap(), []);
}

#[sqlx::test]
async fn a_stored_event_that_does_not_parse_fails_the_read_naming_the_event(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;
    append(&pool, record, AppEvent::IntakeAccepted {}).await;
    let broken = append(&pool, record, AppEvent::IntakeAsked { round: 1 })
        .await
        .id;

    sqlx::query("UPDATE events SET data = '{\"round\": 0}' WHERE id = $1")
        .bind(broken)
        .execute(&pool)
        .await
        .unwrap();
    let data = refusal(read_events(&pool, record).await);
    sqlx::query("UPDATE events SET type = 'ship.exploded' WHERE id = $1")
        .bind(broken)
        .execute(&pool)
        .await
        .unwrap();
    let kind = refusal(read_events(&pool, record).await);

    let start = format!("CorruptRecord: Event {broken} of record {record} does not parse at ");
    assert!(data.starts_with(&format!("{start}data.round: ")), "{data}");
    assert!(kind.starts_with(&format!("{start}type: ")), "{kind}");
    assert!(kind.ends_with(": repair the stored data."), "{kind}");
}

#[sqlx::test]
async fn the_events_that_name_the_pull_request_set_it_on_the_record(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;

    append(&pool, record, AppEvent::IntakeAccepted {}).await;
    assert_eq!(pr_of(&pool, record).await, None);

    let submitted = AppEvent::BuildSubmitted {
        run_id: "7".to_owned(),
        patch_id: "p1".to_owned(),
        head_sha: "abc".to_owned(),
        pr: 12,
    };
    append(&pool, record, submitted).await;
    assert_eq!(pr_of(&pool, record).await, Some(12));

    let adopted = AppEvent::PullAdopted {
        pr: 15,
        head_sha: "def".to_owned(),
        patch_id: "p2".to_owned(),
    };
    append(&pool, record, adopted).await;
    append(&pool, record, AppEvent::ShipDeployed {}).await;
    assert_eq!(pr_of(&pool, record).await, Some(15));
}

#[sqlx::test]
async fn an_event_appended_in_a_transaction_that_fails_is_not_in_the_log(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;

    let failed: Result<(), StoreError> = db::with_record_lock(&pool, record, async |conn| {
        let event = by(Actor::Factory, AppEvent::IntakeAccepted {});
        let stored = append_event(&mut *conn, record, &event).await?;
        assert_eq!(stored.event.kind(), EventType::IntakeAccepted);
        append_event(conn, 987_654, &event).await?;
        Ok(())
    })
    .await;

    assert!(refusal(failed).starts_with("RecordNotFound: "));
    assert_eq!(read_events(&pool, record).await.unwrap(), []);
}
