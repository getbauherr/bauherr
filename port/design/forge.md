# Design: `bauherr-forge`

Contract: `crates/forge/src/port.rs` (traits), `crates/forge/src/types.rs` (types, `ForgeError`).
Sources: `port/spec/adapters-github.md` (GH), `port/spec/adapters-gitlab-fake.md` (GL), `port/spec/forge-mirror.md`,
`packages/adapters/src`. Where this file is short, the spec section named in the row is the rule.

## 1. Shape

- `ForgeRead` (27 methods), `ForgeWrite` (20 methods), `Forge: ForgeRead + ForgeWrite` (blanket impl).
  The server holds `Arc<dyn Forge>`; `Arc<dyn Forge>` coerces to `Arc<dyn ForgeRead>` (trait upcasting), which is the
  read view of `forge/reader.ts`.
- `#[async_trait]`: return-position `impl Future` is not dyn compatible (rustc 1.99.1, E0038).
- TS `Backend { forge, tickets(repo) }` is flattened: every method takes `repo: &str` (`owner/name`, GitLab `group/project`).
- Forge-side things are named as in `CONTEXT.md`: issue (TS `Ticket`), pull request. Numbers are `i64` (Postgres `bigint`).
- Timestamps are `DateTime<Utc>`. GitLab cuts fractional seconds on issue, MR, note times (TS `secs()`); a poll cursor
  is sent as `YYYY-MM-DDTHH:MM:SSZ` (GH `since`) and with milliseconds (GL `updated_after`).
- Types serialize with the TS field names (`camelCase`).

## 2. Methods

Callers are relative to `apps/server/src/`. GH paths are under `/repos/{repo}`, GL paths under `P = /projects/{enc(repo)}`,
unless they start with another root. "idem." = sent as idempotent (5xx and network errors retried).

### 2.1 `ForgeRead`

