# Forge clients and Claude Code driver from Rust

Researched 2026-12-22. Versions from the crates.io API on that day. Docs: code.claude.com/docs (headless, cli-reference, agent-sdk/*), docs.github.com, docs.gitlab.com.

Today's TS code already uses plain `fetch` against ~25 GitHub REST paths, 8 GraphQL calls and ~64 GitLab `/projects/...` calls (`packages/adapters/src/github-api.ts`, `gitlab-api.ts`). The runner uses the Agent SDK options `allowedTools, hooks, maxTurns, permissionMode, resume, settingSources, systemPrompt`. The port keeps that shape: thin typed wrappers over reqwest, and a thin child-process driver.

## Decision table

| Need | Pick | Version (released) | Why | Rejected |
|---|---|---|---|---|
| HTTP client | `reqwest` (`default-features=false`, `rustls`, `json`, `http2`) | 0.13.5 (2026-09-08) | De-facto standard, 336M recent downloads, async, rustls. | `ureq` (blocking), raw `hyper` (too low level). |
| GitHub REST + GraphQL | plain reqwest + serde, one `GithubClient` struct | n/a | Used surface is small and already hand-written. `octocrab` 0.55.6 (2026-12-18, maintained) has 38 normal deps and its own tower/hyper stack; its models are broad and we map to our own domain types anyway. | `octocrab` (reasonable if surface grows: has App auth, pagination, retry), `graphql_client` 0.16.1 / `cynic` 3.14.0 (schema file + codegen for 8 queries is not worth it; use `const &str` queries + serde structs). |
| GitLab REST + GraphQL | plain reqwest + serde, `GitlabClient` | n/a | `gitlab` crate 0.1906.1 (2026-12-03; maintainers mathstuf, imp; Kitware) is maintained, versions track GitLab (0.1906 = 19.6), builder-per-endpoint API with a big endpoint tree. Compile time and churn cost more than ~15 hand-written calls. | `gitlab` crate. |
| App JWT (RS256) | `jsonwebtoken`, feature `aws_lc_rs` (or `rust_crypto`) | 12.0.0 (2026-11-13) | Standard. A crypto backend feature must be chosen; default is only `use_pem`. | Hand-rolled RS256. |
| Webhook HMAC | `hmac` + `sha2` + `hex` | 0.13.0 / 0.11.3 / 0.4.3 | `Mac::verify_slice` is constant time; hmac 0.13 and sha2 0.11 are the matching `digest` 0.11 generation. hex 0.4.3 is old but finished. | `ring` (second crypto stack). |
| Retry / backoff | ~30-line own loop on reqwest | n/a | Needs `Retry-After`, `x-ratelimit-reset` and GitHub secondary-limit rules; generic middleware does not read them. | `reqwest-middleware` 0.5.2 + `reqwest-retry` 0.9.1 (works, 2 extra crates, different client type), `backon` 1.7.1. |
| Client-side concurrency | `tokio::sync::Semaphore` | tokio 1.55.0 | GitHub says serialize requests; a semaphore of 4 suffices. | `governor` 0.10.4. |
| ETag caching | own `HashMap<url,(etag,body)>` at the few poll sites | n/a | Only PR/check polls benefit. | `http-cache-reqwest` 0.16.0 (generic RFC cache). |
| HTTP test double | `wiremock` | 0.6.5 (2025-08-24) | Most used (47M recent dl), async, per-test server, `up_to_n_times` for retry tests. | `httpmock` 0.9.0 (2026-10-20, fine fallback). Keep the domain-level fake forge for engine tests; wiremock only for client wire tests. |
| Drive Claude Code | `tokio::process::Command` spawning `claude -p`, own ~200-line module | tokio 1.55.0, serde_json 1.0.157 | No official Rust SDK. Docs tell other languages to run the CLI as a subprocess. Community crates are single-maintainer and young. Protocol is NDJSON; we need 4 message types. | Community crates (below). |
| Errors / logs | `thiserror` 2.0.21, `anyhow` 1.0.105, `tracing` 0.1.45 | | boring defaults | |

## Official SDKs and Rust crates

- TS (`@anthropic-ai/claude-agent-sdk`) and Python (`claude-agent-sdk`) SDKs are wrappers: they spawn the Claude Code native binary (bundled, or `pathToClaudeCodeExecutable`) and talk `--input-format stream-json --output-format stream-json` over stdio, with a control protocol on the same pipes (interrupt, `canUseTool` permission callbacks, hooks, in-process SDK MCP servers). Overview doc: "A library that runs the Claude Code binary". Options map to flags (`extraArgs`, `env`, `cwd`, `settingSources` -> `--setting-sources`).
- Anthropic publishes no Rust Agent SDK. Overview doc: to drive the agent loop from another language, "run the CLI as a subprocess with the `-p` flag and `--output-format json`".
- Community crates, all subprocess wrappers, none by Anthropic:

| crate | latest | last release | repo / maintainer | recent dl |
|---|---|---|---|---|
| `claude-agent-sdk-rs` | 0.6.4 | 2026-02-09 | tyrchen/claude-agent-sdk-rs | 14.9k |
| `claude-code-sdk-rust` (imports as `claude_agent_sdk`) | 0.5.1 | 2026-11-27 | PandelisZ/claude-agent-sdk-rust | 6.4k |
| `cc-sdk` | 0.8.1 | 2026-04-03 | n/a | 2k |
| `claude-code-agent-sdk` | 0.1.39 | 2026-02-13 | n/a | 1.2k |
| `ccwire` | 0.1.3 | 2026-12-01 | talaagent/ccwire | 0.2k |
| `claude-agent-sdk` (name squat) | 0.1.1 | 2025-09-30 | stale | |

  Verdict: none widely used; all chase a CLI whose protocol changes often. We need one-shot headless runs and a result record, not the control protocol. Own module, no dependency. Revisit only if we need `canUseTool` callbacks or in-process MCP tools; then evaluate `claude-agent-sdk-rs`.

## Claude Code headless: flags we use

```
claude -p --output-format stream-json --verbose \
  --permission-mode dontAsk --allowedTools "Read,Edit,Bash(git *)" \
  --mcp-config <json|file> --strict-mcp-config \
  --append-system-prompt-file <f> --max-turns 40 --max-budget-usd 5 \
  --model sonnet --setting-sources project --bare
```

| Flag | Notes (cli-reference, headless) |
|---|---|
| `-p/--print` | Non-interactive. Exit 0 on success, non-zero on failure; some failures (missing auth) print as a result on stdout with `is_error:true`. Prompt as arg or stdin (stdin cap 10 MB). |
| `--output-format` | `text` / `json` (one object, result-message fields) / `stream-json` (NDJSON). `stream-json` with `-p` needs `--verbose`. |
| `--include-partial-messages` | Adds `stream_event` lines (raw API stream events, text deltas). Skip unless the UI streams tokens. |
| `--input-format stream-json` | Multi-turn over stdin, one `{"type":"user","message":{"role":"user","content":"..."},"parent_tool_use_id":null}` per line. Keep reading stdout until exit or background work is killed. `--replay-user-messages` echoes them. Not needed for one-shot runs. |
| `--permission-mode` | `default` (alias `manual`), `acceptEdits`, `plan`, `auto`, `dontAsk`, `bypassPermissions`. In `-p` with no mode, calls needing approval are denied. Unattended runs: `dontAsk` + explicit `--allowedTools`. `--dangerously-skip-permissions` = `bypassPermissions`, only in a throwaway container. |
| `--allowedTools` / `--disallowedTools` / `--tools` | Rule syntax `Bash(git commit *)` (the space before `*` matters). `--tools` restricts what exists; `--allowedTools` only pre-approves. |
| `--permission-prompts none` (>= 2.1.259) / `--permission-prompt-tool mcp__s__t` | Deny instead of waiting on a permission host / delegate prompts to an MCP tool. |
| `--mcp-config` + `--strict-mcp-config` | Inject the Bauherr MCP server: `{"mcpServers":{"bauherr":{"type":"http","url":"...","headers":{...}}}}`. With `-p` the CLI waits for servers up to `MCP_TIMEOUT` (30 s). Invalid entries are skipped silently; check `mcp_servers[].status` and `mcp_server_errors` in init. |
| `--append-system-prompt[-file]` | Keeps default prompt. `--system-prompt[-file]` replaces it (and drops the git status snapshot). |
| `--max-turns N` | Print mode only. Ends with subtype `error_max_turns`. |
| `--max-budget-usd` | Client-side estimate, can overshoot. Ends with `error_max_budget_usd`. |
| `--model`, `--fallback-model`, `--effort` | Aliases `sonnet`/`opus`/`haiku` or full ID. |
| `--resume <id>` / `--continue` / `--session-id <uuid>` / `--fork-session` / `--no-session-persistence` | Session = JSONL transcript on local disk; resume finds it from any cwd on that machine. On resume, cost is the whole conversation total. Set `--session-id` ourselves to know the id up front. |
| `--settings <file|json>`, `--setting-sources user,project,local` | Hooks live in settings JSON (`PreToolUse`, `PostToolUse`, `Stop`, ...). |
| `--bare` | Skips hooks, skills, auto-memory, CLAUDE.md, ambient MCP; API key only (no OAuth/keychain). Docs: will become the default for `-p`. Hooks via `--settings` do not run in bare. Use for deterministic runs unless our own hooks must fire. |
| `--json-schema` | Validated result in `structured_output`. |
| `--include-hook-events` | `hook_started/progress/response` events in the stream. |
| Signals | SIGINT ends the turn cleanly; SIGTERM exits 143 with no result record. SIGINT first, SIGTERM after a grace period. |
| Env | `ANTHROPIC_API_KEY`, `MCP_TIMEOUT`, `BASH_DEFAULT_TIMEOUT_MS`, `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`. Anthropic does not allow third-party products to offer claude.ai login; use API keys. |

## stream-json message shapes

One JSON object per stdout line, discriminated by `type`. We handle `system`, `assistant`, `user`, `result`; ignore unknown types/subtypes (the protocol grows; `capabilities` in init is for feature detection).

```jsonc
// first line (optional hook_* / plugin_install events may precede)
{"type":"system","subtype":"init","uuid":"..","session_id":"..","cwd":"..","model":"..",
 "tools":["Bash","Read"],"mcp_servers":[{"name":"bauherr","status":"connected"}],
 "mcp_server_errors":[{"name":"..","type":"..","message":".."}],  // only when non-empty
 "permissionMode":"dontAsk","apiKeySource":"..","claude_code_version":"2.1.x",
 "slash_commands":[],"skills":[],"plugins":[],"output_style":"..","capabilities":["..."]}

{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":2000,
 "error_status":529,"error":"overloaded","session_id":"..","uuid":".."}
// error: authentication_failed|oauth_org_not_allowed|account_on_hold|billing_error|rate_limit|
//        overloaded|invalid_request|model_not_found|server_error|max_output_tokens|
//        cloud_credential_error|unknown

{"type":"assistant","uuid":"..","session_id":"..","parent_tool_use_id":null,
 "message":{ /* Anthropic Message: id, model, role, stop_reason, usage,
   content:[{"type":"text","text":".."},{"type":"tool_use","id":"toolu_..","name":"Bash","input":{}}] */ }}

