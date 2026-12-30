use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use base64::Engine as _;

use super::*;
use crate::server::{Beat, Outcome, Problem, Sealed, Verdict};
use crate::testing::mock::{MockServer, work};
use crate::testing::{FakeClaude, Origin, emit, git};
use crate::uid_pool::{FIRST_RUN_UID, UidPool};

fn stream(text: &str, is_error: bool, cost: f64) -> Vec<String> {
    let line = json!({"type": "result", "subtype": "success", "is_error": is_error, "session_id": "s",
        "result": text, "total_cost_usd": cost, "usage": {"input_tokens": 1}});
    vec![line.to_string()]
}

fn agent(act: &str, cost: f64) -> String {
    format!("{act}\n{}", emit(&stream("done", false, cost)))
}

const WRITE_RESULT: &str = "mkdir -p .bauherr; echo '{\"summary\":\"ok\"}' > .bauherr/result.json";

struct Run {
    server: Arc<MockServer>,
    fake: FakeClaude,
    origin: Origin,
    config: RunnerConfig,
    parent: tempfile::TempDir,
}

fn run(turns: &[String]) -> Run {
    let fake = FakeClaude::new(turns);
    let mut config = RunnerConfig::new(
        fake.bin(),
        PathBuf::from("/opt/bauherr"),
        Some("http://127.0.0.1:1".to_owned()),
    );
    config.uids = Arc::new(UidPool::new(false));
    config.turn_timeout = Duration::from_secs(20);
    let parent = tempfile::tempdir().unwrap();
    config.checkout_parent = parent.path().to_path_buf();
    Run {
        parent,
        server: Arc::default(),
        fake,
        origin: Origin::new(),
        config,
    }
}

impl Run {
    async fn work(&self, work: Work) -> Ended {
        work_run(self.server.as_ref(), &self.config, work).await
    }

    fn checkout_is_gone(&self) -> bool {
        std::fs::read_dir(self.parent.path())
            .unwrap()
            .next()
            .is_none()
    }
}

fn build(run: &Run) -> Work {
    work(
        &run.origin.url(),
        "build",
        "builder",
        Some("Add the thing (#7)"),
    )
}

fn steps(run: &Run) -> Vec<String> {
    run.server
        .with(|s| s.heartbeats.iter().filter_map(|b| b.step.clone()).collect())
}

fn failed_reason(run: &Run) -> String {
    run.server.with(|s| match s.submits.last() {
        Some(Outcome::Failed { reason }) => reason.clone(),
        other => panic!("not failed: {other:?}"),
    })
}

#[tokio::test]
async fn a_build_run_pushes_the_change_and_submits_the_result_with_the_facts() {
    let run = run(&[agent(
        &format!("{WRITE_RESULT}; echo hi > new.txt; cp .bauherr/SKILL.md \"$d/skill\""),
        0.02,
    )]);
    assert_eq!(run.work(build(&run)).await, Ended::Accepted);
    let (outcome, tokens) = run.server.with(|s| (s.submits.clone(), s.tokens));
    let head = run.origin.git(&["rev-parse", "bauherr/7-7"]);
    let [
        Outcome::Result {
            result,
            sealed:
                Some(Sealed {
                    head_sha,
                    patch_id,
                    pushed,
                }),
        },
    ] = outcome.as_slice()
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(result, &json!({"summary": "ok"}));
    assert_eq!((head_sha, patch_id.len(), pushed), (&head, 40, &true));
    assert_eq!(
        run.origin
            .git(&["ls-tree", "-r", "--name-only", "bauherr/7-7"])
            .lines()
            .collect::<Vec<_>>(),
        ["README.md", "new.txt"]
    );
    assert_eq!(
        run.origin.git(&["log", "-1", "--format=%s", "bauherr/7-7"]),
        "Add the thing (#7)"
    );
    assert_eq!(run.fake.read("skill"), "skill");
    assert_eq!(tokens, 2, "one token to clone, a fresh one to push");
    assert!(
        run.server
            .with(|s| s.heartbeats.iter().any(|b| b.cost_micro_usd == 20_000))
    );
    assert_eq!(steps(&run), ["the agent started"]);
    assert!(run.checkout_is_gone());
}

#[tokio::test]
async fn a_build_run_without_a_change_fails_and_pushes_nothing() {
    let run = run(&[agent(WRITE_RESULT, 0.0)]);
    assert_eq!(run.work(build(&run)).await, Ended::Failed);
    assert_eq!(
        failed_reason(&run),
        "the agent left no change in the checkout"
    );
    assert_eq!(run.origin.git(&["branch", "--list", "bauherr/7-7"]), "");
    assert!(run.checkout_is_gone());
}

