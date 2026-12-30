//! The Workspace of the ticket page: Briefs, results, questions, runs and adopted pull requests.

use bauherr_core::events::{Stage, Suggestion};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{
    Axis, Change, ChangeTag, Cost, CriterionStatus, DecidedBy, Decision, Door, Evidence,
    EvidenceKind, Finding, FindingStatus, Plan, ResultSummary, VerifyKind,
};

use super::db::{Db, Mirror};
use super::engine::{Rig, Work, criterion, decision, option, owned, risk};
use super::scenario::require_checks;
use crate::engine::AgentQuestion;

mod drafts;
mod list;
mod states;

const POOL: u32 = 3;
const QUESTION: &str = "Which storage should the export use?";
const DISK_PREVIEW: &str = "Write the file to local disk first: simple, but the disk can fill up.";
const BUCKET_PREVIEW: &str = "Stream it to a bucket: it scales, needs a Connection.";
const MOCKUP_PAGE: &str = concat!(
    r#"<!doctype html><html><body style="margin:0;font:14px system-ui;background:#f8fafc;color:#0f172a">"#,
    r#"<div style="padding:22px 28px"><h1 style="font-size:18px;margin:0 0 4px">Export</h1>"#,
    r#"<p style="margin:0 0 16px;color:#64748b">Orders 2024, 212 MB</p>"#,
    r#"<div style="height:12px;background:#e2e8f0;border-radius:6px">"#,
    r#"<div style="width:62%;height:100%;background:#4f46e5">"#,
    r#"</div></div><p style="margin:8px 0 14px;color:#64748b">Exporting, about 3 minutes left</p>"#,
    "</div></body></html>",
);

fn storage(previews: bool) -> Decision {
    let preview = |text| previews.then_some(text);
    decision(
        "d1",
        "Stream the file to disk or to object storage?",
        vec![
            option("disk", "Disk", preview(DISK_PREVIEW)),
            option("object-storage", "Object storage", preview(BUCKET_PREVIEW)),
        ],
        "object-storage",
    )
}

fn settled() -> Decision {
    Decision {
        answer: Some("object-storage".to_owned()),
        by: Some(DecidedBy::Factory),
        at: Some("2026-11-19T10:00:00Z".to_owned()),
        ..storage(false)
    }
}

fn naming() -> Decision {
    decision(
        "d2",
        "Name the export file after the date or after the report?",
        vec![
            option(
                "date",
                "The date",
                Some("Sorts well in a folder, but says nothing about the content."),
            ),
            option(
                "report",
                "The report",
                Some("Tells the owner what is inside the file."),
            ),
        ],
        "report",
    )
}

fn brief(decisions: Vec<Decision>) -> RecordPatch {
    RecordPatch {
        goal: Some("Exports over 50 MB finish instead of timing out.".to_owned()),
        criteria: Some(vec![
            criterion(
                1,
                "A 200 MB export completes.",
                VerifyKind::Test,
                "Run the export test",
            ),
            criterion(
                2,
                "Progress is shown while it runs.",
                VerifyKind::Screenshot,
                "Screenshots of the page",
            ),
            criterion(
                3,
                "Existing small exports are unchanged.",
                VerifyKind::Test,
                "Run the old tests",
            ),
        ]),
        out_of_scope: Some(owned(&["New export formats."])),
        risk: Some(Some(risk(
            Door::TwoWay,
            &["export"],
            "Revert the pull request.",
        ))),
        decisions: Some(decisions),
        plan: Some(Plan {
            steps: owned(&["Stream the export.", "Show progress."]),
        }),
        ..RecordPatch::default()
    }
}

fn grill_brief() -> RecordPatch {
    let test = |n, text| criterion(n, text, VerifyKind::Test, "Run the export test");
    let place = Decision {
        part: Some("step1".to_owned()),
        why: Some(
            "Plan step 1 streams the file, and where it is written decides what happens when the disk is full."
                .to_owned(),
        ),
        ..decision(
            "d1",
            "Where should the export file live while it is built?",
            vec![
                option("disk", "Disk", Some(DISK_PREVIEW)),
                option("bucket", "Object storage", Some(BUCKET_PREVIEW)),
            ],
            "bucket",
        )
    };
    RecordPatch {
        criteria: Some(vec![
            test(
                1,
                "An export between 50 MB and 500 MB finishes and can be downloaded.",
            ),
            test(
                2,
                "The export page shows a progress bar while the export runs.",
            ),
            test(3, "Exports under 50 MB behave as before."),
        ]),
        decisions: Some(vec![place]),
        plan: Some(Plan {
            steps: owned(&[
                "Stream the export to a temporary file.",
                "Add a CSV writer.",
                "Show progress on the export page.",
            ]),
        }),
        ..brief(Vec::new())
    }
}

fn findings() -> Vec<Finding> {
    let finding = |id: &str, axis, text: &str, kind, pointer: &str, status| Finding {
        id: id.to_owned(),
        axis,
        text: text.to_owned(),
        evidence: Evidence {
            kind,
            pointer: pointer.to_owned(),
        },
        status,
        follow_up: None,
    };
    vec![
        finding(
            "f1",
            Axis::Spec,
            "Empty value skipped the rule.",
            EvidenceKind::Test,
            "year.test.ts: empty",
            FindingStatus::Fixed,
        ),
        finding(
            "f2",
            Axis::Standards,
            "Claimed duplicate rule.",
            EvidenceKind::Repro,
            "no reproduction",
            FindingStatus::Invalid,
        ),
    ]
}

