# Spec: adapters-github (packages/adapters: shared contract + GitHub driver)

Root: `packages/adapters` (`@bauherr/adapters`, ESM, bun test). Source dir `src/`, tests `test/`. Paths below relative to it.

## 1. Purpose and inventory

Purpose: one `Backend` contract (`Forge` + `TicketSource`) over a git forge; GitHub driver speaks REST v3 (+ GraphQL for 5 operations) with retry, ETag cache, rate-limit budget and PAT/App auth. No DB access, no Payload/Next coupling inside the package; state is process-global in-memory only (ETag cache, budget map).

In scope (read completely):

| File | Lines | Role |
|---|---|---|
| src/contracts.ts | 291 | Types + `Forge`/`TicketSource`/`Backend`/`Webhooks` interfaces, `Conflict`, `NotQueueableError`, `MergePendingError`, `linkLabel` |
| src/github.ts | 138 | `Http` class: raw/json/paginate, ETag cache, headers, timeout |
| src/github-api.ts | 12 | `GithubApi extends Http` (pure pass-through overrides) |
| src/github-auth.ts | 61 | `GithubAuth`, `patAuth`, `appAuth` (JWT -> installation token) |
| src/github-backend.ts | 54 | `GithubBackend`, `GithubForge`, `githubWebhooks` |
| src/github-error.ts | 10 | `GithubError(status, method, path, detail)` |
| src/github-forge-base.ts | 204 | repos, branches, refs, files, trees, compare, protection, `graphql()` |
| src/github-pulls.ts | 176 | PRs, reviews, threads, merge, checks |
| src/github-merge-queue.ts | 48 | queue support/enqueue/dequeue (GraphQL + merge-async) |
| src/github-releases.ts | 163 | releases, tags, deployments, deploy dispatch, probe |
| src/github-tickets.ts | 192 | `GithubTickets` (issues as `TicketSource`) |
| src/github-mappers.ts | 119 | wire -> contract mappers |
| src/forge-fields.ts | 75 | shared field mappers (github + gitlab halves) |
| src/retry.ts | 149 | `sendWithRetry`, backoff, `ForgeRateLimited`, budget map, outage classifier |
| src/http.ts | 19 | `timedFetch`, `FORGE_TIMEOUT_MS` |
| src/wire.ts | 16 | untyped-JSON accessors (`wire,text,list,field,get,num,flag,...`) |
| src/body-convention.ts | 38 | relations block in issue body |
| src/closing-issues.ts | 11 | `closingIssues(description)` |
| src/stage.ts | 21 | stage/close-reason label helpers |
| src/release-probe.ts | 28 | `probeCommit` (HTTPS version-path probe) |
| src/index.ts | 13 | barrel |
| package.json, README.md, tsconfig*.json, .gitignore | 28/15/8/5/3 | README mentions Planka (`planka.ts` does NOT exist: stale) |
| test/*github*, unit-*, timeout, contract.ts, helpers.ts, facts, release-reads, basics | see s8 | |

Out of scope here (exist in the package, not read as scope; note for the designer): gitlab*.ts (gitlab.ts, gitlab-api.ts, gitlab-backend.ts, gitlab-forge-base.ts, gitlab-mappers.ts, gitlab-merge-requests.ts, gitlab-merge-train.ts, gitlab-releases.ts, gitlab-tickets.ts), fake*.ts (fake.ts 273, fake-state.ts, fake-forge-*.ts, fake-tickets.ts: in-memory `FakeBackend`, test double and e2e double), test/gitlab*.test.ts, test/fake.test.ts, test/mirror.test.ts, test/fixtures/gitlab/*. `forge-fields.ts`, `retry.ts`, `http.ts`, `contracts.ts`, `wire.ts`, `body-convention.ts`, `closing-issues.ts` are shared with GitLab. `FakeBackend` must be re-implemented in Rust as the test double (server tests depend on it heavily: ~60 test files import `@bauherr/adapters`).

## 2. Public surface

### 2.1 Who consumes what (apps/server)

- `apps/server/src/lib/adapters.ts`: `backendFor(connection, limits)` builds `GithubBackend`/`GitlabBackend`; `appAuth`, `patAuth`; `verifyForge`: PAT -> `tickets('').whoami()` (GET /user); App -> `forge.listRepositories()` must be non-empty. `gitToken()` -> `appAuth(...).token()` (for git clone/push) or the PAT secret. App auth instances cached per `connectionId:appId:installationId:sha256(secret)`.
- `core/forge/limits.ts`: `budgetOf(String(connectionId))`, `ForgeRateLimited` (`.resetAt`), `isForgeOutage`.
- `core/forge/reader.ts` `ReadForge` = Pick of: `listOpenPullRequests, getPullRequest, getBranch, listChecks, getRepository, requiredChecks, isBranchProtected, fileExists, getFile, countIssueForms, listFiles, listTags, releaseByTag, listReleases, tagSha, getCommitDate, latestDeployment, commitEndpoint, canWrite`; `ReadTickets` = `list, get, poll, listComments`.
- `core/forge/writer.ts`: `getPullRequest, markPullRequestReady, mergePullRequest({method:'squash',expectSha}), openPullRequest, reviewPullRequest(comments: [])`; tickets: `comment, create, addLabels, removeLabels, close, reopen, updateComment, addSubTicket, removeSubTicket, addBlockedBy, removeBlockedBy`.
- `core/forge/branch-update.ts`: `getPullRequest, getRepository, retargetPullRequest, getBranch, mergeIntoBranch`.
- `core/forge/release-writes.ts`: `draftRelease, publishRelease, startDeploy`. `core/releases/state.ts`: `getCommitDate`. `lib/forge.ts`: `backend.tickets(repo)`. `core/mirror/{pulls,sync,map,facts}.ts`, `core/relations/*`: readers/ticket ops above.
- Webhook verification is NOT done by the adapter: `core/hooks/verify.ts` re-implements HMAC (`verifyGithub`).
- `mirror/map.ts` maps `TicketSummary`/`PullRequest` fields (`authorTrusted, authorIsBot, mergeSha, closes, ...`) into DB rows.

### 2.2 Types (contracts.ts), field-exact

`RepoRef = string "owner/name"`. `TicketState 'open'|'closed'`. `CloseReason 'completed'|'not_planned'|'duplicate'`.
`Capabilities {attachments, nativeSubTickets, nativeBlocking, webhooks}: boolean`. GitHub = `false,true,true,true`.
`TicketSummary {id:string(issue number), number, url, title, state, labels:string[], assignee:string|null, assignees:string[], updatedAt, createdAt, closedAt?, author, authorTrusted, authorIsBot, body?}`.
`Ticket = TicketSummary + {body:string, parent:string|null, blockedBy:string[], links:string[], closeReason?: CloseReason|null}`.
`Comment {id, author, body, createdAt, updatedAt}`. `InlineComment {path,line,body}`. `ReviewThread {id,body,resolved}`.
`ListOptions {state?: TicketState|'all', labels?}`. `NewTicket {title, body?, labels?, author?}` (`author` never read by GitHub). `LabelEvent {label, action:'labeled'|'unlabeled', actor:string|null, at}`.
`Repository {fullName, defaultBranch, private, url}`. `Branch {name, sha}`.
`PullRequest {number,url,title,body,state:'open'|'closed'|'merged',head,base,headSha,headRepo,baseRepo,draft,author,authorTrusted,authorIsBot,createdAt,updatedAt,closedAt?,labels,assignees,closes:number[],mergeable?,behind?,mergeSha?}`.
`PullRequestFile {filename,status,additions,deletions}`. `Check {id?,name,status,conclusion:string|null,startedAt?,url?,runId?,output?}`. `NewPullRequest {title,body?,head,base}`.
`Release {prerelease?,draft?,id,tag,sha,name,body,url,createdAt?}`. `Deployment {sha,url:string|null,state:'success'|'failure'|'pending'}`.
Errors: `Conflict` (putFile), `NotQueueableError`, `MergePendingError` (GitHub never throws it; GitLab only), `GithubError(status)`, `ForgeRateLimited(forge,status,method,path,waitMs){status,resetAt}`.
`linkLabel(kind,number)`: github -> `Open pull request #N on GitHub`; gitlab -> `Open merge request !N on GitLab`; else `Open merge request`.

### 2.3 `Http` (github.ts) and options

`GithubOptions {auth, baseUrl?='https://api.github.com', fetch?, timeoutMs?=30000, sleep?, maxRetries?=3, random?, budgetKey?}`.
- `raw(method,path,body?,accept='application/vnd.github+json',opts{idempotent?})` -> Response. URL = path if starts with `http` else base+path.
- `json<T>(method,path,body?,opts?)` -> parsed JSON; HTTP 204 -> `undefined` (a 200 with empty body throws on `res.json()`).
- `paginate(path, pick?)` -> follows `Link: <url>; rel="next"` (regex `<([^>]+)>;\s*rel="next"`), concatenates `pick(page)` or the page array. No page cap.
- `authKind` getter.
- Request headers: `authorization: Bearer <token>`, `accept`, `x-github-api-version: 2022-11-28`, `user-agent: bauherr`, `content-type: application/json` only if body !== undefined, `if-none-match` when cached etag; fetch `cache:'no-store'`. Token fetched per request via `auth.token()`.
- Idempotent default: GET/HEAD only. Writes opt in with `IDEMPOTENT`.

### 2.4 Auth (github-auth.ts)

- `patAuth(token)`: `{kind:'pat', token()}`.
- `appAuth({appId, installationId, privateKeyPem, baseUrl?, fetch?, timeoutMs?, now?})`: `kind:'app'`. JWT RS256: header `{alg:'RS256',typ:'JWT'}`, claims `{iat: floor(now/1000)-60, exp: iat+540, iss: String(appId)}`, base64url, RSA-SHA256 PKCS#1 v1.5 signature (Node accepts PKCS1 or PKCS8 PEM). `POST {base}/app/installations/{installationId}/access_tokens` with headers `authorization: Bearer <jwt>`, `accept: application/vnd.github+json`, `user-agent: bauherr`, no body, via `timedFetch`. Non-2xx -> `GithubError(status,'POST','access_tokens',text)`. Response `{token, expires_at}`; cached in closure; reused while `expiresAt - 300_000 > now()`. No single-flight (concurrent callers each mint). No retry on this call.

### 2.5 Forge: repositories, refs, files (github-forge-base.ts)

`encodePath` = split on `/`, `encodeURIComponent` each segment. `enc` = `encodeURIComponent`.

| Method | Calls | Result / rules |
|---|---|---|
| listRepositories | App: paginate `/installation/repositories?per_page=100` pick `.repositories`; PAT: paginate `/user/repos?per_page=100` | map `githubRepository` {full_name, default_branch, private===true, html_url} |
| getRepository | GET `/repos/{repo}` | mapped |
| listBranches | paginate `/repos/{repo}/branches?per_page=100` | `{name, commit.sha}` |
| getBranch | GET `/repos/{repo}/branches/{encodePath(name)}` | 404 -> `null`; returns `{name, sha: commit.sha}` |
| createBranch(repo,name,from?) | base = from ?? repo.defaultBranch (extra GET); GET `/git/ref/heads/{base}` (base NOT path-encoded); POST `/git/refs {ref:'refs/heads/'+name, sha}` | not idempotent; existing ref -> 422 GithubError propagates |
| resetBranch | PATCH `/git/refs/heads/{encodePath}` `{sha,force:true}` (idempotent); on GithubError 404 or 422 -> POST `/git/refs {ref:'refs/heads/'+branch, sha}` | other errors propagate |
| deleteBranch | DELETE `/git/refs/heads/{encodePath}` (idempotent) | 404/422 swallowed |
| mergeIntoBranch(repo,branch,headSha) | POST `/merges {base:branch, head:headSha, commit_message:'bauherr train: merge '+headSha[0..7]}` (idempotent) | 201 -> `{sha: body.sha}`; 204 (body undefined) -> GET `/git/ref/heads/{encodePath(branch)}` -> `{sha: object.sha}`; GithubError 409 -> `{conflict:true}`; else throw |
| isBranchProtected | GET `/branches/{encodePath}` | `.protected === true` (never returns null on GitHub; contract allows `boolean\|null`) |
| requiredChecks | GET `/rules/branches/{encodePath}`; 403 whose message matches `/Upgrade to GitHub/` -> return `[]` (other 403 throws); then GET `/branches/{encodePath}` | union of rule contexts (`type==='required_status_checks'` -> `parameters.required_status_checks[].context`) and `protection.required_status_checks.contexts`; protection first, dedupe, drop `''` |
| fileExists(repo,path,ref) | `raw GET /contents/{encodePath(path)}?ref={enc(ref)}` | 404 -> false |
| countIssueForms | GET `/contents/.github/ISSUE_TEMPLATE?ref=` | 404 -> 0; counts entries `type==='file'` with name matching `/^(?!config\.ya?ml$).+\.ya?ml$/` |
| listFiles(repo,ref?) | GET `/commits/{enc(ref ?? defaultBranch)}` (note enc encodes `/`); GET `/git/trees/{commit.tree.sha}?recursive=1` | `{commit: c.sha, paths: blobs only, truncated: tree.truncated===true}` |
| getFile(repo,path,ref?) | GET `/contents/{path}[?ref=]`; if `encoding==='base64'` use `content`, else (files > 1 MB, `encoding:'none'`) GET `/git/blobs/{sha}` -> `content` | decodes base64 (Node `Buffer` base64 ignores newlines) as UTF-8; `{content, sha}`; no 404 mapping (throws) |
| putFile(repo,{branch,path,content,message,expectSha?}) | if `expectSha === ''`: GET `/contents/{path}?ref=branch`; exists -> throw `Conflict(path+' exists')`, 404 -> continue. PUT `/contents/{path}` `{message, content: base64, branch, sha?}` (sha only if truthy) | GithubError 409/422 -> `Conflict(message)`; returns `{sha: content.sha}`; not idempotent |
| getCommitDate | GET `/commits/{sha}` | `commit.committer.date` |
| compare(base,head) | `raw GET /compare/{enc(base)}...{enc(head)}` accept `application/vnd.github.diff` | response text (unified diff); not cached (non-json content-type) |
| isAncestor(base,head) | GET `/compare/{enc(base)}...{enc(head)}?per_page=1` | true iff `status` in `ahead`,`identical` |
| canWrite | GET `/repos/{repo}` | `permissions.push === true` |

`graphql(query, variables)`: POST `/graphql {query, variables}`; idempotent iff query text has no `\bmutation\b`; any `errors[]` -> `Error('GitHub GraphQL: '+messages.join('; '))`; returns `data`.

### 2.6 Forge: pull requests (github-pulls.ts)

| Method | Calls | Rules |
|---|---|---|
| openPullRequest | POST `/pulls {title, body ?? '', head, base}` | mapped `githubPull` |
| getPullRequest | GET `/pulls/{n}` | |
| listPullRequests(repo,state='open',head?) | paginate `/pulls?state={state}&per_page=100[&head={enc(owner:head)}]` | head filter prefixes `owner:` taken from repo |
| listOpenPullRequests(repo,page,perPage) | GET `/pulls?state=open&sort=updated&direction=desc&per_page&page` | single page |
| listMergedPullRequests(repo,limit) | up to 5 pages of `state=closed&sort=updated&direction=desc&per_page=100`, keep `state==='merged'`, stop when batch<100 or enough | |
| closePullRequest | PATCH `/pulls/{n} {state:'closed'}` idempotent | |
| commentOnPullRequest | POST `/issues/{n}/comments {body}` | |
| reviewPullRequest | POST `/pulls/{n}/reviews {event:'COMMENT', body, comments:[{path,line,side:'RIGHT',body}]}` | Comment id = raw review id (no prefix), createdAt=updatedAt=`submitted_at` |
| listReviewThreads | GraphQL `reviewThreads(first:100){nodes{id isResolved comments(first:1){nodes{body}}}}` | no pagination beyond 100 threads |
| resolveReviewThread(_,_,threadId) | GraphQL mutation `resolveReviewThread(input:{threadId})` | repo/number ignored |
| listPullRequestComments | paginate `/issues/{n}/comments?per_page=100` mapped + paginate `/pulls/{n}/reviews?per_page=100` filtered to non-empty body, id `review-{id}` | issue comments first, then reviews; inline (line) comments NOT included |
| listPullRequestFiles | paginate `/pulls/{n}/files?per_page=100` | `{filename,status,additions,deletions}` |
| retargetPullRequest | PATCH `/pulls/{n} {base}` idempotent | |
| markPullRequestReady | GET `/pulls/{n}` for `node_id`; GraphQL mutation `markPullRequestReadyForReview(input:{pullRequestId})` | |
| mergePullRequest(repo,n,{method:'squash',deleteBranch?,expectSha?}) | (1) GET PR; (2) PUT `/pulls/{n}/merge {merge_method, sha?}` (not idempotent; errors propagate: 405/409 etc.); mergeSha = `response.sha`; (3) if `deleteBranch` and `headRepo.toLowerCase()===baseRepo.toLowerCase()`: paginate open PRs with `base={enc(head)}` and `retargetPullRequest(n, p.base)` each; any failure -> return `{mergeSha, branchDeleteError:'kept {head}: retargeting stacked PRs failed: {msg}'}` WITHOUT deleting; else DELETE `/git/refs/heads/{encodePath(head)}` idempotent, 404/422 ignored, other error -> `branchDeleteError=msg` | never throws after the merge succeeded; fork heads never deleted; result `{mergeSha, branchDeleteError?}` |
| listChecks(repo,sha) | paginate `/commits/{sha}/check-runs?filter=latest&per_page=100` pick `.check_runs`; GET `/commits/{sha}/status?per_page=100` (single page) | check runs first, then commit statuses |
| rerunFailed(repo,checks) | distinct `runId`s; POST `/actions/runs/{id}/rerun-failed-jobs` in parallel (`Promise.all`, no idempotent flag) | returns `runs.length > 0` |

### 2.7 Merge queue (github-merge-queue.ts)

- `queueSupport(repo)`: GET repo (defaultBranch) then GraphQL `repository(owner,name){mergeQueue(branch:$b){id}}`; true iff non-null.
- `enqueuePullRequest(repo,n,{expectSha})`: GET PR; `merged` -> `{state:'merged', mergeSha?}` with no write; else PUT `/pulls/{n}/merge-async {merge_action:'merge_queue', sha: expectSha}`; GithubError 400 or 405 -> `NotQueueableError(message)`; 409 -> treated as already queued; others rethrown; returns `{state:'queued'}`.
- `isQueued`: GraphQL `pullRequest(number){mergeQueueEntry{id}}` non-null.
- `dequeuePullRequest`: if not queued return; else GET PR `node_id` + GraphQL mutation `dequeuePullRequest(input:{id})`.
- Repo split: `repo.split('/')` -> owner, name.

### 2.8 Releases, tags, deploys (github-releases.ts)

`releaseOf(repo, rel)`: GET `/commits/{enc(tag_name)}` -> `.sha`; 404 -> null (tag gone). Release `{id: String(id), tag, sha, name: name ?? tag, body, url: html_url, prerelease: !!, createdAt: created_at}`. Published = `!draft`.

| Method | Behaviour |
|---|---|
| findRelease(repo,{sha}) | GET `/releases?per_page=30`, published only, in API order (newest first); for each: `releaseOf`; skip null; if `rel.sha !== sha`: GET compare `{sha}...{rel.sha}`; `status!=='ahead'` -> break; else found = rel (keeps overwriting; ends with OLDEST release that contains sha) |
| releaseByTag | GET `/releases/tags/{enc(tag)}`; 404 -> null; draft -> null; else `releaseOf` |
| listReleases | GET `/releases?per_page=30`, published, `releaseOf` each sequentially, drop null |
| createRelease | GET `/releases?per_page=100`; if a draft with same tag_name: PATCH `/releases/{id}` fields+`draft:false` (idempotent) else POST `/releases` `{tag_name,target_commitish:sha,name,body,prerelease}`; returns object built from args (+ `body` from response) |
| draftRelease(repo,{tag,sha,name,body}) | GET `/releases?per_page=100`, find by `tag_name` (draft or published); if none: POST `/git/refs {ref:'refs/tags/'+tag, sha}` (422 swallowed = tag exists) then POST `/releases {tag_name,target_commitish:sha,name,body,draft:true}`; sha reported = `tagSha(tag) ?? sha` (existing tag on older commit wins); returns release + `draft` flag |
| publishRelease(repo,id,{body}) | PATCH `/releases/{id} {draft:false, body, make_latest:'true'}` idempotent; then `releaseOf` (non-null asserted `!`; tag 404 would return null and violate type) |
| updateRelease | PATCH body only, then `releaseOf` |
| latestRelease | GET `/releases/latest`; 404 -> null; `releaseOf` |
| startDeploy(repo,{workflow,ref,inputs}) | file = last path segment of workflow; POST `/actions/workflows/{enc(file)}/dispatches {ref, inputs}` (expects 204) |
| listTags | paginate `/tags?per_page=100` -> names |
| tagSha | GET `/commits/{enc(tag)}` -> sha; 404/422 -> null |
| listCommits({from?,to}) | from: GET `/compare/{from}...{to}` `.commits` reversed (newest first), NO pagination (max 250 commits per GitHub); else GET `/commits?sha={to}&per_page=100`; -> `{sha, message}` |
| latestDeployment(repo,env) | GET `/deployments?environment={enc}&per_page=1`; none -> null; GET `/deployments/{id}/statuses?per_page=1`; state map `success->success, failure->failure, error->failure, other/none->pending`; `url = status.environment_url` or null |
| commitEndpoint(_repo,{url,sha}) | `probeCommit(globalThis.fetch, ...)` (does NOT use the forge Http, no auth) |

`probeCommit`: base URL must parse, protocol `https:`, hostname must NOT match `^(localhost|.*\.local|.*\.internal|\[.*\]|\d+\.\d+\.\d+\.\d+|[^.]*)$` (case-insens: blocks localhost, .local, .internal, IPv6 literal, IPv4, dotless hosts). Tries paths `''`, `/api/health`, `/health`, `/api/version`, `/version` (resolved against base URL, so absolute paths drop base path), each with `AbortSignal.timeout(5000)`, `redirect:'error'`; true if response ok and body contains `sha.slice(0,7)`. SSRF guard: port must be reproduced; hostnames resolving to private IPs and IPv6 shorthand are NOT blocked (see s9).

### 2.9 Webhooks (github-backend.ts) `githubWebhooks(http)`

- `register(repo,{url,secret,events})`: POST `/repos/{repo}/hooks {name:'web', active:true, events, config:{url, content_type:'json', secret}}` -> `{id: String(id)}`. No callers in apps (s7).
- `verify(rawBody, signature, secret)`: false if signature falsy; expected `sha256=`+hex HMAC-SHA256; length check then constant-time compare. Duplicated by `apps/server/src/core/hooks/verify.ts`.

### 2.10 TicketSource (github-tickets.ts)

`p = '/repos/'+repo`; id = issue number string. `repo` may be `''` (verify uses `tickets('').whoami()`).

| Method | Calls | Rules |
|---|---|---|
| list(opts) | paginate `/issues?state=open|closed|all (default open)&per_page=100[&labels=a,b]` | drop items with `pull_request`; adds `body` |
| get(id) | parallel: GET `/issues/{id}`; paginate `/issues/{id}/dependencies/blocked_by?per_page=100` | body = `parseRelations(body).body`; parent = native `parent_issue_url` if its repo part equals this repo (case-insens suffix match on `/repos/o/r`) -> last URL segment; blockedBy = unique(same-repo native blockers' numbers (any state) ++ body-block `Blocked by:` ids); links = body-block `Link:` values; closeReason = null if open else `state_reason` string else `'completed'` |
| poll(cursor) | paginate `/issues?state=all&sort=updated&direction=asc&per_page=100[&since=]` | since = `new Date(cursor).toISOString()` with `.mmm` stripped; PRs filtered; `next = last change.updatedAt ?? cursor`; `since` is inclusive, so last item repeats (at-least-once). Cursor without TZ is parsed in server-local time (gotcha) |
| create | POST `/issues {title, body ?? '', labels ?? []}` then `get(number)` | `author` ignored |
| update(id,{title?,body?}) | PATCH `/issues/{id}` patch as given, idempotent | |
| comment | POST `/issues/{id}/comments {body}` | |
| updateComment(_,commentId,body) | PATCH `/issues/comments/{commentId}` idempotent | issue id unused |
| listComments(id,since?) | paginate `/issues/{id}/comments?per_page=100[&since=]` | since normalised as in poll |
| addLabels | POST `/issues/{id}/labels {labels}` idempotent | |
| removeLabels | sequential DELETE `/issues/{id}/labels/{enc(label)}` idempotent; 404 ignored | |
| claim(id,assignee) | POST `/issues/{id}/assignees {assignees:[assignee]}` idempotent; if response assignees lack login (case-insens) -> `Error('claim failed: {assignee} not assigned to #{id}')` with `.status=422` | GitHub silently drops unknown/non-collaborator logins with 201 |
| release(id) | GET issue; DELETE `/issues/{id}/assignees` JSON body `{assignees}` if any | |
| unassign(id,list) | same DELETE if list non-empty | |
| userExists | GET `/users/{enc(login)}`; 404 -> false | |
| labelEvents | paginate `/issues/{id}/events?per_page=100`; keep `event` in labeled/unlabeled with `label` | `{label.name, action, actor: actor.login|null, at: created_at}`; oldest first |
| whoami | App -> `null`; PAT -> GET `/user` `.login` | |
| close(id,reason) | PATCH `{state:'closed', state_reason: reason}` idempotent | no close-reason label (contract: label present iff `!nativeSubTickets`) |
| reopen | PATCH `{state:'open'}` idempotent | |
| addSubTicket(parent,child) | GET child issue (numeric global `id`); POST `/issues/{parent}/sub_issues {sub_issue_id}` | contract: second parent for the same child must reject (GitHub 422) |
| removeSubTicket | GET child id; DELETE `/issues/{parent}/sub_issue {sub_issue_id}` (singular path, body) | |
| listSubTickets | paginate `/issues/{p}/sub_issues?per_page=100` -> summaries | |
| addBlockedBy(id,blocker) | GET blocker global id; POST `/issues/{id}/dependencies/blocked_by {issue_id}` | |
| removeBlockedBy | GET blocker global id; DELETE `/issues/{id}/dependencies/blocked_by/{globalId}` | |
| addLink(id,url) | GET issue body; `parseRelations`; push url (no dedupe); PATCH body = `renderRelations(rawBody, relations)` idempotent | read-modify-write, racy |
| frontier(parent) | `listSubTickets` filter `state==='open'`; for each, paginate its blockers; keep if NO blocker with `state==='open'` (blockers of any repo count) | |

## 3. State machines and invariants

### 3.1 Request pipeline (per `Http.raw`)
1. token = `await auth.token()`.
2. If `GET` and no body: cache key = `sha256(token)[0..16 hex] + ' ' + accept + ' ' + url`; lookup entry `{etag, body, headers}`.
3. `sendWithRetry` loop, `attempt=0..`: `send()` (timedFetch, 30 s abort; error message `"{host} request timed out after {n}s"`).
   - send throws: rethrow unless `attempt < maxRetries && idempotent && isNetworkError`; then `sleep(backoff(attempt))`, continue.
   - response: `noteBudget`; `delay = rateLimited ? {wait: rateLimitWait, limited:true} : (status>=500 && idempotent) ? {wait: retry-after*1000 ?? backoff, limited:false} : null`.
   - if `limited && wait > 300_000` -> throw `ForgeRateLimited` (any method, ignores attempt count).
   - if `delay===null || wait>MAX_WAIT || attempt >= maxRetries` -> return response as final; else cancel body, sleep, retry.
4. `settle`: 304 with cached entry -> synthetic 200 with cached body + kept headers (`content-type`,`link`); not ok -> `GithubError(status,method,path,bodyText)` (message `GitHub {method} {path} -> {status}: {first 300 chars}`); ok & cacheable -> `remember`.

Constants: `FORGE_TIMEOUT_MS=30_000`, `MAX_WAIT_MS=300_000`, `MAX_BACKOFF_MS=30_000`, default `maxRetries=3` (so up to 4 sends), `CACHE_LIMIT=2000` entries, `CACHE_BODY_LIMIT=1_000_000` chars per body, `CACHE_BYTES_LIMIT=32_000_000` chars total (counts `string.length`, not bytes), `KEPT_HEADERS=['content-type','link']`.

Rate-limited = status 429, or 403 with `retry-after` header present OR `x-ratelimit-remaining === '0'`. A plain 403 is NOT retried (thrown at once). Wait = `retry-after` seconds*1000 if header numeric; else if `x-ratelimit-reset`/`ratelimit-reset` (epoch s): `max(0, reset*1000 - now) + 1000`; else 60_000.
Backoff: `round(min(30000, 500*2^attempt) * (0.5 + random()/2))` -> attempt 0: 250-500 ms, 1: 500-1000, 2: 1000-2000.
5xx retried only if idempotent (GET/HEAD or `{idempotent:true}`); 429/403-rate-limit retried for ANY method (call was refused). 5xx `retry-after` honoured (no cap check beyond MAX_WAIT: `tooLong` returns response as final for non-limited).

Network error predicate: not carrying numeric `.status`, and (`TypeError('fetch failed')` OR `cause.code` matches `/ECONNRESET|ECONNREFUSED|ETIMEDOUT|ENOTFOUND|EAI_AGAIN|EPIPE|UND_ERR/` OR message matches `/request timed out after/`).
Outage predicate `isForgeOutage(e)`: Error with `status>=500` OR network error OR message matches `/error: 5\d\d\b|HTTP 5\d\d\b|Could not resolve host|Connection (reset|timed out)/i` (also covers git CLI output).

Budget: `Map<budgetKey, {limit, remaining, resetAt|null, observedAt}>`, set on every response that has `(x-)ratelimit-remaining` and `-limit` and `x-ratelimit-resource` is `core` or absent (search/graphql resources ignored); reset header epoch seconds -> Date. `budgetOf(key)` read by server `core/forge/limits.ts` (LOW_BUDGET=0.2, OUTAGE_PAUSE_MS=120000, LOW_BUDGET_POLL_MS=300000 are server-side constants).

### 3.2 ETag cache
- Only GET without body; only responses with `etag` and content-type containing `json`; body <= 1,000,000; insertion order eviction (re-insert on refresh moves to the end): evict oldest while `size >= 2000 || cachedBytes + len > 32,000,000`.
- Key includes token hash, so tokens never share entries. Per-process, module-global, shared by all `Http` instances (test: second `Http` instance reuses the first's entry).
- Purpose: 304 does not count against GitHub primary rate limit.

### 3.3 Merge-train / PR lifecycle ordering (as used by server)
- Merge: `getPullRequest` (headRepo/base) -> PUT merge pinned with `sha: expectSha` -> retarget stacked PRs (open PRs whose `base == merged head`) to the merged PR's base -> delete branch. Retarget must precede delete (deleting a base closes dependent PRs). Any retarget failure keeps the branch and reports `branchDeleteError`.
- `draftRelease` then `publishRelease` then `startDeploy`: tag created by draftRelease (ref `refs/tags/{tag}` at `sha`), tag 422 means exists; reported `sha` is the tag's actual commit.
- `putFile` optimistic locking: `expectSha` omitted = blind write/overwrite attempt (GitHub rejects without sha when file exists: 422 -> Conflict); `''` = create-only; sha = update-if-unchanged.
- `setStage` (stage.ts): add new stage label first, then remove stale `bauherr:stage:*` labels (never leave none); idempotent if already present. `stageOf(labels, order)`: names after prefix; if >1 known in `order`, the one with greatest index wins; else first label name (even if unknown) or null.

### 3.4 Constants (labels and markers)
`bauherr:stage:<name>`, `bauherr:approved:plan` (`APPROVED_PLAN`), `bauherr:close-reason:<reason>`; relations block `<!-- bauherr:relations -->` ... `<!-- /bauherr:relations -->` at END of body (regex `\n*START([\s\S]*?)END\s*$`), line grammar `^\s*(Parent|Blocked by|Link):\s*(.+?)\s*$`, `#` stripped for Parent and Blocked by (links kept verbatim); render = `{cleanBody}\n\n{START}\n{lines}\n{END}` (no block when empty; re-render replaces any existing block). GitHub reads only `blockedBy` and `links` from the block (parent is native only).
Closing keywords regex: `(?<![\w/#-])(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?):?\s+#(\d+)(?!\w)` flags `gi`; same-repo `#N` only (no `owner/repo#N`, no URLs); result ascending, unique.
Deployment state map: `success->success`, `failure->failure`, `error->failure`, anything else -> `pending`.
Trusted associations: `OWNER, MEMBER, COLLABORATOR`. Bot: `user.type === 'Bot'`.

## 4. Persisted data

None in this package (no DB, no filesystem). In-memory only: ETag cache (s3.2), budget map (s3.1), App token cache per `appAuth` instance. Data the server persists from adapter output (mirror, owned by another area): `TicketSummary`/`PullRequest` fields incl. `author_trusted`, `author_is_bot`, `closes`, `mergeSha`; `connections.forge_limits` JSON `{limit, remaining, resetAt, observedAt, pausedUntil, pauseReason}` written by server from `budgetOf`. Wire fields consumed: see mappers below.

Mapper rules (github-mappers.ts, forge-fields.ts), missing/typed-wrong fields degrade to `''`/0/false/null (never throw):
- issue summary: id=`String(number)`, state `'closed'`->closed else open, labels = string or `.name`, assignee = `assignee.login|null`, assignees logins, createdAt/updatedAt raw strings, closedAt only if string.
- PR: state `merged` if `merged_at` truthy, else closed/open by `state`; head/base `ref`, `headSha=head.sha`, `headRepo/baseRepo = repo.full_name` (`''` if repo deleted/fork gone), draft `!!draft`, `closes = closingIssues(body)`; `mergeable`: false if `mergeable===false` or `mergeable_state==='dirty'`; true if `mergeable===true`; else absent (GitHub computes lazily; `null` first read); `behind:true` iff `mergeable_state==='behind'`; `mergeSha` iff `merge_commit_sha && merged_at`.
- Comment: id `String(id)`, author `user.login`, `updatedAt = updated_at || created_at`.
- Check run: `id, name, status, conclusion|null, startedAt (started_at), url (html_url, omitted if ''), runId = /actions/runs/(\d+) from html_url (omitted if NaN/0), output = output.text (NOT summary), omitted if ''`. Commit status: `{name: context, status: pending?'in_progress':'completed', conclusion: pending?null: success?'success':'failure', startedAt: created_at}` (no id/url/output; `error` -> failure).
- Repository: `private` via `=== true`.

## 5. Config

| Source | Key | Default / use |
|---|---|---|
| GithubOptions | `baseUrl` | `https://api.github.com` (server: `connection.config.apiUrl`, GHES) |
| | `timeoutMs` | 30000 |
| | `maxRetries` | 3 |
| | `budgetKey` | `String(connection.id)` |
| | `sleep`, `random`, `fetch` | injectable (tests; server passes `limits.fetch`/`timeoutMs`/`maxRetries`) |
| AppAuthOptions | `appId`, `installationId`, `privateKeyPem`, `baseUrl`, `now` | connection.config.appId/installationId strings; secret = PEM |
| Env (live tests only) | `GITHUB_TOKEN` | required by test/github.test.ts (throws at import if unset) |
| Env (server, not adapter) | `BAUHERR_E2E_FAKE_FORGE=1` | swaps in `FakeBackend` |

Hard-coded: API version header `2022-11-28`, user-agent `bauherr`, `per_page=100` (30 for releases listing in findRelease/listReleases), probe paths/timeout 5 s, merge commit message `bauherr train: merge <7 chars>`. Test repos: `getbauherr/sandbox` (write), `getbauherr/bauherr` (read-only, uses tag `v0.4.0`, issue #1 sub-tickets).
Dev deps: bun test, TypeScript 5.9, Node >= 24.

## 6. Coupling to replace

| Used | Rust replacement notes |
|---|---|
| `fetch`/`Response`/`AbortSignal.timeout`/`Request` (WHATWG) | `reqwest` (rustls); per-request timeout 30 s; body must be re-readable for cache (`clone().text()`) |
| `node:crypto` `createSign RSA-SHA256`, `createHmac`, `timingSafeEqual`, `createHash sha256` | `jsonwebtoken`/`rsa`+`sha2`, `hmac`, `subtle`; accept PKCS#1 and PKCS#8 PEM |
| `Buffer` base64 encode/decode, base64url | `base64` crate; decode must tolerate `\n` in GitHub content |
| Module-global `Map` caches | `OnceLock<Mutex<..>>` or shared `Arc` in app state; keep key = token-hash+accept+url; LRU not required (insertion order) |
| `sleep`/`random`/`now` injection | trait or closure params for tests; use tokio time pause in tests |
| `bun:test` | `wiremock`/`httpmock` replace the `fetch` stub pattern; tests assert method, path+query, JSON body, call order |
| apps/server (Payload) | Server calls `backendFor(connection)`; Rust: `GithubBackend::new(opts)` from `connections` row (kind, secret, config.apiUrl/appId/installationId); map `budgetOf` to a shared registry the DB writer reads. Error classes must stay inspectable: status code, `ForgeRateLimited.resetAt`, `NotQueueable`, `Conflict`, outage classification |
| Dynamic JSON via `wire()` helpers | `serde_json::Value` + helper accessors, or typed structs with `#[serde(default)]` tolerance (current code tolerates any missing field) |
| Error strings matched by callers/tests | `GitHub {METHOD} {path} -> {status}: {detail<=300}`; `GitHub GraphQL: ...`; `... request timed out after {s}s` (regexes in tests: `/api\.github\.com request timed out/`, `/Resource not accessible/`, `/500/`, `/403/`) |
| Duck-typed `.status` on arbitrary Error (`claim` throws `Object.assign(Error, {status:422})`) | enum error with status accessor |

Who calls whom inside the package: `GithubBackend` -> `GithubApi`(Http) -> `sendWithRetry`/`timedFetch`; class chain `GithubForgeBase <- GithubPulls <- GithubMergeQueue <- GithubReleases <- GithubForge` (inheritance used only to split files; port as modules/traits with one struct); `GithubTickets` separate; mappers + `forge-fields` pure; `closingIssues` used by `forge-fields`.

## 7. Reduce candidates

Evidence method: grep across `apps/`, `packages/`, excluding `packages/adapters` and node_modules (callers listed = outside the package; tests inside the package excluded).

| Item | Evidence | Conf. |
|---|---|---|
| `Forge` methods with no non-test caller: `listBranches, listPullRequests, listMergedPullRequests, closePullRequest, commentOnPullRequest, listReviewThreads, resolveReviewThread, listPullRequestComments, listPullRequestFiles, compare, rerunFailed, queueSupport, enqueuePullRequest, dequeuePullRequest, isQueued, resetBranch, deleteBranch, putFile, isAncestor, findRelease, createRelease, updateRelease, latestRelease, listCommits` | 0 hits in apps/server/src, cli, runner (merge-queue, GraphQL review threads, release find/create, putFile all unused; docs/parked/review-pipeline.md, releases.md, merge-train-and-overlap.md are "parked" features) | high (verify `listPullRequests`/`compare`/`listPullRequestComments` in the e2e/fake before cutting) |
| Merge queue: `queueSupport, enqueue/dequeue/isQueued`, `NotQueueableError`, the 3 GraphQL queries | no callers; docs/parked | high |
| Review-thread GraphQL (`listReviewThreads`, `resolveReviewThread`) and `reviewPullRequest` `comments[]` (server always passes `[]`) | no callers / `comments: []` | high / medium |
| `githubWebhooks` (`register`, `verify`), `Webhooks` interface, `Forge.webhooks?` | server verifies itself (`core/hooks/verify.ts`); `register` 0 callers; `capabilities.webhooks` never read (`capabilities.*` read only as stored JSON on connection, not from Backend) | high |
| `Capabilities` (Backend.capabilities) | no `backend.capabilities` reads in server | medium |
| `stage.ts` (`stageLabel, stageOf, setStage, closeReasonLabel, APPROVED_PLAN`) | 0 non-adapter callers; only contract tests + planka docs | high |
| `body-convention.ts` for GitHub | native sub-issues/blocked-by exist; only `addLink`/`links` (0 callers: `addLink` unused) and body-block `blockedBy` fallback remain; relations block exists for Planka (adapter does not exist) | medium (keep only if forge-without-native-relations needed) |
| TicketSource: `frontier, labelEvents, addLink, listSubTickets, unassign, release, claim, userExists(1 caller: settings action), whoami(1: verifyForge)` | `frontier/labelEvents/addLink/listSubTickets/unassign` 0 callers (only docs/parked) | high; `claim/release`: check server (0 grep hits for `.claim(`/`.release(` on tickets) -> medium |
| `Ticket.parent` usage on GitHub | `get` still computes it; server relations use `addSubTicket`/`removeSubTicket`; mirror reads? (check `mirror/map.ts`) | low |
| `GithubApi` class (github-api.ts) | overrides only call `super` with identical signature; makes `json`/`paginate` public-in-subclass; no extra behaviour | high |
| `isForgeOutage` GIT_OUTAGE regex branch | matches git CLI stderr, not an adapter concern (used by runner/server for git errors) | medium: move to server |
| `releaseOf` per-release `/commits/{tag}` round trip for every release (N+1, `listReleases` up to 30 calls) | only `releaseByTag`/`listReleases`/`draftRelease` used; consider `/git/ref/tags` or only compute sha on demand | low |
| `listFiles` `truncated` field, `listOpenPullRequests` pagination duplicate of `listPullRequests` | both used (mirror) | keep |
| `forge-fields.ts` GitLab halves, `README.md` Planka section, `package.json` `test:planka`-style claims | `planka.ts` absent; README documents nonexistent `PlankaTicketSource` | high (docs only) |
| `NewTicket.author`, `PullRequest.behind`, `PullRequestFile.additions/deletions`, `Release.prerelease/createdAt` | check `mirror/map.ts` and UI before keeping; `author` never read by driver | low |
| `MergePendingError` | thrown only by GitLab; server `core/forge/merge-pending.ts` handles it | keep (cross-forge) |

## 8. Tests (checklist the port must keep)

Unit tests with stubbed `fetch` (no network) in `test/`:

- unit-basics.test.ts (292): relations block render/parse/strip/replace/empty removes block; stage helpers (label strings, later stage wins, `setStage` add-before-remove with failing add keeps old); ETag: If-None-Match on repeat GET, 304 answered from stored body keeping `link` header, cache refreshed on new etag, per-token isolation, writes never conditioned, byte cap evicts oldest (40 x 900 kB, `/0` evicted, `/39` kept); 429/403 + Retry-After backoff (sleeps `[2000,5000]`); plain 403 no retry; maxRetries bound (2 -> 3 calls); Link rel=next pagination; poll request shape (null cursor: no `since`; `state=all&sort=updated&direction=asc`; PRs filtered; `next` = last issue updatedAt; cursor normalised to `...Z` w/o ms); webhook verify (valid/tampered/wrong secret/missing/short); `appAuth` (RS256 JWT header/claims `iss`, `exp-iat <= 600`, signature verifies, token cached until 5 min before expiry: 30 min reuse, 56 min refresh, URL `https://api.github.com/app/installations/7/access_tokens`); `reopen` PATCH `{state:'open'}`.
- unit-retry.test.ts (131): 502 then success sleeps `[500]` (random=1); backoff `[500,1000,2000]`, `random=0 -> 250`, cap 30000; 503 honours Retry-After 7 -> 7000; network error bounded by maxRetries (3 calls with maxRetries 2); non-idempotent POST not retried on 502 or network error; idempotent PATCH retried on 504 + network error (3 calls); rate-limited POST retried (429, retry-after 3 -> 3000); `x-ratelimit-remaining:0` with reset +1 h -> `ForgeRateLimited`, `resetAt ~= reset*1000+1000`, one call; `budgetOf('conn-1')` limit 5000 / remaining 812 / resetAt 1_900_000_000_000; GitLab variants (503 read, 429 write, sleeps `[500,2000]`); `isForgeOutage` true for 502 status, ECONNRESET fetch failed, git `error: 503` text; false for 404 and unrelated text.
- timeout.test.ts (35): GitHub request, App token request and GitLab reject with `api.github.com request timed out` / `request timed out` / `gitlab.com request timed out` when fetch hangs (timeoutMs 20).
- unit-github-queue.test.ts (266): `queueSupport` true/false with GraphQL variables `{o,n,b:'trunk'}` (default branch fetched first); GraphQL `errors` -> rejects with message; `requiredChecks` reads rules (`/rules/branches/main`), `[]` on 403 "Upgrade to GitHub...", rethrows other 403 (secondary rate limit); enqueue PUT body `{merge_action:'merge_queue', sha:'h'}`, 409 -> queued, 400/405 -> `NotQueueableError`, 500 rethrown; merged PR -> `{state:'merged', mergeSha}` w/o PUT; `isQueued`; `dequeue` only mutates when queued (variables `{id:'PR_1'}`); `resetBranch` PATCH `{sha,force:true}` / 422 -> POST refs / 500 rethrown; `deleteBranch` path `/git/refs/heads/bauherr/9-epic` (slashes unencoded), 422 ignored, 500 rethrown; `mergeIntoBranch` 201 -> sha, 204 -> tip via GET ref, 409 -> `{conflict:true}`, 500 rethrown, body `commit_message: 'bauherr train: merge h1'`; link labels for github/gitlab/fake/null.
- unit-github-pulls.test.ts (197): review POST shape (`event:'COMMENT'`, `side:'RIGHT'`, id `'9'`), listPullRequestComments drops empty-body reviews; review threads GraphQL list + resolve variables; `markPullRequestReady` (GET pull, POST /graphql, `node_id`); merge: call order `GET pull, PUT merge, GET pulls?base=head, DELETE ref`, PUT body `{merge_method:'squash', sha:'h'}`; stacked PRs 8,9 PATCHed `{base:'main'}` before DELETE; retarget 422 -> branch kept, `branchDeleteError` matches `/kept bauherr\/7.*retargeting/`; fork head never deleted; delete 500 -> `branchDeleteError` /500/ ; 404 ignored; `mergeable` mapping (false, dirty -> false, true, null -> undefined).
- unit-github-files.test.ts (123): `listFiles` URLs (`/commits/feat%2Fx`, `/git/trees/t1?recursive=1`), blobs only, truncated; `getFile` per-segment encoding (`dir%20x/a%23b.md?ref=c1`), base64 UTF-8 decode, >1 MB blob fallback; `putFile` body `{message, content(b64), branch, sha}`; 409/422 -> `Conflict`, 500 passes; `expectSha ''` pre-check GET `?ref=b`, exists -> Conflict (only GET made), 404 -> PUT without `sha`.
- unit-github-checks.test.ts (109): check runs + statuses merge (order, field mapping, `pending -> in_progress`), `output.text` only; `rerunFailed` dedupes run id 77 once, `[]`/no runId -> false and no call.
- unit-github-releases.test.ts (104): `isAncestor` ahead/identical true, behind/diverged false, path `/repos/o/r/compare/base1...head1`; `listReleases` drops drafts and 404-tag releases and does not request drafts' commits; `releaseByTag` makes exactly tag + commit requests, 404/draft -> null with only the tag request.
- unit-github-relations.test.ts (53): remove sub-issue/blocked-by use global id (GET issue then DELETE `.../sub_issue {sub_issue_id:777}` and `.../blocked_by/777`); foreign-repo parent and foreign blocker ignored (`blockedBy ['6']`, parent `'7'`).
- unit-release-write.test.ts (126): `draftRelease` POSTs `git/refs` then `releases {draft:true}` once; known release -> no writes; publish PATCH `{draft:false, body:'notes', make_latest:'true'}`; dispatch path `/actions/workflows/production.yml/dispatches` body `{ref, inputs}`; existing tag on older commit (422) reports `OLD`; (GitLab/fake equivalents in same file, other scope).
- unit-release-reads.test.ts (71): `latestDeployment` (url from newest status; none -> null; no status -> `{url:null,state:'pending'}`), `canWrite` push true/false, `probeCommit` (finds 7-char sha; refuses http, localhost, 10.0.0.1, dotless host: zero fetch calls).
- facts.test.ts (96): `isBranchProtected`, `requiredChecks` dedupe/union order `['check','e2e','lint']`, `fileExists`, `countIssueForms` (yml+yaml, skip config.yml, md, dirs; 404 -> 0).
- helpers.ts / contract.ts (314): `contractSuite` shared by github (live), gitlab (live), fake: create/get round trip (`updatedAt` matches `^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$`, `number == Number(id)`), list filters by state+labels, comments, labels add/remove tolerate absent, label events (`labeled`,`unlabeled`, actor == `whoami()`), `setStage` exactly one stage label keeping others, claim/release, claim of unknown login rejects, close with each reason (+ no close-reason label when nativeSubTickets), sub-tickets (second parent rejected), removal, frontier, addLink without leaking block into body, poll semantics; forge: repositories, branch->PR->comment->review->files->compare->checks->`rerunFailed([])===false`, queue no-op dequeue, `putFile`/`getFile`/`listFiles` with `expectSha`.
- github.test.ts (84, live, needs `GITHUB_TOKEN`; excluded from `bun test`): read-only `getbauherr/bauherr` (frontier of #1, poll since yesterday, null cursor all, `listPullRequests` states, `tagSha('v0.4.0')` 40-hex / missing null, parent of sub-ticket) + contract suite on `getbauherr/sandbox` with cleanup of labels `bauherr:test, bauherr:a, bauherr:b, keep, bauherr:approved:plan, bauherr:stage:plan, bauherr:stage:build`.
- Server tests that exercise this surface through `FakeBackend`: apps/server/tests/core/{mirror-*, merge-*, forge-limits, release-*, readiness-release, hooks-route, runner-forge-outage, relations-*, forge-held-effects, intake-*, ...}; `tests/forge-urls.test.ts`.
- Not run in CI by default: live suites. Rust equivalent: wiremock unit tests (above) + optional `#[ignore]` live tests with `GITHUB_TOKEN`.

## 9. Gotchas and open questions

1. `since`/cursor normalisation uses `new Date(str)`: strings without offset are parsed in local time (test passes only when TZ makes it end in `Z`; it always does after `toISOString`). Decide: treat naive as UTC.
2. `getFile`/`createBranch` base ref path: `createBranch` interpolates `from` unencoded in `/git/ref/heads/{base}`, `listFiles` uses `enc(ref)` (encodes `/` as `%2F`, GitHub accepts for commits). Keep existing behaviour or normalise with `encodePath`.
3. GitHub PR `mergeable` is `null` right after push; the adapter reports `undefined`; nothing retries. Callers must tolerate.
4. `mergePullRequest` reports success even if branch deletion/retarget fails; callers read `branchDeleteError`. Merge PUT 405/409 message surfaced raw (server `merge-refusal.ts` interprets text; not read here).
5. ETag cache is global and unbounded across connections (cap 2000 entries/32 MB by string length). In Rust decide shared vs per-connection; 304 reconstruction must keep `link` for paginate.
6. `json()` fails on 200 with empty body (e.g. some DELETE/PUT endpoints return 200 empty?). GitHub returns 204 for those used; keep 204 handling and tolerate empty bodies defensively.
7. `findRelease` returns the OLDEST containing release (loop keeps overwriting; breaks at first non-ancestor). Unused: reduce rather than port.
8. `claim` verifies by response (GitHub returns 201 with unchanged assignees for unknown users); synthetic `status:422`.
9. `probeCommit` SSRF guard is regex-only on hostname (no DNS resolution check; `127.1`, IPv6 shorthand, DNS names resolving to private IPs pass; redirect disabled). Server-side use: `commitEndpoint` in release readiness. Rust: resolve + block private ranges.
10. App auth: no token-refresh single-flight, no retry; installation token expiry 1 h; GHES `baseUrl` is also used for `access_tokens` URL. `whoami()` returns `null` for App auth (server relies on `listRepositories` to verify).
11. `listChecks` combined status uses one page (`per_page=100`); `listReviewThreads` first 100 threads and first comment only; `listCommits` compare capped at 250 commits; `listReleases` 30 newest.
12. HTTP/1 `DELETE` with JSON body (assignees, sub_issue) is required by GitHub; ensure the Rust client sends bodies on DELETE.
13. `Check.output` takes `output.text` only (convention: flaky-e2e job prints JSON in text); keep.
14. Idempotency flags are per-call decisions encoded at call sites (`IDEMPOTENT`); the port should keep the same set: PATCH/DELETE on refs, labels, assignees, issue/PR updates, releases PATCH, comments PATCH, `/merges`, read-only GraphQL; NOT: POST issues/comments/reviews/refs/releases/sub_issues/dependencies, PUT merge/contents, rerun, dispatch.
15. Open questions for designer: (a) keep GitLab/fake in the same crate or split `forge` crate with `github`, `gitlab`, `fake` modules? (b) typed serde structs vs tolerant `Value` accessors (current code never fails on missing fields). (c) Is the merge queue/review thread/release-find surface really dead in the product (docs/parked) and to be dropped? (d) `Capabilities`/`Webhooks` in `Backend`: drop. (e) Should webhook HMAC verification live only in the server (current duplicate)? (f) Is Planka ticket source (README) to be dropped (no code)? (g) `budgetOf` registry: move into server state with DB persistence of `forge_limits`. (h) Retry `sleep`/`random` injection pattern for deterministic tests in Rust.
