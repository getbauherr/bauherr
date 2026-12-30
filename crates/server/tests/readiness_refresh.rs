#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;

use bauherr_core::readiness::{
    Change, CheckId, Fix, RELEASE_CHECK_IDS, ReleaseFacts, ReleaseMode, RiskSuggestion, Status,
};
use bauherr_core::views::iso::iso;
use bauherr_forge::ForgeError;
use bauherr_forge::fake::{Failure, FakeForge, Op};
use bauherr_server::clock::Clock;
use bauherr_server::readiness::{LastCheck, load_last_check, save_risk_suggestions};
use chrono::TimeDelta;
use common::REPO;
use readiness_support::Bench;
use sqlx::PgPool;

const STAGING: &str =
    "on:\n  push:\n    branches: [main]\njobs:\n  deploy:\n    environment: staging\n";
const NOTHING: &str = "jobs:\n  build:\n    runs-on: ubuntu-latest\n";
const WITH_VERSION: &str = "on:\n  workflow_dispatch:\n    inputs:\n      version:\n        required: true\njobs:\n  deploy:\n    environment: production\n";
const WITHOUT_INPUT: &str =
    "on:\n  workflow_dispatch:\njobs:\n  deploy:\n    environment: production\n";

#[derive(Clone, Copy, PartialEq)]
enum Piece {
    StagingDeploy,
    StagingAddress,
    VersionInput,
    CommitEndpoint,
    LastVersion,
    Rights,
}

fn furnish(forge: &FakeForge, without: &[Piece]) {
    let lacks = |piece| without.contains(&piece);
    let staging = if lacks(Piece::StagingDeploy) {
        NOTHING
    } else {
        STAGING
    };
    let sha = forge
        .commit(REPO, "main", ".github/workflows/staging.yml", staging)
        .unwrap();
    let production = if lacks(Piece::VersionInput) {
        WITHOUT_INPUT
    } else {
        WITH_VERSION
    };
    forge
        .commit(REPO, "main", ".github/workflows/production.yml", production)
        .unwrap();
    let url = (!lacks(Piece::StagingAddress)).then(|| "https://staging.example.com".to_owned());
    forge.set_deployment(
        REPO,
        "staging",
        Some(bauherr_forge::Deployment {
            sha: sha.clone(),
            url,
            state: bauherr_forge::DeploymentState::Success,
        }),
    );
    forge.set_commit_endpoint(REPO, !lacks(Piece::CommitEndpoint));
    forge.set_can_write(REPO, !lacks(Piece::Rights));
    if !lacks(Piece::LastVersion) {
        forge.add_tag(REPO, "v0.6.0", Some(&sha));
    }
}

async fn started(pool: PgPool, without: &[Piece]) -> Bench {
    let bench = Bench::new(pool).await;
    furnish(&bench.app.forge, without);
    let refreshed = bench.refresh(true).await;
    assert_eq!(refreshed.errors, Vec::<String>::new());
    bench
}

fn release_items(view: &bauherr_server::readiness::ReadinessView) -> Vec<(CheckId, Status)> {
    view.items
        .iter()
        .filter(|item| RELEASE_CHECK_IDS.contains(&item.finding.id))
        .map(|item| (item.finding.id, item.finding.status))
        .collect()
}

#[sqlx::test]
async fn before_the_first_read_what_needs_the_repository_is_unknown(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let view = bench.view().await;
    let unknown: Vec<CheckId> = view
        .items
        .iter()
        .filter(|item| item.finding.status == Status::Unknown)
        .map(|item| item.finding.id)
        .collect();
    let mut expected = vec![
        CheckId::RequiredChecks,
        CheckId::CiRuns,
        CheckId::AgentsFile,
        CheckId::IssueForms,
        CheckId::BranchProtection,
    ];
    expected.extend(RELEASE_CHECK_IDS);
    assert_eq!(unknown, expected);
    assert_eq!(view.checked_at, None);
    assert_eq!(view.repo.as_deref(), Some(REPO));
    assert!(view.release.blocked);
}

