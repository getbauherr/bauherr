use sqlx::PgConnection;

use super::guards::{Owned, assert_in_workspace};
use super::{Error, Result, products};
use crate::auth::people;
use crate::error::ApiError;

/// What the Remove button of the settings pages can delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Product,
    Repository,
    TicketSource,
    Account,
}

impl Target {
    /// The collection name the form sends.
    pub fn parse(collection: &str) -> Result<Self> {
        match collection {
            "products" => Ok(Self::Product),
            "repositories" => Ok(Self::Repository),
            "ticket_sources" => Ok(Self::TicketSource),
            "bauherren" => Ok(Self::Account),
            _ => Err(Error::refused("Unknown collection.")),
        }
    }
}

/// Deletes one row after the guards of its kind: a Product only without tickets and references, an
/// account only another than the caller's own and never the last Admin.
pub async fn remove(
    db: &mut PgConnection,
    workspace: i64,
    actor: i64,
    target: Target,
    id: i64,
) -> Result<()> {
    match target {
        Target::Product => return products::delete(db, workspace, id).await,
        Target::Account => {
            if id == actor {
                return Err(Error::refused("You cannot remove yourself."));
            }
            people::assert_another_admin(&mut *db, id)
                .await
                .map_err(|error| match error {
                    ApiError::Invalid(sentence) => Error::refused(sentence),
                    ApiError::Internal(cause) => Error::Io(std::io::Error::other(cause)),
                    other => Error::refused(other.to_string()),
                })?;
            sqlx::query("DELETE FROM accounts WHERE id = $1")
                .bind(id)
                .execute(db)
                .await?;
        }
        Target::Repository => {
            assert_in_workspace(&mut *db, Owned::Repositories, &[id], workspace).await?;
            sqlx::query("DELETE FROM repositories WHERE id = $1")
                .bind(id)
                .execute(db)
                .await?;
        }
        Target::TicketSource => {
            assert_in_workspace(&mut *db, Owned::TicketSources, &[id], workspace).await?;
            sqlx::query("DELETE FROM ticket_sources WHERE id = $1")
                .bind(id)
                .execute(db)
                .await?;
        }
    }
    Ok(())
}
