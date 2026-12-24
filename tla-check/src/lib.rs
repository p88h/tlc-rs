//! A busca em largura do TLC com um worker: fila de estados, conjunto de impressões digitais, registro do predecessor de cada estado (o traço), a busca com as paradas por erro e o ponto de entrada que verifica uma especificação e o `.cfg` dela.
//!
//! Derivado de `tlc2/tool/ModelChecker.java`, `Worker.java`, `TLCTrace.java`, `ConcurrentTLCTrace.java`, `tlc2/tool/queue/StateQueue.java`, `tlc2/tool/fp/FPSet.java` e `tlc2/TLC.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja NOTICE.

mod checker;
pub mod checkpoint;
mod engine;
pub mod exit_status;
pub mod liveness;
pub mod mermaid_dump;
mod options;
pub mod probability;
mod replay;
mod report;
mod run;
pub mod simulator;
pub mod store;
pub mod threads;
mod writer;

pub use checker::{CheckOutcome, Checker};
pub use engine::{last_report, EngineChoice, EngineFactory, EngineKind, EngineReport};
pub use mermaid_dump::{MermaidCollector, MermaidGraph};
pub use run::{
    check_spec, probe_recover, process, CheckRequest, CheckRun, Defect, DumpOptions, ExtOptions,
    LnCheck, Mode, Outcome, ProcessOptions, ProcessRequest, RecoverProbe,
};
