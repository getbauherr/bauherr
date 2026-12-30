use std::path::Path;

pub const MAX_TURNS: u32 = 80;
pub const MAX_BUDGET_USD: u32 = 5;

const READ_ONLY_TOOLS: &str = "Read,Grep,Glob,Write";
const WRITE_TOOLS: &str = "Read,Grep,Glob,Edit,Write,Bash";
const WRITE_ALLOWED: &str = "Read,Grep,Glob,Edit,Write,Bash(git status:*),Bash(git diff:*),Bash(git add:*),Bash(git commit:*),Bash(npm test:*),Bash(npm run:*)";
const DISALLOWED: &str = "WebFetch,WebSearch,Bash(git push:*),Bash(curl:*),Bash(wget:*),Bash(ssh:*),Bash(printenv:*),Bash(env),Bash(env:*)";

/// The environment of the agent: nothing but these seven variables.
#[must_use]
pub fn agent_env(home: &Path, proxy_url: &str) -> Vec<(&'static str, String)> {
    let host =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    vec![
        ("PATH", host("PATH", "/usr/local/bin:/usr/bin:/bin")),
        ("HOME", home.to_string_lossy().into_owned()),
        ("TMPDIR", home.to_string_lossy().into_owned()),
        ("LANG", host("LANG", "C.UTF-8")),
        ("ANTHROPIC_BASE_URL", proxy_url.to_owned()),
        ("ANTHROPIC_API_KEY", "proxy".to_owned()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".to_owned()),
    ]
}

/// The arguments after the binary name.
#[must_use]
pub fn agent_args(model: &str, read_only: bool, settings: &str) -> Vec<String> {
    let (tools, allowed) = if read_only {
        (READ_ONLY_TOOLS, READ_ONLY_TOOLS)
    } else {
        (WRITE_TOOLS, WRITE_ALLOWED)
    };
    let mut args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ]
    .map(str::to_owned)
    .to_vec();
    let rest = [
        ("--model", model),
        ("--max-turns", &MAX_TURNS.to_string()),
        ("--max-budget-usd", &MAX_BUDGET_USD.to_string()),
        ("--permission-mode", "dontAsk"),
        ("--tools", tools),
        ("--allowedTools", allowed),
        ("--disallowedTools", DISALLOWED),
        ("--setting-sources", ""),
        ("--settings", settings),
    ];
    for (flag, value) in rest {
        args.extend([flag.to_owned(), value.to_owned()]);
    }
    args.extend(["--strict-mcp-config", "--no-session-persistence"].map(str::to_owned));
    args
}
