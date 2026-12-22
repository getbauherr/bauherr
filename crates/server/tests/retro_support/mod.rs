#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use async_trait::async_trait;
use bauherr_core::decisions::Person;
use bauherr_core::insights::range::RangeInput;
use bauherr_server::forge_io::writer::ForgeWriter;
use bauherr_server::forge_io::writer::test_writer;
use bauherr_server::retro::Who;
use bauherr_server::retro::converse::StartInput;
use bauherr_server::state::{AppState, ChatTurn, Llm, LlmError, Tier};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;

use crate::common::NewRecord;
use crate::common::{NOW, TestApp, World, at, event, product, record, ticket_source};
use crate::writer_support::TestMirror;

pub const FACTORY_REPO: &str = "acme/factory";

pub fn ago(days: i64) -> DateTime<Utc> {
    at(NOW) - Duration::days(days)
}

/// The model of the end-to-end tests: opens with one proposal that cites the first far-off ticket, then
/// answers with a second one it counts as agreed.
pub struct FakeRetroModel;

#[async_trait]
impl Llm for FakeRetroModel {
    async fn complete(
        &self,
        _workspace_id: i64,
        _tier: Tier,
        _system: &str,
        turns: &[ChatTurn],
    ) -> Result<String, LlmError> {
        let first = &turns[0].content;
        if turns.len() > 1 {
            let said: String = turns[turns.len() - 1].content.chars().take(80).collect();
            return Ok(json!({
                "message": format!("Understood: {said}. Here is a second point for the workspace."),
                "proposals": [{
                    "id": "p2", "level": "workspace",
                    "title": "Should a question you already answered not be asked again?",
                    "cause": "Questions to you went up.", "evidence": [], "confidence": "medium",
                    "change": {
                        "section": "All stages", "remove": null,
                        "add": "- A question the owner answered is not asked again."
                    }
                }],
                "agreed": ["p2"]
            })
            .to_string());
        }
        let context: Value = serde_json::from_str(&first[first.find('\n').unwrap() + 1..]).unwrap();
        let off = context["opening"]["tickets"].get(0);
        let title = off
            .and_then(|ticket| ticket["title"].as_str())
            .unwrap_or("One ticket");
        let evidence: Vec<Value> = off
            .map(|ticket| ticket["recordId"].clone())
            .into_iter()
            .collect();
        Ok(json!({
            "message": format!("{title} stands out. What went well from your side, and what did not?"),
            "proposals": [{
                "id": "p1", "level": "product",
                "title": "Should a change that is sent back twice get a mockup before Build?",
                "cause": "The far-off ticket was built without a mockup and came back several times.",
                "evidence": evidence, "confidence": "high",
                "change": {
                    "section": "Brief", "remove": null,
                    "add": "- A change a user sees gets a mockup before Build."
                }
            }],
            "agreed": []
        })
        .to_string())
    }
}

/// A Workspace with a Product on `acme/app` (the Retro's) and one on the factory repository, a pack with the
/// retro skill, five tickets accepted with one verify round and one with six (the outlier).
pub struct Rig {
    pub app: TestApp,
    pub state: AppState,
    pub world: World,
    pub writer: ForgeWriter,
    pub outlier: i64,
    pub factory_product: i64,
    _pack: TempDir,
}

pub enum Model {
    Fake,
    Scripted,
}

