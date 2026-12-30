//! Pictures, the Brief with a mockup and the grilled Brief.

use super::super::db::titled;
use super::super::engine::Work;
use super::super::png;
use super::{MOCKUP_PAGE, POOL, Tickets, grill_brief};
use super::{Picture, summary};
use bauherr_core::events::{Actor, AppEvent, Stage};
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{ChangeTag, Cost};

impl Tickets<'_> {
    /// `text` of the first finding and an owner note mention Ticket `target`.
    pub(super) async fn referencing(&self, result: i64, target: i64) -> anyhow::Result<()> {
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

    pub(super) async fn attachment(
        &self,
        id: i64,
        run: i64,
        picture: Picture<'_>,
    ) -> anyhow::Result<i64> {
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

    pub(super) async fn brief_run(&self, id: i64) -> anyhow::Result<i64> {
        let run = sqlx::query_scalar(
            "SELECT id FROM stage_runs WHERE record_id = $1 AND stage = 'brief' ORDER BY id DESC LIMIT 1",
        )
        .bind(id)
        .fetch_one(&self.db().pool)
        .await?;
        Ok(run)
    }

    pub(super) async fn mockup(&mut self) -> anyhow::Result<()> {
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

    pub(super) async fn grill(&mut self) -> anyhow::Result<()> {
        let titles = [
            "Brief refined with the factory",
            "Brief whose refinement fails",
            "Brief without a connected model",
            "Brief with a page to pin comments on",
            "Brief to discard unanswered",
        ];
        for title in titles {
            for n in 1..=POOL {
                let id = self.rig.until_brief(true).await?;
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
}
