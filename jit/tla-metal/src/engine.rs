use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLBuffer, MTLCommandBuffer, MTLCommandQueue};
use tla_flat::{Compiled, Engine, FilteredLevel, Machine, Trap};
use tla_value::Fp64;

use crate::error::MetalError;
use crate::expand::{CompactTarget, DeviceLevel, ExpandKernel};
use crate::fingerprint::FingerprintKernel;
use crate::hash::HashKernel;
use crate::predicates::PredicateKernel;
use crate::runtime::{level_timeout_ms, wait_level, Device};
use crate::visited::VisitedTable;

const INITIAL_CAP_PER_PARENT: usize = 16;
const MAX_CAP_PER_PARENT: usize = 256;

pub struct Metal {
    device: Device,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    expand: ExpandKernel,
    visited: VisitedTable,
    hash: Option<HashKernel>,
    fingerprint: Option<FingerprintKernel>,
    predicates_gpu: Option<PredicateKernel>,
    predicates: Vec<Machine>,
    slots: usize,
    cap_per_parent: usize,
}

impl Metal {
    pub fn new(compiled: Compiled) -> Result<Metal, String> {
        let device = Device::system().map_err(|error| error.to_string())?;
        let queue = device.queue().map_err(|error| error.to_string())?;
        let expand = ExpandKernel::with_device(device.clone(), queue.clone(), &compiled)
            .map_err(|error| error.to_string())?;
        let visited = VisitedTable::with_device(device.clone(), queue.clone(), 1 << 20)
            .map_err(|error| error.to_string())?;
        let slots = compiled.next.state_slots as usize;
        let predicates_gpu =
            PredicateKernel::with_device(device.clone(), slots as u32, &compiled.predicates)
                .unwrap_or(None);
        let predicates = compiled.predicates.into_iter().map(Machine::new).collect();
        Ok(Metal {
            device,
            queue,
            expand,
            visited,
            hash: None,
            fingerprint: None,
            predicates_gpu,
            predicates,
            slots,
            cap_per_parent: INITIAL_CAP_PER_PARENT,
        })
    }

    fn expand_with_retry(&mut self, states: &[u64], n: usize) -> Result<DeviceLevel, Trap> {
        loop {
            let cap = n
                .checked_mul(self.cap_per_parent)
                .map(|c| c.max(4096))
                .ok_or_else(|| metal_trap(MetalError::Overflow))?;
            match self.expand.expand_device(states, cap) {
                Ok(level) => return Ok(level),
                Err(MetalError::Overflow) if self.cap_per_parent < MAX_CAP_PER_PARENT => {
                    self.cap_per_parent = (self.cap_per_parent * 2).min(MAX_CAP_PER_PARENT);
                }
                Err(error) => return Err(metal_trap(error)),
            }
        }
    }
}

impl Engine for Metal {
    fn name(&self) -> &str {
        "flat-metal"
    }

    fn slots(&self) -> usize {
        self.slots
    }

    fn prefers_level(&self) -> bool {
        true
    }

    fn owns_visited(&self) -> bool {
        true
    }

    fn seed_visited(&mut self, fingerprints: &[u64]) -> Result<(), Trap> {
        if fingerprints.is_empty() {
            return Ok(());
        }
        let mut flags = Vec::new();
        self.visited
            .insert_batch(fingerprints, &mut flags)
            .map_err(metal_trap)?;
        Ok(())
    }

    fn filter_new(&mut self, fingerprints: &[u64], is_new: &mut Vec<bool>) -> Result<(), Trap> {
        self.visited
            .insert_batch(fingerprints, is_new)
            .map_err(metal_trap)
    }

    fn prepare_hash(&mut self, irred: u64, _tables: &[u64]) -> Result<(), Trap> {
        if self.hash.is_some() {
            return Ok(());
        }
        let fp64 = Fp64::from_poly(irred);
        self.hash = Some(
            HashKernel::with_device(self.device.clone(), self.queue.clone(), &fp64)
                .map_err(metal_trap)?,
        );
        Ok(())
    }

    fn hash_bytes(
        &mut self,
        bytes: &[u8],
        offsets: &[u32],
        out: &mut Vec<u64>,
    ) -> Result<bool, Trap> {
        let Some(hash) = self.hash.as_mut() else {
            return Ok(false);
        };
        hash.hash_batch(bytes, offsets, out).map_err(metal_trap)?;
        Ok(true)
    }

    fn prepare_fp_program(
        &mut self,
        ops: &[u32],
        blob: &[u8],
        max_bytes: u32,
        slots: u32,
        irred: u64,
        _tables: &[u64],
    ) -> Result<(), Trap> {
        if self.fingerprint.is_some() {
            return Ok(());
        }
        let fp64 = Fp64::from_poly(irred);
        self.fingerprint = Some(
            FingerprintKernel::with_device(
                self.device.clone(),
                self.queue.clone(),
                &fp64,
                ops,
                blob,
                max_bytes,
                slots,
            )
            .map_err(metal_trap)?,
        );
        Ok(())
    }

