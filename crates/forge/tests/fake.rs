#![cfg(feature = "fake")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use bauherr_forge::fake::{Failure, FakeForge, FakeOptions, Op};
use bauherr_forge::{
    BranchMerge, Check, CloseReason, DeployStart, Deployment, DeploymentState, ForgeError,
    ForgeRead, ForgeWrite, IssueState, NewIssue, NewPullRequest, NewRelease, PullState,
};
use chrono::{DateTime, TimeZone, Utc};

const R: &str = "o/r";

fn at(secs: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(secs, 0).unwrap()
}

fn issue(title: &str) -> NewIssue {
    NewIssue {
        title: title.to_owned(),
        ..NewIssue::default()
    }
}

fn pull(head: &str) -> NewPullRequest {
    NewPullRequest {
        title: "t".to_owned(),
        body: String::new(),
        head: head.to_owned(),
        base: "main".to_owned(),
    }
}

async fn with_pull() -> (FakeForge, i64) {
    let f = FakeForge::default();
    f.create_branch(R, "feat", None).unwrap();
    f.commit(R, "feat", "a.txt", "a").unwrap();
    let number = f.open_pull_request(R, pull("feat")).await.unwrap().number;
    (f, number)
}

fn refused(error: &ForgeError, text: &str) -> bool {
    matches!(error, ForgeError::MergeRefused { reason, .. } if reason.contains(text))
}

#[tokio::test]
async fn clock_ticks_one_second_per_event_across_repositories() {
    let f = FakeForge::default();
    let a = f.create_issue(R, issue("a")).await.unwrap();
    let b = f.create_issue("o/other", issue("b")).await.unwrap();
    assert_eq!(
        a.created_at,
        "2026-01-01T00:00:01Z".parse::<DateTime<Utc>>().unwrap()
    );
    assert_eq!(
        b.created_at,
        "2026-01-01T00:00:02Z".parse::<DateTime<Utc>>().unwrap()
    );
    let labelled = f
        .create_issue(
            R,
            NewIssue {
                labels: vec!["x".to_owned(), "y".to_owned()],
                ..issue("c")
            },
        )
        .await
        .unwrap();
    assert_eq!(
        labelled.created_at,
        "2026-01-01T00:00:05Z".parse::<DateTime<Utc>>().unwrap()
    );
}

#[tokio::test]
async fn issues_and_pull_requests_share_one_number_sequence_per_repository() {
    let f = FakeForge::default();
    let issue_number = f.create_issue(R, issue("a")).await.unwrap().number;
    f.create_branch(R, "b", None).unwrap();
    let pr = f.open_pull_request(R, pull("b")).await.unwrap();
    assert_eq!([issue_number, pr.number], [1, 2]);
    assert_eq!(
        f.create_issue("o/other", issue("x")).await.unwrap().number,
        1
    );
}

#[tokio::test]
async fn author_trust_and_bot_flags_come_from_the_options() {
    let open = FakeForge::default();
    let made = open.create_issue(R, issue("a")).await.unwrap();
    assert_eq!((made.author.as_str(), made.author_trusted), ("fake", true));

    let f = FakeForge::new(FakeOptions {
        user: Some("octo".to_owned()),
        trusted: Some(vec!["owner".to_owned()]),
        bots: vec!["robot".to_owned()],
        ..FakeOptions::default()
    });
    assert_eq!(f.create_issue(R, issue("a")).await.unwrap().author, "octo");
    let mut flags = Vec::new();
    for author in ["owner", "stranger", "robot"] {
        let made = f.create_issue_as(R, author, issue(author));
        flags.push((made.author_trusted, made.author_is_bot));
    }
    assert_eq!(flags, [(true, false), (false, false), (false, true)]);
}