#[sqlx::test]
async fn the_daily_check_stores_the_facts_the_suggestions_and_the_time(pool: PgPool) {
    let bench = Bench::new(pool).await;
    bench
        .app
        .forge
        .commit(REPO, "main", "src/auth/login.ts", "x")
        .unwrap();

    let refreshed = bench.refresh(true).await;

    assert_eq!((refreshed.checked, refreshed.errors.len()), (1, 0));
    let view = bench.view().await;
    assert_eq!(view.checked_at, Some(iso(&bench.app.clock.now())));
    let risk = view
        .items
        .iter()
        .find(|item| item.finding.id == CheckId::RiskAreas)
        .unwrap();
    assert_eq!(risk.finding.status, Status::Ready);
    let suggestions: Vec<RiskSuggestion> = serde_json::from_value(
        sqlx::query_scalar("SELECT value FROM instance_state WHERE key LIKE 'risk-suggestions:%'")
            .fetch_one(&bench.app.pool)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        suggestions,
        [RiskSuggestion {
            name: "auth".to_owned(),
            paths: vec!["src/auth/**".to_owned()],
        }]
    );
    assert_eq!(
        *bench.releases.sources.lock().unwrap(),
        [bench.world.source]
    );
}

#[sqlx::test]
async fn suggestions_are_the_fix_of_a_gap_without_risk_areas(pool: PgPool) {
    let bench = Bench::new(pool).await;
    bench.sql("UPDATE products SET risk_areas = '[]'").await;
    bench
        .app
        .forge
        .commit(REPO, "main", "src/auth/login.ts", "x")
        .unwrap();
    bench.refresh(true).await;

    let view = bench.view().await;

    let risk = view
        .items
        .iter()
        .find(|item| item.finding.id == CheckId::RiskAreas)
        .unwrap();
    assert!(matches!(
        &risk.finding.fix,
        Some(Fix::Setting { change: Change::RiskAreas { sets }, .. }) if sets[0].name == "auth"
    ));
}

#[sqlx::test]
async fn the_last_check_is_kept_per_source_and_cleared_by_the_next_success(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let first = bench.app.clock.now();
    bench.app.forge.fail(Failure {
        op: Op::GetRepository,
        error: ForgeError::Rejected {
            message: "forge denied".to_owned(),
            status: 403,
        },
        repo: None,
        number: None,
        times: Some(1),
        after_effect: false,
    });

    let failed = bench.refresh(true).await;

    assert_eq!(failed.checked, 0);
    assert_eq!(failed.errors.len(), 1);
    assert!(failed.errors[0].starts_with(&format!("{REPO}: ")));
    assert!(failed.errors[0].contains("forge denied"));
    let stored = load_last_check(&bench.app.pool, bench.world.source)
        .await
        .unwrap();
    assert_eq!(
        stored.as_ref().map(|check| check.at.clone()),
        Some(iso(&first))
    );
    assert!(stored.unwrap().error.unwrap().contains("forge denied"));
    assert_eq!(
        bench.view().await.checked_at,
        None,
        "the facts stay as they were"
    );

    bench.app.clock.advance(TimeDelta::hours(1));
    assert_eq!(bench.refresh(true).await.checked, 1);
    assert_eq!(
        load_last_check(&bench.app.pool, bench.world.source)
            .await
            .unwrap(),
        Some(LastCheck {
            at: iso(&bench.app.clock.now()),
            error: None
        })
    );
}

#[sqlx::test]
async fn a_failing_check_keeps_the_old_facts(pool: PgPool) {
    let bench = Bench::new(pool).await;
    bench.refresh(true).await;
    let before = bench.view().await.checked_at;
    bench.app.clock.advance(TimeDelta::hours(2));
    bench.app.forge.fail(Failure {
        op: Op::GetRepository,
        error: ForgeError::Rejected {
            message: "forge denied".to_owned(),
            status: 403,
        },
        repo: None,
        number: None,
        times: Some(1),
        after_effect: false,
    });

    let result = bench.refresh(true).await;

    assert_eq!(result.errors.len(), 1);
    assert_eq!(bench.view().await.checked_at, before);
}

#[sqlx::test]
async fn a_held_connection_is_skipped_until_the_hold_ends_unless_a_person_asks(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let now = bench.app.clock.now();
    bench.hold_until(Some(now + TimeDelta::hours(1))).await;

    let skipped = bench.refresh(false).await;

    assert_eq!((skipped.checked, skipped.errors.len()), (0, 0));
    assert_eq!(bench.app.forge.calls(), []);
    assert_eq!(
        load_last_check(&bench.app.pool, bench.world.source)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        bench.refresh(true).await.checked,
        1,
        "a person's check ignores the hold"
    );

    bench.hold_until(None).await;
    assert_eq!(bench.refresh(false).await.checked, 1);
}

