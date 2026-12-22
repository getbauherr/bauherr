use std::ops::{Deref, DerefMut};
use std::os::unix::fs::MetadataExt as _;
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, ProcessGroup};
use tokio::process::Command;
use tokio::time::Instant;

use crate::uid_pool::{Identity, kill_all_blocking};

const DEATH_WAIT: Duration = Duration::from_secs(5);
const DEATH_POLL: Duration = Duration::from_millis(2);

/// A child that leads its own process group. Dropping the handle kills the whole group and, for a run
/// user, every process of that user.
pub struct Group {
    child: Box<dyn ChildWrapper>,
    identity: Option<Identity>,
    pgid: Option<u32>,
}

impl Deref for Group {
    type Target = dyn ChildWrapper;

    fn deref(&self) -> &Self::Target {
        self.child.as_ref()
    }
}

impl DerefMut for Group {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.child.as_mut()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        if let Some(identity) = self.identity {
            kill_all_blocking(identity);
        }
    }
}

/// Starts `command` as the leader of its own process group.
pub fn spawn_group(command: Command, identity: Option<Identity>) -> std::io::Result<Group> {
    let child = CommandWrap::from(command)
        .wrap(ProcessGroup::leader())
        .spawn()?;
    let pgid = child.id();
    Ok(Group {
        child,
        identity,
        pgid,
    })
}

/// A process that still runs, as `/proc` shows it.
pub(crate) struct Running {
    pub pgid: u32,
    pub uid: u32,
}

fn running() -> Vec<Running> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
            if matches!(fields.next()?, "Z" | "X") {
                return None;
            }
            Some(Running {
                pgid: fields.nth(1)?.parse().ok()?,
                uid: entry.metadata().ok()?.uid(),
            })
        })
        .collect()
}

/// A kill only asks for the death: waits until none of the killed processes runs any more. A zombie no
/// longer runs.
pub(crate) async fn until_dead(killed: impl Fn(&Running) -> bool) {
    let deadline = Instant::now() + DEATH_WAIT;
    while running().iter().any(&killed) && Instant::now() < deadline {
        tokio::time::sleep(DEATH_POLL).await;
    }
}

/// Kills the whole process group of `child`, reaps it and waits until no process of the group runs.
pub async fn kill_group(child: &mut Group) {
    let _ = child.start_kill();
    let _ = tokio::time::timeout(DEATH_WAIT, child.wait()).await;
    if let Some(pgid) = child.pgid {
        until_dead(|process| process.pgid == pgid).await;
    }
}
