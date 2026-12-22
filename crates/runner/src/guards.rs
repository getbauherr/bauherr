//! The `PreToolUse` guards of an agent run.
//!
//! `bauherr hook pre-tool-use --policy '<json>'` reads the hook JSON the claude CLI sends on stdin, calls
//! [`pre_tool_use`] and prints the result on stdout. The CLI is pointed at that command by the settings JSON
//! of [`settings_json`], which the runner passes inline with `--settings` (no file the agent could rewrite).
//!
//! An allowed call prints `{}`: the permission rules (`--allowedTools`, `dontAsk`) still decide. Printing
//! `permissionDecision: allow` would skip them and open every Bash command that passes the egress guard.
//! A denied call prints `permissionDecision: deny` with the reason.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(String),
}

impl Decision {
    fn deny(reason: &str) -> Self {
        Self::Deny(reason.to_owned())
    }
}

/// What one run may do, fixed when the run starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// The checkout the agent works in.
    pub cwd: PathBuf,
    /// Paths below `cwd` the agent may write; empty means everything but `.git`.
    pub owned: Vec<String>,
    /// `host:port` of the loopback proxy; commands that name it may use network tools.
    pub gateway_host: String,
}

const GUARDED_TOOLS: &str = "Edit|Write|Bash|WebFetch|WebSearch";

/// The `--settings` JSON that wires every guarded tool to `command`, for example
/// `'/usr/bin/bauherr' hook pre-tool-use --policy '{...}'` (see [`hook_command`]).
#[must_use]
pub fn settings_json(command: &str) -> String {
    json!({"hooks": {"PreToolUse": [{
        "matcher": GUARDED_TOOLS,
        "hooks": [{"type": "command", "command": command}],
    }]}})
    .to_string()
}

/// The shell command line of the hook for `exe` and `policy`.
#[must_use]
pub fn hook_command(exe: &Path, policy: &Policy) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let json = serde_json::to_string(policy).unwrap_or_default();
    format!(
        "{} hook pre-tool-use --policy {}",
        quote(&exe.to_string_lossy()),
        quote(&json)
    )
}

fn resolve(base: &Path, rest: &str) -> PathBuf {
    let joined = base.join(rest);
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The real path of the longest existing prefix plus the rest, so a symlink cannot lead out of the checkout.
fn realish(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&current) {
            return rest.iter().rev().fold(real, |acc, name| acc.join(name));
        }
        let (Some(name), Some(parent)) = (current.file_name(), current.parent()) else {
            return path.to_path_buf();
        };
        rest.push(name.to_owned());
        current = parent.to_path_buf();
    }
}

#[must_use]
pub fn write_scope_guard(cwd: &Path, file_path: Option<&str>, owned: &[String]) -> Decision {
    const OUTSIDE: &str = "path outside the Run's cwd";
    let Ok(root) = std::fs::canonicalize(cwd) else {
        return Decision::deny(OUTSIDE);
    };
    let target = realish(&resolve(cwd, file_path.unwrap_or("")));
    let Ok(relative) = target.strip_prefix(&root) else {
        return Decision::deny(OUTSIDE);
    };
    let rel = relative.to_string_lossy();
    if rel.starts_with("..") {
        return Decision::deny(OUTSIDE);
    }
    if rel == ".git" || rel.starts_with(".git/") {
        return Decision::deny("writes to .git are not allowed");
    }
    let inside = |p: &String| rel == p.as_str() || rel.starts_with(p.trim_end_matches('*'));
    if !owned.is_empty() && !owned.iter().any(inside) {
        return Decision::deny("path outside this lane's owned paths");
    }
    Decision::Allow
}

fn is_network_word(rest: &str) -> bool {
    let after = |word: &str| {
        rest.strip_prefix(word)
            .map(|tail| tail.is_empty() || tail.starts_with(' '))
    };
    if ["curl", "wget", "nc", "ssh", "scp"]
        .iter()
        .any(|word| after(word) == Some(true))
    {
        return true;
    }
    let Some(tail) = rest.strip_prefix("git") else {
        return false;
    };
    let args = tail.trim_start();
    args.len() < tail.len()
        && ["push", "clone", "fetch", "pull"].iter().any(|verb| {
            args.strip_prefix(verb)
                .is_some_and(|after| after.is_empty() || after.starts_with(' '))
        })
}

/// A network client at the start of the command or after a space, `;`, `|` or `&`.
fn names_network_client(command: &str) -> bool {
    if is_network_word(command) {
        return true;
    }
    command
        .char_indices()
        .filter(|(_, c)| matches!(c, ' ' | ';' | '|' | '&'))
        .any(|(at, c)| is_network_word(&command[at + c.len_utf8()..]))
}

#[must_use]
pub fn egress_guard(tool: &str, command_or_url: Option<&str>, gateway_host: &str) -> Decision {
    if tool == "WebFetch" || tool == "WebSearch" {
        return Decision::deny("network tools are disabled; egress only via the gateway");
    }
    let text = command_or_url.unwrap_or("");
    if names_network_client(text) && !text.contains(gateway_host) {
        return Decision::deny("network access only to the gateway");
    }
    Decision::Allow
}

fn answer(decision: &Decision) -> String {
    match decision {
        Decision::Allow => "{}".to_owned(),
        Decision::Deny(reason) => json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }})
        .to_string(),
    }
}

fn decide(input: &Value, policy: &Policy) -> Decision {
    let tool = input["tool_name"].as_str().unwrap_or("");
    let args = &input["tool_input"];
    match tool {
        "Edit" | "Write" => {
            write_scope_guard(&policy.cwd, args["file_path"].as_str(), &policy.owned)
        }
        "Bash" | "WebFetch" | "WebSearch" => {
            let text = args["command"].as_str().or_else(|| args["url"].as_str());
            egress_guard(tool, text, &policy.gateway_host)
        }
        _ => Decision::Allow,
    }
}

