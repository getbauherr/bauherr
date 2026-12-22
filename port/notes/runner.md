# Notes: crates/runner

## Settings file of the guards

The Runner passes the hook settings inline (`--settings '<json>'`, no file the agent could rewrite):
`{"hooks":{"PreToolUse":[{"matcher":"Edit|Write|Bash|WebFetch|WebSearch","hooks":[{"type":"command","command":"'<bauherr>' hook pre-tool-use --policy '<json>'"}]}]}}`.
`<json>` is `bauherr_runner::guards::Policy` (`cwd`, `owned`, `gateway_host`). The binary reads the hook JSON on stdin,
prints `bauherr_runner::guards::pre_tool_use(input, &policy)` on stdout and exits 0. Allow prints `{}`; deny prints
`hookSpecificOutput.permissionDecision = deny` with the reason; input that does not parse is denied.

## Defects (ported as they are)

- `work.rs` `keep_alive`: heartbeat errors are swallowed, so an agent whose lease is gone keeps running until the next heartbeat that counts (the seal). Fix: cancel the turn on `LeaseLost`.
- `pool.rs` `Pool::stop` waits for every run in flight (up to 25 minutes per turn). Fix: abort the children and `release` the runs.
- `guards.rs` `egress_guard` is a pattern over the command string: `python -c`, `node -e`, `npm run <script>` pass. Real isolation is the network policy of the worker container. Proof commands share the weakness.
- `proofs.rs`: output past 16 MiB kills the command and reports exit code 124 with "stopped after N seconds", as `maxBuffer` did in TypeScript. Fix: say what happened.
- A refused first submit leaves earlier proof rows in place; the fix turn inserts them again (spec 3.6b, duplicates).
- `seal.rs` holds the lease with a heartbeat, which checks claimed status only; whether a lapsed but unexpired lease counts is up to the server's `heartbeat`.

## Dropped (high confidence)

- `StepRecord`, `ToolCallRecord`, `AgentState.toolCalls/steps/results`, the PostToolUse recording, `types.ts`.
- `mergeBase` of `clone.ts` (only tests and README used it).
- `ExecuteOptions.instructions` (always empty), the `RunnerDeps.beatMs/agent/model/access` indirection (now `RunnerConfig` and `Work`), `runOnce` job glue (`run_once` claims directly), `maxRuns` parsing (server config).

## Reduce later

- `ProxyConfig.product` and `ticket` (headers `x-bauherr-product`, `x-bauherr-ticket`): the gateway template reads them, nothing sets them. Wire or drop (medium).
- `Work.read_only` for the `done` stage: legacy of the removed Learn step, the server decides (medium).

## Deviations, each revertable

1. One `claude` child per run, follow-up turns as stream-json user lines (DECISIONS "Runner"), instead of a fresh SDK query per turn. `--max-turns 80` and `--max-budget-usd 5` therefore cap the whole run, and `Done.cost_micro_usd` is the increase of `total_cost_usd`, read as the running total of the session. Both assumptions are not verified against a real multi-turn run; the gateway measurement stays authoritative. To get the old shape back, start a `Session` per turn. The session ends (stdin closed, group and run uid killed) before seal and before the proofs run, and a fix turn starts a new one, so nothing of the agent lives while the forge token is used.
2. The hook prints `{}` for an allowed call instead of `permissionDecision: allow`, so `--allowedTools` and `dontAsk` still decide (spec 9.2: an allow may skip them and open every Bash command that passes the egress guard). Needs a check against the real CLI before release.
3. No `mark_refused`: proof problems on the first attempt go straight to the fix turn; a second refusal makes the Runner submit `Outcome::Failed` with `path: message; ...` itself.
4. `Work.criteria` added to `server.rs` (ids the verify proofs may name); the Runner has no other way to refuse unknown criteria.
5. All proofs of a verify run are run first and stored with one `Server::proofs` call.
6. Proof JSON is validated by hand; messages follow zod 4 wording (`Too small: expected string to have >=1 characters`) but are not byte-identical in every case.
7. `--max-turns` is not in `claude --help` of 2.1.352 (hidden print-mode flag per the research); `--setting-sources ""` and `--input-format stream-json` were checked, `--max-turns` was not.
8. Extra files: `work.rs`, `pool.rs`, `proofs.rs`, `workdir.rs`, `group.rs`, `claude/{args,spin}.rs`, `proofs/read.rs`, test-only `testing.rs`. `lib.rs` carries `RunnerConfig`, `run_once`, `start_pool`.
9. Workspace: `libc` (the `O_NOFOLLOW` constant for agent-written files; no unsafe) and `tempfile` (dev) added to `[workspace.dependencies]`.
10. A second `result` line the CLI prints for an already finished turn is discarded (100 ms quiet window before the next prompt); the first `result` of a turn is the answer, where TypeScript used the last one of a query read to EOF. The cost of a discarded result lands in the next turn through the running total.
11. Workspace: `nix` (feature `user`, safe `geteuid`) for root detection; `unsafe_code` stays forbidden. `RunnerConfig.checkout_parent` and `CloneOptions.parent` name the directory of the checkout roots (default the temp dir) so tests can see that a root is gone.
12. Dropping a `Group` (session, proof command) kills the process group and, for a run user, every process of that uid.

## Needs from the server

- `Server::claim`: runner products only, groups by (workspace, role) ordered by oldest queued run, then rank (spec 3.5), `leased_by` per process.
- `Work`: `files` = `context.json`, `SKILL.md`, `result.schema.json` without `pr`, `headSha`, `patchId`; `criteria`; `read_only` for intake, brief and done; `checkout.push` = commit message for build, `from` = PR head ref for send-back build and verify.
- `submit(Outcome::Result)`: add `sealed` facts to the result, open the pull request of a pushed new branch, answer `Refused` the first time and `Failed` once the attempt is used up. `heartbeat`: `LeaseLost` when no longer claimed; add `Beat.cost_micro_usd`. `comments`: counts as delivered. `git_token` and every call: `Held` for forge down, rate limit and a missing module.
- Binary: `bauherr hook pre-tool-use --policy <json>`; env `GATEWAY_URL`, `BAUHERR_MAX_RUNS` (call `start_pool`); pinned `claude` path; image users 10001..10032 for the uid pool.
