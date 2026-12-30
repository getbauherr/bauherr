//! The Workspaces whose Tickets stand in one state each.

use bauherr_core::events::{Actor, AppEvent, Closed, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{Plan, VerifyKind};
use serde_json::json;

use super::db::{Account, Db, Item, Mirror, pull, titled};
use super::engine::{Rig, Work, criterion, owned};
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
struct Scenario {
    asked: i64,
    result: i64,
    closed: i64,
}

async fn failed_run(rig: &Rig<'_>, id: i64) -> anyhow::Result<()> {
    let claimed = rig.claim(id, Role::Builder, "x").await?;
    for _ in 0..2 {
        rig.engine
            .submit(claimed.run.id, claimed.token.expose(), &json!({}))
            .await?;
    }
    Ok(())
}

async fn stuck_verify(rig: &mut Rig<'_>) -> anyhow::Result<i64> {
    let id = rig.to_brief(false).await?;
    for n in [1, 2] {
        rig.patch(id, n).await?;
        rig.work(id, Work::verify(n, false)).await?;
    }
    Ok(id)
}

async fn stuck_silent(rig: &mut Rig<'_>) -> anyhow::Result<i64> {
    let id = rig.begin().await?;
    for round in [1, 2] {
        rig.asked(id, round).await?;
        rig.append(id, AppEvent::ReporterSilent {}, Actor::Factory)
            .await?;
        rig.advance(id).await?;
    }
    Ok(id)
}

async fn to_result(rig: &mut Rig<'_>) -> anyhow::Result<i64> {
    let id = rig.to_brief(false).await?;
    rig.patch(id, 1).await?;
    rig.work(id, Work::verify(1, true)).await?;
    Ok(id)
}

async fn scenario(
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
    let brief_card = rig.to_brief(true).await?;
    let verify_rounds = stuck_verify(rig).await?;
    let result = to_result(rig).await?;
    let accepted = to_result(rig).await?;
    rig.accept(accepted).await?;
    let waiting_checks = rig.to_brief(false).await?;
    rig.work(waiting_checks, Work::Build(1)).await?;
    rig.work(waiting_checks, Work::review(1)).await?;
    let reviewing = rig.to_brief(false).await?;
    rig.work(reviewing, Work::Build(1)).await?;
    let verifying = rig.to_brief(false).await?;
    rig.patch(verifying, 1).await?;
    rig.work(verifying, Work::review(1)).await?;
    let building = rig.to_brief(false).await?;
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

pub(super) async fn factory(db: &Db) -> anyhow::Result<()> {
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
        oidc_subject: Some("http://localhost:4010|po-oidc"),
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

const PLAN: [&str; 3] = [
    "Measure the baseline.",
    "Stream the export.",
    "Show the progress.",
];

async fn board(db: &Db, name: &str, slug: &str) -> anyhow::Result<(i64, i64)> {
    let workspace = db.workspace(name, slug).await?;
    let product = db
        .product(
            workspace,
            &format!("{name} App"),
            &format!("{slug}-app"),
            "active",
        )
        .await?;
    require_checks(db, product, true).await?;
    Ok((workspace, product))
}

pub(super) async fn board_relations(db: &Db) -> anyhow::Result<()> {
    let (workspace, product) = board(db, "Relations", "relations").await?;
    let mut rig = Rig::new(db, workspace, product);
    let mirror = db.mirror(workspace, product, "acme/app").await?;
    let head = rig.to_brief(false).await?;
    let mut items = vec![
        mirror
            .item(db, rig.number(head).await?, titled("Chain head"))
            .await?,
    ];
    let titles = [
        "Early bystander",
        "Chain middle",
        "Chain tail",
        "Parent epic",
        "Part open one",
        "Part open two",
    ];
    for title in titles {
        let id = rig.begin().await?;
        items.push(
            mirror
                .item(db, rig.number(id).await?, titled(title))
                .await?,
        );
    }
    let [head, _, middle, tail, parent, open_one, open_two] = items[..] else {
        anyhow::bail!("the relation Tickets are not all there");
    };
    let mut parts = vec![open_one, open_two];
    for (number, title) in [(5001, "Part finished one"), (5002, "Part finished two")] {
        let closed = Item {
            state: "closed",
            ..titled(title)
        };
        parts.push(mirror.item(db, number, closed).await?);
    }
    db.relation(workspace, head, middle, "blocks").await?;
    db.relation(workspace, middle, tail, "blocks").await?;
    for part in parts {
        db.relation(workspace, part, parent, "part-of").await?;
    }
    require_checks(db, product, false).await
}

async fn claimed_with(rig: &Rig<'_>, id: i64, steps: &[i64]) -> anyhow::Result<()> {
    rig.claim(id, Role::Builder, "seed-lane").await?;
    let now = crate::api::iso(chrono::Utc::now());
    let steps: Vec<_> = steps
        .iter()
        .map(|n| json!({ "at": now, "text": format!("Working on step {n}"), "planStep": n }))
        .collect();
    sqlx::query("UPDATE stage_runs SET steps = $2 WHERE record_id = $1 AND status = 'claimed'")
        .bind(id)
        .bind(json!(steps))
        .execute(&rig.db.pool)
        .await?;
    Ok(())
}

pub(super) async fn board_lanes(db: &Db) -> anyhow::Result<()> {
    let (workspace, product) = board(db, "Lanes", "lanes").await?;
    let mut rig = Rig::new(db, workspace, product);
    let mirror = db.mirror(workspace, product, "acme/app").await?;
    let waits = rig.to_brief(true).await?;
    let running = rig.to_brief(false).await?;
    let plan = RecordPatch {
        plan: Some(Plan {
            steps: owned(&PLAN),
        }),
        ..RecordPatch::default()
    };
    rig.edit(running, Stage::Brief, plan).await?;
    claimed_with(&rig, running, &[1, 2]).await?;
    let silent = rig.to_brief(false).await?;
    claimed_with(&rig, silent, &[1]).await?;
    sqlx::query(
        "UPDATE stage_runs SET updated_at = now() - interval '12 minutes' WHERE record_id = $1",
    )
    .bind(silent)
    .execute(&db.pool)
    .await?;
    let back = rig.to_brief(false).await?;
    rig.patch(back, 31).await?;
    rig.work(back, Work::verify(31, false)).await?;
    let lanes = [
        (waits, "Lane Brief waits"),
        (running, "Lane run with a plan"),
        (silent, "Lane run gone silent"),
        (back, "Lane ticket sent back"),
    ];
    for (id, title) in lanes {
        mirror
            .item(db, rig.number(id).await?, titled(title))
            .await?;
    }
    require_checks(db, product, false).await
}

pub(super) async fn handover(db: &Db) -> anyhow::Result<()> {
    let (workspace, product) = board(db, "Handover", "handover").await?;
    db.account(Account {
        email: "po-handover@example.com",
        role: "product-owner",
        assigned: Some((workspace, &[product])),
        ..Account::default()
    })
    .await?;
    let mut rig = Rig::new(db, workspace, product);
    let mirror = db.mirror(workspace, product, "acme/app").await?;
    let id = rig.begin().await?;
    let number = rig.number(id).await?;
    mirror
        .item(db, number, titled("Rename the handover column"))
        .await?;
    require_checks(db, product, false).await
}

pub(super) async fn stages(db: &Db) -> anyhow::Result<()> {
    let (workspace, product) = board(db, "Stages", "stages").await?;
    let mut rig = Rig::new(db, workspace, product);
    let mirror = db.mirror(workspace, product, "acme/app").await?;
    let building = rig.to_brief(false).await?;
    let brief = RecordPatch {
        goal: Some("Stage view of a build".to_owned()),
        criteria: Some(vec![
            criterion(
                1,
                "The export streams in chunks.",
                VerifyKind::Test,
                "Run the test",
            ),
            criterion(
                2,
                "The page shows the progress.",
                VerifyKind::Test,
                "Run the test",
            ),
        ]),
        constraints: Some(owned(&["Keep node --test for packages/runner."])),
        plan: Some(Plan {
            steps: owned(&PLAN),
        }),
        ..RecordPatch::default()
    };
    rig.edit(building, Stage::Brief, brief).await?;
    let stoppable = rig.to_brief(false).await?;
    rig.patch(stoppable, 21).await?;
    let waits = rig.to_brief(true).await?;
    let done = rig.to_brief(false).await?;
    rig.patch(done, 22).await?;
    rig.work(done, Work::verify(22, true)).await?;
    rig.accept(done).await?;
    let titles = [
        (building, "Stage view of a build"),
        (stoppable, "Stage view of a run to stop"),
        (waits, "Stage view of a Brief that waits"),
        (done, "Stage view of a finished ticket"),
    ];
    for (id, title) in titles {
        mirror
            .item(db, rig.number(id).await?, titled(title))
            .await?;
    }
    for n in [21, 22] {
        let head = format!("h{n}");
        mirror
            .item(db, n, pull(&head, &format!("Pull request {n}")))
            .await?;
    }
    require_checks(db, product, false).await
}
