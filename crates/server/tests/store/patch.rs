use bauherr_core::events::Stage;
use bauherr_core::record::guard::{PatchBy, RecordPatch};
use bauherr_core::record::schema::{Criterion, CriterionStatus, RecordField, RecordType};
use bauherr_server::db;
use bauherr_server::store::StoreError;
use bauherr_server::store::records::{PatchInput, patch_record, read_record};
use sqlx::PgPool;
use tokio::sync::oneshot;

use crate::common::World;
use crate::support::{criterion, fresh, refusal, until_blocked, until_locked};

fn input(version: i32, stage: Stage, patch: RecordPatch) -> PatchInput {
    PatchInput {
        expected_version: version,
        writes: patch.fields(),
        patch,
        by: PatchBy {
            stage,
            run_id: "r1".to_owned(),
        },
    }
}

async fn patch(
    pool: &PgPool,
    id: i64,
    version: i32,
    stage: Stage,
    patch: RecordPatch,
) -> Result<i32, StoreError> {
    let mut conn = pool.acquire().await.unwrap();
    patch_record(&mut conn, id, input(version, stage, patch)).await
}

fn goal(text: &str) -> RecordPatch {
    RecordPatch {
        goal: Some(text.to_owned()),
        ..RecordPatch::default()
    }
}

fn criteria(list: Vec<Criterion>) -> RecordPatch {
    RecordPatch {
        criteria: Some(list),
        ..RecordPatch::default()
    }
}

fn with(n: u32, status: CriterionStatus, proof: &[&str]) -> Criterion {
    Criterion {
        status,
        proof: proof.iter().map(|id| (*id).to_owned()).collect(),
        ..criterion(n)
    }
}

fn reworded(n: u32, text: &str) -> Criterion {
    Criterion {
        text: text.to_owned(),
        ..criterion(n)
    }
}

async fn append(
    pool: PgPool,
    id: i64,
    word: &'static str,
    hold: Option<oneshot::Receiver<()>>,
) -> Result<i32, StoreError> {
    db::with_record_lock(&pool, id, async |conn| {
        let current = read_record(&mut *conn, id).await?;
        let next = goal(&format!("{} {word}", current.record.goal));
        let version = patch_record(conn, id, input(current.version, Stage::Brief, next)).await?;
        if let Some(hold) = hold {
            hold.await.unwrap();
        }
        Ok(version)
    })
    .await
}

async fn briefed(pool: &PgPool, world: &World, number: i64) -> i64 {
    let row = fresh(pool, world, number).await;
    let brief = RecordPatch {
        criteria: Some(vec![criterion(1), criterion(2), criterion(3)]),
        ..goal("Fix it")
    };
    assert_eq!(
        patch(pool, row.id, 1, Stage::Brief, brief).await.unwrap(),
        2
    );
    row.id
}

#[sqlx::test]
async fn a_patch_writes_its_fields_bumps_the_version_and_keeps_the_rest(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let row = fresh(&pool, &world, 1001).await;

    let version = patch(&pool, row.id, 1, Stage::Brief, goal("  Fix it ")).await;

    assert_eq!(version.unwrap(), 2);
    let read = read_record(&pool, row.id).await.unwrap();
    assert_eq!(
        (read.version, read.record.goal.as_str(), read.record.kind),
        (2, "Fix it", RecordType::Bug)
    );
}

#[sqlx::test]
async fn a_patch_is_refused_when_it_names_a_field_outside_writes_is_invalid_or_stale(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let id = fresh(&pool, &world, 1001).await.id;
    let sneaky = PatchInput {
        writes: vec![RecordField::Goal],
        ..input(
            1,
            Stage::Brief,
            RecordPatch {
                handoff: Some("sneaky".to_owned()),
                ..goal("ok")
            },
        )
    };
    let mut conn = pool.acquire().await.unwrap();

    assert_eq!(
        refusal(patch_record(&mut conn, id, sneaky).await),
        "FieldNotWritable: Field handoff is not in the writes of this patch: list it in writes, or leave it \
         out of the patch."
    );
    let invalid = refusal(patch(&pool, id, 1, Stage::Brief, goal(&"x".repeat(301))).await);
    assert!(
        invalid.starts_with(&format!(
            "InvalidPatch: The patch makes record {id} invalid at goal: "
        )),
        "{invalid}"
    );
    assert!(invalid.ends_with(": fix that field."), "{invalid}");
    assert_eq!(read_record(&pool, id).await.unwrap().version, 1);

    patch(&pool, id, 1, Stage::Brief, goal("a")).await.unwrap();
    assert_eq!(
        refusal(patch(&pool, id, 1, Stage::Brief, goal("b")).await),
        format!("VersionConflict: Record {id} is at version 2, not 1: read it again.")
    );
    assert_eq!(read_record(&pool, id).await.unwrap().record.goal, "a");
}