| Rust | TS origin | GitHub | GitLab | Fake | Callers |
|---|---|---|---|---|---|
| `whoami` | `TicketSource.whoami` | App: no call, `None`. PAT: GET `/user` `.login` | GET `/user` `.username` | `login` (default `factory`) | lib/adapters.ts:75 |
| `user_exists` | `TicketSource.userExists` | GET `/users/{enc(login)}`; 404 false | GET `/users?username=`; first element has a numeric id | login is in `users` (default `[user]`) | app/(app)/(shell)/settings/actions.ts:27 |
| `list_repositories` | `Forge.listRepositories` | App: pages `/installation/repositories?per_page=100` key `repositories`. PAT: pages `/user/repos?per_page=100` | pages `/projects?membership=true&per_page=100` | repositories touched so far | lib/adapters.ts:78; app/(app)/lib/settings.ts:271 |
| `budget` (sync) | `budgetOf(key)` | kit budget of the connection | same | `None`, or what `set_budget` gave | core/forge/limits.ts:60 |
| `get_repository` | `Forge.getRepository` | GET `` | GET `P` | default branch `main`, url `https://fake/{repo}` | jobs/runner/deps.ts:44; core/releases/run.ts:130; core/forge/branch-update.ts:16; core/readiness/release-facts.ts:139; core/mirror/facts.ts:59 |
| `get_branch` | `Forge.getBranch` | GET `/branches/{encodePath(name)}`; 404 `None` | GET `P/repository/branches/{enc(name)}`; 404 `None` | branch map | core/mirror/pulls.ts:94; core/forge/branch-update.ts:18 |
| `is_branch_protected` | `Forge.isBranchProtected` | GET branch, `.protected === true`; never `None` | GET `P/protected_branches/{enc}`: 200 true, 404 false, 401/403 `None` | setter, default `Some(false)` | core/mirror/facts.ts:66 |
| `required_checks` | `Forge.requiredChecks` | GET `/rules/branches/{encodePath}` (403 whose text has `Upgrade to GitHub` = no rules; other 403 is the error) then GET branch; protection contexts first, then rule contexts; unique; no `''` | no call, `[]` | setter, default `[]` | core/mirror/facts.ts:67 |
| `can_write` | `Forge.canWrite` | GET ``, `permissions.push === true` | GET `P`, max of project and group `access_level` >= 30 | setter, default true | core/readiness/release-facts.ts:151 |
| `file_exists` | `Forge.fileExists` | GET `/contents/{encodePath(path)}?ref={enc}`; 404 false | GET `P/repository/files/{enc(path)}?ref=`; 404 false | file in branch `git_ref` | core/mirror/facts.ts:60 |
| `count_issue_forms` | `Forge.countIssueForms` | GET `/contents/.github/ISSUE_TEMPLATE?ref=`; 404 is 0; files matching `^(?!config\.ya?ml$).+\.ya?ml$` | GET `P/repository/tree?path={enc('.gitlab/issue_templates')}&ref=`; blobs ending `.md`; 404 is 0 | paths of the branch matching either forge's rule (GL spec 2.5) | core/mirror/facts.ts:70 |
| `list_files` | `Forge.listFiles` | GET `/commits/{enc(ref)}` (no ref: GET `` first), GET `/git/trees/{tree.sha}?recursive=1`; blobs; `truncated` | GET `P/repository/commits/{ref}` (no ref: GET `P` first), pages `P/repository/tree?ref={id}&recursive=true&per_page=100`; blobs; `truncated` false | branch name only; commit = branch sha | lib/knowledge.ts:168; core/readiness/release-facts.ts:114; core/mirror/facts.ts:39 |
| `get_file` | `Forge.getFile` (`.content`) | GET `/contents/{encodePath(path)}[?ref=]`; base64 (newlines tolerated) to UTF-8; other `encoding`: GET `/git/blobs/{sha}` | GET `P/repository/files/{enc(path)}?ref=` (no ref: GET `P` first); base64 to UTF-8 | `git_ref` = branch, or sha of a branch tip; missing is `NotFound` | lib/knowledge.ts:173; core/mirror/instruction-files.ts:32; core/mirror/facts.ts:61; core/retro/history.ts:73; core/readiness/release-facts.ts:118 |
| `get_commit_date` | `Forge.getCommitDate` | GET `/commits/{sha}` `.commit.committer.date` | GET `P/repository/commits/{sha}` `.committed_date` | setter, default `1970-01-01T00:00:00Z` | core/releases/state.ts:31 |
| `list_open_issues` | `TicketSource.list({state:'open'})` | pages `/issues?state=open&per_page=100`; items with `pull_request` dropped | pages `P/issues?state=opened&per_page=100` | open, not hidden | core/mirror/pulls.ts:136 |
| `get_issue` | `TicketSource.get` | GET `/issues/{n}` and pages `/issues/{n}/dependencies/blocked_by?per_page=100`; rules GH 2.10 | GET `P/issues/{n}`; relations and close reason from the body block and labels, GL 2.4, 3.2 | native relations; unknown or hidden is `NotFound` | core/forge/writer.ts:49,149; core/mirror/sync.ts:33; core/mirror/pulls.ts:127; core/relations/forge-link.ts:14 |
| `poll_issues` | `TicketSource.poll` (`.changes`) | pages `/issues?state=all&sort=updated&direction=asc&per_page=100[&since=]`; pull requests dropped | pages `P/issues?state=all&order_by=updated_at&sort=asc&per_page=100[&updated_after=]` | not hidden, `updated_at >= since`, ascending | core/mirror/sync.ts:50 |
| `list_issue_comments` | `TicketSource.listComments` | pages `/issues/{n}/comments?per_page=100[&since=]` | pages `P/issues/{n}/notes?sort=asc&order_by=created_at&per_page=100`; `system` notes dropped; `updated_at >= since` filtered here | `updated_at >= since` | core/mirror/sync.ts:36; core/forge/writer.ts:79 |
| `get_pull_request` | `Forge.getPullRequest` | GET `/pulls/{n}`; mapping GH 4 | GET `P/merge_requests/{n}`; mapping `pr()` GL 2.3 | head sha of an open PR follows its branch; unknown is `NotFound` | core/forge/merge-pending.ts:19; core/forge/branch-update.ts:15; core/mirror/pulls.ts:83,132; core/mirror/item.ts:24; core/forge/writer.ts:99 |
| `list_open_pull_requests` | `Forge.listOpenPullRequests` | GET `/pulls?state=open&sort=updated&direction=desc&per_page=&page=` | GET `P/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=&page=` | `updated_at` desc, then number desc | core/mirror/pulls.ts:112,138 |
| `list_checks` | `Forge.listChecks` | pages `/commits/{sha}/check-runs?filter=latest&per_page=100` key `check_runs`, then GET `/commits/{sha}/status?per_page=100` (one page); runs first; mapping GH 4 | GET `P/pipelines?sha=&per_page=1`; none is `[]`; pages `…/jobs?per_page=100`, `…/bridges?per_page=100`; synthetic `pipeline` check, GL 3.3 | what `set_checks` gave, else `[]` | core/mirror/pulls.ts:33,66; core/releases/state.ts:65 |
| `list_tags` | `Forge.listTags` | pages `/tags?per_page=100` | pages `P/repository/tags?per_page=100` | release tags, then loose tags | app/(app)/lib/retro-start.ts:29; core/readiness/release-facts.ts:135; core/releases/state.ts:46; core/insights/range.ts:66 |
| `tag_sha` | `Forge.tagSha` | GET `/commits/{enc(tag)}` `.sha`; 404, 422 `None` | GET `P/repository/tags/{enc(tag)}` `.commit.id`; 404 `None` | sha of the tag's release, else of the loose tag | core/releases/state.ts:37 |
| `list_releases` | `Forge.listReleases` | GET `/releases?per_page=30`; drafts dropped; sha of each by GET `/commits/{enc(tag)}`, 404 drops the release | GET `P/releases?per_page=30` (upcoming releases stay in, GL gotcha 5) | published, newest first | core/readiness/release-facts.ts:134; core/releases/state.ts:45 |
| `release_by_tag` | `Forge.releaseByTag` | GET `/releases/tags/{enc(tag)}`; 404 or draft `None`; then the sha as above | GET `P/releases/{enc(tag)}`; 404 `None` | published release of the tag | core/insights/range.ts:50 |
| `latest_deployment` | `Forge.latestDeployment` | GET `/deployments?environment={enc}&per_page=1`; none `None`; GET `/deployments/{id}/statuses?per_page=1`; `success`, `failure`, `error`=failure, else pending; url `environment_url` | GET `P/deployments?environment=&order_by=created_at&sort=desc&per_page=1`; sha `deployable.commit.id` else `sha`; `success`, `failed`/`canceled`=failure, else pending; url `environment.external_url` | what `set_deployment` gave | core/mirror/pulls.ts:38; core/releases/run.ts:123,140,151; core/readiness/release-facts.ts:127; core/releases/state.ts:59,60 |
| `commit_endpoint` | `Forge.commitEndpoint` | no forge call: `probe::commit` (section 6) | same | what `set_commit_endpoint` gave, default false | core/mirror/pulls.ts:53; core/readiness/release-facts.ts:129; core/releases/run.ts:153 |