    fn fingerprint_level(&mut self, states: &[u64], out: &mut Vec<u64>) -> Result<bool, Trap> {
        let Some(kernel) = self.fingerprint.as_mut() else {
            return Ok(false);
        };
        kernel.fingerprint(states, out).map_err(metal_trap)?;
        Ok(true)
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap> {
        if state.len() != self.slots {
            return Err(Trap::BadAddress {
                region: "state",
                slot: state.len() as i64,
            });
        }
        let level = self.expand_with_retry(state, 1)?;
        let count = level.count;
        let words = count * self.slots;
        if words > 0 {
            let ptr = level.next.contents().as_ptr() as *const u64;
            let slice = unsafe { std::slice::from_raw_parts(ptr, words) };
            out.extend_from_slice(slice);
        }
        Ok(count)
    }

    fn expand_level(
        &mut self,
        states: &[u64],
        out: &mut Vec<u64>,
        parents: &mut Vec<u32>,
    ) -> Result<usize, Trap> {
        if !states.len().is_multiple_of(self.slots.max(1)) {
            return Err(Trap::BadAddress {
                region: "state",
                slot: states.len() as i64,
            });
        }
        let n = states.len() / self.slots.max(1);
        let level = self.expand_with_retry(states, n)?;
        let count = level.count;
        let words = count * self.slots;
        if words > 0 {
            let ptr = level.next.contents().as_ptr() as *const u64;
            let slice = unsafe { std::slice::from_raw_parts(ptr, words) };
            out.extend_from_slice(slice);
        }
        parents.clear();
        if count > 0 {
            let p_ptr = level.parents.contents().as_ptr() as *const u32;
            let p_slice = unsafe { std::slice::from_raw_parts(p_ptr, count) };
            parents.extend_from_slice(p_slice);
        }
        Ok(count)
    }

    fn expand_filter_level(
        &mut self,
        states: &[u64],
        out: &mut Vec<u64>,
        parents: &mut Vec<u32>,
        fingerprints: &mut Vec<u64>,
        parent_counts: &mut Vec<u32>,
    ) -> Result<Option<FilteredLevel>, Trap> {
        if self.fingerprint.is_none() {
            return Ok(None);
        }
        if !states.len().is_multiple_of(self.slots.max(1)) {
            return Err(Trap::BadAddress {
                region: "state",
                slot: states.len() as i64,
            });
        }
        let n = states.len() / self.slots.max(1);
        let level = self.expand_with_retry(states, n)?;
        if level.count == 0 {
            out.clear();
            parents.clear();
            fingerprints.clear();
            parent_counts.clear();
            parent_counts.resize(n, 0);
            return Ok(Some(FilteredLevel {
                kept: 0,
                invariants_ok: true,
            }));
        }
        let flags_buf = self
            .visited
            .prepare_encode(level.count)
            .map_err(metal_trap)?;
        let command = self.queue.commandBuffer().ok_or_else(|| {
            metal_trap(MetalError::Device("Metal refused a command buffer".into()))
        })?;
        let fps_buf = {
            let kernel = self.fingerprint.as_mut().expect("fingerprint prepared");
            kernel
                .encode_device(&command, &level.next, level.count)
                .map_err(metal_trap)?
        };
        let fp_errors = self
            .fingerprint
            .as_ref()
            .expect("fingerprint prepared")
            .errors_buffer();
        self.visited
            .encode_device(&command, &fps_buf, &flags_buf, level.count, Some(fp_errors))
            .map_err(metal_trap)?;
        if let Some(pred) = &self.predicates_gpu {
            pred.encode_device(&command, &level.next, &flags_buf, level.count)
                .map_err(metal_trap)?;
        }
        command.commit();
        wait_level(&self.device, &command, level_timeout_ms()).map_err(metal_trap)?;
        self.fingerprint
            .as_ref()
            .expect("fingerprint prepared")
            .check_errors()
            .map_err(metal_trap)?;
        let (dirty, physical) = self.visited.check_status().map_err(metal_trap)?;
        let kept = self
            .expand
            .compact_new(
                &level,
                &flags_buf,
                &fps_buf,
                dirty,
                CompactTarget {
                    out,
                    parents,
                    fingerprints,
                    parent_counts,
                },
            )
            .map_err(metal_trap)?;
        self.visited.add_len(physical);
        let invariants_ok = match &self.predicates_gpu {
            Some(pred) => pred.passed(),
            None => self.predicates.is_empty(),
        };
        Ok(Some(FilteredLevel {
            kept,
            invariants_ok,
        }))
    }

    fn holds(&mut self, predicate: usize, state: &[u64]) -> Result<bool, Trap> {
        match self.predicates.get_mut(predicate) {
            Some(machine) => Ok(machine.evaluate(state)? != 0),
            None => Err(Trap::Program {
                code: u32::MAX,
                message: format!("no predicate {predicate}"),
            }),
        }
    }
}

fn metal_trap(error: MetalError) -> Trap {
    match error {
        MetalError::Hang { limit_ms } => Trap::Hang { limit_ms },
        other => Trap::Program {
            code: u32::MAX,
            message: other.to_string(),
        },
    }
}
