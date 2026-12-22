use bauherr_core::intake::questions_body;
use bauherr_core::record::schema::{Criterion, Finding};
use bauherr_core::stages::{Question, Texts};
use bauherr_core::text::review::review_text;

/// The sentences a result needs from the intake and review text builders of the core.
#[derive(Debug, Clone, Copy, Default)]
pub struct CoreTexts;

impl Texts for CoreTexts {
    fn questions_body(&self, round: i64, questions: &[Question]) -> String {
        questions_body(round, questions)
    }

    fn review_text(&self, head_sha: &str, findings: &[Finding], criteria: &[Criterion]) -> String {
        review_text(head_sha, findings, criteria)
    }
}
