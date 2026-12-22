#![cfg(feature = "fake")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

//! The behavioural contract every forge driver must keep, run against the fake in both relation modes.

use bauherr_forge::fake::{FakeForge, FakeOptions};
use bauherr_forge::{
    BranchMerge, CloseReason, Forge, ForgeError, IssueState, NewIssue, NewPullRequest, PullState,
};

const REPO: &str = "acme/app";

fn fake(body_convention: bool) -> FakeForge {
    FakeForge::new(FakeOptions {
        user: Some("octo".to_owned()),
        body_convention,
        ..FakeOptions::default()
    })
}

fn new_issue(title: &str, body: &str, labels: &[&str]) -> NewIssue {
    NewIssue {
        title: format!("contract: {title}"),
        body: body.to_owned(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
    }
}

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|l| (*l).to_owned()).collect()
}

async fn create_and_get_round_trips(forge: &dyn Forge) {
    let made = forge
        .create_issue(REPO, new_issue("create", "hello", &["bauherr:test"]))
        .await
        .unwrap();
    let got = forge.get_issue(REPO, made.number).await.unwrap();
    assert_eq!(got.title, "contract: create");
    assert_eq!(got.body, "hello");
    assert_eq!(got.state, IssueState::Open);
    assert_eq!(got.labels, ["bauherr:test"]);
    assert!(got.assignees.is_empty());
    assert_eq!(got.parent, None);
    assert!(got.blocked_by.is_empty());
    assert_eq!(got.author, "octo");
    assert_eq!(got.created_at, got.updated_at);
    assert_eq!(got.closed_at, None);
    assert_eq!(got.close_reason, None);
}

async fn open_list_and_poll(forge: &dyn Forge) {
    let a = forge
        .create_issue(REPO, new_issue("list-a", "", &[]))
        .await
        .unwrap();
    let b = forge
        .create_issue(REPO, new_issue("list-b", "", &[]))
        .await
        .unwrap();
    forge
        .close_issue(REPO, b.number, CloseReason::Completed)
        .await
        .unwrap();
    let open: Vec<i64> = forge
        .list_open_issues(REPO)
        .await
        .unwrap()
        .iter()
        .map(|i| i.number)
        .collect();
    assert!(open.contains(&a.number) && !open.contains(&b.number));

    let all = forge.poll_issues(REPO, None).await.unwrap();
    assert!(all.iter().any(|i| i.number == b.number));
    let cursor = all.last().unwrap().updated_at;
    let later = forge
        .create_issue(REPO, new_issue("poll", "", &[]))
        .await
        .unwrap();
    let again = forge.poll_issues(REPO, Some(cursor)).await.unwrap();
    assert!(again.iter().any(|i| i.number == later.number));
    assert!(again.len() <= all.len());
    assert!(again.iter().all(|i| i.updated_at >= cursor));
    assert!(again.windows(2).all(|w| w[0].updated_at <= w[1].updated_at));
}

async fn comments(forge: &dyn Forge) {
    let t = forge
        .create_issue(REPO, new_issue("comment", "", &[]))
        .await
        .unwrap();
    let c = forge
        .comment_on_issue(REPO, t.number, "first")
        .await
        .unwrap();
    assert_eq!(c.body, "first");
    let listed = forge
        .list_issue_comments(REPO, t.number, None)
        .await
        .unwrap();
    assert_eq!(
        listed.iter().map(|c| c.body.as_str()).collect::<Vec<_>>(),
        ["first"]
    );
    let edited = forge
        .update_issue_comment(REPO, t.number, &c.id, "second")
        .await
        .unwrap();
    assert_eq!(edited.body, "second");
}

async fn labels_tolerate_absent_ones(forge: &dyn Forge) {
    let t = forge
        .create_issue(REPO, new_issue("labels", "", &[]))
        .await
        .unwrap();
    forge
        .add_labels(REPO, t.number, &labels(&["bauherr:a", "bauherr:b"]))
        .await
        .unwrap();
    forge
        .remove_labels(
            REPO,
            t.number,
            &labels(&["bauherr:a", "bauherr:never-there"]),
        )
        .await
        .unwrap();
    assert_eq!(
        forge.get_issue(REPO, t.number).await.unwrap().labels,
        ["bauherr:b"]
    );
}

