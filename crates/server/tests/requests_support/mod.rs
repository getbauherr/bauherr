#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use bauherr_core::events::CommentRole;
use bauherr_core::requests::DraftView;
use bauherr_forge::ForgeRead;
use bauherr_server::requests::{
    RequestsError, SendInput, Sent, Turn, draft_view, send_request, start_request, take_turn,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;

use crate::common::REPO;
use crate::writer_support::Bench;

pub const ORIGIN: &str = "https://b.test";

/// A complete bug report as the model answers it.
pub fn bug() -> Value {
    json!({
        "reply": "Thank you.",
        "type": "bug",
        "title": "Export stops for big cities",
        "summary": "The export of the CO2 balance stops.",
        "fields": {
            "happened": "It stops",
            "expected": "A file",
            "steps": "Press Export",
            "where": "CO2 balance, Export",
            "frequency": "Every time"
        },
        "questions": []
    })
}

/// A question of the model about `field`, with two answers and a suggestion.
pub fn ask(field: &str) -> Value {
    json!({ "field": field, "text": format!("{field}?"), "options": ["a", "b"], "suggested": "a" })
}

/// A bench with a pack directory that holds the request skill.
pub struct Rig {
    pub bench: Bench,
    pub pack: TempDir,
}

impl Rig {
    pub async fn new(pool: PgPool) -> Self {
        let pack = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(pack.path().join("skills")).unwrap();
        std::fs::write(pack.path().join("skills/request.md"), "skill").unwrap();
        Self {
            bench: Bench::new(pool).await,
            pack,
        }
    }

    pub fn pool(&self) -> &PgPool {
        &self.bench.app.pool
    }

    /// A new request of the Product, asked by anna.
    pub async fn draft(&self) -> i64 {
        let world = self.bench.world;
        start_request(
            self.pool(),
            world.workspace,
            world.product,
            "anna@example.com",
        )
        .await
        .unwrap()
        .unwrap()
    }

    /// The model's next answer.
    pub fn model(&self, answer: &Value) {
        self.bench.app.llm.answer(answer.to_string());
    }

    pub async fn say(&self, id: i64, text: &str) -> Result<(), RequestsError> {
        let turn = Turn {
            conversation_id: id,
            text,
            file_ids: &[],
        };
        take_turn(
            self.pool(),
            self.bench.app.llm.as_ref(),
            self.pack.path(),
            &turn,
        )
        .await
    }

    pub async fn deliver(&self, id: i64, role: CommentRole) -> Result<Sent, RequestsError> {
        let input = SendInput {
            conversation_id: id,
            reporter: "anna",
            role,
        };
        send_request(
            self.pool(),
            &self.bench.writer,
            &self.bench.app.state.keys,
            ORIGIN,
            &input,
        )
        .await
    }

    pub async fn view(&self, id: i64) -> DraftView {
        let mut conn = self.pool().acquire().await.unwrap();
        draft_view(&mut conn, id).await.unwrap().unwrap()
    }

    /// Every issue of the repository, whatever its state.
    pub fn issues(&self) -> Vec<bauherr_forge::Issue> {
        self.bench.app.forge.issues(REPO)
    }

    pub async fn comments(&self, number: i64) -> Vec<String> {
        self.bench
            .app
            .forge
            .list_issue_comments(REPO, number, None)
            .await
            .unwrap()
            .into_iter()
            .map(|comment| comment.body)
            .collect()
    }
}
