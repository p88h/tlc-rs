use std::fmt::Write as _;

use super::parse::{clean_field, Digest};

pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

pub fn render_trace_json(digest: &Digest) -> String {
    let mut out = String::with_capacity(1024);
    let (spec_base, span) = split_spec_and_span(&digest.where_spec, digest);
    let prop = extract_violated_property(&digest.why_text);
    let replay = extract_replay_command(&digest.how_text);

    out.push_str("{\n");
    push_kv_str(&mut out, "schema", "tlcrs.trace.v1", true);
    push_kv_str(&mut out, "verdict", digest.what_code, true);
    let is_sound_proof = digest.proof
        && digest.exit == 0
        && digest.queue == 0
        && digest.what_code == "VALID_EXHAUSTIVE";
    let _ = writeln!(out, "  \"exit\": {},", digest.exit);
    let _ = writeln!(
        out,
        "  \"proof\": {},",
        if is_sound_proof { "true" } else { "false" }
    );
    push_kv_str(&mut out, "summary", digest.what_text, true);
    push_kv_str(&mut out, "why", &clean_field(&digest.why_text), true);
    push_kv_str(&mut out, "spec", &spec_base, true);
    push_kv_str(&mut out, "span", &span, true);
    push_kv_str(&mut out, "cfg", &digest.where_cfg, true);
    push_kv_str(&mut out, "stage", digest.stage, true);
    if let Some(engine) = &digest.engine {
        let _ = writeln!(
            out,
            "  \"engine\": {{\"name\": \"{}\", \"flat_states\": {}, \"interpreted_states\": {}, \"refused\": [{}]}},",
            json_escape(&engine.name),
            engine.flat_states,
            engine.interpreted_states,
            engine
                .refusals
                .iter()
                .map(|item| format!("\"{}\"", json_escape(item)))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if digest.run_id == "-" || digest.run_id.is_empty() {
        out.push_str("  \"run_id\": null,\n");
    } else {
        push_kv_str(&mut out, "run_id", &digest.run_id, true);
    }
    match &prop {
        Some(p) => push_kv_str(&mut out, "violated_property", p, true),
        None => out.push_str("  \"violated_property\": null,\n"),
    }
    match digest.lasso_step {
        Some(step) => {
            let _ = writeln!(out, "  \"lasso_start_step\": {step},");
        }
        None => out.push_str("  \"lasso_start_step\": null,\n"),
    }
    push_str_array(&mut out, "changed_vars", &digest.changed_vars, true);
    push_str_array(&mut out, "dead_actions", &digest.dead_actions, true);

    out.push_str("  \"metrics\": {");
    let _ = write!(
        out,
        "\"generated\": {}, \"distinct\": {}, \"queue\": {}, \"depth\": {}, \"elapsed_ms\": {}, \"ram_mib\": {}, \"workers\": {}, \"fp_collision\": \"{}\"",
        digest.generated,
        digest.distinct,
        digest.queue,
        digest.depth,
        digest.elapsed_ms,
        digest.ram_mib,
        digest.workers,
        json_escape(&digest.fp_collision)
    );
    out.push_str("},\n");

    push_kv_str(&mut out, "how", &clean_field(&digest.how_text), true);
    match &replay {
        Some(cmd) => push_kv_str(&mut out, "replay_command", cmd, true),
        None => out.push_str("  \"replay_command\": null,\n"),
    }
    let _ = writeln!(out, "  \"total_steps\": {},", digest.steps.len());

    out.push_str("  \"steps\": [");
    if !digest.steps.is_empty() {
        out.push('\n');
        for (idx, step) in digest.steps.iter().enumerate() {
            let comma = if idx + 1 < digest.steps.len() {
                ","
            } else {
                ""
            };
            out.push_str("    {");
            let _ = write!(
                out,
                "\"step\": {}, \"action\": \"{}\", \"span\": \"{}\", \"before\": ",
                step.number,
                json_escape(&step.action),
                json_escape(&step.span)
            );
            push_pair_map(&mut out, &step.before);
            out.push_str(", \"changes\": ");
            push_pair_map(&mut out, &step.changes);
            let _ = writeln!(out, "}}{comma}");
        }
        out.push_str("  ],\n");
    } else {
        out.push_str("],\n");
    }

    push_str_array(&mut out, "spec_data", &digest.spec_data, false);
    out.push_str("}\n");
    out
}

fn push_kv_str(out: &mut String, key: &str, val: &str, trailing_comma: bool) {
    let comma = if trailing_comma { "," } else { "" };
    let _ = writeln!(out, "  \"{key}\": \"{}\"{comma}", json_escape(val));
}

fn push_str_array(out: &mut String, key: &str, items: &[String], trailing_comma: bool) {
    let comma = if trailing_comma { "," } else { "" };
    out.push_str(&format!("  \"{key}\": ["));
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "\"{}\"", json_escape(item));
    }
    let _ = writeln!(out, "]{comma}");
}

