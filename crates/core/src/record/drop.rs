//! Dropping criteria on the owner's word.

use super::guard::{PatchBy, RecordPatch};
use super::schema::{DroppedCriterion, RecordField, TicketRecord};
use crate::events::Stage;

pub const DROP_WRITES: [RecordField; 2] = [RecordField::Criteria, RecordField::Dropped];

/// The owner patches like a brief run, which is the stage that may edit criteria.
pub fn dropped_by() -> PatchBy {
    PatchBy {
        stage: Stage::Brief,
        run_id: "owner".to_owned(),
    }
}

/// The patch that moves the criteria `ids` to the dropped list with the owner's note.
pub fn drop_criteria(record: &TicketRecord, ids: &[String], note: &str) -> RecordPatch {
    let (gone, kept): (Vec<_>, Vec<_>) = record
        .criteria
        .iter()
        .cloned()
        .partition(|criterion| ids.contains(&criterion.id));
    let dropped = gone.into_iter().map(|gone| DroppedCriterion {
        id: gone.id,
        text: gone.text,
        note: note.to_owned(),
    });
    RecordPatch {
        criteria: Some(kept),
        dropped: Some(record.dropped.iter().cloned().chain(dropped).collect()),
        ..RecordPatch::default()
    }
}
