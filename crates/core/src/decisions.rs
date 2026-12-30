//! What the owner can answer to each ask, and the events every answer appends.

mod answers;
mod decide;

use crate::events::{AppEvent, ApprovedBy, Closed};
use crate::limits::{is_js_space, js_trim};
use crate::state::Card;

pub use answers::{Answers, OWN_ANSWER_MAX, answers_problem, with_answers};
pub use decide::{
    DecisionError, Person, asked_of, discard_effects, dropped_of, entry_for, events_of, may_decide,
    not_planned, with_comment,
};

pub const DROP_CRITERIA: &str = "drop-criteria";
pub const ACCEPT_ANYWAY: &str = "accept-anyway";
pub const RETRY_BRIEF: &str = "retry-brief";
pub const VERIFY_EXITS: [&str; 2] = [DROP_CRITERIA, ACCEPT_ANYWAY];
pub const BACK_TO_BRIEF: &str = "back-to-brief";
pub const WORKING_ASK: &str = "working";
pub const AGENT_ASK: &str = "question:agent";
pub const STOPPED_ASK: &str = "question:stopped";
pub const OWN_ANSWER: &str = "own-answer";

/// Every ask the owner can be put to, in the order the choices of each are offered.
pub const ASKS: [&str; 13] = [
    "brief",
    "result",
    "question:brief-failed",
    "question:failed-runs",
    "question:parked",
    STOPPED_ASK,
    "question:reporter-silent",
    "question:disputed",
    "question:verify-rounds",
    "question:already-done",
    "question:deploy-stalled",
    AGENT_ASK,
    WORKING_ASK,
];

