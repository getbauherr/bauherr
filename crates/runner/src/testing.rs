//! Helpers of the unit tests: a fake `claude` and a real bare repository.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A `claude` that answers the n-th line on its stdin by running the n-th snippet with `$d` set to its directory.
pub struct FakeClaude {
    pub dir: tempfile::TempDir,
}

impl FakeClaude {
    pub fn new(turns: &[String]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("claude");
        let body = "#!/bin/sh\nd=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$d/args\"\nenv > \"$d/env\"\npwd > \"$d/pwd\"\nn=0\n\
            while IFS= read -r line; do\n  n=$((n+1))\n  printf '%s\\n' \"$line\" >> \"$d/stdin\"\n  . \"$d/turn$n.sh\"\ndone\n";
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (n, snippet) in turns.iter().enumerate() {
            std::fs::write(dir.path().join(format!("turn{}.sh", n + 1)), snippet).unwrap();
        }
        Self { dir }
    }

    pub fn bin(&self) -> PathBuf {
        self.dir.path().join("claude")
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }
}

/// Shell that prints the given stream-json lines.
pub fn emit(lines: &[String]) -> String {
    format!("cat <<'__EOF__'\n{}\n__EOF__\n", lines.join("\n"))
}

pub fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare repository `o/n.git` whose `main` holds `README.md`.
pub struct Origin {
    pub root: tempfile::TempDir,
}

impl Origin {
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("o/n.git");
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "--bare", "-b", "main"]);
        git(&work, &["init", "-b", "main"]);
        std::fs::write(work.join("README.md"), "hello\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-m", "init"]);
        git(&work, &["push", bare.to_str().unwrap(), "main"]);
        Self { root }
    }

    pub fn url(&self) -> String {
        format!("file://{}/o/n.git", self.root.path().display())
    }

    pub fn bare(&self) -> PathBuf {
        self.root.path().join("o/n.git")
    }

    pub fn git(&self, args: &[&str]) -> String {
        git(&self.bare(), args)
    }

    /// Pushes a commit adding `file` to `branch`, as someone else would.
    pub fn push_commit(&self, branch: &str, file: &str) {
        let other = tempfile::tempdir().unwrap();
        git(
            other.path(),
            &["clone", "-q", self.bare().to_str().unwrap(), "."],
        );
        if self.git(&["branch", "--list", branch]).is_empty() {
            git(other.path(), &["switch", "-c", branch]);
        } else {
            git(other.path(), &["switch", branch]);
        }
        std::fs::write(other.path().join(file), "x\n").unwrap();
        git(other.path(), &["add", "-A"]);
        git(other.path(), &["commit", "-m", "other"]);
        git(
            other.path(),
            &["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")],
        );
    }
}

pub mod mock {
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::Mutex;

    use async_trait::async_trait;
    use serde_json::Value;

    use crate::server::{
        Beat, Checkout, Lease, Outcome, Proof, Result, RunnerError, Server, Verdict, Work,
    };

    #[derive(Default)]
    pub struct State {
        pub work: Option<Work>,
        pub token_error: Option<RunnerError>,
        pub tokens: usize,
        pub heartbeats: Vec<Beat>,
        pub lease_lost_after: Option<usize>,
        pub comments: VecDeque<Vec<Value>>,
        pub proofs: Vec<Proof>,
        pub submits: Vec<Outcome>,
        pub verdicts: VecDeque<Verdict>,
        pub released: bool,
    }

    /// A server that records what the Runner does and answers as scripted.
    #[derive(Default)]
    pub struct MockServer {
        pub state: Mutex<State>,
    }

    impl MockServer {
        pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
            f(&mut self.state.lock().unwrap())
        }
    }

    #[async_trait]
    impl Server for MockServer {
        async fn claim(&self) -> Result<Option<Work>> {
            Ok(self.with(|s| s.work.take()))
        }

        async fn heartbeat(&self, _lease: &Lease, beat: Beat) -> Result<()> {
            self.with(|s| {
                s.heartbeats.push(beat);
                match s.lease_lost_after {
                    Some(after) if s.heartbeats.len() > after => {
                        Err(RunnerError::LeaseLost("lease gone".to_owned()))
                    }
                    _ => Ok(()),
                }
            })
        }

        async fn git_token(&self, _lease: &Lease) -> Result<String> {
            self.with(|s| {
                s.tokens += 1;
                s.token_error
                    .clone()
                    .map_or_else(|| Ok("TOKEN".to_owned()), Err)
            })
        }

        async fn comments(&self, _lease: &Lease) -> Result<Vec<Value>> {
            Ok(self.with(|s| s.comments.pop_front().unwrap_or_default()))
        }

        async fn proofs(&self, _lease: &Lease, proofs: Vec<Proof>) -> Result<Vec<i64>> {
            Ok(self.with(|s| {
                let first = 100 + i64::try_from(s.proofs.len()).unwrap_or(0);
                let ids = (first..).take(proofs.len()).collect();
                s.proofs.extend(proofs);
                ids
            }))
        }

        async fn submit(&self, _lease: &Lease, outcome: Outcome) -> Result<Verdict> {
            Ok(self.with(|s| {
                s.submits.push(outcome);
                s.verdicts.pop_front().unwrap_or(Verdict::Accepted)
            }))
        }

        async fn release(&self, _lease: &Lease) -> Result<()> {
            self.with(|s| s.released = true);
            Ok(())
        }
    }

    pub fn work(origin_url: &str, stage: &str, role: &str, push: Option<&str>) -> Work {
        Work {
            lease: Lease {
                run_id: 7,
                token: "tok".to_owned(),
            },
            record_id: 1,
            stage: stage.to_owned(),
            role: role.to_owned(),
            read_only: false,
            model: "m".to_owned(),
            gateway_key: "KEY".to_owned(),
            checkout: Checkout {
                remote: origin_url.to_owned(),
                user: "x-access-token".to_owned(),
                default_branch: "main".to_owned(),
                branch: "bauherr/7-7".to_owned(),
                from: None,
                push: push.map(str::to_owned),
            },
            files: BTreeMap::from([
                ("context.json".to_owned(), "{}".to_owned()),
                ("SKILL.md".to_owned(), "skill".to_owned()),
            ]),
            criteria: vec!["c1".to_owned(), "c2".to_owned()],
        }
    }
}
