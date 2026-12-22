use axum::body::Body;
use axum::http::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use bauherr_server::auth::sessions::{self, SESSION_COOKIE};
use bauherr_server::clock::Clock;
use serde_json::Value;

use super::{ORIGIN_URL, Reply, TestApp, account};

impl TestApp {
    /// Starts a session of `account` and returns the `Cookie` header that carries it.
    pub async fn session(&self, account: i64) -> String {
        let token = sessions::start(&self.pool, account, self.clock.now())
            .await
            .unwrap();
        format!("{SESSION_COOKIE}={token}")
    }

    /// Creates an account with `role` (`admin`, `bauherr` or `product-owner`) and signs it in: the id and
    /// the `Cookie` header.
    pub async fn signed_in(&self, email: &str, role: &str) -> (i64, String) {
        let id = account(&self.pool, email, role).await;
        (id, self.session(id).await)
    }

    pub async fn get_as(&self, cookie: &str, path: &str) -> Reply {
        let request = Request::get(path).header(COOKIE, cookie);
        self.send(request.body(Body::empty()).unwrap()).await
    }

    /// `TestApp::post` with a `Cookie` header.
    pub async fn post_as(&self, cookie: &str, path: &str, body: &Value) -> Reply {
        let request = Request::post(path)
            .header(ORIGIN, ORIGIN_URL)
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, cookie)
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send(request).await
    }
}