#[sqlx::test]
async fn a_repository_with_every_piece_has_all_release_checks_ready_and_offers_the_release(
    pool: PgPool,
) {
    let bench = started(pool, &[]).await;

    let view = bench.view().await;

    let expected: Vec<_> = RELEASE_CHECK_IDS
        .iter()
        .map(|id| (*id, Status::Ready))
        .collect();
    assert_eq!(release_items(&view), expected);
    assert!(!view.release.blocked && view.release.offered);
}

#[sqlx::test]
async fn the_workflows_of_this_repository_make_every_release_check_ready(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let mut sha = String::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "yml") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let source = std::fs::read_to_string(&path).unwrap();
            sha = bench
                .app
                .forge
                .commit(REPO, "main", &format!(".github/workflows/{name}"), &source)
                .unwrap();
        }
    }
    let forge = &bench.app.forge;
    forge.set_deployment(
        REPO,
        "staging",
        Some(bauherr_forge::Deployment {
            sha: sha.clone(),
            url: Some("https://staging.example.com".to_owned()),
            state: bauherr_forge::DeploymentState::Success,
        }),
    );
    forge.set_commit_endpoint(REPO, true);
    forge.set_can_write(REPO, true);
    forge.add_tag(REPO, "v0.7.0", Some(&sha));
    bench.refresh(true).await;

    let view = bench.view().await;

    let expected: Vec<_> = RELEASE_CHECK_IDS
        .iter()
        .map(|id| (*id, Status::Ready))
        .collect();
    assert_eq!(release_items(&view), expected);
    let details: Vec<&str> = view
        .items
        .iter()
        .map(|item| item.finding.detail.as_str())
        .collect();
    for wanted in [
        "Workflow .github/workflows/staging.yml, environment staging.",
        "Workflow .github/workflows/deploy.yml, environment production.",
        "Input version, no rebuild needed.",
    ] {
        assert!(details.contains(&wanted), "{wanted}");
    }
}

async fn only_the_check_of_a_missing_piece_is_a_gap(pool: PgPool, piece: Piece, check: CheckId) {
    let bench = started(pool, &[piece]).await;

    let view = bench.view().await;

    let gaps: Vec<CheckId> = release_items(&view)
        .into_iter()
        .filter(|(_, status)| *status == Status::Gap)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(gaps, [check]);
    let gap = view
        .items
        .iter()
        .find(|item| item.finding.id == check)
        .unwrap();
    assert!(
        matches!(&gap.finding.fix, Some(Fix::Ticket { label, .. }) if label == "Make it a ticket")
    );
    assert!(view.release.blocked && !view.release.offered);
}

macro_rules! missing_piece {
    ($name:ident, $piece:expr, $check:expr) => {
        #[sqlx::test]
        async fn $name(pool: PgPool) {
            only_the_check_of_a_missing_piece_is_a_gap(pool, $piece, $check).await;
        }
    };
}

missing_piece!(
    a_missing_staging_deploy_blocks_the_release,
    Piece::StagingDeploy,
    CheckId::ReleaseStagingDeploy
);
missing_piece!(
    a_missing_staging_address_blocks_the_release,
    Piece::StagingAddress,
    CheckId::ReleaseStagingAddress
);
missing_piece!(
    a_missing_version_input_blocks_the_release,
    Piece::VersionInput,
    CheckId::ReleaseVersionInput
);
missing_piece!(
    a_missing_commit_endpoint_blocks_the_release,
    Piece::CommitEndpoint,
    CheckId::ReleaseCommitEndpoint
);
missing_piece!(
    a_missing_last_version_blocks_the_release,
    Piece::LastVersion,
    CheckId::ReleaseLastVersion
);
missing_piece!(
    missing_rights_block_the_release,
    Piece::Rights,
    CheckId::ReleaseRights
);

