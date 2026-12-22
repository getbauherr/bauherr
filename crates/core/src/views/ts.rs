//! TypeScript declarations of the word sets the views carry, so the generated files can import them.

use crate::events::{Actor, CommentRole, EventType, Stage};
use crate::lifecycle::Role;
use crate::runs::schema::RunStatus;
use crate::runs::steps::{StepKind, StepStatus};

macro_rules! ts_words {
    ($($ty:ident),+ $(,)?) => {$(
        impl ::ts_rs::TS for $ty {
            type WithoutGenerics = Self;
            type OptionInnerType = Self;
            const IS_ENUM: bool = true;

            fn name(_: &::ts_rs::Config) -> String {
                stringify!($ty).to_owned()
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
                Some(format!("{}.ts", stringify!($ty)).into())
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