#[tokio::test]
async fn stamps_close_reopen_and_comment_edit_times() {
    let f = FakeForge::default();
    let t = f.create_issue(R, issue("a")).await.unwrap();
    assert_eq!((t.created_at, t.closed_at), (t.updated_at, None));
    let c = f.comment_on_issue(R, t.number, "one").await.unwrap();
    assert_eq!(c.id, format!("{}-1", t.number));
    let edited = f
        .update_issue_comment(R, t.number, &c.id, "two")
        .await
        .unwrap();
    assert!(edited.updated_at > edited.created_at);
    let since = |s| f.list_issue_comments(R, t.number, s);
    assert_eq!(since(Some(edited.updated_at)).await.unwrap().len(), 1);
    assert!(
        since(Some(edited.updated_at + chrono::Duration::seconds(1)))
            .await
            .unwrap()
            .is_empty()
    );
    let missing = f.update_issue_comment(R, t.number, "nope", "x").await;
    assert!(matches!(missing, Err(ForgeError::NotFound { .. })));

    f.close_issue(R, t.number, CloseReason::NotPlanned)
        .await
        .unwrap();
    let closed = f.get_issue(R, t.number).await.unwrap();
    assert_eq!(closed.closed_at, Some(closed.updated_at));
    assert_eq!(closed.close_reason, Some(CloseReason::NotPlanned));
    f.reopen_issue(R, t.number).await.unwrap();
    f.reopen_issue(R, t.number).await.unwrap();
    let open = f.get_issue(R, t.number).await.unwrap();
    assert_eq!(
        (open.state, open.closed_at, open.close_reason),
        (IssueState::Open, None, None)
    );
}

#[tokio::test]
async fn reopen_in_body_convention_drops_the_reason_label() {
    let f = FakeForge::new(FakeOptions {
        body_convention: true,
        ..FakeOptions::default()
    });
    let t = f.create_issue(R, issue("t")).await.unwrap();
    f.close_issue(R, t.number, CloseReason::Completed)
        .await
        .unwrap();
    f.reopen_issue(R, t.number).await.unwrap();
    f.reopen_issue(R, t.number).await.unwrap();
    let got = f.get_issue(R, t.number).await.unwrap();
    assert_eq!(got.state, IssueState::Open);
    assert!(
        !got.labels
            .iter()
            .any(|l| l.starts_with("bauherr:close-reason:"))
    );
}

#[tokio::test]
async fn a_hidden_issue_is_not_found_and_left_out_of_lists_until_shown() {
    let f = FakeForge::default();
    let t = f.create_issue(R, issue("a")).await.unwrap();
    f.hide_ticket(R, t.number, true);
    assert!(f.list_open_issues(R).await.unwrap().is_empty());
    assert!(f.poll_issues(R, None).await.unwrap().is_empty());
    assert!(matches!(
        f.get_issue(R, t.number).await,
        Err(ForgeError::NotFound { .. })
    ));
    assert!(f.issues(R).is_empty());
    f.hide_ticket(R, t.number, false);
    assert_eq!(f.issues(R).len(), 1);
    assert_eq!(f.list_open_issues(R).await.unwrap().len(), 1);
}

#[tokio::test]
async fn assign_needs_a_known_login() {
    let f = FakeForge::new(FakeOptions {
        users: Some(vec!["octo".to_owned()]),
        ..FakeOptions::default()
    });
    let t = f.create_issue(R, issue("a")).await.unwrap();
    assert!(matches!(
        f.assign(R, t.number, "stranger"),
        Err(ForgeError::Rejected { status: 422, .. })
    ));
    f.assign(R, t.number, "octo").unwrap();
    f.assign(R, t.number, "octo").unwrap();
    assert_eq!(f.get_issue(R, t.number).await.unwrap().assignees, ["octo"]);
    assert!(f.user_exists("octo").await.unwrap());
    assert!(!f.user_exists("stranger").await.unwrap());
}

