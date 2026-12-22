//! Refining a Brief in a chat with the owner: the prompt, what the model may answer, how its patch is applied.

mod answer;
mod context;
mod output;
mod patch;
mod refs;
mod turn;
mod view;

pub use answer::{
    AnswerInput, PinInput, answer_from, assert_brief_open, open_decision, pin_from, retry_from,
};
pub use context::{
    MAX_DECISIONS, MAX_TURNS, RefineContext, SYSTEM, context_of, message_of, system_of,
};
pub use output::{NextQuestion, RefineOutput, RefineOutputInvalid, parse_refine};
pub use patch::{
    Applied, BriefPatch, CriteriaPatch, CriterionChange, ItemChange, ListPatch, NewCriterion,
    PatchRefused, apply_brief_patch, changes_of, refs_of,
};
pub use refs::{REF_PATTERN, display_ref, part_of, ref_label, step_ref};
pub use turn::{Settled, TurnPlan, failure_reason, plan_turn, settle};
pub use view::{
    Chip, FailedTurnView, PinView, RefineTurnView, RefinementView, TurnOwner, change_sentence,
    chip_labels, is_question, ref_chip_of, refinement_of,
};
