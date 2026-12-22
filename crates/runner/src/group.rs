use std::ops::{Deref, DerefMut};
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, ProcessGroup};
use tokio::process::Command;

use crate::uid_pool::{Identity, kill_all_blocking};

/// A child that leads its own process group. Dropping the handle kills the whole group and, for a run
/// user, every process of that user.
pub struct Group {
    child: Box<dyn ChildWrapper>,
    identity: Option<Identity>,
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
    Ok(Group { child, identity })
}

/// Kills the whole process group of `child` and reaps it.
pub async fn kill_group(child: &mut Group) {
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}
