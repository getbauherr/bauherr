# Credits and references

Bauherr keeps its rules in tools, not in prose. This page credits the outside sources the rules come from and points at the file that checks each one. A practice is listed only when a file in this repository enforces or states it today.

| Source | What Bauherr takes from it | Enforced by |
|---|---|---|
| Lauren Tan, talk [All Code Is Slop (Except Mine)](https://www.youtube.com/watch?v=O_zcc6Xl12g), AI Engineer Code Summit, 2026-11-11 | Put a rule into code or a check before prose. Ban comments. Directories are import boundaries. A lint message names the fix. Clean up what an agent could copy. | `Cargo.toml` lints, `eslint.config.mjs`, `pack/rules/no-comments.md`, `AGENTS.md` |
| Lauren Tan, [pstack](https://github.com/cursor/plugins/tree/main/pstack) | A comment allowlist. A disable directive needs a reason. | `pack/rules/no-comments.md` |
| Addy Osmani, [Agentic Code Quality](https://addyosmani.com/blog/agentic-code-quality/) | Size and complexity limits enforced by lint. | `eslint.config.mjs`, `Cargo.toml` lints |
| Addy Osmani, [Agent Harness Engineering](https://addyosmani.com/blog/agent-harness-engineering/) | A short agents file. Hooks that are silent on success. | `AGENTS.md`, `.githooks/` |
| Addy Osmani, [Brownfield Agentic Engineering](https://addyosmani.com/blog/brownfield-agentic-engineering/) | Write down only what the code cannot say. Move a rule into a lint rule, hook, type or test. | `Cargo.toml` lints, `eslint.config.mjs` |
| Addy Osmani, [Long-running Agents](https://addyosmani.com/blog/long-running-agents/) | Tests are not skipped or parked. Typecheck and lint run as hooks. | `.github/workflows/ci.yml`, `.githooks/` |
| Addy Osmani, [Software Factories, Light and Dark](https://addyosmani.com/blog/software-factories/) | Types catch mistakes before review. | `Cargo.toml` lints, the generated types in `web/src/api/generated` |
| firsttris, [haben](https://github.com/firsttris/haben) | One place per rule. A limit on function length. | `AGENTS.md`, `eslint.config.mjs` |
| storytold, [autocraft](https://github.com/storytold/autocraft) | One module writes to the forge, and a check enforces it. | `crates/server/src/forge_io/writer` (private constructor) |
| Matt Pocock, [skills](https://github.com/mattpocock/skills) | A mechanical mistake becomes a deterministic check. Ask in one round with a recommended answer. | `bauherr pack lint`, `AGENTS.md` |
| storytold, [craft-anything](https://github.com/storytold/craft-anything) | End a turn with a handoff written for a stranger. | `AGENTS.md` |
| Anthropic, Claude Code [Code Review](https://code.claude.com/docs/en/code-review.md) | A review skips what CI already enforces. | `REVIEW.md` |
