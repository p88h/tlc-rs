use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_flat::{Compiled, Engine, Reference};
use tla_layout::{LayoutError, StateLayout, SymmetryPlan};
use tla_value::Fp64;

use super::flat_trace::MetalTrace;
use super::Checker;
use crate::engine::{self, EngineChoice, EngineFactory, EngineKind, EngineReport};
use crate::store::{FingerprintSet, PARALLEL_FP_SHARDS, PARALLEL_FP_SHIFT};

const LAYOUT_SAMPLE: usize = 4096;
const AUTO_LAYOUT_BUDGET: std::time::Duration = std::time::Duration::from_millis(250);

static NEXT_FLAT_STATE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) fn next_flat_state_id() -> u64 {
    NEXT_FLAT_STATE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) struct FlatPlan {
    pub layout: StateLayout,
    pub symmetry: Option<Arc<SymmetryPlan>>,
    pub engine: Box<dyn Engine>,
    pub row: Vec<u64>,
    pub row_live: bool,
    pub dummy: Arc<StateMut>,
    pub scratch: Vec<u64>,
    pub out: Vec<u64>,
    pub model: Vec<bool>,
    pub parents: Vec<u32>,
    pub frontier: Vec<u64>,
    pub parent_meta: Vec<(usize, u64, u32)>,
    pub successor_fp: Vec<u64>,
    pub successor_new: Vec<bool>,
    pub visited_synced_to: usize,
    pub visited_unsynced: bool,
    pub parent_counts: Vec<u32>,
    pub parent_offsets: Vec<u32>,
    pub parent_order: Vec<u32>,
    pub fp_prepared: bool,
    pub constraints: usize,
    pub compiled: Compiled,
    pub factory: Option<EngineFactory>,
    pub report: EngineReport,
    pub trace: Option<MetalTrace>,
}

impl FlatPlan {
    pub(crate) fn fingerprint(&self, fp64: &Fp64, row: &[u64]) -> Result<u64, LayoutError> {
        match &self.symmetry {
            Some(symmetry) => symmetry.fingerprint(&self.layout, fp64, row),
            None => self.layout.fingerprint(fp64, row),
        }
    }

    pub(crate) fn sync_visited(
        &mut self,
        fps: &mut FingerprintSet,
        trace: &crate::store::TraceLog,
    ) {
        if !self.visited_unsynced {
            return;
        }
        let shards = trace.collect_fp_shards(PARALLEL_FP_SHARDS, PARALLEL_FP_SHIFT);
        *fps = FingerprintSet::from_unsorted_shards(shards, trace.len());
        self.visited_unsynced = false;
    }
}

impl Checker {
    fn flat_blockers(&self) -> Vec<String> {
        let mut found = self.tool.flat_blockers();
        let mut note = |blocked: bool, what: &str| {
            if blocked {
                found.push(what.to_string());
            }
        };
        note(self.dump.is_some(), "-dump");
        note(self.mermaid_dump.is_some(), "--tlcrs-dump-mermaid");
        note(self.checkpoint.is_some(), "-checkpoint");
        note(self.recover.is_some(), "-recover");
        note(self.dfid.is_some(), "-dfid");
        note(self.continuation, "-continue");
        note(self.use_view, "-view");
        note(self.coverage, "-coverage");
        note(self.tool.ext_mode(), "--tlcrs-ext");
        note(self.check_machine_closure, "--tlcrs-check-machine-closure");
        found
    }

