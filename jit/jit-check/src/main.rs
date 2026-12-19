use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};
use tla_flat::{Compiled, Engine};
use tla_jit::Jit;

fn jit_engine(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
    Jit::new(compiled).map(|jit| Box::new(jit) as Box<dyn Engine>)
}

fn flags() -> Result<HashMap<String, String>, String> {
    let mut found = HashMap::new();
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let Some(name) = name.strip_prefix("--") else {
            return Err(format!("unexpected argument {name}"));
        };
        let value = args
            .next()
            .ok_or_else(|| format!("--{name} needs a value"))?;
        found.insert(name.to_string(), value);
    }
    Ok(found)
}

fn number(flags: &HashMap<String, String>, name: &str, default: usize) -> Result<usize, String> {
    flags.get(name).map_or(Ok(default), |text| {
        text.parse()
            .map_err(|_| format!("--{name} needs a number, got {text}"))
    })
}

fn request(flags: &HashMap<String, String>) -> Result<LayoutProbeRequest, String> {
    let path = |name: &str| {
        flags
            .get(name)
            .map(PathBuf::from)
            .ok_or_else(|| format!("--{name} is required"))
    };
    Ok(LayoutProbeRequest {
        tla: path("tla")?,
        cfg: path("cfg")?,
        max_states: number(flags, "max-states", 2000)?,
        learn: number(flags, "learn", 0)?,
        flat: true,
        engine: Some(jit_engine),
        bench: number(flags, "bench", 0)?,
    })
}

fn report(probe: LayoutProbe) -> (String, bool) {
    match probe {
        LayoutProbe::Refused(refusals) => {
            let reasons: Vec<String> = refusals
                .iter()
                .map(|r| format!("{}: {}", r.variable, r.reason))
                .collect();
            (format!("refused\t{}", reasons.join(" | ")), true)
        }
        LayoutProbe::Skipped(reason) => (format!("skipped\t{reason}"), true),
        LayoutProbe::Checked {
            states,
            slots,
            mismatches,
            learned,
            flat,
            ..
        } => {
            let Some(flat) = flat else {
                return (format!("checked\t{states}\t{slots}\tno flat report"), false);
            };
            let layout_clean = mismatches
                .iter()
                .all(|text| learned && text.starts_with("outside:"));
            let clean = layout_clean && flat.diffs.is_empty();
            let line = format!(
                "{}\t{states}\t{slots}\tcompiled={}\tcompared={}\tsuccessors={}\tholds={}\trefusals={}\tdiffs={}\tskipped={}",
                if clean { "equal" } else { "DIFF" },
                u8::from(flat.compiled),
                flat.compared,
                flat.successors,
                flat.holds,
                flat.refusals.join(" | "),
                flat.diffs.join(" | "),
                flat.skipped,
            );
            let line = match &flat.bench {
                Some(bench) => format!("{line}\tbench\t{}", bench.summary()),
                None => line,
            };
            (line, clean)
        }
    }
}

fn main() -> ExitCode {
    let request = match flags().and_then(|flags| request(&flags)) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("jit-check: {message}");
            return ExitCode::from(2);
        }
    };
    let (line, clean) = report(layout_probe(request));
    println!("{}", line.replace('\n', " "));
    if clean {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