### 2.2 `ForgeWrite`

| Rust | TS origin | GitHub | GitLab | Fake | Callers |
|---|---|---|---|---|---|
| `create_issue` | `TicketSource.create` | POST `/issues {title, body, labels}`, then `get_issue` | POST `P/issues {title, description, labels: 'a,b'}`, then `get_issue` | author = option `user` (default `fake`); number from the repository counter shared with PRs | core/forge/writer.ts:150 |
| `comment_on_issue` | `TicketSource.comment` | POST `/issues/{n}/comments {body}` | POST `P/issues/{n}/notes {body}` | id `{issue}-{count}`, author = `acting_as` | core/forge/writer.ts:67,82,90,159 |
| `update_issue_comment` | `TicketSource.updateComment` | PATCH `/issues/comments/{id} {body}` idem. | PUT `P/issues/{n}/notes/{id} {body}` idem. | unknown comment is `NotFound` | core/forge/writer.ts:68 |
| `add_labels` | `TicketSource.addLabels` | POST `/issues/{n}/labels {labels}` idem. | PUT `P/issues/{n} {add_labels: 'a,b'}` idem. | no duplicates | core/forge/writer.ts:50 |
| `remove_labels` | `TicketSource.removeLabels` | per label DELETE `/issues/{n}/labels/{enc(label)}` idem.; 404 ignored | PUT `P/issues/{n} {remove_labels: 'a,b'}` idem. | absent label ignored | core/forge/writer.ts:51 |
| `close_issue` | `TicketSource.close` | PATCH `/issues/{n} {state:'closed', state_reason}` idem. | PUT `P/issues/{n} {state_event:'close', add_labels:'bauherr:close-reason:{reason}'}` | closed, reason, `closed_at` | core/forge/writer.ts:165 |
| `reopen_issue` | `TicketSource.reopen` | PATCH `/issues/{n} {state:'open'}` idem. | GET issue; PUT `{state_event:'reopen'` only when closed`, remove_labels:` the three reason labels`}` | open, reason and `closed_at` cleared | core/forge/writer.ts:173 |
| `add_sub_issue(parent, child)` | `TicketSource.addSubTicket` | GET `/issues/{child}` `.id`; POST `/issues/{parent}/sub_issues {sub_issue_id}` | GET parent, GET child; child has a parent: `Rejected` 422 `Sub issue may only have one parent`; PUT child description with `Parent: #{parent}` | same refusal; both must exist | core/relations/forge-ops.ts:7 |
| `remove_sub_issue(parent, child)` | `TicketSource.removeSubTicket` | GET child `.id`; DELETE `/issues/{parent}/sub_issue {sub_issue_id}` (body on DELETE) | parent cleared when it equals `parent`; PUT always | cleared when equal | core/relations/forge-ops.ts:10 |
| `add_blocked_by(number, blocker)` | `TicketSource.addBlockedBy` | GET `/issues/{blocker}` `.id`; POST `/issues/{n}/dependencies/blocked_by {issue_id}` | GET blocker; already there: `Rejected` 422 `already blocked`; PUT description | same refusal; blocker must exist | core/relations/forge-ops.ts:7 |
| `remove_blocked_by(number, blocker)` | `TicketSource.removeBlockedBy` | GET blocker `.id`; DELETE `/issues/{n}/dependencies/blocked_by/{id}` | block without it; PUT | no-op when absent | core/relations/forge-ops.ts:10 |
| `open_pull_request` | `Forge.openPullRequest` | POST `/pulls {title, body, head, base}` | POST `P/merge_requests {title, description, source_branch, target_branch}` | url `https://github.com/{repo}/pull/{n}`; head sha of the head branch; author = `acting_as`; `closes` parsed | core/forge/writer.ts:126 (from jobs/runner/plan.ts:92) |
| `review_pull_request` | `Forge.reviewPullRequest` (`comments: []`) | POST `/pulls/{n}/reviews {event:'COMMENT', body, comments: []}`; id = review id; both times = `submitted_at` | POST `P/merge_requests/{n}/notes {body}` | comment on the PR, id = next sequence number | core/forge/writer.ts:137 |
| `retarget_pull_request` | `Forge.retargetPullRequest` | PATCH `/pulls/{n} {base}` idem. | PUT `P/merge_requests/{n} {target_branch}` idem. | open only, else `Rejected` `PR n is {state}` | core/forge/branch-update.ts:17 |
| `mark_pull_request_ready` | `Forge.markPullRequestReady` | GET `/pulls/{n}` `.node_id`; POST `/graphql` mutation `markPullRequestReadyForReview(input:{pullRequestId})` | GET MR; strip `^\s*(\[draft\]\|\(draft\)\|draft:)\s*` (i) from the title; PUT `{title}` only when changed | `draft = false` | core/forge/writer.ts:103 |
| `merge_pull_request` | `Forge.mergePullRequest({method:'squash', expectSha})` | PUT `/pulls/{n}/merge {merge_method:'squash', sha}` (not idem.); returns `.sha`; 405, 409, 422 through `into_merge_refusal` | GL 3.4 steps 1 to 3: GET MR (merged: no PUT), GET `P` `squash_option`, PUT `…/merge {squash: option != 'never', sha}`, then GET MR after 500, 1000, 2000, 4000, 8000, 15000 ms while open; still open: `MergePending`; no merge sha: `Unexpected`; 405, 409, 422 through `into_merge_refusal` | `MergeRefused`: `PR n is {state}`, `Pull Request is still a draft`, `merge commit cannot be cleanly created` (mergeable false), `PR n head moved`. Else merged with sha `merge{seq}`; the base branch files do not change | core/forge/writer.ts:105 |
| `merge_into_branch` | `Forge.mergeIntoBranch` | POST `/merges {base: branch, head: head_sha, commit_message: 'bauherr train: merge {sha[0..7]}'}` idem.; 201 `.sha`; 204: GET `/git/ref/heads/{encodePath(branch)}` `.object.sha`; 409 `Conflict` | temporary MR, GL 3.5 (uses private `is_ancestor`, `create_branch`, `delete_branch`, `close_merge_request`) | GL spec 2.5 `mergeIntoBranch` | core/forge/branch-update.ts:20 |
| `draft_release` | `Forge.draftRelease` | GET `/releases?per_page=100`, known tag returns it; else POST `/git/refs {ref:'refs/tags/{tag}', sha}` (422 = exists), POST `/releases {tag_name, target_commitish, name, body, draft:true}`; sha = `tag_sha(tag)` else `sha` | `release_by_tag` known returns it; POST `P/repository/tags {tag_name, ref}` (400 already exists ignored); POST `P/releases {tag_name, ref, name, description, released_at: now + 365 d}`; `draft: true` | release of the tag returned if any (draft too); else loose tag removed, draft added | core/forge/release-writes.ts:19 |
| `publish_release` | `Forge.publishRelease` | PATCH `/releases/{id} {draft:false, body, make_latest:'true'}` idem., then the sha by tag (tag gone: `Unexpected`) | PUT `P/releases/{enc(id)} {description, released_at: now}` idem. | by id; unknown `NotFound` | core/forge/release-writes.ts:23 |
| `start_deploy` | `Forge.startDeploy` | POST `/actions/workflows/{enc(last path segment)}/dispatches {ref, inputs}` | POST `P/pipeline {ref, variables: [{key, value}]}` | appended to `deploy_starts` | core/forge/release-writes.ts:27 |