    fn build_flat(&self, choice: EngineChoice) -> Result<FlatPlan, Vec<String>> {
        let blockers = self.flat_blockers();
        if !blockers.is_empty() {
            return Err(blockers);
        }
        let perms = self.tool.flat_symmetry_perms();
        let has_perms = perms.as_deref().is_some_and(|list| !list.is_empty());
        if choice.kind == EngineKind::Metal && has_perms {
            return Err(vec!["symmetry on Metal GPU is not supported yet".into()]);
        }
        if choice.kind == EngineKind::Metal && self.liveness.is_some() {
            return Err(vec![
                "temporal properties on Metal GPU are not supported yet".into(),
            ]);
        }
        let static_refusals = self.tool.flat_static_precheck();
        if !static_refusals.is_empty() {
            return Err(static_refusals);
        }
        let budget = (choice.kind == EngineKind::Auto).then_some(AUTO_LAYOUT_BUDGET);
        let layout = self.tool.flat_layout_bounded(LAYOUT_SAMPLE, budget)?;
        let symmetry = match perms.as_deref() {
            Some(list) if !list.is_empty() => SymmetryPlan::build(&layout, list)
                .map_err(|error| vec![error.to_string()])?
                .map(Arc::new),
            _ => None,
        };
        let compiled = self
            .tool
            .compile_flat(&layout)
            .map_err(|refusals| refusals.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let engine = match choice.factory {
            Some(factory) => factory(compiled.clone()).map_err(|reason| vec![reason])?,
            None => Box::new(Reference::new(compiled.clone())) as Box<dyn Engine>,
        };
        if has_perms && (engine.owns_visited() || engine.prefers_level()) {
            return Err(vec![
                "symmetry on level-batch GPU engines is not supported yet".into(),
            ]);
        }
        if self.liveness.is_some() && (engine.owns_visited() || engine.prefers_level()) {
            return Err(vec![
                "temporal properties on level-batch GPU engines are not supported yet".into(),
            ]);
        }
        let slots = layout.slots();
        let report = EngineReport {
            requested: choice.kind,
            engine: engine.name().to_string(),
            ..EngineReport::default()
        };
        Ok(FlatPlan {
            layout,
            symmetry,
            engine,
            row: vec![0; slots],
            row_live: false,
            dummy: Arc::new(StateMut::from_values(Vec::new())),
            scratch: vec![0; slots],
            out: Vec::new(),
            model: Vec::new(),
            parents: Vec::new(),
            frontier: Vec::new(),
            parent_meta: Vec::new(),
            successor_fp: Vec::new(),
            successor_new: Vec::new(),
            visited_synced_to: 0,
            visited_unsynced: false,
            parent_counts: Vec::new(),
            parent_offsets: Vec::new(),
            parent_order: Vec::new(),
            fp_prepared: false,
            constraints: self.tool.flat_constraint_count(),
            compiled,
            factory: choice.factory,
            report,
            trace: MetalTrace::open(self.metal_trace_path.as_deref()),
        })
    }

    pub(crate) fn arm_flat(&mut self) -> Result<(), String> {
        let choice = self.flat_choice;
        engine::clear_report();
        self.flat_request = choice.kind;
        if choice.kind == EngineKind::Interp {
            return Ok(());
        }
        if choice.kind == EngineKind::Metal && choice.factory.is_none() {
            return Err("Error: Metal needs tlc-rs-jit on macOS aarch64.".into());
        }
        match self.build_flat(choice) {
            Ok(plan) => {
                self.flat = Some(plan);
                Ok(())
            }
            Err(_) if tla_msg::limits::stopped() => Ok(()),
            Err(reasons) if matches!(choice.kind, EngineKind::Flat | EngineKind::Metal) => {
                Err(format!(
                    "Error: the flat engine cannot check this model: {}.",
                    reasons.join("; ")
                ))
            }
            Err(reasons) => {
                self.flat_refusals = reasons;
                Ok(())
            }
        }
    }

    pub(crate) fn adopt_flat_rows(&mut self) {
        if self.parallelizable() {
            return;
        }
        if let Some(plan) = self.flat.as_ref() {
            self.queue.adopt_rows(plan.layout.slots());
        }
    }

    pub(crate) fn materialize(&mut self, current: &mut super::Entry) {
        let Some(plan) = self.flat.as_mut() else {
            return;
        };
        if !plan.row_live {
            return;
        }
        let values = plan
            .layout
            .decode(&plan.row)
            .unwrap_or_else(|error| panic!("the flat queue holds a bad row: {error}"));
        current.state = Arc::new(StateMut::from_values(values));
        plan.row_live = false;
    }

    pub(crate) fn sync_flat_visited(&mut self) {
        let Some(plan) = self.flat.as_mut() else {
            return;
        };
        plan.sync_visited(&mut self.fps, &self.trace);
    }

    pub(crate) fn finish_flat(&mut self) {
        if self.flat_request == EngineKind::Interp {
            return;
        }
        let report = match self.flat.take() {
            Some(plan) => plan.report,
            None => EngineReport {
                requested: self.flat_request,
                engine: "interp".to_string(),
                refusals: std::mem::take(&mut self.flat_refusals),
                ..EngineReport::default()
            },
        };
        engine::store_report(report);
    }
}
