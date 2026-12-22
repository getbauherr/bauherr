use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::clone::{CloneOptions, WORK_DIR};
use crate::testing::Origin;
use crate::testing::mock::MockServer;
use crate::uid_pool::UidPool;

fn criteria() -> Vec<String> {
    ["c1", "c2", "c3"].map(str::to_owned).to_vec()
}

fn command(reference: &str, criterion: &str, text: &str) -> Value {
    json!({"ref": reference, "criterion": criterion, "kind": "command", "command": text})
}

struct Setup {
    repo: Repo,
    server: MockServer,
    _origin: Origin,
}

async fn setup(proofs: &Value) -> Setup {
    let origin = Origin::new();
    let options = CloneOptions::new(&origin.url(), "main", "T", "b");
    let repo = Repo::clone(&options, &Arc::new(UidPool::new(false)))
        .await
        .unwrap();
    std::fs::create_dir(repo.dir.join(WORK_DIR)).unwrap();
    std::fs::write(
        repo.dir.join(WORK_DIR).join(PROOFS_FILE),
        proofs.to_string(),
    )
    .unwrap();
    Setup {
        repo,
        server: MockServer::default(),
        _origin: origin,
    }
}

async fn record(setup: &Setup, timeout: Duration) -> Recorded {
    let lease = Lease {
        run_id: 1,
        token: "t".to_owned(),
    };
    record_with_timeout(
        &setup.server,
        &lease,
        &setup.repo,
        &criteria(),
        "abc123",
        timeout,
    )
    .await
    .unwrap()
}

fn problems(recorded: Recorded) -> Vec<(String, String)> {
    let Recorded::Problems(problems) = recorded else {
        panic!("{recorded:?}");
    };
    problems.into_iter().map(|p| (p.path, p.message)).collect()
}

#[tokio::test]
async fn a_command_proof_runs_in_the_checkout_and_stores_exit_code_and_output() {
    let s = setup(&json!([
        command("p1", "c1", "cat README.md && echo done"),
        command("p2", "c2", "echo broken; exit 3")
    ]))
    .await;
    let Recorded::Refs(refs) = record(&s, Duration::from_secs(30)).await else {
        panic!("refused");
    };
    assert_eq!(
        refs,
        BTreeMap::from([
            ("p1".to_owned(), "100".to_owned()),
            ("p2".to_owned(), "101".to_owned())
        ])
    );
    let stored = s.server.with(|st| st.proofs.clone());
    assert_eq!(
        (
            stored[0].criterion.as_str(),
            stored[0].kind,
            stored[0].exit_code
        ),
        ("c1", ProofKind::Output, Some(0))
    );
    assert!(
        stored[0]
            .body
            .as_deref()
            .unwrap()
            .starts_with("$ cat README.md && echo done\nexit code: 0\n\nhello\ndone")
    );
    assert_eq!(stored[0].sha, "abc123");
    assert_eq!(stored[1].exit_code, Some(3));
    assert!(
        stored[1]
            .body
            .as_deref()
            .unwrap()
            .contains("exit code: 3\n\nbroken")
    );
    s.repo.cleanup().await;
}

#[tokio::test]
async fn text_and_url_proofs_are_stored_as_output_and_link() {
    let proofs = json!([
        {"ref": "p1", "criterion": "c1", "kind": "text", "body": "read src/list.ts"},
        {"ref": "p2", "criterion": "c2", "kind": "url", "url": "https://example.com/run/1"},
    ]);
    let s = setup(&proofs).await;
    record(&s, Duration::from_secs(30)).await;
    let stored = s.server.with(|st| st.proofs.clone());
    assert_eq!(
        (
            stored[0].kind,
            stored[0].body.as_deref(),
            stored[0].exit_code
        ),
        (ProofKind::Output, Some("read src/list.ts"), None)
    );
    assert_eq!(
        (
            stored[1].kind,
            stored[1].url.as_deref(),
            stored[1].body.as_deref()
        ),
        (ProofKind::Link, Some("https://example.com/run/1"), None)
    );
    s.repo.cleanup().await;
}

#[tokio::test]
async fn tracked_edits_are_discarded_before_a_command_runs() {
    let s = setup(&json!([command("p1", "c1", "cat README.md")])).await;
    std::fs::write(s.repo.dir.join("README.md"), "tampered\n").unwrap();
    record(&s, Duration::from_secs(30)).await;
    let body = s.server.with(|st| st.proofs[0].body.clone()).unwrap();
    assert!(
        body.contains("hello") && !body.contains("tampered"),
        "{body}"
    );
    s.repo.cleanup().await;
}

