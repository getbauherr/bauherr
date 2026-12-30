use bauherr_core::relations::{ForgeField, RelationType};
use bauherr_forge::{Forge, ForgeError, ForgeKind};

use super::sync::forge_numbers;
use crate::forge_io::writer::WriteError;

/// One link on the forge: issue `mine` holds `field`, which names issue `other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub field: ForgeField,
    pub mine: i64,
    pub other: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Add,
    Remove,
}

fn server_error(kind: ForgeKind, error: &ForgeError) -> Option<u16> {
    match error {
        ForgeError::Transient {
            status: Some(status),
            ..
        } if kind == ForgeKind::Github && *status >= 500 => Some(*status),
        _ => None,
    }
}

async fn is_linked(
    forge: &dyn Forge,
    repo: &str,
    relation: &RelationType,
    link: Link,
) -> Result<bool, ForgeError> {
    let issue = forge.get_issue(repo, link.mine).await?;
    Ok(forge_numbers(&issue, relation).contains(&link.other))
}

async fn write(
    forge: &dyn Forge,
    repo: &str,
    link: Link,
    change: Change,
) -> Result<(), ForgeError> {
    let Link { field, mine, other } = link;
    match (field, change) {
        (ForgeField::Parent, Change::Add) => forge.add_sub_issue(repo, other, mine).await,
        (ForgeField::Parent, Change::Remove) => forge.remove_sub_issue(repo, other, mine).await,
        (ForgeField::BlockedBy, Change::Add) => forge.add_blocked_by(repo, mine, other).await,
        (ForgeField::BlockedBy, Change::Remove) => forge.remove_blocked_by(repo, mine, other).await,
    }
}

/// Makes the forge say what the factory wants about one link. A link that already stands as wanted is not
/// written. A server error of GitHub may hide a write that went through: the link is read again, and the
/// write is tried once more before it ends as `ForgeUnavailable`.
pub async fn sync_forge_link(
    forge: &dyn Forge,
    kind: ForgeKind,
    repo: &str,
    relation: &RelationType,
    link: Link,
    change: Change,
) -> Result<(), WriteError> {
    let wanted = change == Change::Add;
    if is_linked(forge, repo, relation, link).await? == wanted {
        return Ok(());
    }
    for last in [false, true] {
        let Err(error) = write(forge, repo, link, change).await else {
            return Ok(());
        };
        let Some(status) = server_error(kind, &error) else {
            return Err(error.into());
        };
        if is_linked(forge, repo, relation, link).await? == wanted {
            return Ok(());
        }
        if last {
            return Err(WriteError::ForgeUnavailable(format!(
                "GitHub did not take the link (error {status}) twice. Nothing was saved; try again in a minute."
            )));
        }
    }
    Ok(())
}