#[tokio::test]
async fn label_changes_never_duplicate() {
    let f = FakeForge::default();
    let t = f.create_issue(R, issue("a")).await.unwrap();
    let a = vec!["a".to_owned()];
    f.add_labels(R, t.number, &a).await.unwrap();
    f.add_labels(R, t.number, &a).await.unwrap();
    assert_eq!(f.get_issue(R, t.number).await.unwrap().labels, ["a"]);
}

async fn page(f: &FakeForge, page: u32) -> Vec<(i64, Vec<i64>)> {
    f.list_open_pull_requests(R, page, 1)
        .await
        .unwrap()
        .iter()
        .map(|p| (p.number, p.closes.clone()))
        .collect()
}

#[tokio::test]
async fn pages_open_pull_requests_by_latest_change_with_their_closing_issues() {
    let f = FakeForge::default();
    for n in [1, 2, 3] {
        f.create_branch(R, &format!("b{n}"), None).unwrap();
        let mut new = pull(&format!("b{n}"));
        new.body = format!("Closes #{n}");
        f.open_pull_request(R, new).await.unwrap();
    }
    f.close_pull_request(R, 3).unwrap();
    f.set_mergeable(R, 1, Some(true)).unwrap();
    assert_eq!(page(&f, 1).await, [(1, vec![1])]);
    assert_eq!(page(&f, 2).await, [(2, vec![2])]);
    assert!(page(&f, 3).await.is_empty());
}

#[tokio::test]
async fn squash_merge_records_the_sha_and_leaves_the_base_files_alone() {
    let (f, n) = with_pull().await;
    let sha = f.merge_pull_request(R, n, "").await.unwrap();
    let merged = f.get_pull_request(R, n).await.unwrap();
    assert_eq!(
        (merged.state, merged.merge_sha.as_deref()),
        (PullState::Merged, Some(sha.as_str()))
    );
    assert!(merged.closed_at.is_some());
    assert!(sha.starts_with("merge"));
    assert!(f.list_files(R, None).await.unwrap().paths.is_empty());
}

#[tokio::test]
async fn merge_refusals_name_their_reason() {
    let (f, n) = with_pull().await;
    f.set_draft(R, n, true).unwrap();
    let draft = f.merge_pull_request(R, n, "").await.unwrap_err();
    assert!(refused(&draft, "still a draft"));
    f.mark_pull_request_ready(R, n).await.unwrap();

    let moved = f.merge_pull_request(R, n, "stale").await.unwrap_err();
    assert!(refused(&moved, "head moved"));

    f.set_mergeable(R, n, Some(false)).unwrap();
    assert_eq!(
        f.get_pull_request(R, n).await.unwrap().mergeable,
        Some(false)
    );
    let blocked = f.merge_pull_request(R, n, "").await.unwrap_err();
    assert!(refused(&blocked, "cleanly"));
    f.commit(R, "feat", "a.txt", "b").unwrap();
    assert_eq!(f.get_pull_request(R, n).await.unwrap().mergeable, None);

    let head = f.get_pull_request(R, n).await.unwrap().head_sha;
    f.merge_pull_request(R, n, &head).await.unwrap();
    let again = f.merge_pull_request(R, n, "").await.unwrap_err();
    assert!(refused(&again, "merged"));
}

#[tokio::test]
async fn closing_leaves_a_merged_pull_request_merged() {
    let (f, n) = with_pull().await;
    f.close_pull_request(R, n).unwrap();
    assert_eq!(
        f.get_pull_request(R, n).await.unwrap().state,
        PullState::Closed
    );
    let (f, n) = with_pull().await;
    f.merge(R, n).unwrap();
    f.close_pull_request(R, n).unwrap();
    assert_eq!(
        f.get_pull_request(R, n).await.unwrap().state,
        PullState::Merged
    );
    let retarget = f.retarget_pull_request(R, n, "other").await;
    assert!(
        matches!(&retarget, Err(ForgeError::Rejected { message, .. }) if message == &format!("PR {n} is merged"))
    );
}