#[tokio::test]
async fn a_run_that_sends_nothing_back_gets_the_result_and_no_facts() {
    let run = run(&[agent(WRITE_RESULT, 0.0)]);
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Accepted);
    assert!(matches!(
        run.server.with(|s| s.submits.clone()).as_slice(),
        [Outcome::Result { sealed: None, .. }]
    ));
}

#[tokio::test]
async fn a_refused_result_gets_one_fix_turn_and_the_second_submit() {
    let first = agent(WRITE_RESULT, 0.01);
    let fix = agent(
        "cp .bauherr/problems.json \"$d/problems\"; echo '{\"summary\":\"fixed\"}' > .bauherr/result.json",
        0.02,
    );
    let run = run(&[first, fix]);
    let problem = Problem {
        path: "summary".to_owned(),
        message: "is required".to_owned(),
    };
    run.server
        .with(|s| s.verdicts.push_back(Verdict::Refused(vec![problem])));
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Accepted);
    assert_eq!(
        serde_json::from_str::<Value>(&run.fake.read("problems")).unwrap(),
        json!([{"path": "summary", "message": "is required"}])
    );
    let submits = run.server.with(|s| s.submits.clone());
    assert!(
        matches!(&submits[1], Outcome::Result { result, .. } if result == &json!({"summary": "fixed"}))
    );
    assert_eq!(
        steps(&run),
        ["the agent started", "the agent corrects its result"]
    );
    assert!(
        run.fake
            .read("stdin")
            .lines()
            .nth(1)
            .unwrap()
            .contains("Your result was refused")
    );
}

#[tokio::test]
async fn a_second_refusal_fails_the_run_with_the_problems() {
    let run = run(&[agent(WRITE_RESULT, 0.0), agent(WRITE_RESULT, 0.0)]);
    let problem = Problem {
        path: "summary".to_owned(),
        message: "is required".to_owned(),
    };
    run.server.with(|s| {
        s.verdicts.extend([
            Verdict::Refused(vec![problem.clone()]),
            Verdict::Refused(vec![problem]),
        ]);
    });
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Failed);
    assert_eq!(failed_reason(&run), "summary: is required");
}

#[tokio::test]
async fn a_server_that_failed_the_run_ends_it_without_a_fix_turn() {
    let run = run(&[agent(WRITE_RESULT, 0.0)]);
    run.server.with(|s| s.verdicts.push_back(Verdict::Failed));
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Failed);
    assert_eq!(run.server.with(|s| s.submits.len()), 1);
}

#[tokio::test]
async fn result_files_that_are_missing_or_not_objects() {
    let run1 = run(&[agent("true", 0.0)]);
    let intake = work(&run1.origin.url(), "intake", "builder", None);
    assert_eq!(run1.work(intake).await, Ended::Failed);
    assert_eq!(
        failed_reason(&run1),
        "the agent wrote no .bauherr/result.json"
    );
    let run2 = run(&[agent(
        "mkdir -p .bauherr; echo '[1]' > .bauherr/result.json",
        0.0,
    )]);
    let intake = work(&run2.origin.url(), "intake", "builder", None);
    assert_eq!(run2.work(intake).await, Ended::Accepted);
    assert!(
        matches!(run2.server.with(|s| s.submits.clone()).as_slice(), [Outcome::Result { result, .. }] if result == &json!({}))
    );
}

#[tokio::test]
async fn a_failing_agent_fails_the_run_with_its_reason_and_pushes_nothing() {
    let failing = emit(&stream("rate limited", true, 0.0));
    let run = run(&[format!("echo hi > new.txt\n{failing}")]);
    assert_eq!(run.work(build(&run)).await, Ended::Failed);
    assert_eq!(
        failed_reason(&run),
        "the agent reported an error: rate limited"
    );
    assert_eq!(run.origin.git(&["branch", "--list", "bauherr/7-7"]), "");
    assert!(run.checkout_is_gone());
}

#[tokio::test]
async fn without_a_gateway_the_run_fails_before_the_agent_starts() {
    let mut run = run(&[agent(WRITE_RESULT, 0.0)]);
    run.config.gateway_url = None;
    assert_eq!(run.work(build(&run)).await, Ended::Failed);
    assert_eq!(failed_reason(&run), "GATEWAY_URL is not set");
    assert_eq!(run.server.with(|s| s.tokens), 1, "the checkout was cloned");
    assert!(run.fake.read("pwd").is_empty(), "the agent never started");
    assert!(run.checkout_is_gone());
}

