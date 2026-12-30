//! What happens next to a Ticket: the first rule that applies to its record and state decides.

pub mod auto_accept;
pub mod deploy;
pub mod gate;
pub mod pairs;

use crate::decisions::verify_rounds_options;
use crate::events::{AppEvent, ApprovedBy, EventType, Stage};
use crate::limits::read::words;
use crate::limits::utf16_prefix;
use crate::record::schema::{DecidedBy, Door, RecordType, TicketRecord};
use crate::state::{BriefState, Checks, FoldOptions, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub verify_rounds: i64,
    pub reporter_rounds: i64,
    pub failed_runs: i64,
}

pub const CAPS: Caps = Caps {
    verify_rounds: 3,
    reporter_rounds: 2,
    failed_runs: 2,
};

/// The product settings a Ticket lives under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub caps: Caps,
    pub risk_areas: Vec<String>,
    pub deploy_checks: bool,
    pub deploy_names: Vec<String>,
    pub deploy_wait_minutes: i64,
    pub required_checks: bool,
    pub required_check_names: Vec<String>,
    pub auto_close: bool,
}

pub fn fold_options(config: &Config) -> FoldOptions {
    FoldOptions {
        required_checks: config.required_checks,
        deploy_checks: config.deploy_checks,
    }
}

words! {
    pub enum Role {
        Builder = "builder",
        Reviewer = "reviewer",
        Verifier = "verifier",
    }
}

words! {
    pub enum WaitOn {
        Reporter = "reporter",
        Run = "run",
        Checks = "checks",
        Deploy = "deploy",
        Owner = "owner",
        Author = "author",
        Nobody = "nobody",
    }
}

words! {
    pub enum BlockerState {
        Open = "open",
        Discarded = "discarded",
        Closed = "closed",
    }
}

/// A Ticket this one is blocked by, and how it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blocker {
    pub number: i64,
    pub state: BlockerState,
}

words! {
    pub enum BriefReason {
        OpenDecision = "open-decision",
        OneWayDoor = "one-way-door",
        RiskArea = "risk-area",
        VisibleChange = "visible-change",
        Backlog = "backlog",
        ExternalRequest = "external-request",
        SentBack = "sent-back",
        Readiness = "readiness",
    }
}

