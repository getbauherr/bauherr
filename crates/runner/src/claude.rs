//! Drives the `claude` CLI as a child process in `--print` mode with stream-json in and out.
//!
//! One [`Session`] is one child for the whole run: the first prompt and every follow-up turn (new comments,
//! the correction of a refused result) are written to its stdin as user lines, and each turn ends with the
//! `result` line the CLI prints. Unknown lines, types and fields are skipped. `--max-turns` and
//! `--max-budget-usd` therefore cap the run, not one turn; `total_cost_usd` is read as the running total
//! of the session and every turn reports the increase.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::Instant;

mod args;
mod spin;

pub use args::{MAX_BUDGET_USD, MAX_TURNS, agent_args, agent_env};
pub use spin::{SPIN_LIMIT, Spin};
use spin::{exit_code_in, text_of};

use crate::group::{Group, kill_group, spawn_group};
use crate::guards::{Policy, hook_command, settings_json};
use crate::proxy::{Proxy, ProxyConfig};
use crate::uid_pool::{Identity, kill_all};

pub const TIMEOUT: Duration = Duration::from_mins(25);
const LATE_LINES_WINDOW: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct AgentConfig {
    /// The pinned `claude` binary.
    pub claude_bin: PathBuf,
    /// The binary the `PreToolUse` hook command calls (`bauherr hook pre-tool-use`).
    pub hook_exe: PathBuf,
    pub model: String,
    pub cwd: PathBuf,
    pub home: PathBuf,
    /// Read-only stages: no Edit and no shell, Write only below `.bauherr/`.
    pub read_only: bool,
    pub identity: Option<Identity>,
    pub gateway_url: String,
    pub gateway_key: String,
    pub run_id: String,
    pub stage: String,
    /// Time allowed for one turn.
    pub timeout: Duration,
}

/// Why a turn did not end in a result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct Failure {
    pub reason: String,
}

impl Failure {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

/// The `result` line of a successful turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    /// Spent by this turn, in millionths of a USD, as the CLI estimates it.
    pub cost_micro_usd: i64,
    pub usage: Value,
    pub text: String,
}

fn cut(text: &str) -> String {
    text.chars().take(300).collect()
}

#[allow(clippy::cast_possible_truncation)]
fn micro(usd: f64) -> i64 {
    (usd * 1_000_000.0).round() as i64
}

/// One claude child with its proxy.
pub struct Session {
    child: Group,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: Arc<Mutex<String>>,
    drain: Option<tokio::task::JoinHandle<()>>,
    proxy: Proxy,
    identity: Option<Identity>,
    timeout: Duration,
    spin: Spin,
    pending: HashMap<String, (String, String)>,
    cost_seen: f64,
    answered: bool,
}

impl Session {
    /// Starts the proxy and the child; no prompt is sent yet.
    pub async fn start(config: &AgentConfig) -> std::io::Result<Self> {
        let proxy = Proxy::start(ProxyConfig {
            gateway_url: config.gateway_url.clone(),
            gateway_key: config.gateway_key.clone(),
            run_id: config.run_id.clone(),
            stage: config.stage.clone(),
            product: None,
            ticket: None,
        })
        .await?;
        let policy = Policy {
            cwd: config.cwd.clone(),
            owned: if config.read_only {
                vec![format!("{}/", crate::clone::WORK_DIR)]
            } else {
                Vec::new()
            },
            gateway_host: proxy.host.clone(),
        };
        let settings = settings_json(&hook_command(&config.hook_exe, &policy));
        let mut command = Command::new(&config.claude_bin);
        command
            .args(agent_args(&config.model, config.read_only, &settings))
            .current_dir(&config.cwd)
            .env_clear();
        command.envs(agent_env(&config.home, &proxy.url));
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(identity) = config.identity {
            identity.apply(&mut command);
        }
        let mut child = match spawn_group(command, config.identity) {
            Ok(child) => child,
            Err(error) => {
                proxy.close().await;
                return Err(error);
            }
        };
        let (Some(stdin), Some(stdout), Some(stderr)) = (
            child.stdin().take(),
            child.stdout().take(),
            child.stderr().take(),
        ) else {
            kill_group(&mut child).await;
            proxy.close().await;
            return Err(std::io::Error::other("the agent has no pipes"));
        };
        let tail = Arc::new(Mutex::new(String::new()));
        let drain = tokio::spawn(drain(stderr, Arc::clone(&tail)));
        Ok(Self {
            child,
            stdin: Some(stdin),
            lines: BufReader::new(stdout).lines(),
            stderr: tail,
            drain: Some(drain),
            proxy,
            identity: config.identity,
            timeout: config.timeout,
            spin: Spin::default(),
            pending: HashMap::new(),
            cost_seen: 0.0,
            answered: false,
        })
    }

    /// Sends one prompt and reads until its `result` line.
    pub async fn turn(&mut self, prompt: &str) -> Result<Done, Failure> {
        if self.answered {
            self.discard_late_lines().await;
        }
        let line = json!({"type": "user", "message": {"role": "user", "content": prompt}});
        let sent = match self.stdin.as_mut() {
            Some(stdin) => stdin.write_all(format!("{line}\n").as_bytes()).await,
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        };
        let deadline = Instant::now() + self.timeout;
        let outcome = match sent {
            Ok(()) => self.read_until_result(deadline).await,
            Err(_) => Err(self.ended().await),
        };
        if outcome.is_err() {
            self.stop().await;
        }
        outcome
    }

