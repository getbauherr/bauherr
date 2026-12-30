#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;

use axum::http::StatusCode;
use bauherr_core::limits::FILE_MAX_BYTES;
use bauherr_server::conversations::files::checked_file;
use bauherr_server::conversations::store::{
    NewFile, NewMessage, append_message, comment_file_of, comment_files_of, conversation_record,
    conversation_workspace, create_conversation, list_messages, read_file, store_file,
};
use bauherr_server::db::transaction;
use bauherr_server::error::ApiError;
use common::{NOW, NewRecord, World, at, record};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

const PNG: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG: [u8; 4] = [0xff, 0xd8, 0xff, 0xe0];
type Expected<'a> = Result<&'a str, (u16, &'a str)>;
const ONLY: &str = "Only images (PNG, JPEG, WebP), PDF and text files can be attached.";

fn png(size: usize) -> Vec<u8> {
    let mut bytes = PNG.to_vec();
    bytes.resize(size, 0);
    bytes
}

fn refusal(error: &ApiError) -> (u16, String) {
    (error.status().as_u16(), error.to_string())
}

#[test]
fn a_file_is_checked_against_its_declared_type() {
    let exe = b"MZ\x90\x00".as_slice();
    let ten_mb = png(FILE_MAX_BYTES);
    let eleven_mb = png(11 * 1024 * 1024);
    let cases: [(&str, &[u8], Expected); 12] = [
        ("image/png", &ten_mb, Ok("image/png")),
        (
            "image/png",
            &eleven_mb,
            Err((413, "The file is larger than 10 MB: shrink it.")),
        ),
        (
            "image/png",
            b"",
            Err((400, "The request has no body: send the file as the body.")),
        ),
        ("application/x-msdownload", exe, Err((415, ONLY))),
        ("text/plain", exe, Err((415, ONLY))),
        ("application/pdf", b"%PDF-1.7 x", Ok("application/pdf")),
        ("application/pdf", b"PDF-1.7 x", Err((415, ONLY))),
        ("text/plain", b"plain words", Ok("text/plain")),
        (
            "text/markdown; charset=utf-8",
            b"# Title",
            Ok("text/markdown"),
        ),
        ("text/csv", b"\xff\xfe", Err((415, ONLY))),
        ("image/png", &JPEG, Ok("image/jpeg")),
        ("image/gif", b"GIF89a", Err((415, ONLY))),
    ];
    for (declared, bytes, expected) in cases {
        let got = checked_file(declared, bytes);
        match expected {
            Ok(kind) => assert_eq!(got.unwrap(), kind, "{declared}"),
            Err((status, sentence)) => {
                assert_eq!(
                    refusal(&got.unwrap_err()),
                    (status, sentence.to_owned()),
                    "{declared}"
                );
            }
        }
    }
}

struct Fixture {
    world: World,
    conversation: i64,
}

async fn fixture(pool: &PgPool) -> Fixture {
    let world = World::seed(pool, "a").await;
    let conversation = create_conversation(pool, world.workspace, "Chat", None)
        .await
        .unwrap();
    Fixture {
        world,
        conversation,
    }
}

async fn upload(pool: &PgPool, fixture: &Fixture, bytes: &[u8]) -> i64 {
    let file = NewFile {
        workspace: fixture.world.workspace,
        conversation_id: fixture.conversation,
        name: "shot.png",
        content_type: "image/png",
        bytes,
    };
    store_file(pool, &file).await.unwrap().id
}

async fn send(pool: &PgPool, message: &NewMessage<'_>) -> Result<i64, ApiError> {
    transaction(pool, async |tx: &mut PgConnection| {
        append_message(tx, message).await
    })
    .await
}

fn message<'a>(fixture: &Fixture, text: &'a str, file_ids: &'a [i64]) -> NewMessage<'a> {
    NewMessage {
        workspace: fixture.world.workspace,
        conversation_id: fixture.conversation,
        role: "user",
        text,
        file_ids,
    }
}

#[sqlx::test]
async fn messages_and_their_files_are_stored_and_read_back(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let bytes = png(PNG.len() + 10);
    let file = upload(&pool, &fixture, &bytes).await;
    let unsent = upload(&pool, &fixture, &bytes).await;

    send(&pool, &message(&fixture, "Here is the screenshot", &[file]))
        .await
        .unwrap();
    send(&pool, &message(&fixture, "And a second note", &[]))
        .await
        .unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let messages = list_messages(&mut conn, fixture.conversation)
        .await
        .unwrap();
    let shape: Vec<_> = messages
        .iter()
        .map(|m| (m.role.as_str(), m.text.as_str(), m.files.len()))
        .collect();
    assert_eq!(
        shape,
        [
            ("user", "Here is the screenshot", 1),
            ("user", "And a second note", 0)
        ]
    );
    let sent = &messages[0].files[0];
    assert_eq!(
        (
            sent.id,
            sent.name.as_str(),
            sent.content_type.as_str(),
            sent.bytes
        ),
        (
            file,
            "shot.png",
            "image/png",
            i32::try_from(bytes.len()).unwrap()
        )
    );

    let read = read_file(&pool, fixture.conversation, file)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read.content, bytes);
    assert!(
        read_file(&pool, fixture.conversation + 1, file)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        read_file(&pool, fixture.conversation, unsent)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        conversation_workspace(&pool, fixture.conversation)
            .await
            .unwrap(),
        Some(fixture.world.workspace)
    );
    assert_eq!(conversation_workspace(&pool, 0).await.unwrap(), None);
}

