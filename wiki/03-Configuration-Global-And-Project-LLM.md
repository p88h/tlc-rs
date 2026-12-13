# Chapter 3 — Global & Project Config — LLM Edition (`03-Configuration-Global-And-Project-LLM`)

> **Human Edition**: [`03-Configuration-Global-And-Project`](./03-Configuration-Global-And-Project)

## 1. `5W2H` Execution Header

```text
WHO=llm-agent
WHAT=CONFIGURE_GLOBAL_OR_PROJECT_SCOPE
WHEN=setting-up-mcp-skills-or-workspace-confinement
WHERE=global-home-or-project-root
WHY=enforce-least-privilege-and-deterministic-bounds
HOW=select-mcp-mode-and-canonical-mcp-root
HOW_MUCH=modes=3,proven_invariants=5
```

## 2. Scope & Security Mode Selector

| Deployment Target | Required CLI Args for `tlc-rs` MCP | Disk Mutation Guarantee |
| :--- | :--- | :--- |
| **Untrusted / Review / CI Project** | `["--tlcrs-mcp", "--tlcrs-mcp-root", "<CANONICAL_PROJECT_PATH>", "--tlcrs-mcp-mode", "readonly"]` | `0` bytes written anywhere on disk |
| **Trusted Project Authoring (PlusCal/Tests)** | `["--tlcrs-mcp", "--tlcrs-mcp-root", "<CANONICAL_PROJECT_PATH>", "--tlcrs-mcp-mode", "stateless"]` | Confined strictly inside `<CANONICAL_PROJECT_PATH>` |
| **Global User Default (`~/*`)** | `["--tlcrs-mcp", "--tlcrs-mcp-mode", "stateless"]` | `0` `.tlcrs/` background history directories |

## 3. Per-Project Config File Locations

| Harness | Project Config Path | Key Schema Root |
| :--- | :--- | :--- |
| Claude Code / Antigravity | `<PROJECT>/.mcp.json` | `{"mcpServers": {"tlc-rs": {"command": "tlc-rs", "args": [...]}}}` |
| Cursor | `<PROJECT>/.cursor/mcp.json` | `{"mcpServers": {"tlc-rs": {"command": "tlc-rs", "args": [...]}}}` |
| OpenCode | `<PROJECT>/opencode.json` | `{"mcp": {"servers": {"tlc-rs": {"type": "local", "command": ["tlc-rs", ...]}}}}` |
| OpenAI Codex | `<PROJECT>/.codex/config.toml` | `[mcp_servers.tlc-rs]\ncommand = "tlc-rs"\nargs = [...]` |
| Portable Skill | `<PROJECT>/.agents/skills/tlc-rs/SKILL.md` | `<= 45` lines router + `references/*` (`<= 75` lines each) |

## 4. Proven Security Confinement Rules (`TlcrsAddonSecurityPolicy.tla`)

1. Resolve `<CANONICAL_PROJECT_PATH>` via `pwd -P` before writing `--tlcrs-mcp-root`.
2. Do not point `--tlcrs-mcp-root` at a symlink.
3. Do not place symlinks escaping `<CANONICAL_PROJECT_PATH>` inside any specification directory (`tlc-rs` rejects transitive symlink escapes).
4. Do not name any path segment with a leading `-` (`tlc-rs` blocks option-injection segments before and after `canonicalize`).
5. Do not pass `--tlcrs-mcp-root` or `--tlcrs-mcp-mode` without `--tlcrs-mcp` (classic CLI exits `2` to preserve CLI sovereignty).
6. Generate standard host snippets via `tlc-rs --tlcrs-mcp-config <claude|opencode|antigravity|codex|grok|hermes|cursor>`.
7. Audit repository `.mcp.json` and `.agents/skills/` files before activating project MCP inside untrusted clones.
