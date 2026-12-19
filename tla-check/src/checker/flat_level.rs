use std::sync::Arc;

use tla_flat::Trap;
use tla_msg::ec;
use tla_value::error::VResult;

use super::flat_plan::FlatPlan;
use super::worker::NextAdapter;
use super::Entry;

impl NextAdapter<'_> {
    pub(super) fn flat_level_batch(&mut self) -> VResult<bool> {
        let Some(mut plan) = self.checker.flat.take() else {
            return Ok(false);
        };
        let result = self.flat_level(&mut plan);
        if matches!(result, Ok(false)) && plan.visited_unsynced {
            plan.sync_visited(&mut self.checker.fps, &self.checker.trace);
        }
        self.checker.flat = Some(plan);
        result
    }

    fn requeue_parents(&mut self, plan: &FlatPlan, start: usize, slots: usize) {
        for index in (start..plan.parent_meta.len()).rev() {
            let (loc, fingerprint, level) = plan.parent_meta[index];
            let row = &plan.frontier[index * slots..(index + 1) * slots];
            self.checker
                .queue
                .push_front_slots(loc, fingerprint, level, row);
        }
    }

    fn prepare_level_hashing(&mut self, plan: &mut FlatPlan, slots: usize) -> VResult<bool> {
        if !plan.engine.owns_visited() {
            return Ok(true);
        }
        if plan.visited_synced_to < self.checker.trace.len() {
            plan.sync_visited(&mut self.checker.fps, &self.checker.trace);
            let seed = self
                .checker
                .trace
                .fingerprints_since(plan.visited_synced_to);
            if !seed.is_empty() {
                if let Err(error) = plan.engine.seed_visited(&seed) {
                    return self.handle_trap(plan, error);
                }
                plan.visited_synced_to = self.checker.trace.len();
            }
        }
        if !plan.fp_prepared {
            let tables: Vec<u64> = self
                .checker
                .tool
                .fp64
                .byte_tables()
                .iter()
                .flatten()
                .copied()
                .collect();
            let irred = self.checker.tool.fp64.irred_poly();
            if let Some((ops, blob, max_bytes)) = plan.layout.gpu_fp_program() {
                if let Err(error) = plan.engine.prepare_fp_program(
                    &ops,
                    &blob,
                    max_bytes,
                    slots as u32,
                    irred,
                    &tables,
                ) {
                    if let Trap::Hang { limit_ms } = error {
                        return self.metal_hang(limit_ms);
                    }
                    plan.report.trapped += 1;
                    return Ok(false);
                }
            }
            if let Err(error) = plan.engine.prepare_hash(irred, &tables) {
                if let Trap::Hang { limit_ms } = error {
                    return self.metal_hang(limit_ms);
                }
                plan.report.trapped += 1;
                return Ok(false);
            }
            plan.fp_prepared = true;
        }
        Ok(true)
    }

    fn flat_level(&mut self, plan: &mut FlatPlan) -> VResult<bool> {
        const BATCH: usize = 1 << 15;
        let slots = plan.layout.slots();
        let mut encode_failed = false;
        let count = {
            let layout = &plan.layout;
            let frontier = &mut plan.frontier;
            let parents = &mut plan.parent_meta;
            self.checker
                .queue
                .take_level_batch(BATCH, frontier, parents, |entry, out| {
                    let mut values = Vec::with_capacity(slots);
                    for value in entry.state.values() {
                        let Some(value) = value else {
                            encode_failed = true;
                            return false;
                        };
                        values.push(value);
                    }
                    let start = out.len();
                    out.resize(start + slots, 0);
                    if layout.encode(&values, &mut out[start..]).is_err() {
                        encode_failed = true;
                        out.truncate(start);
                        return false;
                    }
                    true
                })
        };
        if count == 0 {
            return Ok(false);
        }
        if let Some(trace) = plan.trace.as_mut() {
            trace.emit_init(
                count,
                self.checker.total_generated(),
                self.checker.trace.len(),
            );
        }
        if encode_failed && plan.frontier.is_empty() {
            plan.report.outside_layout += 1;
            return Ok(false);
        }
        plan.out.clear();
        plan.parents.clear();
        plan.parent_counts.clear();
        if !self.prepare_level_hashing(plan, slots)? {
            self.requeue_parents(plan, 0, slots);
            return Ok(false);
        }
        let filtered = if plan.constraints == 0
            && plan.compiled.predicates.len() == self.checker.invariants.len()
        {
            match plan.engine.expand_filter_level(
                &plan.frontier,
                &mut plan.out,
                &mut plan.parents,
                &mut plan.successor_fp,
                &mut plan.parent_counts,
            ) {
                Ok(value) => value,
                Err(Trap::Hang { limit_ms }) => return self.hang_with_trace(plan, 0, limit_ms),
                Err(_) => {
                    plan.report.trapped += 1;
                    self.requeue_parents(plan, 0, slots);
                    return Ok(false);
                }
            }
        } else {
            None
        };
        if let Some(level) = filtered {
            if level.invariants_ok && plan.engine.owns_visited() {
                let deadlock = self.checker.check_deadlock && plan.parent_counts.contains(&0);
                if !deadlock {
                    return self.commit_fast_level(plan, count, slots, level.kept);
                }
            }
            plan.successor_new.clear();
            plan.successor_new.resize(level.kept, true);
            return self.commit_checked_level(plan, count, slots, level.kept, true);
        }
        let generated = self.expand_fallback_level(plan, slots)?;
        let Some(generated) = generated else {
            self.requeue_parents(plan, 0, slots);
            return Ok(false);
        };
        self.commit_checked_level(plan, count, slots, generated, false)
    }

    fn expand_fallback_level(
        &mut self,
        plan: &mut FlatPlan,
        slots: usize,
    ) -> VResult<Option<usize>> {
        let generated =
            match plan
                .engine
                .expand_level(&plan.frontier, &mut plan.out, &mut plan.parents)
            {
                Ok(n) => n,
                Err(Trap::Hang { limit_ms }) => return self.metal_hang(limit_ms).map(|_| None),
                Err(_) => {
                    plan.report.trapped += 1;
                    return Ok(None);
                }
            };
        plan.parent_counts.resize(plan.parent_meta.len(), 0);
        plan.parent_counts.fill(0);
        for &parent in &plan.parents {
            plan.parent_counts[parent as usize] += 1;
        }
        if plan.constraints > 0 && !self.flat_in_model(plan, generated, slots) {
            plan.report.trapped += 1;
            return Ok(None);
        }
        if plan.engine.owns_visited() {
            if !self.compute_fallback_fps(plan, generated, slots)? {
                return Ok(None);
            }
            if !self.filter_fallback_fps(plan, generated)? {
                return Ok(None);
            }
        } else {
            plan.successor_fp.clear();
            plan.successor_new.clear();
        }
        Ok(Some(generated))
    }

    fn filter_fallback_fps(&mut self, plan: &mut FlatPlan, generated: usize) -> VResult<bool> {
        if plan.constraints == 0 {
            if let Err(error) = plan
                .engine
                .filter_new(&plan.successor_fp, &mut plan.successor_new)
            {
                return self.handle_trap(plan, error);
            }
            return Ok(true);
        }
        let mut in_fps = Vec::with_capacity(generated);
        for (index, &inside) in plan.model.iter().enumerate() {
            if inside {
                in_fps.push(plan.successor_fp[index]);
            }
        }
        let mut in_new = Vec::new();
        if let Err(error) = plan.engine.filter_new(&in_fps, &mut in_new) {
            return self.handle_trap(plan, error);
        }
        plan.successor_new.clear();
        plan.successor_new.reserve(generated);
        let mut cursor = 0usize;
        for &inside in &plan.model {
            if inside {
                plan.successor_new.push(in_new[cursor]);
                cursor += 1;
            } else {
                plan.successor_new.push(true);
            }
        }
        Ok(true)
    }

    fn trace_level(&self, plan: &mut FlatPlan, m: (u32, usize, u64, usize, usize)) {
        if let Some(trace) = plan.trace.as_mut() {
            let gen = self.checker.total_generated();
            let dist = self.checker.fps.len();
            trace.emit_level(m.0, m.1, m.2, m.3, gen, m.4, dist, plan.report.trapped);
        }
    }

    fn hang_with_trace(&self, plan: &mut FlatPlan, next: usize, limit_ms: u64) -> VResult<bool> {
        if let Some(trace) = plan.trace.as_mut() {
            let depth = plan
                .parent_meta
                .first()
                .map_or(0, |m| m.2.saturating_sub(1));
            trace.emit_timeout(
                depth,
                plan.parent_meta.len(),
                next,
                self.checker.total_generated(),
                self.checker.trace.len(),
                plan.report.trapped,
            );
        }
        self.metal_hang(limit_ms)
    }

    fn handle_trap(&self, plan: &mut FlatPlan, error: Trap) -> VResult<bool> {
        match error {
            Trap::Hang { limit_ms } => self.hang_with_trace(plan, 0, limit_ms).map(|_| false),
            _ => {
                plan.report.trapped += 1;
                Ok(false)
            }
        }
    }

    fn commit_fast_level(
        &mut self,
        plan: &mut FlatPlan,
        count: usize,
        slots: usize,
        kept: usize,
    ) -> VResult<bool> {
        let parent_n = plan.parent_meta.len();
        assert_eq!(plan.parents.len(), kept);
        assert_eq!(plan.out.len(), kept * slots);
        assert_eq!(plan.successor_fp.len(), kept);
        assert_eq!(plan.parent_counts.len(), parent_n);
        let total_generated: u64 = plan.parent_counts.iter().map(|&c| u64::from(c)).sum();
        let depth = plan.parent_meta[0].2.saturating_sub(1);
        let distinct_before = self.checker.fps.len();
        self.checker.generated += total_generated;
        plan.report.flat_states += count as u64;
        if kept > 0 {
            let next_level = plan.parent_meta[0].2 + 1;
            let synced = plan.visited_synced_to == self.checker.trace.len();
            let base_loc = self.checker.trace.reserve_batch(kept);
            plan.parent_offsets.resize(parent_n, 0);
            plan.parent_offsets.fill(0);
            for (offset, (&parent, &fingerprint)) in plan
                .parents
                .iter()
                .zip(plan.successor_fp.iter())
                .enumerate()
            {
                let p = parent as usize;
                let parent_loc = plan.parent_meta[p].0;
                self.checker.trace.write_reserved(
                    base_loc + offset,
                    parent_loc,
                    fingerprint,
                    next_level,
                );
                plan.parent_offsets[p] += 1;
            }
            if synced {
                plan.visited_synced_to = self.checker.trace.len();
            }
            self.checker.trace.note_max_level(next_level);
            self.checker.run_max_level = self.checker.run_max_level.max(next_level);
            self.checker.fps.record_external(kept);
            plan.visited_unsynced = true;
            self.checker.queue.enqueue_slots_batch(
                base_loc,
                next_level,
                &plan.successor_fp,
                &plan.out,
            );
            for &unseen in &plan.parent_offsets[..parent_n] {
                self.checker.outdegree.add_sample(unseen as usize);
            }
        } else {
            for _ in 0..parent_n {
                self.checker.outdegree.add_sample(0);
            }
        }
        self.trace_level(plan, (depth, count, total_generated, kept, distinct_before));
        self.checker.publish();
        Ok(true)
    }

    fn commit_checked_level(
        &mut self,
        plan: &mut FlatPlan,
        count: usize,
        slots: usize,
        generated: usize,
        filtered: bool,
    ) -> VResult<bool> {
        plan.sync_visited(&mut self.checker.fps, &self.checker.trace);
        assert_eq!(plan.parents.len(), generated);
        assert_eq!(plan.out.len(), generated * slots);
        assert_eq!(plan.parent_counts.len(), plan.parent_meta.len());
        if filtered && plan.constraints > 0 && !self.flat_in_model(plan, generated, slots) {
            plan.report.trapped += 1;
            self.requeue_parents(plan, 0, slots);
            return Ok(false);
        }
        plan.report.flat_states += count as u64;
        let depth = plan.parent_meta[0].2.saturating_sub(1);
        let distinct_before = self.checker.fps.len();
        let total_generated: u64 = plan.parent_counts.iter().map(|&c| u64::from(c)).sum();
        let parent_n = plan.parent_meta.len();
        plan.parent_offsets.resize(parent_n + 1, 0);
        plan.parent_offsets.fill(0);
        for &parent in &plan.parents {
            plan.parent_offsets[parent as usize + 1] += 1;
        }
        for i in 0..parent_n {
            plan.parent_offsets[i + 1] += plan.parent_offsets[i];
        }
        plan.parent_order.resize(generated, 0);
        let mut cursors = plan.parent_offsets[..parent_n].to_vec();
        for (index, &parent) in plan.parents.iter().enumerate() {
            let p = parent as usize;
            let at = cursors[p] as usize;
            plan.parent_order[at] = index as u32;
            cursors[p] += 1;
        }
        for parent in 0..parent_n {
            if parent & 63 == 0 && tla_msg::limits::stopped() {
                self.requeue_parents(plan, parent, slots);
                return Err(tla_value::ValueError::limit());
            }
            let (loc, fingerprint, level) = plan.parent_meta[parent];
            let parent_total = plan.parent_counts[parent];
            let start = plan.parent_offsets[parent] as usize;
            let end = plan.parent_offsets[parent + 1] as usize;
            if start == end {
                self.checker.generated += u64::from(parent_total);
                self.checker.outdegree.add_sample(0);
                if parent_total == 0 && self.checker.check_deadlock {
                    plan.row.clear();
                    plan.row
                        .extend_from_slice(&plan.frontier[parent * slots..(parent + 1) * slots]);
                    plan.row_live = true;
                    self.current = Entry {
                        state: Arc::clone(&plan.dummy),
                        loc,
                        fingerprint,
                        level,
                    };
                    let entry = self.real_entry(plan);
                    if let Err(error) =
                        self.checker
                            .do_next_set_err(&entry, None, ec::TLC_DEADLOCK_REACHED, None)
                    {
                        panic!("the deadlock trace could not be rebuilt: {}", error.message);
                    }
                    self.requeue_parents(plan, parent + 1, slots);
                    return Ok(true);
                }
                continue;
            }
            plan.row.clear();
            plan.row
                .extend_from_slice(&plan.frontier[parent * slots..(parent + 1) * slots]);
            plan.row_live = true;
            self.current = Entry {
                state: Arc::clone(&plan.dummy),
                loc,
                fingerprint,
                level,
            };
            self.checker.unseen_successors = 0;
            for pos in start..end {
                let index = plan.parent_order[pos] as usize;
                self.checker.generated += 1;
                if let Err(error) = self.guard(|this| this.flat_successor(plan, index, slots)) {
                    self.requeue_parents(plan, parent + 1, slots);
                    return Err(error);
                }
            }
            let skipped = (parent_total as usize).saturating_sub(end - start);
            self.checker.generated += skipped as u64;
            self.checker
                .outdegree
                .add_sample(self.checker.unseen_successors);
            self.checker.unseen_successors = 0;
        }
        if plan.engine.owns_visited() {
            let kept = self.checker.fps.len().saturating_sub(distinct_before);
            self.trace_level(plan, (depth, count, total_generated, kept, distinct_before));
        }
        Ok(true)
    }

    fn compute_fallback_fps(
        &mut self,
        plan: &mut FlatPlan,
        generated: usize,
        slots: usize,
    ) -> VResult<bool> {
        plan.successor_fp.clear();
        let mut hashed = match plan
            .engine
            .fingerprint_level(&plan.out[..generated * slots], &mut plan.successor_fp)
        {
            Ok(true) => plan.successor_fp.len() == generated,
            Ok(false) => false,
            Err(Trap::Hang { limit_ms }) => return self.metal_hang(limit_ms),
            Err(_) => {
                plan.report.trapped += 1;
                return Ok(false);
            }
        };
        if !hashed {
            let mut bytes = Vec::new();
            let mut offsets = vec![0u32];
            for index in 0..generated {
                let row = &plan.out[index * slots..(index + 1) * slots];
                match plan.layout.fingerprint_bytes(row, &mut bytes) {
                    Ok(()) => offsets.push(bytes.len() as u32),
                    Err(_) => {
                        hashed = false;
                        offsets.clear();
                        break;
                    }
                }
            }
            if offsets.len() == generated + 1 {
                match plan
                    .engine
                    .hash_bytes(&bytes, &offsets, &mut plan.successor_fp)
                {
                    Ok(true) => hashed = true,
                    Ok(false) => hashed = false,
                    Err(Trap::Hang { limit_ms }) => return self.hang_with_trace(plan, 0, limit_ms),
                    Err(_) => {
                        plan.report.trapped += 1;
                        return Ok(false);
                    }
                }
            }
        }
        if !hashed {
            plan.successor_fp.clear();
            plan.successor_fp.reserve(generated);
            for index in 0..generated {
                let row = &plan.out[index * slots..(index + 1) * slots];
                let fingerprint = plan
                    .layout
                    .fingerprint(&self.checker.tool.fp64, row)
                    .unwrap_or_else(|error| {
                        panic!("the flat engine produced a bad state: {error}")
                    });
                plan.successor_fp.push(fingerprint);
            }
        }
        Ok(true)
    }
}
