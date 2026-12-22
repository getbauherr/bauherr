# forge-github notes

Slice: `crates/forge/src/github/`, `crates/forge/tests/github_*.rs`, `tests/github_support/`, `tests/fixtures/github_app_test_key*.pem` (throwaway test key, not a secret).

## Defects

- `github-pulls.ts` `listChecks`: commit statuses are read from one page (`per_page=100`); a commit with more statuses loses the rest. Suggested fix: paginate `statuses`.
- `github-releases.ts` `releaseOf`: every listed release costs one `/commits/{tag}` call (up to 30 on `list_releases`). Suggested fix: resolve the tag only for the releases the caller needs.
- `github-forge-base.ts` `graphql`: `/graphql` is appended to the API root; a GitHub Enterprise Server root `…/api/v3` yields `…/api/v3/graphql`, which that server does not serve (it expects `…/api/graphql`). Only `mark_pull_request_ready` uses it. Suggested fix: derive the GraphQL url from the root.
- `github-tickets.ts` `get`: a `Blocked by:` entry of the relations block that is not a number is dropped, because blockers are `i64` here (TS kept the string).

## Dropped

- `mergePullRequest` options `deleteBranch`, the retarget of stacked pull requests, the branch delete and `branchDeleteError`: `writer.ts:105` never passes `deleteBranch` (design 3, high confidence), and `ForgeWrite::merge_pull_request` returns the sha only. The merge is one `PUT`, no `GET` before it. If the owner wants branch cleanup, `retarget_pull_request` exists on the trait for the caller.
- Everything design section 3 lists as dropped (merge queue, review threads, `putFile`, `compare`, `rerunFailed`, webhooks, `claim`/`release`, `frontier`, `labelEvents`, `findRelease`, `createRelease`, `listCommits`, ...).

## Reduce later

- `WireIssue` doubles as the blocker wire (`repository_url`), one struct instead of two.
- `Auth::pat` and `Auth::app` hold the credential in the driver; the server rebuilds the driver when a connection changes, nothing is refreshed in place.

## Deviations

- `Auth::app` parses the private key (PKCS#1 or PKCS#8 PEM) when the auth is built and returns `ForgeError::Unexpected` for a bad key; TS failed at the first token request.
- The installation token is minted under a mutex held across the request, so concurrent callers share one request (TS: each minted its own). The token request itself is a direct `reqwest` call: no retry, no ETag, no budget; error `GitHub POST access_tokens -> {status}: {detail}`, timeout `{host} request timed out after {n}s`.
- `Auth::app` takes the clock from `Options.seams.now` and the timeout from `Options.timeout`.
- Timestamps are typed; a missing or `null` time reads as the Unix epoch (TS: `''`). `null` strings read as empty, a missing list as empty.
- `since` cursors are `DateTime<Utc>`, so the TS local-time parse of a cursor without offset (spec gotcha 1) cannot happen.
- `required_checks`: the "no rules in this plan" refusal is matched on `ForgeError::Unauthorized { status: 403 }` whose text contains `Upgrade to GitHub`.
- `count_issue_forms` hand-matches `^(?!config\.ya?ml$).+\.ya?ml$` (no regex dependency); a non-array answer counts 0, as `list()` did in TS.
- Closing a ticket sends `state_reason` as the serde name of `CloseReason` (`completed`, `not_planned`, `duplicate`).