#[sqlx::test]
async fn of_two_writers_on_one_version_the_second_wins_only_when_the_first_gives_up(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    for (number, first_commits) in [(1001, true), (1002, false)] {
        let id = fresh(&pool, &world, number).await.id;
        let mut first = pool.begin().await.unwrap();
        let written = patch_record(&mut first, id, input(1, Stage::Brief, goal("first"))).await;
        assert_eq!(written.unwrap(), 2);
        let second = tokio::spawn({
            let pool = pool.clone();
            async move { patch(&pool, id, 1, Stage::Brief, goal("second")).await }
        });

        until_blocked(&pool).await;
        if first_commits {
            first.commit().await.unwrap();
            assert_eq!(
                refusal(second.await.unwrap()),
                format!("VersionConflict: Record {id} changed since version 1: read it again.")
            );
        } else {
            first.rollback().await.unwrap();
            assert_eq!(second.await.unwrap().unwrap(), 2);
        }

        let read = read_record(&pool, id).await.unwrap();
        let goal = if first_commits { "first" } else { "second" };
        assert_eq!((read.version, read.record.goal.as_str()), (2, goal));
    }
}

#[sqlx::test]
async fn a_writer_under_the_record_lock_waits_for_the_one_before_it_and_builds_on_its_write(
    pool: PgPool,
) {
    let world = World::seed(&pool, "alpha").await;
    let id = fresh(&pool, &world, 1001).await.id;
    let (release, hold) = oneshot::channel();
    let first = tokio::spawn(append(pool.clone(), id, "one", Some(hold)));
    until_locked(&pool).await;
    let second = tokio::spawn(append(pool.clone(), id, "two", None));

    until_blocked(&pool).await;
    release.send(()).unwrap();

    assert_eq!(
        (
            first.await.unwrap().unwrap(),
            second.await.unwrap().unwrap()
        ),
        (2, 3)
    );
    assert_eq!(read_record(&pool, id).await.unwrap().record.goal, "one two");
}

#[sqlx::test]
async fn a_patch_in_a_transaction_that_fails_is_not_written(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let id = fresh(&pool, &world, 1001).await.id;

    let failed: Result<(), StoreError> = db::transaction(&pool, async |conn| {
        patch_record(&mut *conn, id, input(1, Stage::Brief, goal("first"))).await?;
        patch_record(conn, id, input(1, Stage::Brief, goal("second"))).await?;
        Ok(())
    })
    .await;

    assert!(refusal(failed).starts_with("VersionConflict: "));
    let read = read_record(&pool, id).await.unwrap();
    assert_eq!((read.version, read.record.goal.as_str()), (1, ""));
}