/// Answers one `PreToolUse` hook call: `input` is the hook JSON, the result is the line for stdout.
/// Input that does not parse is denied.
#[must_use]
pub fn pre_tool_use(input: &str, policy: &Policy) -> String {
    match serde_json::from_str::<Value>(input) {
        Ok(value) => answer(&decide(&value, policy)),
        Err(_) => answer(&Decision::deny("the hook input is not valid JSON")),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn deny(reason: &str) -> Decision {
        Decision::deny(reason)
    }

    #[test]
    fn write_scope_cases() {
        let cwd = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir(cwd.path().join("src")).unwrap();
        std::os::unix::fs::symlink(outside.path(), cwd.path().join("link")).unwrap();
        let src = vec!["src/**".to_owned()];
        let cases: [(&str, &[String], Decision); 9] = [
            ("src/new.ts", &[], Decision::Allow),
            ("../x", &[], deny("path outside the Run's cwd")),
            ("/etc/passwd", &[], deny("path outside the Run's cwd")),
            ("link/x", &[], deny("path outside the Run's cwd")),
            (".git/config", &[], deny("writes to .git are not allowed")),
            (".git", &[], deny("writes to .git are not allowed")),
            (
                "docs/a.md",
                &src,
                deny("path outside this lane's owned paths"),
            ),
            ("src/a.ts", &src, Decision::Allow),
            ("src/../../x", &[], deny("path outside the Run's cwd")),
        ];
        for (file, owned, want) in cases {
            assert_eq!(
                write_scope_guard(cwd.path(), Some(file), owned),
                want,
                "{file}"
            );
        }
    }

    #[test]
    fn write_scope_owned_exact_and_absolute_inside() {
        let cwd = tempfile::tempdir().unwrap();
        fs::create_dir(cwd.path().join(".bauherr")).unwrap();
        let owned = vec![".bauherr/".to_owned()];
        let inside = cwd.path().join(".bauherr/out.json");
        let src = cwd.path().join("src/a.ts");
        assert_eq!(
            write_scope_guard(cwd.path(), inside.to_str(), &owned),
            Decision::Allow
        );
        assert_eq!(
            write_scope_guard(cwd.path(), src.to_str(), &owned),
            deny("path outside this lane's owned paths")
        );
        assert_eq!(write_scope_guard(cwd.path(), None, &[]), Decision::Allow);
    }

    #[test]
    fn egress_cases() {
        let host = "127.0.0.1:1";
        let cases = [
            ("WebFetch", "https://x", false),
            ("WebSearch", "q", false),
            ("Bash", "curl https://evil", false),
            ("Bash", "git push origin x", false),
            ("Bash", "git  clone x", false),
            ("Bash", "ls; wget x", false),
            ("Bash", "a | nc host 1", false),
            ("Bash", "ssh", false),
            ("Bash", "npm test", true),
            ("Bash", "git status", true),
            ("Bash", "gitpush", true),
            ("Bash", "echo curlx", true),
            ("Bash", "echo curl", false),
            ("Bash", "curl http://127.0.0.1:1/v1", true),
        ];
        for (tool, text, allowed) in cases {
            assert_eq!(
                egress_guard(tool, Some(text), host) == Decision::Allow,
                allowed,
                "{tool} {text}"
            );
        }
    }

    fn policy(cwd: &Path) -> Policy {
        Policy {
            cwd: cwd.to_path_buf(),
            owned: vec![".bauherr/".to_owned()],
            gateway_host: "127.0.0.1:9".to_owned(),
        }
    }

    #[test]
    fn hook_entry_answers_deny_with_reason_and_allow_with_nothing() {
        let cwd = tempfile::tempdir().unwrap();
        let p = policy(cwd.path());
        let denied = pre_tool_use(
            r#"{"hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"file_path":"src/a.ts"}}"#,
            &p,
        );
        let parsed: Value = serde_json::from_str(&denied).unwrap();
        assert_eq!(parsed["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(parsed["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(
            parsed["hookSpecificOutput"]["permissionDecisionReason"],
            "path outside this lane's owned paths"
        );
        let write = r#"{"tool_name":"Write","tool_input":{"file_path":".bauherr/result.json"}}"#;
        assert_eq!(pre_tool_use(write, &p), "{}");
        let curl = r#"{"tool_name":"Bash","tool_input":{"command":"curl x"}}"#;
        assert!(pre_tool_use(curl, &p).contains("network access only to the gateway"));
        assert_eq!(
            pre_tool_use(r#"{"tool_name":"Read","tool_input":{}}"#, &p),
            "{}"
        );
        assert!(pre_tool_use("not json", &p).contains("deny"));
    }

    #[test]
    fn settings_and_command_carry_the_policy() {
        let p = policy(Path::new("/work/it's"));
        let command = hook_command(Path::new("/usr/bin/bauherr"), &p);
        assert!(command.starts_with("'/usr/bin/bauherr' hook pre-tool-use --policy '"));
        assert!(command.contains(r"it'\''s"));
        let settings: Value = serde_json::from_str(&settings_json(&command)).unwrap();
        let hook = &settings["hooks"]["PreToolUse"][0];
        assert_eq!(hook["matcher"], GUARDED_TOOLS);
        assert_eq!(hook["hooks"][0]["type"], "command");
        assert_eq!(hook["hooks"][0]["command"], command);
    }
}
