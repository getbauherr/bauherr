use bauherr_core::record::schema::RelationKind;
use bauherr_core::relations::edge_of;
use bauherr_core::text::disclosure::disclosed;
use bauherr_forge::{DeployStart, Issue, NewRelease, Release};

use super::store::find_issue_by_reference;
use super::{ForgeWriter, Place, ProductTarget, Result, WriteError};
use crate::relations::store::items_by_number;

/// An issue the factory files. `reference` names what it is filed for: a second write with the same
/// reference finds the first issue instead of opening another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewIssue {
    pub title: String,
    pub body: String,
    pub reference: String,
}

/// A relation of one issue of a series to another, named by its place in the series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeriesRelation {
    pub kind: RelationKind,
    pub with: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesIssue {
    pub issue: NewIssue,
    pub relations: Vec<SeriesRelation>,
}

impl ForgeWriter {
    /// Files an issue in the Product's repository, or returns the one already filed for the reference.
    pub async fn open_issue(&self, target: ProductTarget, input: &NewIssue) -> Result<Issue> {
        let (row, forge) = self.open_product(target).await?;
        let reference = format!("Reference: {}", input.reference);
        let earlier = find_issue_by_reference(&self.pool, row.source, &reference).await?;
        let answer = if let Some(number) = earlier {
            forge.get_issue(&row.repo, number).await
        } else {
            let new = bauherr_forge::NewIssue {
                title: input.title.clone(),
                body: disclosed(&format!("{}\n\n{reference}", input.body)),
                labels: Vec::new(),
            };
            forge.create_issue(&row.repo, new).await
        };
        let issue = self
            .noted(row.connection, answer.map_err(WriteError::from))
            .await?;
        let place = Place {
            workspace: target.workspace,
            product: target.product,
            source: row.source,
            repo: row.repo,
        };
        self.mirror
            .upsert_issue(&place, &issue, self.clock.now())
            .await?;
        Ok(issue)
    }

    /// Comments on an issue of the Product's repository that has no record.
    pub async fn comment_on_issue(
        &self,
        target: ProductTarget,
        number: i64,
        body: &str,
    ) -> Result<()> {
        let (row, forge) = self.open_product(target).await?;
        let answer = forge
            .comment_on_issue(&row.repo, number, &disclosed(body))
            .await;
        self.noted(row.connection, answer.map_err(WriteError::from))
            .await?;
        Ok(())
    }

    /// Files the issues in order, then relates them to each other on the forge and in the store.
    pub async fn open_issues(
        &self,
        target: ProductTarget,
        inputs: &[SeriesIssue],
    ) -> Result<Vec<Issue>> {
        let mut issues = Vec::with_capacity(inputs.len());
        for input in inputs {
            issues.push(self.open_issue(target, &input.issue).await?);
        }
        let (row, forge) = self.open_product(target).await?;
        let numbers: Vec<i64> = issues.iter().map(|issue| issue.number).collect();
        let ids = items_by_number(&self.pool, target.workspace, &row.repo, &numbers).await?;
        let item_at = |index: usize| numbers.get(index).and_then(|number| ids.get(number));
        for (index, input) in inputs.iter().enumerate() {
            for relation in &input.relations {
                let (Some(own), Some(other)) = (item_at(index), item_at(relation.with)) else {
                    return Err(WriteError::TargetNotFound(format!(
                        "Series tickets {index} and {} must both be mirrored.",
                        relation.with
                    )));
                };
                let edge = edge_of(relation.kind, *own, *other);
                self.link_series(&row, forge.as_ref(), edge).await?;
            }
        }
        Ok(issues)
    }

    /// Creates the tag and a draft release in the Product's repository.
    pub async fn draft_release(&self, target: ProductTarget, input: NewRelease) -> Result<Release> {
        let (row, forge) = self.open_product(target).await?;
        let answer = forge.draft_release(&row.repo, input).await;
        self.noted(row.connection, answer.map_err(WriteError::from))
            .await
    }

    /// `id` is the id of the drafted release.
    pub async fn publish_release(
        &self,
        target: ProductTarget,
        id: &str,
        body: &str,
    ) -> Result<Release> {
        let (row, forge) = self.open_product(target).await?;
        let answer = forge.publish_release(&row.repo, id, body).await;
        self.noted(row.connection, answer.map_err(WriteError::from))
            .await
    }

    pub async fn start_deploy(&self, target: ProductTarget, input: DeployStart) -> Result<()> {
        let (row, forge) = self.open_product(target).await?;
        let answer = forge.start_deploy(&row.repo, input).await;
        self.noted(row.connection, answer.map_err(WriteError::from))
            .await
    }
}
