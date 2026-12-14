use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};

use super::options::Options;
use super::DEFAULT_CORPUS;
use crate::domain::errors::{Result, XtaskError};

pub(super) const LAYOUT_CHECK_FLAGS: &[&str] = &[
    "corpus",
    "list",
    "filter",
    "limit",
    "max-states",
    "learn",
    "timeout-secs",
];
pub(super) const LAYOUT_PROBE_FLAGS: &[&str] =
    &["tla", "cfg", "max-states", "learn", "flat", "bench"];

const DEFAULT_LIST: &str = "golden/check-corpus.tsv";

pub(super) fn layout_probe_command(options: &Options) -> Result<()> {
    let request = LayoutProbeRequest {
        tla: PathBuf::from(options.required("tla")?),
        cfg: PathBuf::from(options.required("cfg")?),
        max_states: options.number::<usize>("max-states")?.unwrap_or(2000),
        learn: options.number::<usize>("learn")?.unwrap_or(0),
        flat: options.get("flat") == Some("1"),
        engine: None,
        bench: options.number::<usize>("bench")?.unwrap_or(0),
    };
    let line = match layout_probe(request) {
        LayoutProbe::Refused(refusals) => {
            let reasons: Vec<String> = refusals
                .iter()
                .map(|r| format!("{}: {}", r.variable, r.reason))
                .collect();
            format!("refused\t{}", reasons.join(" | "))
        }
        LayoutProbe::Checked {
            states,
            slots,
            outside,
            mismatches,
            learned,
            flat,
        } => {
            let flat = flat.map_or_else(String::new, |report| {
                format!(
                    "\tflat\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    u8::from(report.compiled),
                    report.compared,
                    report.successors,
                    report.holds,
                    report.refusals.join(" | "),
                    report.diffs.join(" | "),
                    report.skipped
                ) + &report
                    .bench
                    .as_ref()
                    .map_or_else(String::new, |bench| format!("\tbench\t{}", bench.summary()))
            });
            format!(
                "checked\t{states}\t{slots}\t{outside}\t{}\t{}{flat}",
                u8::from(learned),
                mismatches.join(" | ")
            )
        }
        LayoutProbe::Skipped(reason) => format!("skipped\t{reason}"),
    };
    println!("{}", line.replace('\n', " "));
    Ok(())
}

pub(super) enum Verdict {
    Refused(String),
    Checked {
        states: usize,
        slots: usize,
        outside: usize,
        learned: bool,
        mismatches: String,
    },
    Skipped(String),
    TimedOut,
}

