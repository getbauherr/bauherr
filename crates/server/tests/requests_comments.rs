#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;
mod writer_support;

use bauherr_core::events::{AppEvent, CommentRole};
use bauherr_core::fold::fold;
use bauherr_core::state::FoldOptions;
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_forge::fake::Op;
use bauherr_forge::{ForgeRead, ForgeWrite, NewIssue};
use bauherr_server::conversations::store::{NewFile, create_conversation, store_file};
use bauherr_server::requests::{
    CommentDeps, NewComment, RequestsError, comment_on_request, comments_of,
    find_request_conversation, post_comment, request_conversation, send_to_issue,
};
use bauherr_server::secrets::picture_token_fits;
use bauherr_server::store::events::{StoredEvent, read_events};
use bauherr_server::store::records::read_record;
use bauherr_server::views::request_story::{StoryKind, request_story};
use common::REPO;
use serde_json::json;
use sqlx::PgPool;
use views_support::{Item, PNG, RunSpec, Spec, attachment, ev, mirror_item, record, run};
use writer_support::{Bench, failing, github};

const ORIGIN: &str = "https://bauherr.test";
const CAPTION: &str = "Export page, new: progress bar";

struct Scene {
    bench: Bench,
    record: i64,
    issue: i64,
}

impl Scene {
    fn deps(&self) -> CommentDeps<'_> {
        CommentDeps {
            pool: &self.bench.app.pool,
            writer: Some(&self.bench.writer),
            clock: &*self.bench.app.state.clock,
            keys: &self.bench.app.state.keys,
            origin: ORIGIN,
        }
    }

    fn pool(&self) -> &PgPool {
        &self.bench.app.pool
    }

    async fn comment(&self, text: &str, role: CommentRole, author: &str) -> NewComment {
        self.comment_on(self.record, text, role, author).await
    }

    async fn comment_on(
        &self,
        record: i64,
        text: &str,
        role: CommentRole,
        author: &str,
    ) -> NewComment {
        let workspace = self.bench.world.workspace;
        NewComment {
            workspace,
            record_id: record,
            conversation_id: request_conversation(self.pool(), workspace, record)
                .await
                .unwrap(),
            text: text.to_owned(),
            file_ids: Vec::new(),
            author: author.to_owned(),
            role,
            actor_id: "7".to_owned(),
        }
    }

    async fn with_file(&self, mut comment: NewComment) -> NewComment {
        let file = store_file(
            self.pool(),
            &NewFile {
                workspace: comment.workspace,
                conversation_id: comment.conversation_id,
                name: "screen.png",
                content_type: "image/png",
                bytes: &PNG,
            },
        )
        .await
        .unwrap();
        comment.file_ids = vec![file.id];
        comment
    }

    async fn comments(&self) -> Vec<String> {
        self.bench
            .app
            .forge
            .list_issue_comments(REPO, self.issue, None)
            .await
            .unwrap()
            .into_iter()
            .map(|comment| comment.body)
            .collect()
    }
}

/// A brief ticket whose issue is mirrored and whose plan carries a picture; `earlier` issues come first.
async fn scene(pool: PgPool, earlier: usize) -> Scene {
    let bench = Bench::new(pool).await;
    for index in 0..=earlier {
        let title = if index == earlier {
            "Export progress".to_owned()
        } else {
            format!("Filler {index}")
        };
        let new = NewIssue {
            title,
            ..Default::default()
        };
        bench.app.forge.create_issue(REPO, new).await.unwrap();
    }
    let issue = i64::try_from(earlier).unwrap() + 1;
    let (pool, world) = (&bench.app.pool, &bench.world);
    let id = record(
        pool,
        world,
        Spec::new(i32::try_from(issue).unwrap(), "brief", "owner")
            .events(vec![ev(300, "intake.accepted")]),
    )
    .await;
    let plan_run = run(
        pool,
        world,
        id,
        RunSpec::new("brief", "builder", "submitted", 250).span(249, 240),
    )
    .await;
    attachment(pool, world, id, plan_run, "mockup", CAPTION, &PNG).await;
    common::event(
        pool,
        world.workspace,
        id,
        views_support::ago(240),
        "brief.submitted",
        "factory",
        &json!({ "runId": plan_run.to_string() }),
    )
    .await;
    mirror_item(
        pool,
        world,
        world.source,
        world.product,
        REPO,
        Item::issue(i32::try_from(issue).unwrap(), "Export progress"),
    )
    .await;
    Scene {
        bench,
        record: id,
        issue,
    }
}

