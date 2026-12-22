#![allow(clippy::unwrap_used, clippy::expect_used)]

mod github_support;

use base64::Engine;
use bauherr_forge::{BranchMerge, ForgeError, ForgeRead, ForgeWrite};
use github_support::{json, serve, status};
use serde_json::json;

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

#[tokio::test]
async fn whoami_reads_the_login_and_user_exists_tells_404_from_found() {
    let f = serve(|_, target, _| match target {
        "/user" => json(&json!({"login": "factory"})),
        "/users/some%20one" => json(&json!({})),
        _ => status(404),
    })
    .await;
    assert_eq!(f.github.whoami().await.unwrap(), Some("factory".to_owned()));
    assert!(f.github.user_exists("some one").await.unwrap());
    assert!(!f.github.user_exists("nobody").await.unwrap());
}

#[tokio::test]
async fn reads_whether_a_branch_is_protected() {
    for value in [true, false] {
        let f = serve(move |_, target, _| match target {
            "/repos/o/r/branches/main" => json(&json!({"protected": value})),
            _ => status(404),
        })
        .await;
        assert_eq!(
            f.github.is_branch_protected("o/r", "main").await.unwrap(),
            Some(value)
        );
    }
}

#[tokio::test]
async fn required_checks_are_the_protection_contexts_then_the_rule_contexts_once_each() {
    let branch = json!({
        "protected": true,
        "protection": {"required_status_checks": {"contexts": ["check", "e2e", ""]}},
    });
    let rule = |context: &str| json!([{"type": "required_status_checks", "parameters": {"required_status_checks": [{"context": context}]}}, {"type": "other"}]);
    let cases = [
        (json!([]), vec!["check", "e2e"]),
        (rule("e2e"), vec!["check", "e2e"]),
        (rule("lint"), vec!["check", "e2e", "lint"]),
    ];
    for (rules, expected) in cases {
        let branch = branch.clone();
        let f = serve(move |_, target, _| match target {
            "/repos/o/r/branches/main" => json(&branch),
            "/repos/o/r/rules/branches/main" => json(&rules),
            _ => status(404),
        })
        .await;
        assert_eq!(
            f.github.required_checks("o/r", "main").await.unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn rules_missing_from_the_plan_mean_no_required_checks_but_other_403_is_an_error() {
    let plan = serve(|_, _, _| {
        wiremock::ResponseTemplate::new(403)
            .set_body_string("Upgrade to GitHub Pro or make this repository public")
    })
    .await;
    assert_eq!(
        plan.github.required_checks("o/r", "main").await.unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(plan.calls().await.len(), 1);

    let other = serve(|_, _, _| {
        wiremock::ResponseTemplate::new(403).set_body_string("Resource not accessible")
    })
    .await;
    let error = other
        .github
        .required_checks("o/r", "main")
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ForgeError::Unauthorized { message, status: 403 } if message.contains("Resource not accessible")),
        "{error:?}"
    );
}

#[tokio::test]
async fn file_exists_tells_an_existing_file_from_a_missing_one() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r/contents/AGENTS.md?ref=main" => json(&json!({"type": "file"})),
        _ => status(404),
    })
    .await;
    assert!(
        f.github
            .file_exists("o/r", "AGENTS.md", "main")
            .await
            .unwrap()
    );
    assert!(
        !f.github
            .file_exists("o/r", "CLAUDE.md", "main")
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn counts_yml_and_yaml_issue_forms_and_skips_the_chooser_config_and_other_files() {
    let mut entries: Vec<_> = [
        "bug.yml",
        "idea.yaml",
        "config.yml",
        "config.yaml",
        "old.md",
        ".yml",
    ]
    .iter()
    .map(|name| json!({"type": "file", "name": name}))
    .collect();
    entries.push(json!({"type": "dir", "name": "x.yml"}));
    let f = serve(move |_, target, _| match target {
        "/repos/o/r/contents/.github/ISSUE_TEMPLATE?ref=main" => json(&json!(entries)),
        _ => status(404),
    })
    .await;
    assert_eq!(f.github.count_issue_forms("o/r", "main").await.unwrap(), 2);
    assert_eq!(f.github.count_issue_forms("o/r", "other").await.unwrap(), 0);
}

#[tokio::test]
async fn list_files_resolves_the_commit_asks_for_the_recursive_tree_and_keeps_blobs() {
    let f = serve(|_, target, _| {
        if target.starts_with("/repos/o/r/commits/") {
            json(&json!({"sha": "c1", "commit": {"tree": {"sha": "t1"}}}))
        } else {
            json(&json!({
                "truncated": true,
                "tree": [{"type": "blob", "path": "a b/x.md"}, {"type": "tree", "path": "a b"}],
            }))
        }
    })
    .await;
    let listing = f.github.list_files("o/r", Some("feat/x")).await.unwrap();
    assert_eq!(listing.commit, "c1");
    assert_eq!(listing.paths, ["a b/x.md"]);
    assert!(listing.truncated);
    assert_eq!(
        f.lines().await,
        [
            "GET /repos/o/r/commits/feat%2Fx",
            "GET /repos/o/r/git/trees/t1?recursive=1"
        ]
    );
}

#[tokio::test]
async fn list_files_without_a_ref_starts_at_the_default_branch() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r" => json(&json!({"default_branch": "trunk"})),
        "/repos/o/r/commits/trunk" => {
            json(&json!({"sha": "c1", "commit": {"tree": {"sha": "t1"}}}))
        }
        _ => json(&json!({"tree": []})),
    })
    .await;
    let listing = f.github.list_files("o/r", None).await.unwrap();
    assert!(!listing.truncated);
    assert_eq!(f.calls().await.len(), 3);
}