pub(super) fn layout_check(options: &Options) -> Result<()> {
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
    let mut entries: Vec<(&str, PathBuf, PathBuf)> = Vec::new();
    for line in text.lines().skip(1) {
        let mut columns = line.split('\t');
        let Some(id) = columns.next().filter(|id| !id.is_empty()) else {
            continue;
        };
        let (tla, cfg) = match (columns.next(), columns.next()) {
            (Some(tla), Some(cfg)) if tla.ends_with(".tla") && cfg.ends_with(".cfg") => {
                (corpus.join(tla), corpus.join(cfg))
            }
            _ => (
                corpus.join(format!("{id}.tla")),
                corpus.join(format!("{id}.cfg")),
            ),
        };
        entries.push((id, tla, cfg));
    }
    if let Some(filter) = &filter {
        entries.retain(|(id, _, _)| id.contains(filter.as_str()));
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();
    let mut total_states = 0usize;
    let mut ran = 0usize;
    for (id, tla, cfg) in entries {
        if !tla.exists() || !cfg.exists() {
            continue;
        }
        if limit.is_some_and(|max| ran >= max) {
            break;
        }
        ran += 1;
        let verdict = run_probe(&exe, &tla, &cfg, (max_states, learn), timeout);
        match verdict {
            Verdict::Refused(reason) => {
                *counts.entry("refused").or_default() += 1;
                for part in reason.split(" | ") {
                    let cause = part.split_once(": ").map_or(part, |(_, rest)| rest);
                    *reasons.entry(cause.to_string()).or_default() += 1;
                }
                println!("refused  {id}: {reason}");
            }
            Verdict::Checked {
                states,
                slots,
                outside,
                learned,
                mismatches,
            } => {
                total_states += states;
                let other = mismatches
                    .split(" | ")
                    .any(|m| !m.is_empty() && !m.starts_with("outside:"));
                let class = if mismatches.is_empty() && outside == 0 {
                    if learned {
                        "learned"
                    } else {
                        "equal"
                    }
                } else if learned && !other {
                    "guard"
                } else {
                    "DIFF"
                };
                *counts.entry(class).or_default() += 1;
                println!(
                    "{class:<8} {id}: states={states} slots={slots} outside={outside} {}",
                    if class == "guard" {
                        mismatches.as_str()
                    } else {
                        ""
                    }
                );
                if class == "DIFF" {
                    failures.push(format!("{id}: {mismatches}"));
                }
            }
            Verdict::Skipped(reason) => {
                *counts.entry("skipped").or_default() += 1;
                println!("skipped  {id}: {reason}");
            }
            Verdict::TimedOut => {
                *counts.entry("timeout").or_default() += 1;
                println!("timeout  {id}");
            }
        }
    }
    println!("--");
    println!("states round-tripped: {total_states}");
    for (class, count) in &counts {
        println!("{class}: {count}");
    }
    let mut top: Vec<(&String, &usize)> = reasons.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1));
    for (reason, count) in top.into_iter().take(12) {
        println!("refusal x{count}: {reason}");
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::Process(format!(
            "layout divergences:\n{}",
            failures.join("\n")
        )))
    }
}

fn run_probe(
    exe: &Path,
    tla: &Path,
    cfg: &Path,
    limits: (usize, usize),
    timeout: Duration,
) -> Verdict {
    match probe_line(exe, tla, cfg, limits, false, timeout) {
        Ok(line) => parse(&line),
        Err(verdict) => verdict,
    }
}

pub(super) fn probe_line(
    exe: &Path,
    tla: &Path,
    cfg: &Path,
    limits: (usize, usize),
    flat: bool,
    timeout: Duration,
) -> std::result::Result<String, Verdict> {
    let child = Command::new(exe)
        .arg("layout-probe")
        .arg("--tla")
        .arg(tla)
        .arg("--cfg")
        .arg(cfg)
        .arg("--max-states")
        .arg(limits.0.to_string())
        .arg("--learn")
        .arg(limits.1.to_string())
        .arg("--flat")
        .arg(if flat { "1" } else { "0" })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Err(Verdict::Skipped("cannot start the probe".to_string()));
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Verdict::TimedOut);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return Err(Verdict::Skipped("probe wait failed".to_string())),
        }
    }
    let mut output = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = std::io::Read::read_to_string(&mut pipe, &mut output);
    }
    Ok(output.lines().last().unwrap_or("").to_string())
}

fn parse(line: &str) -> Verdict {
    let mut parts = line.splitn(7, '\t');
    match parts.next() {
        Some("refused") => Verdict::Refused(parts.next().unwrap_or("").to_string()),
        Some("checked") => {
            let number = |p: Option<&str>| p.and_then(|t| t.parse::<usize>().ok()).unwrap_or(0);
            let states = number(parts.next());
            let slots = number(parts.next());
            let outside = number(parts.next());
            let learned = number(parts.next()) == 1;
            Verdict::Checked {
                states,
                slots,
                outside,
                learned,
                mismatches: parts.next().unwrap_or("").to_string(),
            }
        }
        Some("skipped") => Verdict::Skipped(parts.next().unwrap_or("").to_string()),
        _ => Verdict::Skipped(format!("no verdict (crash): {line}")),
    }
}
