#![allow(dead_code, clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bauherr_forge::http::{Dialect, Http, Options, Seams, Shared};
use bauherr_forge::{ForgeKind, Result};

pub struct Test {
    pub kind: ForgeKind,
    pub base: String,
    pub token: String,
    pub etag: bool,
}

#[async_trait]
impl Dialect for Test {
    fn kind(&self) -> ForgeKind {
        self.kind
    }
    fn base(&self) -> &str {
        &self.base
    }
    fn etag(&self) -> bool {
        self.etag
    }
    async fn headers(&self) -> Result<Vec<(&'static str, String)>> {
        Ok(vec![
            ("authorization", format!("Bearer {}", self.token)),
            ("accept", "application/vnd.github+json".to_owned()),
            ("user-agent", "bauherr".to_owned()),
        ])
    }
}

pub type Sleeps = Arc<Mutex<Vec<u64>>>;

/// Seams that record every sleep in milliseconds and use the largest jitter.
pub fn recording() -> (Seams, Sleeps) {
    let sleeps = Sleeps::default();
    let seen = Arc::clone(&sleeps);
    let seams = Seams {
        sleep: Arc::new(move |d: Duration| {
            seen.lock()
                .unwrap()
                .push(u64::try_from(d.as_millis()).unwrap());
            Box::pin(async {})
        }),
        random: || 1.0,
        ..Seams::default()
    };
    (seams, sleeps)
}

pub fn dialect(base: &str, token: &str, etag: bool) -> Arc<Test> {
    Arc::new(Test {
        kind: ForgeKind::Github,
        base: base.to_owned(),
        token: token.to_owned(),
        etag,
    })
}

pub fn http(base: &str, options: Options) -> Http {
    Http::new(
        dialect(base, "t", false),
        Arc::new(Shared::default()),
        options,
    )
}

pub fn options(seams: Seams) -> Options {
    Options {
        seams,
        ..Options::default()
    }
}

/// An address nothing listens on.
pub fn closed_base() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    format!("http://127.0.0.1:{port}")
}