#[sqlx::test]
async fn the_highest_version_of_tags_and_releases_counts_even_without_a_release(pool: PgPool) {
    let bench = Bench::new(pool).await;
    furnish(&bench.app.forge, &[Piece::LastVersion]);
    bench.app.forge.add_tag(REPO, "v0.3.0", None);
    bench
        .app
        .forge
        .add_release(REPO, "v0.2.1", "sha1", "", None);
    bench.refresh(true).await;

    let view = bench.view().await;

    let found = view
        .items
        .iter()
        .find(|item| item.finding.id == CheckId::ReleaseLastVersion)
        .unwrap();
    assert_eq!(found.finding.status, Status::Ready);
    assert_eq!(found.finding.detail, "v0.3.0 (tags and releases).");
}

#[sqlx::test]
async fn rendering_reads_no_forge_and_the_facts_are_stored_on_the_source(pool: PgPool) {
    let bench = started(pool, &[]).await;
    let calls = bench.app.forge.calls().len();

    let view = bench.view().await;

    assert_eq!(bench.app.forge.calls().len(), calls);
    assert!(
        view.items
            .iter()
            .filter(|item| RELEASE_CHECK_IDS.contains(&item.finding.id))
            .all(|item| item.finding.status == Status::Ready)
    );
    let stored: serde_json::Value =
        sqlx::query_scalar("SELECT release_facts FROM ticket_sources WHERE id = $1")
            .bind(bench.world.source)
            .fetch_one(&bench.app.pool)
            .await
            .unwrap();
    let facts: ReleaseFacts = serde_json::from_value(stored).unwrap();
    assert_eq!(
        facts.staging_workflow.as_deref(),
        Some(".github/workflows/staging.yml")
    );
    assert_eq!(
        facts.production_workflow.as_deref(),
        Some(".github/workflows/production.yml")
    );
    assert_eq!(facts.version_input.as_deref(), Some("version"));
    assert_eq!(facts.last_version.as_deref(), Some("v0.6.0"));
    assert_eq!(facts.commit_endpoint, Some(true));
    assert!(facts.can_write);
}

#[sqlx::test]
async fn a_product_that_merges_straight_to_production_has_no_release_gaps(pool: PgPool) {
    let bench = started(pool, &[Piece::StagingDeploy, Piece::Rights]).await;
    bench.set_release_mode(ReleaseMode::Direct).await;

    let view = bench.view().await;

    assert_eq!(release_items(&view), []);
    assert_eq!(
        (
            view.release.mode,
            view.release.blocked,
            view.release.offered
        ),
        (ReleaseMode::Direct, false, false)
    );
}

#[sqlx::test]
async fn the_view_of_a_product_outside_the_workspace_is_none(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let mut filter = bench.filter();
    filter.workspace += 1000;
    let mut conn = bench.app.pool.acquire().await.unwrap();

    let view = bauherr_server::readiness::readiness(&mut conn, &filter)
        .await
        .unwrap();

    assert!(view.is_none());
}

#[sqlx::test]
async fn no_file_listing_forgets_the_suggestions(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let paths = vec!["src/auth/a.ts".to_owned()];
    save_risk_suggestions(&mut conn, bench.world.source, Some(&paths))
        .await
        .unwrap();
    let count = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM instance_state WHERE key LIKE 'risk-suggestions:%'",
        )
    };
    assert_eq!(count().fetch_one(&bench.app.pool).await.unwrap(), 1);

    save_risk_suggestions(&mut conn, bench.world.source, None)
        .await
        .unwrap();

    assert_eq!(count().fetch_one(&bench.app.pool).await.unwrap(), 0);
}

#[sqlx::test]
async fn a_stored_last_check_of_another_shape_reads_as_none(pool: PgPool) {
    let bench = Bench::new(pool).await;
    sqlx::query("INSERT INTO instance_state (key, value) VALUES ($1, '{\"at\": 3}')")
        .bind(format!("readiness-check:{}", bench.world.source))
        .execute(&bench.app.pool)
        .await
        .unwrap();

    let stored = load_last_check(&bench.app.pool, bench.world.source)
        .await
        .unwrap();

    assert_eq!(stored, None);
}

#[sqlx::test]
async fn nothing_is_held_up_without_finished_tickets(pool: PgPool) {
    let bench = Bench::new(pool).await;

    let view = bench.view().await;

    assert_eq!((view.held_up.tickets, view.held_up.seconds), (0, 0.0));
}
