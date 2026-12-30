//! Intake, refine and requests against the TypeScript they were ported from: the files in `vectors/` hold the
//! calls made on the TypeScript and what it answered. The vectors were
//! produced from the TypeScript server at commit e08a3e51 and are now fixed data.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod adopt;
mod eval;
mod facts;
mod markdown;
mod refine_output;
mod refine_patch;
mod refine_prompt;
mod refine_turn;
mod refine_view;
mod request_draft;
mod request_reply;
mod request_text;
mod select;
mod support;
mod timing;
