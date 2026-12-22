# core-views-runs

Pure view and run rules in `crates/core/src/views/` and `crates/core/src/runs/`. Tests: `crates/core/tests/{views,runs}`.

## Defects (ported as they are)

- `views/status.rs`, `views/time_split.rs`: a non-live row without a terminal event renders `ended: closed` with `closedAs: None`. Fix: derive `ended` from the terminal event only.
- `views/labels.rs`: the TS `ticket.closed` label is "undefined" for reasons the event parser does not admit. Rust falls back to "The ticket was closed" (unreachable in practice).
- `runs`: heartbeat and authorize ignore lease expiry (server slice). Fix: check `lease_expires_at` before accepting.
- `question_drafted` naming is inverted against `questionPostedAt`. Fix: rename in the server slice.

## Deliberate differences

- `views::model_cost`: the tie-break of model rows is case-insensitive first, then lower case before upper (an approximation of `localeCompare`; ICU orders punctuation differently).
- `runs::ask`: `\s` is spelled as the JS white-space set; a regex runtime error counts as a refusal. `(?i)` still folds Unicode (`\u{17F}` matches `s`, Kelvin sign matches `k`); not reachable with the 100-character option cap.
- Float sums go through `views::fsum` so an empty sum is `0`, not `-0`.

## Dropped

- `classified.ts` (7-line forwarder), payload job glue.

## Reduce later

- `runs::steps::plan_progress` is UI-only.
- ACCEPTED event lists are duplicated in `views::stages` (`ACCEPTED_EVENTS`, `ACCEPTING_EVENTS`, `TERMINAL_EVENTS`).
- `timeline.rs` factory helpers (TS) folded into `mark_of`.

## Integrator notes

- `.cargo/config.toml` (new): `TS_RS_EXPORT_DIR=web/src/api/generated`, `TS_RS_LARGE_INT=number`. Merge hot spot. `cargo test` writes the `.ts` files, which are committed.
- `crates/core/Cargo.toml`: adds `fancy-regex` (JS-like regex with lookaround), `ts-rs` (generated UI types); dev `insta` (text snapshots), `serde_yaml_ng` (pack.yaml tiers). `Cargo.lock` changes with it.
- Event count is 48 (kernel), not the 45 in the spec; all have labels and marks.
- Ask-lint regexes: fancy-regex rejects `(?-u:...)`, so JS ASCII `\w \b \d` are spelled as ASCII classes and lookaround edges (`runs::ask`). `compiled_patterns()` is asserted in a test.
- Times in DTOs are ISO `String` (ms, Z) via `views::iso::iso`; ts-rs cannot export `serialize_with`.
- Money is f64 USD in this layer; the server converts from micro-USD.
- `views::activity::LoggedEvent` is my input type; the server maps stored rows onto it.
- `WaitingOn` (views::status) and `DocumentScope` (runs::schema) are defined here; `AGENTS_FILE_MAX` (12_000) is duplicated from mirror facts.
- New enums used in exported structs need `ts_words!(Enum)` in `views/ts.rs`.
- `PackTiers` is a serde type; the server parses `pack/pack.yaml` into it.