#[tokio::test]
async fn an_open_pull_request_follows_its_branch_and_comments_use_the_acting_login() {
    let (f, n) = with_pull().await;
    let before = f.get_pull_request(R, n).await.unwrap();
    f.acting_as("reviewer");
    let sha = f.commit(R, "feat", "b.txt", "b").unwrap();
    assert_eq!(f.get_pull_request(R, n).await.unwrap().head_sha, sha);
    assert_ne!(before.head_sha, sha);
    let comment = f.review_pull_request(R, n, "ok").await.unwrap();
    assert_eq!(comment.author, "reviewer");
    let other = f.review_pull_request(R, n, "again").await.unwrap();
    assert_ne!(comment.id, other.id);
    assert_eq!(f.pull_request_comments(R, n).unwrap().len(), 2);
    f.retarget_pull_request(R, n, "release").await.unwrap();
    assert_eq!(f.get_pull_request(R, n).await.unwrap().base, "release");
    assert!(matches!(
        f.get_pull_request(R, 99).await,
        Err(ForgeError::NotFound { .. })
    ));
}

#[tokio::test]
async fn branches_copy_files_and_refuse_unknown_sources_and_duplicates() {
    let f = FakeForge::default();
    f.commit(R, "main", "a.txt", "a").unwrap();
    f.create_branch(R, "x", None).unwrap();
    assert_eq!(f.get_file(R, "a.txt", Some("x")).await.unwrap(), "a");
    let tip = f.get_branch(R, "x").await.unwrap().unwrap().sha;
    assert_eq!(f.get_file(R, "a.txt", Some(&tip)).await.unwrap(), "a");
    assert!(matches!(
        f.create_branch(R, "x", None),
        Err(ForgeError::Rejected { .. })
    ));
    assert!(matches!(
        f.create_branch(R, "y", Some("nope")),
        Err(ForgeError::Rejected { .. })
    ));
    assert_eq!(f.get_branch(R, "nope").await.unwrap(), None);
    assert!(matches!(
        f.list_files(R, Some("nope")).await,
        Err(ForgeError::NotFound { .. })
    ));
}

#[tokio::test]
async fn repository_facts_follow_the_setters_and_the_default_branch_files() {
    let f = FakeForge::default();
    assert_eq!(f.is_branch_protected(R, "main").await.unwrap(), Some(false));
    f.set_branch_protected(R, Some(true));
    assert_eq!(f.is_branch_protected(R, "main").await.unwrap(), Some(true));
    f.set_branch_protected(R, None);
    assert_eq!(f.is_branch_protected(R, "main").await.unwrap(), None);
    for path in [
        "AGENTS.md",
        ".github/ISSUE_TEMPLATE/bug.yml",
        ".github/ISSUE_TEMPLATE/config.yml",
        ".github/ISSUE_TEMPLATE/config.yaml",
        ".github/ISSUE_TEMPLATE/nested/deep.yml",
        ".gitlab/issue_templates/idea.md",
    ] {
        f.commit(R, "main", path, "x").unwrap();
    }
    assert!(f.file_exists(R, "AGENTS.md", "main").await.unwrap());
    assert!(!f.file_exists(R, "CLAUDE.md", "main").await.unwrap());
    assert_eq!(f.count_issue_forms(R, "main").await.unwrap(), 2);

    assert!(f.can_write(R).await.unwrap());
    f.set_can_write(R, false);
    assert!(!f.can_write(R).await.unwrap());
    assert!(f.required_checks(R, "main").await.unwrap().is_empty());
    f.set_required_checks(R, vec!["ci".to_owned()]);
    assert_eq!(f.required_checks(R, "main").await.unwrap(), ["ci"]);
    assert_eq!(f.get_commit_date(R, "sha1").await.unwrap(), at(0));
    f.set_commit_date(R, "sha1", at(5));
    assert_eq!(f.get_commit_date(R, "sha1").await.unwrap(), at(5));
    assert!(!f.commit_endpoint(R, "https://x", "sha1").await.unwrap());
    f.set_commit_endpoint(R, true);
    assert!(f.commit_endpoint(R, "https://x", "sha1").await.unwrap());
}