#[tokio::test]
async fn get_file_encodes_each_segment_and_decodes_base64_with_line_breaks() {
    let wrapped = format!("{}\n{}", &b64("héllo wörld")[..8], &b64("héllo wörld")[8..]);
    let f =
        serve(move |_, _, _| json(&json!({"encoding": "base64", "content": wrapped, "sha": "s1"})))
            .await;
    assert_eq!(
        f.github
            .get_file("o/r", "dir x/a#b.md", Some("c1"))
            .await
            .unwrap(),
        "héllo wörld"
    );
    assert_eq!(
        f.lines().await,
        ["GET /repos/o/r/contents/dir%20x/a%23b.md?ref=c1"]
    );
}

#[tokio::test]
async fn get_file_falls_back_to_the_blob_for_files_over_1_mb_and_reports_a_missing_one() {
    let big = b64("big");
    let f = serve(move |_, target, _| {
        if target.contains("/git/blobs/") {
            json(&json!({"content": big}))
        } else if target.contains("missing") {
            status(404)
        } else {
            json(&json!({"encoding": "none", "content": "", "sha": "s2"}))
        }
    })
    .await;
    assert_eq!(
        f.github.get_file("o/r", "big.md", None).await.unwrap(),
        "big"
    );
    assert_eq!(
        f.lines().await,
        [
            "GET /repos/o/r/contents/big.md",
            "GET /repos/o/r/git/blobs/s2"
        ]
    );
    let error = f
        .github
        .get_file("o/r", "missing.md", None)
        .await
        .unwrap_err();
    assert!(matches!(error, ForgeError::NotFound { .. }));
}