const DISCARDING: [&str; 5] = [
    "brief",
    "question:failed-runs",
    "question:verify-rounds",
    "question:brief-failed",
    "question:stopped",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecisionInput {
    pub note: String,
    pub patch_id: String,
    pub head_sha: String,
    pub question: String,
    pub criteria: Vec<String>,
}

type Make = Box<dyn Fn(&DecisionInput) -> Vec<AppEvent> + Send + Sync>;

/// One choice of an ask: `keeps_note` means the events already carry the owner's note.
pub struct DecisionEntry {
    pub needs_note: bool,
    pub keeps_note: bool,
    pub ends_run: bool,
    make: Make,
}

impl DecisionEntry {
    fn new(make: impl Fn(&DecisionInput) -> Vec<AppEvent> + Send + Sync + 'static) -> Self {
        Self {
            needs_note: false,
            keeps_note: false,
            ends_run: false,
            make: Box::new(make),
        }
    }

    pub fn events(&self, input: &DecisionInput) -> Vec<AppEvent> {
        (self.make)(input)
    }
}

/// A question compared by its words: lower case, runs of white space as one blank.
pub fn question_key(text: &str) -> String {
    let mut key = String::new();
    let mut in_gap = false;
    for c in text.to_lowercase().chars() {
        if !is_js_space(c) {
            key.push(c);
        } else if !in_gap {
            key.push(' ');
        }
        in_gap = is_js_space(c);
    }
    js_trim(&key).to_owned()
}

/// The ways out of verify come first once the agent asked the same question again.
pub fn with_verify_exits(options: &[String], repeated: bool) -> Vec<String> {
    let exits = VERIFY_EXITS.iter().map(|exit| (*exit).to_owned());
    if repeated {
        exits.chain(options.iter().cloned()).collect()
    } else {
        options.iter().cloned().chain(exits).collect()
    }
}

pub fn verify_rounds_options(repeated: bool) -> Vec<String> {
    let options: [&str; 4] = if repeated {
        [DROP_CRITERIA, ACCEPT_ANYWAY, "one-more-round", "discard"]
    } else {
        ["one-more-round", ACCEPT_ANYWAY, DROP_CRITERIA, "discard"]
    };
    options.iter().map(|option| (*option).to_owned()).collect()
}

fn answered(option: &str) -> AppEvent {
    AppEvent::QuestionAnswered {
        option: option.to_owned(),
    }
}

fn discarded() -> AppEvent {
    AppEvent::TicketClosed {
        reason: Closed::Discarded,
        note: None,
    }
}

fn note_event(note: &str) -> AppEvent {
    AppEvent::OwnerNote {
        note: note.to_owned(),
    }
}

fn one(events: Vec<AppEvent>) -> DecisionEntry {
    DecisionEntry::new(move |_| events.clone())
}

fn answer(option: &str, rest: Vec<AppEvent>) -> DecisionEntry {
    one(std::iter::once(answered(option)).chain(rest).collect())
}

fn with_note(make: fn(&str) -> Vec<AppEvent>) -> DecisionEntry {
    DecisionEntry {
        needs_note: true,
        ..DecisionEntry::new(move |input| make(&input.note))
    }
}

fn back_to_brief(open: bool) -> DecisionEntry {
    let make = move |input: &DecisionInput| {
        let changes = AppEvent::BriefChangesRequested {
            note: input.note.clone(),
        };
        if open {
            vec![answered(BACK_TO_BRIEF), changes]
        } else {
            vec![changes]
        }
    };
    DecisionEntry {
        needs_note: true,
        ends_run: true,
        ..DecisionEntry::new(make)
    }
}

fn dropped_event(input: &DecisionInput) -> AppEvent {
    AppEvent::CriteriaDropped {
        criteria: input.criteria.clone(),
        note: input.note.clone(),
    }
}

fn dropping(make: fn(&DecisionInput) -> Vec<AppEvent>) -> DecisionEntry {
    DecisionEntry {
        keeps_note: true,
        ..DecisionEntry::new(make)
    }
}

fn accept_anyway() -> DecisionEntry {
    DecisionEntry::new(|input| {
        let overridden = AppEvent::VerifyOverridden {
            patch_id: input.patch_id.clone(),
            head_sha: input.head_sha.clone(),
        };
        vec![answered(ACCEPT_ANYWAY), overridden]
    })
}

/// The note an agent reads as the owner's answer to its question.
pub fn agent_note(question: &str, answer: &str, comment: &str) -> AppEvent {
    let lines = [
        format!("Question: {question}"),
        format!("Answer: {answer}"),
        comment.to_owned(),
    ];
    let filled: Vec<String> = lines.into_iter().filter(|line| !line.is_empty()).collect();
    AppEvent::OwnerNote {
        note: filled.join("\n"),
    }
}

fn table(ask: &str) -> Vec<(&'static str, DecisionEntry)> {
    let closed = |reason| AppEvent::IntakeClosed { reason };
    let accepted = AppEvent::IntakeAccepted {};
    match ask {
        "brief" => vec![
            (
                "approve",
                one(vec![AppEvent::BriefApproved {
                    by: ApprovedBy::Owner,
                }]),
            ),
            (
                "request-changes",
                with_note(|note| {
                    vec![AppEvent::BriefChangesRequested {
                        note: note.to_owned(),
                    }]
                }),
            ),
            ("discard", one(vec![AppEvent::BriefDiscarded {}])),
        ],
        "result" => vec![
            ("accept", one(vec![AppEvent::ResultAccepted { auto: None }])),
            (
                "send-back",
                with_note(|note| {
                    vec![AppEvent::ResultSentBack {
                        note: note.to_owned(),
                    }]
                }),
            ),
            (DROP_CRITERIA, dropping(|input| vec![dropped_event(input)])),
        ],
        "question:brief-failed" => {
            vec![
                (RETRY_BRIEF, answer(RETRY_BRIEF, vec![])),
                ("discard", answer("discard", vec![discarded()])),
            ]
        }
        "question:failed-runs" => vec![
            ("retry", answer("retry", vec![])),
            ("check-again", answer("check-again", vec![])),
            (
                "retry-with-guidance",
                with_note(|note| vec![answered("retry-with-guidance"), note_event(note)]),
            ),
            ("discard", answer("discard", vec![discarded()])),
        ],
        "question:parked" => {
            vec![
                ("resume", answer("resume", vec![])),
                ("discard", answer("discard", vec![discarded()])),
            ]
        }
        STOPPED_ASK => vec![
            ("retry", answer("retry", vec![])),
            (BACK_TO_BRIEF, back_to_brief(true)),
            ("discard", answer("discard", vec![discarded()])),
        ],
        "question:reporter-silent" => vec![
            ("close", answer("close", vec![closed(Closed::NotPlanned)])),
            ("ask-again", answer("ask-again", vec![])),
            ("accept", answer("accept", vec![accepted])),
        ],
        "question:disputed" => vec![
            (
                "not-a-bug",
                answer("not-a-bug", vec![closed(Closed::NotABug)]),
            ),
            ("accept", answer("accept", vec![accepted])),
            ("ask-again", answer("ask-again", vec![])),
        ],
        "question:verify-rounds" => vec![
            ("one-more-round", answer("one-more-round", vec![])),
            (ACCEPT_ANYWAY, accept_anyway()),
            (
                DROP_CRITERIA,
                dropping(|input| vec![answered(DROP_CRITERIA), dropped_event(input)]),
            ),
            ("discard", answer("discard", vec![discarded()])),
        ],
        "question:already-done" => vec![
            (
                "close-as-done",
                answer("close-as-done", vec![AppEvent::TicketDoneElsewhere {}]),
            ),
            ("re-run-build", answer("re-run-build", vec![])),
        ],
        "question:deploy-stalled" => vec![
            ("check-again", answer("check-again", vec![])),
            (
                "continue",
                answer("continue", vec![AppEvent::ShipDeployed {}]),
            ),
        ],
        AGENT_ASK => vec![
            (BACK_TO_BRIEF, back_to_brief(true)),
            (
                OWN_ANSWER,
                DecisionEntry {
                    needs_note: true,
                    ..DecisionEntry::new(|input| {
                        vec![
                            answered(OWN_ANSWER),
                            agent_note(&input.question, &input.note, ""),
                        ]
                    })
                },
            ),
            (
                DROP_CRITERIA,
                dropping(|input| {
                    let dropped = format!("Dropped {}", input.criteria.join(", "));
                    vec![
                        answered(DROP_CRITERIA),
                        dropped_event(input),
                        agent_note(&input.question, &dropped, &input.note),
                    ]
                }),
            ),
            (ACCEPT_ANYWAY, accept_anyway()),
        ],
        WORKING_ASK => vec![(BACK_TO_BRIEF, back_to_brief(false))],
        _ => Vec::new(),
    }
}

/// The choices of an ask in the order they are offered.
pub fn choices(ask: &str) -> Vec<&'static str> {
    table(ask).into_iter().map(|(choice, _)| choice).collect()
}

pub fn entry(ask: &str, choice: &str) -> Option<DecisionEntry> {
    table(ask)
        .into_iter()
        .find(|(name, _)| *name == choice)
        .map(|(_, entry)| entry)
}

/// One of the options the agent offered with its own question.
pub fn agent_entry(card: Option<&Card>, choice: &str) -> Option<DecisionEntry> {
    let card = card.filter(|card| card.options.iter().any(|option| option == choice))?;
    let (question, choice) = (card.text.clone().unwrap_or_default(), choice.to_owned());
    let make = move |input: &DecisionInput| {
        vec![
            answered(&choice),
            agent_note(&question, &choice, &input.note),
        ]
    };
    Some(DecisionEntry {
        keeps_note: true,
        ..DecisionEntry::new(make)
    })
}