fn link_after<'a>(body: &'a str, marker: &str) -> Vec<&'a str> {
    let start = body.find(marker).expect("the link is written") + marker.len();
    let url = &body[start..body[start..].find(')').unwrap() + start];
    url.rsplit('/').take(3).collect()
}

#[sqlx::test]
async fn a_comment_leaves_stage_card_and_folded_state_unchanged(pool: PgPool) {
    let s = scene(pool, 0).await;
    let world = s.bench.world;
    let mut ids = vec![s.record];
    for (number, stage, waiting) in [
        (20, "intake", "agents"),
        (21, "build", "agents"),
        (22, "verify", "owner"),
    ] {
        ids.push(record(s.pool(), &world, Spec::new(number, stage, waiting)).await);
    }
    for id in ids {
        let before = read_record(s.pool(), id).await.unwrap();
        let folded = fold(&events(&s, id).await, FoldOptions::default());
        for (role, author) in [
            (CommentRole::ProductOwner, "maria@example.com"),
            (CommentRole::Bauherr, "bauherr@example.com"),
        ] {
            post_comment(
                s.pool(),
                &s.comment_on(id, "Does it also export PDF?", role, author)
                    .await,
            )
            .await
            .unwrap();
        }
        let after = read_record(s.pool(), id).await.unwrap();
        assert_eq!(
            (
                after.stage,
                after.waiting_on,
                &after.card,
                &after.parked,
                after.version
            ),
            (
                before.stage,
                before.waiting_on,
                &before.card,
                &before.parked,
                before.version
            )
        );
        assert_eq!(fold(&events(&s, id).await, FoldOptions::default()), folded);
    }
}

async fn events(s: &Scene, id: i64) -> Vec<bauherr_core::events::AppEvent> {
    read_events(s.pool(), id)
        .await
        .unwrap()
        .into_iter()
        .map(|stored| stored.event)
        .collect()
}

#[sqlx::test]
async fn a_comment_shows_to_both_sides_with_name_role_and_files(pool: PgPool) {
    let s = scene(pool, 0).await;
    let first = s
        .with_file(
            s.comment(
                "Does it also export PDF?",
                CommentRole::ProductOwner,
                "maria@example.com",
            )
            .await,
        )
        .await;
    post_comment(s.pool(), &first).await.unwrap();
    post_comment(
        s.pool(),
        &s.comment("Yes.", CommentRole::Bauherr, "bauherr@example.com")
            .await,
    )
    .await
    .unwrap();
    let stored: Vec<StoredEvent> = read_events(s.pool(), s.record).await.unwrap();
    let comments = comments_of(s.pool(), s.record, &stored).await.unwrap();
    let who: Vec<(&str, CommentRole)> = comments
        .iter()
        .map(|c| (c.author.as_str(), c.role))
        .collect();
    assert_eq!(
        who,
        [
            ("maria@example.com", CommentRole::ProductOwner),
            ("bauherr@example.com", CommentRole::Bauherr)
        ]
    );
    assert_eq!(comments[0].files.len(), 1);
    assert_eq!(comments[0].files[0].name, "screen.png");
    assert!(comments[1].files.is_empty());
    let mut conn = s.pool().acquire().await.unwrap();
    let story = request_story(
        &mut conn,
        s.bench.world.workspace,
        s.record,
        s.bench.app.state.clock.now(),
    )
    .await
    .unwrap()
    .unwrap();
    let shown: Vec<_> = story
        .events
        .iter()
        .filter(|event| matches!(event.kind, StoryKind::Comment))
        .collect();
    assert_eq!(
        shown
            .iter()
            .map(|event| event.who.as_str())
            .collect::<Vec<_>>(),
        ["maria@example.com", "bauherr@example.com"]
    );
    assert_eq!(shown[0].text, "Does it also export PDF?");
}

