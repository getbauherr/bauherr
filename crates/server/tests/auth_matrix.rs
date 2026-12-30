#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use axum::routing::get;
use axum::{Json, Router};
use bauherr_core::record::schema::{RecordSource, RecordType, SourceForge, empty_record};
use bauherr_core::requests::comments_title;
use bauherr_server::api::extract::{
    Access, Account, Admin, AgentKey, Bauherr, ProductOwner, Session,
};
use bauherr_server::auth::access::{self, Assignment};
use bauherr_server::auth::accounts;
use bauherr_server::conversations::store::create_conversation;
use chrono::TimeDelta;
use common::{ORIGIN_URL, Reply, TestApp, account, assignment, membership, product, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

/// The actors of `port/design/api.md` 5 that need no resource: V, L, PO, B, A, in this order.
const ACTORS: [&str; 5] = ["V", "L", "PO", "B", "A"];

#[derive(Debug, Clone, Copy)]
enum Group {
    /// The same answer for everyone, never 401 or 404.
    Public,
    Session,
    ProductOwner,
    Bauherr,
    Admin,
    /// A session route asked about a resource that does not exist, or with an empty body it refuses with
    /// this status; the roles are in the area's own tests.
    Refused(u16),
    /// A route token: without it, 404 for everyone.
    Token,
}

impl Group {
    /// 200 stands for any 2xx.
    fn statuses(self, visitor: u16) -> [u16; 5] {
        match self {
            Self::Public => [visitor; 5],
            Self::Session | Self::ProductOwner => [401, 401, 200, 200, 200],
            Self::Bauherr => [401, 401, 404, 200, 200],
            Self::Admin => [401, 401, 404, 404, 200],
            Self::Refused(status) => [401, 401, status, status, status],
            Self::Token => [404; 5],
        }
    }
}

/// Every route of this slice with its group. A slice that adds routes adds its rows.
const ROWS: [(&str, &str, Group); 52] = [
    ("GET", "/api/auth/config", Group::Public),
    ("POST", "/api/auth/login", Group::Public),
    ("POST", "/api/auth/logout", Group::Session),
    ("POST", "/api/settings/api-key/rotate", Group::Bauherr),
    ("POST", "/api/settings/api-key/revoke", Group::Bauherr),
    ("GET", "/api/refs", Group::Bauherr),
    ("GET", "/api/board", Group::Bauherr),
    ("GET", "/api/inbox", Group::Bauherr),
    (
        "GET",
        "/api/board/lanes/intake?cursor=%7B%22rank%22:0%2C%22enteredAt%22:%221970-01-01T00:00:00.000Z%22%2C%22id%22:0%7D",
        Group::Bauherr,
    ),
    (
        "GET",
        "/api/inbox/more?cursor=%7B%22updatedAt%22:%222100-01-01T00:00:00.000Z%22%2C%22id%22:9223372036854775807%2C%22blocked%22:false%7D",
        Group::Bauherr,
    ),
    ("GET", "/api/requests", Group::ProductOwner),
    ("GET", "/api/requests/new", Group::ProductOwner),
    ("GET", "/api/insights", Group::Bauherr),
    ("GET", "/api/settings/api-key", Group::Bauherr),
    ("GET", "/api/settings/people", Group::Bauherr),
    ("GET", "/api/settings/products", Group::Bauherr),
    ("GET", "/api/settings/workspace", Group::Bauherr),
    ("GET", "/api/settings/audit", Group::Admin),
    ("GET", "/api/settings/connections", Group::Admin),
    ("GET", "/api/settings/health", Group::Admin),
    ("GET", "/api/settings/models", Group::Admin),
    ("GET", "/api/me", Group::Session),
    ("POST", "/api/workspace/select", Group::Bauherr),
    ("GET", "/api/releases", Group::Bauherr),
    ("POST", "/api/releases/1/notes/write", Group::Bauherr),
    ("POST", "/api/releases/1/notes/edit", Group::Bauherr),
    ("POST", "/api/releases/1/notes/add", Group::Bauherr),
    ("POST", "/api/releases/1/notes/remove", Group::Bauherr),
    ("POST", "/api/releases/1/start", Group::Bauherr),
    ("POST", "/api/releases/1/answer", Group::Bauherr),
    ("GET", "/api/settings/products/1", Group::Bauherr),
    ("GET", "/api/settings/products/1/connect", Group::Bauherr),
    ("POST", "/api/requests", Group::Refused(400)),
    ("POST", "/api/requests/1", Group::Refused(404)),
    ("POST", "/api/requests/product", Group::Refused(404)),
    (
        "POST",
        "/api/requests/records/1/conversation",
        Group::Refused(404),
    ),
    (
        "POST",
        "/api/requests/records/1/comments",
        Group::ProductOwner,
    ),
    ("GET", "/api/memory", Group::Bauherr),
    ("POST", "/api/memory/document", Group::Bauherr),
    ("GET", "/api/retros/start", Group::Bauherr),
    ("POST", "/api/retros", Group::Bauherr),
    ("GET", "/api/retros/1", Group::Refused(404)),
    ("POST", "/api/retros/1/opening", Group::Refused(404)),
    ("POST", "/api/retros/1/messages", Group::Refused(404)),
    ("POST", "/api/retros/1/accept", Group::Refused(404)),
    ("POST", "/api/retros/1/outcome", Group::Refused(404)),
    ("GET", "/api/retros/1/outcome", Group::Refused(404)),
    (
        "POST",
        "/api/retros/1/outcome/changes/decide",
        Group::Refused(404),
    ),
    (
        "POST",
        "/api/retros/1/outcome/changes/edit",
        Group::Refused(404),
    ),
    (
        "POST",
        "/api/retros/1/outcome/tickets/decide",
        Group::Refused(404),
    ),
    ("POST", "/api/retros/1/apply", Group::Refused(404)),
    ("POST", "/api/alerts/1", Group::Token),
];

struct Actors([Option<i64>; 5]);

impl Actors {
    async fn seed(app: &TestApp) -> Self {
        let pool = &app.pool;
        let acme = workspace(pool, "acme").await;
        let locked = account(pool, "locked@example.com", "admin").await;
        sqlx::query("UPDATE accounts SET lock_until = $2 WHERE id = $1")
            .bind(locked)
            .bind(app.state.clock.now() + TimeDelta::minutes(10))
            .execute(pool)
            .await
            .unwrap();
        let product_owner = account(pool, "po@example.com", "product-owner").await;
        let bauherr = account(pool, "b@example.com", "bauherr").await;
        membership(pool, product_owner, acme, "workspace").await;
        membership(pool, bauherr, acme, "workspace").await;
        // The first Product of a fresh database: id 1 in the rows.
        product(pool, acme, "shop").await;
        let admin = account(pool, "a@example.com", "admin").await;
        Self([
            None,
            Some(locked),
            Some(product_owner),
            Some(bauherr),
            Some(admin),
        ])
    }

    /// A fresh session per request: a route may end the sessions of its caller.
    async fn cookies(&self, app: &TestApp) -> [Option<String>; 5] {
        let mut cookies = [const { None }; 5];
        for (cookie, id) in cookies.iter_mut().zip(self.0) {
            if let Some(id) = id {
                *cookie = Some(app.session(id).await);
            }
        }
        cookies
    }
}

async fn ask(router: &Router, method: &str, path: &str, cookie: Option<&str>) -> Reply {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(ORIGIN, ORIGIN_URL)
        .header(CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    // A body that fits every typed action of the releases page; a body that does not fit is a 404.
    let body = if path.starts_with("/api/releases/") {
        r#"{"item":"","title":"","text":"","area":"","kind":"","version":"","run":"","option":""}"#
    } else {
        "{}"
    };
    let request = request.body(Body::from(body)).unwrap();
    Reply::of(router.clone().oneshot(request).await.unwrap()).await
}

/// Checks 2 and 3 of the checklist, and the status the group names.
fn check(reply: &Reply, expected: u16, case: &str) {
    let status = reply.status.as_u16();
    if expected == 200 {
        assert!(reply.status.is_success(), "{case}: {status}");
    } else {
        assert_eq!(status, expected, "{case}");
    }
    assert_ne!(status, 403, "{case}");
    match status {
        404 => assert_eq!(reply.text(), "", "{case}"),
        401 => assert_eq!(reply.text(), r#"{"error":"Sign in first."}"#, "{case}"),
        _ => {}
    }
}

#[sqlx::test]
async fn every_route_answers_each_actor_as_its_group_says(pool: PgPool) {
    let app = TestApp::with_flags(
        pool,
        &["--trusted-proxy-hops", "0", "--prices-refresh", "0"],
    );
    let actors = Actors::seed(&app).await;
    let router = app.router();

    let writes = api_settings_support::WRITES.map(|(path, admin_only)| {
        let group = if admin_only {
            Group::Admin
        } else {
            Group::Bauherr
        };
        ("POST", path, group)
    });
    for (method, path, group) in ROWS.into_iter().chain(writes) {
        let cookies = actors.cookies(&app).await;
        let visitor = ask(&router, method, path, None).await.status.as_u16();
        if matches!(group, Group::Public) {
            assert!(![401, 404].contains(&visitor), "{method} {path}: {visitor}");
        }
        for ((actor, cookie), expected) in ACTORS.iter().zip(&cookies).zip(group.statuses(visitor))
        {
            let reply = ask(&router, method, path, cookie.as_deref()).await;
            check(&reply, expected, &format!("{actor} {method} {path}"));
        }
    }
}

/// Row 120: the poll answers a Product owner like a visitor, with its own sentence.
#[sqlx::test]
async fn the_changes_poll_answers_a_bauherr_and_refuses_the_rest_with_401(pool: PgPool) {
    let app = TestApp::new(pool);
    let actors = Actors::seed(&app).await;
    let router = app.router();
    let cookies = actors.cookies(&app).await;
    let path = "/api/changes?tables=records,agent_sessions";
    for ((actor, cookie), allowed) in ACTORS
        .iter()
        .zip(&cookies)
        .zip([false, false, false, true, true])
    {
        let reply = ask(&router, "GET", path, cookie.as_deref()).await;
        if allowed {
            assert_eq!(reply.status.as_u16(), 200, "{actor}");
            assert_eq!(
                reply.json(),
                json!({ "v": 0, "stamps": { "records": null, "agent_sessions": null } }),
                "{actor}"
            );
        } else {
            assert_eq!(
                (reply.status.as_u16(), reply.text()),
                (401, r#"{"error":"unauthorized"}"#.to_owned()),
                "{actor}"
            );
        }
    }
    let bauherr = cookies[3].as_deref();
    let unknown = ask(&router, "GET", "/api/changes?tables=records,nope", bauherr).await;
    assert_eq!(
        (unknown.status.as_u16(), unknown.text()),
        (400, r#"{"error":"unknown table"}"#.to_owned())
    );
    let all = ask(&router, "GET", "/api/changes", bauherr).await;
    assert_eq!(all.json()["stamps"].as_object().unwrap().len(), 8);
}

/// The writes on tickets, the board, conversations and files. Each has a body and resources it can succeed on,
/// so that a role that may act gets a 2xx; every one also refuses a foreign Origin and another content type.
#[sqlx::test]
async fn every_ticket_and_file_write_answers_each_actor_as_its_group_says(pool: PgPool) {
    let app = TestApp::new(pool);
    let actors = Actors::seed(&app).await;
    let [_, _, po, ..] = actors.0;
    let pool = &app.pool;
    let acme: i64 = sqlx::query_scalar("SELECT id FROM workspaces WHERE slug = 'acme'")
        .fetch_one(pool)
        .await
        .unwrap();
    let p = product(pool, acme, "p").await;
    assignment(pool, po.unwrap(), acme, p).await;
    let ticket: i64 = sqlx::query_scalar(
        "INSERT INTO records (workspace_id, product_id, source_forge, source_repo, source_number, stage, \
           waiting_on, data) VALUES ($1, $2, 'github', 'acme/app', 1, 'build', 'agents', $3) RETURNING id",
    )
    .bind(acme)
    .bind(p)
    .bind(serde_json::to_value(empty_record(source(), RecordType::Bug)).unwrap())
    .fetch_one(pool)
    .await
    .unwrap();
    let chat = create_conversation(pool, acme, "Chat", None).await.unwrap();
    let request = create_conversation(pool, acme, &comments_title(ticket), Some(ticket))
        .await
        .unwrap();
    let on = |action: &str| format!("/api/tickets/{ticket}/{action}");
    let json = "application/json";
    let mut rows = vec![
        (
            "/api/board/move".to_owned(),
            json,
            r#"{"recordId":1,"afterId":null}"#,
            Group::Bauherr,
        ),
        (
            "/api/conversations".to_owned(),
            json,
            r#"{"title":"t"}"#,
            Group::Bauherr,
        ),
        (
            format!("/api/conversations/{chat}"),
            json,
            r#"{"text":"hi"}"#,
            Group::Bauherr,
        ),
        (
            format!("/api/conversations/{request}/files"),
            "text/plain",
            "hi",
            Group::ProductOwner,
        ),
    ];
    for (action, body) in [
        ("decide", r#"{"ask":"brief","choice":"approve","seq":0}"#),
        ("archive", "{}"),
        ("restore", "{}"),
        ("discard", "{}"),
        ("run/stop", "{}"),
        ("run/restart", "{}"),
        ("run/steer", r#"{"text":"hi"}"#),
        ("steer", r#"{"text":"hi"}"#),
        ("steer/undone", "{}"),
        ("refine/answer", r#"{"decisionId":"d1","option":"a"}"#),
        ("refine/pin", r#"{"attachment":1,"x":1,"y":1,"text":"t"}"#),
        ("refine/retry", r#"{"failedId":1}"#),
    ] {
        rows.push((on(action), json, body, Group::Bauherr));
    }
    let router = app.router();
    let send =
        async |path: &str, content_type: &str, body: &str, origin: &str, cookie: Option<&str>| {
            let mut request = Request::post(path)
                .header(ORIGIN, origin)
                .header(CONTENT_TYPE, content_type);
            if let Some(cookie) = cookie {
                request = request.header(COOKIE, cookie);
            }
            let request = request.body(Body::from(body.to_owned())).unwrap();
            Reply::of(router.clone().oneshot(request).await.unwrap()).await
        };
    for (path, content_type, body, group) in &rows {
        let cookies = actors.cookies(&app).await;
        let admin = cookies[4].as_deref();
        let foreign = send(path, content_type, body, "https://evil.example", admin).await;
        check(&foreign, 404, &format!("foreign origin {path}"));
        if *content_type == json {
            let typed = send(path, "text/plain", body, ORIGIN_URL, admin).await;
            assert_eq!(typed.status.as_u16(), 415, "{path}");
        }
        for ((actor, cookie), expected) in ACTORS.iter().zip(&cookies).zip(group.statuses(0)) {
            let reply = send(path, content_type, body, ORIGIN_URL, cookie.as_deref()).await;
            check(&reply, expected, &format!("{actor} {path}"));
        }
    }
}

fn source() -> RecordSource {
    RecordSource {
        forge: SourceForge::Github,
        repo: "acme/app".to_owned(),
        number: 1,
        reporter: "jo".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    }
}

fn seen(access: &Access) -> Json<Value> {
    let slugs: Vec<&str> = access.workspaces.iter().map(|w| w.slug.as_str()).collect();
    let current = access.current.as_ref().map(|w| w.slug.as_str());
    Json(json!({ "role": access.account.role, "workspaces": slugs, "current": current }))
}

fn guarded(app: &TestApp) -> Router {
    Router::new()
        .route("/session", get(|_: Session| async {}))
        .route(
            "/product-owner",
            get(|ProductOwner(access)| async move { seen(&access) }),
        )
        .route(
            "/bauherr",
            get(|Bauherr(access)| async move { seen(&access) }),
        )
        .route("/admin", get(|Admin(access)| async move { seen(&access) }))
        .route(
            "/agent",
            get(|key: AgentKey| async move { Json(key.workspace_id) }),
        )
        .with_state(app.state.clone())
}

#[sqlx::test]
async fn each_extractor_admits_its_roles_and_refuses_the_rest(pool: PgPool) {
    let app = TestApp::new(pool);
    let actors = Actors::seed(&app).await;
    let router = guarded(&app);
    let cookies = actors.cookies(&app).await;
    let cases = [
        ("/session", [401, 401, 200, 200, 200]),
        ("/product-owner", [401, 401, 200, 200, 200]),
        ("/bauherr", [401, 401, 404, 200, 200]),
        ("/admin", [401, 401, 404, 404, 200]),
        ("/agent", [401, 401, 401, 401, 401]),
    ];
    for (path, statuses) in cases {
        for ((actor, cookie), expected) in ACTORS.iter().zip(&cookies).zip(statuses) {
            let reply = ask(&router, "GET", path, cookie.as_deref()).await;
            check(&reply, expected, &format!("{actor} {path}"));
        }
    }
    let garbage = ask(&router, "GET", "/session", Some("bauherr-session=nope")).await;
    check(&garbage, 401, "unknown token");

    app.clock.advance(TimeDelta::minutes(10));
    let unlocked = ask(&router, "GET", "/admin", cookies[1].as_deref()).await;
    check(&unlocked, 200, "L after the lock");
}

#[sqlx::test]
async fn the_current_workspace_is_the_one_the_cookie_names_else_the_first_by_name(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let [beta, acme, gone, _other] = [
        workspace(&pool, "beta").await,
        workspace(&pool, "acme").await,
        workspace(&pool, "gone").await,
        workspace(&pool, "other").await,
    ];
    sqlx::query("UPDATE workspaces SET archived_at = $2 WHERE id = $1")
        .bind(gone)
        .bind(app.state.clock.now())
        .execute(&pool)
        .await
        .unwrap();
    let (bauherr, b) = app.signed_in("b@example.com", "bauherr").await;
    let (owner, po) = app.signed_in("po@example.com", "product-owner").await;
    let (_, admin) = app.signed_in("a@example.com", "admin").await;
    let (_, nowhere) = app.signed_in("n@example.com", "bauherr").await;
    for workspace in [beta, acme, gone] {
        membership(&pool, bauherr, workspace, "workspace").await;
    }
    membership(&pool, owner, beta, "products").await;
    let router = guarded(&app);
    let cases = [
        ("/bauherr", &b, None, json!(["acme", "beta"]), Some("acme")),
        (
            "/bauherr",
            &b,
            Some("beta"),
            json!(["acme", "beta"]),
            Some("beta"),
        ),
        (
            "/bauherr",
            &b,
            Some("other"),
            json!(["acme", "beta"]),
            Some("acme"),
        ),
        (
            "/bauherr",
            &b,
            Some("gone"),
            json!(["acme", "beta"]),
            Some("acme"),
        ),
        (
            "/product-owner",
            &po,
            Some("acme"),
            json!(["beta"]),
            Some("beta"),
        ),
        (
            "/admin",
            &admin,
            Some("other"),
            json!(["acme", "beta", "other"]),
            Some("other"),
        ),
        ("/bauherr", &nowhere, Some("acme"), json!([]), None),
    ];
    for (path, session, selected, workspaces, current) in cases {
        let cookie = match selected {
            Some(slug) => format!("{session}; bauherr-ws={slug}"),
            None => session.clone(),
        };
        let seen = ask(&router, "GET", path, Some(&cookie)).await.json();
        assert_eq!(
            (&seen["workspaces"], &seen["current"]),
            (&workspaces, &json!(current)),
            "{path} {selected:?}"
        );
    }
}

#[sqlx::test]
async fn a_request_may_be_opened_where_the_assignment_or_membership_reaches(pool: PgPool) {
    let [a, b] = [workspace(&pool, "a").await, workspace(&pool, "b").await];
    let [a1, a2] = [product(&pool, a, "a1").await, product(&pool, a, "a2").await];
    let b1 = product(&pool, b, "b1").await;
    let mut people = Vec::new();
    for (email, role) in [
        ("po@example.com", "product-owner"),
        ("b@example.com", "bauherr"),
        ("a@example.com", "admin"),
    ] {
        let id = account(&pool, email, role).await;
        people.push(accounts::find(&pool, id).await.unwrap().unwrap());
    }
    let [owner, bauherr, admin] = &people[..] else {
        unreachable!()
    };
    membership(&pool, owner.id, a, "products").await;
    membership(&pool, owner.id, b, "workspace").await;
    membership(&pool, bauherr.id, a, "workspace").await;
    for assigned in [a1, a2] {
        assignment(&pool, owner.id, a, assigned).await;
    }
    let may = async |account: &Account, workspace: i64, product: Option<i64>| {
        access::may_open_request(&pool, account, workspace, product)
            .await
            .unwrap()
    };
    let cases = [
        (owner, a, Some(a1), true),
        (owner, a, None, false),
        (owner, a, Some(b1), false),
        (owner, b, Some(b1), true),
        (owner, b, None, true),
        (bauherr, a, Some(a1), true),
        (bauherr, b, Some(b1), false),
        (admin, b, None, true),
    ];
    for (account, workspace, product, allowed) in cases {
        assert_eq!(
            may(account, workspace, product).await,
            allowed,
            "{} {product:?}",
            account.email
        );
    }

    for (deleted, left) in [(a1, vec![a2]), (a2, vec![])] {
        sqlx::query("DELETE FROM products WHERE id = $1")
            .bind(deleted)
            .execute(&pool)
            .await
            .unwrap();
        let reach = access::assignment_of(&pool, owner, a).await.unwrap();
        assert_eq!(reach, Some(Assignment::Products(left)));
        assert!(!may(owner, a, Some(deleted)).await);
    }
    assert_eq!(
        access::assignment_of(&pool, bauherr, a).await.unwrap(),
        None
    );
}