#[tokio::test]
async fn merge_into_branch_reads_the_new_tip_the_current_tip_or_a_conflict() {
    let cases = [(201u16, "m1"), (204, "tip")];
    for (code, expected) in cases {
        let f = serve(move |method, target, _| match (method, target) {
            ("POST", _) if code == 201 => {
                wiremock::ResponseTemplate::new(201).set_body_json(json!({"sha": "m1"}))
            }
            ("POST", _) => wiremock::ResponseTemplate::new(204),
            _ => json(&json!({"object": {"sha": "tip"}})),
        })
        .await;
        let merged = f
            .github
            .merge_into_branch("o/r", "bauherr/9-epic", "h1abcdef9")
            .await
            .unwrap();
        assert_eq!(
            merged,
            BranchMerge::Merged {
                sha: expected.to_owned()
            }
        );
        let calls = f.calls().await;
        assert_eq!(calls[0].target, "/repos/o/r/merges");
        assert_eq!(
            calls[0].body,
            json!({"base": "bauherr/9-epic", "head": "h1abcdef9", "commit_message": "bauherr train: merge h1abcde"})
        );
        if code == 204 {
            assert_eq!(calls[1].target, "/repos/o/r/git/ref/heads/bauherr/9-epic");
        }
    }
    let conflict = serve(|_, _, _| status(409)).await;
    assert_eq!(
        conflict
            .github
            .merge_into_branch("o/r", "main", "h1")
            .await
            .unwrap(),
        BranchMerge::Conflict
    );
    let broken = serve(|_, _, _| status(500)).await;
    assert!(matches!(
        broken.github.merge_into_branch("o/r", "main", "h1").await,
        Err(ForgeError::Transient {
            status: Some(500),
            ..
        })
    ));
}

#[tokio::test]
async fn tag_sha_is_none_for_404_and_422_and_an_error_otherwise() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r/commits/v1" => json(&json!({"sha": "a1"})),
        "/repos/o/r/commits/odd" => status(422),
        "/repos/o/r/commits/bad%2Ftag" => status(401),
        _ => status(404),
    })
    .await;
    assert_eq!(
        f.github.tag_sha("o/r", "v1").await.unwrap(),
        Some("a1".to_owned())
    );
    assert_eq!(f.github.tag_sha("o/r", "v9").await.unwrap(), None);
    assert_eq!(f.github.tag_sha("o/r", "odd").await.unwrap(), None);
    assert!(f.github.tag_sha("o/r", "bad/tag").await.is_err());
}

#[tokio::test]
async fn reads_branch_commit_date_tags_write_access_and_repositories() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r/branches/main" => json(&json!({"commit": {"sha": "b1"}})),
        "/repos/o/r/commits/abc" => {
            json(&json!({"commit": {"committer": {"date": "2026-11-19T10:00:00Z"}}}))
        }
        "/repos/o/r/tags?per_page=100" => json(&json!([{"name": "v1"}, {"name": "v2"}])),
        "/repos/o/r" => json(&json!({
            "full_name": "o/r", "default_branch": "main", "html_url": "https://github.com/o/r",
            "permissions": {"push": true},
        })),
        "/user/repos?per_page=100" => {
            json(&json!([{"full_name": "o/r", "default_branch": "main", "html_url": "u"}]))
        }
        _ => status(404),
    })
    .await;
    let branch = f.github.get_branch("o/r", "main").await.unwrap().unwrap();
    assert_eq!((branch.name.as_str(), branch.sha.as_str()), ("main", "b1"));
    assert!(f.github.get_branch("o/r", "gone").await.unwrap().is_none());
    assert_eq!(
        f.github
            .get_commit_date("o/r", "abc")
            .await
            .unwrap()
            .to_rfc3339(),
        "2026-11-19T10:00:00+00:00"
    );
    assert_eq!(f.github.list_tags("o/r").await.unwrap(), ["v1", "v2"]);
    assert!(f.github.can_write("o/r").await.unwrap());
    assert_eq!(
        f.github.get_repository("o/r").await.unwrap().url,
        "https://github.com/o/r"
    );
    assert_eq!(f.github.list_repositories().await.unwrap().len(), 1);
}

#[tokio::test]
async fn can_write_is_false_without_push_rights() {
    let f = serve(|_, _, _| json(&json!({"permissions": {"push": false}}))).await;
    assert!(!f.github.can_write("o/r").await.unwrap());
}

#[tokio::test]
async fn get_file_drops_an_incomplete_base64_tail_and_reads_the_url_safe_alphabet() {
    let f = serve(|_, _, _| {
        json(&json!({"encoding": "base64", "content": "aGVsbG8gd29ybGQhA", "sha": "s"}))
    })
    .await;
    assert_eq!(
        f.github.get_file("o/r", "a", None).await.unwrap(),
        "hello world!"
    );
}
