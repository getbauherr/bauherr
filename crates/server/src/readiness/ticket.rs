use bauherr_core::decisions::{Person, may_decide};
use bauherr_core::readiness::{CheckId, Fix, ReadinessInvalid, Status};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::load::FactsFilter;
use super::tickets::{READINESS_KEY, open_ticket_of, opened_tickets, readiness_reference};
use super::view::find_finding;
use crate::forge_io::writer::{ForgeWriter, NewIssue, ProductTarget, WriteError};

/// Why a readiness action did not happen. Both refusals carry the sentence for the person.
#[derive(Debug, thiserror::Error)]
pub enum ReadinessError {
    #[error(transparent)]
    Invalid(#[from] ReadinessInvalid),
    #[error("{0}")]
    NotAllowed(String),
    #[error(transparent)]
    Write(WriteError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

fn wrapped(error: WriteError) -> ReadinessError {
    match error {
        WriteError::ProductObserving(message) => ReadinessError::Invalid(ReadinessInvalid(
            format!("{message} Switch the Product on in its settings, then try again."),
        )),
        WriteError::TargetNotFound(message)
        | WriteError::WrongItemKind(message)
        | WriteError::HeadMoved(message) => ReadinessError::Invalid(ReadinessInvalid(message)),
        other => ReadinessError::Write(other),
    }
}

/// Opens an issue that asks for the fix of a gap, and keeps its number on the Product. One press at a time
/// per Product: a second press while the ticket is open is refused. Returns the issue number.
///
/// The forge is called while the lock is held, so that two presses cannot open two issues.
///
/// # Errors
///
/// The person may not decide here, the gap is gone or has no ticket as its fix, a ticket is open, the Product
/// only observes, or the forge or the database failed.
pub async fn open_readiness_ticket(
    pool: &PgPool,
    writer: &ForgeWriter,
    person: &Person,
    workspace: i64,
    product: i64,
    check: CheckId,
    now: DateTime<Utc>,
) -> Result<i64, ReadinessError> {
    if !may_decide(person, workspace) {
        return Err(ReadinessError::NotAllowed(format!(
            "Person {} may not open a ticket here: ask a Bauherr of it.",
            person.id
        )));
    }
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('readiness'), $1::integer)")
        .bind(product)
        .execute(&mut *tx)
        .await?;
    let filter = FactsFilter {
        workspace,
        product,
        now,
    };
    let finding = find_finding(&mut *pool.acquire().await?, &filter, check).await?;
    let Some((finding, title, ask)) = finding.and_then(|found| match found.fix.clone() {
        Some(Fix::Ticket { title, ask, .. }) if found.status == Status::Gap => {
            Some((found, title, ask))
        }
        _ => None,
    }) else {
        return Err(ReadinessInvalid(
            "This gap is gone or cannot become a ticket: reload the page.".to_owned(),
        )
        .into());
    };
    let opened = opened_tickets(pool, product).await?;
    if let Some(open) = open_ticket_of(&opened, check) {
        return Err(ReadinessInvalid(format!(
            "Ticket #{} is open for this gap: wait for it.",
            open.number
        ))
        .into());
    }
    let previous = opened
        .iter()
        .find(|entry| entry.check == check.as_str())
        .map(|entry| entry.number);
    let issue = writer
        .open_issue(
            ProductTarget { workspace, product },
            &NewIssue {
                title,
                body: format!(
                    "{}. {}\n\n## The ask\n\n{ask}",
                    finding.title, finding.detail
                ),
                reference: readiness_reference(product, check, previous),
            },
        )
        .await
        .map_err(wrapped)?;
    sqlx::query(
        "INSERT INTO instance_state (key, value) VALUES ($1, jsonb_build_object($2::text, $3::integer)) \
         ON CONFLICT (key) DO UPDATE SET value = instance_state.value || EXCLUDED.value, updated_at = now()",
    )
    .bind(format!("{READINESS_KEY}{product}"))
    .bind(check.as_str())
    .bind(i32::try_from(issue.number).unwrap_or(i32::MAX))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(issue.number)
}

#[cfg(test)]
mod tests {
    use bauherr_forge::ForgeError;

    use super::*;

    #[test]
    fn a_refusal_of_the_writer_is_a_sentence_for_the_person_and_a_forge_failure_is_not() {
        let observing = WriteError::ProductObserving("Product p is observing.".to_owned());
        assert_eq!(
            wrapped(observing).to_string(),
            "Product p is observing. Switch the Product on in its settings, then try again."
        );
        let refusals = [
            WriteError::TargetNotFound("Product 7 has no repository.".to_owned()),
            WriteError::WrongItemKind("Item 3 is a pull request.".to_owned()),
            WriteError::HeadMoved("The pull request moved.".to_owned()),
        ];
        for refusal in refusals {
            let sentence = refusal.to_string();
            assert!(
                matches!(wrapped(refusal), ReadinessError::Invalid(ReadinessInvalid(text)) if text == sentence)
            );
        }
        let failure = WriteError::Forge(ForgeError::NotFound {
            message: "the repository".to_owned(),
        });
        assert!(matches!(wrapped(failure), ReadinessError::Write(_)));
    }
}
