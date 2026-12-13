pub mod exec;
pub mod jsonrpc;
pub mod policy;
pub mod tools;

use std::fs;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use crate::llm::json::json_escape;
use crate::llm::trace::shell_arg;
use jsonrpc::{parse_json, read_message, rpc_err, rpc_ok, write_message, Framing, JVal};
use policy::ToolError;
pub use policy::{McpMode, McpPolicy};
use tools::{call_tool, tools_list_json};

pub const OPTION_MCP: &str = "--tlcrs-mcp";
pub const OPTION_MCP_CONFIG: &str = "--tlcrs-mcp-config";
pub const OPTION_MCP_ROOT: &str = "--tlcrs-mcp-root";
pub const OPTION_MCP_MODE: &str = "--tlcrs-mcp-mode";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostTarget {
    Claude,
    OpenCode,
    Antigravity,
    Codex,
    Grok,
    Hermes,
    Cursor,
    All,
}

pub fn parse_config_args(args: &[String]) -> Result<HostTarget, String> {
    let mut target: Option<HostTarget> = None;
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = &args[idx];
        idx += 1;
        if let Some(inline) = arg.strip_prefix("--tlcrs-mcp-config=") {
            target = Some(parse_host(inline)?);
            continue;
        }
        if arg == OPTION_MCP_CONFIG {
            if let Some(next) = args.get(idx) {
                if !next.starts_with('-') {
                    idx += 1;
                    target = Some(parse_host(next)?);
                }
            }
            continue;
        }
        return Err(format!(
            "Error: unrecognized --tlcrs-mcp-config argument: {arg}"
        ));
    }
    Ok(target.unwrap_or(HostTarget::All))
}

fn parse_host(raw: &str) -> Result<HostTarget, String> {
    match raw.to_ascii_lowercase().as_str() {
        "claude" | "claude-code" | "claude-desktop" => Ok(HostTarget::Claude),
        "opencode" | "open-code" => Ok(HostTarget::OpenCode),
        "antigravity" | "agy" => Ok(HostTarget::Antigravity),
        "codex" | "openai" | "openai-codex" => Ok(HostTarget::Codex),
        "grok" | "xai" => Ok(HostTarget::Grok),
        "hermes" | "hermes-agent" => Ok(HostTarget::Hermes),
        "cursor" => Ok(HostTarget::Cursor),
        "all" => Ok(HostTarget::All),
        _ => Err(format!(
            "Error: --tlcrs-mcp-config expects 'claude', 'opencode', 'antigravity', 'codex', 'grok', 'hermes', 'cursor', or 'all' (got '{raw}')."
        )),
    }
}

pub fn parse_mcp_args(args: &[String]) -> Result<McpPolicy, String> {
    let mut root: Option<PathBuf> = None;
    let mut mode = McpMode::Full;
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = &args[idx];
        idx += 1;
        if arg == OPTION_MCP {
            continue;
        }
        if let Some(inline) = arg.strip_prefix("--tlcrs-mcp-root=") {
            root = Some(parse_root_dir(inline)?);
            continue;
        }
        if arg == OPTION_MCP_ROOT {
            let Some(next) = args.get(idx) else {
                return Err("Error: expect an absolute directory for --tlcrs-mcp-root.".to_string());
            };
            idx += 1;
            root = Some(parse_root_dir(next)?);
            continue;
        }
        if let Some(inline) = arg.strip_prefix("--tlcrs-mcp-mode=") {
            mode = parse_mode(inline)?;
            continue;
        }
        if arg == OPTION_MCP_MODE {
            let Some(next) = args.get(idx) else {
                return Err(
                    "Error: expect 'full', 'stateless', or 'readonly' for --tlcrs-mcp-mode."
                        .to_string(),
                );
            };
            idx += 1;
            mode = parse_mode(next)?;
            continue;
        }
        return Err(format!(
            "Error: unrecognized --tlcrs-mcp argument: '{arg}'."
        ));
    }
    Ok(McpPolicy { root, mode })
}