words! {
    pub enum CardKind {
        Brief = "brief",
        Result = "result",
        Question = "question",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Run {
        stage: Stage,
        role: Role,
    },
    Card {
        card: CardKind,
        reason: String,
        options: Vec<String>,
        text: Option<String>,
    },
    Emit {
        event: Box<AppEvent>,
    },
    Merge,
    Wait {
        on: WaitOn,
    },
    Done,
}

type Rule = fn(&TicketRecord, &State, &Config, &[Blocker]) -> Option<Step>;

type Gate = fn(&TicketRecord, &[String]) -> bool;

const GATES: [(BriefReason, Gate); 7] = [
    (BriefReason::OpenDecision, |r, _| {
        r.decisions
            .iter()
            .any(|d| d.answer.is_none() || d.by == Some(DecidedBy::Owner))
    }),
    (BriefReason::OneWayDoor, |r, _| {
        r.risk
            .as_ref()
            .is_some_and(|risk| risk.door == Door::OneWay)
    }),
    (BriefReason::RiskArea, |r, areas| {
        r.risk
            .as_ref()
            .is_some_and(|risk| risk.areas.iter().any(|a| areas.contains(a)))
    }),
    (BriefReason::VisibleChange, |r, _| r.visible),
    (BriefReason::Backlog, |r, _| {
        r.source.backlog && r.source.adopted.is_none()
    }),
    (BriefReason::ExternalRequest, |r, _| {
        r.source.external && r.kind == RecordType::Change
    }),
    (BriefReason::Readiness, |r, _| r.source.readiness.is_some()),
];

/// Why the owner must see this Brief, or `None` when the rule may approve it.
pub fn brief_gate(record: &TicketRecord, risk_areas: &[String]) -> Option<BriefReason> {
    GATES
        .iter()
        .find(|(_, applies)| applies(record, risk_areas))
        .map(|(reason, _)| *reason)
}

pub fn can_go_back(state: &State) -> bool {
    matches!(state.stage, Stage::Build | Stage::Verify) && !state.merged && state.closed.is_none()
}

pub fn can_archive(state: &State) -> bool {
    state.closed.is_none()
        && !state.merged
        && matches!(
            state.stage,
            Stage::Intake | Stage::Brief | Stage::Build | Stage::Verify
        )
}

fn question(reason: &str, options: &[&str], text: Option<String>) -> Step {
    let options = options.iter().map(|option| (*option).to_owned()).collect();
    Step::Card {
        card: CardKind::Question,
        reason: reason.to_owned(),
        options,
        text,
    }
}

fn verify_rounds(state: &State) -> Step {
    let options = verify_rounds_options(state.extra_rounds > 0);
    Step::Card {
        card: CardKind::Question,
        reason: "verify-rounds".to_owned(),
        options,
        text: None,
    }
}

fn result_card() -> Step {
    Step::Card {
        card: CardKind::Result,
        reason: "result".to_owned(),
        options: Vec::new(),
        text: None,
    }
}

fn closed(_: &TicketRecord, state: &State, _: &Config, _: &[Blocker]) -> Option<Step> {
    (state.closed.is_some() || state.stage == Stage::Done).then_some(Step::Done)
}

fn card_open(_: &TicketRecord, state: &State, _: &Config, _: &[Blocker]) -> Option<Step> {
    state
        .card
        .is_some()
        .then_some(Step::Wait { on: WaitOn::Owner })
}

fn run_live(_: &TicketRecord, state: &State, _: &Config, _: &[Blocker]) -> Option<Step> {
    state
        .run
        .is_some()
        .then_some(Step::Wait { on: WaitOn::Run })
}

/// Why the build waits for other Tickets, in the words the owner reads.
pub fn blocked_reason(blockers: &[Blocker]) -> Option<String> {
    let words = |blocker: &Blocker| match blocker.state {
        BlockerState::Open => format!("Waiting for #{}", blocker.number),
        BlockerState::Discarded => format!("#{} was discarded", blocker.number),
        BlockerState::Closed => format!("#{} was closed without a merge", blocker.number),
    };
    (!blockers.is_empty()).then(|| blockers.iter().map(words).collect::<Vec<_>>().join("; "))
}

fn blocked(_: &TicketRecord, state: &State, _: &Config, blockers: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Build {
        return None;
    }
    let reason = blocked_reason(blockers);
    if reason == state.blocked_reason {
        return reason.map(|_| Step::Wait { on: WaitOn::Nobody });
    }
    Some(Step::Emit {
        event: Box::new(AppEvent::TicketBlocked { reason }),
    })
}

fn brief_failed(_: &TicketRecord, state: &State, _: &Config, _: &[Blocker]) -> Option<Step> {
    let failure = state
        .failure
        .as_ref()
        .filter(|_| state.stage == Stage::Brief && state.rewriting)?;
    let text = format!("Brief rewrite failed: {failure}");
    Some(question(
        "brief-failed",
        &["retry-brief", "discard"],
        Some(utf16_prefix(&text, 200).to_owned()),
    ))
}

fn merge_refused(_: &TicketRecord, state: &State, _: &Config, _: &[Blocker]) -> Option<Step> {
    state
        .merge_refused
        .then(|| question("failed-runs", &["check-again", "discard"], None))
}

fn failed_runs(_: &TicketRecord, state: &State, config: &Config, _: &[Blocker]) -> Option<Step> {
    (state.failed_runs >= config.caps.failed_runs).then(|| {
        question(
            "failed-runs",
            &["retry", "retry-with-guidance", "discard"],
            None,
        )
    })
}

fn intake(_: &TicketRecord, state: &State, config: &Config, _: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Intake {
        return None;
    }
    let silent = state.last == Some(EventType::ReporterSilent)
        && state.reporter.rounds >= config.caps.reporter_rounds;
    Some(if state.reporter.waiting {
        Step::Wait {
            on: WaitOn::Reporter,
        }
    } else if silent {
        question("reporter-silent", &["close", "ask-again", "accept"], None)
    } else if state.last == Some(EventType::IntakeDisputed) {
        question("disputed", &["not-a-bug", "accept", "ask-again"], None)
    } else {
        Step::Run {
            stage: Stage::Intake,
            role: Role::Builder,
        }
    })
}

fn brief(record: &TicketRecord, state: &State, config: &Config, _: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Brief {
        return None;
    }
    if state.brief == BriefState::None || state.note.is_some() || state.rewriting {
        return Some(Step::Run {
            stage: Stage::Brief,
            role: Role::Builder,
        });
    }
    let reason =
        brief_gate(record, &config.risk_areas).or(state.returned.then_some(BriefReason::SentBack));
    Some(match reason {
        None => Step::Emit {
            event: Box::new(AppEvent::BriefApproved {
                by: ApprovedBy::Rule,
            }),
        },
        Some(reason) => Step::Card {
            card: CardKind::Brief,
            reason: reason.as_str().to_owned(),
            options: Vec::new(),
            text: None,
        },
    })
}

fn out_of_rounds(state: &State, config: &Config) -> bool {
    state.verify_rounds >= config.caps.verify_rounds + state.extra_rounds
}

fn build(_: &TicketRecord, state: &State, config: &Config, _: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Build {
        return None;
    }
    Some(if out_of_rounds(state, config) {
        verify_rounds(state)
    } else {
        Step::Run {
            stage: Stage::Build,
            role: Role::Builder,
        }
    })
}

fn author(_: &TicketRecord, state: &State, config: &Config, _: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Verify || !state.waiting_author {
        return None;
    }
    Some(if out_of_rounds(state, config) {
        verify_rounds(state)
    } else {
        Step::Wait { on: WaitOn::Author }
    })
}

fn verify(_: &TicketRecord, state: &State, _: &Config, _: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Verify {
        return None;
    }
    Some(
        if state.reviewed.as_deref() != state.patch.as_ref().map(|patch| patch.id.as_str()) {
            Step::Run {
                stage: Stage::Verify,
                role: Role::Reviewer,
            }
        } else if state.checks == Checks::Pending {
            Step::Wait { on: WaitOn::Checks }
        } else {
            Step::Run {
                stage: Stage::Verify,
                role: Role::Verifier,
            }
        },
    )
}

fn after_merge(state: &State, config: &Config) -> Step {
    if config.deploy_checks && !state.deployed {
        return if state.deploy_stalled.is_some() {
            question("deploy-stalled", &["check-again", "continue"], None)
        } else {
            Step::Wait { on: WaitOn::Deploy }
        };
    }
    if state.accepted {
        Step::Done
    } else {
        result_card()
    }
}

fn ship(_: &TicketRecord, state: &State, config: &Config, _: &[Blocker]) -> Option<Step> {
    if state.stage != Stage::Ship {
        return None;
    }
    Some(if state.adopted && !state.accepted {
        result_card()
    } else if !state.merged && !state.overridden && state.checks == Checks::Pending {
        Step::Wait { on: WaitOn::Checks }
    } else if state.merged {
        after_merge(state, config)
    } else {
        Step::Merge
    })
}

const RULES: [Rule; 13] = [
    closed,
    card_open,
    run_live,
    blocked,
    brief_failed,
    merge_refused,
    failed_runs,
    intake,
    brief,
    build,
    author,
    verify,
    ship,
];

pub fn next(record: &TicketRecord, state: &State, config: &Config, blockers: &[Blocker]) -> Step {
    RULES
        .iter()
        .find_map(|rule| rule(record, state, config, blockers))
        .unwrap_or(Step::Done)
}
