//! The Workspaces whose Tickets stand in one state each.

use bauherr_core::events::{Actor, AppEvent, Closed, Stage};
use bauherr_core::lifecycle::Role;
use serde_json::json;

use super::db::{Account, Db, Mirror, titled};
use super::engine::{Rig, Work};
use crate::store::records::{WaitingOn, set_parked, set_projection};

const FACTORY_TITLES: [&str; 16] = [
    "Queued for triage",
    "Triage in progress",
    "PDF report shows wrong year",
    "Import skips empty rows",
    "Reporter went silent",
    "Brief being drafted",
    "Export fails for large files",
    "Rename report columns",
    "Tag filter keeps failing",
    "Speed up measure search",
    "Review of the export patch",
    "Review of the date filter",
    "Add target-year check",
    "Fix date format",
    "Login broken on Safari",
    "Parked behind the Brief limit",
];

const REQUEST_TITLES: [&str; 16] = [
    "Request just received",
    "Request being read",
    "The factory asked me a question",
    "Request held up",
    "Request with no answer",
    "Plan being written",
    "Plan waiting for my approval",
    "Request being built",
    "Request sent back often",
    "Request waiting for checks",
    "Request being reviewed",
    "Request being tested",
    "Change ready to try",
    "Request that went live",
    "Request that was discarded",
    "Request waiting for the team",
];

/// The Tickets of a scenario a later step changes.
pub(super) struct Scenario {
    asked: i64,
    result: i64,
    closed: i64,
}

pub(super) async fn failed_run(rig: &Rig<'_>, id: i64) -> anyhow::Result<()> {
    let claimed = rig.claim(id, Role::Builder, "x").await?;
    for _ in 0..2 {
        rig.engine
            .submit(claimed.run.id, claimed.token.expose(), &json!({}))
            .await?;
    }
    Ok(())
}

pub(super) async fn stuck_verify(rig: &mut Rig<'_>) -> anyhow::Result<i64> {
    let id = rig.until_brief(false).await?;
    for n in [1, 2] {
        rig.patch(id, n).await?;
        rig.work(id, Work::verify(n, false)).await?;
    }
    Ok(id)
}

pub(super) async fn stuck_silent(rig: &mut Rig<'_>) -> anyhow::Result<i64> {
    let id = rig.begin().await?;
    for round in [1, 2] {
        rig.asked(id, round).await?;
        rig.append(id, AppEvent::ReporterSilent {}, Actor::Factory)
            .await?;
        rig.advance(id).await?;
    }
    Ok(id)
}

pub(super) async fn to_result(rig: &mut Rig<'_>) -> anyhow::Result<i64> {
    let id = rig.until_brief(false).await?;
    rig.patch(id, 1).await?;
    rig.work(id, Work::verify(1, true)).await?;
    Ok(id)
}

pub(super) async fn scenario(
    rig: &mut Rig<'_>,
    mirror: &Mirror,
    titles: &[&str; 16],
) -> anyhow::Result<Scenario> {
    let asked = rig.begin().await?;
    rig.asked(asked, 1).await?;
    let failed = rig.begin().await?;
    failed_run(rig, failed).await?;
    failed_run(rig, failed).await?;
    let closed = rig.begin().await?;
    let discarded = AppEvent::TicketClosed {
        reason: Closed::Discarded,
        note: None,
    };
    rig.append(closed, discarded, Actor::Owner).await?;
    rig.advance(closed).await?;
    sqlx::query("UPDATE stage_runs SET status = 'released' WHERE record_id = $1")
        .bind(closed)
        .execute(&rig.db.pool)
        .await?;
    let parked = rig.fresh().await?;
    set_parked(&rig.db.pool, parked, Some("limit reached")).await?;
    set_projection(&rig.db.pool, parked, Stage::Brief, WaitingOn::Nobody).await?;
    let silent = stuck_silent(rig).await?;
    let brief_card = rig.until_brief(true).await?;
    let verify_rounds = stuck_verify(rig).await?;
    let result = to_result(rig).await?;
    let accepted = to_result(rig).await?;
    rig.accept(accepted).await?;
    let waiting_checks = rig.until_brief(false).await?;
    rig.work(waiting_checks, Work::Build(1)).await?;
    rig.work(waiting_checks, Work::review(1)).await?;
    let reviewing = rig.until_brief(false).await?;
    rig.work(reviewing, Work::Build(1)).await?;
    let verifying = rig.until_brief(false).await?;
    rig.patch(verifying, 1).await?;
    rig.work(verifying, Work::review(1)).await?;
    let building = rig.until_brief(false).await?;
    let brief_queued = rig.begin().await?;
    rig.work(brief_queued, Work::Accept).await?;
    let working = rig.begin().await?;
    rig.claim(working, Role::Builder, "worker-1").await?;
    let queued = rig.begin().await?;
    let ids = [
        queued,
        working,
        asked,
        failed,
        silent,
        brief_queued,
        brief_card,
        building,
        verify_rounds,
        waiting_checks,
        reviewing,
        verifying,
        result,
        accepted,
        closed,
        parked,
    ];
    for (id, title) in ids.into_iter().zip(titles) {
        mirror
            .item(rig.db, rig.number(id).await?, titled(title))
            .await?;
    }
    Ok(Scenario {
        asked,
        result,
        closed,
    })
}

