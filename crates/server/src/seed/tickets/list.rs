//! The list of seeded Tickets, their pull requests and the intake ones.

use super::super::db::{Item, pull, titled};
use super::{POOL, QUESTION, Tickets, brief, naming, storage};
use bauherr_core::lifecycle::Role;

impl Tickets<'_> {
    pub(super) async fn item_titles(&self, from: usize) -> anyhow::Result<()> {
        for (id, title) in &self.titles[from..] {
            let number = self.rig.number(*id).await?;
            self.mirror.item(self.db(), number, titled(title)).await?;
        }
        Ok(())
    }

    pub(super) async fn seed(&mut self) -> anyhow::Result<()> {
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
        let steps = self.rig.until_brief(false).await?;
        self.titles
            .push((steps, "Build with reported steps".to_owned()));
        let parked = self.rig.until_brief(false).await?;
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

    pub(super) async fn pull_requests(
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

    pub(super) async fn intake(&mut self) -> anyhow::Result<()> {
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