fn summary(
    changes: &[(&str, ChangeTag)],
    walkthrough: &[&str],
    not_verified: &[&str],
    cost: Cost,
) -> ResultSummary {
    ResultSummary {
        changes: changes
            .iter()
            .map(|&(text, tag)| Change {
                text: text.to_owned(),
                tag,
            })
            .collect(),
        walkthrough: owned(walkthrough),
        not_verified: owned(not_verified),
        outline: None,
        cost,
    }
}

struct Tickets<'a> {
    rig: Rig<'a>,
    mirror: Mirror,
    titles: Vec<(i64, String)>,
    pr: u32,
}

impl Tickets<'_> {
    pub(super) fn db(&self) -> &Db {
        self.rig.db
    }

    pub(super) async fn open(&mut self, title: String, patch: RecordPatch) -> anyhow::Result<i64> {
        let id = self.rig.until_brief(true).await?;
        self.rig.edit(id, Stage::Brief, patch).await?;
        self.titles.push((id, title));
        Ok(id)
    }

    pub(super) async fn proof(
        &self,
        id: i64,
        criterion: &str,
        kind: &str,
        body: Option<&str>,
        url: Option<&str>,
    ) -> anyhow::Result<String> {
        let proof: i64 = sqlx::query_scalar(
            "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, body, url)
             VALUES ($1, $2, $3, $4, 'session', 'h', $5, $6) RETURNING id",
        )
        .bind(self.rig.workspace)
        .bind(id)
        .bind(criterion)
        .bind(kind)
        .bind(body)
        .bind(url)
        .fetch_one(&self.db().pool)
        .await?;
        Ok(proof.to_string())
    }

    /// Proofs for every criterion and the result summary.
    pub(super) async fn verified(&self, id: i64) -> anyhow::Result<()> {
        let proofs = [
            self.proof(id, "c1", "output", Some("export.test.ts: 1 passed"), None)
                .await?,
            self.proof(
                id,
                "c2",
                "screenshot",
                None,
                Some("https://example.com/shots/progress.png"),
            )
            .await?,
            self.proof(id, "c3", "output", Some("legacy.test.ts: 12 passed"), None)
                .await?,
        ];
        let mut criteria = self.rig.record(id).await?.record.criteria;
        for (criterion, proof) in criteria.iter_mut().zip(proofs) {
            criterion.status = CriterionStatus::Met;
            criterion.proof = vec![proof];
        }
        let result = summary(
            &[
                ("The export streams in chunks.", ChangeTag::Visible),
                ("The chunk size lives in one setting.", ChangeTag::Internal),
            ],
            &[
                "The request starts a streamed export.",
                "The page shows the progress.",
            ],
            &["Behaviour on imported legacy data."],
            Cost {
                usd: 1.8,
                runs: 3,
                minutes: 41,
            },
        );
        let patch = RecordPatch {
            criteria: Some(criteria),
            findings: Some(findings()),
            result: Some(Some(result)),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Verify, patch).await
    }

    pub(super) async fn built(&mut self, pr: u32) -> anyhow::Result<i64> {
        let id = self.rig.until_brief(false).await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        self.rig.patch(id, pr).await?;
        Ok(id)
    }

    pub(super) async fn result(&mut self, title: String) -> anyhow::Result<i64> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.built(pr).await?;
        self.rig.work(id, Work::verify(pr, true)).await?;
        self.verified(id).await?;
        self.titles.push((id, title));
        Ok(id)
    }

    pub(super) async fn ask(
        &self,
        id: i64,
        text: &str,
        options: &[&str],
        role: Role,
        suggestion: Option<Suggestion>,
    ) -> anyhow::Result<()> {
        let claimed = self.rig.claim(id, role, "runner-seed").await?;
        let question = AgentQuestion {
            text: text.to_owned(),
            options: owned(options),
            suggestion,
        };
        self.rig
            .engine
            .ask_owner(claimed.run.id, claimed.token.expose(), question)
            .await?;
        Ok(())
    }

    pub(super) async fn asking(&mut self, title: String, text: &str) -> anyhow::Result<i64> {
        let id = self.rig.until_brief(false).await?;
        self.ask(id, text, &["Disk", "Object storage"], Role::Builder, None)
            .await?;
        self.titles.push((id, title));
        Ok(id)
    }
}

struct Picture<'a> {
    caption: &'a str,
    kind: &'a str,
    n: usize,
    bytes: &'a [u8],
    screen: Option<&'a str>,
}

pub(super) async fn seed(db: &Db) -> anyhow::Result<()> {
    let workspace = db.workspace("Tickets", "tickets").await?;
    db.bauherr("run-member@example.com", workspace).await?;
    let product = db
        .product(workspace, "Tickets App", "tickets-app", "active")
        .await?;
    require_checks(db, product, true).await?;
    let mut tickets = Tickets {
        rig: Rig::new(db, workspace, product),
        mirror: db.mirror(workspace, product, "acme/app").await?,
        titles: Vec::new(),
        pr: 10,
    };
    tickets.seed().await?;
    tickets.mockup().await?;
    tickets.grill().await?;
    tickets
        .rig
        .connect_sessions(&[Role::Reviewer, Role::Verifier])
        .await?;
    require_checks(db, product, false).await
}
