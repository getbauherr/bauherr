use crate::record::schema::{Criterion, CriterionStatus, Finding, FindingStatus};

/// The review comment a failed verification posts: one line per open finding, then per unmet criterion.
pub fn review_text(head_sha: &str, findings: &[Finding], criteria: &[Criterion]) -> String {
    let short: String = head_sha.chars().take(7).collect();
    let open = findings
        .iter()
        .filter(|finding| finding.status == FindingStatus::Open)
        .map(|finding| {
            format!(
                "- {} ({}: {})",
                finding.text,
                finding.evidence.kind.as_str(),
                finding.evidence.pointer
            )
        });
    let unmet = criteria
        .iter()
        .filter(|criterion| {
            matches!(
                criterion.status,
                CriterionStatus::Open | CriterionStatus::Partial | CriterionStatus::Missing
            )
        })
        .map(|criterion| format!("- {} ({})", criterion.text, criterion.status.as_str()));
    std::iter::once(format!("Verification of {short} asks for changes:"))
        .chain(open)
        .chain(unmet)
        .collect::<Vec<_>>()
        .join("\n")
}
