use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_flat::{Compiled, Engine, Reference};
use tla_layout::StateLayout;

use super::Checker;
use crate::engine::{self, EngineChoice, EngineFactory, EngineKind, EngineReport};

const LAYOUT_SAMPLE: usize = 4096;

pub(crate) struct FlatPlan {
    pub layout: StateLayout,
    pub engine: Box<dyn Engine>,
    pub row: Vec<u64>,
    pub row_live: bool,
    pub dummy: Arc<StateMut>,
    pub scratch: Vec<u64>,
    pub out: Vec<u64>,
    pub model: Vec<bool>,
    pub constraints: usize,
    pub compiled: Compiled,
    pub factory: Option<EngineFactory>,
    pub report: EngineReport,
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
        note(self.liveness.is_some(), "temporal properties");
        found
    }

    fn build_flat(&self, choice: EngineChoice) -> Result<FlatPlan, Vec<String>> {
        let blockers = self.flat_blockers();
        if !blockers.is_empty() {
            return Err(blockers);
        }
        let layout = self.tool.flat_layout(LAYOUT_SAMPLE)?;
        let compiled = self
            .tool
            .compile_flat(&layout)
            .map_err(|refusals| refusals.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let engine = match choice.factory {
            Some(factory) => factory(compiled.clone()).map_err(|reason| vec![reason])?,
            None => Box::new(Reference::new(compiled.clone())) as Box<dyn Engine>,
        };
        let slots = layout.slots();
        let report = EngineReport {
            requested: choice.kind,
            engine: engine.name().to_string(),
            ..EngineReport::default()
        };
        Ok(FlatPlan {
            layout,
            engine,
            row: vec![0; slots],
            row_live: false,
            dummy: Arc::new(StateMut::from_values(Vec::new())),
            scratch: vec![0; slots],
            out: Vec::new(),
            model: Vec::new(),
            constraints: self.tool.flat_constraint_count(),
            compiled,
            factory: choice.factory,
            report,
        })
    }

    pub(crate) fn arm_flat(&mut self) -> Result<(), String> {
        let choice = self.flat_choice;
        engine::clear_report();
        self.flat_request = choice.kind;
        if choice.kind == EngineKind::Interp {
            return Ok(());
        }
        match self.build_flat(choice) {
            Ok(plan) => {
                self.flat = Some(plan);
                Ok(())
            }
            Err(_) if tla_msg::limits::stopped() => Ok(()),
            Err(reasons) if choice.kind == EngineKind::Flat => Err(format!(
                "Error: the flat engine cannot check this model: {}.",
                reasons.join("; ")
            )),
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
