# Spec: adapters-gitlab-fake (packages/adapters: GitLab backend, fake forge, shared kit, build/exports)

## 1. Purpose and inventory

Purpose: `Backend { capabilities, forge: Forge, tickets(repo): TicketSource }` contract with three drivers: GitHub (other spec), GitLab (REST v4, PAT), Fake (in-memory, used by all server tests and the e2e fake-forge mode).
GitLab "merge request" = contract "PullRequest"; GitLab "issue" = Ticket; relations are NOT native (stored in issue description).

| Path (packages/adapters/) | Lines | Role |
|---|---|---|
| src/contracts.ts | 291 | All shared types, `Forge`/`TicketSource`/`Backend` interfaces, `Conflict`, `NotQueueableError`, `MergePendingError`, `linkLabel` |
| src/gitlab.ts | 125 | `GitlabAuth`, `gitlabPat`, `GitlabError`, `GitlabOptions`, `GitlabHttp` (raw/json/paginate/trusted) |
| src/gitlab-api.ts | 12 | `GitlabApi extends GitlabHttp`, pure pass-through overrides |
| src/gitlab-backend.ts | 28 | `GitlabBackend` (capabilities all false), `GitlabForge` (adds linkLabel) |
| src/gitlab-forge-base.ts | 151 | repos, branches, files, compare, protection, issue-form count |
| src/gitlab-merge-requests.ts | 213 | MR mapping, MR CRUD, discussions, diffs, pipelines/checks |
| src/gitlab-merge-train.ts | 191 | merge trains, `mergeIntoBranch` (train-branch merge via temp MR), `mergePullRequest` |
| src/gitlab-releases.ts | 140 | releases, tags, commits, deployments, deploy trigger, canWrite |
| src/gitlab-tickets.ts | 218 | `GitlabTickets implements TicketSource` |
| src/gitlab-mappers.ts | 82 | issue/note/repo/check/release mappers, prerelease regexp |
| src/forge-fields.ts | 75 | shared author/date/bot/trust field mappers (GitHub and GitLab) |
| src/wire.ts | 16 | untyped-JSON accessors (`wire,text,list,field,get,num,flag,maybeText,nullableText,idText,labelName`) |
| src/http.ts | 19 | `FORGE_TIMEOUT_MS=30_000`, `Fetcher`, `timedFetch` |
| src/retry.ts | 149 | `sendWithRetry`, rate-limit, budget map, outage predicates |
| src/body-convention.ts | 38 | relations block in body: `parseRelations`/`renderRelations` |
| src/stage.ts | 21 | `stageLabel`, `closeReasonLabel`, `stageOf`, `setStage`, `APPROVED_PLAN` |
| src/closing-issues.ts | 11 | `closingIssues(description)` |
| src/release-probe.ts | 28 | `probeCommit` (public https GET probe) |
| src/fake.ts | 273 | `FakeBackend` (state owner + test-control API) |
| src/fake-state.ts | 64 | `FakeRepo`, `FakeTicket`, `FakeAccess`, `blobSha` (sha1 hex) |
| src/fake-forge.ts | 30 | composes forge from op groups; `linkLabel` = github label |
| src/fake-forge-kit.ts | 45 | shared helpers: `find` (refreshes headSha), `post`, `commentsOf`, `view` |
| src/fake-forge-{branches,files,facts,pulls,pull-lists,reviews,merges,releases,drafts}.ts | 40/59/62/62/56/38/52/62/22 | op groups |
| src/fake-tickets.ts | 250 | `FakeTickets implements TicketSource`, `native` vs body-convention mode |
| src/index.ts | 13 | barrel: contracts, stage, body-convention, fake, github, github-auth, github-backend, github-error, gitlab, gitlab-backend, http, retry, closing-issues. NOT exported: gitlab-api, gitlab-mappers, wire, forge-fields, fake-state, release-probe |
| package.json, tsconfig.json, tsconfig.test.json, .gitignore, README.md | 28/8/5/3/15 | build |
| test/ (see section 8) | ~3600 | bun tests + 13 json fixtures in test/fixtures/gitlab |

GitHub-only files (github*.ts) out of scope; README Planka section describes `planka.ts` which does NOT exist in src (stale doc).

## 2. Public surface

### 2.1 Construction
- `new GitlabBackend(o: GitlabOptions)`; `GitlabOptions { auth: GitlabAuth; baseUrl?: string (default https://gitlab.com, trailing / stripped, "/api/v4" appended); fetch?; timeoutMs? (default 30000); sleep?; maxRetries? (default 3); random?; budgetKey? }`.
- `gitlabPat(token)`: sends header `private-token`. `GitlabAuth.token(): Promise<string>`.
- `backend.tickets(repo)` returns NEW `GitlabTickets` each call (no cache); `repo` = `group/project` path, always `encodeURIComponent`-ed into `/projects/{enc}`.
- `capabilities = { attachments:false, nativeSubTickets:false, nativeBlocking:false, webhooks:false }`; `forge.webhooks` undefined.
- `new FakeBackend(opts = {native:true})`: `opts { native: boolean; user?: string; users?: string[]; trusted?: string[]; bots?: string[] }`. capabilities: nativeSubTickets=nativeBlocking=opts.native; attachments/webhooks false.
- Callers (apps/server/src/lib/adapters.ts `backendFor`): GitLab: `{auth: gitlabPat(secret), baseUrl: webOrigin(connection), budgetKey: String(connection.id), ...limits{maxRetries,timeoutMs,fetch}}`. Fake: when env `BAUHERR_E2E_FAKE_FORGE=1` (guard `assertFakeAllowed`: forbidden if NODE_ENV=production unless `BAUHERR_TEST_BUILD=1`) `backendFor` returns one shared fake built by apps/server/src/lib/fake-forge.ts (`new FakeBackend({native:true, users:['fake','e2e-admin']})`, seeds repos acme/web, acme/picker, check/app, requests/app, switch/alpha, switch/beta, ready/app, ready/wait, rel/app, acme/checks incl. 210+ filler tickets). Server also uses `verifyForge`: `tickets('').whoami()` for non-App connections (GitLab: `GET /user`).
- `webOrigin` (server, lib/connection.ts): gitlab baseUrl must be https, default https://gitlab.com, origin+path without trailing /.

### 2.2 GitlabHttp (gitlab.ts) behaviour
- URL = `path` if it starts with `http` else `base + path`.
- Headers: `private-token`, `accept: application/json`, `user-agent: bauherr`, `content-type: application/json` only when body given. `cache:'no-store'`. Body JSON.stringify.
- `idempotent` default = method in `['GET','HEAD']`; callers pass `IDEMPOTENT` (= `{idempotent:true}`) for PUT/DELETE that are safe to repeat.
- Non-2xx: `throw GitlabError(status, method, path, bodyText)`; message `GitLab {method} {path} -> {status}: {detail[0..300]}`. `GitlabError.status` is public. status 0 = synthetic (cross-origin Link, no merge sha).
- `json()` returns `undefined` on 204 else parsed JSON.
- `paginate(path)`: GET loop, concatenates arrays, next = regexp `/<([^>]+)>;\s*rel="next"/` on header `link`; refuses next URL whose origin differs from base origin: throws `GitlabError(0,'GET',path,'refusing to follow a Link to another origin: ...')` (token never sent there). Unbounded pages.
- `trusted(project, userId)`: undefined id -> false. Per-project/user memo of promise (Map never evicted, per GitlabHttp instance): `GET /projects/{enc}/members/all/{userId}` -> `access_level >= 20` (REPORTER). 404 -> false (cached). Other errors: delete cache entry, rethrow.
- Retry layer (retry.ts, shared with GitHub), see 3.1.

### 2.3 Forge ops, GitLab (all paths relative to /api/v4; `P = /projects/{enc(repo)}`)