### 2.3 Errors

`ForgeError::from_status` words every non-2xx answer `{GitHub|GitLab} {METHOD} {path} -> {status}: {first 300 chars}`
(`core/views/failures.ts:7` parses stored reasons with `^(GitHub|GitLab) [A-Z]+ \S+ -> \d+: `).

| Variant | From | Server use |
|---|---|---|
| `RateLimited { status, reset_at }` | kit, wait > 300 s | hold until `reset_at` (limits.ts:90) |
| `Transient { status }` | 5xx; network error or timeout (`status: None`, text `{host} request timed out after {n}s`) | outage hold 2 min (limits.ts:91); merge settle (merge-pending.ts:9); relation link retry (relations/forge-link.ts:11) |
| `MergeRefused { reason, status }` | 405, 409, 422 of the merge PUT; the fake's refusals | `isFixableRefusal` and "merge already in progress" read the text |
| `MergePending` | GitLab merge accepted, not finished | see open issues |
| `NotFound`, `Unauthorized` (401, 403 without rate limit), `Rejected` (other 4xx), `Unexpected` | `from_status`; decode failure, GraphQL `errors` (`GitHub GraphQL: a; b`), cross-origin `Link` | failed run or failed sync |

The git transport half of TS `isForgeOutage` (`error: 5\d\d`, `HTTP 5\d\d`, `Could not resolve host`,
`Connection (reset|timed out)`) classifies git CLI output and moves to the server.

