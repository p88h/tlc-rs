use std::collections::HashSet;

use tla_sema::ast::{CONSTANT_DECL_KIND, CONSTANT_LEVEL, USER_DEFINED_OP_KIND};
use tla_sema::graph::{Data, Nid};
use tla_value::error::catch_throwable;
use tla_value::Value;

use super::cx::Cx;
use super::value::Env;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::{eval_control, OPCODE_EXC};
use crate::tool::ToolInner;
use crate::values::SetPredValue;

const MAX_FOLD_SET_PRED: usize = 4096;

pub(super) fn bounded_set_size(value: &Value, budget: usize) -> Option<usize> {
    match value {
        Value::Set(set) => (set.raw_len() <= budget).then_some(set.raw_len()),
        Value::Interval(interval) => {
            let count = (i64::from(interval.high) - i64::from(interval.low) + 1).max(0);
            usize::try_from(count).ok().filter(|&n| n <= budget)
        }
        Value::Cup(cup) => {
            let a = bounded_set_size(&cup.set1, budget)?;
            let b = bounded_set_size(&cup.set2, budget)?;
            a.checked_add(b).filter(|&n| n <= budget)
        }
        Value::Diff(diff) => bounded_set_size(&diff.set1, budget),
        Value::Cap(cap) => {
            if cap.set1.is_enumerable() {
                bounded_set_size(&cap.set1, budget)
            } else {
                bounded_set_size(&cap.set2, budget)
            }
        }
        Value::Subset(subset) => {
            let n = bounded_set_size(&subset.set, 12)?;
            1usize.checked_shl(n as u32).filter(|&p| p <= budget)
        }
        Value::SetOfTuples(tuples) => tuples.sets.iter().try_fold(1usize, |acc, set| {
            let n = bounded_set_size(set, budget)?;
            acc.checked_mul(n).filter(|&p| p <= budget)
        }),
        Value::SetOfRcds(rcds) => rcds.values.iter().try_fold(1usize, |acc, set| {
            let n = bounded_set_size(set, budget)?;
            acc.checked_mul(n).filter(|&p| p <= budget)
        }),
        Value::SetOfFcns(fcns) => {
            let dom = bounded_set_size(&fcns.domain, budget)?;
            let rng = bounded_set_size(&fcns.range, budget)?;
            let mut acc = 1usize;
            for _ in 0..dom {
                acc = acc.checked_mul(rng).filter(|&p| p <= budget)?;
            }
            Some(acc)
        }
        Value::Ext(_) => {
            SetPredValue::of(value).and_then(|sp| bounded_set_size(&sp.base_set(), budget))
        }
        _ => None,
    }
}

pub(super) fn safe_for_from_set(value: &Value) -> bool {
    match value {
        Value::SetOfFcns(fcns) => {
            bounded_set_size(&fcns.domain, 4096).is_some() && safe_for_from_set(&fcns.range)
        }
        Value::SetOfRcds(rcds) => rcds.values.iter().all(safe_for_from_set),
        Value::SetOfTuples(tuples) => tuples.sets.iter().all(safe_for_from_set),
        Value::Subset(subset) => bounded_set_size(&subset.set, 65536).is_some(),
        _ => bounded_set_size(value, 65536).is_some(),
    }
}

pub(super) fn materialize_foldable(value: Value) -> Option<Value> {
    let Some(sp) = SetPredValue::of(&value) else {
        return Some(value);
    };
    bounded_set_size(&sp.base_set(), MAX_FOLD_SET_PRED)?;
    let materialized = catch_throwable(|| value.to_set_enum()).ok()??;
    Some(materialized)
}

pub(super) fn is_foldable_value(root: &Value) -> bool {
    let mut work = vec![root.clone()];
    while let Some(value) = work.pop() {
        match value {
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Interval(_) => {}
            Value::Set(set) => {
                for i in 0..set.raw_len() {
                    work.push(set.raw_at(i));
                }
            }
            Value::Tuple(tuple) => work.extend(tuple.elems.iter().cloned()),
            Value::Record(record) => {
                for i in 0..record.len() {
                    work.push(record.value_at(i));
                }
            }
            Value::Fcn(fcn) => {
                let has_intv = fcn.intv.is_some();
                for i in 0..fcn.raw_len() {
                    if !has_intv {
                        work.push(fcn.domain_at(i));
                    }
                    work.push(fcn.value_at(i));
                }
            }
            Value::Cup(s) => {
                work.push(s.set1.clone());
                work.push(s.set2.clone());
            }
            Value::Cap(s) => {
                work.push(s.set1.clone());
                work.push(s.set2.clone());
            }
            Value::Diff(s) => {
                work.push(s.set1.clone());
                work.push(s.set2.clone());
            }
            Value::Union(s) => work.push(s.set.clone()),
            Value::Subset(s) => work.push(s.set.clone()),
            Value::SetOfFcns(s) => {
                work.push(s.domain.clone());
                work.push(s.range.clone());
            }
            Value::SetOfRcds(s) => work.extend(s.values.iter().cloned()),
            Value::SetOfTuples(s) => work.extend(s.sets.iter().cloned()),
            Value::Ext(_) | Value::Undef | Value::Null => return false,
        }
    }
    true
}