#[tokio::test]
async fn deployments_and_deploy_starts() {
    let f = FakeForge::default();
    assert_eq!(f.latest_deployment(R, "prod").await.unwrap(), None);
    let d = Deployment {
        sha: "s".to_owned(),
        url: None,
        state: DeploymentState::Success,
    };
    f.set_deployment(R, "prod", Some(d.clone()));
    assert_eq!(f.latest_deployment(R, "prod").await.unwrap(), Some(d));
    f.set_deployment(R, "prod", None);
    assert_eq!(f.latest_deployment(R, "prod").await.unwrap(), None);

    let start = DeployStart {
        workflow: "deploy.yml".to_owned(),
        git_ref: "v1".to_owned(),
        inputs: [("env".to_owned(), "prod".to_owned())].into(),
    };
    f.start_deploy(R, start.clone()).await.unwrap();
    assert_eq!(f.deploy_starts(R), [start]);
}

fn new_release(tag: &str, sha: &str) -> NewRelease {
    NewRelease {
        tag: tag.to_owned(),
        sha: sha.to_owned(),
        name: tag.to_owned(),
        body: "notes".to_owned(),
    }
}

#[tokio::test]
async fn releases_list_newest_first_and_tags_list_releases_before_loose_tags() {
    let f = FakeForge::default();
    f.add_release(R, "v1", "a", "", Some(at(1)));
    f.add_release(R, "v2", "b", "", None);
    f.add_tag(R, "loose", Some("c"));
    f.add_tag(R, "bare", None);
    let tags = |rs: Vec<bauherr_forge::Release>| rs.into_iter().map(|r| r.tag).collect::<Vec<_>>();
    assert_eq!(tags(f.list_releases(R).await.unwrap()), ["v2", "v1"]);
    assert_eq!(f.list_tags(R).await.unwrap(), ["v1", "v2", "loose", "bare"]);
    assert_eq!(f.tag_sha(R, "v1").await.unwrap().as_deref(), Some("a"));
    assert_eq!(f.tag_sha(R, "loose").await.unwrap().as_deref(), Some("c"));
    assert_eq!(f.tag_sha(R, "bare").await.unwrap(), None);
    assert_eq!(
        f.release_by_tag(R, "v1").await.unwrap().unwrap().created_at,
        Some(at(1))
    );
}

#[tokio::test]
async fn a_draft_release_is_hidden_until_published_and_drafting_again_returns_it() {
    let f = FakeForge::default();
    f.add_tag(R, "v3", Some("loose-sha"));
    let draft = f
        .draft_release(R, new_release("v3", "given"))
        .await
        .unwrap();
    assert!(draft.draft);
    assert_eq!(draft.sha, "given");
    assert_eq!(
        f.draft_release(R, new_release("v3", "x")).await.unwrap(),
        draft
    );
    assert_eq!(f.list_tags(R).await.unwrap(), ["v3"]);
    assert!(f.list_releases(R).await.unwrap().is_empty());
    assert_eq!(f.release_by_tag(R, "v3").await.unwrap(), None);
    assert_eq!(f.releases(R).len(), 1);
    assert_eq!(f.tag_sha(R, "v3").await.unwrap().as_deref(), Some("given"));

    let published = f.publish_release(R, &draft.id, "final").await.unwrap();
    assert!(!published.draft);
    assert_eq!(
        f.release_by_tag(R, "v3").await.unwrap().unwrap().body,
        "final"
    );
    assert!(matches!(
        f.publish_release(R, "nope", "x").await,
        Err(ForgeError::NotFound { .. })
    ));
}