| Forge method | GitLab calls | Result / notes |
|---|---|---|
| linkLabel({number}) | none | `Open merge request !{n} on GitLab` |
| listRepositories | paginate `/projects?membership=true&per_page=100` | map `{fullName: path_with_namespace, defaultBranch: default_branch, private: visibility==='private', url: web_url}` |
| getRepository | GET P | same mapper |
| listBranches | paginate `P/repository/branches?per_page=100` | `{name, sha: commit.id}` |
| getBranch | GET `P/repository/branches/{enc(name)}` | 404 -> null (checks `.status===404` on any error) |
| createBranch(name, from?) | (if !from: GET P for default_branch) POST `P/repository/branches?branch=&ref=` | `{name, sha}`; no JSON body, query only |
| resetBranch(branch, sha) | DELETE branch (IDEMPOTENT, 404 ignored) then POST create branch ref=sha | non-atomic delete+create |
| deleteBranch | DELETE branch (IDEMPOTENT, 404 ignored) | |
| isBranchProtected | GET `P/protected_branches/{enc}` | 200 true; 404 false; 401/403 null; else throw |
| requiredChecks | none | always `[]` (GitLab has no equivalent implemented) |
| isAncestor(base, head) | GET `P/repository/commits/{base}` -> id; GET `P/repository/merge_base?refs[]=base&refs[]=head` | `merge_base.id === base commit id`. Raw `[]` unencoded brackets in query |
| compare(base, head) | GET `P/repository/compare?from=&to=` | join of `--- a/{old_path}\n+++ b/{new_path}\n{diff}` per `diffs[]` with `\n` |
| getCommitDate(sha) | GET `P/repository/commits/{sha}` | `committed_date` raw (NOT normalised by `secs`) |
| fileExists(path, ref) | GET `P/repository/files/{enc(path)}?ref=` | 404 -> false |
| countIssueForms(ref) | GET `P/repository/tree?path={enc('.gitlab/issue_templates')}&ref=` | count entries `type==='blob' && name.endsWith('.md')`; 404 -> 0 |
| listFiles(ref?) | GET `P/repository/commits/{ref or default branch}` (default via GET P); paginate `P/repository/tree?ref={commitId}&recursive=true&per_page=100` | `{commit: id, paths: blobs only}`; never sets `truncated` |
| getFile(path, ref?) | GET files/{enc(path)}?ref= (default branch via GET P) | `{content: base64-decoded utf8, sha: blob_id}` |
| putFile({branch,path,content,message,expectSha?}) | GET file (404 -> absent); if `expectSha!==undefined` and (`blob_id` or `''` when absent) != expectSha -> throw `Conflict("{path} changed")`; PUT (exists, adds `last_commit_id`) or POST (new) `files/{enc(path)}` body `{branch, content, commit_message, [last_commit_id]}`; then re-GET file | returns `{sha: blob_id}` of re-read. HTTP 400 or 409 on write -> `Conflict(e.message)`. Content sent as plain text (no `encoding`) |
| openPullRequest | POST `P/merge_requests` `{title, description: body??'', source_branch, target_branch}` | mapped by `pr()` |
| getPullRequest(n) | GET `P/merge_requests/{iid}` | `pr()` |
| listPullRequests(state='open', head?) | paginate `P/merge_requests?state={opened|all}&per_page=100[&source_branch=]` | `state:'closed'` -> client filter `state!=='open'` (includes merged); `'all'` and `'closed'` both request `state=all`. Each MR mapped via `pr()` in `Promise.all` |
| listOpenPullRequests(page, perPage) | GET (single page) `P/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page&page` | |
| listMergedPullRequests(limit) | GET `...?state=merged&order_by=updated_at&sort=desc&per_page=min(limit,100)` | limit > 100 silently capped |
| closePullRequest | PUT `merge_requests/{n}` `{state_event:'close'}` IDEMPOTENT | |
| retargetPullRequest | PUT `{target_branch}` IDEMPOTENT | |
| markPullRequestReady | GET MR title; strip `^\s*(\[draft\]|\(draft\)|draft:)\s*` (i) ; PUT `{title}` only if changed | no `draft` field write |
| commentOnPullRequest | POST `merge_requests/{n}/notes {body}` | `gitlabNote` |
| reviewPullRequest(n,{body,comments}) | if comments: GET MR `diff_refs`; per comment sequential POST `.../discussions {body, position:{position_type:'text', base_sha,start_sha,head_sha, new_path, new_line}}`; finally POST note with `body` | returns the summary note as Comment. Non-atomic; on partial failure earlier discussions stay |
| listReviewThreads | paginate `.../discussions?per_page=100`; keep discussions whose first note has `position` and `resolvable` | `{id: discussion id, body: first note body, resolved: every note (!resolvable || resolved)}` |
| resolveReviewThread(threadId) | PUT `.../discussions/{id}?resolved=true` IDEMPOTENT (id not url-encoded) | |
| listPullRequestComments | paginate `.../notes?sort=asc&order_by=created_at&per_page=100`, drop `system` notes | |
| listPullRequestFiles | paginate `.../diffs?per_page=100` | `{filename:new_path, status: new_file->added|deleted_file->removed|renamed_file->renamed|modified, additions: count lines starting '+', deletions: count starting '-'}` (counts include `+++`/`---` headers if present; GitLab diff has none) |
| listChecks(sha) | GET `P/pipelines?sha=&per_page=1`; if none `[]`; paginate `pipelines/{id}/jobs?per_page=100` (+`runId: pipelineId`) then paginate `pipelines/{id}/bridges?per_page=100` (no runId) | see 3.3 |
| rerunFailed(checks) | distinct truthy `runId`s -> POST `pipelines/{r}/retry` in parallel | returns `runs.length>0` |
| queueSupport | GET P | `!!(merge_trains_enabled && merge_pipelines_enabled)` |
| enqueuePullRequest(n,{expectSha}) | GET MR; if merged -> `{state:'merged', mergeSha?}` (no POST); POST `P/merge_trains/merge_requests/{n}` `{sha: expectSha, auto_merge:true, squash:true}` | 400 or 405 -> `NotQueueableError(e.message)`; others rethrown (409 = head moved); returns `{state:'queued'}` |
| isQueued(n) | GET `P/merge_trains/merge_requests/{n}` | `status in ['idle','fresh','stale']`; 404 false (merged cars false) |
| dequeuePullRequest | POST `merge_requests/{n}/cancel_merge_when_pipeline_succeeds` | 404/405/406 swallowed |
| mergePullRequest(n,{deleteBranch?,expectSha?}) | see 3.4 | `{mergeSha, branchDeleteError?}` |
| mergeIntoBranch(branch, headSha) | see 3.5 | `{sha}` or `{conflict:true}` |
| findRelease({sha}) | GET `commits/{sha}/refs?type=tag&per_page=100`; GET `releases?per_page=30`; last release whose tag is among the refs | `.at(-1)` of the 30 newest (= oldest of matches) |
| listReleases | GET `releases?per_page=30` | single page, no pagination |
| releaseByTag | GET `releases/{enc(tag)}` | 404 null |
| createRelease({tag,sha,name,body,prerelease?}) | POST `releases {tag_name, ref: sha, name: prerelease ? name+' (pre-release)' : name, description: body}` | GitLab creates tag from ref |
| draftRelease({tag,sha,name,body}) | releaseByTag; if known return it; POST `repository/tags {tag_name, ref}` (HTTP 400 "already exists" swallowed); POST `releases {tag_name, ref, name, description, released_at: now+365d ISO}` | returns `{...release, draft:true}`. Draft = upcoming release (`released_at` in future) |
| publishRelease(id=tag, {body}) | PUT `releases/{enc(id)} {description, released_at: now ISO}` IDEMPOTENT | |
| updateRelease(id, {body}) | PUT `releases/{id} {description}` IDEMPOTENT | |
| latestRelease | GET `releases?per_page=30`, first with `!isGitlabPrerelease(tag)` | |
| startDeploy({workflow,ref,inputs}) | POST `P/pipeline {ref, variables:[{key,value}...]}` | `workflow` ignored |
| listTags | paginate `repository/tags?per_page=100` -> names | |
| tagSha(tag) | GET `repository/tags/{enc}` -> `commit.id`; 404 null | |
| listCommits({from?,to}) | from: GET `repository/compare?from&to` -> `commits` REVERSED (GitLab returns newest first, so result oldest..newest... per code `.reverse()`); no from: GET `repository/commits?ref_name={to}&per_page=100` | `{sha:id, message}` |
| latestDeployment(env) | GET `deployments?environment=&order_by=created_at&sort=desc&per_page=1` | `{sha: deployable.commit.id || sha, url: environment.external_url|null, state: success->success, failed|canceled->failure, else pending}` |
| commitEndpoint({url,sha}) | none to GitLab; `probeCommit(fetch, o)` | true if public https, non-private host, GET of `''`,`/api/health`,`/health`,`/api/version`,`/version` returns 2xx with body containing `sha[0..7]`; timeout 5000ms each, `redirect:'error'` |
| canWrite | GET P `permissions` | `max(project_access.access_level, group_access.access_level) >= 30` (DEVELOPER) |