fn push_op_body(tool: &ToolInner, op: Nid, visited_ops: &mut HashSet<Nid>, work: &mut Vec<Nid>) {
    if op.is_null() {
        return;
    }
    let kind = tool.sema.kind(op);
    if kind == USER_DEFINED_OP_KIND && visited_ops.insert(op) {
        work.push(tool.sema.op_def(op).body);
    }
    if kind == USER_DEFINED_OP_KIND || kind == CONSTANT_DECL_KIND {
        if let Obj::Node(target) = tool.lookup(op, &Context::empty(), false) {
            if target != op
                && tool.sema.kind(target) == USER_DEFINED_OP_KIND
                && visited_ops.insert(target)
            {
                work.push(tool.sema.op_def(target).body);
            }
        }
    }
}

pub(super) fn mentions_runtime(tool: &ToolInner, root: Nid, runtime: &HashSet<Nid>) -> bool {
    let mut visited_ops = HashSet::new();
    let mut bound_excepts = HashSet::new();
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        if node.is_null() {
            continue;
        }
        match &tool.sema.node(node).data {
            Data::Numeral(_) | Data::Decimal(_) | Data::Str { .. } => {}
            Data::At { except_ref, .. } => {
                if !bound_excepts.contains(except_ref) {
                    return true;
                }
            }
            Data::Label(label) => work.push(label.body),
            Data::LetIn(let_in) => {
                if !let_in.insts.is_empty() {
                    return true;
                }
                work.push(let_in.body);
                for &def in &let_in.op_defs {
                    work.push(tool.sema.op_def(def).body);
                }
            }
            Data::OpArg(arg) => {
                if runtime.contains(&arg.op) {
                    return true;
                }
                push_op_body(tool, arg.op, &mut visited_ops, &mut work);
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                work.push(subst.body);
                for item in &subst.substs {
                    work.push(item.expr);
                }
            }
            Data::OpAppl(appl) => {
                if runtime.contains(&appl.operator) {
                    return true;
                }
                if tool.op_code_of(appl.operator) == OPCODE_EXC {
                    bound_excepts.insert(node);
                }
                push_op_body(tool, appl.operator, &mut visited_ops, &mut work);
                work.extend(appl.operands.iter().copied());
                work.extend(appl.ranges.iter().copied());
            }
            _ => return true,
        }
    }
    false
}

