# forge-gitlab notes

Slice: `crates/forge/src/gitlab/*`, tests `crates/forge/tests/gitlab_*.rs`, `tests/gitlab_harness/`, `tests/fixtures/gitlab/`.

## Defects

- `gitlab/releases.rs` (TS `gitlab-releases.ts`): GitLab has no draft. `list_releases` and `release_by_tag` return upcoming releases (the emulated drafts) as published, with `draft: false`; so does `draft_release` for a tag that already has a release. Only the release `draft_release` just created has `draft: true`. Suggested fix: `draft = released_at > now` in the mapper and drop upcoming releases from `list_releases`/`release_by_tag`.
- `gitlab/releases.rs`: `list_releases` reads only the 30 newest releases, no paging (spec gotcha 3).
- `gitlab/merge.rs`: `merge_into_branch` leaves the temporary MR and branch behind when GitLab accepted the merge but has not finished it (spec gotcha 9); the next call deletes the branch first.
- `gitlab/merge.rs`: the train refusal text (about 330 characters) is cut to 300 by `ForgeError::from_status`, so its last clause ("the train branch must accept merges from the bot.") never shows. Same in TS (`GitlabError` slices to 300).
- `gitlab/repo.rs`: `is_ancestor` answers `NotFound` for an unknown base commit instead of false (spec gotcha 11); `merge_into_branch` with an unknown head sha therefore fails with `NotFound`.
- `gitlab/issues.rs`: `add_sub_issue` refuses even when the child already has this very parent (spec 2.4).
- `gitlab/mod.rs`: the member (trust) cache never expires for the life of the client (spec gotcha 14).
- `gitlab/issues.rs`: `list_issue_comments` drops a note whose `updated_at` is missing or unreadable when `since` is given (TS `Date.parse('')` is NaN).

## Dropped

Not ported, per design section 3 (no caller in `apps/`): merge trains (`queueSupport`, `enqueue`, `isQueued`, `dequeue`), `listBranches`, public `createBranch`/`resetBranch`/`deleteBranch`/`isAncestor`/`compare`/`closePullRequest` (the last four stay private for `merge_into_branch`), `listPullRequests`, `listMergedPullRequests`, review threads, `listPullRequestFiles`, `rerunFailed`, `putFile`, `findRelease`, `createRelease`, `updateRelease`, `latestRelease`, `listCommits`, `linkLabel`, ticket `claim`/`release`/`unassign`/`labelEvents`/`update`/`addLink`/`listSubTickets`/`frontier`, `mergePullRequest` branch deletion with stacked retargeting and `branchDeleteError`, the fork head-repo lookup (`pathOf`), `Release.prerelease`, the inline-comment half of `reviewPullRequest`.

## Reduce later

- `required_checks` is a stub that answers `[]` without a call (medium).
- Fixtures `diffs.json` and `merge_train.json` are not copied: their readers are dropped.

## Deviations

- Wire answers are read through untyped `serde_json::Value` accessors (`wire.rs`: `text`, `num`, `list`, `truthy`), not private structs: like TS, a missing or mistyped field never fails a read, which typed structs would.
- The kit client follows redirects only within the same origin (TS followed any redirect, sending `private-token` along). Changed in `http/mod.rs`, so GitHub is covered too; pinned by `a_redirect_to_another_origin_is_not_followed_and_gets_no_token`.

- A missing or unreadable time in an answer reads as the Unix epoch (TS: empty string). `get_commit_date` and a release `created_at` are parsed to `DateTime<Utc>`; the commit date fails with `Unexpected` when unreadable, a release keeps its milliseconds and reads `None` when unreadable.
- `create_branch` POSTs the body `{}` (TS: no body); the kit has no body-less POST. GitLab reads the query only.
- `merge_pull_request` without a merge commit fails with `Unexpected` and the text `GitLab PUT merge_requests/{n}/merge -> 0: merge of !{n} left no merge sha (state {state})`, the message TS gave its status-0 `GitlabError`.
- A train refusal (405, 406, 422 of the temporary MR merge) stays `Rejected` with its status, as the TS `GitlabError`; only `merge_pull_request` maps 405, 409, 422 to `MergeRefused`.
- `merge_into_branch` on a missing target branch is `NotFound { "no branch {name}" }` (TS: plain `Error`).
- `add_sub_issue` and `add_blocked_by` refusals are `Rejected` 422 with the TS texts `Sub issue may only have one parent` and `already blocked`.
- Merge-request authors are looked up one after another, not in parallel; the result is the same.
- Relation numbers that are not numeric in the stored block are dropped when read into `Issue.parent` and `Issue.blocked_by`.
- `GitlabConfig.base_url` is an `Option`; `None` is `https://gitlab.com`.