fn push_pair_map(out: &mut String, pairs: &[(String, String)]) {
    out.push('{');
    for (idx, (k, v)) in pairs.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "\"{}\": \"{}\"", json_escape(k), json_escape(v));
    }
    out.push('}');
}

fn split_spec_and_span(where_spec: &str, digest: &Digest) -> (String, String) {
    let parts: Vec<&str> = where_spec.split(':').collect();
    if parts.len() >= 3 {
        let col_part = parts[parts.len() - 1];
        let line_part = parts[parts.len() - 2];
        let base = parts[..parts.len() - 2].join(":");
        if !base.is_empty()
            && !line_part.is_empty()
            && !col_part.is_empty()
            && line_part.chars().all(|c| c.is_ascii_digit())
            && col_part.chars().all(|c| c.is_ascii_digit())
        {
            return (base, where_spec.to_string());
        }
    }
    let fallback_span = digest
        .steps
        .iter()
        .rev()
        .find(|s| s.span != "-" && !s.span.is_empty())
        .map_or_else(|| "-".to_string(), |s| s.span.clone());
    let base = if where_spec.is_empty() || where_spec == "-" || where_spec.ends_with(".tla") {
        if where_spec.is_empty() {
            "-".to_string()
        } else {
            where_spec.to_string()
        }
    } else {
        format!("{where_spec}.tla")
    };
    (base, fallback_span)
}

fn extract_violated_property(why: &str) -> Option<String> {
    if let Some(rest) = why.strip_prefix("Invariant ") {
        if let Some((name, _)) = rest.split_once(" is violated") {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Some(rest) = why.strip_prefix("Action property ") {
        if let Some((name, _)) = rest.split_once(" is violated") {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_replay_command(how: &str) -> Option<String> {
    if let Some((_, cmd)) = how.split_once("replay with: ") {
        let trimmed = cmd.trim().trim_end_matches('.');
        if trimmed.starts_with("tlc-rs ") {
            return Some(trimmed.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::parse::{Digest, StepDelta};
    use std::path::PathBuf;

    #[test]
    fn json_escape_handles_quotes_slashes_controls_and_unicode() {
        let raw = "quote:\" slash:\\ nl:\n tab:\t ctrl:\u{0007} del:\u{007f} utf8:çã";
        let esc = json_escape(raw);
        assert_eq!(
            esc,
            "quote:\\\" slash:\\\\ nl:\\n tab:\\t ctrl:\\u0007 del:\\u007f utf8:çã"
        );
    }

    #[test]
    fn render_trace_json_preserves_cross_channel_parity() {
        let digest = Digest {
            spec_dir: PathBuf::from("."),
            what_code: "INVARIANT_VIOLATED",
            exit: 12,
            proof: false,
            what_text: "Model checking found a safety violation.",
            why_text: "Invariant LegacyTaxesAndStExcludedFromVbc is violated.".to_string(),
            where_spec: "SapPricingBr2027.tla:108:5".to_string(),
            where_cfg: "SapPricingBr2027_Buggy.cfg".to_string(),
            stage: "done",
            run_id: "20261206T120000Z-42".to_string(),
            elapsed_ms: 9,
            depth: 2,
            who_action: "RunSapPricingProcedure".to_string(),
            changed_vars: vec!["vbc".to_string()],
            dead_actions: vec!["DeadAct".to_string()],
            workers: 1,
            generated: 33,
            distinct: 33,
            queue: 31,
            ram_mib: 1,
            fp_collision: "-".to_string(),
            how_text: "Inspect SapPricingBr2027.tla:108:5 and replay with: tlc-rs -workers 1 -fp 0 -seed 1 -config SapPricingBr2027_Buggy.cfg SapPricingBr2027".to_string(),
            lasso_step: None,
            steps: vec![
                StepDelta {
                    number: 1,
                    action: "<Init>".to_string(),
                    span: "-".to_string(),
                    before: Vec::new(),
                    changes: vec![("vbc".to_string(), "0".to_string())],
                },
                StepDelta {
                    number: 2,
                    action: "RunSapPricingProcedure".to_string(),
                    span: "SapPricingBr2027.tla:108:5".to_string(),
                    before: vec![("vbc".to_string(), "0".to_string())],
                    changes: vec![("vbc".to_string(), "107200".to_string())],
                },
            ],
            spec_data: vec!["debug \"injected\"".to_string()],
            engine: None,
        };
        let js = render_trace_json(&digest);
        assert!(js.contains("\"schema\": \"tlcrs.trace.v1\""));
        assert!(js.contains("\"verdict\": \"INVARIANT_VIOLATED\""));
        assert!(js.contains("\"exit\": 12"));
        assert!(js.contains("\"proof\": false"));
        assert!(js.contains("\"violated_property\": \"LegacyTaxesAndStExcludedFromVbc\""));
        assert!(js.contains("\"total_steps\": 2"));
        assert!(js.contains("\"dead_actions\": [\"DeadAct\"]"));
        assert!(js.contains("\"spec_data\": [\"debug \\\"injected\\\"\"]"));
    }
}
