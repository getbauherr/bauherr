#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use bauherr_core::requests::comments_title;
use bauherr_server::conversations::store::{NewFile, create_conversation, store_file};
use bauherr_server::secrets::{file_token, picture_token};
use common::TestApp;
use sqlx::PgPool;
use views_support::{PNG, RunSpec, Seeded, attachment, run, seed};

struct Setup {
    app: TestApp,
    world: Seeded,
    admin: String,
    owner: String,
    conversation: i64,
    file: i64,
}

async fn setup(pool: PgPool) -> Setup {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, admin) = app.signed_in("admin@example.com", "admin").await;
    let owner = app.session(world.product_owner).await;
    let conversation = create_conversation(
        &app.pool,
        world.alpha.workspace,
        &comments_title(world.tickets.building),
        Some(world.tickets.building),
    )
    .await
    .unwrap();
    let file = store_file(
        &app.pool,
        &NewFile {
            workspace: world.alpha.workspace,
            conversation_id: conversation,
            name: "note.txt",
            content_type: "text/plain",
            bytes: b"hello",
        },
    )
    .await
    .unwrap()
    .id;
    sqlx::query(
        "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text) VALUES ($1, $2, 'user', 'Hi')",
    )
    .bind(world.alpha.workspace)
    .bind(conversation)
    .execute(&app.pool)
    .await
    .unwrap();
    Setup {
        app,
        world,
        admin: format!("{admin}; bauherr-ws=alpha"),
        owner,
        conversation,
        file,
    }
}