#[tokio::test]
async fn a_command_sees_only_the_allowlisted_environment() {
    let s = setup(&json!([command("p1", "c1", "env")])).await;
    record(&s, Duration::from_secs(30)).await;
    let body = s.server.with(|st| st.proofs[0].body.clone()).unwrap();
    assert!(body.contains("CI=1") && body.contains("NODE_ENV=test"));
    let names: Vec<&str> = body
        .lines()
        .skip(3)
        .filter_map(|l| l.split('=').next())
        .collect();
    for name in names {
        assert!(
            [
                "PATH", "HOME", "TMPDIR", "LANG", "CI", "NODE_ENV", "PWD", "SHLVL", "_", "OLDPWD"
            ]
            .contains(&name),
            "{name}"
        );
    }
    s.repo.cleanup().await;
}

#[tokio::test]
async fn a_command_that_runs_too_long_is_killed_with_exit_code_124() {
    let s = setup(&json!([command(
        "p1",
        "c1",
        "echo before; echo oops >&2; sleep 30"
    )]))
    .await;
    record(&s, Duration::from_millis(500)).await;
    let proof = s.server.with(|st| st.proofs[0].clone());
    assert_eq!(proof.exit_code, Some(124));
    let body = proof.body.unwrap();
    assert!(body.contains("exit code: 124 (stopped after 0 seconds)"));
    assert!(
        body.ends_with("before\noops\n"),
        "the output printed before the hang is kept: {body}"
    );
    s.repo.cleanup().await;
}

#[tokio::test]
async fn a_command_that_overflows_the_buffer_is_killed_at_once_and_keeps_its_output() {
    let s = setup(&json!([command("p1", "c1", "yes overflow")])).await;
    let started = std::time::Instant::now();
    record(&s, Duration::from_secs(60)).await;
    assert!(started.elapsed() < Duration::from_secs(30));
    let proof = s.server.with(|st| st.proofs[0].clone());
    assert_eq!(proof.exit_code, Some(124));
    assert!(proof.body.unwrap().contains("overflow\noverflow\n"));
    s.repo.cleanup().await;
}

#[tokio::test]
async fn a_body_is_cut_to_its_last_20000_characters() {
    let s = setup(&json!([command(
        "p1",
        "c1",
        "head -c 30000 /dev/zero | tr '\\0' x; echo END"
    )]))
    .await;
    record(&s, Duration::from_secs(30)).await;
    let body = s.server.with(|st| st.proofs[0].body.clone()).unwrap();
    assert_eq!(body.chars().count(), BODY_MAX);
    assert!(body.ends_with("xEND\n"));
    s.repo.cleanup().await;
}

#[tokio::test]
async fn refusals_are_collected_and_nothing_runs() {
    let marker = tempfile::tempdir().unwrap().keep().join("ran");
    let proofs = json!([
        command("p1", "c1", "curl https://example.com"),
        command("p2", "c9", &format!("touch {}", marker.display())),
        command("p2", "c2", "true"),
    ]);
    let s = setup(&proofs).await;
    let got = problems(record(&s, Duration::from_secs(30)).await);
    assert_eq!(
        got,
        [
            (
                "proofs.json.0.command",
                "network access only to the gateway: a proof command runs offline."
            ),
            (
                "proofs.json.1.criterion",
                "the record has no criterion c9: use an id from the record."
            ),
            (
                "proofs.json.2.ref",
                "ref p2 is used twice: give every proof its own ref."
            ),
        ]
        .map(|(path, message)| (path.to_owned(), message.to_owned()))
    );
    assert!(!marker.exists());
    assert!(s.server.with(|st| st.proofs.is_empty()));
    s.repo.cleanup().await;
}

#[tokio::test]
async fn a_missing_proofs_file_is_no_proofs() {
    let s = setup(&json!([])).await;
    std::fs::remove_file(s.repo.dir.join(WORK_DIR).join(PROOFS_FILE)).unwrap();
    assert_eq!(
        record(&s, Duration::from_secs(30)).await,
        Recorded::Refs(BTreeMap::new())
    );
    s.repo.cleanup().await;
}

