use std::ops::{Deref, DerefMut};
use std::os::unix::fs::MetadataExt as _;
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, ProcessGroup};
use tokio::process::Command;
use tokio::time::Instant;

use crate::uid_pool::{Identity, kill_all_blocking};

pub(crate) const DEATH_WAIT: Duration = Duration::from_secs(5);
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

pub(crate) struct Running {
    pub pgid: u32,
    pub uid: u32,
}

fn running() -> std::io::Result<Vec<Running>> {
    let live = std::fs::read_dir("/proc")?.flatten().filter_map(|entry| {
        let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
        let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
        if matches!(fields.next()?, "Z" | "X") {
            return None;
        }
        Some(Running {
            pgid: fields.nth(1)?.parse().ok()?,
            uid: entry.metadata().ok()?.uid(),
        })
    });
    Ok(live.collect())
}

pub(crate) async fn until_dead(wait: Duration, killed: impl Fn(&Running) -> bool) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        if let Ok(Ok(live)) = tokio::task::spawn_blocking(running).await
            && !live.iter().any(&killed)
        {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(DEATH_POLL).await;
    }
}

/// Kills the whole process group of `child` and reaps it. False when a process of the group still runs
/// after the wait.
pub async fn kill_group(child: &mut Group) -> bool {
    let _ = child.start_kill();
    let _ = tokio::time::timeout(DEATH_WAIT, child.wait()).await;
    match child.pgid {
        Some(pgid) => until_dead(DEATH_WAIT, |process| process.pgid == pgid).await,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_group_counts_as_dead_only_when_none_of_its_processes_runs() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30 & sleep 30"]);
        let mut child = spawn_group(command, None).unwrap();
        let pgid = child.pgid.unwrap();
        let short = Duration::from_millis(50);
        assert!(!until_dead(short, |process| process.pgid == pgid).await);
        assert!(kill_group(&mut child).await);
        assert!(until_dead(short, |process| process.pgid == pgid).await);
    }
}