#[sqlx::test]
async fn the_messages_of_a_conversation_are_read_by_a_bauherr_of_its_workspace(pool: PgPool) {
    let s = setup(pool).await;
    let path = format!("/api/conversations/{}", s.conversation);
    let reply = s.app.get_as(&s.admin, &path).await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(body["messages"][0]["text"], "Hi");

    assert_eq!(
        s.app.get_as(&s.owner, &path).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(s.app.get(&path).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        s.app
            .get_as(&s.admin, "/api/conversations/999999")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        s.app
            .get_as(&s.admin, "/api/conversations/abc")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let beta = create_conversation(&s.app.pool, s.world.beta.workspace, "Beta", None)
        .await
        .unwrap();
    let (_, member) = s.app.signed_in("alpha-only@example.com", "bauherr").await;
    sqlx::query("INSERT INTO memberships (account_id, workspace_id, scope) SELECT id, $2, 'workspace' FROM accounts WHERE email = $1")
        .bind("alpha-only@example.com")
        .bind(s.world.alpha.workspace)
        .execute(&s.app.pool)
        .await
        .unwrap();
    assert_eq!(
        s.app
            .get_as(&member, &format!("/api/conversations/{beta}"))
            .await
            .status,
        StatusCode::NOT_FOUND,
        "a conversation of a Workspace the account is not in"
    );
}

#[sqlx::test]
async fn a_conversation_file_comes_with_the_safe_headers(pool: PgPool) {
    let s = setup(pool).await;
    let path = format!("/api/conversations/{}/files/{}", s.conversation, s.file);
    let reply = s.app.get_as(&s.admin, &path).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body.as_ref(), b"hello");
    let header = |name: &str| reply.headers[name].to_str().unwrap().to_owned();
    assert_eq!(header("content-type"), "text/plain");
    assert_eq!(header("content-length"), "5");
    assert_eq!(header("x-content-type-options"), "nosniff");
    assert_eq!(
        header("content-security-policy"),
        "sandbox; default-src 'none'; img-src 'self'"
    );
    assert_eq!(header("content-disposition"), "inline");
    assert_eq!(header("cache-control"), "private, max-age=3600");

    let missing = format!("/api/conversations/{}/files/999999", s.conversation);
    assert_eq!(
        s.app.get_as(&s.admin, &missing).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn a_product_owner_reads_the_files_of_the_request_conversation_of_an_assigned_request_only(
    pool: PgPool,
) {
    let s = setup(pool).await;
    let path = format!("/api/conversations/{}/files/{}", s.conversation, s.file);
    assert_eq!(s.app.get_as(&s.owner, &path).await.status, StatusCode::OK);

    let foreign = create_conversation(
        &s.app.pool,
        s.world.alpha.workspace,
        "Ticket steering",
        Some(s.world.tickets.building),
    )
    .await
    .unwrap();
    let file = store_file(
        &s.app.pool,
        &NewFile {
            workspace: s.world.alpha.workspace,
            conversation_id: foreign,
            name: "a.txt",
            content_type: "text/plain",
            bytes: b"x",
        },
    )
    .await
    .unwrap()
    .id;
    assert_eq!(
        s.app
            .get_as(
                &s.owner,
                &format!("/api/conversations/{foreign}/files/{file}")
            )
            .await
            .status,
        StatusCode::NOT_FOUND,
        "not the comments conversation"
    );

    let other = create_conversation(
        &s.app.pool,
        s.world.alpha.workspace,
        &comments_title(s.world.tickets.other_product),
        Some(s.world.tickets.other_product),
    )
    .await
    .unwrap();
    let file = store_file(
        &s.app.pool,
        &NewFile {
            workspace: s.world.alpha.workspace,
            conversation_id: other,
            name: "a.txt",
            content_type: "text/plain",
            bytes: b"x",
        },
    )
    .await
    .unwrap()
    .id;
    assert_eq!(
        s.app
            .get_as(
                &s.owner,
                &format!("/api/conversations/{other}/files/{file}")
            )
            .await
            .status,
        StatusCode::NOT_FOUND,
        "a Product the owner is not assigned to"
    );
}

#[sqlx::test]
async fn an_attachment_is_served_to_a_bauherr_and_an_assigned_owner_and_hidden_from_others(
    pool: PgPool,
) {
    let s = setup(pool).await;
    let t = s.world.tickets;
    let image = s.world.mockup;
    let path = format!("/api/attachments/{image}");
    let reply = s.app.get_as(&s.admin, &path).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers["content-type"], "image/png");
    assert_eq!(reply.headers["x-content-type-options"], "nosniff");
    assert_eq!(reply.headers["content-disposition"], "inline");
    assert_eq!(reply.headers["cache-control"], "private, max-age=3600");
    assert!(!reply.headers.contains_key("content-security-policy"));

    assert_eq!(
        s.app.get(&path).await.status,
        StatusCode::NOT_FOUND,
        "no session: 404, not 401"
    );
    assert_eq!(s.app.get_as(&s.owner, &path).await.status, StatusCode::OK);

    let page = attachment(
        &s.app.pool,
        &s.world.alpha,
        t.brief_card,
        s.world.brief_run,
        "mockup",
        "Page",
        b"<!doctype html><p>x</p>",
    )
    .await;
    let html = s
        .app
        .get_as(&s.admin, &format!("/api/attachments/{page}"))
        .await;
    assert_eq!(html.status, StatusCode::OK);
    assert_eq!(
        html.headers["content-security-policy"].to_str().unwrap(),
        bauherr_server::attachments::image::MOCKUP_POLICY
    );

    let elsewhere = run(
        &s.app.pool,
        &s.world.alpha,
        t.other_product,
        RunSpec::new("brief", "builder", "submitted", 10),
    )
    .await;
    let hidden = attachment(
        &s.app.pool,
        &s.world.alpha,
        t.other_product,
        elsewhere,
        "mockup",
        "Q",
        &PNG,
    )
    .await;
    assert_eq!(
        s.app
            .get_as(&s.owner, &format!("/api/attachments/{hidden}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        s.app
            .get_as(&s.admin, "/api/attachments/999999")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn a_signed_request_file_needs_the_right_token_and_a_sent_request(pool: PgPool) {
    let s = setup(pool).await;
    let keys = &s.app.state.keys;
    let token = file_token(keys, s.conversation, s.file);
    let path = format!("/api/request-files/{}/{}/{token}", s.conversation, s.file);
    let reply = s.app.get(&path).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.headers["content-disposition"], "attachment",
        "text is a download"
    );

    let wrong = format!("/api/request-files/{}/{}/nope", s.conversation, s.file);
    assert_eq!(s.app.get(&wrong).await.status, StatusCode::NOT_FOUND);
    let letters = format!("/api/request-files/x/{}/{token}", s.file);
    assert_eq!(s.app.get(&letters).await.status, StatusCode::NOT_FOUND);

    let draft = create_conversation(&s.app.pool, s.world.alpha.workspace, "Draft", None)
        .await
        .unwrap();
    let image = store_file(
        &s.app.pool,
        &NewFile {
            workspace: s.world.alpha.workspace,
            conversation_id: draft,
            name: "a.png",
            content_type: "image/png",
            bytes: &PNG,
        },
    )
    .await
    .unwrap()
    .id;
    let path = format!(
        "/api/request-files/{draft}/{image}/{}",
        file_token(keys, draft, image)
    );
    assert_eq!(
        s.app.get(&path).await.status,
        StatusCode::NOT_FOUND,
        "no record, no sent draft"
    );
    sqlx::query(
        "INSERT INTO request_drafts (workspace_id, conversation_id, product_id, state, data, created_by) \
         VALUES ($1, $2, $3, 'sent', '{}', 'x')",
    )
    .bind(s.world.alpha.workspace)
    .bind(draft)
    .bind(s.world.alpha.product)
    .execute(&s.app.pool)
    .await
    .unwrap();
    let sent = s.app.get(&path).await;
    assert_eq!(sent.status, StatusCode::OK);
    assert_eq!(
        sent.headers["content-disposition"], "inline",
        "images show in place"
    );
}

#[sqlx::test]
async fn a_signed_request_picture_must_belong_to_its_record(pool: PgPool) {
    let s = setup(pool).await;
    let keys = &s.app.state.keys;
    let record = s.world.tickets.brief_card;
    let image = s.world.mockup;
    let path = format!(
        "/api/request-pictures/{record}/{image}/{}",
        picture_token(keys, record, image)
    );
    let reply = s.app.get(&path).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers["content-disposition"], "inline");

    let other = s.world.tickets.building;
    let crossed = format!(
        "/api/request-pictures/{other}/{image}/{}",
        picture_token(keys, other, image)
    );
    assert_eq!(s.app.get(&crossed).await.status, StatusCode::NOT_FOUND);
    let forged = format!(
        "/api/request-pictures/{record}/{image}/{}",
        picture_token(keys, record, image + 1)
    );
    assert_eq!(s.app.get(&forged).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn the_read_routes_follow_the_role_matrix(pool: PgPool) {
    let s = setup(pool).await;
    let t = s.world.tickets;
    let app = &s.app;
    let member = app.session(s.world.bauherr).await;
    let (outsider, _) = app.signed_in("beta-only@example.com", "bauherr").await;
    sqlx::query(
        "INSERT INTO memberships (account_id, workspace_id, scope) VALUES ($1, $2, 'workspace')",
    )
    .bind(outsider)
    .bind(s.world.beta.workspace)
    .execute(&app.pool)
    .await
    .unwrap();
    let outsider = app.session(outsider).await;
    let (locked, _) = app.signed_in("locked@example.com", "bauherr").await;
    sqlx::query(
        "INSERT INTO memberships (account_id, workspace_id, scope) VALUES ($1, $2, 'workspace')",
    )
    .bind(locked)
    .bind(s.world.alpha.workspace)
    .execute(&app.pool)
    .await
    .unwrap();
    let locked_cookie = app.session(locked).await;
    sqlx::query("UPDATE accounts SET lock_until = $2 WHERE id = $1")
        .bind(locked)
        .bind(app.state.clock.now() + chrono::TimeDelta::minutes(10))
        .execute(&app.pool)
        .await
        .unwrap();
    let alpha = |cookie: &str| format!("{cookie}; bauherr-ws=alpha");
    let routes = [
        (
            format!("/api/tickets/{}", t.building),
            true,
            StatusCode::UNAUTHORIZED,
        ),
        (
            format!(
                "/api/tickets/{}/relations/candidates?query=export",
                t.building
            ),
            true,
            StatusCode::UNAUTHORIZED,
        ),
        (
            format!("/api/runs/{}", s.world.brief_run),
            true,
            StatusCode::UNAUTHORIZED,
        ),
        (
            format!("/api/conversations/{}", s.conversation),
            true,
            StatusCode::UNAUTHORIZED,
        ),
        (
            format!("/api/conversations/{}/files/{}", s.conversation, s.file),
            true,
            StatusCode::UNAUTHORIZED,
        ),
        (
            format!("/api/attachments/{}", s.world.mockup),
            true,
            StatusCode::NOT_FOUND,
        ),
    ];
    for (path, bauherr_member_may, visitor) in routes {
        assert_eq!(app.get(&path).await.status, visitor, "visitor {path}");
        assert!(
            app.get_as(&alpha(&member), &path).await.status.is_success() == bauherr_member_may,
            "non-admin Bauherr of the Workspace {path}"
        );
        assert_eq!(
            app.get_as(&alpha(&outsider), &path).await.status,
            StatusCode::NOT_FOUND,
            "Bauherr of another Workspace {path}"
        );
        let locked_status = app.get_as(&alpha(&locked_cookie), &path).await.status;
        assert!(
            locked_status == visitor || locked_status == StatusCode::NOT_FOUND,
            "locked {path}: {locked_status}"
        );
        assert_ne!(locked_status, StatusCode::OK, "locked {path}");
    }
}
