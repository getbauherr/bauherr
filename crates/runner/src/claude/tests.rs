use std::path::Path;

use super::*;
use crate::testing::{FakeClaude, emit};

const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s1","cwd":"/w","tools":["Bash","Read"],"mcp_servers":[],"model":"m","permissionMode":"dontAsk","apiKeySource":"none","claude_code_version":"2.1.352","capabilities":["x"],"brand_new_field":{"a":1}}"#;
const WEATHER: &str = r#"{"type":"stream_event","event":{"type":"content_block_delta"}}"#;

fn assistant_bash(id: &str, command: &str) -> String {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": format!("msg_{id}"), "role": "assistant",
        "content": [{"type": "text", "text": "running"}, {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}})
    .to_string()
}

fn tool_result(id: &str, is_error: bool, text: &str) -> String {
    json!({"type": "user", "parent_tool_use_id": null, "message": {"role": "user",
        "content": [{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": is_error}]}})
    .to_string()
}

fn result(subtype: &str, is_error: bool, text: &str, cost: f64) -> String {
    json!({"type": "result", "subtype": subtype, "is_error": is_error, "session_id": "s1", "num_turns": 2,
        "result": text, "stop_reason": "end_turn", "total_cost_usd": cost, "duration_ms": 5,
        "usage": {"input_tokens": 3, "output_tokens": 4}, "modelUsage": {}, "permission_denials": []})
    .to_string()
}

fn config_of(fake: &FakeClaude, read_only: bool) -> AgentConfig {
    AgentConfig {
        claude_bin: fake.bin(),
        hook_exe: PathBuf::from("/opt/bauherr"),
        model: "stub-model".to_owned(),
        cwd: fake.dir.path().to_path_buf(),
        home: fake.dir.path().to_path_buf(),
        read_only,
        identity: None,
        gateway_url: "http://127.0.0.1:1".to_owned(),
        gateway_key: "GATEWAY-KEY".to_owned(),
        run_id: "r1".to_owned(),
        stage: "build".to_owned(),
        timeout: Duration::from_secs(20),
    }
}

struct Fake {
    inner: FakeClaude,
}

impl Fake {
    fn new(turns: &[&[String]], tails: &[&str]) -> Self {
        let snippets: Vec<String> = turns
            .iter()
            .enumerate()
            .map(|(n, stream)| format!("{}{}\n", emit(stream), tails.get(n).copied().unwrap_or("")))
            .collect();
        Self {
            inner: FakeClaude::new(&snippets),
        }
    }

    fn config(&self, read_only: bool) -> AgentConfig {
        config_of(&self.inner, read_only)
    }

    fn read(&self, name: &str) -> String {
        self.inner.read(name)
    }
}

fn lines(items: &[String]) -> Vec<String> {
    items.to_vec()
}

#[tokio::test]
async fn a_turn_returns_the_result_cost_and_usage_and_skips_unknown_lines() {
    let stream = lines(&[
        INIT.into(),
        WEATHER.into(),
        "not json at all".into(),
        assistant_bash("t1", "npm test"),
        tool_result("t1", false, "ok"),
        result("success", false, "I am done.", 0.0123),
    ]);
    let fake = Fake::new(&[&stream], &[]);
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    let done = session.turn("Say done.").await.unwrap();
    assert_eq!(
        done,
        Done {
            cost_micro_usd: 12_300,
            usage: json!({"input_tokens": 3, "output_tokens": 4}),
            text: "I am done.".to_owned()
        }
    );
    session.finish().await;
    let sent: Value = serde_json::from_str(fake.read("stdin").lines().next().unwrap()).unwrap();
    assert_eq!(
        sent,
        json!({"type": "user", "message": {"role": "user", "content": "Say done."}})
    );
}

#[tokio::test]
async fn follow_up_turns_report_the_increase_of_the_running_total() {
    let first = lines(&[INIT.into(), result("success", false, "one", 0.01)]);
    let second = lines(&[result("success", false, "two", 0.035)]);
    let fake = Fake::new(&[&first, &second], &[]);
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    assert_eq!(session.turn("a").await.unwrap().cost_micro_usd, 10_000);
    let second = session.turn("b").await.unwrap();
    assert_eq!(
        (second.cost_micro_usd, second.text.as_str()),
        (25_000, "two")
    );
    session.finish().await;
    assert_eq!(fake.read("stdin").lines().count(), 2);
}

#[tokio::test]
async fn the_child_gets_the_cli_flags_the_allowlist_env_and_the_checkout_as_cwd() {
    let stream = lines(&[result("success", false, "ok", 0.0)]);
    let fake = Fake::new(&[&stream], &[]);
    let mut session = Session::start(&fake.config(true)).await.unwrap();
    session.turn("go").await.unwrap();
    session.finish().await;
    let args: Vec<String> = fake.read("args").lines().map(str::to_owned).collect();
    let after = |flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert_eq!(after("--tools"), "Read,Grep,Glob,Write");
    assert_eq!(after("--permission-mode"), "dontAsk");
    assert_eq!(after("--max-turns"), "80");
    assert_eq!(after("--max-budget-usd"), "5");
    assert_eq!(after("--setting-sources"), "");
    assert_eq!(after("--model"), "stub-model");
    assert!(after("--disallowedTools").contains("Bash(git push:*)"));
    assert!(
        args.contains(&"--strict-mcp-config".to_owned())
            && args.contains(&"--no-session-persistence".to_owned())
    );
    let settings: Value = serde_json::from_str(&after("--settings")).unwrap();
    let hook = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        hook.starts_with("'/opt/bauherr' hook pre-tool-use --policy '"),
        "{hook}"
    );
    assert!(
        hook.contains(r#"\"owned\":[\".bauherr/\"]"#) || hook.contains(r#""owned":[".bauherr/"]"#),
        "{hook}"
    );
    let env = fake.read("env");
    let names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
    for name in &names {
        assert!(
            [
                "PATH",
                "HOME",
                "TMPDIR",
                "LANG",
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_API_KEY",
                "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
                "PWD",
                "SHLVL",
                "_",
                "OLDPWD"
            ]
            .contains(name),
            "{name}"
        );
    }
    assert!(env.contains("ANTHROPIC_API_KEY=proxy") && !env.contains("GATEWAY-KEY"));
    assert!(env.contains("ANTHROPIC_BASE_URL=http://127.0.0.1:"));
    assert_eq!(
        std::fs::canonicalize(fake.read("pwd").trim()).unwrap(),
        std::fs::canonicalize(fake.inner.dir.path()).unwrap()
    );
}

#[tokio::test]
async fn failures_read_as_the_runner_reports_them() {
    let cases: [(&str, Vec<String>, &str); 4] = [
        (
            "is_error",
            vec![result("success", true, "rate limited", 0.0)],
            "the agent reported an error: rate limited",
        ),
        (
            "max turns",
            vec![result("error_max_turns", false, "", 0.0)],
            "the agent stopped: error_max_turns",
        ),
        (
            "budget stop",
            vec![result("error_max_budget_usd", false, "", 0.0)],
            "the agent stopped: error_max_budget_usd",
        ),
        (
            "no result",
            vec![INIT.to_owned()],
            "the agent ended without a result message",
        ),
    ];
    for (name, stream, want) in cases {
        let fake = Fake::new(&[&stream], &["exit 0"]);
        let mut session = Session::start(&fake.config(false)).await.unwrap();
        let failure = session.turn("go").await.unwrap_err();
        assert_eq!(failure.reason, want, "{name}");
        session.finish().await;
    }
}

#[tokio::test]
async fn a_crash_names_the_last_stderr_line_and_the_reason_is_cut_at_300_characters() {
    let fake = Fake::new(
        &[&lines(&[INIT.into()])],
        &["echo 'boom: bad flag' >&2; exit 3"],
    );
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    let failure = session.turn("go").await.unwrap_err();
    assert_eq!(
        failure.reason,
        "the agent ended without a result message: boom: bad flag"
    );
    session.finish().await;
    let long = "x".repeat(500);
    let fake = Fake::new(&[&lines(&[result("success", true, &long, 0.0)])], &[]);
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    assert_eq!(
        session.turn("go").await.unwrap_err().reason.chars().count(),
        300
    );
    session.finish().await;
}

#[tokio::test]
async fn a_turn_that_takes_too_long_is_killed_with_everything_it_started() {
    let stream = lines(&[INIT.into()]);
    let fake = Fake::new(&[&stream], &["sleep 300 & echo $! > \"$d/pid\"; wait"]);
    let mut config = fake.config(false);
    config.timeout = Duration::from_millis(600);
    let mut session = Session::start(&config).await.unwrap();
    let failure = session.turn("go").await.unwrap_err();
    assert_eq!(failure.reason, "the agent timed out after 0 minutes");
    session.finish().await;
    let pid = fake.read("pid").trim().to_owned();
    assert_ne!(pid, "");
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(!alive, "the grandchild outlived the run");
}

#[tokio::test]
async fn the_third_identical_failing_command_in_a_row_stops_the_agent() {
    let mut stream = vec![INIT.to_owned()];
    for n in 1..=3 {
        stream.push(assistant_bash(&format!("t{n}"), "npm test"));
        stream.push(tool_result(&format!("t{n}"), true, "Exit code 1\nboom"));
    }
    let fake = Fake::new(&[&stream], &["sleep 300"]);
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    let failure = session.turn("go").await.unwrap_err();
    assert_eq!(
        failure.reason,
        "Spinning: `npm test` ran 3 times in a row with exit code 1 and identical output"
    );
    session.finish().await;
}

#[tokio::test]
async fn an_exhausted_budget_stops_the_agent() {
    let fake = Fake::new(&[&lines(&[INIT.into()])], &["sleep 300"]);
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    session.proxy.budget.cancel();
    assert_eq!(
        session.turn("go").await.unwrap_err().reason,
        "the Workspace budget is exhausted"
    );
    session.finish().await;
}

#[test]
fn agent_env_is_the_allowlist_and_has_no_gateway_key() {
    let env = agent_env(Path::new("/tmp/h"), "http://127.0.0.1:5");
    let names: Vec<&str> = env.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "PATH",
            "HOME",
            "TMPDIR",
            "LANG",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_API_KEY",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"
        ]
    );
    let value = |name: &str| env.iter().find(|(n, _)| *n == name).unwrap().1.clone();
    assert_eq!(
        (
            value("ANTHROPIC_API_KEY").as_str(),
            value("HOME").as_str(),
            value("TMPDIR").as_str()
        ),
        ("proxy", "/tmp/h", "/tmp/h")
    );
}

#[test]
fn a_read_only_agent_has_no_shell_and_no_edit() {
    let read_only = agent_args("m", true, "{}");
    let at = |args: &[String], flag: &str| {
        args[args.iter().position(|a| a == flag).unwrap() + 1].clone()
    };
    assert_eq!(at(&read_only, "--tools"), "Read,Grep,Glob,Write");
    assert_eq!(at(&read_only, "--allowedTools"), "Read,Grep,Glob,Write");
    let writer = agent_args("m", false, "{}");
    assert_eq!(at(&writer, "--tools"), "Read,Grep,Glob,Edit,Write,Bash");
    assert!(at(&writer, "--allowedTools").contains("Bash(npm test:*)"));
}

#[test]
fn spin_counts_identical_failures_and_any_other_tool_resets() {
    let mut spin = Spin::default();
    let mut run = |code: i32, out: &str| spin.track("Bash", "npm test", code, &json!(out));
    assert_eq!(run(1, "boom"), None);
    assert_eq!(run(1, "boom"), None);
    assert!(
        run(1, "boom")
            .unwrap()
            .starts_with("Spinning: `npm test` ran 3 times")
    );
    assert_eq!(run(1, "different"), None);
    assert_eq!(run(2, "different"), None);
    let mut spin = Spin::default();
    for _ in 0..2 {
        spin.track("Bash", "npm test", 1, &json!("boom"));
    }
    spin.track("Read", "", 0, &json!(""));
    assert_eq!(spin.track("Bash", "npm test", 1, &json!("boom")), None);
}

#[test]
fn the_exit_code_comes_from_the_error_text() {
    assert_eq!(exit_code_in("Exit code 127\nnot found"), 127);
    assert_eq!(exit_code_in("something failed"), 1);
}

#[tokio::test]
async fn a_second_result_of_a_finished_turn_is_not_taken_for_the_answer_to_the_next_prompt() {
    let first = lines(&[
        result("success", false, "one", 0.01),
        result("success", false, "late", 0.02),
    ]);
    let second = lines(&[result("success", false, "two", 0.035)]);
    let fake = Fake::new(&[&first, &second], &[]);
    let mut session = Session::start(&fake.config(false)).await.unwrap();
    assert_eq!(session.turn("a").await.unwrap().text, "one");
    let second = session.turn("b").await.unwrap();
    assert_eq!(
        (second.text.as_str(), second.cost_micro_usd),
        ("two", 25_000)
    );
    session.finish().await;
}

fn with_background_process(fake_dir_snippet: &str) -> FakeClaude {
    let stream = lines(&[result("success", false, "ok", 0.0)]);
    FakeClaude::new(&[format!("{fake_dir_snippet}\n{}", emit(&stream))])
}

fn background_pid(fake: &FakeClaude) -> u32 {
    fake.read("pid").trim().parse().unwrap()
}

async fn assert_dies(pid: u32) {
    for _ in 0..40 {
        if !crate::testing::process_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("process {pid} still runs");
}

const BACKGROUND: &str = "sleep 300 >/dev/null 2>&1 & echo $! > \"$d/pid\"";

#[tokio::test]
async fn finishing_a_session_kills_what_the_agent_left_in_the_background() {
    let fake = with_background_process(BACKGROUND);
    let mut session = Session::start(&config_of(&fake, false)).await.unwrap();
    session.turn("go").await.unwrap();
    let pid = background_pid(&fake);
    assert!(crate::testing::process_alive(pid));
    session.finish().await;
    assert_dies(pid).await;
}

#[tokio::test]
async fn dropping_a_session_kills_the_whole_process_group_not_only_the_agent() {
    let fake = with_background_process(BACKGROUND);
    let mut session = Session::start(&config_of(&fake, false)).await.unwrap();
    session.turn("go").await.unwrap();
    let pid = background_pid(&fake);
    assert!(crate::testing::process_alive(pid));
    drop(session);
    assert_dies(pid).await;
}

#[tokio::test]
#[ignore = "needs root: it claims a real uid and drops privileges"]
async fn the_agent_is_the_run_user_with_only_the_allowlisted_environment_and_no_view_of_the_worker()
{
    use std::os::unix::fs::PermissionsExt as _;

    let _users = crate::testing::RUN_USERS.lock().await;
    let origin = crate::testing::Origin::new();
    crate::testing::give_to(origin.root.path(), crate::uid_pool::FIRST_RUN_UID);
    let pool = Arc::new(crate::uid_pool::UidPool::detect());
    let repo = crate::clone::Repo::clone(
        &crate::clone::CloneOptions::new(&origin.url(), "main", "T", "b"),
        &pool,
    )
    .await
    .unwrap();
    let identity = repo.identity().unwrap();
    let secret_dir = tempfile::tempdir().unwrap();
    let secret = secret_dir.path().join("worker_secret");
    std::fs::write(&secret, "hunter2").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
    let worker = std::process::id();
    let probe = format!(
        "id -u > \"$d/uid\"; id -g > \"$d/gid\"; id -G > \"$d/groups\"; cat {} > \"$d/secret\" 2> \"$d/secret.err\"; cat /proc/{worker}/environ > \"$d/environ\" 2> \"$d/environ.err\"",
        secret.display()
    );
    let fake = with_background_process(&probe);
    std::fs::set_permissions(fake.dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    let mut config = config_of(&fake, false);
    config.cwd = repo.dir.clone();
    config.home = repo.home.clone();
    config.identity = Some(identity);
    let mut session = Session::start(&config).await.unwrap();
    session.turn("go").await.unwrap();
    session.finish().await;
    let id = |name: &str| fake.read(name).trim().to_owned();
    assert_eq!(id("uid"), identity.uid.to_string());
    assert_eq!(id("gid"), identity.gid.to_string());
    assert_eq!(id("groups"), identity.gid.to_string());
    assert!(
        fake.read("secret").is_empty() && fake.read("secret.err").contains("Permission denied")
    );
    assert!(
        fake.read("environ").is_empty() && fake.read("environ.err").contains("Permission denied")
    );
    let env = fake.read("env");
    for name in env.lines().filter_map(|line| line.split('=').next()) {
        assert!(
            [
                "PATH",
                "HOME",
                "TMPDIR",
                "LANG",
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_API_KEY",
                "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
                "PWD",
                "SHLVL",
                "_",
                "OLDPWD"
            ]
            .contains(&name),
            "{name}"
        );
    }
    repo.cleanup().await;
}