#[tokio::test]
async fn merge_into_branch_reports_contained_heads_and_conflicts() {
    let f = FakeForge::default();
    f.create_branch(R, "train", None).unwrap();
    let a = f.commit(R, "main", "a.txt", "x").unwrap();
    let tip = f.get_branch(R, "train").await.unwrap().unwrap().sha;
    let BranchMerge::Merged { sha } = f.merge_into_branch(R, "train", &a).await.unwrap() else {
        panic!("clean merge");
    };
    assert_ne!(sha, tip);
    assert_eq!(
        f.merge_into_branch(R, "train", &a).await.unwrap(),
        BranchMerge::Merged { sha: sha.clone() }
    );
    let unknown = f.merge_into_branch(R, "train", "nope").await;
    assert!(matches!(unknown, Err(ForgeError::NotFound { .. })));
}

#[tokio::test]
async fn the_budget_is_what_the_test_set() {
    let f = FakeForge::default();
    assert_eq!(f.budget(), None);
    let budget = bauherr_forge::Budget {
        limit: 5000,
        remaining: 3,
        reset_at: None,
        observed_at: at(1),
    };
    f.set_budget(Some(budget.clone()));
    assert_eq!(f.budget(), Some(budget));
}

fn transient() -> ForgeError {
    ForgeError::Transient {
        message: "boom".to_owned(),
        status: Some(502),
    }
}

fn failure(op: Op) -> Failure {
    Failure {
        op,
        error: transient(),
        repo: None,
        number: None,
        times: None,
        after_effect: false,
    }
}

#[tokio::test]
async fn a_failure_with_times_one_fails_one_call_then_clears() {
    let f = FakeForge::default();
    let t = f.create_issue(R, issue("a")).await.unwrap();
    f.fail(Failure {
        times: Some(1),
        ..failure(Op::AddLabels)
    });
    let l = vec!["a".to_owned()];
    assert_eq!(f.add_labels(R, t.number, &l).await, Err(transient()));
    assert!(f.get_issue(R, t.number).await.unwrap().labels.is_empty());
    f.add_labels(R, t.number, &l).await.unwrap();
}

#[tokio::test]
async fn a_failure_matches_repository_and_number_and_clear_failures_removes_it() {
    let f = FakeForge::default();
    let a = f.create_issue(R, issue("a")).await.unwrap();
    let b = f.create_issue(R, issue("b")).await.unwrap();
    let other = f.create_issue("o/other", issue("c")).await.unwrap();
    f.fail(Failure {
        repo: Some(R.to_owned()),
        number: Some(a.number),
        ..failure(Op::GetIssue)
    });
    assert_eq!(f.get_issue(R, a.number).await, Err(transient()));
    assert_eq!(f.get_issue(R, a.number).await, Err(transient()));
    f.get_issue(R, b.number).await.unwrap();
    f.get_issue("o/other", other.number).await.unwrap();
    f.clear_failures();
    f.get_issue(R, a.number).await.unwrap();
}

#[tokio::test]
async fn an_after_effect_failure_does_the_work_and_still_answers_with_the_error() {
    let (f, n) = with_pull().await;
    f.fail(Failure {
        after_effect: true,
        times: Some(1),
        ..failure(Op::MergePullRequest)
    });
    assert_eq!(f.merge_pull_request(R, n, "").await, Err(transient()));
    assert_eq!(
        f.get_pull_request(R, n).await.unwrap().state,
        PullState::Merged
    );
}

#[tokio::test]
async fn calls_record_op_repository_and_key_but_hooks_do_not() {
    let f = FakeForge::default();
    f.commit(R, "main", "a.txt", "a").unwrap();
    let t = f.create_issue(R, issue("a")).await.unwrap();
    f.get_issue(R, t.number).await.unwrap();
    f.get_file(R, "a.txt", None).await.unwrap();
    f.fail(failure(Op::ListTags));
    f.list_tags(R).await.unwrap_err();
    let calls: Vec<_> = f
        .calls()
        .into_iter()
        .map(|c| (c.op, c.repo, c.key))
        .collect();
    assert_eq!(
        calls,
        [
            (Op::CreateIssue, R.to_owned(), None),
            (Op::GetIssue, R.to_owned(), Some("1".to_owned())),
            (Op::GetFile, R.to_owned(), Some("a.txt".to_owned())),
            (Op::ListTags, R.to_owned(), None),
        ]
    );
}

