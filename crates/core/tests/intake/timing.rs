use bauherr_core::events::{AppEvent, Target, WriteKind};
use bauherr_core::fold::fold;
use bauherr_core::intake::{
    Due, REMINDER, ReporterTiming, StoredEvent, question_posted_at, reporter_due,
};
use bauherr_core::state::FoldOptions;
use chrono::{DateTime, TimeDelta, Utc};

use crate::support::at;

const ASKED: &str = "2026-11-01T10:00:00Z";
const TIMING: ReporterTiming = ReporterTiming {
    remind_days: 7,
    silent_days: 21,
};

fn after(days: i64, extra_ms: i64) -> DateTime<Utc> {
    at(ASKED) + TimeDelta::days(days) + TimeDelta::milliseconds(extra_ms)
}

fn asked() -> AppEvent {
    AppEvent::IntakeAsked { round: 1 }
}

fn state(events: &[AppEvent]) -> bauherr_core::state::State {
    fold(events, FoldOptions::default())
}

#[test]
fn is_quiet_before_the_reminder_day() {
    let waiting = state(&[asked()]);
    assert_eq!(
        reporter_due(&waiting, Some(at(ASKED)), after(7, -1), TIMING),
        None
    );
}

#[test]
fn reminds_at_seven_days_once_per_round() {
    let waiting = state(&[asked()]);
    let reminded = state(&[asked(), AppEvent::ReporterReminded {}]);
    assert_eq!(
        reporter_due(&waiting, Some(at(ASKED)), after(7, 0), TIMING),
        Some(Due::Remind)
    );
    assert_eq!(
        reporter_due(&reminded, Some(at(ASKED)), after(10, 0), TIMING),
        None
    );
}

#[test]
fn goes_silent_at_21_days_with_or_without_a_reminder() {
    let waiting = state(&[asked()]);
    let reminded = state(&[asked(), AppEvent::ReporterReminded {}]);
    assert_eq!(
        reporter_due(&waiting, Some(at(ASKED)), after(21, 0), TIMING),
        Some(Due::Silent)
    );
    assert_eq!(
        reporter_due(&reminded, Some(at(ASKED)), after(21, 0), TIMING),
        Some(Due::Silent)
    );
    assert_eq!(
        reporter_due(&waiting, Some(at(ASKED)), after(21, -1), TIMING),
        Some(Due::Remind)
    );
}

#[test]
fn reminds_again_in_the_next_question_round() {
    let next = state(&[
        asked(),
        AppEvent::ReporterReminded {},
        AppEvent::ReporterReplied {},
        AppEvent::IntakeAsked { round: 2 },
    ]);
    assert_eq!(
        reporter_due(&next, Some(at(ASKED)), after(8, 0), TIMING),
        Some(Due::Remind)
    );
}

#[test]
fn follows_the_product_settings() {
    let waiting = state(&[asked()]);
    let quick = ReporterTiming {
        remind_days: 2,
        silent_days: 4,
    };
    assert_eq!(
        reporter_due(&waiting, Some(at(ASKED)), after(3, 0), quick),
        Some(Due::Remind)
    );
    assert_eq!(
        reporter_due(&waiting, Some(at(ASKED)), after(4, 0), quick),
        Some(Due::Silent)
    );
    assert_eq!(ReporterTiming::default(), TIMING);
}

#[test]
fn does_nothing_when_the_ticket_does_not_wait_on_the_reporter() {
    let replied = state(&[asked(), AppEvent::ReporterReplied {}]);
    assert_eq!(
        reporter_due(&replied, Some(at(ASKED)), after(30, 0), TIMING),
        None
    );
    assert_eq!(reporter_due(&state(&[]), None, after(30, 0), TIMING), None);
    assert_eq!(
        reporter_due(&state(&[asked()]), None, after(30, 0), TIMING),
        None
    );
}

fn stored(id: i64, minutes: i64, event: AppEvent) -> StoredEvent {
    StoredEvent {
        id,
        created_at: at(ASKED) + TimeDelta::minutes(minutes),
        event,
    }
}

fn written(kind: WriteKind) -> AppEvent {
    AppEvent::ForgeWriteDone {
        kind,
        target: Target {
            repo: "acme/app".to_owned(),
            number: 7,
        },
    }
}

#[test]
fn finds_when_the_last_questions_reached_the_forge() {
    let events = [
        stored(1, 0, asked()),
        stored(2, 1, written(WriteKind::Question)),
        stored(3, 2, AppEvent::IntakeAsked { round: 2 }),
        stored(4, 3, written(WriteKind::Comment)),
        stored(5, 4, written(WriteKind::Question)),
        stored(6, 9, written(WriteKind::Question)),
    ];
    assert_eq!(
        question_posted_at(&events),
        Some(at(ASKED) + TimeDelta::minutes(4))
    );
    assert_eq!(question_posted_at(&events[..3]), None);
    assert_eq!(
        question_posted_at(&events[..2]),
        Some(at(ASKED) + TimeDelta::minutes(1))
    );
    assert_eq!(question_posted_at(&[]), None);
    assert_eq!(
        question_posted_at(&[stored(1, 0, written(WriteKind::Question))]),
        None
    );
}

#[test]
fn words_the_reminder() {
    insta::assert_snapshot!(REMINDER);
}
