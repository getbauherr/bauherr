#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod mcp_support;
mod writer_support;

#[path = "run_tools/input.rs"]
mod input;
#[path = "run_tools/isolation.rs"]
mod isolation;
#[path = "run_tools/lease.rs"]
mod lease;
#[path = "run_tools/owner.rs"]
mod owner;
#[path = "run_tools/pack.rs"]
mod pack;
#[path = "run_tools/proof.rs"]
mod proof;
#[path = "run_tools/reference.rs"]
mod reference;
