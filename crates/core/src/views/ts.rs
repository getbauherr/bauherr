//! TypeScript declarations of the word sets the views carry, so the generated files can import them.

use crate::events::{Actor, CommentRole, EventType, Stage};
use crate::lifecycle::Role;
use crate::runs::schema::RunStatus;
use crate::runs::steps::{StepKind, StepStatus};

macro_rules! ts_words {
    ($($ty:ident $(as $word_name:literal)?),+ $(,)?) => {$(
        impl ::ts_rs::TS for $ty {
            type WithoutGenerics = Self;
            type OptionInnerType = Self;
            const IS_ENUM: bool = true;

            fn name(_: &::ts_rs::Config) -> String {
                [$($word_name,)? stringify!($ty)][0].to_owned()
            }

            fn inline(_: &::ts_rs::Config) -> String {
                Self::WORDS
                    .iter()
                    .map(|(word, _)| format!("\"{word}\""))
                    .collect::<Vec<_>>()
                    .join(" | ")
            }

            fn decl(cfg: &::ts_rs::Config) -> String {
                format!("type {} = {};", Self::name(cfg), Self::inline(cfg))
            }

            fn decl_concrete(cfg: &::ts_rs::Config) -> String {
                Self::decl(cfg)
            }

            fn output_path() -> Option<std::path::PathBuf> {
                Some(format!("{}.ts", [$($word_name,)? stringify!($ty)][0]).into())
            }
        }
    )+};
}

pub(crate) use ts_words;

ts_words!(
    Stage,
    EventType,
    Actor,
    Role,
    CommentRole,
    RunStatus,
    StepKind,
    StepStatus
);

mod words {
    use crate::events::SuggestedChoice;
    use crate::events::{MarkKind, MarkPart, RefineKind, RefineStatus};
    use crate::lifecycle::CardKind;
    use crate::lifecycle::pairs::ShotKind;
    use crate::readiness::ReleaseMode;
    use crate::readiness::{CheckId, Status};
    use crate::record::schema::{
        Axis, ChangeTag, CriterionStatus, DecidedBy, Door, EvidenceKind, FindingStatus, RecordType,
        RelationKind, SourceForge, StateOutcome, VerifyKind,
    };
    use crate::releases::run_steps::{RunOption, RunState, StepId};
    use crate::requests::DraftState;
    use crate::retro::memory::{DocumentScope, Section};
    use crate::retro::schema::RetroState;
    use crate::retro::schema::{Confidence, Decision, Level, Repo};
    use crate::runs::schema::DocumentScope as MemoryScope;
    use crate::runs::steps::CheckStatus;
    use crate::state::Checks;

    super::ts_words!(
        CheckId,
        CardKind,
        SuggestedChoice,
        ReleaseMode as "OfferMode",
        RunOption,
        RunState,
        StepId,
        RetroState,
        CheckStatus,
        Checks as "CardChecks",
        RefineKind,
        MarkPart,
        MarkKind,
        RefineStatus,
        ShotKind,
        DraftState,
        Status as "CheckState",
        Axis as "FindingAxis",
        ChangeTag,
        CriterionStatus,
        DecidedBy,
        Door,
        EvidenceKind,
        FindingStatus,
        RecordType,
        RelationKind,
        SourceForge,
        StateOutcome,
        VerifyKind,
        Confidence,
        Decision as "RetroDecision",
        Level,
        Repo,
        Section,
        DocumentScope,
        MemoryScope as "DocumentScope"
    );
}