`pr()` mapping (GitLab MR -> PullRequest): number=iid; url=web_url; title; body=description; state: `merged`->'merged', `opened`->'open', else 'closed'; head=source_branch; base=target_branch; headSha=sha; baseRepo=repo arg; headRepo: `''` if source_project_id null, else repo when source==target project else `path_with_namespace` of `GET /projects/{id}` (memoised per forge instance in `paths` Map); draft=`!!(draft ?? work_in_progress)`; author=author.username; authorTrusted via `trusted(repo, author.id)` (extra GET per distinct author); authorIsBot (3.6); createdAt/updatedAt `secs()`-normalised; closedAt = `closed_at ?? merged_at` (secs); labels (strings); assignees (usernames); closes=`closingIssues(description)`; mergeable: `has_conflicts===true`->false; `has_conflicts===false && detailed_merge_status not in ['checking','unchecked']`->true; else field omitted; behind=true iff `detailed_merge_status==='need_rebase'`; mergeSha only when merged: `merge_commit_sha ?? squash_commit_sha ?? sha` (null-ish skipped via maybeText).

### 2.4 TicketSource ops, GitLab (`GitlabTickets`, `p = /projects/{enc(repo)}`; id = issue iid as string)
| Method | Calls | Notes |
|---|---|---|
| list({state='open', labels?}) | paginate `p/issues?state={opened|closed|all}&per_page=100[&labels=a,b]` | summaries + `body` = raw description (relations block NOT stripped) ; labels AND-ed by GitLab |
| get(id) | GET `p/issues/{id}` | Ticket: body = description with relations block stripped; parent/blockedBy/links from block; `closeReason`: open -> null; closed -> first of [completed,not_planned,duplicate] whose label `bauherr:close-reason:{r}` present, else 'completed' |
| poll(cursor) | paginate `p/issues?state=all&order_by=updated_at&sort=asc&per_page=100[&updated_after=ISO(cursor)]` | `changes` summaries; `next = last.updatedAt ?? cursor`. `updated_after` is inclusive-ish: at-least-once; cursor passed through `new Date(cursor).toISOString()` (ms precision, accepts +00:00) |
| create({title,body?,labels?}) | POST `p/issues {title, description: body??'', labels: join(',')}` then get(iid) | `author` field of NewTicket ignored |
| update(id,{title?,body?}) | body: GET issue, keep existing relations, PUT `{title?,description: renderRelations(body, rel)}` | PUT IDEMPOTENT |
| comment | POST `issues/{id}/notes {body}` | |
| updateComment | PUT `issues/{id}/notes/{commentId} {body}` IDEMPOTENT | |
| listComments(id, since?) | paginate `issues/{id}/notes?sort=asc&order_by=created_at&per_page=100`; drop `system`; filter `Date.parse(updated_at) >= Date.parse(since)` | |
| addLabels / removeLabels | PUT issue `{add_labels:'a,b'}` / `{remove_labels:'a,b'}` IDEMPOTENT | unknown labels no error; GitLab auto-creates labels |
| claim(id, assignee) | GET `/users?username=` -> first id (null -> fail); GET issue assignees; PUT `{assignee_ids: union(existing, uid)}`; verify response assignees contain login (case-insens.) | failure: `Error('claim failed: {assignee} not assigned to #{id}')` with `status:422` |
| release(id) | PUT `{assignee_ids: []}` | |
| unassign(id, logins) | empty -> no-op (no calls); GET issue, filter case-insensitively, PUT remaining ids | |
| userExists(login) | GET `/users?username=` | first element has numeric id |
| labelEvents(id) | paginate `issues/{id}/resource_label_events?per_page=100` | skip events without `label` (deleted label); `action==='add'` -> labeled else unlabeled; actor=`user.username|null`; at=`secs(created_at)` |
| whoami | GET `/user` -> username|null | |
| close(id, reason) | PUT `{state_event:'close', add_labels:'bauherr:close-reason:{reason}'}` | |
| reopen(id) | GET issue; PUT `{[state_event:'reopen' only if closed], remove_labels: all 3 close-reason labels}` | idempotent |
| addSubTicket(parent, child) | GET parent (existence), GET child, throw `Error('Sub issue may only have one parent')` if child has parent, PUT child description with `Parent: #{parent}` | note: rejects even when same parent already set |
| removeSubTicket(parent, child) | set parent=null only if equal | always PUT (even if unchanged) |
| listSubTickets(parent) | paginate `p/issues?search=Parent: #{parent}&in=description&state=all&per_page=100`, client filter exact `relations.parent === parentId` | GitLab search is fuzzy; exact filter required |
| addBlockedBy(id, blocker) | GET blocker (existence); throw `Error('already blocked')` if present; PUT | |
| removeBlockedBy | filter out, PUT | |
| addLink(id,url) | push, PUT (duplicates allowed) | |
| frontier(parent) | children (above), keep opened; drop those with any blocker issue (GET each) still opened | blocker missing (404) -> throws GitlabError |
Summary mapping (`gitlabSummary`): id=String(iid), number=iid, url=web_url, title, state `opened`->open else closed, labels, assignee=assignees[0].username|null, assignees usernames, updatedAt=secs(updated_at), createdAt secs, closedAt secs (only when string), author=author.username, authorIsBot, authorTrusted (via `trusted()` in `view()`; `gitlabSummary` alone sets false).