#[tokio::test]
async fn the_heartbeat_extends_the_lease_while_the_agent_runs() {
    let mut run = run(&[agent(&format!("{WRITE_RESULT}; sleep 1"), 0.0)]);
    run.config.beat = Duration::from_millis(100);
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Accepted);
    let quiet = run.server.with(|s| {
        s.heartbeats
            .iter()
            .filter(|b| **b == Beat::default())
            .count()
    });
    assert!(quiet >= 5, "{quiet} keep-alive beats in a second");
}

#[tokio::test]
async fn a_run_whose_lease_is_gone_pushes_nothing_and_writes_nothing() {
    let run = run(&[agent(&format!("{WRITE_RESULT}; echo hi > new.txt"), 0.0)]);
    run.server.with(|s| s.lease_lost_after = Some(2));
    assert_eq!(run.work(build(&run)).await, Ended::Expired);
    assert_eq!(run.origin.git(&["branch", "--list", "bauherr/7-7"]), "");
    assert!(run.server.with(|s| s.submits.is_empty()));
    assert!(run.checkout_is_gone());
}

#[tokio::test]
async fn a_forge_outage_releases_the_run_and_any_other_error_fails_it() {
    let down = run(&[agent(WRITE_RESULT, 0.0)]);
    down.server
        .with(|s| s.token_error = Some(RunnerError::Held("the forge is rate limited".to_owned())));
    assert_eq!(down.work(build(&down)).await, Ended::Released);
    assert!(down.server.with(|s| s.released && s.submits.is_empty()));
    let broken = run(&[agent(WRITE_RESULT, 0.0)]);
    broken
        .server
        .with(|s| s.token_error = Some(RunnerError::Server("boom".to_owned())));
    assert_eq!(broken.work(build(&broken)).await, Ended::Failed);
    assert_eq!(failed_reason(&broken), "boom");
    assert!(!broken.server.with(|s| s.released));
}

#[tokio::test]
async fn a_send_back_build_pushes_to_the_same_branch() {
    let run = run(&[agent(&format!("{WRITE_RESULT}; echo more > more.txt"), 0.0)]);
    run.origin.push_commit("bauherr/7-1", "first.txt");
    let mut send_back = build(&run);
    send_back.checkout.from = Some("bauherr/7-1".to_owned());
    assert_eq!(run.work(send_back).await, Ended::Accepted);
    let files = run
        .origin
        .git(&["ls-tree", "-r", "--name-only", "bauherr/7-1"]);
    assert!(files.contains("more.txt") && files.contains("first.txt"));
    assert_eq!(run.origin.git(&["branch", "--list", "bauherr/7-7"]), "");
    let submits = run.server.with(|s| s.submits.clone());
    assert!(matches!(
        submits.as_slice(),
        [Outcome::Result {
            sealed: Some(Sealed { pushed: true, .. }),
            ..
        }]
    ));
    assert_eq!(
        run.server.with(|s| s.tokens),
        3,
        "clone, push, and a fresh one to fetch the base"
    );
}

#[tokio::test]
async fn a_send_back_build_fails_with_branch_moved_when_someone_else_pushed() {
    let origin_ready = Origin::new();
    origin_ready.push_commit("bauherr/7-1", "first.txt");
    let other = tempfile::tempdir().unwrap();
    git(
        other.path(),
        &["clone", "-q", &origin_ready.bare().to_string_lossy(), "."],
    );
    git(other.path(), &["switch", "bauherr/7-1"]);
    std::fs::write(other.path().join("theirs.txt"), "t").unwrap();
    git(other.path(), &["add", "-A"]);
    git(other.path(), &["commit", "-m", "theirs"]);
    let push_theirs = format!(
        "git -C {} push -q origin HEAD:refs/heads/bauherr/7-1",
        other.path().display()
    );
    let mut run = run(&[agent(
        &format!("{WRITE_RESULT}; echo mine > mine.txt; {push_theirs}"),
        0.0,
    )]);
    run.origin = origin_ready;
    let mut send_back = build(&run);
    send_back.checkout.from = Some("bauherr/7-1".to_owned());
    assert_eq!(run.work(send_back).await, Ended::Failed);
    assert_eq!(failed_reason(&run), "branch moved");
    assert!(
        run.origin
            .git(&["ls-tree", "-r", "--name-only", "bauherr/7-1"])
            .contains("theirs.txt")
    );
    assert!(
        !run.origin
            .git(&["ls-tree", "-r", "--name-only", "bauherr/7-1"])
            .contains("mine.txt")
    );
}

