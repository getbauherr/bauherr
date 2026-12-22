//! What a role may see of the record.

use crate::lifecycle::Role;
use crate::record::schema::TicketRecord;

/// The record as a role gets it: verifiers and reviewers do not see the builder's handoff.
pub fn record_for(role: Role, record: &TicketRecord) -> TicketRecord {
    match role {
        Role::Verifier | Role::Reviewer => TicketRecord {
            handoff: String::new(),
            ..record.clone()
        },
        Role::Builder => record.clone(),
    }
}