{"type":"user","session_id":"..","parent_tool_use_id":null,
 "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_..","content":"..","is_error":false}]}}
// subagent messages carry parent_tool_use_id = id of the Agent/Skill tool_use; main thread = null

// final record, one per turn. A task notification can start another turn after it:
// read to EOF and use the LAST result.
{"type":"result","subtype":"success","uuid":"..","session_id":"..",
 "is_error":false,              // can be true while subtype is still "success"
 "api_error_status":null,
 "duration_ms":1234,"duration_api_ms":1000,"num_turns":3,
 "result":"final text","stop_reason":"end_turn",
 "total_cost_usd":0.0123,       // client-side estimate, not a bill
 "usage":{ /* NonNullableUsage: input_tokens, output_tokens, cache_* */ },
 "modelUsage":{"<model>":{ /* ModelUsage per model */ }},
 "permission_denials":[{"tool_name":"Bash","tool_use_id":"..","tool_input":{}}],
 "structured_output":{},        // only with --json-schema and valid output
 "terminal_reason":"..",
 "earlier_results":["..."]}     // >= 2.1.353, only if earlier turns answered
// error variants: subtype error_max_turns | error_during_execution | error_max_budget_usd |
// error_max_structured_output_retries; no `result`, instead "errors":["..."];
// same session_id/cost/usage/num_turns fields.
```

Source for the exact types: code.claude.com/docs/en/agent-sdk/typescript (`SDKResultMessage`, `SDKSystemMessage`, `SDKUserMessage`, `SDKAssistantMessage`, `SDKPartialAssistantMessage`), headless page for `api_retry` and `earlier_results`. The inner fields of `usage` / `modelUsage` were not inlined on the page I could read; keep them as `serde_json::Value` until verified against a captured run.

## Code sketches

### reqwest client

```toml
reqwest = { version = "0.13", default-features = false, features = ["rustls", "json", "http2"] }
```

```rust
pub fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("bauherr/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30)) // whole request; override per call for big diffs
        .pool_idle_timeout(Duration::from_secs(60))
        .build()
        .expect("client")
}
```

Retry loop (GitHub: `retry-after`, else `x-ratelimit-remaining == 0` -> wait until `x-ratelimit-reset`, else secondary limit: wait >= 60 s; GitLab: `Retry-After` on 429):

```rust
async fn send(&self, req: RequestBuilder, idempotent: bool) -> Result<Response, Error> {
    let _permit = self.sem.acquire().await?;                    // Semaphore::new(4)
    for attempt in 0..5u32 {
        let res = req.try_clone().ok_or(Error::NotCloneable)?.send().await;
        let wait = match &res {
            Ok(r) if r.status().is_success() || r.status() == StatusCode::NOT_MODIFIED => return Ok(res?),
            Ok(r) if matches!(r.status().as_u16(), 403 | 429) => rate_wait(r.headers()), // None = real 403
            Ok(r) if r.status().is_server_error() && idempotent => Some(backoff(attempt)),
            Err(e) if (e.is_timeout() || e.is_connect()) && idempotent => Some(backoff(attempt)),
            _ => None,
        };
        match wait {
            Some(d) if attempt < 4 => tokio::time::sleep(d).await,
            _ => return into_error(res).await,                  // typed Error::Status { status, body }
        }
    }
    unreachable!()
}
fn backoff(n: u32) -> Duration { Duration::from_millis(500 << n) + jitter() }
```

### GitHub App auth: JWT then cached installation token

```rust
#[derive(Serialize)] struct Claims { iat: u64, exp: u64, iss: String }