#[tokio::test]
async fn comments_reach_the_agent_as_reference_data_before_the_first_turn_and_between_turns() {
    let first = agent(
        &format!("{WRITE_RESULT}; cp .bauherr/new-comments.json \"$d/first\""),
        0.0,
    );
    let second = agent("cp .bauherr/new-comments.json \"$d/second\"", 0.0);
    let run = run(&[first, second]);
    run.server.with(|s| {
        s.comments
            .extend([vec![json!({"body": "one"})], vec![json!({"body": "two"})]]);
    });
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Accepted);
    let read = |name: &str| serde_json::from_str::<Value>(&run.fake.read(name)).unwrap();
    assert_eq!(
        read("first"),
        json!({"referenceData": true, "newComments": [{"body": "one"}]})
    );
    assert_eq!(
        read("second"),
        json!({"referenceData": true, "newComments": [{"body": "one"}, {"body": "two"}]})
    );
    assert_eq!(run.fake.read("stdin").lines().count(), 2);
    assert!(
        run.fake
            .read("stdin")
            .lines()
            .nth(1)
            .unwrap()
            .contains("New comments reached the ticket")
    );
}

#[tokio::test]
async fn follow_up_turns_for_comments_stop_after_five() {
    let turns: Vec<String> = (0..8).map(|_| agent(WRITE_RESULT, 0.0)).collect();
    let run = run(&turns);
    run.server
        .with(|s| s.comments.extend((0..10).map(|n| vec![json!({"body": n})])));
    let intake = work(&run.origin.url(), "intake", "builder", None);
    assert_eq!(run.work(intake).await, Ended::Accepted);
    assert_eq!(
        run.fake.read("stdin").lines().count(),
        1 + MAX_COMMENT_TURNS
    );
}

#[tokio::test]
async fn run_once_claims_and_works_a_run_and_reports_idle() {
    let run = run(&[agent(WRITE_RESULT, 0.0)]);
    assert_eq!(
        crate::run_once(run.server.as_ref(), &run.config).await,
        Ok(None)
    );
    run.server
        .with(|s| s.work = Some(work(&run.origin.url(), "intake", "builder", None)));
    assert_eq!(
        crate::run_once(run.server.as_ref(), &run.config).await,
        Ok(Some(Ended::Accepted))
    );
}

fn verify_turn(proofs: &str, extra: &str) -> String {
    let result = r#"{"criteria":[{"id":"c1","proof":["p1"]},{"id":"c2","proof":["p2"]}]}"#;
    agent(
        &format!(
            "mkdir -p .bauherr; echo '{proofs}' > .bauherr/proofs.json; echo '{result}' > .bauherr/result.json; {extra}"
        ),
        0.0,
    )
}

const GOOD: &str = r#"[{"ref":"p1","criterion":"c1","kind":"command","command":"cat README.md"},{"ref":"p2","criterion":"c2","kind":"text","body":"looked"}]"#;

#[tokio::test]
async fn a_verify_run_records_its_proofs_and_submits_the_result_with_their_ids() {
    let run = run(&[verify_turn(GOOD, "echo edit >> README.md")]);
    let verify = work(&run.origin.url(), "verify", "verifier", None);
    assert_eq!(run.work(verify).await, Ended::Accepted);
    let (proofs, submits) = run.server.with(|s| (s.proofs.clone(), s.submits.clone()));
    assert_eq!(proofs.len(), 2);
    let head = run.origin.git(&["rev-parse", "main"]);
    assert!(
        proofs.iter().all(|p| p.sha == head),
        "the proofs name the checked-out commit"
    );
    assert!(
        proofs[0].body.as_deref().unwrap().ends_with("hello\n"),
        "the edit was discarded"
    );
    let [
        Outcome::Result {
            result,
            sealed: Some(sealed),
        },
    ] = submits.as_slice()
    else {
        panic!("{submits:?}");
    };
    assert_eq!(
        result["criteria"],
        json!([{"id": "c1", "proof": ["100"]}, {"id": "c2", "proof": ["101"]}])
    );
    assert_eq!(
        (sealed.head_sha.as_str(), sealed.pushed),
        (head.as_str(), false)
    );
    assert_eq!(
        run.origin.git(&["branch", "--list", "bauherr/7-7"]),
        "",
        "verify pushes nothing"
    );
}

