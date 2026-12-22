use std::collections::HashMap;
use std::str::FromStr;

use chrono::{DateTime, TimeDelta, Utc};
use croner::Cron;
use sqlx::PgExecutor;

/// A task the worker starts by the clock. `cron` has six fields: second, minute, hour, day, month, weekday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub name: &'static str,
    pub cron: &'static str,
}

pub const SCHEDULES: [Schedule; 12] = [
    Schedule::new("reclaim-jobs", "0 * * * * *"),
    Schedule::new("resync-knowledge", "0 * * * * *"),
    Schedule::new("watch-gateway", "0 * * * * *"),
    Schedule::new("refresh-prices", "0 7 * * * *"),
    Schedule::new("purge-workspaces", "0 0 4 * * *"),
    Schedule::new("expire-runs", "0 * * * * *"),
    Schedule::new("sync-mirror", "0 * * * * *"),
    Schedule::new("intake-sweep", "0 * * * * *"),
    Schedule::new("check-readiness", "0 0 8 * * *"),
    Schedule::new("advance-releases", "0 * * * * *"),
    Schedule::new("measure-cost", "0 */5 * * * *"),
    Schedule::new("prune-request-logs", "0 0 3 * * *"),
];

impl Schedule {
    const fn new(name: &'static str, cron: &'static str) -> Self {
        Self { name, cron }
    }

    /// How long after its last sign of life the schedule counts as stale: 26 hours for a daily one, 150 minutes
    /// for an hourly one, three periods for every N minutes, never less than 5 minutes.
    pub fn stale_after(&self) -> TimeDelta {
        let mut fields = self.cron.split_whitespace().skip(1);
        let minute = fields.next().unwrap_or("*");
        let hour = fields.next().unwrap_or("*");
        let number = |field: &str| field.parse::<i64>().ok();
        let floor = TimeDelta::minutes(5);
        if number(hour).is_some() {
            TimeDelta::hours(26)
        } else if number(minute).is_some() {
            TimeDelta::minutes(150)
        } else if let Some(step) = minute.strip_prefix("*/").and_then(number) {
            floor.max(TimeDelta::minutes(step * 3))
        } else {
            floor
        }
    }

    /// Whether the schedule has a start time after `since` that is not after `now`.
    pub fn is_due(&self, since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        Cron::from_str(self.cron)
            .ok()
            .and_then(|cron| cron.find_next_occurrence(&since, false).ok())
            .is_some_and(|next| next <= now)
    }
}

/// When each schedule last started.
pub async fn last_starts(
    db: impl PgExecutor<'_>,
) -> Result<HashMap<String, DateTime<Utc>>, sqlx::Error> {
    let rows: Vec<(String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT name, last_started_at FROM schedules WHERE last_started_at IS NOT NULL",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Marks the start of a run of schedule `name`. The first start ever is kept: until a run completes it is
/// the schedule's last sign of life, so a schedule that never completes turns stale.
pub async fn start_schedule(
    db: impl PgExecutor<'_>,
    name: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO schedules (name, last_started_at, first_started_at) VALUES ($1, $2, $2)
         ON CONFLICT (name) DO UPDATE SET last_started_at = excluded.last_started_at",
    )
    .bind(name)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Marks the end of a run. Only a run without `error` counts as the schedule's last completion.
pub async fn finish_schedule(
    db: impl PgExecutor<'_>,
    name: &str,
    now: DateTime<Utc>,
    error: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE schedules
         SET last_finished_at = CASE WHEN $3::text IS NULL THEN $2 ELSE last_finished_at END, last_error = $3
         WHERE name = $1",
    )
    .bind(name)
    .bind(now)
    .bind(error)
    .execute(db)
    .await?;
    Ok(())
}

/// Names of the schedules whose last completion (or, before the first one, first start) is too long ago.
/// A schedule that never started is not stale: a fresh install is healthy before the worker's first tick.
pub async fn stale_schedules(
    db: impl PgExecutor<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<&'static str>, sqlx::Error> {
    let seen: Vec<(String, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT name, coalesce(last_finished_at, first_started_at) FROM schedules")
            .fetch_all(db)
            .await?;
    Ok(SCHEDULES
        .iter()
        .filter(|schedule| {
            seen.iter().any(|(name, since)| {
                name == schedule.name && since.is_some_and(|at| now - at > schedule.stale_after())
            })
        })
        .map(|schedule| schedule.name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowed_gap_follows_the_schedule() {
        let gap = |cron| Schedule::new("x", cron).stale_after();
        assert_eq!(gap("0 * * * * *"), TimeDelta::minutes(5));
        assert_eq!(gap("0 */5 * * * *"), TimeDelta::minutes(15));
        assert_eq!(gap("0 */1 * * * *"), TimeDelta::minutes(5));
        assert_eq!(gap("0 0 * * * *"), TimeDelta::minutes(150));
        assert_eq!(gap("0 30 3 * * *"), TimeDelta::hours(26));
    }

    #[test]
    fn a_schedule_is_due_once_its_next_start_time_has_come() {
        let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().to_utc();
        let cases = [
            (
                "0 * * * * *",
                "2026-11-19T10:00:00Z",
                "2026-11-19T10:00:59Z",
                false,
            ),
            (
                "0 * * * * *",
                "2026-11-19T10:00:00Z",
                "2026-11-19T10:01:00Z",
                true,
            ),
            (
                "0 * * * * *",
                "2026-11-19T10:00:03Z",
                "2026-11-19T10:01:02Z",
                true,
            ),
            (
                "0 7 * * * *",
                "2026-11-19T10:00:00Z",
                "2026-11-19T10:06:59Z",
                false,
            ),
            (
                "0 7 * * * *",
                "2026-11-19T10:00:00Z",
                "2026-11-19T10:07:00Z",
                true,
            ),
            (
                "0 */5 * * * *",
                "2026-11-19T10:05:00Z",
                "2026-11-19T10:09:59Z",
                false,
            ),
            (
                "0 */5 * * * *",
                "2026-11-19T10:05:00Z",
                "2026-11-19T10:10:00Z",
                true,
            ),
            (
                "0 0 4 * * *",
                "2026-11-19T10:00:00Z",
                "2026-11-20T03:59:59Z",
                false,
            ),
            (
                "0 0 4 * * *",
                "2026-11-19T10:00:00Z",
                "2026-11-20T04:00:00Z",
                true,
            ),
            (
                "0 0 4 * * *",
                "2026-11-17T04:00:00Z",
                "2026-11-19T10:00:00Z",
                true,
            ),
            (
                "not a cron",
                "2026-11-19T10:00:00Z",
                "2027-11-19T10:00:00Z",
                false,
            ),
        ];
        for (cron, since, now, due) in cases {
            let schedule = Schedule::new("x", cron);
            assert_eq!(
                schedule.is_due(at(since), at(now)),
                due,
                "{cron} {since} {now}"
            );
        }
    }

    #[test]
    fn every_schedule_has_a_cron_that_parses() {
        for schedule in SCHEDULES {
            assert!(Cron::from_str(schedule.cron).is_ok(), "{}", schedule.name);
        }
    }

    #[test]
    fn schedule_names_are_unique() {
        let mut names: Vec<_> = SCHEDULES.iter().map(|schedule| schedule.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SCHEDULES.len());
    }
}
