//! A signed-in Admin over the `refine_support` bed: actions go through HTTP, the Ticket is read from the database.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::Reply;
use crate::refine_support::Bed;

pub struct Web {
    pub bed: Bed,
    pub cookie: String,
}

impl Web {
    pub async fn new(pool: PgPool) -> Self {
        let bed = Bed::new(pool).await;
        let app = &bed.rig.bench.app;
        let cookie = app.session(bed.rig.bench.world.account).await;
        Self { bed, cookie }
    }

    pub async fn post(&self, path: &str, body: Value) -> Reply {
        let app = &self.bed.rig.bench.app;
        app.post_as(&self.cookie, path, &body).await
    }

    pub async fn on(&self, id: i64, action: &str, body: Value) -> Reply {
        self.post(&format!("/api/tickets/{id}/{action}"), body)
            .await
    }

    /// The action answered 200; its body.
    pub async fn ok(&self, id: i64, action: &str, body: Value) -> Value {
        let reply = self.on(id, action, body).await;
        assert_eq!(reply.status, 200, "{action}: {}", reply.text());
        reply.json()
    }

    pub async fn done(&self, id: i64, action: &str, body: Value) {
        assert_eq!(self.ok(id, action, body).await, json!({}), "{action}");
    }

    pub async fn refused(&self, id: i64, action: &str, body: Value, sentence: &str) {
        let answer = self.ok(id, action, body).await;
        assert_eq!(answer, json!({ "error": sentence }), "{action}");
    }

    pub async fn missing(&self, id: i64, action: &str, body: Value) {
        let reply = self.on(id, action, body.clone()).await;
        assert_eq!(
            (reply.status.as_u16(), reply.text()),
            (404, String::new()),
            "{action} {body}"
        );
    }
}