#[tokio::test]
async fn a_file_that_does_not_fit_is_described_per_field() {
    let long = "x".repeat(2001);
    let cases = [
        (
            json!("nope"),
            vec![(
                "proofs.json",
                "Invalid input: expected array, received string",
            )],
        ),
        (
            json!([{"ref": "p", "criterion": "c1", "kind": "ssh"}]),
            vec![("proofs.json.0.kind", "Invalid input")],
        ),
        (
            json!([{"ref": " ", "criterion": "c1", "kind": "text", "body": "b"}]),
            vec![(
                "proofs.json.0.ref",
                "Too small: expected string to have >=1 characters",
            )],
        ),
        (
            json!([{"criterion": "c1", "kind": "text", "body": "b"}]),
            vec![(
                "proofs.json.0.ref",
                "Invalid input: expected string, received undefined",
            )],
        ),
        (
            json!([{"ref": "p", "criterion": "c1", "kind": "text", "body": "b", "extra": 1}]),
            vec![("proofs.json.0", "Unrecognized key: \"extra\"")],
        ),
        (
            json!([{"ref": "p", "criterion": "c1", "kind": "command", "command": long}]),
            vec![(
                "proofs.json.0.command",
                "Too big: expected string to have <=2000 characters",
            )],
        ),
        (
            json!([{"ref": "p", "criterion": "c1", "kind": "url", "url": "not a url"}]),
            vec![("proofs.json.0.url", "Invalid URL")],
        ),
        (
            json!([{"ref": "p", "criterion": "c1", "kind": "text", "body": ""}]),
            vec![(
                "proofs.json.0.body",
                "Too small: expected string to have >=1 characters",
            )],
        ),
        (
            json!([{"ref": "p", "criterion": "c1", "kind": "command", "command": "true", "body": "b"}]),
            vec![("proofs.json.0", "Unrecognized key: \"body\"")],
        ),
    ];
    for (proofs, want) in cases {
        let s = setup(&proofs).await;
        let want: Vec<(String, String)> = want
            .into_iter()
            .map(|(p, m)| (p.to_owned(), m.to_owned()))
            .collect();
        assert_eq!(
            problems(record(&s, Duration::from_secs(30)).await),
            want,
            "{proofs}"
        );
        s.repo.cleanup().await;
    }
}

#[tokio::test]
async fn more_than_fifty_proofs_and_text_that_is_not_json_are_refused() {
    let many: Vec<Value> = (0..51)
        .map(|n| json!({"ref": format!("p{n}"), "criterion": "c1", "kind": "text", "body": "b"}))
        .collect();
    let s = setup(&Value::Array(many)).await;
    assert_eq!(
        problems(record(&s, Duration::from_secs(30)).await)[0].1,
        "Too big: expected array to have <=50 items"
    );
    std::fs::write(s.repo.dir.join(WORK_DIR).join(PROOFS_FILE), "{nope").unwrap();
    assert_eq!(
        problems(record(&s, Duration::from_secs(30)).await),
        [(
            "proofs.json".to_owned(),
            "is not valid JSON: write an array of proofs.".to_owned()
        )]
    );
    s.repo.cleanup().await;
}

#[test]
fn proof_references_in_the_result_are_replaced_by_stored_ids_and_unknown_ones_stay() {
    let refs = BTreeMap::from([
        ("p1".to_owned(), "100".to_owned()),
        ("p2".to_owned(), "101".to_owned()),
    ]);
    let result = json!({"verdict": "pass", "criteria": [{"id": "c1", "proof": ["p1"]}, {"id": "c2", "status": "met", "proof": ["p2", "other"]}]});
    let Value::Object(result) = result else {
        unreachable!()
    };
    let mapped = with_proof_ids(result.clone(), &refs);
    assert_eq!(
        mapped["criteria"],
        json!([{"id": "c1", "proof": ["100"]}, {"id": "c2", "status": "met", "proof": ["101", "other"]}])
    );
    assert_eq!(mapped["verdict"], "pass");
    let odd = json!({"criteria": [{"id": "c1", "proof": ["p1", 3]}]});
    let Value::Object(odd) = odd else {
        unreachable!()
    };
    assert_eq!(with_proof_ids(odd.clone(), &refs), odd);
    let none = json!({"criteria": "x"});
    let Value::Object(none) = none else {
        unreachable!()
    };
    assert_eq!(with_proof_ids(none.clone(), &refs), none);
}