impl<'a> Cx<'a> {
    pub fn fold(&mut self, node: Nid, env: &Env) -> Option<Value> {
        if node.is_null() || self.tool.sema.node(node).lvl.level != CONSTANT_LEVEL {
            return None;
        }
        if self.impure(node) {
            return None;
        }
        let mut runtime = env.runtime();
        let mut foldable_consts = Vec::new();
        let mut foldable_env_syms = HashSet::new();
        for (sym, value) in env.consts() {
            if is_foldable_value(&value) {
                foldable_env_syms.insert(sym);
                foldable_consts.push((sym, value));
            } else {
                runtime.insert(sym);
            }
        }
        let non_foldable_con = self.con.collect_symbols_where(|obj| match obj {
            Obj::Value(val) => !is_foldable_value(val),
            Obj::Node(_) => true,
        });
        for sym in non_foldable_con {
            if !foldable_env_syms.contains(&sym) {
                runtime.insert(sym);
            }
        }
        if mentions_runtime(self.tool, node, &runtime) {
            return None;
        }
        let mut ctx = self.con.without(&runtime);
        for (sym, value) in foldable_consts {
            ctx = ctx.cons(sym, Obj::Value(value));
        }
        let tool = self.tool;
        let empty = self.empty.clone();
        let value =
            catch_throwable(|| tool.eval(node, &ctx, &empty, Some(&empty), eval_control::CLEAR))
                .ok()?;
        let value = materialize_foldable(value)?;
        if !is_foldable_value(&value) {
            return None;
        }
        catch_throwable(|| value.deep_normalize()).ok()?;
        if !is_foldable_value(&value) {
            return None;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use tla_layout::{FiniteType, StateLayout};
    use tla_value::Fp64;

    use super::*;
    use crate::flat::purity::FoldPurity;
    use crate::flat::value::{Place, Sv};
    use crate::spec::{construct, SpecSource};
    use crate::values::MethodValue;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn load(name: &str, module: &str, cfg: &str) -> crate::tool::Tool {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tlcrs-fold-{name}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join(format!("{name}.tla")), module).expect("write tla");
        let source = SpecSource {
            spec_dir: dir.clone(),
            root_name: name.to_string(),
            config_text: cfg.to_string(),
            standard_modules: None,
        };
        let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
        let _ = std::fs::remove_dir_all(&dir);
        tool
    }

    fn op_id(tool: &ToolInner, name: &str) -> Nid {
        (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| {
                tool.sema.kind(n) == USER_DEFINED_OP_KIND && &*tool.sema.op_def(n).sym.name == name
            })
            .unwrap_or_else(|| panic!("missing op {name}"))
    }

    fn node_name(tool: &ToolInner, n: Nid) -> Option<&str> {
        match &tool.sema.node(n).data {
            Data::OpDef(def) => Some(&*def.sym.name),
            Data::OpDecl(decl) => Some(&*decl.sym.name),
            Data::FormalParam(param) => Some(&*param.name),
            _ => None,
        }
    }

    fn find_param(tool: &ToolInner, op: Nid, name: &str) -> Nid {
        tool.sema
            .op_def(op)
            .params
            .as_ref()
            .expect("params")
            .iter()
            .copied()
            .find(|&p| node_name(tool, p) == Some(name))
            .unwrap_or_else(|| panic!("missing param {name}"))
    }

    #[test]
    fn mentions_runtime_catches_lambda_op_arg_and_refuses_stale_fold() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldR201 ----
EXTENDS Naturals, Sequences
VARIABLE x
RECURSIVE Act(_, _)
Act(p, step) ==
    (\E z \in 1..(1 - step) : Act(x + 1, 1))
    \/ (step = 1 /\ x' = Head(SelectSeq(<<1, 2>>, LAMBDA v : v = p)))
Init == x = 1
Next == (FALSE /\ x' = 2) \/ Act(1, 0)
Inv == x = 1
===="#;
        let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
        let tool = load("FoldR201", spec, cfg);
        let act = op_id(&tool, "Act");
        let param_p = find_param(&tool, act, "p");
        let select_seq_node = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| match &tool.sema.node(n).data {
                Data::OpAppl(appl) => node_name(&tool, appl.operator) == Some("SelectSeq"),
                _ => false,
            })
            .expect("SelectSeq node");
        let var_x = tla_intern::intern("x");
        let var_nid = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| {
                tool.sema.kind(n) == tla_sema::ast::VARIABLE_DECL_KIND
                    && node_name(&tool, n) == Some("x")
            })
            .expect("var nid");
        let layout = StateLayout::new(vec![(var_x, FiniteType::int(1, 2))]).expect("layout");
        let mut cx = Cx::new(&tool, &layout, vec![var_nid], HashSet::new());
        cx.con = cx.con.cons(param_p, Obj::Value(Value::Int(1)));
        let env = Env::default().bind(
            param_p,
            Sv::Place(Place::new(
                tla_flat::Region::State,
                0,
                FiniteType::int(1, 2),
            )),
        );
        assert!(mentions_runtime(&tool, select_seq_node, &env.runtime()));
        assert!(cx.fold(select_seq_node, &env).is_none());
    }

    #[test]
    fn purity_and_fold_reject_state_var_override_and_nested_ext_values() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldR202 ----
EXTENDS Naturals
VARIABLE x
PureConstOp == [y \in {1} |-> 0]
ReadXFcn == [y \in {1} |-> x]
Wrap == <<PureConstOp>>
Init == x = 0
Next == x' = 1 - x
Inv == Wrap[1][1] = 0
===="#;
        let cfg =
            "CONSTANT PureConstOp <- ReadXFcn\nINIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
        let tool = load("FoldR202", spec, cfg);
        let purity = FoldPurity::build(&tool, &HashSet::new());
        assert!(!purity.is_pure(op_id(&tool, "ReadXFcn")));
        assert!(!purity.is_pure(op_id(&tool, "Wrap")));

