//! The Workspaces of the memory editor, readiness, releases, requests and relations.

use super::db::{CURSOR, Db, Mirror, pull, titled};
use super::engine::Rig;
use super::fake::{self, RELATION_REPO, RELATION_TITLES};
use super::scenario::require_checks;
use bauherr_core::events::{Actor, AppEvent};
use serde_json::json;

pub(super) async fn memory_editor(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Memedit", "memedit").await?;
    let product = db
        .product(workspace, "Memedit App", "memedit-app", "observing")
        .await?;
    db.bauherr("memedit-bauherr@example.com", workspace).await?;
    db.bauherr("repofiles@example.com", workspace).await?;
    let version = "INSERT INTO memory_document_versions
        (workspace_id, product_id, scope, body, author, reason, created_at, updated_at)
        VALUES ($1, $2, $3, $4, 'seed', $5, $6::timestamptz, $6::timestamptz)";
    sqlx::query(version)
        .bind(None::<i64>)
        .bind(None::<i64>)
        .bind("factory")
        .bind("## All stages\n- Say what changed in the handoff.\n")
        .bind("edited")
        .bind("2026-11-01T09:00:00Z")
        .execute(&db.pool)
        .await?;
    let base = "## All stages\n- Use bun for every script.\n";
    let named = "- Name things as the screen names them.\n";
    let verify = "\n## Verify\n- Show every new screen in the proof.\n";
    let narrow = "\n## Verify\n- Show every new screen at 375 px in the proof.\n";
    for (reason, at, body) in [
        ("edited", "2026-11-03T09:00:00Z", format!("{base}{verify}")),
        (
            "retro",
            "2026-11-12T09:00:00Z",
            format!("{base}{named}{verify}"),
        ),
        (
            "edited",
            "2026-11-18T09:00:00Z",
            format!("{base}{named}{narrow}"),
        ),
    ] {
        sqlx::query(version)
            .bind(workspace)
            .bind(product)
            .bind("product")
            .bind(body)
            .bind(reason)
            .bind(at)
            .execute(&db.pool)
            .await?;
    }
    for (path, lines) in [
        ("AGENTS.md", 42),
        ("CLAUDE.md", 250),
        (".cursor/rules/style.mdc", 12),
        (".github/copilot-instructions.md", 9),
    ] {
        sqlx::query(
            "INSERT INTO repo_instruction_files (workspace_id, product_id, repo, path, lines, chars, commit, synced_at)
             VALUES ($1, $2, 'acme/app', $3, $4, $5, 'seed', now())",
        )
        .bind(workspace)
        .bind(product)
        .bind(path)
        .bind(lines)
        .bind(lines * 40)
        .execute(&db.pool)
        .await?;
    }
    Ok(())
}

/// A Workspace with one Product, its own GitHub Connection and the ticket source of `repo`.
async fn connected(
    db: &Db,
    (name, slug): (&str, &str),
    (product_name, product_slug): (&str, &str),
    repo: &str,
) -> anyhow::Result<(Mirror, i64)> {
    let workspace = db.workspace(name, slug).await?;
    let connection = db.github(workspace, &format!("GitHub {name}")).await?;
    let product = db
        .product(workspace, product_name, product_slug, "active")
        .await?;
    let source = db
        .source(workspace, product, connection, repo, Some(CURSOR))
        .await?;
    let mirror = Mirror {
        workspace,
        product,
        source,
        repo: repo.to_owned(),
    };
    Ok((mirror, connection))
}

pub(super) async fn readiness(db: &Db) -> anyhow::Result<()> {
    let (app, connection) = connected(
        db,
        ("Readiness", "readiness"),
        ("Readiness App", "readiness-app"),
        "ready/app",
    )
    .await?;
    let release_facts = json!({
        "stagingWorkflow": ".github/workflows/staging.yml",
        "productionWorkflow": ".github/workflows/production.yml",
        "versionInput": "version",
        "stagingAddress": "https://staging.example.com",
        "commitEndpoint": false,
        "lastVersion": "v0.6.0",
        "canWrite": true,
    });
    sqlx::query(
        "UPDATE ticket_sources SET default_branch = 'main', branch_protected = 'unknown', has_agents_file = false,
           issue_form_count = 0, facts_at = now(), release_facts = $2 WHERE id = $1",
    )
    .bind(app.source)
    .bind(release_facts)
    .execute(&db.pool)
    .await?;
    sqlx::query("INSERT INTO instance_state (key, value) VALUES ($1, $2)")
        .bind(format!("risk-suggestions:{}", app.source))
        .bind(json!([{ "name": "auth", "paths": ["src/auth/**"] }]))
        .execute(&db.pool)
        .await?;
    let forge = fake::shared();
    let open = forge
        .pull_requests(&app.repo)
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("{} has no pull request in the fake forge", app.repo))?;
    let item = app
        .item(db, open.number, pull(&open.head_sha, &open.title))
        .await?;
    for name in ["lint", "test"] {
        sqlx::query(
            "INSERT INTO mirror_checks (workspace_id, item_id, sha, name, status, conclusion)
             VALUES ($1, $2, $3, $4, 'completed', 'success')",
        )
        .bind(app.workspace)
        .bind(item)
        .bind(&open.head_sha)
        .bind(name)
        .execute(&db.pool)
        .await?;
    }
    waiting(db, app.workspace, connection).await
}

