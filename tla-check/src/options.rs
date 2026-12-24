use std::path::PathBuf;

pub struct CheckRequest {
    pub tla: PathBuf,
    pub cfg: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LnCheck {
    Default,
    Final,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpOptions {
    pub file: String,
    pub dot: bool,
    pub colorize: bool,
    pub action_labels: bool,
    pub snapshot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    ModelCheck,
    Simulate {
        trace_num: Option<i64>,
        trace_file: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtOptions {
    pub ext: bool,
    pub check_machine_closure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOptions {
    pub mode: Mode,
    pub depth: Option<i32>,
    pub dfid: Option<i32>,
    pub fp_index: usize,
    pub seed: i64,
    pub check_deadlock: bool,
    pub workers: usize,
    pub pool: usize,
    pub pool_explicit: bool,
    pub thread_cap: Option<usize>,
    pub max_set_size: Option<usize>,
    pub warnings: bool,
    pub lncheck: LnCheck,
    pub terse: bool,
    pub continuation: bool,
    pub use_view: bool,
    pub difftrace: bool,
    pub coverage: Option<i32>,
    pub dump: Option<DumpOptions>,
    pub mermaid_dump: Option<crate::mermaid_dump::MermaidCollector>,
    pub tool: bool,
    pub debug: bool,
    pub generate_spec_te: bool,
    pub aril: Option<i64>,
    pub checkpoint: Option<crate::checkpoint::Settings>,
    pub recover: Option<String>,
    pub metadir: Option<PathBuf>,
    pub metal_trace: Option<PathBuf>,
    pub engine: crate::engine::EngineChoice,
    pub ext: ExtOptions,
}

impl Default for ProcessOptions {
    fn default() -> Self {
        ProcessOptions {
            mode: Mode::ModelCheck,
            depth: None,
            dfid: None,
            fp_index: 0,
            seed: 1,
            check_deadlock: true,
            workers: 1,
            pool: 1,
            pool_explicit: false,
            thread_cap: None,
            max_set_size: None,
            warnings: true,
            lncheck: LnCheck::Final,
            terse: false,
            continuation: false,
            use_view: false,
            difftrace: false,
            coverage: None,
            dump: None,
            mermaid_dump: None,
            tool: false,
            debug: false,
            generate_spec_te: false,
            aril: None,
            checkpoint: None,
            recover: None,
            metadir: None,
            metal_trace: None,
            engine: crate::engine::EngineChoice::default(),
            ext: ExtOptions::default(),
        }
    }
}