#[sqlx::test]
async fn the_comment_event_carries_the_actor_and_the_distinct_file_count(pool: PgPool) {
    let s = scene(pool, 0).await;
    let mut comment = s
        .with_file(s.comment("twice", CommentRole::ProductOwner, "maria").await)
        .await;
    comment.file_ids.push(comment.file_ids[0]);
    let posted = post_comment(s.pool(), &comment).await.unwrap();
    let stored = read_events(s.pool(), s.record).await.unwrap();
    let event = stored.iter().find(|e| e.id == posted.event_id).unwrap();
    assert_eq!(event.actor.as_str(), "reporter");
    assert_eq!(event.actor_id.as_deref(), Some("7"));
    let AppEvent::RequestCommented {
        message_id, files, ..
    } = &event.event
    else {
        panic!("not a comment")
    };
    assert_eq!((*message_id, *files), (posted.message_id, 1));
    let bauherr = post_comment(s.pool(), &s.comment("x", CommentRole::Bauherr, "b").await)
        .await
        .unwrap();
    let stored = read_events(s.pool(), s.record).await.unwrap();
    assert_eq!(
        stored
            .iter()
            .find(|e| e.id == bauherr.event_id)
            .unwrap()
            .actor
            .as_str(),
        "owner"
    );
}

#[sqlx::test]
async fn another_conversation_of_the_request_is_refused(pool: PgPool) {
    let s = scene(pool, 0).await;
    let other = create_conversation(
        s.pool(),
        s.bench.world.workspace,
        "Decision form",
        Some(s.record),
    )
    .await
    .unwrap();
    let mut comment = s.comment("hi", CommentRole::Bauherr, "b").await;
    comment.conversation_id = other;
    let error = post_comment(s.pool(), &comment).await.unwrap_err();
    assert!(matches!(&error, RequestsError::Comment(_)));
    assert_eq!(
        error.to_string(),
        "This conversation does not belong to the request."
    );
}

#[sqlx::test]
async fn the_conversation_of_another_request_is_refused(pool: PgPool) {
    let s = scene(pool, 0).await;
    let other = record(s.pool(), &s.bench.world, Spec::new(30, "build", "agents")).await;
    let mut comment = s.comment("hi", CommentRole::Bauherr, "b").await;
    comment.record_id = other;
    let error = post_comment(s.pool(), &comment).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "This conversation does not belong to the request."
    );
    assert!(read_events(s.pool(), other).await.unwrap().is_empty());
}

#[sqlx::test]
async fn more_than_ten_files_are_refused_and_nothing_is_stored(pool: PgPool) {
    let s = scene(pool, 0).await;
    let mut comment = s.comment("many", CommentRole::Bauherr, "b").await;
    comment.file_ids = (1..=11).collect();
    let error = post_comment(s.pool(), &comment).await.unwrap_err();
    assert_eq!(error.to_string(), "Too many files in one comment.");
    let commented = events(&s, s.record)
        .await
        .into_iter()
        .filter(|event| matches!(event, AppEvent::RequestCommented { .. }))
        .count();
    assert_eq!(commented, 0);
}

