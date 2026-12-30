#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use bauherr_server::config::Config;
use bauherr_server::error::ApiError;
use bauherr_server::state::{AppState, MergeError, MergeTarget};
use clap::Parser;
use serde_json::{Value, json};
use sqlx::PgPool;

const PATIENCE: Duration = Duration::from_secs(20);

fn bauherr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bauherr"))
}

async fn database_url(pool: &PgPool) -> String {
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(pool)
        .await
        .unwrap();
    let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    url.set_path(&name);
    url.to_string()
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A `bauherr` process whose log lines are read as they come.
struct Process {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl Process {
    fn start(command: &str, database_url: &str, flags: &[&str]) -> Self {
        let mut child = bauherr()
            .arg(command)
            .args(flags)
            .env("DATABASE_URL", database_url)
            .env("SECRET_KEY", "test-secret")
            .env("ENCRYPTION_KEY", "test-key")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            seen: Vec::new(),
        }
    }

    /// Waits for a log line that contains `text`.
    fn until_logged(&mut self, text: &str) {
        while !self.seen.iter().any(|line| line.contains(text)) {
            let line = self
                .lines
                .recv_timeout(PATIENCE)
                .unwrap_or_else(|_| panic!("no log line with {text:?} in {:?}", self.seen));
            self.seen.push(line);
        }
    }

    /// Sends `signal` and waits for the process to end: its exit status and every log line.
    fn stop(mut self, signal: &str) -> (ExitStatus, Vec<String>) {
        let killed = Command::new("kill")
            .args([format!("-{signal}"), self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        let status = self.wait();
        self.seen.extend(self.lines.try_iter());
        (status, std::mem::take(&mut self.seen))
    }

    fn wait(&mut self) -> ExitStatus {
        let deadline = std::time::Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(200)) {
                    self.seen.push(line);
                }
                return status;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the process did not end"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[sqlx::test]
async fn serve_answers_health_on_its_port_and_ends_cleanly_on_a_signal(pool: PgPool) {
    let database = database_url(&pool).await;
    for signal in ["TERM", "INT"] {
        let port = free_port().to_string();
        let flags = ["--port", &port, "--revision", "7e7b712c0ffee"];
        let mut server = Process::start("serve", &database, &flags);
        server.until_logged("bauherr serve is listening");

        let health = reqwest::get(format!("http://127.0.0.1:{port}/api/health"))
            .await
            .unwrap();
        assert_eq!(health.status(), 200);
        let body: Value = health.json().await.unwrap();
        assert_eq!(
            (&body["ok"], &body["version"], &body["commit"]),
            (&json!(true), &json!("dev"), &json!("7e7b712"))
        );
        let probe = bauherr()
            .args(["healthcheck", "--port", &port])
            .status()
            .unwrap();
        assert!(probe.success());

        let (status, lines) = server.stop(signal);
        assert!(status.success(), "{signal}: {status}");
        assert!(
            !lines.iter().any(|line| line.contains("TRUSTED_PROXY_HOPS")),
            "{lines:?}"
        );
        let gone = bauherr()
            .args(["healthcheck", "--port", &port])
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!gone.success());
    }
}

#[sqlx::test]
async fn serve_warns_when_the_sign_in_limit_per_address_is_off(pool: PgPool) {
    let database = database_url(&pool).await;
    let port = free_port().to_string();
    let flags = ["--port", &port, "--trusted-proxy-hops", "0"];
    let mut server = Process::start("serve", &database, &flags);
    server.until_logged("bauherr serve is listening");

    let (_, lines) = server.stop("TERM");

    let warning: Vec<_> = lines
        .iter()
        .filter(|line| line.contains("TRUSTED_PROXY_HOPS=0: x-forwarded-for is ignored"))
        .collect();
    assert_eq!(warning.len(), 1, "{lines:?}");
    assert!(warning[0].contains("WARN"));
}

#[sqlx::test]
async fn the_worker_ends_cleanly_on_a_signal(pool: PgPool) {
    let database = database_url(&pool).await;
    for signal in ["TERM", "INT"] {
        let mut worker = Process::start("worker", &database, &[]);
        worker.until_logged("bauherr worker is running");

        let (status, _) = worker.stop(signal);

        assert!(status.success(), "{signal}: {status}");
    }
}

fn live_config() -> Config {
    Config::try_parse_from([
        "bauherr",
        "--database-url",
        "postgres://unused",
        "--secret-key",
        "s",
        "--encryption-key",
        "k",
    ])
    .unwrap()
    .normalized()
}

#[sqlx::test]
async fn a_live_state_reads_real_connections_and_merges_through_the_forge_writer(pool: PgPool) {
    let state = AppState::live(live_config(), pool).unwrap();

    assert!(matches!(
        state.forges.forge(404).await,
        Err(ApiError::NotFound)
    ));
    let target = MergeTarget {
        record_id: 1,
        repo: "acme/app".to_owned(),
        pr: 7,
        head_sha: "abc".to_owned(),
    };
    let refused = state.merge.merge(&target).await.unwrap_err();
    assert_eq!(
        refused,
        MergeError::NotReady(
            "Pull request acme/app#7 is not in the mirror yet: wait for the next sync.".to_owned()
        )
    );
    assert!(!state.gateway.enabled());
}

#[tokio::test]
async fn a_live_state_needs_a_pool_of_two_connections() {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy("postgres://unused")
        .unwrap();
    let Err(error) = AppState::live(live_config(), pool) else {
        panic!("a state on a pool of one");
    };
    assert_eq!(
        error.to_string(),
        "DATABASE_POOL_MAX is 1, but a Ticket advances on two connections: set it to 2 or more"
    );
}

#[tokio::test]
async fn a_live_state_needs_both_keys() {
    let config = Config::try_parse_from(["bauherr", "--database-url", "postgres://unused"])
        .unwrap()
        .normalized();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://unused")
        .unwrap();
    let Err(error) = AppState::live(config, pool) else {
        panic!("a state without keys");
    };
    assert_eq!(
        error.to_string(),
        "missing secret: set SECRET_KEY and ENCRYPTION_KEY"
    );
}

fn hook(policy: &str, input: &str) -> (Option<i32>, String) {
    let mut child = bauherr()
        .args(["hook", "pre-tool-use", "--policy", policy])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap().trim().to_owned(),
    )
}

#[test]
fn the_hook_answers_the_claude_cli_with_the_guards_of_the_run() {
    let cwd = tempfile::tempdir().unwrap();
    let policy =
        json!({ "cwd": cwd.path(), "owned": [], "gateway_host": "127.0.0.1:4100" }).to_string();
    let call =
        |tool: &str, input: Value| json!({ "tool_name": tool, "tool_input": input }).to_string();
    let deny = |reason: &str| {
        json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }})
        .to_string()
    };
    let cases = [
        (
            call("Write", json!({ "file_path": "src/new.rs" })),
            "{}".to_owned(),
        ),
        (
            call("Write", json!({ "file_path": "/etc/passwd" })),
            deny("path outside the Run's cwd"),
        ),
        (
            call("Bash", json!({ "command": "curl https://example.com" })),
            deny("network access only to the gateway"),
        ),
        (
            call("Read", json!({ "file_path": "/etc/passwd" })),
            "{}".to_owned(),
        ),
        (
            "not json".to_owned(),
            deny("the hook input is not valid JSON"),
        ),
        (String::new(), deny("the hook input is not valid JSON")),
    ];
    for (input, answer) in cases {
        assert_eq!(hook(&policy, &input), (Some(0), answer), "{input}");
    }
}

#[test]
fn the_hook_blocks_the_tool_call_when_its_policy_does_not_parse() {
    let input = json!({ "tool_name": "Read", "tool_input": {} }).to_string();
    for policy in ["", "{}", "not json", r#"{"cwd":"/tmp"}"#] {
        assert_eq!(hook(policy, &input), (Some(2), String::new()), "{policy:?}");
    }
    let missing = bauherr()
        .args(["hook", "pre-tool-use"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
}

#[cfg(feature = "fake-forge")]
#[test]
fn the_test_switches_read_1_from_the_environment() {
    let out = bauherr()
        .arg("serve")
        .env_clear()
        .env("DATABASE_URL", "postgres://127.0.0.1:1/unused")
        .env("DATABASE_POOL_TIMEOUT_MS", "100")
        .env("BAUHERR_E2E_FAKE_FORGE", "1")
        .env("BAUHERR_E2E_OIDC_INSECURE", "1")
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&out.stderr);
    assert!(shown.contains("cannot connect to the database"), "{shown}");
}
