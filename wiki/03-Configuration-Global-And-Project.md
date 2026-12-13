# Chapter 3 — Global and Per-Project Configuration

> **LLM Edition**: Read [`03-Configuration-Global-And-Project-LLM`](./03-Configuration-Global-And-Project-LLM) for deterministic JSON/TOML configuration templates and confinement flags.

`tlc-rs` supports **Global User Configuration** across all projects and **Per-Project Configuration** confined to a single workspace root.

---

## 1. Configuration Precedence Order

`tlc-rs` and AI harnesses resolve settings in this strict priority order (`1` overrides `5`):

| Priority | Scope | Source | Typical Purpose |
| :---: | :--- | :--- | :--- |
| **`1`** | Invocation Flags | CLI arguments (`--tlcrs-mcp-root`, `-workers`, `-config`) | Pin exact bounds or confinement per run. |
| **`2`** | Per-Project Config | `.mcp.json`, `opencode.json`, `.codex/config.toml`, `.cursor/mcp.json` | Jail MCP access to `<PROJECT_ROOT>` and version skills in Git. |
| **`3`** | Spec Companion | `<Spec>.cfg` (or `-config <Custom>.cfg`) | Define `SPECIFICATION`, `INIT`, `NEXT`, `INVARIANT`, `PROPERTY`, and `CONSTANT`. |
| **`4`** | Environment | `PATH`, `TLCRS_BIN`, `TLCRS_ADDONS_SHARE` | Locate binaries in custom prefixes. |
| **`5`** | Global User Config | `~/.gemini/...`, `~/.claude/...`, `~/.grok/...`, `~/.hermes/...` | Provide default `stateless` MCP access across ad-hoc folders. |

---

## 2. Global Configuration (`User-Wide Defaults`)

Global configuration makes `tlc-rs` available in every directory without per-repo setup.

### 2.1 Recommended Global MCP Mode (`stateless`)

Use `--tlcrs-mcp-mode stateless` in global user configurations so `tlc-rs` works across repositories without writing `.tlcrs/` history folders:

```sh
tlc-rs --tlcrs-mcp-config antigravity
tlc-rs --tlcrs-mcp-config claude
tlc-rs --tlcrs-mcp-config opencode
tlc-rs --tlcrs-mcp-config codex
tlc-rs --tlcrs-mcp-config grok
tlc-rs --tlcrs-mcp-config hermes
tlc-rs --tlcrs-mcp-config cursor
```

### 2.2 Global History Control (Classic CLI)

1. Disable `.tlcrs/` run-history files on a classic terminal invocation when you want zero workspace artifacts:
   ```sh
   tlc-rs --tlcrs-history=off Spec.tla
   ```
2. Keep default run history enabled (`--tlcrs-history=auto`) when you use `tlc-rs --tlcrs-diff` across iterative edits.

---

## 3. Per-Project Configuration (`Workspace Isolation & Security Proxy`)

Per-project configuration locks the MCP server inside the repository root and enforces read-only or workspace-scoped execution.

> **Security Rule**: Inspect repository `.mcp.json`, `opencode.json`, `.codex/config.toml`, and `.agents/skills/` files before enabling project MCP in untrusted clones.

### 3.1 Security Proxy Modes (`TlcrsAddonSecurityPolicy.tla` Proven)

| `--tlcrs-mcp-mode` | Allowed Tools | Disk Writes | Recommended Scope |
| :--- | :--- | :--- | :--- |
| **`readonly`** | `tlcrs_sany_check`, `tlcrs_pcal_translate` (`check_only: true`), `tlcrs_check_run` (with native `mermaid`) | **`0` bytes** (`--tlcrs-history=off`, in-memory JSON + Mermaid) | Untrusted specs, CI, PR review agents, strict project sandboxes. |
| **`stateless`** | `tlcrs_sany_check`, `tlcrs_pcal_translate`, `tlcrs_check_run` (synchronous) | Explicit PlusCal `.tla` translation only (`0` `.tlcrs/` history) | Global user config or multi-repo development. |
| **`full`** | All `5` MCP tools (`+ tlcrs_runs_query`, `+ tlcrs_runs_control`) | `.tlcrs/` run history + checkpoints + PlusCal `.tla` | Dedicated formal-methods repository with background runs. |

### 3.2 Generate Project-Confined MCP Files

Replace `/abs/path/to/project` with your repository's canonical absolute path:

1. **Claude Code / Generic `.mcp.json` (`<PROJECT>/.mcp.json`)**:
   ```json
   {
     "mcpServers": {
       "tlc-rs": {
         "command": "tlc-rs",
         "args": [
           "--tlcrs-mcp",
           "--tlcrs-mcp-root",
           "/abs/path/to/project",
           "--tlcrs-mcp-mode",
           "readonly"
         ]
       }
     }
   }
   ```
2. **OpenCode (`<PROJECT>/opencode.json`)**:
   ```json
   {
     "$schema": "https://opencode.ai/config.json",
     "mcp": {
       "servers": {
         "tlc-rs": {
           "type": "local",
           "command": [
             "tlc-rs",
             "--tlcrs-mcp",
             "--tlcrs-mcp-root",
             "/abs/path/to/project",
             "--tlcrs-mcp-mode",
             "readonly"
           ]
         }
       }
     }
   }
   ```
3. **OpenAI Codex (`<PROJECT>/.codex/config.toml`)**:
   ```toml
   [mcp_servers.tlc-rs]
   command = "tlc-rs"
   args = ["--tlcrs-mcp", "--tlcrs-mcp-root", "/abs/path/to/project", "--tlcrs-mcp-mode", "readonly"]
   ```
4. **Cursor (`<PROJECT>/.cursor/mcp.json`)**:
   Use the same JSON structure shown in Step 1.

### 3.3 Per-Project Skill and `.gitignore` Layout

1. Copy `.agents/skills/tlc-rs/` into `<PROJECT>/.agents/skills/tlc-rs/` if you want repository-pinned agent instructions.
2. Add local verification scratch directories to `<PROJECT>/.gitignore`:
   ```gitignore
   .tlcrs/
   states/
   *.trace.json
   ```
3. Commit `.tla` modules and `.cfg` model bounds (`MC<Spec>.tla` + `MC<Spec>.cfg`) to version control.
