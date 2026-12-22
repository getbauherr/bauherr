use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop, ProcessGroup};
use tokio::process::Command;

/// Starts `command` as the leader of its own process group that dies with the handle.
pub fn spawn_group(command: Command) -> std::io::Result<Box<dyn ChildWrapper>> {
    CommandWrap::from(command)
        .wrap(ProcessGroup::leader())
        .wrap(KillOnDrop)
        .spawn()
}

/// Kills the whole process group of `child` and reaps it.
pub async fn kill_group(child: &mut dyn ChildWrapper) {
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}
