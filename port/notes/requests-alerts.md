# requests-alerts port notes

## Public API

- `requests`: `start_request`, `take_turn`, `choose_type`, `join_existing`, `close_request`, `send_request`, `post_comment`, `comment_on_request`, `send_to_issue`, `comments_of`, `hand_over`, `mark_delivered`, `unseen_comments`, `similar_open`, draft store (`Draft`, `load_draft`, `save_draft`, `files_of`, `draft_view`), `RequestsError` (`From` into `ApiError`).
- `alerts`: `handle_alert` (route logic, returns `AlertReply: IntoResponse`), `receive_alert`, `parse_alerts`, `alert_state`, `AlertLimits`, `MAX_ALERT_BYTES`.

## Defects (ported as is)

- `requests/send.rs` `send_request`: forge write happens inside the DB transaction holding the advisory lock; holds two pool connections. Fix: open the issue before the transaction, keyed by the reference.
- `alerts/parse.rs`: a severity word like `constructor` resolves through the JS prototype in TypeScript; Rust gives Normal.
- Comment refusals (`check_comment`) would be a 500 in TypeScript; they map to 400 here.

## Dropped

- Similar-request override dependency from `takeTurn` (test hook only).
- Role-word / author branch (already dropped in core).

## Reduce later

- `files_of` vs `load_comment_files` duplicate the attachment read.
- `join_existing` record lookup by `source_number`.

## Deviations

- `AlertLimits` is a struct (TypeScript used a module global): must live in AppState or a router `Extension`.
- `take_turn` takes `pack_dir` instead of a `skill()` closure.
- Label-fingerprint sort approximates ICU `localeCompare` (letters, then digits, then others; case-folded).
- Body cap is the caller's job: pass `None` to `handle_alert` when over `MAX_ALERT_BYTES`.
- No engine alert hook exists in the TypeScript (the "run.failed" failed-runs hook in the task text is not there); nothing built.

## Review round
- `handover::{hand_over, mark_delivered}` take `SELECT ... FOR UPDATE` on the record row inside the advisory lock, as the TypeScript `inLockedRecord` did: they wait for comments in flight (test with an open comment transaction).
- `alerts::create_alert_secret(db, keys, workspace, product) -> Secret` for api.md row 118: 32 random bytes as hex, sealed, shown once.
- `alerts::authorise(deps, product, authorization) -> Option<AlertTarget>` is called before the body is read; `handle_alert(deps, product, &target, body)` follows. The handler must stream-read with `MAX_ALERT_BYTES` and pass `None` above it.
- `requests::is_forge_refusal`: only refusals answer 502 (requests and alerts); Db, Store, Connect are 500.
- Alert array entries that are not objects are a 400.