pub(super) async fn factory(db: &Db, oidc_issuer: &str) -> anyhow::Result<()> {
    let oidc_subject = format!("{oidc_issuer}|po-oidc");
    let workspace = db.workspace("Factory", "factory").await?;
    let product = db
        .product(workspace, "Factory App", "factory-app", "active")
        .await?;
    let owner = Account {
        role: "product-owner",
        assigned: Some((workspace, &[product])),
        ..Account::default()
    };
    db.account(Account {
        email: "po-factory@example.com",
        ..owner
    })
    .await?;
    db.account(Account {
        email: "po-none@example.com",
        role: "product-owner",
        ..Account::default()
    })
    .await?;
    db.account(Account {
        email: "po-oidc@example.com",
        role: "product-owner",
        oidc_subject: Some(&oidc_subject),
        assigned: Some((workspace, &[product])),
        ..Account::default()
    })
    .await?;
    let mut rig = Rig::new(db, workspace, product);
    require_checks(db, product, true).await?;
    let mirror = db.mirror(workspace, product, "acme/app").await?;
    scenario(&mut rig, &mirror, &FACTORY_TITLES).await?;
    let queued: i64 = sqlx::query_scalar(
        "SELECT record_id FROM stage_runs WHERE workspace_id = $1 AND role = 'reviewer' AND status = 'queued'
         ORDER BY id LIMIT 1",
    )
    .bind(workspace)
    .fetch_one(&db.pool)
    .await?;
    rig.claim(queued, Role::Reviewer, "worker-2").await?;
    rig.connect_sessions(&[Role::Builder, Role::Reviewer])
        .await?;
    for title in ["Reorder first", "Reorder second"] {
        let id = rig.begin().await?;
        mirror
            .item(db, rig.number(id).await?, titled(title))
            .await?;
    }
    require_checks(db, product, false).await
}

/// While a Product is seeded its Tickets wait for required checks, as the seeded states assume.
pub(super) async fn require_checks(db: &Db, product: i64, on: bool) -> anyhow::Result<()> {
    sqlx::query("UPDATE products SET required_checks = $2 WHERE id = $1")
        .bind(product)
        .bind(on.then_some("test"))
        .execute(&db.pool)
        .await?;
    Ok(())
}

pub(super) async fn request_list(db: &Db) -> anyhow::Result<()> {
    const LOGIN: &str = "po-requests-gh";
    let workspace = db.workspace("Request list", "request-list").await?;
    let product = db
        .product(workspace, "Requests App", "request-list-app", "active")
        .await?;
    let empty = db
        .product(workspace, "Requests Empty", "request-list-empty", "active")
        .await?;
    db.account(Account {
        email: "po-requests@example.com",
        role: "product-owner",
        github_login: Some(LOGIN),
        assigned: Some((workspace, &[product, empty])),
        ..Account::default()
    })
    .await?;
    let mut rig = Rig::new(db, workspace, product);
    require_checks(db, product, true).await?;
    let mirror = db.mirror(workspace, product, "acme/app").await?;
    let made = scenario(&mut rig, &mirror, &REQUEST_TITLES).await?;
    for (id, kind) in [
        (made.asked, "bug"),
        (made.result, "change"),
        (made.closed, "bug"),
    ] {
        sqlx::query(
            "UPDATE records SET data = jsonb_set(jsonb_set(data, '{source,reporter}', to_jsonb($2::text)),
               '{type}', to_jsonb($3::text)) WHERE id = $1",
        )
        .bind(id)
        .bind(LOGIN)
        .bind(kind)
        .execute(&db.pool)
        .await?;
    }
    require_checks(db, product, false).await
}

pub(super) const PLAN: [&str; 3] = [
    "Measure the baseline.",
    "Stream the export.",
    "Show the progress.",
];
