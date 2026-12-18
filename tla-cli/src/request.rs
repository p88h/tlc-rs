use std::path::{Path, PathBuf};

use tla_check::{ProcessOptions, ProcessRequest};

use crate::options::RunOptions;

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
        },
    }
}

pub(crate) fn standard_modules_location() -> String {
    let executable = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_or_else(|_| "tlc-rs".to_string(), |path| path.display().to_string());
    format!("jar:file:{executable}!/tla2sany/StandardModules")
}