#[sqlx::test]
async fn the_stage_of_the_writer_decides_what_a_patch_may_do_to_the_criteria(pool: PgPool) {
    use CriterionStatus::{Met, Missing, Partial, Waived};
    let world = World::seed(&pool, "alpha").await;
    let rest = || [criterion(2), criterion(3)];
    let cases: Vec<(&str, Stage, Vec<Criterion>, Option<&str>)> = vec![
        (
            "build rewords",
            Stage::Build,
            [vec![reworded(1, "new words")], rest().into()].concat(),
            Some(
                "CriteriaEditNotAllowed: Criteria are added or reworded in stage build: only the brief stage edits them; record a finding instead.",
            ),
        ),
        (
            "verify adds",
            Stage::Verify,
            [vec![criterion(1)], rest().into(), vec![criterion(4)]].concat(),
            Some(
                "CriteriaEditNotAllowed: Criteria are added or reworded in stage verify: only the brief stage edits them; record a finding instead.",
            ),
        ),
        (
            "brief rewords",
            Stage::Brief,
            [vec![reworded(1, "new words")], rest().into()].concat(),
            None,
        ),
        (
            "brief changes a status",
            Stage::Brief,
            [vec![with(1, Missing, &[])], rest().into()].concat(),
            Some(
                "StatusChangeNotAllowed: Criterion c1 changes status in stage brief: only a verify run records criterion status; leave status as it is.",
            ),
        ),
        (
            "build changes a status",
            Stage::Build,
            [vec![with(1, Missing, &[])], rest().into()].concat(),
            Some(
                "StatusChangeNotAllowed: Criterion c1 changes status in stage build: only a verify run records criterion status; leave status as it is.",
            ),
        ),
        (
            "verify marks missing",
            Stage::Verify,
            [vec![with(1, Missing, &[])], rest().into()].concat(),
            None,
        ),
        (
            "brief sets a status on a new criterion",
            Stage::Brief,
            vec![
                Criterion {
                    text: "new words".to_owned(),
                    ..with(1, Met, &["t1"])
                },
                criterion(2),
                criterion(3),
            ],
            Some(
                "StatusChangeNotAllowed: Criterion c1 changes status in stage brief: only a verify run records criterion status; leave status as it is.",
            ),
        ),
        (
            "met without proof",
            Stage::Verify,
            [vec![with(1, Met, &[])], rest().into()].concat(),
            Some(
                "ProofRequired: Criterion c1 cannot become met without proof: add at least one proof id in the same patch.",
            ),
        ),
        (
            "partial without proof",
            Stage::Verify,
            [vec![with(1, Partial, &[])], rest().into()].concat(),
            Some(
                "ProofRequired: Criterion c1 cannot become partial without proof: add at least one proof id in the same patch.",
            ),
        ),
        (
            "met with proof",
            Stage::Verify,
            [vec![with(1, Met, &["t1"])], rest().into()].concat(),
            None,
        ),
        (
            "waived and missing without proof",
            Stage::Verify,
            vec![with(1, Waived, &[]), with(2, Missing, &[]), criterion(3)],
            None,
        ),
    ];
    for (number, (name, stage, list, refused)) in (2000..).zip(cases) {
        let id = briefed(&pool, &world, number).await;
        let result = patch(&pool, id, 2, stage, criteria(list)).await;
        match refused {
            Some(sentence) => assert_eq!(refusal(result), sentence, "{name}"),
            None => assert_eq!(result.unwrap(), 3, "{name}"),
        }
    }
}

#[sqlx::test]
async fn other_fields_are_free_for_any_stage_while_the_criteria_stay_as_they_are(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let id = briefed(&pool, &world, 1001).await;
    let same = RecordPatch {
        handoff: Some("done".to_owned()),
        ..criteria(vec![criterion(1), criterion(2), criterion(3)])
    };

    assert_eq!(patch(&pool, id, 2, Stage::Build, same).await.unwrap(), 3);
}

#[sqlx::test]
async fn a_new_brief_keeps_the_verdict_of_each_criterion_whose_wording_stays(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let id = briefed(&pool, &world, 1001).await;
    let verified = vec![
        with(1, CriterionStatus::Met, &["t1"]),
        criterion(2),
        criterion(3),
    ];
    patch(&pool, id, 2, Stage::Verify, criteria(verified))
        .await
        .unwrap();
    let renumbered = vec![
        Criterion {
            id: "c1".to_owned(),
            ..criterion(3)
        },
        Criterion {
            id: "c2".to_owned(),
            ..criterion(1)
        },
        reworded(3, "new one"),
    ];

    patch(&pool, id, 3, Stage::Brief, criteria(renumbered))
        .await
        .unwrap();

    let stored = read_record(&pool, id).await.unwrap().record.criteria;
    let seen: Vec<_> = stored
        .iter()
        .map(|c| (c.id.as_str(), c.text.as_str(), c.status, c.proof.join(",")))
        .collect();
    assert_eq!(
        seen,
        [
            ("c1", "criterion 3", CriterionStatus::Open, String::new()),
            ("c2", "criterion 1", CriterionStatus::Met, "t1".to_owned()),
            ("c3", "new one", CriterionStatus::Open, String::new()),
        ]
    );

    let reworded = vec![
        criterion(1),
        reworded(2, "new words"),
        reworded(3, "new one"),
    ];
    patch(&pool, id, 4, Stage::Brief, criteria(reworded))
        .await
        .unwrap();
    let second = &read_record(&pool, id).await.unwrap().record.criteria[1];
    assert_eq!(
        (second.text.as_str(), second.status, second.proof.len()),
        ("new words", CriterionStatus::Open, 0)
    );
}
