use std::cell::RefCell;

use tla_intern::Tok;
use tla_value::{Fp64, Value};

use crate::error::LayoutError;
use crate::fp_plan::{self, Plan};
use crate::types::{FiniteType, MAX_SLOTS};

#[derive(Debug, Clone)]
pub struct VarLayout {
    pub name: Tok,
    pub ty: FiniteType,
    pub offset: usize,
}

#[derive(Debug, Clone)]
pub struct StateLayout {
    vars: Vec<VarLayout>,
    slots: usize,
    plan: Option<Plan>,
}

thread_local! {
    static SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

impl StateLayout {
    pub fn new(vars: Vec<(Tok, FiniteType)>) -> Result<StateLayout, LayoutError> {
        let mut laid = Vec::with_capacity(vars.len());
        let mut offset = 0usize;
        for (name, ty) in vars {
            let next = offset
                .checked_add(ty.slots())
                .filter(|total| *total <= MAX_SLOTS)
                .ok_or_else(|| LayoutError::Unsupported("the state layout is too large".into()))?;
            laid.push(VarLayout { name, ty, offset });
            offset = next;
        }
        let plan = fp_plan::build(&laid);
        Ok(StateLayout {
            vars: laid,
            slots: offset,
            plan,
        })
    }

    pub fn vars(&self) -> &[VarLayout] {
        &self.vars
    }

    pub fn slots(&self) -> usize {
        self.slots
    }

    pub fn encode(&self, values: &[Value], out: &mut [u64]) -> Result<(), LayoutError> {
        if values.len() != self.vars.len() || out.len() != self.slots {
            return Err(LayoutError::Unsupported(
                "the state does not match the layout".into(),
            ));
        }
        for (var, value) in self.vars.iter().zip(values) {
            let end = var.offset + var.ty.slots();
            var.ty
                .encode(value, &mut out[var.offset..end])
                .map_err(|error| match error {
                    LayoutError::Outside(detail) => {
                        let name = tla_intern::text_of(var.name)
                            .map(|text| text.to_string())
                            .unwrap_or_default();
                        LayoutError::Outside(format!("variable {name}: {detail}"))
                    }
                    other => other,
                })?;
        }
        Ok(())
    }

    pub fn decode(&self, slots: &[u64]) -> Result<Vec<Value>, LayoutError> {
        self.vars
            .iter()
            .map(|var| {
                var.ty
                    .decode(&slots[var.offset..var.offset + var.ty.slots()])
            })
            .collect()
    }

    pub fn fingerprint(&self, fp64: &Fp64, slots: &[u64]) -> Result<u64, LayoutError> {
        let Some(plan) = &self.plan else {
            return self.fingerprint_reference(fp64, slots);
        };
        SCRATCH.with(|scratch| {
            let mut buffer = scratch.borrow_mut();
            if buffer.len() < plan.capacity() {
                buffer.resize(plan.capacity(), 0);
            }
            let end = plan.run(slots, 0, &mut buffer, 0)?;
            Ok(fp64.extend_bytes(fp64.new_fp(), &buffer[..end]))
        })
    }

    pub fn fingerprint_bytes(&self, slots: &[u64], out: &mut Vec<u8>) -> Result<(), LayoutError> {
        let Some(plan) = &self.plan else {
            return Err(LayoutError::Outside(
                "fingerprint bytes need a finite layout plan".into(),
            ));
        };
        let start = out.len();
        out.resize(start + plan.capacity(), 0);
        let end = plan.run(slots, 0, &mut out[start..], 0)?;
        out.truncate(start + end);
        Ok(())
    }

    pub fn gpu_fp_program(&self) -> Option<(Vec<u32>, Vec<u8>, u32)> {
        let program = self.plan.as_ref()?.to_gpu()?;
        Some((program.ops, program.blob, program.max_bytes))
    }

    pub fn fingerprint_reference(&self, fp64: &Fp64, slots: &[u64]) -> Result<u64, LayoutError> {
        let mut fp = fp64.new_fp();
        for var in &self.vars {
            fp = var
                .ty
                .fingerprint(fp64, &slots[var.offset..var.offset + var.ty.slots()], fp)?;
        }
        Ok(fp)
    }
}
