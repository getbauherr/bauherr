//! The board, handover and stage Workspaces.

use super::db::{Account, Db, Item, pull, titled};
use super::engine::{Rig, Work, criterion, owned};
use super::scenario::{PLAN, require_checks};
use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{Plan, VerifyKind};
use serde_json::json;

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
    let head = rig.until_brief(false).await?;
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
    let waits = rig.until_brief(true).await?;
    let running = rig.until_brief(false).await?;
    let plan = RecordPatch {
        plan: Some(Plan {
            steps: owned(&PLAN),
        }),
        ..RecordPatch::default()
    };
    rig.edit(running, Stage::Brief, plan).await?;
    claimed_with(&rig, running, &[1, 2]).await?;
    let silent = rig.until_brief(false).await?;
    claimed_with(&rig, silent, &[1]).await?;
    sqlx::query(
        "UPDATE stage_runs SET updated_at = now() - interval '12 minutes' WHERE record_id = $1",
    )
    .bind(silent)
    .execute(&db.pool)
    .await?;
    let back = rig.until_brief(false).await?;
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
    let building = rig.until_brief(false).await?;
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
    let stoppable = rig.until_brief(false).await?;
    rig.patch(stoppable, 21).await?;
    let waits = rig.until_brief(true).await?;
    let done = rig.until_brief(false).await?;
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
