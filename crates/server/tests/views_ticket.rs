#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use views_support::{Seeded, Spec, ev_with, record, seed};

struct Page {
    app: TestApp,
    world: Seeded,
    cookie: String,
}

async fn page(pool: PgPool) -> Page {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, cookie) = app.signed_in("admin@example.com", "admin").await;
    Page {
        app,
        world,
        cookie: format!("{cookie}; bauherr-ws=alpha"),
    }
}

impl Page {
    async fn ticket(&self, id: i64) -> Value {
        let reply = self
            .app
            .get_as(&self.cookie, &format!("/api/tickets/{id}"))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "ticket {id}");
        reply.json()
    }
}

#[sqlx::test]
async fn the_page_of_a_building_ticket_carries_view_relations_feed_and_the_may_flag(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let page = p.ticket(t.building).await;
    let view = &page["view"];
    assert_eq!(view["recordId"], t.building);
    assert_eq!(view["number"], 4);
    assert_eq!(view["title"], "Fix the export header");
    assert_eq!(
        (view["status"].as_str(), view["stage"].as_str()),
        (Some("building"), Some("build"))
    );
    assert_eq!(view["adopted"], json!({ "author": "bob", "pr": 50 }));
    assert_eq!(view["pullRequest"]["number"], 50);
    assert_eq!(view["pullRequest"]["url"], "https://forge.test/acme/app/50");
    assert_eq!(view["source"]["repo"], "acme/app");
    assert_eq!(view["canGoBack"], true);
    assert_eq!(view["runs"][0]["status"], "claimed");
    assert_eq!(view["runs"][0]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(page["feed"].as_array().unwrap().len(), 3);
    assert_eq!(
        page["relations"]["groups"]["blocks"][0]["recordId"],
        t.verifying
    );
    assert_eq!(page["relations"]["groups"]["blocks"][0]["stage"], "Verify");
    assert_eq!(page["may"], true);
    assert_eq!(page["steer"], json!([]));
    assert_eq!(page["builtShape"], Value::Null);
}

#[sqlx::test]
async fn status_stage_and_the_end_follow_the_events(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let cases = [
        (
            t.intake_queued,
            "queued",
            "intake",
            Value::Null,
            Value::Null,
        ),
        (
            t.intake_asking,
            "question-drafted",
            "intake",
            Value::Null,
            Value::Null,
        ),
        (
            t.brief_card,
            "brief-needs-approval",
            "brief",
            Value::Null,
            Value::Null,
        ),
        (t.done, "accepted", "done", json!("accepted"), Value::Null),
        (
            t.closed,
            "closed",
            "done",
            json!("closed"),
            json!("duplicate"),
        ),
        (
            t.old_closed,
            "closed",
            "done",
            json!("closed"),
            json!("not-planned"),
        ),
        (t.parked, "parked", "build", Value::Null, Value::Null),
        (t.stuck, "failed-runs", "build", Value::Null, Value::Null),
    ];
    for (id, status, stage, ended, closed_as) in cases {
        let view = &p.ticket(id).await["view"];
        assert_eq!(view["status"], status, "status of {id}");
        assert_eq!(view["stage"], stage, "stage of {id}");
        assert_eq!(view["ended"], ended, "ended of {id}");
        assert_eq!(view["closedAs"], closed_as, "closedAs of {id}");
    }
    assert_eq!(
        p.ticket(t.parked).await["view"]["parked"],
        "waiting for the vendor"
    );
    assert_eq!(
        p.ticket(t.stuck).await["view"]["card"]["reason"],
        "failed-runs"
    );
}

#[sqlx::test]
async fn a_missing_session_shows_only_while_the_ticket_waits_for_one(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let waiting = &p.ticket(t.verifying).await["view"];
    assert_eq!(waiting["status"], "waiting-for-session");
    assert_eq!(waiting["noSession"]["role"], "reviewer");
    assert_eq!(p.ticket(t.building).await["view"]["noSession"], Value::Null);
    assert_eq!(
        p.ticket(t.intake_queued).await["view"]["noSession"],
        Value::Null
    );
}

#[sqlx::test]
async fn the_intake_facts_come_only_with_an_intake_ticket_and_list_what_is_missing(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let facts = &p.ticket(t.intake_queued).await["view"]["facts"];
    assert_eq!(facts["missing"].as_array().unwrap().len(), 4);
    assert_eq!(facts["similar"][0]["number"], 7);
    for id in [t.building, t.brief_card, t.done] {
        assert_eq!(
            p.ticket(id).await["view"]["facts"],
            Value::Null,
            "ticket {id}"
        );
    }
}

#[sqlx::test]
async fn a_brief_card_shows_the_decision_mockups_and_similar_items(pool: PgPool) {
    let p = page(pool).await;
    let view = &p.ticket(p.world.tickets.brief_card).await["view"];
    assert_eq!(view["decision"]["ask"], "brief");
    assert_eq!(view["decision"]["recommended"], "approve");
    assert_eq!(view["decision"]["criteria"].as_array().unwrap().len(), 2);
    assert_eq!(view["mockups"][0]["caption"], "List (wide)");
    assert_eq!(view["mockups"][0]["screen"], "List");
    assert_eq!(view["card"]["card"], "brief");
    assert!(!view["similarItems"].as_array().unwrap().is_empty());
    assert_eq!(view["positions"], Value::Null);
}

#[sqlx::test]
async fn a_done_ticket_carries_its_cost_and_time(pool: PgPool) {
    let p = page(pool).await;
    let timing = &p.ticket(p.world.tickets.done).await["view"]["timing"];
    assert_eq!(timing["cost"]["costUsd"], 3.5);
    assert_eq!(timing["cost"]["runs"], 4);
    assert_eq!(timing["cost"]["measured"], 3);
    assert_eq!(timing["time"]["closed"], false);
    assert_eq!(timing["time"]["stays"][0]["stage"], "intake");
    let unpriced = &p.ticket(p.world.tickets.building).await["view"]["timing"]["cost"];
    assert_eq!(unpriced["costUsd"], Value::Null);
}

#[sqlx::test]
async fn an_archived_ticket_is_restorable_and_an_ended_one_cannot_be_archived(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let archived = record(
        &p.app.pool,
        &p.world.alpha,
        Spec::new(11, "build", "agents").events(vec![ev_with(
            60,
            "ticket.closed",
            json!({ "reason": "archived" }),
        )]),
    )
    .await;
    let view = &p.ticket(archived).await["view"];
    assert_eq!(
        (view["archived"].clone(), view["restorable"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(view["canArchive"], false);
    assert_eq!(p.ticket(t.done).await["view"]["canArchive"], false);
    assert_eq!(p.ticket(t.building).await["view"]["canArchive"], true);
}

#[sqlx::test]
async fn a_ticket_without_a_mirror_issue_still_reads(pool: PgPool) {
    let p = page(pool).await;
    let bare = record(
        &p.app.pool,
        &p.world.alpha,
        Spec::new(12, "intake", "agents").events(vec![ev_with(
            5,
            "intake.asked",
            json!({ "round": 1 }),
        )]),
    )
    .await;
    let view = &p.ticket(bare).await["view"];
    assert_eq!(view["number"], 12);
    assert_eq!(view["stage"], "intake");
}

#[sqlx::test]
async fn another_workspace_a_bad_id_and_the_wrong_role_are_an_empty_404(pool: PgPool) {
    let p = page(pool).await;
    let beta = p.world.beta_ticket;
    for path in [
        format!("/api/tickets/{beta}"),
        "/api/tickets/999999".to_owned(),
        "/api/tickets/0".to_owned(),
        "/api/tickets/abc".to_owned(),
        "/api/tickets/-4".to_owned(),
    ] {
        let reply = p.app.get_as(&p.cookie, &path).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert!(reply.body.is_empty(), "{path}");
    }
    let building = format!("/api/tickets/{}", p.world.tickets.building);
    let owner = p.app.session(p.world.product_owner).await;
    assert_eq!(
        p.app.get_as(&owner, &building).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(p.app.get(&building).await.status, StatusCode::UNAUTHORIZED);
    let beta_cookie = p.cookie.replace("alpha", "beta");
    assert_eq!(
        p.app.get_as(&beta_cookie, &building).await.status,
        StatusCode::NOT_FOUND,
        "the ticket of alpha through the beta Workspace"
    );
}

#[sqlx::test]
async fn the_built_outline_reads_as_a_diff_without_a_shape_and_as_drift_with_one(pool: PgPool) {
    let p = page(pool).await;
    let outline = json!({ "changes": [], "walkthrough": [], "notVerified": [], "outline": "Screen A\n- button", "cost": { "usd": 0, "runs": 0, "minutes": 0 } });
    let id = record(
        &p.app.pool,
        &p.world.alpha,
        Spec::new(13, "verify", "agents"),
    )
    .await;
    sqlx::query("UPDATE records SET data = jsonb_set(data, '{result}', $2) WHERE id = $1")
        .bind(id)
        .bind(&outline)
        .execute(&p.app.pool)
        .await
        .unwrap();
    let shape = &p.ticket(id).await["builtShape"];
    assert!(shape.is_array(), "{shape}");
    assert_eq!(
        shape,
        &json!([{ "mark": " ", "text": "Screen A" }, { "mark": "-", "text": " button" }])
    );
    assert!(
        shape[0].get("text").is_some() || shape[0].get("kind").is_some(),
        "{shape}"
    );

    sqlx::query("UPDATE records SET data = jsonb_set(data, '{shape}', '\"Screen A\\n- other\"') WHERE id = $1")
        .bind(id)
        .execute(&p.app.pool)
        .await
        .unwrap();
    let drift = &p.ticket(id).await["builtShape"];
    assert_eq!(
        drift,
        &json!([
            { "mark": " ", "text": "Screen A", "inPlan": true },
            { "mark": "-", "text": " button", "inPlan": false }
        ])
    );
}

#[sqlx::test]
async fn candidates_search_the_issues_of_the_product_and_refuse_a_long_query(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let path = |query: &str| {
        format!(
            "/api/tickets/{}/relations/candidates?query={query}",
            t.building
        )
    };
    let all = p.app.get_as(&p.cookie, &path("")).await;
    assert_eq!(all.status, StatusCode::OK);
    let numbers: Vec<i64> = all
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["number"].as_i64().unwrap())
        .collect();
    assert!(!numbers.contains(&4), "not the ticket itself");
    assert!(
        numbers.windows(2).all(|w| w[0] > w[1]),
        "newest first: {numbers:?}"
    );
    assert!(numbers.len() <= 20);

    let exact = p.app.get_as(&p.cookie, &path("%237")).await.json();
    assert_eq!(exact[0]["number"], 7);
    let by_title = p.app.get_as(&p.cookie, &path("flaky")).await.json();
    assert_eq!(by_title[0]["title"], "Flaky export test");

    let long = "a".repeat(201);
    assert_eq!(
        p.app.get_as(&p.cookie, &path(&long)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        p.app
            .get_as(&p.cookie, &path(&"a".repeat(200)))
            .await
            .status,
        StatusCode::OK
    );
    let bare = format!("/api/tickets/{}/relations/candidates", t.building);
    assert_eq!(
        p.app.get_as(&p.cookie, &bare).await.status,
        StatusCode::NOT_FOUND
    );
    let foreign = format!(
        "/api/tickets/{}/relations/candidates?query=",
        p.world.beta_ticket
    );
    assert_eq!(
        p.app.get_as(&p.cookie, &foreign).await.status,
        StatusCode::NOT_FOUND
    );
    let owner = p.app.session(p.world.product_owner).await;
    assert_eq!(
        p.app.get_as(&owner, &path("")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn the_criteria_checks_of_a_run_read_as_a_map_whether_empty_or_filled(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    for (stored, expected) in [
        (json!({}), json!({})),
        (
            json!({ "c1": "met", "c2": "open" }),
            json!({ "c1": "met", "c2": "open" }),
        ),
    ] {
        sqlx::query("UPDATE stage_runs SET criteria_checks = $1 WHERE record_id = $2")
            .bind(stored)
            .bind(t.building)
            .execute(&p.app.pool)
            .await
            .unwrap();
        let page = p.ticket(t.building).await;
        assert_eq!(page["view"]["runs"][0]["criteriaChecks"], expected);
    }
}

#[sqlx::test]
async fn staging_shows_once_both_staging_checks_of_the_merge_commit_passed(pool: PgPool) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let ws = p.world.alpha.workspace;
    let before = p.ticket(t.done).await;
    assert_eq!(before["view"]["staging"], Value::Null);
    assert_eq!(
        before["view"]["deployUnconfirmed"], false,
        "not deployed yet"
    );
    assert!(before["view"]["verifySince"].is_string());

    sqlx::query(
        "INSERT INTO events (workspace_id, record_id, type, actor, data) VALUES ($1, $2, 'ship.deployed', 'factory', '{}')",
    )
    .bind(ws)
    .bind(t.done)
    .execute(&p.app.pool)
    .await
    .unwrap();
    let unconfirmed = p.ticket(t.done).await;
    assert_eq!(unconfirmed["view"]["staging"], Value::Null);
    assert_eq!(unconfirmed["view"]["deployUnconfirmed"], true);

    for (name, url) in [
        ("Staging deployment", Some("https://staging.test/app")),
        ("Staging version", None),
    ] {
        sqlx::query(
            "INSERT INTO mirror_checks (workspace_id, item_id, sha, name, status, conclusion, url) \
             VALUES ($1, $2, 'm1', $3, 'completed', 'success', $4)",
        )
        .bind(ws)
        .bind(p.world.pull_item)
        .bind(name)
        .bind(url)
        .execute(&p.app.pool)
        .await
        .unwrap();
    }
    let confirmed = p.ticket(t.done).await;
    assert_eq!(confirmed["view"]["deployUnconfirmed"], false);
    assert_eq!(confirmed["view"]["staging"]["sha"], "m1");
    assert_eq!(
        confirmed["view"]["staging"]["url"],
        "https://staging.test/app"
    );
}

#[sqlx::test]
async fn a_pull_request_without_checks_for_an_hour_reads_as_not_started_with_its_cause(
    pool: PgPool,
) {
    let p = page(pool).await;
    let t = p.world.tickets;
    let alpha = &p.world.alpha;
    sqlx::query("UPDATE products SET required_checks = 'ci' WHERE id = $1")
        .bind(alpha.product)
        .execute(&p.app.pool)
        .await
        .unwrap();
    views_support::mirror_item(
        &p.app.pool,
        alpha,
        alpha.source,
        alpha.product,
        common::REPO,
        views_support::Item::pull(51, "Verify the export", vec![5]),
    )
    .await;
    sqlx::query(
        "UPDATE events SET created_at = created_at - interval '2 hours' \
         WHERE record_id = $1 AND type = 'build.submitted'",
    )
    .bind(t.verifying)
    .execute(&p.app.pool)
    .await
    .unwrap();
    let waiting = p.ticket(t.verifying).await["view"]["checksNotStarted"].clone();
    assert_eq!(waiting["recordId"], t.verifying);
    assert_eq!(waiting["cause"], "ci-down");
    assert_eq!(
        waiting["text"],
        "No workflow ran on the last 10 pull requests either: CI is down or missing."
    );
    assert_eq!(
        p.ticket(t.building).await["view"]["checksNotStarted"],
        Value::Null
    );
}
