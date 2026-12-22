use bauherr_core::insights::figures::{
    Axis, EventAt, FIGURE_KEYS, FigureKey, Figures, RunFact, TicketFacts, accepted_at,
    came_back_of, counts_in, figures_of, median, range_figures, ticket_of,
};
use bauherr_core::insights::outliers::{
    FarOffTicket, TicketMetric, far_off_figures, far_off_tickets, is_figure_far_off,
};
use bauherr_core::insights::range::{
    Range, RangeError, RangeInput, TagDate, previous_range, resolve_range,
};
use bauherr_core::insights::report::{earlier_ranges, range_report};
use chrono::{DateTime, Utc};

use crate::support::date;

fn at(day: u32) -> DateTime<Utc> {
    date(&format!("2026-03-{day:02}T00:00:00Z"))
}

fn event(kind: &'static str, day: u32) -> EventAt<'static> {
    EventAt { kind, at: at(day) }
}

#[test]
fn a_ticket_is_accepted_by_its_last_accepting_event_unless_sent_back_or_closed() {
    let cases: [(&[(&'static str, u32)], Option<u32>); 9] = [
        (&[("intake.accepted", 1)], None),
        (&[("result.accepted", 2)], Some(2)),
        (&[("ticket.done-elsewhere", 3)], Some(3)),
        (&[("result.accepted", 2), ("result.sent-back", 3)], None),
        (
            &[
                ("result.accepted", 2),
                ("result.sent-back", 3),
                ("result.accepted", 4),
            ],
            Some(4),
        ),
        (&[("result.accepted", 2), ("ticket.closed", 3)], None),
        (
            &[
                ("result.accepted", 2),
                ("ticket.closed", 3),
                ("ticket.restored", 4),
            ],
            Some(2),
        ),
        (&[("ticket.closed", 1), ("result.accepted", 2)], None),
        (
            &[
                ("result.accepted", 2),
                ("ticket.restored", 3),
                ("ticket.closed", 4),
            ],
            None,
        ),
    ];
    for (events, accepted) in cases {
        let events: Vec<EventAt<'_>> = events.iter().map(|(kind, day)| event(kind, *day)).collect();
        assert_eq!(accepted_at(&events), accepted.map(at), "{events:?}");
    }
}

#[test]
fn the_facts_of_a_ticket_count_events_runs_and_findings() {
    let events = [
        event("intake.accepted", 1),
        event("question.asked", 1),
        event("verify.changes", 2),
        event("verify.changes", 2),
        event("result.sent-back", 2),
        event("question.asked", 3),
        event("result.accepted", 3),
    ];
    let runs = [
        RunFact {
            status: "failed",
            cost_usd: Some(0.5),
        },
        RunFact {
            status: "done",
            cost_usd: Some(1.25),
        },
        RunFact {
            status: "failed",
            cost_usd: None,
        },
    ];
    let axes = [Axis::Spec, Axis::Security, Axis::Spec];
    let ticket = ticket_of(7, &events, &runs, &axes).unwrap();
    assert_eq!(
        (
            ticket.send_backs,
            ticket.verify_rounds,
            ticket.failed_runs,
            ticket.questions
        ),
        (1, 2, 2, 2)
    );
    assert_eq!(ticket.findings, [2, 0, 1]);
    assert!((ticket.cost_usd - 1.75).abs() < 1e-9);
    assert!((ticket.seconds - 2.0 * 86_400.0).abs() < 1e-9);
    assert_eq!(ticket.done_at, at(3));
    let no_intake = [event("brief.started", 1), event("result.accepted", 3)];
    assert!((ticket_of(1, &no_intake, &[], &[]).unwrap().seconds - 2.0 * 86_400.0).abs() < 1e-9);
    assert!(ticket_of(1, &[event("intake.accepted", 1)], &[], &[]).is_none());
    assert!(ticket_of(1, &[], &[], &[]).is_none());
}

#[test]
fn a_ticket_counts_in_a_half_open_range() {
    let ticket = ticket_of(1, &[event("result.accepted", 5)], &[], &[]).unwrap();
    assert!(counts_in(
        &ticket,
        Range {
            from: at(5),
            to: at(6)
        }
    ));
    assert!(!counts_in(
        &ticket,
        Range {
            from: at(4),
            to: at(5)
        }
    ));
}

fn ticket(
    id: i64,
    rounds: i64,
    back: i64,
    failed: i64,
    questions: i64,
    seconds: f64,
    cost: f64,
) -> TicketFacts {
    TicketFacts {
        record_id: id,
        done_at: at(1),
        send_backs: back,
        verify_rounds: rounds,
        failed_runs: failed,
        questions,
        seconds,
        cost_usd: cost,
        findings: [1, 0, 2],
    }
}

#[test]
fn figures_match_a_hand_count() {
    let tickets = [
        ticket(1, 1, 0, 0, 0, 100.0, 1.0),
        ticket(2, 3, 2, 1, 1, 400.0, 2.5),
        ticket(3, 0, 0, 0, 2, 200.0, 0.5),
        ticket(4, 1, 1, 3, 0, 300.0, 1.0),
    ];
    let figures = figures_of(&tickets);
    let want = [
        (FigureKey::TicketsAccepted, Some(4.0)),
        (FigureKey::FirstTryShare, Some(0.5)),
        (FigureKey::SendBacks, Some(3.0)),
        (FigureKey::VerifyRoundsPerTicket, Some(1.25)),
        (FigureKey::FailedRuns, Some(4.0)),
        (FigureKey::Questions, Some(3.0)),
        (FigureKey::SecondsToAccepted, Some(250.0)),
        (FigureKey::CostUsd, Some(5.0)),
        (FigureKey::FindingsSpec, Some(4.0)),
        (FigureKey::FindingsStandards, Some(0.0)),
        (FigureKey::FindingsSecurity, Some(8.0)),
        (FigureKey::CorrectionsCameBack, Some(2.0)),
    ];
    for (key, value) in want {
        assert_eq!(figures.get(key), value, "{key}");
    }
    assert_eq!(FIGURE_KEYS.len(), 12);
    assert_eq!(came_back_of(0), 0);
    assert_eq!(came_back_of(4), 3);
}

#[test]
fn an_empty_range_has_counts_but_no_means() {
    let figures = figures_of(&[]);
    assert_eq!(figures.get(FigureKey::TicketsAccepted), Some(0.0));
    assert_eq!(figures.get(FigureKey::FirstTryShare), None);
    assert_eq!(figures.get(FigureKey::VerifyRoundsPerTicket), None);
    assert_eq!(figures.get(FigureKey::SecondsToAccepted), None);
    assert_eq!(figures.get(FigureKey::CostUsd), Some(0.0));
}

#[test]
fn the_median_of_an_even_count_is_the_mean_of_the_middle_two() {
    assert_eq!(median(&[]), None);
    assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
}

#[test]
fn a_figure_has_no_previous_when_the_range_before_is_empty() {
    let now = [ticket(1, 1, 0, 0, 0, 10.0, 1.0)];
    let before = [ticket(2, 3, 0, 0, 0, 20.0, 1.0)];
    let with = range_figures(&now, &before);
    assert_eq!(with[3].value, Some(1.0));
    assert_eq!(with[3].previous, Some(3.0));
    assert!(
        range_figures(&now, &[])
            .iter()
            .all(|figure| figure.previous.is_none())
    );
}

fn usual() -> Vec<TicketFacts> {
    (1..=5)
        .map(|id| ticket(id, 1, 0, 0, 0, 3600.0, 1.0))
        .collect()
}

#[test]
fn the_one_ticket_with_six_verify_rounds_is_far_off() {
    let mut tickets = usual();
    tickets.push(ticket(6, 6, 0, 0, 0, 3600.0, 1.0));
    assert_eq!(
        far_off_tickets(&tickets),
        [FarOffTicket {
            record_id: 6,
            metric: TicketMetric::VerifyRounds,
            value: 6,
            limit: 2
        }]
    );
}

#[test]
fn a_sample_without_a_far_off_ticket_marks_nothing_and_marks_stay_the_same() {
    let mut tickets = usual();
    tickets.push(ticket(6, 2, 0, 0, 0, 3600.0, 1.0));
    assert!(far_off_tickets(&tickets).is_empty());
    let mut sample = usual();
    sample.push(ticket(6, 6, 0, 4, 0, 3600.0, 1.0));
    let marks = far_off_tickets(&sample);
    assert_eq!(marks, far_off_tickets(&sample));
    let metrics: Vec<TicketMetric> = marks.iter().map(|mark| mark.metric).collect();
    assert_eq!(
        metrics,
        [TicketMetric::VerifyRounds, TicketMetric::FailedRuns]
    );
}

#[test]
fn a_ticket_is_not_judged_against_fewer_than_three_others() {
    assert!(
        far_off_tickets(&[
            ticket(1, 1, 0, 0, 0, 1.0, 1.0),
            ticket(2, 9, 0, 0, 0, 1.0, 1.0)
        ])
        .is_empty()
    );
}

#[test]
fn a_figure_is_far_off_above_twice_the_median_of_the_earlier_ones() {
    assert!(is_figure_far_off(
        Some(5.0),
        &[Some(2.0), Some(3.0), Some(1.0)]
    ));
    assert!(!is_figure_far_off(
        Some(4.0),
        &[Some(2.0), Some(3.0), Some(1.0)]
    ));
    assert!(is_figure_far_off(
        Some(5.0),
        &[Some(2.0), None, Some(1.0), Some(3.0)]
    ));
    for earlier in [&[][..], &[None], &[Some(0.0), Some(0.0)]] {
        assert!(!is_figure_far_off(Some(5.0), earlier));
    }
    assert!(!is_figure_far_off(None, &[Some(1.0)]));
}

fn figures(failed_runs: f64, cost: f64) -> Figures {
    Figures([
        Some(5.0),
        Some(1.0),
        Some(0.0),
        Some(1.0),
        Some(failed_runs),
        Some(2.0),
        Some(3600.0),
        Some(cost),
        Some(0.0),
        Some(0.0),
        Some(0.0),
        Some(0.0),
    ])
}

#[test]
fn the_far_off_figures_are_named() {
    let earlier = [figures(1.0, 10.0), figures(1.0, 10.0), figures(1.0, 10.0)];
    assert_eq!(
        far_off_figures(&figures(5.0, 11.0), &earlier),
        [FigureKey::FailedRuns]
    );
    assert!(far_off_figures(&figures(1.0, 10.0), &earlier).is_empty());
}

#[test]
fn the_report_compares_with_three_earlier_ranges_that_have_tickets() {
    let range = Range {
        from: at(10),
        to: at(20),
    };
    let earlier = earlier_ranges(range);
    assert_eq!(earlier[0], previous_range(range));
    assert_eq!(earlier[1].to, earlier[0].from);
    assert_eq!(earlier[2].to, earlier[1].from);
    let mut current = usual();
    current[0].failed_runs = 11;
    let history = [
        usual()
            .into_iter()
            .map(|t| TicketFacts {
                failed_runs: 1,
                ..t
            })
            .collect::<Vec<_>>(),
        vec![],
        usual()
            .into_iter()
            .map(|t| TicketFacts {
                failed_runs: 1,
                ..t
            })
            .collect::<Vec<_>>(),
    ];
    let report = range_report(range, current, &history);
    assert_eq!(report.far_off_figures, [FigureKey::FailedRuns]);
    assert_eq!(report.figures[4].previous, Some(5.0));
}

#[test]
fn a_range_has_the_same_length_directly_before() {
    let range = Range {
        from: at(10),
        to: at(20),
    };
    assert_eq!(
        previous_range(range),
        Range {
            from: date("2026-02-28T00:00:00Z"),
            to: at(10)
        }
    );
}

#[test]
fn a_range_must_start_before_it_ends() {
    let now = at(28);
    assert_eq!(
        resolve_range(
            &RangeInput::Dates {
                from: at(5),
                to: at(5)
            },
            now,
            None
        ),
        Err(RangeError::Backwards)
    );
    assert_eq!(
        resolve_range(
            &RangeInput::Dates {
                from: at(5),
                to: at(9)
            },
            now,
            None
        ),
        Ok(Range {
            from: at(5),
            to: at(9)
        })
    );
    assert_eq!(
        resolve_range(&RangeInput::Since(at(25)), now, None),
        Ok(Range {
            from: at(25),
            to: now
        })
    );
    assert_eq!(
        resolve_range(&RangeInput::Since(now), now, None),
        Err(RangeError::Backwards)
    );
}

#[test]
fn a_tag_range_starts_at_the_date_of_its_release() {
    let now = at(28);
    let tags = [
        "v0.6.0".to_owned(),
        "v0.7.0-rc.2".to_owned(),
        "v0.7.0".to_owned(),
    ];
    let last = RangeInput::LastRelease;
    assert_eq!(last.tag(&tags), Ok(Some("v0.7.0".to_owned())));
    assert_eq!(
        RangeInput::Tag("v0.6.0".to_owned()).tag(&[]),
        Ok(Some("v0.6.0".to_owned()))
    );
    assert_eq!(RangeInput::Since(now).tag(&tags), Ok(None));
    assert_eq!(last.tag(&["nightly".to_owned()]), Err(RangeError::NoTag));
    let known = TagDate {
        tag: "v0.7.0".to_owned(),
        created_at: Some(at(1)),
    };
    assert_eq!(
        resolve_range(&last, now, Some(&known)),
        Ok(Range {
            from: at(1),
            to: now
        })
    );
    let unknown = TagDate {
        tag: "v9.9.9".to_owned(),
        created_at: None,
    };
    let error =
        resolve_range(&RangeInput::Tag("v9.9.9".to_owned()), now, Some(&unknown)).unwrap_err();
    assert_eq!(error.to_string(), "no release date for tag v9.9.9");
    assert_eq!(RangeError::NoTag.to_string(), "no version tag found");
    assert_eq!(
        RangeError::Backwards.to_string(),
        "a range must start before it ends"
    );
}

#[test]
fn comparing_a_name_that_is_no_version_names_it() {
    let error = bauherr_core::insights::range::compare_versions("v1.2.3", "nightly").unwrap_err();
    assert_eq!(error.to_string(), "not a version tag: nightly");
}
