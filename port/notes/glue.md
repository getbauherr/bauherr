# glue port notes

## Fixed

- `api/alerts.rs` counted alerts in its own `AlertLimits` extension; it uses `state.alert_limits`.
- Six routes files built their own `ForgeWriter`; they use `state.writer` (same parts), `forge_writer` and `writer` are gone.
- Three `ActionResult` structs are one, `error::ActionResult`, re-exported as `api::forms::ActionResult` and `releases::ActionResult`.
- `views/borrowed.rs` is gone.
- `settings::products::create_incident_secret` had no caller but its test; `alerts::create_alert_secret` is what the route calls. Both removed.
- `knowledge` reads a forge through `forge_io::reader::reader_for`.
- The 5 root-only runner tests failed as root: the run user's git refused the root-owned origin, and the tests share the run uids and kill each other's processes. Fixture only: `testing::{give_to, RUN_USERS}`.

## Root-only tests (rust:1.99-trixie, root): all pass

`claude::tests::the_agent_is_the_run_user_with_only_the_allowlisted_environment_and_no_view_of_the_worker`,
`clone::tests::{files_the_worker_hands_over_are_owned_by_the_run_user, leftover_processes_of_a_run_are_killed_before_its_uid_is_reused, two_concurrent_runs_cannot_read_or_write_each_other}`,
`work::tests::a_daemon_of_the_run_user_is_dead_before_the_push_token_is_used`.

## Ported defects, unchanged

- A relation removal does not check the other ticket against the Workspace (`port/notes/api-tickets.md`).
- `advance_running` stops at the first error (`port/notes/readiness-releases.md`).

## Seen

- `create_alert_secret` does not set `products.updated_at`; the Payload update did.
- `tests/wiring.rs` `serve_warns_when_the_sign_in_limit_per_address_is_off` failed once in a 31-file run and passed alone.