async fn closes_with_every_reason(forge: &dyn Forge, body_convention: bool) {
    for (reason, word) in [
        (CloseReason::Completed, "completed"),
        (CloseReason::NotPlanned, "not_planned"),
        (CloseReason::Duplicate, "duplicate"),
    ] {
        let t = forge
            .create_issue(REPO, new_issue(word, "", &[]))
            .await
            .unwrap();
        forge.close_issue(REPO, t.number, reason).await.unwrap();
        let got = forge.get_issue(REPO, t.number).await.unwrap();
        assert_eq!(got.state, IssueState::Closed);
        assert_eq!(got.close_reason, Some(reason));
        assert!(got.closed_at.is_some());
        let label = format!("bauherr:close-reason:{word}");
        assert_eq!(got.labels.contains(&label), body_convention);
    }
}

async fn sub_issues_and_blockers(forge: &dyn Forge) {
    let parent = forge
        .create_issue(REPO, new_issue("parent", "text", &[]))
        .await
        .unwrap();
    let child = forge
        .create_issue(REPO, new_issue("child", "text", &[]))
        .await
        .unwrap();
    let other = forge
        .create_issue(REPO, new_issue("other-parent", "", &[]))
        .await
        .unwrap();
    forge
        .add_sub_issue(REPO, parent.number, child.number)
        .await
        .unwrap();
    forge
        .add_blocked_by(REPO, child.number, parent.number)
        .await
        .unwrap();
    let got = forge.get_issue(REPO, child.number).await.unwrap();
    assert_eq!(got.parent, Some(parent.number));
    assert_eq!(got.blocked_by, [parent.number]);
    assert_eq!(got.body, "text");
    assert_eq!(
        forge.get_issue(REPO, parent.number).await.unwrap().parent,
        None
    );

    let second_parent = forge.add_sub_issue(REPO, other.number, child.number).await;
    assert!(matches!(
        second_parent,
        Err(ForgeError::Rejected { status: 422, .. })
    ));
    let twice = forge
        .add_blocked_by(REPO, child.number, parent.number)
        .await;
    assert!(matches!(
        twice,
        Err(ForgeError::Rejected { status: 422, .. })
    ));

    forge
        .remove_sub_issue(REPO, parent.number, child.number)
        .await
        .unwrap();
    forge
        .remove_blocked_by(REPO, child.number, parent.number)
        .await
        .unwrap();
    forge
        .remove_blocked_by(REPO, child.number, parent.number)
        .await
        .unwrap();
    let got = forge.get_issue(REPO, child.number).await.unwrap();
    assert_eq!(got.parent, None);
    assert!(got.blocked_by.is_empty());
    assert_eq!(got.body, "text");
}

async fn repositories(forge: &dyn Forge) {
    let r = forge.get_repository(REPO).await.unwrap();
    assert_eq!(r.full_name, REPO);
    assert!(!r.default_branch.is_empty());
    let listed = forge.list_repositories().await.unwrap();
    assert!(listed.iter().any(|x| x.full_name == REPO));
}

