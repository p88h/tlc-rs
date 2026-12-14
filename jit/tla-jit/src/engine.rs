use cranelift_codegen::ir::{types, AbiParam, UserFuncName};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use tla_flat::{validate, Compiled, Engine, Program, Trap};

use crate::lower::Lower;
use crate::runtime::{emit, entry_from, invoke, release, Entry, Frame};

struct Unit {
    entry: Entry,
    frame: Frame,
    slots: usize,
    result: bool,
}

pub struct Jit {
    module: Option<JITModule>,
    next: Unit,
    predicates: Vec<Unit>,
    slots: usize,
}

fn host_module() -> Result<JITModule, String> {
    let mut flags = settings::builder();
    for (name, value) in [
        ("opt_level", "speed"),
        ("is_pic", "false"),
        ("use_colocated_libcalls", "false"),
    ] {
        flags.set(name, value).map_err(|error| error.to_string())?;
    }
    let isa = cranelift_native::builder()
        .map_err(|reason| reason.to_string())?
        .finish(settings::Flags::new(flags))
        .map_err(|error| error.to_string())?;
    let mut builder = JITBuilder::with_isa(isa, default_libcall_names());
    builder.symbol("tla_emit", emit as *const u8);
    Ok(JITModule::new(builder))
}

fn define(module: &mut JITModule, name: &str, program: &Program) -> Result<FuncId, String> {
    let config = module.target_config();
    let ptr = config.pointer_type();
    let mut signature = module.make_signature();
    signature.params.push(AbiParam::new(ptr));
    signature.returns.push(AbiParam::new(types::I64));
    let mut emit_signature = module.make_signature();
    emit_signature.params.push(AbiParam::new(ptr));
    let emit_id = module
        .declare_function("tla_emit", Linkage::Import, &emit_signature)
        .map_err(|error| error.to_string())?;
    let id = module
        .declare_function(name, Linkage::Export, &signature)
        .map_err(|error| error.to_string())?;
    let mut context = module.make_context();
    context.func.signature = signature;
    context.func.name = UserFuncName::user(0, id.as_u32());
    let emit_ref = module.declare_func_in_func(emit_id, &mut context.func);
    let mut builder_context = FunctionBuilderContext::new();
    {
        let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
        Lower::build(&mut builder, program, emit_ref, ptr)?;
        builder.finalize(config);
    }
    module
        .define_function(id, &mut context)
        .map_err(|error| error.to_string())?;
    module.clear_context(&mut context);
    Ok(id)
}

impl Jit {
    pub fn new(compiled: Compiled) -> Result<Jit, String> {
        let mut module = host_module()?;
        let mut programs: Vec<&Program> = vec![&compiled.next];
        programs.extend(compiled.predicates.iter());
        let mut ids = Vec::with_capacity(programs.len());
        for (at, program) in programs.iter().enumerate() {
            validate(program).map_err(|invalid| invalid.to_string())?;
            ids.push(define(&mut module, &format!("tla_program_{at}"), program)?);
        }
        module
            .finalize_definitions()
            .map_err(|error| error.to_string())?;
        let mut units = Vec::with_capacity(programs.len());
        for (program, id) in programs.iter().zip(ids) {
            let code = module.get_finalized_function(id);
            let entry = entry_from(code);
            units.push(Unit {
                entry,
                frame: Frame {
                    next: vec![0; program.next_slots as usize],
                    scratch: vec![0; program.scratch_slots as usize],
                    consts: program.consts.clone(),
                    traps: program.traps.clone(),
                },
                slots: program.state_slots as usize,
                result: program.result.is_some(),
            });
        }
        let slots = compiled.next.state_slots as usize;
        let mut rest = units.into_iter();
        let next = rest.next().ok_or_else(|| "no program".to_string())?;
        Ok(Jit {
            module: Some(module),
            next,
            predicates: rest.collect(),
            slots,
        })
    }
}

fn check(unit: &Unit, state: &[u64]) -> Result<(), Trap> {
    if state.len() == unit.slots {
        Ok(())
    } else {
        Err(Trap::BadAddress {
            region: "state",
            slot: state.len() as i64,
        })
    }
}

impl Drop for Jit {
    fn drop(&mut self) {
        if let Some(module) = self.module.take() {
            release(module);
        }
    }
}

impl Engine for Jit {
    fn name(&self) -> &str {
        "flat-jit"
    }

    fn slots(&self) -> usize {
        self.slots
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap> {
        check(&self.next, state)?;
        let before = out.len();
        let unit = &mut self.next;
        unit.frame.next.copy_from_slice(state);
        invoke(unit.entry, &mut unit.frame, state, out)?;
        Ok((out.len() - before) / self.slots.max(1))
    }

    fn holds(&mut self, predicate: usize, state: &[u64]) -> Result<bool, Trap> {
        let Some(unit) = self.predicates.get_mut(predicate) else {
            return Err(Trap::Program {
                code: u32::MAX,
                message: format!("no predicate {predicate}"),
            });
        };
        check(unit, state)?;
        let mut sink = Vec::new();
        let result = invoke(unit.entry, &mut unit.frame, state, &mut sink)?;
        Ok(unit.result && result != 0)
    }
}