/// A Ticket whose pull request waits for its required check.
async fn waiting(db: &Db, workspace: i64, connection: i64) -> anyhow::Result<()> {
    let repo = "ready/wait";
    let product = db
        .product(workspace, "Waiting App", "waiting-app", "active")
        .await?;
    require_checks(db, product, true).await?;
    let source = db
        .source(workspace, product, connection, repo, Some(CURSOR))
        .await?;
    let mirror = Mirror {
        workspace,
        product,
        source,
        repo: repo.to_owned(),
    };
    let forge = fake::shared();
    let (Some(issue), Some(open)) = (
        forge.issues(repo).into_iter().next(),
        forge.pull_requests(repo).into_iter().next(),
    ) else {
        anyhow::bail!("{repo} has no issue and pull request in the fake forge");
    };
    mirror.item(db, issue.number, titled(&issue.title)).await?;
    let item = mirror
        .item(db, open.number, pull(&open.head_sha, &open.title))
        .await?;
    sqlx::query("UPDATE mirror_items SET head_ref = $2 WHERE id = $1")
        .bind(item)
        .bind(&open.head)
        .execute(&db.pool)
        .await?;
    let rig = Rig::new(db, workspace, product);
    let id = rig
        .create(
            repo,
            issue.number,
            bauherr_core::record::schema::RecordType::Change,
            None,
        )
        .await?
        .id;
    rig.append(id, AppEvent::IntakeAccepted {}, Actor::Factory)
        .await?;
    rig.approve_brief(id).await?;
    let built = AppEvent::BuildSubmitted {
        run_id: "1".to_owned(),
        patch_id: "p1".to_owned(),
        head_sha: open.head_sha.clone(),
        pr: open.number,
    };
    rig.append(id, built, Actor::Agent).await?;
    sqlx::query("UPDATE events SET created_at = now() - interval '3 hours' WHERE record_id = $1")
        .bind(id)
        .execute(&db.pool)
        .await?;
    sqlx::query("UPDATE records SET stage = 'verify', waiting_on = 'agents' WHERE id = $1")
        .bind(id)
        .execute(&db.pool)
        .await?;
    Ok(())
}

pub(super) async fn releases_check(db: &Db) -> anyhow::Result<()> {
    connected(
        db,
        ("Relcheck", "relcheck"),
        ("Unread App", "unread-app"),
        "relcheck/missing",
    )
    .await?;
    Ok(())
}

pub(super) async fn requests(db: &Db) -> anyhow::Result<()> {
    connected(
        db,
        ("Requests", "requests"),
        ("Requests App", "requests-app"),
        "requests/app",
    )
    .await?;
    Ok(())
}

pub(super) async fn requests_switch(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Request switch", "request-switch").await?;
    let connection = db.github(workspace, "GitHub Switch").await?;
    for (slug, name, repo, number, title) in [
        (
            "switch-alpha",
            "Switch Alpha",
            "switch/alpha",
            11,
            "Alpha needs a dark footer",
        ),
        (
            "switch-beta",
            "Switch Beta",
            "switch/beta",
            21,
            "Beta loses the cart on reload",
        ),
    ] {
        let product = db.product(workspace, name, slug, "active").await?;
        let source = db
            .source(workspace, product, connection, repo, Some(CURSOR))
            .await?;
        db.repository(workspace, product, repo).await?;
        let mirror = Mirror {
            workspace,
            product,
            source,
            repo: repo.to_owned(),
        };
        mirror.item(db, number, titled(title)).await?;
        let rig = Rig::new(db, workspace, product);
        let kind = bauherr_core::record::schema::RecordType::Bug;
        let id = rig.create(repo, number, kind, None).await?.id;
        sqlx::query(
            "UPDATE records SET stage = 'build', created_at = now() - interval '1 day' WHERE id = $1",
        )
        .bind(id)
        .execute(&db.pool)
        .await?;
    }
    Ok(())
}

pub(super) async fn ticket_relations(db: &Db) -> anyhow::Result<()> {
    let (mirror, _) = connected(
        db,
        ("Relbox", "relbox"),
        ("Relbox App", "relbox-app"),
        RELATION_REPO,
    )
    .await?;
    let rig = Rig::new(db, mirror.workspace, mirror.product);
    let mut items = Vec::with_capacity(RELATION_TITLES.len());
    for (number, title) in (1..).zip(RELATION_TITLES.iter()) {
        items.push(mirror.item(db, number, titled(title)).await?);
        let kind = bauherr_core::record::schema::RecordType::Change;
        rig.create(RELATION_REPO, number, kind, None).await?;
    }
    for (from, to, kind) in [
        (1, 2, "part-of"),
        (3, 1, "blocks"),
        (1, 4, "blocks"),
        (1, 5, "relates-to"),
        (8, 7, "blocks"),
    ] {
        db.relation(mirror.workspace, items[from - 1], items[to - 1], kind)
            .await?;
    }
    Ok(())
}