    /// The CLI may print a second `result` for a finished turn (a task notification starts another one); read
    /// as the answer to the next prompt it would end that turn before the agent acted.
    async fn discard_late_lines(&mut self) {
        while let Ok(Ok(Some(_))) =
            tokio::time::timeout(LATE_LINES_WINDOW, self.lines.next_line()).await
        {}
    }

    async fn read_until_result(&mut self, deadline: Instant) -> Result<Done, Failure> {
        loop {
            let next = tokio::select! {
                biased;
                () = self.proxy.budget.cancelled() => return Err(Failure::new("the Workspace budget is exhausted")),
                () = tokio::time::sleep_until(deadline) => {
                    let minutes = (self.timeout.as_secs_f64() / 60.0).round();
                    return Err(Failure::new(format!("the agent timed out after {minutes} minutes")));
                }
                next = self.lines.next_line() => next,
            };
            let Ok(Some(line)) = next else {
                return Err(self.ended().await);
            };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                tracing::warn!("unparsed claude line");
                continue;
            };
            match message["type"].as_str() {
                Some("assistant") => self.remember_tool_calls(&message),
                Some("user") => {
                    if let Some(reason) = self.check_spin(&message) {
                        return Err(Failure::new(reason));
                    }
                }
                Some("result") => return self.finish_turn(&message),
                _ => {}
            }
        }
    }

    fn remember_tool_calls(&mut self, message: &Value) {
        for block in message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if block["type"] == "tool_use" {
                let id = block["id"].as_str().unwrap_or_default().to_owned();
                let name = block["name"].as_str().unwrap_or_default().to_owned();
                let command = block["input"]["command"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.pending.insert(id, (name, command));
            }
        }
    }

    fn check_spin(&mut self, message: &Value) -> Option<String> {
        for block in message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if block["type"] != "tool_result" {
                continue;
            }
            let Some((tool, command)) = block["tool_use_id"]
                .as_str()
                .and_then(|id| self.pending.remove(id))
            else {
                continue;
            };
            let failed = block["is_error"].as_bool().unwrap_or(false);
            let exit_code = if failed {
                exit_code_in(&text_of(&block["content"]))
            } else {
                0
            };
            if let Some(reason) = self
                .spin
                .track(&tool, &command, exit_code, &block["content"])
            {
                return Some(reason);
            }
        }
        None
    }

    fn finish_turn(&mut self, result: &Value) -> Result<Done, Failure> {
        let subtype = result["subtype"].as_str().unwrap_or("unknown");
        if subtype != "success" {
            return Err(Failure::new(format!("the agent stopped: {subtype}")));
        }
        let text = result["result"].as_str().unwrap_or_default().to_owned();
        if result["is_error"].as_bool().unwrap_or(false) {
            return Err(Failure::new(cut(&format!(
                "the agent reported an error: {text}"
            ))));
        }
        let total = result["total_cost_usd"]
            .as_f64()
            .unwrap_or(0.0)
            .max(self.cost_seen);
        let cost_micro_usd = micro(total - self.cost_seen);
        self.cost_seen = total;
        self.answered = true;
        Ok(Done {
            cost_micro_usd,
            usage: result["usage"].clone(),
            text,
        })
    }

    async fn ended(&mut self) -> Failure {
        let status = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
        if let Some(drain) = self.drain.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), drain).await;
        }
        let tail = self
            .stderr
            .lock()
            .map(|text| text.trim().to_owned())
            .unwrap_or_default();
        let crash = match status {
            Ok(Ok(status)) if !status.success() => {
                let last = tail.lines().last().unwrap_or_default();
                Some(if last.is_empty() {
                    format!("claude exited with {status}")
                } else {
                    last.to_owned()
                })
            }
            _ => None,
        };
        Failure::new(match crash {
            Some(crash) => cut(&format!(
                "the agent ended without a result message: {crash}"
            )),
            None => "the agent ended without a result message".to_owned(),
        })
    }

    async fn stop(&mut self) -> bool {
        self.stdin = None;
        let mut dead = kill_group(&mut self.child).await;
        if let Some(identity) = self.identity {
            dead &= kill_all(identity).await;
        }
        dead
    }

    /// Ends the child, every process it left behind and the proxy. False when a process of the agent still
    /// runs: nothing it could reach may be trusted then.
    pub async fn finish(mut self) -> bool {
        self.stdin = None;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
        let dead = self.stop().await;
        self.proxy.close().await;
        dead
    }
}

async fn drain(stderr: tokio::process::ChildStderr, tail: Arc<Mutex<String>>) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        tracing::debug!(%line, "claude stderr");
        if let Ok(mut text) = tail.lock() {
            text.push_str(&line);
            text.push('\n');
            if text.len() > 4000 {
                let from = text.ceil_char_boundary(text.len() - 2000);
                text.drain(..from);
            }
        }
    }
}

#[cfg(test)]
mod tests;
