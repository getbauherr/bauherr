use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tokio::process::Command;

use crate::group::{DEATH_WAIT, until_dead};

pub const FIRST_RUN_UID: u32 = 10001;
pub const RUN_SLOTS: u32 = 32;

/// The user a run's processes and files belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub uid: u32,
    pub gid: u32,
}

impl Identity {
    /// Makes `command` run as this user.
    pub fn apply(self, command: &mut Command) {
        command.uid(self.uid).gid(self.gid);
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PoolError {
    #[error("all {RUN_SLOTS} run identities are in use")]
    Exhausted,
}

/// Hands every run its own uid when the worker runs as root; without root nobody drops privileges.
#[derive(Debug)]
pub struct UidPool {
    root: bool,
    claimed: Mutex<BTreeMap<PathBuf, Identity>>,
}

impl UidPool {
    #[must_use]
    pub fn new(root: bool) -> Self {
        Self {
            root,
            claimed: Mutex::new(BTreeMap::new()),
        }
    }

    /// A pool that drops privileges when this process is root.
    #[must_use]
    pub fn detect() -> Self {
        Self::new(is_root())
    }

    fn claims(&self) -> std::sync::MutexGuard<'_, BTreeMap<PathBuf, Identity>> {
        self.claimed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reserves the lowest free uid for the checkout root; `None` without root.
    pub fn claim(&self, root: &Path) -> Result<Option<Identity>, PoolError> {
        if !self.root {
            return Ok(None);
        }
        let mut claimed = self.claims();
        let taken: Vec<u32> = claimed.values().map(|identity| identity.uid).collect();
        let uid = (FIRST_RUN_UID..FIRST_RUN_UID + RUN_SLOTS)
            .find(|uid| !taken.contains(uid))
            .ok_or(PoolError::Exhausted)?;
        let identity = Identity { uid, gid: uid };
        claimed.insert(root.to_path_buf(), identity);
        Ok(Some(identity))
    }

    pub fn release(&self, root: &Path) {
        self.claims().remove(root);
    }

    /// The identity of the claimed root `path` lies under; `None` without root, an error for an unclaimed path.
    pub fn identity_for(&self, path: &Path) -> Result<Option<Identity>, UnclaimedPath> {
        if !self.root {
            return Ok(None);
        }
        self.claims()
            .iter()
            .find(|(root, _)| path.starts_with(root))
            .map(|(_, identity)| Some(*identity))
            .ok_or_else(|| UnclaimedPath(path.to_path_buf()))
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("no run identity is claimed for {}", .0.display())]
pub struct UnclaimedPath(pub PathBuf);

fn is_root() -> bool {
    nix::unistd::geteuid().is_root()
}

fn kill_command(identity: Identity) -> Command {
    let mut command = Command::new("kill");
    command
        .args(["-KILL", "--", "-1"])
        .stdin(std::process::Stdio::null());
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    identity.apply(&mut command);
    command
}

/// Kills every process of `identity`, so no leftover of a run survives into the next run of that uid.
/// False when one still runs after the wait.
pub async fn kill_all(identity: Identity) -> bool {
    if let Ok(mut child) = kill_command(identity).spawn() {
        let _ = child.wait().await;
    }
    until_dead(DEATH_WAIT, |process| process.uid == identity.uid).await
}

/// [`kill_all`] for a `Drop`, where nothing can be awaited.
pub fn kill_all_blocking(identity: Identity) {
    if let Ok(mut child) = kill_command(identity).as_std_mut().spawn() {
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_root_there_is_no_identity() {
        let pool = UidPool::new(false);
        assert_eq!(pool.claim(Path::new("/x/a")), Ok(None));
        assert_eq!(pool.identity_for(Path::new("/x/a")), Ok(None));
    }

    #[test]
    fn every_root_claims_its_own_uid_and_an_unclaimed_path_is_refused() {
        let pool = UidPool::new(true);
        let a = pool.claim(Path::new("/x/a")).unwrap().unwrap();
        let b = pool.claim(Path::new("/x/b")).unwrap().unwrap();
        assert_eq!((a.uid, b.uid), (FIRST_RUN_UID, FIRST_RUN_UID + 1));
        assert_eq!(pool.identity_for(Path::new("/x/a/repo/file")), Ok(Some(a)));
        assert_eq!(pool.identity_for(Path::new("/x/b")), Ok(Some(b)));
        assert!(pool.identity_for(Path::new("/x/ab")).is_err());
        pool.release(Path::new("/x/a"));
        assert_eq!(pool.claim(Path::new("/x/c")).unwrap(), Some(a));
    }

    #[test]
    fn the_pool_has_32_slots() {
        let pool = UidPool::new(true);
        for slot in 0..RUN_SLOTS {
            pool.claim(Path::new(&format!("/x/{slot}"))).unwrap();
        }
        assert_eq!(pool.claim(Path::new("/x/more")), Err(PoolError::Exhausted));
    }
}
