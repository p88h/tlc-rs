pub mod coach;
pub mod collector;
pub mod engine;
pub mod html;
pub mod json;
pub mod mermaid;
pub mod parse;
pub mod render;
pub mod trace;

use std::path::PathBuf;
use std::time::Instant;

use tla_msg::sink;

use crate::allocator;
use crate::history;
use crate::options::RunOptions;

pub use collector::{write_atomic, Captured, ChainedTee, Collector};

pub const OPTION_LLM: &str = "--tlcrs-llm";
pub const ENV_LLM: &str = "TLCRS_LLM";
pub const OPTION_EXPLAIN: &str = "--tlcrs-explain";
pub const ENV_EXPLAIN: &str = "TLCRS_EXPLAIN";
pub const OPTION_HTML: &str = "--tlcrs-report-html";
pub const ENV_HTML: &str = "TLCRS_REPORT_HTML";
pub const OPTION_TRACE_JSON: &str = "--tlcrs-trace-json";
pub const ENV_TRACE_JSON: &str = "TLCRS_TRACE_JSON";
pub const OPTION_MERMAID: &str = "--tlcrs-mermaid";
pub const ENV_MERMAID: &str = "TLCRS_MERMAID";
pub const OPTION_DUMP_MERMAID: &str = "--tlcrs-dump-mermaid";
pub const ENV_DUMP_MERMAID: &str = "TLCRS_DUMP_MERMAID";
pub const OPTION_DUMP_MERMAID_MAX: &str = "--tlcrs-dump-mermaid-max";
pub const ENV_DUMP_MERMAID_MAX: &str = "TLCRS_DUMP_MERMAID_MAX";
pub const DEFAULT_DUMP_MERMAID_MAX: usize = 200;
pub const OPTION_ACTION_PARAMS: &str = "--tlcrs-action-params";
pub const ENV_ACTION_PARAMS: &str = "TLCRS_ACTION_PARAMS";
pub const OPTION_PROGRESS_JSON: &str = "--tlcrs-progress-json";
pub const ENV_PROGRESS_JSON: &str = "TLCRS_PROGRESS_JSON";
pub const MAX_DUMP_MERMAID_NODES: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LlmTarget {
    #[default]
    Off,
    Stdout,
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ExplainTarget {
    #[default]
    Off,
    HumanStdout,
    LlmStdout,
    AutoStdout,
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Requested {
    pub llm: Option<LlmTarget>,
    pub explain: Option<ExplainTarget>,
    pub html: Option<PathBuf>,
    pub trace_json: Option<LlmTarget>,
    pub mermaid: Option<LlmTarget>,
    pub dump_mermaid: Option<LlmTarget>,
    pub dump_mermaid_max: Option<usize>,
    pub translate: Option<bool>,
    pub action_params: Option<bool>,
    pub progress_json: Option<crate::live::progress_json::ProgressTarget>,
}

fn parse_llm_target(value: Option<&str>, source: &str) -> Result<LlmTarget, String> {
    match value {
        None | Some("1") | Some("on") | Some("stdout") | Some("-") => Ok(LlmTarget::Stdout),
        Some("0") | Some("off") => Ok(LlmTarget::Off),
        Some("") => Err(format!(
            "Error: {source} requires 'on', 'off', 'stdout' or a file path."
        )),
        Some(path) => Ok(LlmTarget::File(PathBuf::from(path))),
    }
}

fn parse_switch(value: Option<&str>, source: &str) -> Result<bool, String> {
    match value {
        None | Some("1") | Some("on") | Some("true") => Ok(true),
        Some("0") | Some("off") | Some("false") => Ok(false),
        Some(_) => Err(format!("Error: {source} requires 'on', 'off', '1' or '0'.")),
    }
}

impl Requested {
    pub fn apply_llm(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.llm = Some(parse_llm_target(value, source)?);
        Ok(())
    }

    pub fn apply_explain(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        let target = match value {
            None | Some("1") | Some("on") | Some("human") | Some("stdout") | Some("-") => {
                ExplainTarget::HumanStdout
            }
            Some("llm") | Some("agent") => ExplainTarget::LlmStdout,
            Some("auto") => ExplainTarget::AutoStdout,
            Some("0") | Some("off") => ExplainTarget::Off,
            Some("") => {
                return Err(format!(
                    "Error: {source} requires 'human', 'llm', 'auto', 'off' or a file path."
                ))
            }
            Some(path) => ExplainTarget::File(PathBuf::from(path)),
        };
        self.explain = Some(target);
        Ok(())
    }

    pub fn apply_html(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        match value {
            Some("") | None => Err(format!("Error: expect a file path for {source}.")),
            Some("off") | Some("0") => {
                self.html = None;
                Ok(())
            }
            Some(path) => {
                self.html = Some(PathBuf::from(path));
                Ok(())
            }
        }
    }

    pub fn apply_trace_json(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.trace_json = Some(parse_llm_target(value, source)?);
        Ok(())
    }

    pub fn apply_mermaid(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.mermaid = Some(parse_llm_target(value, source)?);
        Ok(())
    }

    pub fn apply_dump_mermaid(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.dump_mermaid = Some(parse_llm_target(value, source)?);
        Ok(())
    }

    pub fn apply_dump_mermaid_max(
        &mut self,
        value: Option<&str>,
        source: &str,
    ) -> Result<(), String> {
        let Some(raw) = value.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(format!(
                "Error: {source} requires an integer between 1 and {MAX_DUMP_MERMAID_NODES}."
            ));
        };
        let parsed = raw
            .parse::<usize>()
            .ok()
            .filter(|&n| (1..=MAX_DUMP_MERMAID_NODES).contains(&n))
            .ok_or_else(|| {
                format!(
                    "Error: {source} requires an integer between 1 and {MAX_DUMP_MERMAID_NODES}."
                )
            })?;
        self.dump_mermaid_max = Some(parsed);
        Ok(())
    }

    pub fn apply_translate(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.translate = Some(parse_switch(value, source)?);
        Ok(())
    }

    pub fn apply_action_params(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.action_params = Some(parse_switch(value, source)?);
        Ok(())
    }

    pub fn apply_progress_json(&mut self, value: Option<&str>, source: &str) -> Result<(), String> {
        self.progress_json = Some(crate::live::progress_json::parse_progress_target(
            value, source,
        )?);
        Ok(())
    }

    pub fn fill_from_environment(
        &mut self,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<(), String> {
        if self.llm.is_none() {
            if let Some(raw) = lookup(ENV_LLM).filter(|s| !s.is_empty()) {
                self.apply_llm(Some(&raw), ENV_LLM)?;
            }
        }
        if self.explain.is_none() {
            if let Some(raw) = lookup(ENV_EXPLAIN).filter(|s| !s.is_empty()) {
                self.apply_explain(Some(&raw), ENV_EXPLAIN)?;
            }
        }
        if self.html.is_none() {
            if let Some(raw) = lookup(ENV_HTML).filter(|s| !s.is_empty()) {
                self.apply_html(Some(&raw), ENV_HTML)?;
            }
        }
        if self.trace_json.is_none() {
            if let Some(raw) = lookup(ENV_TRACE_JSON).filter(|s| !s.is_empty()) {
                self.apply_trace_json(Some(&raw), ENV_TRACE_JSON)?;
            }
        }
        if self.mermaid.is_none() {
            if let Some(raw) = lookup(ENV_MERMAID).filter(|s| !s.is_empty()) {
                self.apply_mermaid(Some(&raw), ENV_MERMAID)?;
            }
        }
        if self.dump_mermaid.is_none() {
            if let Some(raw) = lookup(ENV_DUMP_MERMAID).filter(|s| !s.is_empty()) {
                self.apply_dump_mermaid(Some(&raw), ENV_DUMP_MERMAID)?;
            }
        }
        if self.dump_mermaid_max.is_none() {
            if let Some(raw) = lookup(ENV_DUMP_MERMAID_MAX).filter(|s| !s.is_empty()) {
                self.apply_dump_mermaid_max(Some(&raw), ENV_DUMP_MERMAID_MAX)?;
            }
        }
        if self.translate.is_none() {
            if let Some(raw) = lookup(crate::pcal_cmd::ENV_TRANSLATE).filter(|s| !s.is_empty()) {
                self.apply_translate(Some(&raw), crate::pcal_cmd::ENV_TRANSLATE)?;
            }
        }
        if self.action_params.is_none() {
            if let Some(raw) = lookup(ENV_ACTION_PARAMS).filter(|s| !s.is_empty()) {
                self.apply_action_params(Some(&raw), ENV_ACTION_PARAMS)?;
            }
        }
        if self.progress_json.is_none() {
            if let Some(raw) = lookup(ENV_PROGRESS_JSON).filter(|s| !s.is_empty()) {
                self.apply_progress_json(Some(&raw), ENV_PROGRESS_JSON)?;
            }
        }
        Ok(())
    }

    pub fn progress_active(&self) -> bool {
        matches!(
            self.progress_json,
            Some(
                crate::live::progress_json::ProgressTarget::Stderr
                    | crate::live::progress_json::ProgressTarget::File(_)
                    | crate::live::progress_json::ProgressTarget::Snapshot(_)
            )
        )
    }

    pub fn dump_mermaid_active(&self) -> bool {
        matches!(
            self.dump_mermaid,
            Some(LlmTarget::Stdout | LlmTarget::File(_))
        )
    }

    pub fn effective_dump_mermaid_max(&self) -> usize {
        self.dump_mermaid_max.unwrap_or(DEFAULT_DUMP_MERMAID_MAX)
    }

    pub fn suppress_stdout(&self) -> bool {
        matches!(self.llm, Some(LlmTarget::Stdout))
            || matches!(self.trace_json, Some(LlmTarget::Stdout))
            || matches!(self.mermaid, Some(LlmTarget::Stdout))
            || matches!(self.dump_mermaid, Some(LlmTarget::Stdout))
            || matches!(
                self.explain,
                Some(
                    ExplainTarget::HumanStdout
                        | ExplainTarget::LlmStdout
                        | ExplainTarget::AutoStdout
                )
            )
    }

    pub fn active(&self) -> bool {
        matches!(self.llm, Some(LlmTarget::Stdout | LlmTarget::File(_)))
            || matches!(
                self.trace_json,
                Some(LlmTarget::Stdout | LlmTarget::File(_))
            )
            || matches!(self.mermaid, Some(LlmTarget::Stdout | LlmTarget::File(_)))
            || self.dump_mermaid_active()
            || matches!(
                self.explain,
                Some(
                    ExplainTarget::HumanStdout
                        | ExplainTarget::LlmStdout
                        | ExplainTarget::AutoStdout
                        | ExplainTarget::File(_)
                )
            )
            || self.html.is_some()
    }
}

pub fn is_agent_environment() -> bool {
    const AGENT_VARS: &[&str] = &[
        "TLCRS_LLM",
        "ANTIGRAVITY_AGENT",
        "ANTIGRAVITY_CLI_ALIAS",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "OPENCODE",
        "OPENCODE_CLIENT",
        "CODEX_SANDBOX",
        "CURSOR_TRACE_ID",
        "MCP_SERVER_NAME",
    ];
    AGENT_VARS.iter().any(|k| {
        std::env::var(k)
            .ok()
            .filter(|v| !v.is_empty() && v != "0" && v != "off")
            .is_some()
    })
}

pub fn emit(
    options: &RunOptions,
    collector: &Option<Collector>,
    recorder: &Option<history::recorder::Recorder>,
    started: Instant,
    fp_index: usize,
    seed: i64,
    finish: history::recorder::Finish,
) {
    let Some(collector) = collector else {
        return;
    };
    let captured = collector.snapshot();
    let cfg = options.config_file.as_deref().unwrap_or(&options.main_file);
    let tel = tla_msg::telemetry::state();
    let stage = if finish.outcome == "stopped" {
        tel.last_active_stage().as_str()
    } else {
        tel.snapshot().stage.as_str()
    };
    let ctx = parse::RunContext {
        spec: options.main_file.clone(),
        cfg: format!("{}.cfg", cfg.strip_suffix(".cfg").unwrap_or(cfg)),
        fp_index,
        seed,
        workers: options.workers,
        simulate: options.simulate,
        dfid: options.dfid,
        elapsed_ms: started.elapsed().as_millis(),
        run_id: recorder.as_ref().map(|r| r.id()),
        ram_bytes: allocator::live_bytes().max(tel.peak_ram_bytes()),
        checkpoint_dir: tel.saved_checkpoint(),
        stage,
    };
    let digest = parse::build(&captured, finish.exit, finish.outcome, finish.limit, &ctx);
    let mut stdout_written = false;

    if let Some(target) = &options.llm_ux.llm {
        let text = render::render_5w2h(&digest);
        match target {
            LlmTarget::Off => {}
            LlmTarget::Stdout => {
                print_final_stdout(&text);
                stdout_written = true;
            }
            LlmTarget::File(path) => {
                if let Err(err) = write_atomic(path, &text) {
                    eprintln!("tlc-rs: {err}");
                }
            }
        }
    }

    if let Some(target) = &options.llm_ux.explain {
        match target {
            ExplainTarget::Off => {}
            ExplainTarget::LlmStdout if !stdout_written => {
                print_final_stdout(&render::render_5w2h(&digest));
                stdout_written = true;
            }
            ExplainTarget::AutoStdout if !stdout_written => {
                if is_agent_environment() {
                    print_final_stdout(&render::render_5w2h(&digest));
                } else {
                    let coach = coach::build_coach(&digest);
                    print_final_stdout(&coach::render_human(&digest, &coach));
                }
                stdout_written = true;
            }
            ExplainTarget::HumanStdout if !stdout_written => {
                let coach = coach::build_coach(&digest);
                print_final_stdout(&coach::render_human(&digest, &coach));
                stdout_written = true;
            }
            ExplainTarget::File(path) => {
                let coach = coach::build_coach(&digest);
                let text = coach::render_human(&digest, &coach);
                if let Err(err) = write_atomic(path, &text) {
                    eprintln!("tlc-rs: {err}");
                }
            }
            _ => {}
        }
    }

    if let Some(path) = &options.llm_ux.html {
        let html = html::render_html(&digest);
        if let Err(err) = write_atomic(path, &html) {
            eprintln!("tlc-rs: {err}");
        }
    }

    if let Some(target) = &options.llm_ux.trace_json {
        let js = json::render_trace_json(&digest);
        match target {
            LlmTarget::Off => {}
            LlmTarget::Stdout if !stdout_written => {
                print_final_stdout(&js);
                stdout_written = true;
            }
            LlmTarget::Stdout => {}
            LlmTarget::File(path) => {
                if let Err(err) = write_atomic(path, &js) {
                    eprintln!("tlc-rs: {err}");
                }
            }
        }
    }

    if let Some(target) = &options.llm_ux.mermaid {
        let mmd = mermaid::render_mermaid(&digest);
        match target {
            LlmTarget::Off => {}
            LlmTarget::Stdout if !stdout_written => {
                print_final_stdout(&mmd);
                stdout_written = true;
            }
            LlmTarget::Stdout => {}
            LlmTarget::File(path) => {
                if let Err(err) = write_atomic(path, &mmd) {
                    eprintln!("tlc-rs: {err}");
                }
            }
        }
    }

    if finish.outcome != "refused" {
        if let (Some(target), Some(mc)) = (&options.llm_ux.dump_mermaid, collector.mermaid()) {
            let graph = mc.snapshot();
            let mmd = mermaid::render_state_graph_mermaid(&graph);
            match target {
                LlmTarget::Off => {}
                LlmTarget::Stdout if !stdout_written => {
                    print_final_stdout(&mmd);
                }
                LlmTarget::Stdout => {}
                LlmTarget::File(path) => {
                    if let Err(err) = write_atomic(path, &mmd) {
                        eprintln!("tlc-rs: {err}");
                    }
                }
            }
        }
    }
}

fn print_final_stdout(text: &str) {
    sink::set_tee(None);
    sink::set_quiet(false);
    sink::set_echo(true);
    if tla_msg::limits::stopped() {
        tla_msg::limits::unmetered(|| {
            for line in text.lines() {
                sink::println(line);
            }
        });
    } else {
        for line in text.lines() {
            sink::println(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::progress_json::ProgressTarget;

    #[test]
    fn progress_active_covers_stderr_file_and_snapshot() {
        let mut req = Requested::default();
        assert!(!req.progress_active());
        req.progress_json = Some(ProgressTarget::Off);
        assert!(!req.progress_active());
        req.progress_json = Some(ProgressTarget::Stderr);
        assert!(req.progress_active());
        req.progress_json = Some(ProgressTarget::File(PathBuf::from("progress.ndjson")));
        assert!(req.progress_active());
        req.progress_json = Some(ProgressTarget::Snapshot(PathBuf::from("progress.json")));
        assert!(req.progress_active());
    }
}