#[sqlx::test]
async fn a_message_is_refused_for_its_text_and_files_and_stores_nothing(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let eleven = vec![0_i64; 11];
    let long = "x".repeat(10_001);
    let astral = "\u{1F600}".repeat(5_001);
    let cases = [
        (long.as_str(), vec![], 413, "The message is too long."),
        (astral.as_str(), vec![], 413, "The message is too long."),
        ("note", eleven, 413, "Too many files in one message."),
        ("  \n", vec![], 400, "The message is empty."),
    ];
    for (text, ids, status, sentence) in cases {
        let error = send(&pool, &message(&fixture, text, &ids))
            .await
            .unwrap_err();
        assert_eq!(refusal(&error), (status, sentence.to_owned()));
    }
    let exact = "y".repeat(10_000);
    send(&pool, &message(&fixture, &exact, &[])).await.unwrap();
    let file = upload(&pool, &fixture, &png(20)).await;
    send(&pool, &message(&fixture, " ", &[file])).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conversation_messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}

#[sqlx::test]
async fn a_file_cannot_be_sent_twice_or_from_another_conversation(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let file = upload(&pool, &fixture, &png(20)).await;
    send(&pool, &message(&fixture, "once", &[file, file]))
        .await
        .unwrap();

    let twice = send(&pool, &message(&fixture, "twice", &[file]))
        .await
        .unwrap_err();
    assert_eq!(
        refusal(&twice),
        (
            409,
            "An attached file is unknown or already sent.".to_owned()
        )
    );

    let other = create_conversation(&pool, fixture.world.workspace, "Other", None)
        .await
        .unwrap();
    let foreign = store_file(
        &pool,
        &NewFile {
            workspace: fixture.world.workspace,
            conversation_id: other,
            name: "a.txt",
            content_type: "text/plain",
            bytes: b"hi",
        },
    )
    .await
    .unwrap();
    let error = send(&pool, &message(&fixture, "steal", &[foreign.id]))
        .await
        .unwrap_err();
    assert_eq!(error.status(), StatusCode::CONFLICT);

    let messages: Vec<String> =
        sqlx::query_scalar("SELECT text FROM conversation_messages ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(messages, ["once"]);
}

#[sqlx::test]
async fn the_files_of_a_request_are_the_sent_files_of_its_conversations(pool: PgPool) {
    let world = World::seed(&pool, "a").await;
    let new = |number| NewRecord {
        number,
        stage: "brief",
        waiting_on: "owner",
        data: json!({}),
        events: &[],
    };
    let bound = record(&pool, &world, at(NOW), new(1)).await;
    let other = record(&pool, &world, at(NOW), new(2)).await;
    let conversation =
        create_conversation(&pool, world.workspace, "Request 1 comments", Some(bound))
            .await
            .unwrap();
    assert_eq!(
        conversation_record(&pool, conversation).await.unwrap(),
        Some(bound)
    );
    let free = create_conversation(&pool, world.workspace, "Free", None)
        .await
        .unwrap();
    assert_eq!(conversation_record(&pool, free).await.unwrap(), None);
    let fixture = Fixture {
        world,
        conversation,
    };

    let sent = upload(&pool, &fixture, &png(20)).await;
    let unsent = upload(&pool, &fixture, &png(24)).await;
    send(&pool, &message(&fixture, "see", &[sent]))
        .await
        .unwrap();

    let files = comment_files_of(&pool, bound).await.unwrap();
    assert_eq!(
        files
            .iter()
            .map(|f| (f.id, f.conversation_id))
            .collect::<Vec<_>>(),
        [(sent, conversation)]
    );
    assert!(comment_files_of(&pool, other).await.unwrap().is_empty());
    assert_eq!(
        comment_file_of(&pool, bound, sent)
            .await
            .unwrap()
            .unwrap()
            .content,
        png(20)
    );
    assert!(
        comment_file_of(&pool, bound, unsent)
            .await
            .unwrap()
            .is_none()
    );
    assert!(comment_file_of(&pool, other, sent).await.unwrap().is_none());
}
