use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use super::layout_check::{probe_line, Verdict};
use super::options::Options;
use super::DEFAULT_CORPUS;
use crate::domain::errors::{Result, XtaskError};

pub(super) const FLAT_CHECK_FLAGS: &[&str] = &[
    "corpus",
    "list",
    "filter",
    "limit",
    "max-states",
    "learn",
    "timeout-secs",
];

const DEFAULT_LIST: &str = "golden/check-corpus.tsv";

struct Outcome {
    class: &'static str,
    detail: String,
    compared: usize,
    successors: usize,
}

fn classify(line: &str) -> Outcome {
    let fields: Vec<&str> = line.split('\t').collect();
    let number = |at: usize| {
        fields
            .get(at)
            .and_then(|t| t.parse::<usize>().ok())
            .unwrap_or(0)
    };
    let text = |at: usize| fields.get(at).copied().unwrap_or("").to_string();
    let outcome = |class, detail: String, compared, successors| Outcome {
        class,
        detail,
        compared,
        successors,
    };
    match fields.first().copied() {
        Some("refused") => outcome("nolayout", text(1), 0, 0),
        Some("skipped") => outcome("skipped", text(1), 0, 0),
        Some("checked") if fields.get(6) == Some(&"flat") => {
            let (compiled, compared, successors) = (number(7) == 1, number(8), number(9));
            let (refusals, diffs) = (text(11), text(12));
            if !compiled {
                outcome("refused", refusals, 0, 0)
            } else if !diffs.is_empty() {
                outcome("DIFF", diffs, compared, successors)
            } else if compared == 0 {
                outcome("idle", String::new(), 0, 0)
            } else {
                outcome("equal", String::new(), compared, successors)
            }
        }
        Some("checked") => outcome("skipped", "no flat report".to_string(), 0, 0),
        _ => outcome("skipped", format!("no verdict: {line}"), 0, 0),
    }
}

pub(super) fn flat_check(options: &Options) -> Result<()> {
    let corpus = options.path_or("corpus", DEFAULT_CORPUS);
    let list = options.path_or("list", DEFAULT_LIST);
    let filter = options.get("filter").map(str::to_string);
    let limit = options.number::<usize>("limit")?;
    let max_states = options.number::<usize>("max-states")?.unwrap_or(2000);
    let learn = options.number::<usize>("learn")?.unwrap_or(0);
    let timeout = Duration::from_secs(options.number::<u64>("timeout-secs")?.unwrap_or(60));
    let text = std::fs::read_to_string(&list)
        .map_err(|e| XtaskError::io(format!("lendo {}", list.display()), e))?;
    let exe = std::env::current_exe()
        .map_err(|e| XtaskError::io("localizando o xtask".to_string(), e))?;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();
    let (mut compared, mut successors, mut ran) = (0usize, 0usize, 0usize);
    for line in text.lines().skip(1) {
        let mut columns = line.split('\t');
        let Some(id) = columns.next().filter(|id| !id.is_empty()) else {
            continue;
        };
        if filter.as_ref().is_some_and(|f| !id.contains(f.as_str())) {
            continue;
        }
        let (tla, cfg): (PathBuf, PathBuf) = match (columns.next(), columns.next()) {
            (Some(tla), Some(cfg)) if tla.ends_with(".tla") && cfg.ends_with(".cfg") => {
                (corpus.join(tla), corpus.join(cfg))
            }
            _ => (
                corpus.join(format!("{id}.tla")),
                corpus.join(format!("{id}.cfg")),
            ),
        };
        if !tla.exists() || !cfg.exists() {
            continue;
        }
        if limit.is_some_and(|max| ran >= max) {
            break;
        }
        ran += 1;
        let outcome = match probe_line(&exe, &tla, &cfg, (max_states, learn), true, timeout) {
            Ok(line) => classify(&line),
            Err(Verdict::TimedOut) => Outcome {
                class: "timeout",
                detail: String::new(),
                compared: 0,
                successors: 0,
            },
            Err(_) => Outcome {
                class: "skipped",
                detail: "probe failed".to_string(),
                compared: 0,
                successors: 0,
            },
        };
        *counts.entry(outcome.class).or_default() += 1;
        compared += outcome.compared;
        successors += outcome.successors;
        println!(
            "{:<8} {id}: states={} successors={} {}",
            outcome.class, outcome.compared, outcome.successors, outcome.detail
        );
        if outcome.class == "refused" {
            for reason in outcome.detail.split(" | ") {
                let key = reason.split_once(": ").map_or(reason, |(_, why)| why);
                *reasons.entry(key.to_string()).or_default() += 1;
            }
        }
        if outcome.class == "DIFF" {
            failures.push(format!("{id}: {}", outcome.detail));
        }
    }
    println!("--");
    println!("states compared: {compared}, successors compared: {successors}");
    for (class, count) in &counts {
        println!("{class}: {count}");
    }
    let mut top: Vec<(&String, &usize)> = reasons.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1));
    for (reason, count) in top.into_iter().take(25) {
        println!("refusal x{count}: {reason}");
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::Process(format!(
            "flat divergences:\n{}",
            failures.join("\n")
        )))
    }
}
