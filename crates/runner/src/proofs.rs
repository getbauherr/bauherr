//! The proofs of a verify run: `.bauherr/proofs.json` is read, checked, run offline in the checkout and stored.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::clone::Repo;
use crate::group::{kill_group, spawn_group};
use crate::server::{Lease, Problem, Proof, ProofKind, Result, Server};
mod read;

use read::{Entry, Kind, Read, read_entries, refusals};

pub const PROOFS_FILE: &str = "proofs.json";
pub const COMMAND_TIMEOUT: Duration = Duration::from_mins(5);
pub const BODY_MAX: usize = 20_000;
const MAX_ENTRIES: usize = 50;
const NO_GATEWAY: &str = "no-gateway.invalid";
const TIMED_OUT: i32 = 124;
const FAILED: i32 = 1;
const BUFFER_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// Proof reference named by the agent to the id the server stored it under.
    Refs(BTreeMap<String, String>),
    Problems(Vec<Problem>),
}

fn cut(text: &str) -> String {
    let count = text.chars().count();
    if count <= BODY_MAX {
        text.to_owned()
    } else {
        text.chars().skip(count - BODY_MAX).collect()
    }
}

struct Ran {
    exit_code: i32,
    body: String,
}

type Captured = Arc<Mutex<Vec<u8>>>;

async fn read_capped(mut stream: impl AsyncRead + Unpin, kept: Captured, full: CancellationToken) {
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.extend_from_slice(&buffer[..n]);
                if kept.len() > BUFFER_BYTES {
                    kept.truncate(BUFFER_BYTES);
                    full.cancel();
                    return;
                }
            }
        }
    }
}

fn text(kept: &Captured) -> String {
    let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    String::from_utf8_lossy(&kept).into_owned()
}

async fn run_command(repo: &Repo, command_text: &str, timeout: Duration) -> std::io::Result<Ran> {
    let host =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let mut command = Command::new("sh");
    command
        .args(["-c", command_text])
        .current_dir(&repo.dir)
        .env_clear();
    command
        .env("PATH", host("PATH", "/usr/local/bin:/usr/bin:/bin"))
        .env("HOME", &repo.home)
        .env("TMPDIR", &repo.home)
        .env("LANG", host("LANG", "C.UTF-8"))
        .env("CI", "1")
        .env("NODE_ENV", "test");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(identity) = repo.identity() {
        identity.apply(&mut command);
    }
    let mut child = spawn_group(command, repo.identity())?;
    let (Some(out), Some(err)) = (child.stdout().take(), child.stderr().take()) else {
        kill_group(&mut child).await;
        return Err(std::io::Error::other("the proof command has no pipes"));
    };
    let (stdout, stderr) = (Captured::default(), Captured::default());
    let full = CancellationToken::new();
    let read = async {
        tokio::join!(
            read_capped(out, Arc::clone(&stdout), full.clone()),
            read_capped(err, Arc::clone(&stderr), full.clone()),
        );
    };
    let killed = tokio::select! {
        biased;
        () = full.cancelled() => true,
        () = read => false,
        () = tokio::time::sleep(timeout) => true,
    };
    let exit_code = if killed {
        kill_group(&mut child).await;
        TIMED_OUT
    } else {
        child.wait().await?.code().unwrap_or(FAILED)
    };
    let note = if exit_code == TIMED_OUT {
        format!(" (stopped after {} seconds)", timeout.as_secs())
    } else {
        String::new()
    };
    let output = format!("{}{}", text(&stdout), text(&stderr));
    Ok(Ran {
        exit_code,
        body: cut(&format!(
            "$ {command_text}\nexit code: {exit_code}{note}\n\n{output}"
        )),
    })
}

async fn stored(repo: &Repo, item: &Entry, sha: &str, timeout: Duration) -> std::io::Result<Proof> {
    let proof = |kind, body, url, exit_code| Proof {
        criterion: item.criterion.clone(),
        kind,
        sha: sha.to_owned(),
        body,
        url,
        exit_code,
    };
    Ok(match &item.kind {
        Kind::Text(body) => proof(ProofKind::Output, Some(body.clone()), None, None),
        Kind::Url(url) => proof(ProofKind::Link, None, Some(url.clone()), None),
        Kind::Command(command) => {
            let ran = run_command(repo, command, timeout).await?;
            proof(ProofKind::Output, Some(ran.body), None, Some(ran.exit_code))
        }
    })
}

/// Reads `.bauherr/proofs.json`, refuses it as a whole when anything is wrong, otherwise discards tracked
/// edits, runs the proofs one after the other and hands them to the server.
pub async fn record_proofs(
    server: &dyn Server,
    lease: &Lease,
    repo: &Repo,
    criteria: &[String],
    head_sha: &str,
) -> Result<Recorded> {
    record_with_timeout(server, lease, repo, criteria, head_sha, COMMAND_TIMEOUT).await
}

async fn record_with_timeout(
    server: &dyn Server,
    lease: &Lease,
    repo: &Repo,
    criteria: &[String],
    head_sha: &str,
    timeout: Duration,
) -> Result<Recorded> {
    let entries = match read_entries(&repo.dir).await {
        None => return Ok(Recorded::Refs(BTreeMap::new())),
        Some(Read::Problems(problems)) => return Ok(Recorded::Problems(problems)),
        Some(Read::Entries(entries)) => entries,
    };
    let refused = refusals(&entries, criteria);
    if !refused.is_empty() {
        return Ok(Recorded::Problems(refused));
    }
    repo.git(&["checkout", "--", "."]).await?;
    let mut proofs = Vec::new();
    for item in &entries {
        proofs.push(stored(repo, item, head_sha, timeout).await?);
    }
    let ids = server.proofs(lease, proofs).await?;
    Ok(Recorded::Refs(
        entries
            .iter()
            .zip(ids)
            .map(|(item, id)| (item.reference.clone(), id.to_string()))
            .collect(),
    ))
}

/// Replaces the proof references in `result.criteria[].proof[]` with the stored ids; references nobody
/// stored stay. A `criteria` that is not a list of objects with string lists is left alone.
#[must_use]
pub fn with_proof_ids(
    mut result: Map<String, Value>,
    refs: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let Some(Value::Array(criteria)) = result.get("criteria") else {
        return result;
    };
    let well_formed = criteria.iter().all(|c| {
        c.get("proof")
            .and_then(Value::as_array)
            .is_some_and(|proofs| proofs.iter().all(Value::is_string))
    });
    if !well_formed {
        return result;
    }
    let mapped: Vec<Value> = criteria
        .iter()
        .map(|criterion| {
            let mut criterion = criterion.clone();
            if let Some(Value::Array(proofs)) = criterion.get_mut("proof") {
                for proof in proofs.iter_mut() {
                    let named = proof.as_str().and_then(|name| refs.get(name));
                    if let Some(id) = named {
                        *proof = Value::String(id.clone());
                    }
                }
            }
            criterion
        })
        .collect();
    result.insert("criteria".to_owned(), Value::Array(mapped));
    result
}

#[cfg(test)]
mod tests;