## 3. Dropped

Evidence command, 0 hits each unless a caller is named:
`grep -rnE "\.<name>\(" apps/server/src packages/runner/src packages/cli/src` without `apps/server/src/lib/fake-forge.ts`
(the e2e seed). `packages/runner` and `packages/cli` do not import the adapters at all.

| TS member | Hits | Note |
|---|---|---|
| `Forge.linkLabel`, `linkLabel()` | 0 | the UI builds the label from `record.source.forge` |
| `Forge.listBranches` | 0 | |
| `Forge.createBranch` | 0 | seed and 19 test calls: fake method; GitLab keeps a private one for `merge_into_branch` |
| `Forge.listPullRequests` | 0 | 3 test calls: fake method `pull_requests` |
| `Forge.listMergedPullRequests` | 0 | |
| `Forge.closePullRequest` | 0 | 2 test calls: fake method; GitLab private |
| `Forge.commentOnPullRequest` | 0 | |
| `Forge.listReviewThreads`, `resolveReviewThread` | 0 | with them 2 of the GitHub GraphQL calls |
| `Forge.listPullRequestComments` | 0 | 5 test calls: fake method `pull_request_comments` |
| `Forge.listPullRequestFiles` | 0 | |
| `Forge.compare` | 0 | the one `.compare(` hit is `Intl.Collator` in data-table-sort.ts:19 |
| `Forge.rerunFailed` | 0 | with it `Check.id`, `runId`, `output` |
| `Forge.queueSupport`, `enqueuePullRequest`, `dequeuePullRequest`, `isQueued` | 0 | with them `NotQueueableError` and 3 GraphQL queries |
| `Forge.resetBranch`, `deleteBranch` | 0 | GitLab `delete_branch` stays private |
| `Forge.putFile` | 0 | with it `Conflict` and `getFile().sha` |
| `Forge.findRelease`, `createRelease`, `updateRelease`, `latestRelease`, `listCommits` | 0 | |
| `Forge.isAncestor` | 0 | GitLab private |
| `Forge.webhooks`, `Webhooks` | 0 | the server verifies signatures itself (`core/hooks/verify.ts`) |
| `Backend.capabilities` | 0 | every `.capabilities` hit is the connection's JSON column |
| `TicketSource.update` | 0 | `lib/forge.ts` `forgeOf`, its only holder, has no caller |
| `TicketSource.labelEvents` | 0 | |
| `TicketSource.claim` | 0 | 3 test calls: fake method `assign` |
| `TicketSource.release`, `unassign` | 0 | |
| `TicketSource.listSubTickets`, `frontier`, `addLink` | 0 | |

