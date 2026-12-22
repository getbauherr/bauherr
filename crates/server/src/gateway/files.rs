use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use tokio::io::AsyncWriteExt as _;

use super::providers::SecretExt;

/// Where the gateway reads the key of Connection `conn` of Workspace `workspace`.
#[must_use]
pub fn provider_file(config_dir: &Path, workspace: &str, conn: &str, ext: SecretExt) -> PathBuf {
    config_dir
        .join("providers")
        .join(format!("ws-{workspace}.{conn}.{}", ext.as_str()))
}

/// Writes `value` readable by its owner only, replacing what is there, and hands the file to the owner of
/// its directory when that is allowed (the gateway runs as another user than this process).
pub async fn write_private(path: &Path, value: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .await?;
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))
        .await?;
    file.write_all(value.as_bytes()).await?;
    file.flush().await?;
    if let Some(owner) = match path.parent() {
        Some(parent) => tokio::fs::metadata(parent).await.ok(),
        None => None,
    } {
        let _ = std::os::unix::fs::chown(path, Some(owner.uid()), Some(owner.gid()));
    }
    Ok(())
}

/// Saves the key of a Connection for the gateway to read; the file never exists half written.
pub async fn write_provider(
    config_dir: &Path,
    workspace: &str,
    conn: &str,
    secret: &str,
    ext: SecretExt,
) -> io::Result<()> {
    let target = provider_file(config_dir, workspace, conn, ext);
    let tmp = target.with_extension(format!("{}.tmp", ext.as_str()));
    write_private(&tmp, secret).await?;
    tokio::fs::rename(tmp, target).await
}

/// Removes the key files of one Connection; every extension when `exts` is empty.
pub async fn remove_provider(
    config_dir: &Path,
    workspace: &str,
    conn: &str,
    exts: &[SecretExt],
) -> io::Result<()> {
    let exts = if exts.is_empty() {
        &[SecretExt::Key, SecretExt::Json][..]
    } else {
        exts
    };
    for ext in exts {
        match tokio::fs::remove_file(provider_file(config_dir, workspace, conn, *ext)).await {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Removes every key file of a Workspace.
pub async fn remove_workspace_providers(config_dir: &Path, workspace: &str) -> io::Result<()> {
    let dir = config_dir.join("providers");
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return Ok(());
    };
    let prefix = format!("ws-{workspace}.");
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|name| name.strip_prefix(&prefix)) else {
            continue;
        };
        if is_connection_file(rest) {
            tokio::fs::remove_file(entry.path()).await?;
        }
    }
    Ok(())
}

fn is_connection_file(rest: &str) -> bool {
    let Some((conn, ext)) = rest.rsplit_once('.') else {
        return false;
    };
    matches!(ext, "key" | "json")
        && !conn.is_empty()
        && conn
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
