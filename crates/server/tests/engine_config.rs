#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use bauherr_core::events::{Actor, Stage};
use bauherr_core::lifecycle::{CAPS, Role};
use bauherr_core::runs::schema::{DEFAULT_TIER, Tier};
use bauherr_server::engine::{lifecycle_config, pack};
use bauherr_server::store::events::read_events;
use engine_support::{BUILDER, Rig, intake};
use sqlx::PgPool;

#[sqlx::test]
async fn the_lifecycle_settings_of_a_ticket_come_from_its_product(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.record().await;
    let plain = lifecycle_config(rig.pool(), id).await.unwrap();
    assert_eq!(plain.caps, CAPS);
    assert_eq!(
        (plain.deploy_checks, plain.required_checks, plain.auto_close),
        (false, false, true)
    );
    assert_eq!((plain.deploy_wait_minutes, plain.risk_areas.len()), (60, 0));

    rig.set_product(
        "UPDATE products SET staging_url = 'https://staging.example', deploy_checks = 'deploy, smoke',
           deploy_wait_minutes = 15, risk_areas = '[\"security\",\"billing\"]', required_checks = 'ci, lint',
           auto_close = false
         WHERE id = $1",
    )
    .await;
    let set = lifecycle_config(rig.pool(), id).await.unwrap();
    assert_eq!(
        set.deploy_names,
        ["deploy", "smoke", "Staging deployment", "Staging version"]
    );
    assert_eq!(set.required_check_names, ["ci", "lint"]);
    assert_eq!(set.risk_areas, ["security", "billing"]);
    assert_eq!(
        (set.deploy_checks, set.required_checks, set.auto_close),
        (true, true, false)
    );
    assert_eq!(set.deploy_wait_minutes, 15);

    rig.set_product("UPDATE products SET staging_url = ' ', deploy_checks = ' ' WHERE id = $1")
        .await;
    let blank = lifecycle_config(rig.pool(), id).await.unwrap();
    assert_eq!((blank.deploy_checks, blank.deploy_names.len()), (false, 0));

    let unknown = lifecycle_config(rig.pool(), id + 1000).await.unwrap();
    assert_eq!(
        (unknown.deploy_wait_minutes, unknown.auto_close),
        (60, true)
    );
}

#[tokio::test]
async fn the_pack_names_the_skill_of_a_run_and_the_tier_of_a_role() {
    let dir = tempfile::tempdir().unwrap();
    let skills = dir.path().join("skills");
    std::fs::create_dir(&skills).unwrap();
    std::fs::write(skills.join("review.md"), "Review it.").unwrap();
    std::fs::write(skills.join("retro.md"), "Look back.").unwrap();
    std::fs::write(
        dir.path().join("pack.yaml"),
        "name: lean\nroles:\n  verifier:\n    tier: strong\n",
    )
    .unwrap();

    let review = pack::skill_for(dir.path(), Stage::Verify, Role::Reviewer).await;
    assert_eq!(review.as_deref(), Some("Review it."));
    assert_eq!(
        pack::skill_for(dir.path(), Stage::Build, Role::Builder).await,
        None
    );
    assert_eq!(
        pack::skill_for(dir.path(), Stage::Ship, Role::Builder).await,
        None
    );
    assert_eq!(pack::retro_skill(dir.path()).await.unwrap(), "Look back.");
    assert!(pack::request_skill(dir.path()).await.is_err());

    assert_eq!(
        pack::tier_for(dir.path(), Role::Verifier).await,
        Tier::Strong
    );
    assert_eq!(
        pack::tier_for(dir.path(), Role::Builder).await,
        DEFAULT_TIER
    );
    assert_eq!(pack::tier_for(&skills, Role::Verifier).await, DEFAULT_TIER);
    std::fs::write(dir.path().join("pack.yaml"), "roles: [").unwrap();
    assert_eq!(
        pack::tier_for(dir.path(), Role::Verifier).await,
        DEFAULT_TIER
    );
}

#[sqlx::test]
async fn an_accepted_intake_is_logged_as_the_agent(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.fresh().await;
    rig.accepted(id, BUILDER, &intake()).await;
    let events = read_events(rig.pool(), id).await.unwrap();
    let actors: Vec<Actor> = events.iter().map(|e| e.actor).collect();
    assert_eq!(actors, [Actor::Factory, Actor::Agent, Actor::Factory]);
}
