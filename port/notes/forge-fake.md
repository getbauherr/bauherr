# forge-fake notes

Slice: `crates/forge/src/fake/`, `tests/contract.rs`, `tests/fake.rs`.

## Defects

- None found in the TypeScript fake that needed porting as a defect. The fake's `merge` ignores the stacked-PR retarget and branch delete of TS `mergePullRequest` on purpose (design 3: `deleteBranch` dropped).

## Dropped

- `FakeBackend`: `failNext`/`maybeFail`, `setBehind`, `setPullRequest`, `setRerunChecks`/`reruns`, `reviews`, `setAncestors`/`isAncestor`, `setCommits`/`listCommits`, `setQueueSupport`/`advanceQueue` and the whole merge queue, `nextNumber`, `login` setter (design 4).
- Label events (`labelEvents`), `claim`/`release`/`unassign`, `addLink`/`frontier`/`listSubTickets`, review threads, `putFile`, `compare`, `listPullRequestFiles`, `resetBranch`, `deleteBranch`, `findRelease`/`latestRelease`/`createRelease`/`updateRelease`, release `contains` (design 3). Label changes still consume one clock tick per label, so timestamps match TS.

## Reduce later

- `FakeOptions::body_convention` (TS `native: false`) is kept because the task asked for both modes; design 4 notes no `apps/` caller. Only the contract tests and `reopen` need it.
- `PullRequest` times: a PR comment does not touch the PR (as TS).

## Deviations

- `FakeOptions` gained `body_convention: bool` (default false = native relations).
- Extra hook `set_draft(repo, number, bool)`: TS tests mutated the returned PR object in place; there is no other way to reach the draft refusal.
- Fallible hooks (`commit`, `create_branch`, `assign`, `merge`, `close_pull_request`, `set_mergeable`, `set_draft`, `pull_request_comments`) return `Result`; TS threw. Errors: `NotFound` for an unknown PR or comment, `Rejected` 422 for branch problems, retarget of a non-open PR, a second parent, an existing blocker, an unknown login.
- Issue reads and `hide_ticket` create the repository on first use (TS touched it only on create): `list_repositories` and the `sha{n}`, `merge{n}`, comment and release id numbering can differ when a repository is first reached through an issue read.
- `create_branch`/`commit` on a missing branch are `Rejected` 422, `merge_into_branch` with an unknown branch or commit is `NotFound`.
- `Failure` keys: `number` matches the call key: issue or PR number, child for sub-issue calls, sha for `list_checks`/`get_commit_date`, path for `get_file`/`file_exists`, branch for branch calls, tag for release/tag calls, release id for `publish_release`, head branch for `open_pull_request`, ref for `start_deploy`, login for `user_exists`.
- `Whoami` always answers `factory` (TS `login` default; no setter has a caller).