#[tokio::test]
async fn repositories_appear_on_first_use_and_the_fake_reports_the_default_login() {
    let f = FakeForge::default();
    assert!(f.list_repositories().await.unwrap().is_empty());
    f.get_repository("b/two").await.unwrap();
    f.get_repository("a/one").await.unwrap();
    let names: Vec<_> = f
        .list_repositories()
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.full_name, r.default_branch, r.url))
        .collect();
    assert_eq!(
        names,
        [
            (
                "b/two".to_owned(),
                "main".to_owned(),
                "https://fake/b/two".to_owned()
            ),
            (
                "a/one".to_owned(),
                "main".to_owned(),
                "https://fake/a/one".to_owned()
            ),
        ]
    );
    assert_eq!(f.whoami().await.unwrap().as_deref(), Some("factory"));
}

#[tokio::test]
async fn an_unmergeable_pull_request_makes_its_head_conflict() {
    let (f, n) = with_pull().await;
    f.create_branch(R, "train", None).unwrap();
    let head = f.get_pull_request(R, n).await.unwrap().head_sha;
    f.set_mergeable(R, n, Some(false)).unwrap();
    assert_eq!(
        f.merge_into_branch(R, "train", &head).await.unwrap(),
        BranchMerge::Conflict
    );
}

#[tokio::test]
async fn set_checks_are_listed_for_their_commit_only() {
    let f = FakeForge::default();
    let sha = f.commit(R, "main", "a.txt", "a").unwrap();
    let check = Check {
        name: "ci".to_owned(),
        status: "completed".to_owned(),
        conclusion: Some("success".to_owned()),
        started_at: None,
        url: None,
    };
    f.set_checks(R, &sha, vec![check.clone()]);
    assert_eq!(f.list_checks(R, &sha).await.unwrap(), [check]);
    assert!(f.list_checks(R, "other").await.unwrap().is_empty());
}

#[tokio::test]
async fn a_pull_request_opened_after_acting_as_carries_that_author_and_flags() {
    let f = FakeForge::new(FakeOptions {
        trusted: Some(vec!["factory".to_owned()]),
        bots: vec!["robot".to_owned()],
        ..FakeOptions::default()
    });
    f.create_branch(R, "feat", None).unwrap();
    f.acting_as("robot");
    let n = f.open_pull_request(R, pull("feat")).await.unwrap().number;
    let got = &f.pull_requests(R)[0];
    assert_eq!(got.number, n);
    assert_eq!(got.author, "robot");
    assert!(!got.author_trusted);
    assert!(got.author_is_bot);
}

#[tokio::test]
async fn a_failure_with_times_two_fails_two_calls_then_clears() {
    let f = FakeForge::default();
    let t = f.create_issue(R, issue("a")).await.unwrap();
    f.fail(Failure {
        times: Some(2),
        ..failure(Op::GetIssue)
    });
    assert_eq!(f.get_issue(R, t.number).await, Err(transient()));
    assert_eq!(f.get_issue(R, t.number).await, Err(transient()));
    f.get_issue(R, t.number).await.unwrap();
}

#[tokio::test]
async fn the_wall_clock_stamps_whole_milliseconds() {
    let f = FakeForge::new(FakeOptions {
        wall_clock: true,
        ..FakeOptions::default()
    });
    let t = f.create_issue(R, issue("a")).await.unwrap();
    let got = f.get_issue(R, t.number).await.unwrap();
    assert_eq!(got.updated_at.timestamp_subsec_nanos() % 1_000_000, 0);
    let release = f.add_release(R, "v1", "s", "", None);
    assert_eq!(
        release.created_at.unwrap().timestamp_subsec_nanos() % 1_000_000,
        0
    );
}