### 2.5 Fake: forge ops (all in-memory, async)
Per repo `FakeRepo` (created lazily on first access: default branch `main` at sha `sha{++seq}`, empty files, snapshot of that sha). See section 4. Behaviour:
- Branches: `createBranch(name, from?)` copies files+sha of source (default branch); throws `no branch X` / `branch exists X`. `resetBranch(branch, sha)` needs snapshot of sha else `no commit`. `deleteBranch` no-op if absent. `listRepositories` = repos touched so far; `getRepository` always `{private:true, url:https://fake/{name}}`.
- Files: `listFiles(ref?)` (branch name only) -> `{commit: sha, paths}`; `getFile(path, ref?)` ref = branch or sha-of-some-branch; sha = sha1 hex of content; `putFile` expectSha check (`''` = must not exist) -> `Conflict("{path} changed")`, then `FakeBackend.commit`; `compare(base, head)` fakes a diff of files differing in head (all lines `+`, header `@@ -0,0 +1,N @@`); `fileExists` branch-only; `countIssueForms` regexp `^\.(github/ISSUE_TEMPLATE/(?!config\.ya?ml$)[^/]+\.ya?ml|gitlab/issue_templates/[^/]+\.md)$` (counts BOTH forges' templates, no forge distinction).
- PRs: `openPullRequest` number from shared per-repo counter `issued` (shared with tickets), url `https://github.com/{repo}/pull/{n}` (GitHub-shaped even for fake), headSha = head branch sha, author=`actingAs`, trusted/bot from opts, `closes` parsed. `find(n)` throws `no PR n` and refreshes headSha of OPEN PRs from head branch. `closePullRequest` only when open. `retargetPullRequest` requires open (`PR n is {state}`). `markPullRequestReady` sets draft=false. `commentOnPullRequest`/`reviewPullRequest`: comment id = global seq string, author=actingAs, times from `now()`. Review threads id `"{reviewIndex}.{commentIndex}"`, resolve is a set. `listPullRequests(state, head)`: 'closed' = non-open (includes merged), `listOpenPullRequests` sort updatedAt desc then number desc, paged; `listMergedPullRequests` last `limit` reversed; `listPullRequestFiles` diff of base vs head branch file maps (status added|modified; additions = line count of new, deletions = line count of old).
- Merge: `mergePullRequest` blocks (throws Error) when: not open (`PR n is {state}`), draft (`Pull Request is still a draft`), `mergeable===false` (`merge commit cannot be cleanly created`); `expectSha` != head branch sha -> `PR n head moved`; sets state merged, `mergeSha = merge{++seq}`; with `deleteBranch` and same repo: open PRs based on head are re-based to pr.base, head branch deleted. NOTE: base branch files are NOT changed by a fake merge.
- Queue: `enqueuePullRequest`: merged -> `{state:'merged', mergeSha}`; not open -> Error; `!queueSupport` -> `NotQueueableError('the base branch has no merge queue')`; mergeable===false -> `NotQueueableError('the pull request is not mergeable')`; expectSha mismatch -> Error; push to `queue` once; `{state:'queued'}`. `dequeue` filters; `isQueued` = in queue AND open. Test hook `advanceQueue` pops head, merges unless listed in `fail`.
- `mergeIntoBranch(branch, headSha)`: needs target branch and snapshot of headSha; conflict if any PR with that headSha has `mergeable===false` OR any head file exists in target with different content; if all head files already equal in target -> `{sha: target.sha}`; else copy files, new sha `sha{seq}`, snapshot.
- Facts/config: `isAncestor(base, head)` = equal or `ancestors[head]` includes base; `getCommitDate` default `1970-01-01T00:00:00.000Z`; `queueSupport`, `requiredChecks`, `isBranchProtected` (default false, may be null), `latestDeployment(env)`, `commitEndpoint`, `canWrite` (default true) read from FakeRepo setters.
- Releases: `createRelease` throws `tag exists`; uses `tagShas[tag] ?? sha`; createdAt from `commitDates[sha]` (else now). Release id = `String(++seq)`, url `https://fake/{repo}/releases/tag/{tag}`. Drafts excluded from `listReleases` (newest first = reverse insertion), `releaseByTag`, `findRelease` (sha equals OR `contains[tag]` includes sha), `latestRelease`. `draftRelease` returns existing release of tag if any else removes lightweight tag and adds draft. `publishRelease`/`updateRelease` look up by id (differs from GitLab: id = tag). `tagSha`: release sha else tagShas; `listTags` = release tags + loose tags; `listCommits` returns the preset array (ignores args). `startDeploy` appends to `deployStarts`.
- `linkLabel` = GitHub label ("Open pull request #n on GitHub") even though fake.
- Checks: `listChecks(sha)` preset or `[]`; `rerunFailed(checks)` records the call, swaps in `rerunChecks` for each sha then clears them, returns `checks.length>0 && all have runId`.

### 2.6 Fake: FakeTickets (TicketSource)
Per-repo `Map<number, FakeTicket>` plus `hidden` set. Numbers from shared `nextNumber(repo)`. `native` mode keeps relations in `rel`; non-native uses `renderRelations` in body and adds/removes `bauherr:close-reason:*` labels on close/reopen (native: no label). `t()` throws `no ticket {id}` for unknown/hidden. All writes `touch()` (updatedAt=`now()`).
- Clock: `now()` = `2026-01-01T00:00:00Z + (++tick) seconds`, ISO with `.000Z` -> `Z`. Deterministic, strictly monotonic across ALL repos in one FakeBackend; each event consumes one tick.
- `create`: author = n.author ?? opts.user ?? 'fake'; records one 'labeled' event per initial label with actor `actingAs`; createdAt=updatedAt of that tick.
- `list`: state default 'open', labels AND; `body` raw (relations block present in non-native mode).
- `poll`: `updatedAt >= cursor` (string compare), sorted ascending by updatedAt, `next` = last.updatedAt ?? cursor.
- `comment` id `"{ticket}-{n}"`; `listComments(since)` string compare `updatedAt >= since`.
- `addLabels` dedupes, records events for the added only; `removeLabels` records events for actually-present only. `maybeFail`: `failNext(op, times)` makes next N calls throw `Error('503')` with `status:503`.
- `claim`: login must be in `opts.users ?? [opts.user ?? 'fake']` else `Error` with `status:422`. `unassign` exact (case-sensitive). `whoami` = `backend.login` (default 'factory'; `actingAs` default 'factory').
- `close(reason)` state closed, closeReason, closedAt; `reopen` clears closedAt, closeReason, removes the close-reason label. `get().closeReason` closed -> `closeReason ?? 'completed'`.
- Relations: same one-parent / already-blocked errors as GitLab; `addSubTicket` requires both exist (parent checked, child fetched); `removeBlockedBy` silently no-op when absent; `frontier` = open children whose blockers are all closed (throws if blocker missing/hidden). Differs from GitLab: `listSubTickets` includes hidden tickets (iterates `items` not `visible()`), `frontier` throws on hidden blocker.

### 2.7 FakeBackend test-control API (used by server/e2e tests)
Counts = call-site matches in apps/**, e2e/**: `commit` 54, `setChecks` 17, `actingAs` 14, `listReleases` 8, `deployStarts` 8, `now` 7, `setDeployment` 6, `setCommitDate` 5, `addRelease` 5, `hideTicket` 4, `addTag` 4, `setCommitEndpoint` 3, `setBranchProtected` 3, `setRequiredChecks` 2, `setCanWrite` 2, `merge` 2, `setMergeable` 1, `setCommits` 1, `login` 2 (property). Only in adapters tests (0 in apps/e2e): `failNext`, `setAncestors`, `setQueueSupport`, `advanceQueue`, `setPullRequest`, `close`, and none anywhere: `setBehind`, `setRerunChecks`, `reruns`, `reviews`.
- `commit(repo, branch, path, content): sha` writes file, new sha `sha{++seq}`, stores snapshot, and for every PR with head==branch deletes `mergeable`/`behind` and `touchPr` (updatedAt=now; closedAt per state).
- `merge(repo,n)`, `close(repo,n)`, `setPullRequest(repo,n,patch)` (Object.assign + touch), `setMergeable`, `setBehind`, `setChecks(repo, sha, Check[])`, `setRerunChecks`, `reruns()`, `reviews()`, `setCommitDate`, `addRelease({tag,sha,body?,contains?,prerelease?,draft?,createdAt?})`, `addTag(tag, sha?)`, `listReleases(repo)` (insertion order, includes drafts: differs from forge.listReleases), `deployStarts`, `setAncestors`, `setCommits`, `setQueueSupport`, `setRequiredChecks`, `setBranchProtected`, `setDeployment`, `setCommitEndpoint`, `setCanWrite`, `advanceQueue`, `hideTicket(repo, n, hidden=true)`, `nextNumber`, `isTrusted(login)` (opts.trusted undefined = everyone trusted), `isBot(login)`.

## 3. State machines and invariants

### 3.1 Request/retry (shared, both forges): `sendWithRetry(kit, attempt)`
Loop attempt = 0,1,2,...:
1. `send()`; thrown error: retried only if `attempt < maxRetries && idempotent && isNetworkError(err)` after sleep `backoffMs(attempt)`; else rethrown.
2. `noteBudget(budgetKey, res)` (see below).
3. `delayBefore`: rate-limited (status 429, OR 403 with `retry-after` header or `x-ratelimit-remaining: 0`) -> `{wait: rateLimitWaitMs, limited:true}` (ANY method, even non-idempotent); else status<500 or not idempotent -> no delay (return res); else (5xx idempotent) `{wait: retryAfterMs ?? backoffMs, limited:false}`.
4. `wait > MAX_WAIT_MS (300_000)`: if limited -> throw `ForgeRateLimited(forge,status,method,path,wait)` (message `{forge} {method} {path} -> {status}: rate limited for {wait} ms`, `status`, `resetAt = now+wait`); if 5xx -> return res (then caller throws GitlabError).
5. `attempt >= maxRetries` (default 3) -> return res (-> GitlabError(429/5xx)). Else discard body, sleep(wait), loop.
- `rateLimitWaitMs`: `retry-after` seconds*1000 if present and finite; else if header `x-ratelimit-reset` / `ratelimit-reset` (epoch seconds): `max(0, reset*1000 - now) + 1000`; else 60_000.
- `backoffMs(attempt, random) = round(min(30000, 500 * 2^attempt) * (0.5 + random()/2))` (comment says 250-500 ms first but with random=1 first sleep is 500; test pins [500, 2000] for random=()=>1).
- `isNetworkError`: Error without numeric `.status` and (TypeError 'fetch failed' | `cause.code` matches `/ECONNRESET|ECONNREFUSED|ETIMEDOUT|ENOTFOUND|EAI_AGAIN|EPIPE|UND_ERR/` | message matches `/request timed out after/`).
- `isForgeOutage(err)`: status>=500 || network error || message matches `/error: 5\d\d\b|HTTP 5\d\d\b|Could not resolve host|Connection (reset|timed out)/i`.
- Budget (process-global `Map<budgetKey, {limit, remaining, resetAt|null, observedAt}>`, only when both `(x-)ratelimit-limit` and `-remaining` headers present and `x-ratelimit-resource` (default 'core') == 'core'; reset = epoch seconds). Exposed by `budgetOf(key)`; consumed by apps/server/src/core/forge/limits.ts (+ForgeRateLimited). GitLab sends `RateLimit-*` headers (no `x-` prefix) -> handled by `limitHeader` fallback.
- Timeout: `timedFetch` adds `AbortSignal.timeout(timeoutMs=30000)` unless init has `signal`; Timeout/AbortError -> `Error("{host} request timed out after {s}s")` (plain Error, no status -> network error -> retriable when idempotent).

### 3.2 Ticket model on GitLab
- Ticket state: GitLab `opened` -> 'open'; anything else -> 'closed'. Transitions: close -> `state_event:'close'` + label `bauherr:close-reason:{completed|not_planned|duplicate}`; reopen -> `state_event:'reopen'` only if currently closed + remove all three reason labels. Close reason is derived from labels (GitLab has none natively): default 'completed' when no label.
- Relations block (body-convention): body + `\n\n<!-- bauherr:relations -->\n` + lines `Parent: #{id}` (max 1), `Blocked by: #{id}` (repeatable), `Link: {url}` (repeatable) + `\n<!-- /bauherr:relations -->`, only when there is >= 1 relation; block must be at END of description (`\n*START([\s\S]*?)END\s*$`). Parse: lines `^\s*(Parent|Blocked by|Link):\s*(.+?)\s*$`; leading `#` stripped from Parent/Blocked-by values (not from Link). Unknown lines ignored. `renderRelations(body, r)` first strips an existing block from `body`. Order on render: parent, blockedBy*, links* (input order kept; duplicates in links kept).
- Labels: stage `bauherr:stage:{name}` (exactly one per ticket; `setStage` adds the new label FIRST, then removes stale ones, so a crash never leaves none; `stageOf` with several known stage labels returns the latest in `order`), `bauherr:close-reason:{reason}`, `bauherr:approved:plan` (`APPROVED_PLAN`).
- Timestamps: GitLab ISO with ms (`2026-10-30T09:10:00.123Z`) normalised by `secs()` = strip `\.\d+Z$` -> `...Z`. Ticket `updatedAt` is therefore second-precision; poll cursor = last updatedAt. Normalisation is applied to ticket/MR/note createdAt/updatedAt/closedAt and label events, NOT to `getCommitDate`, `Release.createdAt`.
- Poll invariant: at-least-once (cursor = last seen `updatedAt`; `updated_after` makes GitLab return that item again); empty result keeps cursor.
- Author trust: Reporter (20) or higher via `members/all/{id}`; 404 = not a member = false; one lookup per (project,user) per GitlabHttp instance lifetime (no TTL). Bot: `author.bot===true` or username matches `/^(project|group)_\d+_bot/`.

### 3.3 Checks (pipeline -> checks)
Job status -> Check `{id, name, status, conclusion}`: success->(completed, success); failed->(completed, allow_failure ? neutral : failure); canceled->(completed, cancelled); skipped|manual->(completed, skipped); anything else (created, pending, running, ...)->(in_progress, null). Jobs get `runId = pipelineId`; bridges (child pipelines) do not (so bridges are never re-run). Synthetic `{id: pipelineId, name:'pipeline', status, conclusion}` appended: pipeline `failed` and no check has conclusion failure -> (completed, failure); `canceled` and none cancelled -> (completed, cancelled); no checks at all and pipeline status in `[created, waiting_for_resource, preparing, pending, running, scheduled]` -> (in_progress, null). Latest pipeline = first of `pipelines?sha=&per_page=1` (GitLab default order: newest id first). Pipelines of other sources (e.g. merge-request pipelines) are the same list.

### 3.4 mergePullRequest(n, {deleteBranch, expectSha})
1. GET MR (`before`). If already merged skip merge. Else GET P (`squash_option`), PUT `P/merge_requests/{n}/merge {squash: squash_option !== 'never', sha?: expectSha}` (NOT idempotent: 429 retried, 5xx not). HTTP errors (405 not mergeable, 409/422 head moved, 401/403) surface unchanged as `GitlabError`.
2. Poll `waitForMerged`: GET MR; while state==='open' sleep through `MERGE_POLL_MS = [500,1000,2000,4000,8000,15000]` (7 GETs max, 30.5 s total). Still 'open' -> `MergePendingError('GitLab accepted the merge of !{n} but it is not merged yet')`.
3. No `mergeSha` -> `GitlabError(0,'PUT','merge_requests/{n}/merge','merge of !{n} left no merge sha (state ...)')` (closed MR).
4. If `deleteBranch` and same repo (case-insensitive compare headRepo/baseRepo): list opened MRs targeting the merged head branch (`state=opened&target_branch=&per_page=100`) and `retargetPullRequest` each to `before.base` (failure -> return `{mergeSha, branchDeleteError: 'kept {head}: retargeting stacked MRs failed: {msg}'}` WITHOUT deleting the branch); then DELETE branch (IDEMPOTENT): 404 ignored, other errors -> `branchDeleteError = message` (merge still reported successful).
Order guarantee: retarget BEFORE branch delete.

### 3.5 mergeIntoBranch(branch, headSha) (train branch merge via temporary MR)
1. tip = branch sha else `Error('no branch X')`. If `isAncestor(headSha, tip)` (already contained) -> `{sha: tip}`.
2. temp = `{branch}-merge-{headSha[0..12]}`; deleteBranch(temp) (stale cleanup), createBranch(temp, from headSha), open MR (title `bauherr train: merge {sha7} into {branch}`, head temp, base branch).
3. Settle: GET MR up to 5 times (sleeps `[0,500,1000,2000,4000]`) until `detailed_merge_status ?? merge_status` not in `[checking, unchecked, preparing]`.
4. Still unsettled -> cleanup + `MergePendingError`. `has_conflicts===true` or status in `[conflict, broken_status, cannot_be_merged]` -> cleanup, return `{conflict:true}`.
5. Else PUT `{mr}/merge {squash:false, should_remove_source_branch:true, sha: headSha}`; HTTP 405/406/422 -> cleanup + `GitlabError` "GitLab refuses to merge the temporary train MR !N although it has no conflicts (merge status "x"): ... Check the project's merge settings (pipelines must succeed, approvals, protected {branch}); the train branch must accept merges from the bot." (status preserved). Other errors rethrown after cleanup.
6. waitForMerged (as 3.4); not merged or no mergeSha -> `MergePendingError` (NO cleanup in this case: temp MR/branch remain; next call deletes temp branch first). Merged -> deleteBranch(temp), `{sha: mergeSha}`.
cleanup = close temp MR (errors swallowed) + delete temp branch.

### 3.6 Native GitLab merge train (enqueue/isQueued/dequeue)
`enqueue` pins `sha` to reviewed head (GitLab rejects 409 on mismatch), `auto_merge:true` (merge when pipeline succeeds), `squash:true`. States of a train car counted as queued: `idle, fresh, stale`; any other status (e.g. `merged`, `skip_merged`, `merging`) = not queued. Dequeue cancels MWPS; 404/405/406 = nothing to cancel.

### 3.7 putFile concurrency
Check-then-write is not atomic: protection is `expectSha` precheck + `last_commit_id` (GitLab optimistic lock; failure -> 400/409 -> `Conflict`). When `expectSha` omitted, no precheck but PUT still carries `last_commit_id` of the read.

## 4. Persisted data
No DB. All state is remote GitLab or in-process memory.
- GitlabHttp in-memory: `members: Map<"project/userId", Promise<boolean>>` (per instance), module-global `budgets: Map<budgetKey, Budget>` (retry.ts); GitlabMergeRequests `paths: Map<projectId,string>` (project id -> path).
- Server DB side (not in this package): `connections` collection (kind `github|gitlab|llm-provider`, `config.baseUrl`, encrypted `secret`) feeds `backendFor`.
- Fake in-memory `FakeRepo`: defaultBranch 'main'; branches Map<name,{sha, files: Map<path,content>}>; prs PullRequest[]; checks Map<sha,Check[]>; rerunChecks; reruns Check[][]; reviews `{number,body,comments}[]`; resolvedThreads Set; commitDates Map; releases Release[]; tags string[]; tagShas; contains Map<tag,string[]>; commits; ancestors Map<head,string[]>; queueSupport; requiredChecks; branchProtected bool|null; deployments Map<env,Deployment>; deployStarts; commitEndpoint; canWrite; queue number[]; issued (shared counter for tickets and PRs); snapshots Map<sha,Map<path,content>>. Comments per PR are in the kit closure (`Map<"repo#n", Comment[]>`).
- FakeTicket: number,title,body,state,labels,assignees,author,createdAt,closedAt?,updatedAt,closeReason,rel{parent,blockedBy,links},comments,events(LabelEvent[]).
- FakeBackend counters: `tick` (clock), `seq` (shas `sha{n}`, `merge{n}`, comment ids, release ids; shared across repos).

## 5. Config (env, options, defaults)
| Name | Where | Default / meaning |
|---|---|---|
| baseUrl | GitlabOptions | `https://gitlab.com`; self-hosted supported; API root `{base}/api/v4`; server restricts to https |
| timeoutMs | GitlabOptions | 30000 (`FORGE_TIMEOUT_MS`) |
| maxRetries | GitlabOptions | 3 |
| MAX_WAIT_MS | retry.ts | 300000 (longest rate-limit wait attempted); MAX_BACKOFF_MS 30000 |
| budgetKey | GitlabOptions | server passes `String(connection.id)` |
| REPORTER / DEVELOPER | gitlab.ts / gitlab-releases.ts | 20 / 30 access levels |
| TRAIN_STATUS_POLL_MS / MERGE_POLL_MS | merge-train | `[500,1000,2000,4000]` / `[500,1000,2000,4000,8000,15000]` |
| UPCOMING_MS | releases | 365 days (draft release `released_at`) |
| per_page | all lists | 100 (releases 30, pipelines 1) |
| `BAUHERR_E2E_FAKE_FORGE=1`, `BAUHERR_TEST_BUILD=1`, `NODE_ENV` | server | enables fake backend; refused in production unless test build |
| `GITLAB_TOKEN`, `GITLAB_BASE_URL`, `GITLAB_SANDBOX` (group/project) | test/gitlab.sandbox.test.ts | live contract test; the file THROWS at import when unset, so the default `test` script path-ignores it |
Package build: ESM (`"type":"module"`), single export `.` -> `./dist/index.js` + `./dist/index.d.ts`; `files:["dist"]`; `tsc -p tsconfig.json` (target ES2023, module NodeNext, strict, noUncheckedIndexedAccess, noUnusedLocals/Parameters, rootDir src, outDir dist, types node); `typecheck` uses tsconfig.test.json (types node+bun); tests `bun test --parallel` ignoring `test/github.test.ts` and `test/gitlab.sandbox.test.ts`; engines node >= 24; devDeps `@types/bun`, `@types/node`, `typescript`. No runtime dependencies (global `fetch`, `AbortSignal.timeout`, `node:crypto` in fake-state only). `.gitignore`: node_modules, dist, package-lock.json. Internal imports use `.js` suffix.

## 6. Coupling to be replaced / other areas
- Node/Bun APIs: global `fetch`/`Response`/`Headers`/`RequestInit`/`AbortSignal.timeout`, `URL`, `URLSearchParams`, `Buffer.from(b64)` (getFile), `node:crypto` sha1 (`blobSha`), `setTimeout` sleep, `Date.now`, `Math.random`, bun test runner. Rust: reqwest + tokio::time + serde_json::Value accessors (wire.ts maps to `Value` helpers) + `url`/`percent-encoding` (encodeURIComponent semantics: encode everything except `A-Za-z0-9-_.!~*'()`).
- No Payload/Next imports in this package (clean). Inversion points that matter for the port: `Fetcher` injection (tests pass fake fetch recording method/path/body/token) and `sleep`/`random` injection (deterministic retry tests). Keep these seams (trait object for HTTP transport; clock/sleep trait).
- Consumers: apps/server `lib/adapters.ts` (`backendFor`, `gitToken`, `verifyForge`), `lib/forge.ts` (kind tag `gitlab|github`), `lib/connection.ts` (`webOrigin`), `core/forge/limits.ts` (`budgetOf`, `ForgeRateLimited`, `isForgeOutage`), `core/deploy.ts`, `core/releases/run.ts`, `jobs/runner/deps.ts` (git credentials: user `oauth2` for GitLab with the same PAT; base `webOrigin`), `core/mirror/*`, `core/intake/*`, `core/readiness/*`, `core/views/*`, apps/server/tests/** (36 files import `FakeBackend`), e2e (fake-forge seeds), `eslint.config.mjs` `WRITABLE_BACKENDS = ['GithubBackend','GitlabBackend','FakeBackend']` + `tests/forge-write-imports.test.ts` (writes only via allowed modules).
- Imports the area needs from other areas: `Forge`/`TicketSource` contract shape is the API the engine/worker call (port as Rust traits, same method set); `stage.ts` + `body-convention.ts` are also used by the engine for labels.
- Types exported and used elsewhere (counts of named imports from `@bauherr/adapters`): FakeBackend 36, Forge 9, GithubError 8, TicketSource 5, Ticket 5, PullRequest 5, Comment 3, Check 3, Backend 3, Release 2, ForgeRateLimited 2, CloseReason 2, stageLabel, patAuth, isForgeOutage, budgetOf, RepoRef, NewPullRequest, GitlabBackend, GithubBackend. Everything else exported by the barrel is used only inside the package or by its tests.

## 7. Reduce candidates
| # | Candidate | Evidence | Conf. |
|---|---|---|---|
| 1 | `gitlab-api.ts` (`GitlabApi`) | overrides `json`/`paginate` with identical `super` calls; only difference is typing; `GitlabHttp` is exported but `GitlabApi` is what everything consumes. Merge into one type | high |
| 2 | `GitlabForge` class in gitlab-backend.ts + 3-level inheritance (Base -> MergeRequests -> MergeTrain -> Releases) | exists to split files (<=250 lines) not for polymorphism; in Rust use one `struct`/modules | high |
| 3 | `requiredChecks` (GitLab) always `[]`; `isBranchProtected` | only readiness checks consume; keep stub or drop with GitHub-only feature; test `facts.test.ts` "still answers nothing" pins `[]` | medium |
| 4 | `Forge.webhooks`/`Webhooks`, `Capabilities.attachments/webhooks` | no backend sets `webhooks`; `grep capabilities` in apps/server/src finds only the connection `capabilities` JSON; all false in GitLab/Fake | medium |
| 5 | `Forge.listFiles().truncated` | GitLab never sets it | low |
| 6 | Fake test hooks with zero callers outside adapters tests: `setBehind`, `setRerunChecks`, `reruns`, `reviews`, `failNext`/`maybeFail`, `setAncestors`, `setQueueSupport`, `advanceQueue`, `setPullRequest`, `close` | grep apps/** e2e/** = 0 (`setBehind`, `setRerunChecks`, `reruns`, `reviews` also 0 in adapters tests). Keep only what ported tests need | medium (low for those used in adapters tests) |
| 7 | Fake `native:false` (body-convention) mode | only exercised by adapters contract suite and `fake: reopen`; server uses `native:true` everywhere (`apps/server/src/lib/fake-forge.ts`). It mirrors GitLab/GitHub-fallback behaviour; drop if the Rust fake need not mimic non-native forges (but then GitLab-specific relation logic loses its in-memory test double) | medium |
| 8 | `Forge.listOpenPullRequests`, `listMergedPullRequests`, `listPullRequests` overlap; `listReviewThreads`/`resolveReviewThread`/`reviewPullRequest` | check the engine (apps/server/src/core) for live callers before porting; not verified here | low |
| 9 | `closePullRequest`/`retargetPullRequest`/`markPullRequestReady`/`rerunFailed`/`commitEndpoint`/`countIssueForms`/`fileExists`/`latestRelease`/`findRelease` | each has a caller or test; keep unless engine area drops its feature | low |
| 10 | README Planka section and `test:planka` mention | `planka.ts` absent from src (legacy doc) | high |
| 11 | `wire.ts` `flag`, `labelName` | `flag` only in github-mappers; `labelName` only in forge-fields (github pull fields) | n/a for GitLab: becomes serde structs in Rust, whole file collapses into typed DTOs |
| 12 | Untyped `wire()` + `field()` coercion (missing field => `''`/0/null silently) | a Rust port with serde structs must decide per field between `Option` and default; silent defaulting hid bugs (see gotchas) | design |
| 13 | `GitlabHttp.raw()` `path.startsWith('http')` branch | only paginate follows absolute Link URLs; origin-checked | low |
| 14 | `fake-forge-kit.sha()` fallback logic (`|| pr.headSha`) and `FakeKit.view(repo,name)` taking two identical args | both call sites pass `(n, n)` / `(repo, repo)` | medium |
| 15 | `Release.draft`/`prerelease` as optional + `draftRelease` GitLab emulation (future `released_at`) | used by release flow (`core/releases/run.ts`); keep | low |

## 8. Tests covering the area (port must keep these behaviours)
Files (all bun, `packages/adapters/test`): `gitlab-tickets.test.ts`, `gitlab-forge.test.ts`, `gitlab-forge-checks.test.ts`, `gitlab-train.test.ts`, `gitlab-setup.ts` (harness), `helpers.ts`, `fixtures/gitlab/*.json` (13), `gitlab.sandbox.test.ts` (live), `contract.ts` (shared contract suite, run by `fake.test.ts` in native + body-convention mode, by `github.test.ts` and `gitlab.sandbox.test.ts`), `fake.test.ts`, `facts.test.ts` (gitlab+fake sections), `mirror.test.ts` (gitlab and fake sections + `closingIssues`), `timeout.test.ts` (gitlab), `unit-retry.test.ts` (GitLab retry case + shared), `unit-release-write.test.ts` ("gitlab release writes", lines 80+, uses gitlab-setup; not read in full in this scope beyond the section header, re-check when porting releases), `unit-github-queue.test.ts` (only `linkLabel` for gitlab at ~258). Server tests using fake: apps/server/tests/core/** (36 files), `forge-urls.test.ts`, `forge-write-imports.test.ts`, `fake-guard.test.ts`, e2e fake-forge seed.

Checklist (harness: injected fetch returning fixtures; asserts exact method/path/body/token header `private-token: tok`):
GitLab tickets
- [ ] capabilities all false; `get` maps full issue (fixture issue.json) including parent `1`, blockedBy `['3']`, link, closeReason `not_planned`, updatedAt normalised to `...:00Z`, `authorTrusted:false`, `authorIsBot:false`.
- [ ] `list` sends `state=opened,labels=a,b,per_page=100`, follows `Link rel="next"`.
- [ ] `poll`: no `updated_after` without cursor; query `state=all&order_by=updated_at&sort=asc`; cursor `2026-10-30T09:00:00.000+00:00` -> `updated_after=2026-10-30T09:00:00.000Z`; `next` = last updatedAt, or the cursor when nothing returned.
- [ ] `create` POST `{title, description, labels:'a,b'}` then GET `/issues/{iid}`.
- [ ] comments: system notes dropped; `since` filters by updated_at; create/update shapes.
- [ ] add/remove labels bodies `add_labels`/`remove_labels` comma-joined.
- [ ] claim: call order users -> issue -> PUT `assignee_ids:[6,5]` (existing + new), verifies, case-insensitive; unknown user / not applied -> error with `status:422`.
- [ ] latestRelease skips `X.Y.Z-...` tags; listReleases maps `prerelease` by regexp `^v?\d+\.\d+\.\d+-`, sha from `commit.id`; `tagSha` and 404 -> null; `isAncestor` via merge_base.
- [ ] release(): `assignee_ids:[]`; unassign case-insensitive + empty no-op; userExists; total call count 5.
- [ ] close adds reason label; reopen sends `state_event` only for closed issue and removes the three reason labels.
- [ ] relations in description (exact rendered text), one-parent and already-blocked errors, only `/issues/` paths called.
- [ ] listSubTickets query (`search=Parent: #1&in=description&state=all`) + exact-parent filter; frontier drops blocked (blocker still open).
- [ ] 429: retried with `Retry-After` sleeps `[7000,7000]`, exhausted -> `GitlabError` status 429; `retry-after: 99999` -> `ForgeRateLimited` message `rate limited for 99999000 ms`.
GitLab forge
- [ ] listFiles/getFile/putFile (`ref=c1&recursive=true`, encoded path `d%20x%2Fa.md`, base64 utf8, expectSha `''` on existing file -> Conflict, mismatch -> Conflict, success returns re-read blob id, PUT carries `last_commit_id`, new file uses POST once).
- [ ] repositories/branches mapping; createBranch default branch lookup and encoded query `branch=bauherr%2F7-1&ref=main`; `membership=true`.
- [ ] MR open body, full PullRequest object equality (draft true from fixture, `author:''`, `closes:[]`), fork `headRepo` lookup cached (1 call to `/projects/99`), listPullRequests 'all' vs 'closed' (merged+closed), `mergeSha` from squash_commit_sha.
- [ ] reviewPullRequest call order GET MR, POST discussions (exact position body), POST note.
- [ ] listReviewThreads (positioned+resolvable only), resolve PUT `...discussions/d1?resolved=true`.
- [ ] listPullRequestComments path/query and system-note filter; listPullRequestFiles counts (a.ts 2/1 modified, b.ts added, renamed).
- [ ] compare output format `--- a/old\n+++ b/new\n{diff}` and path.
- [ ] mergeable mapping (`has_conflicts` true -> false; false+mergeable -> true; false+checking -> undefined; undefined+unchecked -> undefined).
- [ ] null `source_project_id` -> `headRepo ''`.
Checks and merging
- [ ] job status mapping table (success/failed/allow_failure/manual/running/canceled/skipped) and call paths `pipelines?sha=&per_page=1`, `/jobs?per_page=100`, `/bridges?per_page=100`; no pipeline -> `[]`.
- [ ] synthetic pipeline check rules (failed without failing job; canceled; running with no jobs pending; success none; failed bridge reported by name).
- [ ] `rerunFailed` posts one retry per distinct runId, false when no runId.
- [ ] `getCommitDate` returns raw string.
- [ ] merge call sequence exactly: GET MR, GET project, PUT merge `{squash:true, sha}`, GET MR, GET opened MRs targeting head, PUT retarget `{target_branch:'main'}`, DELETE branch; result `{mergeSha:'def456'}`.
- [ ] 409/405 on merge surface as `GitlabError` with that status; branch DELETE 403 -> `branchDeleteError` matches `/403/` while mergeSha returned.
- [ ] async merge: sleeps exactly `[500,1000,2000]`; fast-forward fallback to MR `sha`; never-merging -> `MergePendingError`; already merged -> no PUT; `squash_option:'never'` -> `{squash:false}`.
- [ ] pagination refuses cross-origin Link (error `/another origin/`, exactly 1 call, token not sent).
- [ ] facts: protected 200/404/403/500 -> true/false/null/throw; fileExists via `files/AGENTS.md?ref=main`; countIssueForms counts only `.md` blobs; requiredChecks `[]`.
- [ ] mirror fields: author Reporter(20)/Developer(30) trusted, Guest(10)/non-member untrusted, one members lookup per author; dates normalised; bot username `project_5_bot_abc`; `listOpenPullRequests(page 3, perPage 20)` query `state=opened&order_by=updated_at&sort=desc&per_page=20&page=3`; `closes` from description.
- [ ] timeout: request rejects `/gitlab\.com request timed out/` after `timeoutMs`.
- [ ] retry: 503 on GET retried (sleep 500 with random=1), 429 with retry-after 2 on POST retried (2000), calls GET,GET,POST,POST.
- [ ] `linkLabel` = `Open merge request !88 on GitLab`; `closingIssues` rules (keywords, `:`; ignores other repo `o/r#4`, URLs, glued words, `#12abc`); asc unique.
Merge trains
- [ ] queueSupport truth table; enqueue POST body `{sha, auto_merge:true, squash:true}`; 400 and 405 -> NotQueueableError, 409 stays GitlabError; merged MR -> `{state:'merged', mergeSha}` without POST; isQueued true for fresh/false for merged/404; dequeue path and 405 tolerated.
- [ ] resetBranch DELETE (404 ok) then POST `branch=bauherr%2Ftrain&ref=s1`; deleteBranch.
- [ ] mergeIntoBranch: temp MR merge body `{squash:false, should_remove_source_branch:true, sha}`, target branch of MR creation, returns merge commit sha; waits through `checking` (sleep `[500]`); conflicts (`has_conflicts` or `conflict`) -> `{conflict:true}` with MR closed (PUT `state_event:'close'`) and >= 2 DELETEs; 405 with status `ci_must_pass` -> `GitlabError` mentioning status and `merge settings`; never-settling -> `MergePendingError` with cleanup.
Fake (contract + unit)
- [ ] contract suite on both `native` modes: ticket CRUD, list filters, comments, labels tolerant of absent, label events (order, actor == whoami), setStage single stage label, claim/release, unknown claim rejects, three close reasons (reason label present iff `!nativeSubTickets`), sub-ticket link/one-parent rejection, remove links, frontier, links not leaking into body, poll semantics; forge: repos, branch -> PR -> comment -> review -> files (status added) -> compare (`+hello`) -> checks -> `rerunFailed([])===false`, queue behaviours (`NotQueueableError` before support, stale expectSha rejects, `queued`, dequeue idempotent), files put/get/list with `expectSha:''` conflicts.
- [ ] fake: releases newest first and ancestor semantics; merge squash records sha + deletes branch; draft refusal + `markPullRequestReady`; stacked PR retarget; head moved / not-open refusals (`/head moved/`, `/merged/`); close leaves merged; mergeable false blocks (`/cleanly/`) and new commit resets; reopen idempotent; queue `advanceQueue` order, failed entry stays open, enqueue merged PR returns sha; train branch `resetBranch`/`mergeIntoBranch` (idempotent on contained head, conflict on same file different content); deleteBranch idempotent; author defaults; trust/bot fixtures (trusted default everyone); createdAt==updatedAt, closedAt set/cleared, comment edit time; paging of open PRs (updatedAt desc); single numbering sequence per repo across issues and PRs (per-repo independent); `hideTicket` semantics.
- [ ] fake facts: protection flag incl. null; fileExists; countIssueForms counts `.github/ISSUE_TEMPLATE/*.yml|yaml` (not config.yml) AND `.gitlab/issue_templates/*.md` (result 2 in the test).

## 9. Gotchas and open questions
1. `listChecks` and MR mapping do extra GETs: every `pr()` call = at most one `members/all/{id}` (memoised) + one `projects/{id}` for forks; `listPullRequests` runs these in parallel with `Promise.all`; mapping is therefore async and not pure.
2. `listPullRequests('closed')` returns merged too (client-side filter) while both 'closed' and 'all' hit `state=all`; unbounded pagination on large projects.
3. `listReleases`, `findRelease`, `latestRelease` read ONLY the 30 newest releases (no pagination): an older release/prerelease-only first page makes `latestRelease` return null.
4. `getCommitDate` and `Release.createdAt` are not `secs()`-normalised, other timestamps are. Port decision: normalise everywhere or pin as is.
5. `draftRelease` is emulated with a future `released_at` (+365d); GitLab lists upcoming releases in `releases`, so `latestRelease`/`listReleases` on GitLab DO include drafts, unlike fake and GitHub. `release.id` = tag name on GitLab, numeric string on fake.
6. `findRelease` returns the LAST (oldest-listed) release among those whose tag contains the sha (`.at(-1)` of newest-first list).
7. `listCommits` with `from`: `compare.commits` is reversed (GitLab returns newest first in this endpoint? the code assumes so; verify against a live instance, no test pins order); without `from` newest first, capped at 100 (no pagination). Fake returns the preset array unchanged.
8. `putFile` sends `content` as plain text; binary files unsupported. Path check uses `blob_id` (git blob sha1), the fake uses sha1 of content (not git blob header), only consistent within each backend.
9. `mergeIntoBranch` failure after MR accepted-but-not-merged leaves temp MR/branch (no cleanup). The temp branch name embeds first 12 chars of head sha; re-entrancy depends on delete-first.
10. `mergePullRequest` ignores `method` (squash decided by project `squash_option`), `deleteBranch` uses the retarget-then-delete order; fork PRs never get branch deletion. `expectSha` pins the head via `sha` param (409 when head moved; test surfaces it as raw GitlabError, engine must treat status 409/405 specially).
11. `isAncestor(base, head)` GET `commits/{base}` fails with 404 `GitlabError` when base unknown (not mapped to false).
12. Rate limiting: 403 with `retry-after`/`remaining 0` counts as rate limit (GitHub heritage). GitLab uses 429 + `Retry-After` and `RateLimit-*` headers; budget parsing assumes epoch-second reset (GitLab `RateLimit-Reset` is epoch seconds too).
13. Retry sleep for a rate-limited NON-idempotent POST is retried (request was refused). A 5xx on POST (e.g. merge, create issue) is never retried, can have succeeded server-side (duplicate-create risk lives in the engine).
14. `trusted` cache is per `GitlabHttp` instance and `backend.tickets()` / `forge` share one instance; server's `backendFor` builds a new backend per call, so the cache lives only that long. Membership with `members/all` includes inherited members; Reporter threshold is a product decision to keep.
15. `GitlabTickets.get` ignores `NewTicket.author`; `create` cannot set author (GitLab author = token user).
16. `listSubTickets`/`frontier` depend on GitLab full-text search matching the exact string `Parent: #N` in the description: search is substring/fuzzy, relies on indexing latency (the sandbox contract test wraps list/poll in `eventually` with up to 10 x 1.5s retries). A Rust port against Postgres-backed state does not need this, but against real GitLab it does.
17. The fake and GitLab differ on `addSubTicket` (GitLab does not check same-parent re-add; both reject any existing parent) and on hidden tickets (see 2.6).
18. Fake `linkLabel` and PR url are GitHub-flavoured; there is no GitLab-flavoured fake, so server tests never cover `Open merge request` wording through fake.
19. Open questions for the designer:
   - Keep GitLab at all in the first Rust milestone, and is self-hosted base path support (`https://host/prefix`) needed (server code supports path prefixes in `webOrigin`)?
   - Replace the fake with an in-process fake HTTP server speaking the forge REST dialect (tests the real client) or keep a trait-level fake (current)? The trait-level fake must offer the same hooks used by 36 server test files.
   - Typed serde models vs `Value` accessors: current code tolerates missing/mistyped fields (returns ''/0/false). Decide tolerance per field; fixtures in `test/fixtures/gitlab` are the ground truth (several omit `author`, `labels`, etc., e.g. `mr.json` has no author, so `author:''`).
   - `Forge` has ~60 methods; engine usage per method should be audited (reduce candidate 8) before defining the Rust trait (split into Repo/Pulls/Releases/Files traits?).
   - `Forge.requiredChecks`/`isBranchProtected` for GitLab: implement protected-branch/approval-rule reading or keep `[]`?
   - Where do `stage.ts`, `body-convention.ts`, `closing-issues.ts`, `forge-fields.ts`, `retry.ts`, `http.ts` land: they are shared with GitHub (other spec) and the engine.
   - Test strategy: bun tests are fetch-injection unit tests; Rust equivalent = trait-injected HTTP client returning canned `serde_json::Value` + the contract suite generic over `Backend`. Keep fixtures verbatim.