fn parse_root_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err(format!(
            "Error: --tlcrs-mcp-root requires an existing absolute directory (got '{trimmed}')."
        ));
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err(format!(
            "Error: --tlcrs-mcp-root must be an absolute path (got '{trimmed}')."
        ));
    }
    let canon = fs::canonicalize(path)
        .map_err(|e| format!("Error: cannot canonicalize --tlcrs-mcp-root '{trimmed}': {e}."))?;
    if !canon.is_dir() {
        return Err(format!(
            "Error: --tlcrs-mcp-root is not a directory ('{trimmed}')."
        ));
    }
    for comp in canon.components() {
        if let std::path::Component::Normal(seg) = comp {
            if seg.to_string_lossy().starts_with('-') {
                return Err(format!(
                    "Error: --tlcrs-mcp-root path components must not start with '-' ('{}').",
                    canon.display()
                ));
            }
        }
    }
    Ok(canon)
}

fn parse_mode(raw: &str) -> Result<McpMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "full" => Ok(McpMode::Full),
        "stateless" => Ok(McpMode::Stateless),
        "readonly" | "read-only" => Ok(McpMode::Readonly),
        _ => Err(format!(
            "Error: --tlcrs-mcp-mode expects 'full', 'stateless', or 'readonly' (got '{raw}')."
        )),
    }
}

pub fn print_mcp_config(target: &HostTarget) -> i32 {
    let bin = std::env::current_exe()
        .ok()
        .map_or_else(|| "tlc-rs".to_string(), |p| p.display().to_string());
    let bin_sh = shell_arg(&bin);
    let bin_esc = json_escape(&bin);

    let claude = format!(
        "# Claude Code CLI:\nclaude mcp add tlc-rs -- {bin_sh} --tlcrs-mcp\n\n# Claude Code (.mcp.json) / Claude Desktop (claude_desktop_config.json):\n{{\n  \"mcpServers\": {{\n    \"tlc-rs\": {{\n      \"command\": \"{bin_esc}\",\n      \"args\": [\"--tlcrs-mcp\"]\n    }}\n  }}\n}}"
    );
    let opencode = format!(
        "# OpenCode CLI / Desktop (opencode.json):\n{{\n  \"$schema\": \"https://opencode.ai/config.json\",\n  \"mcp\": {{\n    \"servers\": {{\n      \"tlc-rs\": {{\n        \"type\": \"local\",\n        \"command\": [\"{bin_esc}\", \"--tlcrs-mcp\"]\n      }}\n    }}\n  }}\n}}"
    );
    let antigravity = format!(
        "# Antigravity (mcp_config.json):\n{{\n  \"mcpServers\": {{\n    \"tlc-rs\": {{\n      \"command\": \"{bin_esc}\",\n      \"args\": [\"--tlcrs-mcp\"]\n    }}\n  }}\n}}"
    );
    let codex = format!(
        "# OpenAI Codex CLI (~/.codex/config.toml or .codex/config.toml):\n[mcp_servers.tlc-rs]\ncommand = \"{bin_esc}\"\nargs = [\"--tlcrs-mcp\"]\nstartup_timeout_sec = 10\ntool_timeout_sec = 300"
    );
    let grok = format!(
        "# Grok Build CLI:\ngrok mcp add tlc-rs -- {bin_sh} --tlcrs-mcp\n\n# Grok (~/.grok/config.toml):\n[mcp_servers.tlc-rs]\ncommand = \"{bin_esc}\"\nargs = [\"--tlcrs-mcp\"]\nstartup_timeout_sec = 10"
    );
    let hermes = format!(
        "# Hermes Agent (~/.hermes/config.yaml):\nmcp_servers:\n  tlc_rs:\n    command: \"{bin_esc}\"\n    args:\n      - \"--tlcrs-mcp\"\n    trust: \"full\""
    );
    let cursor = format!(
        "# Cursor (.cursor/mcp.json):\n{{\n  \"mcpServers\": {{\n    \"tlc-rs\": {{\n      \"command\": \"{bin_esc}\",\n      \"args\": [\"--tlcrs-mcp\"]\n    }}\n  }}\n}}"
    );

    match target {
        HostTarget::Claude => println!("{claude}"),
        HostTarget::OpenCode => println!("{opencode}"),
        HostTarget::Antigravity => println!("{antigravity}"),
        HostTarget::Codex => println!("{codex}"),
        HostTarget::Grok => println!("{grok}"),
        HostTarget::Hermes => println!("{hermes}"),
        HostTarget::Cursor => println!("{cursor}"),
        HostTarget::All => {
            println!("{claude}\n\n{opencode}\n\n{antigravity}\n\n{codex}\n\n{grok}\n\n{hermes}\n\n{cursor}");
        }
    }
    0
}