        fn dummy(_args: &[Value]) -> tla_value::error::VResult<Value> {
            Ok(Value::Bool(true))
        }
        let ext = MethodValue::new(dummy, "public static BoolValue Test.Dummy()", 0);
        let nested = Value::tuple(vec![ext]);
        assert!(!is_foldable_value(&nested));
    }

    #[test]
    fn fold_refuses_non_foldable_ext_binding_in_action_context() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldR301 ----
EXTENDS Naturals, TLC
VARIABLE x
Act(f) == x' \in {0, 1, 2} /\ (IF x = 0 THEN x' = 1 ELSE x' = f[1])
Init == x = 0
Next == Act([y \in {1} |-> TLCGet("distinct")])
Inv == x # 2
===="#;
        let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
        let tool = load("FoldR301", spec, cfg);
        let act = op_id(&tool, "Act");
        let param_f = find_param(&tool, act, "f");
        let f_apply = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| match &tool.sema.node(n).data {
                Data::OpAppl(appl) => {
                    tool.op_code_of(appl.operator) == crate::opcode::OPCODE_FA
                        && appl.operands.len() == 2
                        && matches!(&tool.sema.node(appl.operands[0]).data, Data::OpAppl(inner) if inner.operator == param_f)
                }
                _ => false,
            })
            .expect("f[1] node");
        let var_x = tla_intern::intern("x");
        let var_nid = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| {
                tool.sema.kind(n) == tla_sema::ast::VARIABLE_DECL_KIND
                    && node_name(&tool, n) == Some("x")
            })
            .expect("var nid");
        let layout = StateLayout::new(vec![(var_x, FiniteType::int(0, 2))]).expect("layout");
        let mut cx = Cx::new(&tool, &layout, vec![var_nid], HashSet::new());
        fn dummy(_args: &[Value]) -> tla_value::error::VResult<Value> {
            Ok(Value::Int(2))
        }
        let ext = MethodValue::new(dummy, "public static IntValue Test.Dummy(Value)", 0);
        cx.con = cx.con.cons(param_f, Obj::Value(ext));
        assert!(cx.fold(f_apply, &Env::default()).is_none());
    }

    #[test]
    fn fold_allows_bound_at_in_pure_constant_except() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldR302 ----
EXTENDS Naturals
VARIABLE x
Base == [a |-> 1]
Tweaked == [Base EXCEPT !.a = @ + 1]
Use == Tweaked.a
Init == x = 0
Next == x < 2 /\ x' = Use
Inv == x \in {0, 2}
===="#;
        let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
        let tool = load("FoldR302", spec, cfg);
        let use_body = tool.sema.op_def(op_id(&tool, "Use")).body;
        let var_x = tla_intern::intern("x");
        let var_nid = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| {
                tool.sema.kind(n) == tla_sema::ast::VARIABLE_DECL_KIND
                    && node_name(&tool, n) == Some("x")
            })
            .expect("var nid");
        let layout = StateLayout::new(vec![(var_x, FiniteType::int(0, 2))]).expect("layout");
        let mut cx = Cx::new(&tool, &layout, vec![var_nid], HashSet::new());
        assert!(!mentions_runtime(&tool, use_body, &HashSet::new()));
        let folded = cx
            .fold(use_body, &Env::default())
            .expect("folded Tweaked.a");
        assert_eq!(folded.text().expect("text"), "2");
    }

    #[test]
    fn purity_rejects_unassigned_constant_decl() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldR205 ----
CONSTANT C
VARIABLE x
---- MODULE Sub ----
CONSTANT U
UseU == U
====
UseC == C
Init == x = 0
Next == x' = x
Inv == x = 0
===="#;
        let cfg = "CONSTANT C = 1\nINIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
        let tool = load("FoldR205", spec, cfg);
        let purity = FoldPurity::build(&tool, &HashSet::new());
        assert!(purity.is_pure(op_id(&tool, "UseC")));
        assert!(!purity.is_pure(op_id(&tool, "UseU")));

        let c_decl = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| tool.sema.kind(n) == CONSTANT_DECL_KIND && node_name(&tool, n) == Some("C"))
            .expect("C decl");
        assert!(matches!(
            tool.lookup(c_decl, &Context::empty(), false),
            Obj::Value(Value::Int(1))
        ));
        let u_decl = (0..tool.sema.node_count() as u32)
            .map(Nid)
            .find(|&n| tool.sema.kind(n) == CONSTANT_DECL_KIND && node_name(&tool, n) == Some("U"))
            .expect("U decl");
        assert!(matches!(
            tool.lookup(u_decl, &Context::empty(), false),
            Obj::Node(_)
        ));
    }
}