Dropped parameters and fields (no read in `apps/server/src`):
`mergePullRequest` `method` and `deleteBranch` with `branchDeleteError` (writer.ts:105 passes `{method:'squash', expectSha}`
only; the GitHub driver then needs no GET before the PUT), `reviewPullRequest` `comments` (writer.ts:137 passes `[]`),
`list` `labels` and other states, `poll().next`, `NewTicket.author`, `Ticket.id` (= number), `Ticket.links`,
`TicketSummary.assignee`, `PullRequest.behind`, `headRepo`, `baseRepo`, `Repository.private`, `Release.name`,
`Release.prerelease`. Kept though only tests read it: `Issue.close_reason`, `Release.draft`.

## 4. Fake (`fake::FakeForge`, cargo feature `fake`)

`FakeForge::new(FakeOptions { user, users, trusted, bots, wall_clock })`, shared as `Arc<FakeForge>`, state behind one
mutex, every hook takes `&self`. Native relations only: `native: false` has no use in `apps/` (grep 0).
Clock: `2026-01-01T00:00:00Z` plus one second per event, one counter for all repositories; `wall_clock` (the e2e seed sets
`fake.now`) uses real time. Sequence: `sha{n}`, `merge{n}`, PR comment ids, release ids share one counter. A repository
appears on first use with branch `main` at a fresh sha. `trusted: None` trusts everyone.

Hooks the server tests and the e2e seed use (hits in `apps/server/tests`, `e2e`, `scripts`, `src/lib/fake-forge.ts`):

| Hook | Hits | Behaviour |
|---|---|---|
| `commit(repo, branch, path, content) -> sha` | 81 | writes the file, new sha with snapshot; PRs of that head lose `mergeable` and are touched |
| `set_checks(repo, sha, Vec<Check>)` | 28 | |
| `acting_as(login)` | 26 | author of comments and pull requests from then on |
| `create_branch(repo, name, from: Option<&str>)` | 20 | copies files and sha; `no branch`, `branch exists` are `Rejected` |
| `set_deployment(repo, environment, Option<Deployment>)` | 9 | |
| `deploy_starts(repo) -> Vec<DeployStart>` | 8 | |
| `set_commit_endpoint(repo, bool)` | 6 | |
| `add_release(repo, tag, sha, body, created_at: Option<_>)` | 6 | published; `created_at` defaults to now |
| `releases(repo) -> Vec<Release>` | 5 | insertion order, drafts included (TS `fake.listReleases`) |
| `add_tag(repo, tag, sha: Option<&str>)` | 5 | loose tag |
| `set_commit_date(repo, sha, at)` | 5 | |
| `pull_request_comments(repo, number) -> Vec<Comment>` | 5 | |
| `hide_ticket(repo, number, hidden)` | 4 | hidden: `get_issue` is `NotFound`, lists and polls skip it |
| `set_mergeable(repo, number, Option<bool>)` | 3 | touches the PR |
| `set_branch_protected(repo, Option<bool>)` | 3 | |
| `pull_requests(repo) -> Vec<PullRequest>` | 3 | every state |
| `assign(repo, number, login)` | 3 | login must be in `users`, else `Rejected` 422 |
| `merge(repo, number) -> sha` | 2 | merged without any check, as a person would |
| `close_pull_request(repo, number)` | 2 | only when open |
| `set_required_checks(repo, Vec<String>)` | 2 | |
| `set_can_write(repo, bool)` | 2 | |
| `create_issue_as(repo, author, NewIssue)` | 1 | TS `create({author})` |
| `issues(repo) -> Vec<Issue>` | 1 | every state, for the e2e route `api/fake-forge` |

New hooks that replace bun `spyOn` on the fake (31 uses in `apps/server/tests`, plus 3 overwritten methods in
releases-page.test.ts:81 and 2 wrapped readers in forge-limits.test.ts:40,74):

| Hook | Replaces |
|---|---|
| `fail(Failure { op, error, repo: Option, number: Option, times: Option<u32>, after_effect: bool })` | `mockRejectedValueOnce` (`times: Some(1)`), `mockRejectedValue` (`None`), per-argument `mockImplementation` (`repo`, `number`), "did it, then answered 502" (`after_effect`, merge-transient.test.ts:73, relations-forge-link.test.ts:21) |
| `clear_failures()` | `mockRestore` |
| `calls() -> Vec<Call { op, repo, key: Option<String> }>` | `mock.calls` (`key` = number, sha or path), and the e2e call counter `forgeCalls()` |
| `set_budget(Option<Budget>)` | the `Http` stub in forge-limits.test.ts:109 |