#[tokio::test]
async fn refused_proofs_give_one_fix_turn_without_asking_the_server() {
    let bad = r#"[{"ref":"p1","criterion":"c9","kind":"command","command":"true"},{"ref":"p2","criterion":"c2","kind":"command","command":"curl x"}]"#;
    let first = verify_turn(bad, "true");
    let fix = verify_turn(GOOD, "cp .bauherr/problems.json \"$d/problems\"");
    let run = run(&[first, fix]);
    let verify = work(&run.origin.url(), "verify", "verifier", None);
    assert_eq!(run.work(verify).await, Ended::Accepted);
    let problems = run.fake.read("problems");
    assert!(
        problems.contains("the record has no criterion c9")
            && problems.contains("network access only to the gateway")
    );
    assert_eq!(
        run.server.with(|s| (s.submits.len(), s.proofs.len())),
        (1, 2),
        "only the corrected proofs were stored and submitted"
    );
}

#[tokio::test]
async fn proofs_that_stay_refused_after_the_fix_turn_fail_the_run() {
    let bad = r#"[{"ref":"p1","criterion":"c9","kind":"text","body":"b"}]"#;
    let run = run(&[verify_turn(bad, "true"), verify_turn(bad, "true")]);
    let verify = work(&run.origin.url(), "verify", "verifier", None);
    assert_eq!(run.work(verify).await, Ended::Failed);
    assert!(
        failed_reason(&run).starts_with("proofs.json.0.criterion: the record has no criterion c9")
    );
    assert!(run.server.with(|s| s.proofs.is_empty()));
}

fn background_agent(start: &str) -> String {
    agent(
        &format!(
            "{WRITE_RESULT}; echo hi > new.txt; {start} sleep 300 >/dev/null 2>&1 & echo $! > \"$d/pid\""
        ),
        0.0,
    )
}

async fn nothing_of_the_agent_lives_when_the_token_is_used(run: &Run) {
    run.server
        .with(|s| s.probe_pid_file = Some(run.fake.dir.path().join("pid")));
    assert_eq!(run.work(build(run)).await, Ended::Accepted);
    assert_eq!(
        run.server.with(|s| s.alive_at_token.clone()),
        [false],
        "the push token was requested while a process of the agent still ran"
    );
}

#[tokio::test]
async fn a_process_the_agent_left_in_the_background_is_dead_before_the_push_token_is_used() {
    let run = run(&[background_agent("")]);
    nothing_of_the_agent_lives_when_the_token_is_used(&run).await;
}

/// Hands the files under `path` to the run user, who pushes into the origin and whose git refuses a
/// repository of another owner.
fn give_to(path: &std::path::Path, uid: u32) {
    std::os::unix::fs::chown(path, Some(uid), Some(uid)).unwrap();
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            give_to(&entry.unwrap().path(), uid);
        }
    }
}

#[tokio::test]
#[ignore = "needs root: a process that left the process group is only found by killing the run uid"]
async fn a_daemon_of_the_run_user_is_dead_before_the_push_token_is_used() {
    let mut run = run(&[background_agent("setsid")]);
    run.config.uids = Arc::new(UidPool::detect());
    give_to(run.origin.root.path(), FIRST_RUN_UID);
    std::fs::set_permissions(
        run.fake.dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o777),
    )
    .unwrap();
    nothing_of_the_agent_lives_when_the_token_is_used(&run).await;
}

#[tokio::test]
async fn a_refused_upload_fails_the_run_with_the_hook_message_and_no_token() {
    let run = run(&[agent(&format!("{WRITE_RESULT}; echo hi > new.txt"), 0.0)]);
    let log = run.parent.path().join("seen-header");
    let hook = run.origin.bare().join("hooks/pre-receive");
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\nprintf '%s' \"$GIT_CONFIG_VALUE_0\" > {}\necho refused by policy >&2\nexit 1\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(run.work(build(&run)).await, Ended::Failed);
    let reason = failed_reason(&run);
    assert!(reason.contains("refused by policy"), "{reason}");
    let tokens = run.server.with(|s| s.token_list.clone());
    assert_eq!(tokens, ["TOKEN-1", "TOKEN-2"]);
    for token in &tokens {
        assert!(!reason.contains(token), "{reason}");
    }
    let header = std::fs::read_to_string(&log).unwrap();
    let want = base64::engine::general_purpose::STANDARD.encode("x-access-token:TOKEN-2");
    assert!(
        header.ends_with(&want),
        "the upload carried the fresh token: {header}"
    );
}
