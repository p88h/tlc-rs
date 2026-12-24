//! As opções `--tlcrs-*` (recursos do tla-rs que o jar não tem, decisão D22): os limites de execução (card 019) e o histórico de execuções (card 020). Cada uma aceita o valor separado ou depois de `=`; `--tlcrs-history` sozinha liga o histórico.

use super::{usage, Reader, Stop};
use crate::history::request as history_request;
use crate::limits;
use crate::priority;

impl Reader<'_> {
    /// Uma opção que começa com `--tlcrs-`.
    pub(super) fn tlcrs(&mut self, option: &str) -> Result<(), Stop> {
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (option, None),
        };
        if name == "--tlcrs-runs" {
            return usage("Error: --tlcrs-runs must be the first argument on the line.");
        }
        if name == priority::OPTION {
            let Some(text) = inline.or_else(|| self.value()) else {
                return usage(priority::missing_value());
            };
            self.priority = Some(priority::parse(&text, priority::OPTION).map_err(Stop::Usage)?);
            return Ok(());
        }
        if name == crate::llm::OPTION_LLM {
            let val = inline.or_else(|| self.optional_ux_value());
            return self
                .llm_ux
                .apply_llm(val.as_deref(), crate::llm::OPTION_LLM)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_EXPLAIN {
            let val = inline.or_else(|| self.optional_ux_value());
            return self
                .llm_ux
                .apply_explain(val.as_deref(), crate::llm::OPTION_EXPLAIN)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_HTML {
            let val = inline.or_else(|| self.value());
            return self
                .llm_ux
                .apply_html(val.as_deref(), crate::llm::OPTION_HTML)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_TRACE_JSON {
            let val = inline.or_else(|| self.optional_ux_value());
            return self
                .llm_ux
                .apply_trace_json(val.as_deref(), crate::llm::OPTION_TRACE_JSON)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_MERMAID {
            let val = inline.or_else(|| self.optional_ux_value());
            return self
                .llm_ux
                .apply_mermaid(val.as_deref(), crate::llm::OPTION_MERMAID)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_DUMP_MERMAID {
            let val = inline.or_else(|| self.optional_ux_value());
            return self
                .llm_ux
                .apply_dump_mermaid(val.as_deref(), crate::llm::OPTION_DUMP_MERMAID)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_DUMP_MERMAID_MAX {
            let val = inline.or_else(|| self.value());
            return self
                .llm_ux
                .apply_dump_mermaid_max(val.as_deref(), crate::llm::OPTION_DUMP_MERMAID_MAX)
                .map_err(Stop::Usage);
        }
        if name == crate::pcal_cmd::OPTION_TRANSLATE {
            let val = inline.or_else(|| self.optional_bool_value());
            return self
                .llm_ux
                .apply_translate(val.as_deref(), crate::pcal_cmd::OPTION_TRANSLATE)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_ACTION_PARAMS {
            let val = inline.or_else(|| self.optional_bool_value());
            return self
                .llm_ux
                .apply_action_params(val.as_deref(), crate::llm::OPTION_ACTION_PARAMS)
                .map_err(Stop::Usage);
        }
        if name == crate::llm::OPTION_PROGRESS_JSON {
            let val = inline.or_else(|| self.optional_progress_value());
            return self
                .llm_ux
                .apply_progress_json(val.as_deref(), crate::llm::OPTION_PROGRESS_JSON)
                .map_err(Stop::Usage);
        }
        if name == super::ext::OPTION_EXT {
            let val = inline.or_else(|| self.optional_bool_value());
            return self
                .ext
                .apply_ext(val.as_deref(), super::ext::OPTION_EXT)
                .map_err(Stop::Usage);
        }
        if name == super::ext::OPTION_MACHINE_CLOSURE {
            let val = inline.or_else(|| self.optional_bool_value());
            return self
                .ext
                .apply_machine_closure(val.as_deref(), super::ext::OPTION_MACHINE_CLOSURE)
                .map_err(Stop::Usage);
        }
        if let Some(kind) = limits::kind_of_option(name) {
            let Some(text) = inline.or_else(|| self.value()) else {
                return usage(limits::missing_value(kind));
            };
            return limits::apply(&mut self.limits, kind, &text, limits::Source::Option)
                .map_err(Stop::Usage);
        }
        if let Some(item) = history_request::item_of_option(name) {
            let text = match inline {
                Some(text) => Some(text),
                None if history_request::takes_value(item) => match self.value() {
                    Some(text) => Some(text),
                    None => return usage(history_request::missing_value(item)),
                },
                None => None,
            };
            return history_request::apply(&mut self.history, item, text.as_deref(), name, true)
                .map_err(Stop::Usage);
        }
        usage(format!("Error: unrecognized option: {option}"))
    }

    fn optional_ux_value(&mut self) -> Option<String> {
        let next = self.args.get(self.index)?;
        let known_mode = matches!(
            next.as_str(),
            "-" | "0" | "1" | "on" | "off" | "stdout" | "human" | "llm" | "agent" | "auto"
        );
        if known_mode {
            self.index += 1;
            return Some(next.clone());
        }
        if next.starts_with('-') || next.ends_with(".tla") {
            return None;
        }
        if self.main_file.is_some() || self.index + 1 < self.args.len() {
            self.index += 1;
            return Some(next.clone());
        }
        None
    }

    fn optional_bool_value(&mut self) -> Option<String> {
        let next = self.args.get(self.index)?;
        if matches!(next.as_str(), "0" | "1" | "on" | "off" | "true" | "false") {
            self.index += 1;
            return Some(next.clone());
        }
        None
    }

    fn optional_progress_value(&mut self) -> Option<String> {
        let next = self.args.get(self.index)?;
        let known = matches!(
            next.as_str(),
            "-" | "0" | "1" | "on" | "off" | "stderr" | "stdout"
        );
        if known {
            self.index += 1;
            return Some(next.clone());
        }
        if next.starts_with('-') || next.ends_with(".tla") {
            return None;
        }
        if self.main_file.is_some() || self.index + 1 < self.args.len() {
            self.index += 1;
            return Some(next.clone());
        }
        None
    }
}
