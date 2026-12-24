use std::path::{Path, PathBuf};

use std::sync::OnceLock;

use tla_check::{EngineChoice, EngineFactory, EngineKind, ProcessOptions, ProcessRequest};

use crate::options::RunOptions;

pub const ENV_ENGINE: &str = "TLCRS_ENGINE";
pub const ENV_METAL_TRACE: &str = "TLCRS_METAL_TRACE";

static FACTORY: OnceLock<EngineFactory> = OnceLock::new();
static METAL_FACTORY: OnceLock<EngineFactory> = OnceLock::new();

pub fn install_engine(factory: EngineFactory) {
    let _ = FACTORY.set(factory);
}

pub fn install_metal_engine(factory: EngineFactory) {
    let _ = METAL_FACTORY.set(factory);
}

pub(crate) fn engine_choice(value: Option<&str>) -> Result<EngineChoice, String> {
    let default = if FACTORY.get().is_some() {
        EngineKind::Auto
    } else {
        EngineKind::Interp
    };
    let kind = match value.filter(|text| !text.is_empty()) {
        None => default,
        Some(text) => EngineKind::parse(text).ok_or_else(|| {
            format!("{ENV_ENGINE} requires 'interp', 'auto', 'flat' or 'metal', not '{text}'.")
        })?,
    };
    let factory = if kind == EngineKind::Metal {
        METAL_FACTORY.get().copied()
    } else {
        FACTORY.get().copied()
    };
    Ok(EngineChoice { kind, factory })
}

pub(crate) fn engine_line(report: &tla_check::EngineReport) -> String {
    let mut line = format!(
        "tlc-rs engine: {} (requested {:?}) flat-states={} interpreted-states={} outside-layout={} trapped={}",
        report.engine,
        report.requested,
        report.flat_states,
        report.interpreted_states,
        report.outside_layout,
        report.trapped
    );
    if !report.refusals.is_empty() {
        let joined = report.refusals.join("; ").replace(['\r', '\n'], " ");
        line.push_str(&format!(" refused: {joined}"));
    }
    line
}

pub(crate) fn spec_folder(main_file: &str) -> PathBuf {
    match Path::new(main_file).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

pub(crate) fn request_of(
    options: &RunOptions,
    fp_index: usize,
    seed: i64,
    metadir: Option<PathBuf>,
    mermaid_dump: Option<tla_check::MermaidCollector>,
) -> ProcessRequest {
    let main = Path::new(&options.main_file);
    let (base, module) = match (main.is_absolute(), main.parent(), main.file_name()) {
        (true, Some(parent), Some(name)) => (
            Some(parent.to_path_buf()),
            name.to_string_lossy().into_owned(),
        ),
        _ => (None, options.main_file.clone()),
    };
    let tla = match &base {
        Some(base) => base.join(format!("{module}.tla")),
        None => PathBuf::from(format!("{module}.tla")),
    };
    let config = options
        .config_file
        .clone()
        .unwrap_or_else(|| module.clone());
    let cfg_display = format!("{config}.cfg");
    let cfg = match &base {
        Some(base) if !Path::new(&config).is_absolute() => base.join(&cfg_display),
        _ => PathBuf::from(&cfg_display),
    };
    ProcessRequest {
        tla,
        cfg,
        cfg_display,
        standard_modules: Some(standard_modules_location()),
        options: ProcessOptions {
            mode: if options.simulate {
                tla_check::Mode::Simulate {
                    trace_num: options.trace_num,
                    trace_file: options.trace_file.clone(),
                }
            } else {
                tla_check::Mode::ModelCheck
            },
            depth: options.depth,
            dfid: options.dfid,
            checkpoint: options
                .checkpoint
                .map(|minutes| tla_check::checkpoint::Settings {
                    dir: metadir.clone().unwrap_or_default(),
                    minutes: i64::from(minutes),
                }),
            recover: options
                .recover
                .as_deref()
                .map(tla_check::checkpoint::from_chkpt),
            metadir,
            metal_trace: std::env::var_os(ENV_METAL_TRACE)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from),
            fp_index,
            seed,
            check_deadlock: options.check_deadlock,
            workers: options.workers,
            pool: options.pool,
            pool_explicit: options.pool_explicit,
            thread_cap: Some(crate::perfcores::thread_cap()),
            max_set_size: options.max_set_size,
            warnings: options.warnings,
            lncheck: options.lncheck,
            terse: options.terse,
            continuation: options.continuation,
            use_view: options.use_view,
            difftrace: options.difftrace,
            tool: options.tool,
            debug: options.debug,
            generate_spec_te: options.generate_spec_te,
            aril: options.aril,
            coverage: options.coverage,
            dump: options.dump.clone(),
            mermaid_dump,
            engine: EngineChoice::default(),
            ext: options.ext.resolve(),
        },
    }
}

pub(crate) fn standard_modules_location() -> String {
    let executable = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_or_else(|_| "tlc-rs".to_string(), |path| path.display().to_string());
    format!("jar:file:{executable}!/tla2sany/StandardModules")
}