pub fn serve_stdio(policy: &McpPolicy) -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut framing_hint = Framing::Line;
    loop {
        match read_message(&mut reader, &mut framing_hint) {
            Ok(Some((raw, framing))) => {
                if let Some(reply) = handle_rpc(&raw, policy) {
                    if write_message(&mut writer, framing, &reply).is_err() {
                        break;
                    }
                }
            }
            Ok(None) => return 0,
            Err(err) => {
                let msg = rpc_err("null", -32700, &format!("parse/framing error: {err}"));
                let _ = write_message(&mut writer, framing_hint, &msg);
                return 1;
            }
        }
    }
    0
}

pub fn handle_rpc(raw: &str, policy: &McpPolicy) -> Option<String> {
    let doc = match parse_json(raw) {
        Ok(v) => v,
        Err(e) => return Some(rpc_err("null", -32700, &format!("Invalid JSON: {e}"))),
    };
    if !doc.is_object() {
        return Some(rpc_err(
            "null",
            -32600,
            "JSON-RPC request must be a JSON object",
        ));
    }
    let id_opt = doc.get("id");
    if let Some(id_val) = id_opt {
        if !id_val.is_valid_id() {
            return Some(rpc_err(
                "null",
                -32600,
                "Invalid 'id' type in JSON-RPC request",
            ));
        }
    }
    let reply_id = || id_opt.map_or_else(|| "null".to_string(), JVal::to_id_json);
    if doc.get("jsonrpc").and_then(JVal::as_str) != Some("2.0") {
        return Some(rpc_err(
            &reply_id(),
            -32600,
            "Missing or invalid 'jsonrpc': '2.0'",
        ));
    }
    let Some(method) = doc
        .get("method")
        .and_then(JVal::as_str)
        .filter(|m| !m.is_empty())
    else {
        return Some(rpc_err(
            &reply_id(),
            -32600,
            "Missing 'method' in JSON-RPC request",
        ));
    };
    let id_json = id_opt?.to_id_json();
    let params = doc.get("params");
    if let Some(p) = params {
        if !matches!(p, JVal::Obj(_) | JVal::Arr(_) | JVal::Null) {
            return Some(rpc_err(
                &id_json,
                -32602,
                "JSON-RPC 'params' must be an object or array",
            ));
        }
    }

    match method {
        "initialize" => {
            let requested = params
                .and_then(|p| p.get("protocolVersion"))
                .and_then(JVal::as_str)
                .unwrap_or("2025-06-18");
            let version = match requested {
                "2025-06-18" | "2025-03-26" | "2024-11-05" => requested,
                _ => "2025-06-18",
            };
            let res = format!(
                "{{\"protocolVersion\":\"{}\",\"capabilities\":{{\"tools\":{{\"listChanged\":false}}}},\"serverInfo\":{{\"name\":\"tlc-rs\",\"version\":\"{}\"}}}}",
                json_escape(version),
                json_escape(env!("CARGO_PKG_VERSION"))
            );
            Some(rpc_ok(&id_json, &res))
        }
        "ping" => Some(rpc_ok(&id_json, "{}")),
        "tools/list" => Some(rpc_ok(&id_json, tools_list_json())),
        "resources/list" => Some(rpc_ok(&id_json, "{\"resources\":[]}")),
        "prompts/list" => Some(rpc_ok(&id_json, "{\"prompts\":[]}")),
        "tools/call" => {
            let Some(tool_name) = params.and_then(|p| p.get("name")).and_then(JVal::as_str) else {
                return Some(rpc_err(
                    &id_json,
                    -32602,
                    "Missing tool 'name' in tools/call",
                ));
            };
            let tool_args = params.and_then(|p| p.get("arguments"));
            match call_tool(tool_name, tool_args, policy) {
                Ok((text, is_err)) => {
                    let result = format!(
                        "{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"isError\":{}}}",
                        json_escape(&text),
                        if is_err { "true" } else { "false" }
                    );
                    Some(rpc_ok(&id_json, &result))
                }
                Err(ToolError::InvalidParams(msg)) => Some(rpc_err(&id_json, -32602, &msg)),
                Err(ToolError::Internal(msg)) => Some(rpc_err(&id_json, -32603, &msg)),
            }
        }
        _ => Some(rpc_err(
            &id_json,
            -32601,
            &format!("Method not found: {method}"),
        )),
    }
}