fn app_jwt(client_id: &str, pem: &[u8]) -> Result<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let c = Claims { iat: now - 60, exp: now + 9 * 60, iss: client_id.into() }; // exp <= 10 min
    Ok(jsonwebtoken::encode(&Header::new(Algorithm::RS256), &c, &EncodingKey::from_rsa_pem(pem)?)?)
}

// POST https://api.github.com/app/installations/{id}/access_tokens, Bearer <jwt> -> {token, expires_at}
async fn token(&self) -> Result<String> {
    let mut g = self.cache.lock().await;                         // tokio::sync::Mutex<Option<Cached>>
    if g.as_ref().map_or(true, |c| c.expires_at - now() < Duration::from_secs(300)) {
        *g = Some(self.mint().await?);                           // installation tokens live 1 h
    }
    Ok(g.as_ref().unwrap().token.clone())
}
```

Headers on every call: `Authorization: Bearer <token>`, `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2022-11-28`. GraphQL is `POST /graphql` with `{"query","variables"}`; errors come as HTTP 200 with an `errors` array.

### Pagination

GitHub: follow `Link: <...>; rel="next"`, never build page URLs; `per_page=100`. GitLab: `per_page=100`; keyset (`pagination=keyset&order_by=id&sort=asc`, next URL in `Link`) for large lists, else offset (`x-next-page` empty at end).

```rust
fn next_link(h: &HeaderMap) -> Option<String> {
    h.get(LINK)?.to_str().ok()?.split(',')
        .find(|p| p.contains(r#"rel="next""#))
        .and_then(|p| p.split(';').next())
        .map(|u| u.trim().trim_matches(['<', '>']).to_owned())
}
```

### ETag poll

```rust
if let Some((etag, _)) = cache.get(&url) { req = req.header(IF_NONE_MATCH, etag); }
// 304 => reuse cached body. GitHub: an authenticated 304 does not count against the primary limit.
```

### Webhook verification

GitHub: `X-Hub-Signature-256: sha256=<hex>` over the raw body (take `Bytes` in axum before any JSON parse). Test vector from GitHub docs: secret `It's a Secret to Everybody`, body `Hello, World!` -> `sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17`.

```rust
fn verify_github(secret: &[u8], body: &[u8], header: &str) -> bool {
    let Some(sig) = header.strip_prefix("sha256=").and_then(|h| hex::decode(h).ok()) else { return false };
    let mut m = Hmac::<Sha256>::new_from_slice(secret).expect("any key length");
    m.update(body);
    m.verify_slice(&sig).is_ok()                                 // constant time
}
```

GitLab: either `X-Gitlab-Token` == secret (constant-time compare; GitLab discourages it for new hooks) or the signing token: headers `webhook-id`, `webhook-timestamp`, `webhook-signature: v1,<b64>[ v1,<b64>...]`; signed string `{id}.{timestamp}.{body}`; key = base64-decode of the token after `whsec_`; reject stale timestamps. Event type in `X-Gitlab-Event` ("Push Hook").

Respond 2xx fast, enqueue, dedupe on `X-GitHub-Delivery` / `webhook-id`. GitLab disables a hook after 4 consecutive failures (backoff up to 24 h) and permanently after 40.

### Claude Code driver

```rust
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    System(System),
    Assistant(serde_json::Value),
    User(serde_json::Value),
    Result(ResultMsg),
    #[serde(other)] Other,                       // stream_event, future types
}
#[derive(Deserialize)]
struct System { subtype: String, session_id: Option<String>, #[serde(default)] mcp_servers: Vec<McpStatus> }
#[derive(Deserialize)]
struct ResultMsg {
    subtype: String, is_error: bool, session_id: String,
    result: Option<String>, #[serde(default)] errors: Vec<String>,
    total_cost_usd: f64, num_turns: u32, duration_ms: u64,
    usage: serde_json::Value,
    #[serde(rename = "modelUsage", default)] model_usage: serde_json::Value,
    #[serde(default)] permission_denials: Vec<serde_json::Value>,
    structured_output: Option<serde_json::Value>,
}

pub async fn run(cfg: &Run, mut on_event: impl FnMut(&Line)) -> Result<ResultMsg> {
    let mut child = Command::new(&cfg.claude_bin)
        .args(["-p", "--output-format", "stream-json", "--verbose", "--strict-mcp-config",
               "--permission-mode", "dontAsk", "--max-turns"]).arg(cfg.max_turns.to_string())
        .args(["--allowedTools", &cfg.allowed.join(",")])
        .args(["--mcp-config", &cfg.mcp_json])
        .args(["--append-system-prompt", &cfg.system_append])
        .args(["--model", &cfg.model])
        .arg("--").arg(&cfg.prompt)
        .current_dir(&cfg.workdir)
        .env_clear().envs(&cfg.env)              // PATH, HOME, ANTHROPIC_API_KEY only
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .process_group(0).kill_on_drop(true)
        .spawn()?;
    // drain stderr into tracing on a separate task (omitted)
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut last = None;
    while let Some(l) = tokio::time::timeout(cfg.idle, lines.next_line()).await?? {
        match serde_json::from_str::<Line>(&l) {
            Ok(Line::Result(r)) => last = Some(r),
            Ok(ev) => on_event(&ev),
            Err(e) => tracing::warn!(%e, "unparsed claude line"),
        }
    }
    let status = child.wait().await?;
    last.ok_or(Error::NoResult(status))          // crash / SIGTERM: no result record
}
```

Caller: `is_error || subtype != "success"` -> failed run; else take `result` or `structured_output`. Persist `session_id` (for `--resume`), `total_cost_usd`, `usage`, `num_turns`.

Tests: `wiremock` for the HTTP clients. For the driver, make the binary path configurable and point it at a shell script that prints canned NDJSON.

## Pitfalls

- CLI version drift: it releases constantly (docs cite v2.1.353). Pin the version in the worker image, log `claude_code_version` from init, tolerate unknown `type`/`subtype`/fields (`#[serde(other)]`, no `deny_unknown_fields`).
- `subtype:"success"` with `is_error:true` is real (rate limit, auth failure). Check `is_error` first.
- Use the last `result`; more than one can appear. Read stdout to EOF, or background work gets killed ("Nothing reads the output any more").
- Drain stderr concurrently or a full pipe blocks the child.
- SIGTERM yields exit 143 and no result. Send SIGINT first. `kill_on_drop` alone orphans grandchildren (Bash tool processes): own process group, kill the group.
- Without `--bare`, `-p` in a repo runs that repo's `.claude/settings.json` hooks and `.mcp.json` servers with no trust prompt. Factory checks out untrusted repos: use `--bare` with explicit `--mcp-config`, or run inside a sandbox container.
- `--bare` ignores OAuth and keychain; an API key is required. `--mcp-config` entries without `type` are skipped silently; assert `status == "connected"` from init and fail fast.
- `--max-budget-usd` and `total_cost_usd` are estimates; do not bill from them.
- `--allowedTools` does not restrict, it pre-approves. Under `dontAsk` everything else is denied and listed in `permission_denials`.
- Resume needs the transcript on local disk: a worker restart on a new host loses sessions unless `~/.claude` is a persisted volume.
- reqwest 0.13 feature name is `rustls` (0.12 had `rustls-tls`); default features include `default-tls`. Read from the crates.io feature list, not compiled: check `cargo tree -i openssl` shows nothing.
- jsonwebtoken 12 needs `aws_lc_rs` or `rust_crypto`; `aws_lc_rs` needs a C toolchain at build. `from_rsa_pem` accepts GitHub's PKCS#1 PEM.
- GitHub secondary limits (docs): <= 100 concurrent, 900 REST points/min, ~80 content-creating requests/min and 500/h. Serialize writes, honor `retry-after`, never blind-retry non-idempotent POSTs (merge, comment, PR create).
- GitHub primary limits: App installation tokens 5,000/h minimum up to 12,500 (scales with repos/users); GraphQL rate limits surface inside the 200 response, not as 403.
- Installation tokens expire in 1 h (refresh 5 min early); JWT `iat` 60 s in the past, `exp` <= 10 min, `iss` = client ID.
- wiremock 0.6.5 last released 2025-08: slow-moving but works. httpmock 0.9.0 is the fallback.
- Unverified: inner `usage`/`modelUsage` field names, reqwest 0.13 default TLS behavior. Capture one real `--output-format stream-json --verbose` run and commit it as a fixture before locking the serde structs.