`Op` is one variant per trait method. A `Failure` is checked at the start of the method; `ForgeError` is `Clone` for it.
Not ported, no caller in `apps/`: `failNext`, `setAncestors`, `setQueueSupport`, `advanceQueue`, `setPullRequest`,
`setBehind`, `setRerunChecks`, `reruns`, `reviews`, `setCommits` (seed only; `listCommits` is dropped), `nextNumber`,
`isTrusted`, `isBot` (internal).

## 5. HTTP kit (`http/`)

One kit for both drivers. Numbers are those of GH spec 3.1, 3.2 and GL spec 3.1.

| Rule | Value |
|---|---|
| Request timeout | 30 000 ms whole request; timeout error text `{host} request timed out after {n}s`, `Transient { status: None }`. The server overrides: 10 000 ms and 0 retries (verify, `user_exists`), 3000 ms and 0 retries (repository list) |
| Retries | `max_retries` 3, so at most 4 sends |
| Backoff | `round(min(30 000, 500 * 2^attempt) * (0.5 + random / 2))` ms: 250 to 500, 500 to 1000, 1000 to 2000, cap 30 000 |
| Rate limited | status 429, or 403 with a `retry-after` header or `x-ratelimit-remaining: 0`. A plain 403 is final |
| Rate-limit wait | `retry-after` seconds * 1000 when numeric; else `x-ratelimit-reset` or `ratelimit-reset` (epoch s): `max(0, reset * 1000 - now) + 1000`; else 60 000 |
| Wait cap | 300 000 ms. Rate limited and wait above it: `ForgeError::rate_limited`, `reset_at = now + wait`, for any method, whatever the attempt |
| Retried | rate limit: any method. 5xx: only idempotent calls, wait = `retry-after` * 1000 else backoff; a 5xx wait above the cap makes the answer final. Network error or timeout: only idempotent calls, after backoff |
| Idempotent | GET, HEAD, and the writes marked "idem." in section 2 (GH gotcha 14). Never: POST issue, comment, review, ref, release, sub-issue, dependency; PUT merge; dispatch; GraphQL mutations |
| Final answer | no delay rule applies, or `attempt >= max_retries`: non-2xx goes through `ForgeError::from_status` |
| Budget | on every answer with `(x-)ratelimit-remaining` and `(x-)ratelimit-limit`, when `x-ratelimit-resource` is `core` or absent: `{limit, remaining, reset_at (epoch s), observed_at}` under the connection's key |
| ETag cache | GitHub only. GET without body; stored when the answer has `etag` and a `json` content type and the body is at most 1 000 000 chars. Key: first 16 hex of sha256(token), accept, url. Limits: 2000 entries, 32 000 000 chars in total; insertion order, a refresh moves the entry to the end, oldest evicted while `entries >= 2000` or `chars + new > 32 000 000`. Sent as `if-none-match`; 304 is answered as 200 with the stored body and the stored `content-type` and `link` |
| Pagination | `per_page=100`; follow `Link` `<([^>]+)>;\s*rel="next"`; no page cap; a next URL on another origin than the base is `Unexpected` and is not requested |
| Bodies | JSON; `content-type: application/json` only with a body; DELETE may carry one; 204 and an empty 200 body are "no value" |
| GitHub headers | `authorization: Bearer {token}`, `accept: application/vnd.github+json`, `x-github-api-version: 2022-11-28`, `user-agent: bauherr`; base `https://api.github.com` or `config.apiUrl` |
| GitLab headers | `private-token`, `accept: application/json`, `user-agent: bauherr`; base `{origin without trailing /}/api/v4`, default `https://gitlab.com` |
| GitHub App token | JWT RS256 `{iat: now - 60, exp: iat + 540, iss: app id}`; POST `{base}/app/installations/{id}/access_tokens`, no retry; reused while `expires_at - 300 s > now` |
| GitLab trust | author trusted = `GET P/members/all/{user id}` `access_level >= 20`, 404 false, remembered per (project, user) for the life of the client |
| Encoding | `enc` = `encodeURIComponent` (everything but `A-Za-z0-9-_.!~*'()`); `encodePath` = `enc` per `/` segment |

