//! The one status word of a ticket and who has the turn on it.

use crate::events::Stage;
use crate::lifecycle::CardKind;
use crate::limits::read::words;
use crate::state::Card;

use super::stages::Ended;
use super::ts::ts_words;

words! {
    /// The stored `records.waiting_on` column.
    pub enum WaitingOn {
        Owner = "owner",
        Agents = "agents",
        Reporter = "reporter",
        Author = "author",
        Nobody = "nobody",
    }
}

words! {
    pub enum TicketStatus {
        Triaging = "triaging",
        DraftingBrief = "drafting-brief",
        Building = "building",
        Reviewing = "reviewing",
        WaitingForSession = "waiting-for-session",
        Verifying = "verifying",
        Queued = "queued",
        WaitingForChecks = "waiting-for-checks",
        WaitingForDeploy = "waiting-for-deploy",
        ReporterAsked = "reporter-asked",
        QuestionDrafted = "question-drafted",
        WaitingOnAuthor = "waiting-on-author",
        BriefNeedsApproval = "brief-needs-approval",
        ResultReady = "result-ready",
        Question = "question",
        FailedRuns = "failed-runs",
        VerifyRounds = "verify-rounds",
        ReporterSilent = "reporter-silent",
        Parked = "parked",
        ParkedOnNeed = "parked-on-need",
        Accepted = "accepted",
        Closed = "closed",
    }
}

words! {
    pub enum TicketState {
        Owner = "owner",
        Agents = "agents",
        Stuck = "stuck",
        Others = "others",
        None = "none",
    }
}

ts_words!(WaitingOn, TicketStatus, TicketState);

/// The question reasons that mean the factory is stuck and needs the owner.
pub const STUCK_REASONS: [&str; 3] = ["failed-runs", "verify-rounds", "reporter-silent"];

pub fn is_stuck(card: Option<&Card>) -> bool {
    card.is_some_and(|card| {
        card.card == CardKind::Question && STUCK_REASONS.contains(&card.reason.as_str())
    })
}

pub fn state_of(waiting_on: WaitingOn, stuck: bool, has_run: bool) -> TicketState {
    if stuck {
        return TicketState::Stuck;
    }
    match waiting_on {
        WaitingOn::Owner => TicketState::Owner,
        WaitingOn::Agents if has_run => TicketState::Agents,
        WaitingOn::Nobody => TicketState::None,
        _ => TicketState::Others,
    }
}

/// The state a board card shows: parked tickets and ones no session will take stand apart.
#[allow(clippy::fn_params_excessive_bools)]
pub fn state_of_card(
    parked: bool,
    no_session: bool,
    waiting_on: WaitingOn,
    stuck: bool,
    has_run: bool,
) -> TicketState {
    if parked {
        TicketState::None
    } else if no_session {
        TicketState::Owner
    } else {
        state_of(waiting_on, stuck, has_run)
    }
}

pub struct StatusInput<'a> {
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub card: Option<&'a Card>,
    pub parked: Option<&'a str>,
    pub has_run: bool,
    pub reviewer: bool,
    pub claimed: bool,
    pub no_session: bool,
    pub question_drafted: bool,
    pub ended: Option<Ended>,
}

const fn running(stage: Stage) -> TicketStatus {
    match stage {
        Stage::Intake => TicketStatus::Triaging,
        Stage::Brief => TicketStatus::DraftingBrief,
        Stage::Build => TicketStatus::Building,
        Stage::Verify => TicketStatus::Verifying,
        Stage::Ship => TicketStatus::WaitingForDeploy,
        Stage::Done => TicketStatus::Closed,
    }
}

fn stuck_status(card: &Card) -> Option<TicketStatus> {
    if card.card != CardKind::Question {
        return None;
    }
    match card.reason.as_str() {
        "failed-runs" => Some(TicketStatus::FailedRuns),
        "verify-rounds" => Some(TicketStatus::VerifyRounds),
        "reporter-silent" => Some(TicketStatus::ReporterSilent),
        _ => None,
    }
}

const fn open_card(kind: CardKind) -> TicketStatus {
    match kind {
        CardKind::Brief => TicketStatus::BriefNeedsApproval,
        CardKind::Result => TicketStatus::ResultReady,
        CardKind::Question => TicketStatus::Question,
    }
}

fn from_card(input: &StatusInput) -> Option<TicketStatus> {
    let card = input.card?;
    if card.card == CardKind::Question && card.reason == "parked" {
        return Some(TicketStatus::ParkedOnNeed);
    }
    Some(stuck_status(card).unwrap_or_else(|| open_card(card.card)))
}

fn from_waiting(input: &StatusInput) -> Option<TicketStatus> {
    match input.waiting_on {
        WaitingOn::Reporter if input.question_drafted => Some(TicketStatus::QuestionDrafted),
        WaitingOn::Reporter => Some(TicketStatus::ReporterAsked),
        WaitingOn::Author => Some(TicketStatus::WaitingOnAuthor),
        _ => None,
    }
}

fn from_run(input: &StatusInput) -> Option<TicketStatus> {
    let verify = input.stage == Stage::Verify;
    if input.has_run && !input.claimed && input.no_session {
        Some(TicketStatus::WaitingForSession)
    } else if verify && input.reviewer && input.claimed {
        Some(TicketStatus::Reviewing)
    } else if input.has_run && !input.claimed {
        Some(TicketStatus::Queued)
    } else if verify && !input.has_run {
        Some(TicketStatus::WaitingForChecks)
    } else if input.stage == Stage::Ship && !input.has_run {
        Some(TicketStatus::WaitingForDeploy)
    } else {
        None
    }
}

/// The first rule that applies, from ended and parked down to the run of the stage.
pub fn status_of(input: &StatusInput) -> TicketStatus {
    if let Some(ended) = input.ended {
        return match ended {
            Ended::Accepted => TicketStatus::Accepted,
            Ended::Closed => TicketStatus::Closed,
        };
    }
    if input.parked.is_some() {
        return TicketStatus::Parked;
    }
    from_card(input)
        .or_else(|| from_waiting(input))
        .or_else(|| from_run(input))
        .unwrap_or_else(|| running(input.stage))
}