async fn branch_pull_request_files_checks(forge: &dyn Forge, fake: &FakeForge) {
    let base = forge.get_repository(REPO).await.unwrap().default_branch;
    let tip = forge.get_branch(REPO, &base).await.unwrap().unwrap().sha;
    let branch = fake.create_branch(REPO, "feat", None).unwrap();
    assert_eq!(branch.sha, tip);
    fake.commit(REPO, "feat", "contract/hello.txt", "hello\n")
        .unwrap();
    let pr = forge
        .open_pull_request(
            REPO,
            NewPullRequest {
                title: "contract PR".to_owned(),
                body: "b".to_owned(),
                head: "feat".to_owned(),
                base: base.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(pr.state, PullState::Open);
    let got = forge.get_pull_request(REPO, pr.number).await.unwrap();
    assert_eq!(
        (got.head.as_str(), got.base.as_str()),
        ("feat", base.as_str())
    );
    let open = forge.list_open_pull_requests(REPO, 1, 30).await.unwrap();
    assert!(open.iter().any(|p| p.number == pr.number));

    let review = forge
        .review_pull_request(REPO, pr.number, "review summary")
        .await
        .unwrap();
    assert_eq!(review.body, "review summary");
    let thread = fake.pull_request_comments(REPO, pr.number).unwrap();
    assert!(thread.iter().any(|c| c.body == "review summary"));

    let listing = forge.list_files(REPO, Some("feat")).await.unwrap();
    assert_eq!(listing.paths, ["contract/hello.txt"]);
    assert_eq!(listing.commit, got.head_sha);
    assert_eq!(
        forge
            .get_file(REPO, "contract/hello.txt", Some("feat"))
            .await
            .unwrap(),
        "hello\n"
    );
    assert!(
        forge
            .list_checks(REPO, &got.head_sha)
            .await
            .unwrap()
            .is_empty()
    );

    let merged = forge
        .merge_pull_request(REPO, pr.number, &got.head_sha)
        .await
        .unwrap();
    let after = forge.get_pull_request(REPO, pr.number).await.unwrap();
    assert_eq!(after.state, PullState::Merged);
    assert_eq!(after.merge_sha, Some(merged));
}

async fn files_round_trip(forge: &dyn Forge, fake: &FakeForge) {
    fake.create_branch(REPO, "files", None).unwrap();
    let path = "contract/doc é.md";
    fake.commit(REPO, "files", path, "# One\n").unwrap();
    fake.commit(REPO, "files", path, "# Two\n").unwrap();
    assert_eq!(
        forge.get_file(REPO, path, Some("files")).await.unwrap(),
        "# Two\n"
    );
    assert!(forge.file_exists(REPO, path, "files").await.unwrap());
    assert!(!forge.file_exists(REPO, "nope.md", "files").await.unwrap());
    let missing = forge.get_file(REPO, "nope.md", Some("files")).await;
    assert!(matches!(missing, Err(ForgeError::NotFound { .. })));
    let listing = forge.list_files(REPO, Some("files")).await.unwrap();
    assert!(listing.paths.iter().any(|p| p == path) && !listing.commit.is_empty());
}

async fn train_branch(forge: &dyn Forge, fake: &FakeForge) {
    let main = forge.get_branch(REPO, "main").await.unwrap().unwrap().sha;
    let mut heads = Vec::new();
    for (i, (file, content)) in [("a.txt", "x"), ("b.txt", "y"), ("a.txt", "z")]
        .into_iter()
        .enumerate()
    {
        let name = format!("t{i}");
        fake.create_branch(REPO, &name, Some("main")).unwrap();
        heads.push(fake.commit(REPO, &name, file, content).unwrap());
    }
    fake.create_branch(REPO, "train", Some("main")).unwrap();
    let first = forge
        .merge_into_branch(REPO, "train", &heads[0])
        .await
        .unwrap();
    let BranchMerge::Merged { sha } = &first else {
        panic!("first head must merge");
    };
    assert_ne!(*sha, main);
    assert_eq!(
        forge
            .merge_into_branch(REPO, "train", &heads[0])
            .await
            .unwrap(),
        first
    );
    assert!(matches!(
        forge
            .merge_into_branch(REPO, "train", &heads[1])
            .await
            .unwrap(),
        BranchMerge::Merged { .. }
    ));
    assert_eq!(
        forge
            .merge_into_branch(REPO, "train", &heads[2])
            .await
            .unwrap(),
        BranchMerge::Conflict
    );
}

async fn run(body_convention: bool) {
    let fake = fake(body_convention);
    let forge: &dyn Forge = &fake;
    create_and_get_round_trips(forge).await;
    open_list_and_poll(forge).await;
    comments(forge).await;
    labels_tolerate_absent_ones(forge).await;
    closes_with_every_reason(forge, body_convention).await;
    sub_issues_and_blockers(forge).await;
    repositories(forge).await;
    branch_pull_request_files_checks(forge, &fake).await;
    files_round_trip(forge, &fake).await;
    train_branch(forge, &fake).await;
}

#[tokio::test]
async fn fake_native_relations_keep_the_contract() {
    run(false).await;
}

#[tokio::test]
async fn fake_body_convention_keeps_the_contract() {
    run(true).await;
}
