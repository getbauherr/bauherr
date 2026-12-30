# Legal notes for operators

Not legal advice. Check your own situation with a lawyer.

## What leaves the instance

| To whom | What | Why |
|---|---|---|
| The Workspace's own LLM provider, through the bundled gateway | Prompts, code and context of Runs | Agents need a model |
| The forge, GitHub or GitLab | API calls with the Workspace's forge credential | Read and change Tickets, push branches, open MRs |

Nothing else leaves by default, except the daily download of the public model price catalog ([gateway](gateway.md#prices-and-models-update-themselves)).

## Provider credential per Workspace

Every Workspace must use its own provider credential. One shared key across Workspaces is not allowed.

Bauherr runs the Claude Code CLI, which is under Anthropic's Commercial Terms, not Apache-2.0; see the [terms](https://code.claude.com/docs/en/legal-and-compliance). The relevant rules:

> Customers may not pay for, resell, or intermediate Claude usage on their end users' behalf. Each end user must authenticate with their own Anthropic API key, Claude subscription plan credentials, or 3P inference provider credential (Amazon Bedrock, Google Cloud's Agent Platform, Microsoft Foundry).

Subscription credentials are allowed by Anthropic only for a person signing in to the unmodified Claude Code binary; Bauherr's Runner therefore uses API keys only.

- Use API keys only. Never use subscription or OAuth credentials.
- Developers may not collect or store Claude.ai credentials.
- If you operate Bauherr for a client, the client's key is used and billed to the client.
- 3P credentials from Bedrock, Vertex or Foundry, and self-hosted or OpenAI-compatible endpoints are the Workspace's own; Bauherr never intermediates Claude for third parties.

Bauherr ships the Claude Code binary unmodified, at a version pinned in the `Dockerfile`. Do not modify it or remove or restrict a built-in auth method.

## Owner-session passthrough

The gateway's `sub/*` and `claude-*` model families forward the caller's own `Authorization` header to Anthropic. They carry the same login under the names Claude Code sends by itself. They are only for the Workspace owner's own, unmodified Claude Code session. Never for Product users, clients or spawned agents. The Runner uses `ws-<slug>/*` with the Workspace API key only. Bauherr never collects, stores or logs the token:

- In `deploy/gateway/config.yaml.tmpl`, `sub/*` and `claude-*` have no `params.apiKey`, only `auth.passthrough` of the request header. `x-agw-key`, `x-api-key` and `x-goog-api-key` are removed before upstream.
- `frontendPolicies.accessLog` adds only run, stage, product, ticket, session name, role and tool name (`user-agent`) headers; `database.llm` stays `metadata`, so no header or prompt is persisted.
- Only keys with `metadata.kind: owner-session` pass the `sub/*` authorization rule. `ensure_session_key` in `crates/server/src/gateway/admin.rs` creates them with `allowedModels: ["sub/*", "claude-*", "ws-<slug>/*"]`.
- The same key may call `ws-<slug>/*`, the owner's own use of the Workspace API key. Those routes set `params.apiKey`, which replaces the forwarded `Authorization`, and strip `x-agw-key`.

### Other vendors' subscriptions

Only Claude Code's own login is passed through. Anthropic documents gateways that forward it, see [LLM gateway](https://code.claude.com/docs/en/llm-gateway), while limiting the same terms to the unmodified Claude Code binary.

For the other coding tools the gateway offers no subscription passthrough. Codex's ChatGPT login and Gemini CLI's Google login are issued for the vendor's own endpoints. The tools document no gateway route for them. Gemini CLI's custom endpoint works only with an API key. Their terms on forwarding those logins through a third-party proxy were not found in the documentation. They use the Workspace's API key for that vendor instead. See [gateway.md](gateway.md).

## What is stored

- The gateway stores no prompts. `accessLog.database.llm` is never set to `full`.
- Request logs hold tokens, cost, trace id, run and ticket headers. They are pruned after 180 days.
- Bauherr stores the accounts' email addresses. Cover this in your privacy notice as the controller.
- Provider-side retention and data processing follow the Workspace's agreement with its provider. Sign the provider's data processing terms.

## Egress policy

The providers allowed per Workspace are the egress policy. A Workspace reaches only the providers configured for it; the Workspace's credential never reaches an agent. ## Libraries

The web app uses shadcn/ui components (copied into the repository), Radix UI, Sonner, dnd-kit, CodeMirror, Mermaid and tw-shimmer. The chat surfaces use assistant-ui (`@assistant-ui/react` and registry components copied into `web/src/components/assistant-ui`, listed in `web/registry.lock.json`). The binary is built from Rust crates listed in `Cargo.lock`, under their own licences. Notices are in `NOTICE`.

## Optional dashboards profile

If you add a dashboards stack licensed under AGPL-3.0, such as Grafana or Loki, run the unmodified upstream images as separate services. Bauherr does not link to them. If you modify them, you must offer your changes under the AGPL.

## Trademarks

"Bauherr" is a project name; Apache-2.0 Section 6 grants no trademark rights. "Claude" and "Claude Code" are trademarks of Anthropic. You may say in plain text that Bauherr runs Claude Code. Do not use their names or logos in a product name or logo, or imply endorsement.

See [NOTICE](https://github.com/getbauherr/bauherr/blob/main/NOTICE) for third-party licences.
