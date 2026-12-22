//! How the refusals of the stores reach HTTP from a view endpoint.

use bauherr_core::record::guard::RecordError;

use crate::error::ApiError;
use crate::store::StoreError;
use crate::store::memory::MemoryError;
use crate::store::runs::RunError;

/// The one mapping of a store error to an answer: a missing or foreign thing is `NotFound` (no body), a
/// stale write is `Stale`, a refused input (a memory refusal included: its sentence is the answer) is `Invalid`; a corrupt row, the database and a missing random
/// source are `Internal`.
pub fn store_error(error: StoreError) -> ApiError {
    match error {
        StoreError::Record(refusal) => match refusal {
            RecordError::RecordNotFound(_) => ApiError::NotFound,
            RecordError::VersionConflict(sentence) => ApiError::Stale(sentence),
            RecordError::CorruptRecord(_) => ApiError::Internal(Box::new(refusal)),
            RecordError::FieldNotWritable(sentence)
            | RecordError::InvalidPatch(sentence)
            | RecordError::StatusChangeNotAllowed(sentence)
            | RecordError::ProofRequired(sentence)
            | RecordError::CriteriaEditNotAllowed(sentence) => ApiError::Invalid(sentence),
        },
        StoreError::Event(refusal) => ApiError::Invalid(refusal.to_string()),
        StoreError::Run(refusal) => match refusal {
            RunError::RunNotFound(_) => ApiError::NotFound,
            RunError::RunNotClaimed(sentence)
            | RunError::WrongLeaseToken(sentence)
            | RunError::RunConflict(sentence) => ApiError::Stale(sentence),
        },
        StoreError::Memory(refusal) => match refusal {
            MemoryError::MemoryNotFound(_) => ApiError::NotFound,
            MemoryError::NotAllowedToChangeMemory(sentence)
            | MemoryError::MemoryInvalid(sentence) => ApiError::Invalid(sentence),
        },
        StoreError::NoRandom => ApiError::Internal(Box::new(StoreError::NoRandom)),
        StoreError::Db(error) => ApiError::from(error),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::*;

    #[test]
    fn every_variant_answers_with_its_status() {
        let record = |refusal: RecordError| StoreError::Record(refusal);
        let cases = [
            (record(RecordError::RecordNotFound("x".into())), 404),
            (record(RecordError::VersionConflict("x".into())), 409),
            (record(RecordError::CorruptRecord("x".into())), 500),
            (record(RecordError::InvalidPatch("x".into())), 400),
            (record(RecordError::ProofRequired("x".into())), 400),
            (StoreError::Run(RunError::RunNotFound("x".into())), 404),
            (StoreError::Run(RunError::RunConflict("x".into())), 409),
            (StoreError::Run(RunError::WrongLeaseToken("x".into())), 409),
            (
                StoreError::Memory(MemoryError::MemoryNotFound("x".into())),
                404,
            ),
            (
                StoreError::Memory(MemoryError::NotAllowedToChangeMemory("x".into())),
                400,
            ),
            (
                StoreError::Memory(MemoryError::MemoryInvalid("x".into())),
                400,
            ),
            (StoreError::NoRandom, 500),
            (StoreError::Db(sqlx::Error::PoolTimedOut), 500),
        ];
        for (error, status) in cases {
            let label = format!("{error:?}");
            assert_eq!(
                store_error(error).status(),
                StatusCode::from_u16(status).unwrap(),
                "{label}"
            );
        }
    }

    #[test]
    fn a_refusal_keeps_its_sentence() {
        let error = store_error(StoreError::Record(RecordError::VersionConflict(
            "Record 1 changed: reload.".into(),
        )));
        assert_eq!(error.to_string(), "Record 1 changed: reload.");
    }
}