impl Rig {
    pub async fn new(pool: PgPool, model: Model) -> Self {
        let pack = tempfile::tempdir().unwrap();
        std::fs::create_dir(pack.path().join("skills")).unwrap();
        std::fs::write(pack.path().join("skills/retro.md"), "skill").unwrap();
        let flags = [
            "--pack-dir",
            pack.path().to_str().unwrap(),
            "--factory-repo",
            FACTORY_REPO,
        ];
        let app = TestApp::with_flags(pool, &flags);
        let mut state = app.state.clone();
        if let Model::Fake = model {
            state.llm = Arc::new(FakeRetroModel);
        }
        let world = World::seed(&app.pool, "alpha").await;
        let factory_product = product(&app.pool, world.workspace, "factory").await;
        ticket_source(
            &app.pool,
            world.workspace,
            factory_product,
            world.connection,
            FACTORY_REPO,
        )
        .await;
        let writer = test_writer(&state, Arc::new(TestMirror(app.pool.clone())));
        let mut rig = Self {
            app,
            state,
            world,
            writer,
            outlier: 0,
            factory_product,
            _pack: pack,
        };
        for day in 1_i32..=5 {
            rig.accepted(5000 + day, ago(i64::from(day)), 1).await;
        }
        rig.outlier = rig.accepted(5006, ago(6), 6).await;
        rig.title(5006, "The outlier").await;
        rig
    }

    pub fn pool(&self) -> &PgPool {
        &self.app.pool
    }

    pub fn workspace(&self) -> i64 {
        self.world.workspace
    }

    pub fn person(&self, role: &str) -> Person {
        Person {
            id: format!("{role}-1"),
            role: role.to_owned(),
            workspace_ids: vec![self.world.workspace],
            name: None,
        }
    }

    pub fn who(&self, role: &str) -> Who {
        Who {
            person: self.person(role),
            workspace: self.world.workspace,
        }
    }

    pub fn bauherr(&self) -> Who {
        self.who("bauherr")
    }

    pub fn admin(&self) -> Who {
        self.who("admin")
    }

    pub fn input(&self) -> StartInput {
        StartInput {
            product: self.world.product,
            range: RangeInput::Dates {
                from: ago(10),
                to: at(NOW),
            },
            label: "last ten days".to_owned(),
        }
    }

    /// A ticket of the Product accepted at `done_at`, with `rounds` verify rounds, and one run.
    pub async fn accepted(&self, number: i32, done_at: DateTime<Utc>, rounds: i64) -> i64 {
        let pool = self.pool();
        let id = record(
            pool,
            &self.world,
            done_at,
            NewRecord {
                number,
                stage: "done",
                waiting_on: "nobody",
                data: json!({}),
                events: &[],
            },
        )
        .await;
        let mut types = vec!["intake.accepted"];
        types.extend(std::iter::repeat_n(
            "verify.changes",
            usize::try_from(rounds).unwrap(),
        ));
        types.push("result.accepted");
        let step = Duration::minutes(60) / i32::try_from(types.len()).unwrap();
        for (index, kind) in types.iter().enumerate() {
            let when = if index == types.len() - 1 {
                done_at
            } else {
                done_at - Duration::minutes(60) + step * i32::try_from(index).unwrap()
            };
            event(
                pool,
                self.world.workspace,
                id,
                when,
                kind,
                "factory",
                &json!({}),
            )
            .await;
        }
        sqlx::query(
            "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, steps)
             VALUES ($1, $2, 'build', 'builder', 'submitted', $3, '[]'::jsonb)",
        )
        .bind(self.world.workspace)
        .bind(id)
        .bind(format!("fp-{id}"))
        .execute(pool)
        .await
        .unwrap();
        id
    }

    /// The Mirror's issue of a ticket, which gives it a title.
    pub async fn title(&self, number: i32, title: &str) {
        sqlx::query(
            "INSERT INTO mirror_items (workspace_id, source_id, product_id, repo, number, kind, title, state)
             VALUES ($1, $2, $3, $4, $5, 'issue', $6, 'closed')",
        )
        .bind(self.world.workspace)
        .bind(self.world.source)
        .bind(self.world.product)
        .bind(crate::common::REPO)
        .bind(number)
        .bind(title)
        .execute(self.pool())
        .await
        .unwrap();
    }

    pub fn issues(&self, repo: &str) -> usize {
        self.app.forge.issues(repo).len()
    }
}
