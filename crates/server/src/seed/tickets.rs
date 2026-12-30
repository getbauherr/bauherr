//! The Workspace of the ticket page: Briefs, results, questions, runs and adopted pull requests.

use bauherr_core::events::{Actor, AppEvent, Stage, StallReason, SuggestedChoice, Suggestion};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{
    Axis, Change, ChangeTag, Cost, CriterionStatus, DecidedBy, Decision, Door, Evidence,
    EvidenceKind, Finding, FindingStatus, Plan, ProposedRelation, RecordType, RelationKind,
    ResultSummary, VerifyKind,
};

use super::db::{Db, Item, Mirror, pull, titled};
use super::engine::{Rig, Work, criterion, decision, option, owned, risk};
use super::png;
use super::scenario::require_checks;
use crate::engine::AgentQuestion;
use crate::store::runs::{Finish, finish_run};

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
    fn db(&self) -> &Db {
        self.rig.db
    }

    async fn open(&mut self, title: String, patch: RecordPatch) -> anyhow::Result<i64> {
        let id = self.rig.to_brief(true).await?;
        self.rig.edit(id, Stage::Brief, patch).await?;
        self.titles.push((id, title));
        Ok(id)
    }

    async fn proof(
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
    async fn verified(&self, id: i64) -> anyhow::Result<()> {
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

    async fn built(&mut self, pr: u32) -> anyhow::Result<i64> {
        let id = self.rig.to_brief(false).await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        self.rig.patch(id, pr).await?;
        Ok(id)
    }

    async fn result(&mut self, title: String) -> anyhow::Result<i64> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.built(pr).await?;
        self.rig.work(id, Work::verify(pr, true)).await?;
        self.verified(id).await?;
        self.titles.push((id, title));
        Ok(id)
    }

    async fn ask(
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

    async fn asking(&mut self, title: String, text: &str) -> anyhow::Result<i64> {
        let id = self.rig.to_brief(false).await?;
        self.ask(id, text, &["Disk", "Object storage"], Role::Builder, None)
            .await?;
        self.titles.push((id, title));
        Ok(id)
    }

    async fn runs(&mut self) -> anyhow::Result<()> {
        let queued = self.rig.to_brief(false).await?;
        let failed = self.rig.to_brief(false).await?;
        let long = format!("{}x", "unbroken".repeat(25));
        let claimed = self.rig.claim(failed, Role::Builder, "runner-seed").await?;
        self.rig
            .step(&claimed, &long, chrono::Duration::zero())
            .await?;
        let stopped = Finish::Failed("The build agent stopped.");
        finish_run(&self.db().pool, claimed.run.id, stopped, chrono::Utc::now()).await?;
        let handoff = RecordPatch {
            handoff: Some(long),
            ..RecordPatch::default()
        };
        self.rig.edit(failed, Stage::Build, handoff).await?;
        let quiet = self.rig.to_brief(false).await?;
        self.rig.claim(quiet, Role::Builder, "runner-seed").await?;
        self.titles.extend([
            (queued, "Build waiting for an agent".to_owned()),
            (failed, "Build that failed".to_owned()),
            (quiet, "Build that has not reported".to_owned()),
        ]);
        Ok(())
    }

    async fn deploy_stalled(&mut self) -> anyhow::Result<()> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.rig.to_brief(false).await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        let deploy_checks = "UPDATE products SET deploy_checks = $2 WHERE id = $1";
        sqlx::query(deploy_checks)
            .bind(self.rig.product)
            .bind("deploy-staging")
            .execute(&self.db().pool)
            .await?;
        self.rig.patch(id, pr).await?;
        self.rig.work(id, Work::verify(pr, true)).await?;
        let stalled = AppEvent::ShipDeployStalled {
            reason: StallReason::Failed,
            checks: owned(&["deploy-staging"]),
        };
        self.rig.append(id, stalled, Actor::Factory).await?;
        self.rig.advance(id).await?;
        sqlx::query(deploy_checks)
            .bind(self.rig.product)
            .bind(None::<String>)
            .execute(&self.db().pool)
            .await?;
        self.titles
            .push((id, "Deploy that did not finish".to_owned()));
        Ok(())
    }

    async fn verify_rounds(&mut self) -> anyhow::Result<()> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.rig.to_brief(false).await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        for n in [501, pr] {
            self.rig.patch(id, n).await?;
            self.rig.work(id, Work::verify(n, false)).await?;
        }
        let sentence =
            "I kept the chunked export and did not add the retry the verifier asks for. ";
        let handoff = RecordPatch {
            handoff: Some(format!("{}END", sentence.repeat(15))),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Build, handoff).await?;
        let open = Finding {
            text: "A failed chunk is never retried, so a 200 MB export can stop halfway."
                .to_owned(),
            evidence: Evidence {
                kind: EvidenceKind::Test,
                pointer: "export.test.ts: retry".to_owned(),
            },
            status: FindingStatus::Open,
            ..findings().swap_remove(0)
        };
        let patch = RecordPatch {
            findings: Some(vec![open]),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Verify, patch).await?;
        self.titles.push((id, "Review rounds used up".to_owned()));
        Ok(())
    }

    async fn verify_question(&mut self) -> anyhow::Result<()> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.rig.to_brief(false).await?;
        self.rig.patch(id, pr).await?;
        self.rig.work(id, Work::review(pr)).await?;
        let suggestion = Suggestion {
            choice: SuggestedChoice::DropCriteria,
            criteria: Some(owned(&["c2", "c3"])),
        };
        let question = "Should the progress criteria stay?";
        self.ask(
            id,
            question,
            &["Keep them", "Not sure"],
            Role::Verifier,
            Some(suggestion),
        )
        .await?;
        self.titles
            .push((id, "Verify question with a suggested drop".to_owned()));
        Ok(())
    }

    async fn adopted(&mut self, pr: u32, passed: bool) -> anyhow::Result<i64> {
        let number = 3000 + i64::from(pr);
        let id = self
            .rig
            .create("acme/app", number, RecordType::Change, Some(i64::from(pr)))
            .await?
            .id;
        let (patch, head) = (format!("adopted:h{pr}"), format!("h{pr}"));
        let adopted = AppEvent::PullAdopted {
            pr: i64::from(pr),
            head_sha: head.clone(),
            patch_id: patch.clone(),
        };
        self.rig.append(id, adopted, Actor::Factory).await?;
        self.rig.advance(id).await?;
        self.rig
            .work(
                id,
                Work::Brief {
                    goal: "Fix it",
                    open: false,
                },
            )
            .await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        self.rig.checks(id).await?;
        self.rig
            .work(
                id,
                Work::Verify {
                    patch,
                    head,
                    passed,
                },
            )
            .await?;
        if passed {
            self.verified(id).await?;
        }
        Ok(id)
    }

    async fn relations_brief(&self, blocker: i64, parent: i64) -> anyhow::Result<RecordPatch> {
        let relation = |kind, ticket, reason: &str| ProposedRelation {
            kind,
            ticket,
            reason: reason.to_owned(),
        };
        Ok(RecordPatch {
            risk: Some(Some(risk(Door::OneWay, &["export"], "Restore a backup."))),
            relations: Some(vec![
                relation(
                    RelationKind::BlockedBy,
                    self.rig.number(blocker).await?,
                    "The export needs its storage first.",
                ),
                relation(
                    RelationKind::PartOf,
                    self.rig.number(parent).await?,
                    "It is one step of the export rework.",
                ),
            ]),
            ..brief(Vec::new())
        })
    }

    async fn reported_steps(&self, id: i64) -> anyhow::Result<()> {
        let claimed = self.rig.claim(id, Role::Builder, "runner-seed").await?;
        let steps = [
            (35, "Started from record version 3."),
            (
                26,
                "Plan step 1 of 4: column labels moved to the language files.",
            ),
            (4, "Local checks passed: lint, build, 212 tests."),
            (0, "Plan step 3 of 4: screenshots of both report pages."),
        ];
        for (minutes, step) in steps {
            self.rig
                .step(&claimed, step, chrono::Duration::minutes(minutes))
                .await?;
        }
        Ok(())
    }

    /// `text` of the first finding and an owner note mention Ticket `target`.
    async fn referencing(&self, result: i64, target: i64) -> anyhow::Result<()> {
        let mention = format!("#{}", self.rig.number(target).await?);
        let mut findings = self.rig.record(result).await?.record.findings;
        if let Some(first) = findings.first_mut() {
            first.text = format!("{} Same as {mention}.", first.text);
        }
        let patch = RecordPatch {
            findings: Some(findings),
            ..RecordPatch::default()
        };
        self.rig.edit(result, Stage::Verify, patch).await?;
        let note = AppEvent::OwnerNote {
            note: format!("Compare with {mention}."),
        };
        self.rig.append(result, note, Actor::Owner).await
    }

    async fn attachment(&self, id: i64, run: i64, picture: Picture<'_>) -> anyhow::Result<i64> {
        let Picture {
            caption,
            kind,
            n,
            bytes,
            screen,
        } = picture;
        let attachment = sqlx::query_scalar(
            "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type, byte_size,
               sha256, content, token_hash, lease_hash, expires_at, screen, width, proof_sha)
             VALUES ($1, $2, $3, 'brief', $4, $5, 'image/png', $6, $7, $8, $9, 'seed', now(), $10, $11, $12)
             RETURNING id",
        )
        .bind(self.rig.workspace)
        .bind(id)
        .bind(run)
        .bind(kind)
        .bind(caption)
        .bind(i32::try_from(bytes.len())?)
        .bind(format!("seed{n}"))
        .bind(bytes)
        .bind(format!("seed-{kind}-{id}-{n}"))
        .bind(screen)
        .bind(screen.map(|_| 1280))
        .bind(screen.map(|_| "seedhead"))
        .fetch_one(&self.db().pool)
        .await?;
        Ok(attachment)
    }

    async fn brief_run(&self, id: i64) -> anyhow::Result<i64> {
        let run = sqlx::query_scalar(
            "SELECT id FROM stage_runs WHERE record_id = $1 AND stage = 'brief' ORDER BY id DESC LIMIT 1",
        )
        .bind(id)
        .fetch_one(&self.db().pool)
        .await?;
        Ok(run)
    }

    async fn mockup(&mut self) -> anyhow::Result<()> {
        const CAPTIONS: [&str; 3] = [
            "Export page, new: progress bar",
            "Export page, new: finished state",
            "Export page, full length",
        ];
        let id = self.rig.begin().await?;
        self.rig.work(id, Work::Accept).await?;
        let visible = RecordPatch {
            visible: Some(true),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Brief, visible).await?;
        let goal = "Show the export progress";
        self.rig.work(id, Work::Brief { goal, open: false }).await?;
        let run = self.brief_run(id).await?;
        let (running, done, tall) = (png::screen(false)?, png::screen(true)?, png::tall()?);
        for (n, (caption, bytes)) in CAPTIONS.iter().zip([&running, &done, &tall]).enumerate() {
            let picture = Picture {
                caption,
                kind: "mockup",
                n,
                bytes,
                screen: None,
            };
            self.attachment(id, run, picture).await?;
        }
        for (n, screen) in CAPTIONS.iter().enumerate() {
            for (kind, label, bytes, offset) in [
                ("before", "Before", &running, 2),
                ("after", "After", &done, 3),
            ] {
                let caption = format!("{label}: {screen}");
                let picture = Picture {
                    caption: &caption,
                    kind,
                    n: n * 2 + offset,
                    bytes,
                    screen: Some(screen),
                };
                self.attachment(id, run, picture).await?;
            }
        }
        let shot = Picture {
            caption: "Export page, progress bar filling",
            kind: "screenshot",
            n: 20,
            bytes: &done,
            screen: None,
        };
        let attachment = self.attachment(id, run, shot).await?;
        sqlx::query(
            "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, attachment_id)
             VALUES ($1, $2, 'c1', 'screenshot', 'session', 'seedhead', $3)",
        )
        .bind(self.rig.workspace)
        .bind(id)
        .bind(attachment)
        .execute(&self.db().pool)
        .await?;
        let result = summary(
            &[(
                "The export page shows its progress and a finished state.",
                ChangeTag::Visible,
            )],
            &["Start an export.", "Watch the progress bar fill."],
            &[],
            Cost {
                usd: 1.0,
                runs: 2,
                minutes: 12,
            },
        );
        let patch = RecordPatch {
            result: Some(Some(result)),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Verify, patch).await?;
        let number = self.rig.number(id).await?;
        self.mirror
            .item(self.rig.db, number, titled("Brief with a mockup"))
            .await?;
        Ok(())
    }

    async fn grill(&mut self) -> anyhow::Result<()> {
        let titles = [
            "Brief refined with the factory",
            "Brief whose refinement fails",
            "Brief without a connected model",
            "Brief with a page to pin comments on",
            "Brief to discard unanswered",
        ];
        for title in titles {
            for n in 1..=POOL {
                let id = self.rig.to_brief(true).await?;
                self.rig.edit(id, Stage::Brief, grill_brief()).await?;
                if title == "Brief with a page to pin comments on" {
                    sqlx::query(
                        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
                           byte_size, content, token_hash, lease_hash, expires_at)
                         VALUES ($1, $2, $3, 'brief', 'mockup', 'Export page, progress while a large export runs',
                           'text/html', $4, $5, $6, 'seed', now())",
                    )
                    .bind(self.rig.workspace)
                    .bind(id)
                    .bind(self.brief_run(id).await?)
                    .bind(i32::try_from(MOCKUP_PAGE.len())?)
                    .bind(MOCKUP_PAGE.as_bytes())
                    .bind(format!("seed-html-{id}"))
                    .execute(&self.db().pool)
                    .await?;
                }
                let number = self.rig.number(id).await?;
                let title = format!("{title} {n}");
                self.mirror
                    .item(self.rig.db, number, titled(&title))
                    .await?;
            }
        }
        Ok(())
    }

    async fn item_titles(&self, from: usize) -> anyhow::Result<()> {
        for (id, title) in &self.titles[from..] {
            let number = self.rig.number(*id).await?;
            self.mirror.item(self.db(), number, titled(title)).await?;
        }
        Ok(())
    }

    async fn seed(&mut self) -> anyhow::Result<()> {
        let pooled = |title: &'static str| (1..=POOL).map(move |n| format!("{title} {n}"));
        let chat = vec![storage(true), naming()];
        let brief_title = self
            .open(
                "Brief with a decision for the tabs".to_owned(),
                brief(vec![storage(false)]),
            )
            .await?;
        let answers = self
            .open(
                "Large export needs earlier answers".to_owned(),
                brief(vec![storage(false)]),
            )
            .await?;
        for (title, decisions) in [
            ("Brief with a decision to approve", vec![storage(false)]),
            ("Brief to archive", vec![storage(false)]),
            ("Brief answered one question at a time", chat),
            ("Brief to answer in own words", vec![storage(false)]),
        ] {
            for title in pooled(title) {
                self.open(title, brief(decisions.clone())).await?;
            }
        }
        let readonly = self.result("Result to read".to_owned()).await?;
        self.result("Result for the live refresh".to_owned())
            .await?;
        for title in [
            "Result to send back",
            "Result to accept",
            "Result decided twice",
        ] {
            for title in pooled(title) {
                self.result(title).await?;
            }
        }
        for title in pooled("Question from the agent") {
            self.asking(title, QUESTION).await?;
        }
        let referral = format!(
            "{QUESTION} See #{} and #9999.",
            self.rig.number(brief_title).await?
        );
        self.asking("Question to read".to_owned(), &referral)
            .await?;
        let steps = self.rig.to_brief(false).await?;
        self.titles
            .push((steps, "Build with reported steps".to_owned()));
        let parked = self.rig.to_brief(false).await?;
        let claimed = self.rig.claim(parked, Role::Builder, "runner-seed").await?;
        self.rig
            .engine
            .park_on_need(claimed.run.id, claimed.token.expose(), "AWS Connection")
            .await?;
        self.runs().await?;
        self.deploy_stalled().await?;
        self.verify_rounds().await?;
        self.verify_question().await?;
        self.titles
            .push((parked, "Build parked on a missing Connection".to_owned()));
        for title in pooled("Brief to comment on") {
            self.open(title, brief(vec![storage(false)])).await?;
        }
        let related = self.relations_brief(brief_title, answers).await?;
        for title in pooled("Brief with proposed relations") {
            self.open(title, related.clone()).await?;
        }
        self.pull_requests(readonly, answers, steps).await?;
        let after = self.titles.len();
        self.intake().await?;
        for title in [
            "Question to send back to Brief",
            "Question to answer in own words",
            "Question to steer from the composer",
        ] {
            for title in pooled(title) {
                self.asking(title, QUESTION).await?;
            }
        }
        self.item_titles(after).await
    }

    async fn pull_requests(
        &mut self,
        readonly: i64,
        answers: i64,
        steps: i64,
    ) -> anyhow::Result<()> {
        let waiting = self.adopted(70, false).await?;
        let with_result = self.adopted(71, true).await?;
        self.titles.extend([
            (
                waiting,
                "Adopted pull request waiting on its author".to_owned(),
            ),
            (with_result, "Adopted pull request with a result".to_owned()),
        ]);
        self.referencing(readonly, answers).await?;
        self.reported_steps(steps).await?;
        let db = self.rig.db;
        for n in 11..=self.pr {
            let (head, title) = (format!("h{n}"), format!("Pull request {n}"));
            self.mirror
                .item(db, i64::from(n), pull(&head, &title))
                .await?;
        }
        self.item_titles(0).await?;
        for (id, number) in [(waiting, 70), (with_result, 71)] {
            let closes = [self.rig.number(id).await?];
            let (head, title) = (format!("h{number}"), format!("Pull request {number}"));
            let item = Item {
                author: "dev-sam",
                closes: &closes,
                ..pull(&head, &title)
            };
            self.mirror.item(db, number, item).await?;
        }
        let other = Item {
            author: "dev-lee",
            closes: &[3070],
            ..pull("h72", "Another take on the fix")
        };
        self.mirror.item(db, 72, other).await?;
        Ok(())
    }

    async fn intake(&mut self) -> anyhow::Result<()> {
        let id = self.rig.begin().await?;
        self.rig.asked(id, 1).await?;
        let number = self.rig.number(id).await?;
        let title = titled("Intake waiting for the reporter");
        let item = self.mirror.item(self.rig.db, number, title).await?;
        let question = bauherr_core::stages::Question {
            text: "Which report shows the wrong year?".to_owned(),
            suggested: "The yearly CO2 balance PDF".to_owned(),
        };
        let body = format!(
            "{}\n\n{}",
            bauherr_core::text::disclosure::DISCLOSURE,
            bauherr_core::intake::questions_body(1, &[question])
        );
        sqlx::query(
            "INSERT INTO mirror_comments (workspace_id, item_id, forge_id, author, body, forge_created_at)
             VALUES ($1, $2, 'c1', 'bauherr-bot', $3, now())",
        )
        .bind(self.rig.workspace)
        .bind(item)
        .bind(body)
        .execute(&self.db().pool)
        .await?;
        Ok(())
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