Signatures the drivers code against (owner: implementer A; nothing global, the server builds one `Shared`):

```rust
pub struct Shared;                      // ETag cache and budgets; Shared::default()
pub struct Options { pub timeout: Duration, pub max_retries: u32, pub budget_key: Option<String>, pub seams: Seams }
pub struct Seams { pub sleep: SleepFn, pub random: fn() -> f64, pub now: fn() -> DateTime<Utc> }
#[async_trait]
pub trait Dialect: Send + Sync {        // one per driver
    fn kind(&self) -> ForgeKind;
    fn base(&self) -> &str;
    fn etag(&self) -> bool;
    async fn headers(&self) -> Result<Vec<(&'static str, String)>>;
}
pub struct Call;                        // Call::get(path) | post(path, json) | put | patch | delete(path); .body(json) .idempotent() .accept(mime)
pub struct Answer { pub status: u16, pub link: Option<String>, pub body: String }
impl Http {
    pub fn new(dialect: Arc<dyn Dialect>, shared: Arc<Shared>, options: Options) -> Self;
    pub async fn send(&self, call: Call) -> Result<Answer>;
    pub async fn json<T: DeserializeOwned>(&self, call: Call) -> Result<T>;
    pub async fn pages<T: DeserializeOwned>(&self, path: &str, key: Option<&str>) -> Result<Vec<T>>;
    pub fn budget(&self) -> Option<Budget>;
}
```

Retry tests inject `Seams` (sleeps recorded, `random` fixed) against `wiremock`; no paused tokio clock with real sockets.
Wire structs are private per driver, every field `#[serde(default)]`, `Option` only where null differs from a value
(`mergeable`); a missing field never fails a read, as in TS.

## 6. Crate layout

| File | Content | Owner |
|---|---|---|
| `Cargo.toml`, `src/lib.rs` | deps, `mod` lines, re-exports of `port::*`, `types::*`; feature `fake` | scaffold |
| `src/types.rs`, `src/port.rs` | this step | done |
| `src/text.rs` | `closing_issues(&str) -> Vec<i64>` (GH 3.4 regex, ascending unique); `Relations { parent, blocked_by, links }`, `parse_relations(&str) -> (String, Relations)`, `render_relations(&str, &Relations) -> String` (GL 3.2) | A |
| `src/probe.rs` | `commit(url, sha) -> bool`: https only; host not matching `^(localhost\|.*\.local\|.*\.internal\|\[.*\]\|\d+\.\d+\.\d+\.\d+\|[^.]*)$` (i); paths `''`, `/api/health`, `/health`, `/api/version`, `/version`; 5000 ms each; no redirects; 2xx body contains `sha[0..7]` | A |
| `src/http/mod.rs`, `retry.rs`, `etag.rs`, `budget.rs` | section 5 | A |
| `src/github/mod.rs` | `Github::new(GithubConfig { api_url, auth, options }, Arc<Shared>)`, both trait impls as one-line delegations | A |
| `src/github/auth.rs` | `Auth::{Pat, App}`, `Auth::token()` (public: the server uses it as the git credential) | A |
| `src/github/issues.rs`, `pulls.rs`, `repo.rs`, `releases.rs`, `wire.rs` | calls and mappers | A |
| `src/gitlab/mod.rs` | `Gitlab::new(GitlabConfig { base_url, token, options }, Arc<Shared>)`, trait impls | B |
| `src/gitlab/issues.rs`, `pulls.rs`, `merge.rs`, `repo.rs`, `releases.rs`, `wire.rs` | calls and mappers; `merge.rs` = GL 3.4, 3.5 | B |
| `src/fake/mod.rs` | `FakeForge`, `FakeOptions`, trait impls | C |
| `src/fake/state.rs`, `issues.rs`, `pulls.rs`, `repo.rs`, `releases.rs`, `hooks.rs` | state and behaviour; `hooks.rs` = section 4 | C |
| `tests/kit_*.rs`, `tests/github_*.rs` | wiremock tests of GH spec 8 | A |
| `tests/gitlab_*.rs`, `tests/fixtures/gitlab/*.json` | GL spec 8, fixtures copied verbatim | B |
| `tests/fake.rs` | GL spec 8 "Fake" for the kept surface | C |

A lands `text.rs` and the `http/mod.rs` signatures first; B needs both, C needs `text::closing_issues` only.

Outside the crate: webhook HMAC (`server`), stage labels and `planStageLabels` (`core`), the git outage text rule
(`server`), `forge_limits` persistence and holds (`server::forge_io::limits`).