#[sqlx::test]
async fn the_conversation_of_a_request_is_made_once(pool: PgPool) {
    let s = scene(pool, 0).await;
    let workspace = s.bench.world.workspace;
    assert_eq!(
        find_request_conversation(s.pool(), workspace, s.record)
            .await
            .unwrap(),
        None
    );
    let first = request_conversation(s.pool(), workspace, s.record)
        .await
        .unwrap();
    assert_eq!(
        request_conversation(s.pool(), workspace, s.record)
            .await
            .unwrap(),
        first
    );
    assert_eq!(
        find_request_conversation(s.pool(), workspace, s.record)
            .await
            .unwrap(),
        Some(first)
    );
    assert_eq!(
        find_request_conversation(s.pool(), workspace + 1, s.record)
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test]
async fn the_issue_comment_is_written_once_with_text_file_links_and_the_plan_picture(pool: PgPool) {
    let s = scene(pool, 0).await;
    let comment = s
        .with_file(
            s.comment(
                "Please keep the old @team layout. Closes #1",
                CommentRole::ProductOwner,
                "maria@example.com",
            )
            .await,
        )
        .await;
    let posted = post_comment(s.pool(), &comment).await.unwrap();
    send_to_issue(&s.deps(), &comment, posted.message_id)
        .await
        .unwrap();
    send_to_issue(&s.deps(), &comment, posted.message_id)
        .await
        .unwrap();
    let written = s.comments().await;
    assert_eq!(written.len(), 1);
    let body = &written[0];
    assert!(body.starts_with(DISCLOSURE));
    assert!(body.contains("Comment by A product owner in Bauherr:"));
    assert!(body.contains("Please keep the old @\u{200b}team layout. Closes\u{200b} \\#1"));
    assert!(!body.contains("@team") && !body.contains("Closes #1"));
    assert!(body.contains(&format!("[screen.png]({ORIGIN}/api/request-files/")));
    assert!(!body.contains("@example.com") && !body.contains("/api/attachments/"));
    let picture = link_after(
        body,
        &format!("Picture it refers to: [{CAPTION}]({ORIGIN}/api/request-pictures/"),
    );
    let [token, attachment, record] = picture[..] else {
        panic!("{picture:?}")
    };
    let (record, attachment): (i64, i64) = (record.parse().unwrap(), attachment.parse().unwrap());
    assert_eq!(record, s.record);
    let keys = &s.bench.app.state.keys;
    assert!(picture_token_fits(keys, record, attachment, token));
    assert!(!picture_token_fits(keys, record, attachment + 1, token));
    assert!(!picture_token_fits(keys, record + 1, attachment, token));
}

#[sqlx::test]
async fn a_failed_write_is_recorded_with_the_message_and_delivered_once_on_retry(pool: PgPool) {
    let s = scene(pool, 2).await;
    let comment = s
        .comment("retry me", CommentRole::ProductOwner, "maria")
        .await;
    let posted = post_comment(s.pool(), &comment).await.unwrap();
    s.bench.app.forge.fail(failing(
        Op::CommentOnIssue,
        github("POST", 422, "refused"),
        Some(1),
    ));
    send_to_issue(&s.deps(), &comment, posted.message_id)
        .await
        .unwrap();
    let reasons: Vec<String> = events(&s, s.record)
        .await
        .into_iter()
        .filter_map(|event| match event {
            AppEvent::ForgeWriteFailed { reason, .. } => Some(reason),
            _ => None,
        })
        .collect();
    assert!(
        reasons
            .iter()
            .any(|reason| reason.starts_with(&format!("Comment message {}: ", posted.message_id))),
        "{reasons:?}"
    );
    assert!(s.comments().await.is_empty());
    send_to_issue(&s.deps(), &comment, posted.message_id)
        .await
        .unwrap();
    send_to_issue(&s.deps(), &comment, posted.message_id)
        .await
        .unwrap();
    assert_eq!(s.comments().await.len(), 1);
}

#[sqlx::test]
async fn a_bauherr_comment_shows_no_email_address(pool: PgPool) {
    let s = scene(pool, 3).await;
    let comment = s
        .comment("Looks good", CommentRole::Bauherr, "bauherr@example.com")
        .await;
    comment_on_request(&s.deps(), &comment).await.unwrap();
    let body = s.comments().await.remove(0);
    assert!(!body.contains('@'), "{body}");
    assert!(body.contains("Comment by The Bauherr in Bauherr:"));
}

#[sqlx::test]
async fn every_comment_of_the_flow_becomes_one_comment_on_the_issue(pool: PgPool) {
    let s = scene(pool, 1).await;
    for text in ["first", "second"] {
        comment_on_request(
            &s.deps(),
            &s.comment(text, CommentRole::ProductOwner, "maria").await,
        )
        .await
        .unwrap();
    }
    assert_eq!(s.comments().await.len(), 2);
}

#[sqlx::test]
async fn without_a_writer_or_a_mirrored_issue_the_comment_stays_in_bauherr(pool: PgPool) {
    let s = scene(pool, 0).await;
    let comment = s.comment("quiet", CommentRole::Bauherr, "b").await;
    let silent = CommentDeps {
        writer: None,
        ..s.deps()
    };
    comment_on_request(&silent, &comment).await.unwrap();
    sqlx::query("DELETE FROM mirror_items")
        .execute(s.pool())
        .await
        .unwrap();
    comment_on_request(&s.deps(), &comment).await.unwrap();
    assert!(s.comments().await.is_empty());
    let failed = events(&s, s.record)
        .await
        .into_iter()
        .filter(|event| matches!(event, AppEvent::ForgeWriteFailed { .. }))
        .count();
    assert_eq!(failed, 0);
}
