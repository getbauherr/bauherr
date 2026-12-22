//! A hardened clone of the repository a run works in.
//!
//! Every git call ignores the repository's own configuration: `.git/config` is rewritten from a snapshot taken
//! after the clone, hooks, fsmonitor, filters' helpers and credential helpers are switched off, and the token is
//! passed as an `http.extraheader` through the environment of `clone`, `fetch` and `push` only.

use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tokio::io::AsyncWriteExt as _;
use tokio::process::Command;

use crate::uid_pool::{Identity, PoolError, UidPool, kill_all};

pub const WORK_DIR: &str = ".bauherr";
const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";
const NETWORK: [&str; 3] = ["clone", "fetch", "push"];
const HARDENING: [&str; 15] = [
    "--no-optional-locks",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.sshCommand=ssh",
    "-c",
    "core.pager=cat",
    "-c",
    "core.attributesFile=/dev/null",
    "-c",
    "credential.helper=",
    "-c",
    "protocol.ext.allow=never",
];

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Pool(#[from] PoolError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl From<GitError> for crate::server::RunnerError {
    fn from(error: GitError) -> Self {
        Self::Server(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, GitError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneOptions {
    /// Clone address without credentials.
    pub url: String,
    pub default_branch: String,
    pub token: String,
    /// User name sent with the token; GitHub accepts any, GitLab wants `oauth2`.
    pub user: String,
    /// The branch to create from the default branch.
    pub branch: String,
    /// An existing branch to check out and push to instead of creating `branch`.
    pub checkout: Option<String>,
    /// The directory the run's private root is created in.
    pub parent: PathBuf,
}

impl CloneOptions {
    #[must_use]
    pub fn new(url: &str, default_branch: &str, token: &str, branch: &str) -> Self {
        Self {
            url: url.to_owned(),
            default_branch: default_branch.to_owned(),
            token: token.to_owned(),
            user: "x-access-token".to_owned(),
            branch: branch.to_owned(),
            checkout: None,
            parent: std::env::temp_dir(),
        }
    }
}

fn auth_header(token: &str, user: &str) -> String {
    format!(
        "Authorization: Basic {}",
        STANDARD.encode(format!("{user}:{token}"))
    )
}

fn host_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[derive(Debug, Clone)]
struct Setup {
    home: PathBuf,
    auth: String,
    identity: Option<Identity>,
}

impl Setup {
    fn command(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .args(HARDENING)
            .args(args)
            .current_dir(cwd)
            .env_clear();
        command
            .env(
                "PATH",
                host_env("PATH").unwrap_or_else(|| DEFAULT_PATH.to_owned()),
            )
            .env("HOME", &self.home)
            .env("TMPDIR", &self.home)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                host_env("GIT_CONFIG_GLOBAL").unwrap_or_else(|| "/dev/null".to_owned()),
            )
            .env("GIT_AUTHOR_NAME", "Bauherr")
            .env("GIT_AUTHOR_EMAIL", "bauherr@users.noreply.invalid")
            .env("GIT_COMMITTER_NAME", "Bauherr")
            .env("GIT_COMMITTER_EMAIL", "bauherr@users.noreply.invalid");
        if args.first().is_some_and(|verb| NETWORK.contains(verb)) {
            command
                .env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.extraheader")
                .env("GIT_CONFIG_VALUE_0", &self.auth);
        }
        if let Some(identity) = self.identity {
            identity.apply(&mut command);
        }
        command
    }

    async fn run(&self, cwd: &Path, args: &[&str], stdin: Option<&str>) -> Result<String> {
        let mut command = self.command(cwd, args);
        command.stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(text.as_bytes()).await?;
        }
        let out = child.wait_with_output().await?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        Err(GitError::Failed(format!(
            "git {} failed: {}",
            args.join(" "),
            said.trim()
        )))
    }
}

/// A checkout owned by one run. Call [`Repo::cleanup`] when the run ends.
#[derive(Debug)]
pub struct Repo {
    /// The working tree.
    pub dir: PathBuf,
    /// Home directory of the run; the agent's `HOME` and `TMPDIR`.
    pub home: PathBuf,
    /// Branch the run pushes to.
    pub branch: String,
    /// `HEAD` right after the clone.
    pub base_sha: String,
    root: PathBuf,
    setup: Setup,
    snapshot: String,
    pool: Arc<UidPool>,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn make_root(parent: &Path) -> std::io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!(
        "bauherr-run-{}-{nanos}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let root = parent.join(name);
    std::fs::DirBuilder::new().mode(0o700).create(&root)?;
    Ok(root)
}

impl Repo {
    /// Clones `options.repo` with depth 50 into a fresh root owned by the next free run identity.
    pub async fn clone(options: &CloneOptions, pool: &Arc<UidPool>) -> Result<Self> {
        let root = make_root(&options.parent)?;
        match Self::clone_into(&root, options, pool).await {
            Ok(repo) => Ok(repo),
            Err(error) => {
                if let Ok(Some(identity)) = pool.identity_for(&root) {
                    kill_all(identity).await;
                }
                pool.release(&root);
                let _ = std::fs::remove_dir_all(&root);
                Err(error)
            }
        }
    }

    async fn clone_into(root: &Path, options: &CloneOptions, pool: &Arc<UidPool>) -> Result<Self> {
        let identity = pool.claim(root)?;
        let (dir, home) = (root.join("repo"), root.join("home"));
        std::fs::create_dir(&home)?;
        if let Some(Identity { uid, gid }) = identity {
            for path in [root, home.as_path()] {
                std::os::unix::fs::chown(path, Some(uid), Some(gid))?;
            }
        }
        let setup = Setup {
            home: home.clone(),
            auth: auth_header(&options.token, &options.user),
            identity,
        };
        let branch = options
            .checkout
            .as_deref()
            .unwrap_or(&options.default_branch);
        let dir_arg = dir.to_string_lossy();
        let clone = [
            "clone",
            "--depth",
            "50",
            "--no-tags",
            "--branch",
            branch,
            &options.url,
            &dir_arg,
        ];
        setup.run(root, &clone, None).await?;
        if options.checkout.is_none() {
            setup
                .run(&dir, &["switch", "-c", &options.branch], None)
                .await?;
        }
        let mut exclude = std::fs::OpenOptions::new()
            .append(true)
            .open(dir.join(".git/info/exclude"))?;
        writeln!(exclude, "\n/{WORK_DIR}/")?;
        let base_sha = setup
            .run(&dir, &["rev-parse", "HEAD"], None)
            .await?
            .trim()
            .to_owned();
        let snapshot = std::fs::read_to_string(dir.join(".git/config"))?;
        Ok(Self {
            dir,
            home,
            branch: options
                .checkout
                .clone()
                .unwrap_or_else(|| options.branch.clone()),
            base_sha,
            root: root.to_path_buf(),
            setup,
            snapshot,
            pool: Arc::clone(pool),
        })
    }

    /// The identity the run's processes use; `None` without root.
    #[must_use]
    pub fn identity(&self) -> Option<Identity> {
        self.setup.identity
    }

    /// Swaps the credential later `fetch` and `push` calls send. Nothing is written to disk.
    pub fn use_token(&mut self, token: &str, user: &str) {
        self.setup.auth = auth_header(token, user);
    }

    fn restore_config(&self) -> Result<()> {
        let git_dir = self.dir.join(".git");
        if !std::fs::symlink_metadata(&git_dir)?.is_dir() {
            return Err(GitError::Failed(
                "the checkout lost its .git directory".to_owned(),
            ));
        }
        for name in ["config", "config.worktree", "commondir"] {
            match std::fs::remove_file(git_dir.join(name)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(git_dir.join("config"))?;
        file.write_all(self.snapshot.as_bytes())?;
        Ok(())
    }

    async fn run(&self, args: &[&str], stdin: Option<&str>) -> Result<String> {
        self.restore_config()?;
        self.setup.run(&self.dir, args, stdin).await
    }

    /// Runs git in the checkout and returns the trimmed output.
    pub async fn git(&self, args: &[&str]) -> Result<String> {
        Ok(self.run(args, None).await?.trim().to_owned())
    }

    /// Makes `origin/<base>` available, unshallowing a shallow clone.
    pub async fn fetch_base(&self, base: &str) -> Result<()> {
        let shallow = self.git(&["rev-parse", "--is-shallow-repository"]).await? == "true";
        let refspec = format!("{base}:refs/remotes/origin/{base}");
        let mut args = vec!["fetch"];
        if shallow {
            args.push("--unshallow");
        }
        args.extend(["--no-tags", "origin", &refspec]);
        self.git(&args).await.map(drop)
    }

    /// The stable patch id of `HEAD` against the merge base with `origin/<base>`; needs [`Repo::fetch_base`] first.
    pub async fn patch_id(&self, base: &str) -> Result<String> {
        let upstream = format!("origin/{base}");
        let merge_base = self.git(&["merge-base", &upstream, "HEAD"]).await?;
        let range = format!("{merge_base}..HEAD");
        let diff = self
            .run(&["diff", "--no-ext-diff", "--no-textconv", &range], None)
            .await?;
        let out = self.run(&["patch-id", "--stable"], Some(&diff)).await?;
        Ok(out.split(' ').next().unwrap_or_default().trim().to_owned())
    }

    /// Stages and commits everything; true when `HEAD` moved off the clone's starting point.
    pub async fn commit_all(&self, message: &str) -> Result<bool> {
        self.git(&["add", "-A"]).await?;
        if !self.git(&["status", "--porcelain"]).await?.is_empty() {
            self.git(&["commit", "-m", message]).await?;
        }
        Ok(self.git(&["rev-parse", "HEAD"]).await? != self.base_sha)
    }

    /// Commits and pushes to the run's branch; false when there was nothing to commit. With `guarded`
    /// the push fails when the branch moved since the clone.
    pub async fn commit_and_push(&self, message: &str, guarded: bool) -> Result<bool> {
        if !self.commit_all(message).await? {
            return Ok(false);
        }
        let lease = format!(
            "--force-with-lease=refs/heads/{}:{}",
            self.branch, self.base_sha
        );
        let target = format!("HEAD:refs/heads/{}", self.branch);
        let mut args = vec!["push"];
        if guarded {
            args.push(&lease);
        }
        args.extend(["origin", &target]);
        self.git(&args).await?;
        Ok(true)
    }

    /// Kills what the run left running, frees its identity and deletes the checkout.
    pub async fn cleanup(self) {
        if let Some(identity) = self.setup.identity {
            kill_all(identity).await;
        }
        self.pool.release(&self.root);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(test)]
mod tests;
