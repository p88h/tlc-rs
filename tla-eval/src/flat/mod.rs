mod action;
mod arith;
mod bitset;
mod bitset_ops;
mod builder;
mod cmp_check;
mod cmp_guard;
mod compare;
mod compose;
mod convert;
mod cx;
mod elems;
mod enabled;
mod expr;
mod fcnconst;
mod filter;
mod fold;
mod logic;
mod loops;
mod mult;
mod nondet;
mod precheck;
mod purity;
mod records;
mod rfs;
mod seqs;
mod set_enum;
mod set_lit;
mod unions;
mod value;

use tla_flat::{validate, Compiled, Program, Refusal};
use tla_layout::StateLayout;

use self::cx::Cx;
use self::value::Env;
use crate::lock::lock;
use crate::tool::ToolInner;

fn refuse(what: impl Into<String>, reason: impl Into<String>) -> Refusal {
    Refusal {
        what: what.into(),
        reason: reason.into(),
    }
}

impl ToolInner {
    pub fn compile_flat(&self, layout: &StateLayout) -> Result<Compiled, Vec<Refusal>> {
        let (vars, actions, invariants, constraints) = {
            let spec = lock(&self.spec);
            (
                spec.variables.clone(),
                spec.actions.clone(),
                spec.invariants.clone(),
                spec.model_constraints.clone(),
            )
        };
        if vars.len() > 64 || vars.len() != layout.vars().len() {
            return Err(vec![refuse(
                "layout",
                "the layout and the specification disagree on the variables",
            )]);
        }
        for var in layout.vars() {
            if let Err(reason) = cmp_guard::validate_type_self_comparable(&var.ty) {
                return Err(vec![refuse("layout", reason)]);
            }
        }
        let substituted = crate::tool::collect_substituted_ops(&self.sema);
        let slots = layout.slots() as u32;
        let mut refusals = Vec::new();
        let mut cx = Cx::new(self, layout, vars.clone(), substituted.clone());
        for action in &actions {
            let name = tla_intern::text_of(action.name)
                .map(|text| text.to_string())
                .unwrap_or_default();
            if !action.substs.is_empty() {
                refusals.push(refuse(name, "an action under an INSTANCE substitution"));
                continue;
            }
            if let Err(reason) = cx.compile_action(action) {
                refusals.push(refuse(name, reason));
            }
        }
        let next = cx.b.finish(slots, None);
        let mut predicates: Vec<Program> = Vec::new();
        for (action, name) in &invariants {
            let mut pcx = Cx::new(self, layout, vars.clone(), substituted.clone());
            pcx.con = action.con.clone();
            if !action.substs.is_empty() {
                refusals.push(refuse(
                    name.clone(),
                    "an invariant under an INSTANCE substitution",
                ));
                continue;
            }
            match pcx.boolean(action.pred, &Env::default()) {
                Ok(result) => predicates.push(pcx.b.finish(slots, Some(result))),
                Err(reason) => refusals.push(refuse(name.clone(), reason)),
            }
        }
        for constraint in &constraints {
            let mut pcx = Cx::new(self, layout, vars.clone(), substituted.clone());
            match pcx.boolean(*constraint, &Env::default()) {
                Ok(result) => predicates.push(pcx.b.finish(slots, Some(result))),
                Err(reason) => refusals.push(refuse("a state constraint", reason)),
            }
        }
        if !refusals.is_empty() {
            return Err(refusals);
        }
        let mut invalid = Vec::new();
        for (index, program) in std::iter::once(&next).chain(&predicates).enumerate() {
            if let Err(error) = validate(program) {
                invalid.push(refuse(format!("program {index}"), error.to_string()));
            }
        }
        if invalid.is_empty() {
            Ok(Compiled { next, predicates })
        } else {
            Err(invalid)
        }
    }
}
