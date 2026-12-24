use std::collections::HashSet;

use tla_sema::graph::{Data, Nid};

use crate::action::Action;
use crate::lock::lock;
use crate::obj::Obj;
use crate::values::MethodValue;

use super::ToolInner;

const LEVEL_INDEPENDENT_KEYS: &[&str] = &["duration", "queue", "distinct", "config", "revision"];
const MAX_RESOLVE_HOPS: usize = 16;

impl ToolInner {
    pub fn needs_level_exact(&self) -> bool {
        let mut worklist = self.level_exact_roots();
        let mut visited: HashSet<Nid> = HashSet::new();
        while let Some(node) = worklist.pop() {
            if node.is_null() || !visited.insert(node) {
                continue;
            }
            if let Some(Obj::Node(target)) = self.resolved_obj(node) {
                if !target.is_null() && target != node {
                    worklist.push(target);
                }
            }
            match &self.sema.node(node).data {
                Data::OpAppl(appl) => {
                    if self.is_tlc_get(appl.operator)
                        && !self.is_level_independent_tlc_get_arg(appl.operands.first().copied())
                    {
                        return true;
                    }
                    worklist.push(appl.operator);
                    worklist.extend(appl.operands.iter().copied());
                    worklist.extend(appl.ranges.iter().copied());
                }
                Data::OpArg(op_arg) => {
                    if self.is_tlc_get(op_arg.op) {
                        return true;
                    }
                    worklist.push(op_arg.op);
                }
                Data::OpDef(def) => {
                    worklist.push(def.body);
                }
                Data::LetIn(let_in) => {
                    worklist.push(let_in.body);
                }
                Data::Label(label) => {
                    worklist.push(label.body);
                }
                Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                    worklist.push(subst.body);
                    for sub in &subst.substs {
                        worklist.push(sub.expr);
                    }
                }
                Data::Instance(inst) => {
                    for sub in &inst.substs {
                        worklist.push(sub.expr);
                    }
                }
                Data::ThmOrAssumpDef(def) => {
                    worklist.push(def.body);
                }
                Data::Assume(assume) => {
                    worklist.push(assume.expr);
                }
                Data::Theorem(theorem) => {
                    worklist.push(theorem.expr);
                }
                Data::AssumeProve(ap) => {
                    worklist.extend(ap.assumes.iter().copied());
                    worklist.push(ap.prove);
                }
                Data::NewSymb(ns) => {
                    worklist.push(ns.set);
                }
                Data::Module(_)
                | Data::OpDecl(_)
                | Data::FormalParam(_)
                | Data::Numeral(_)
                | Data::Decimal(_)
                | Data::Str { .. }
                | Data::At { .. }
                | Data::UseOrHide(_)
                | Data::LeafProof(_)
                | Data::NonLeafProof(_)
                | Data::DefStep(_) => {}
            }
        }
        false
    }

    fn level_exact_roots(&self) -> Vec<Nid> {
        let mut roots = Vec::new();
        let postconditions = {
            let spec = lock(&self.spec);
            let push_action = |roots: &mut Vec<Nid>, act: &Action| {
                if !act.pred.is_null() {
                    roots.push(act.pred);
                }
                if let Some(op_def) = act.op_def {
                    if !op_def.is_null() {
                        roots.push(op_def);
                    }
                }
                for &subst in &act.substs {
                    if !subst.is_null() {
                        roots.push(subst);
                    }
                }
            };
            for act in &spec.init_preds {
                push_action(&mut roots, act);
            }
            if let Some(act) = &spec.next_pred {
                push_action(&mut roots, act);
            }
            for act in &spec.actions {
                push_action(&mut roots, act);
            }
            for (act, _) in &spec.invariants {
                push_action(&mut roots, act);
            }
            for (act, _) in &spec.implied_actions {
                push_action(&mut roots, act);
            }
            for (act, _) in &spec.implied_inits {
                push_action(&mut roots, act);
            }
            for (act, _) in &spec.implied_temporals {
                push_action(&mut roots, act);
            }
            for (act, _) in &spec.temporals {
                push_action(&mut roots, act);
            }
            roots.extend(spec.model_constraints.iter().copied());
            roots.extend(spec.action_constraints.iter().copied());
            if let Some(view) = spec.view {
                roots.push(view);
            }
            spec.config.postconditions.clone()
        };
        for name in postconditions {
            if let Some(Obj::Node(def)) = self.defn(tla_intern::intern(&name)) {
                if self.sema.is_op_def(def) {
                    roots.push(def);
                }
            }
        }
        roots
    }

    fn resolved_obj(&self, node: Nid) -> Option<Obj> {
        self.tool_object(node)
            .or_else(|| self.info(node).and_then(|info| info.tail.clone()))
    }

    fn is_tlc_get(&self, mut op: Nid) -> bool {
        for _ in 0..MAX_RESOLVE_HOPS {
            if op.is_null() {
                return false;
            }
            if let Some(obj) = self.resolved_obj(op) {
                match obj {
                    Obj::Value(val) => {
                        if let Some(method) = MethodValue::of(&val) {
                            return method.signature.contains("tlc2.module.TLC.TLCGet");
                        }
                        return false;
                    }
                    Obj::Node(target) if target != op => {
                        op = target;
                        continue;
                    }
                    _ => {}
                }
            }
            if let Data::OpDef(def) = &self.sema.node(op).data {
                if def.sym.name.as_ref() == "TLCGet" {
                    let orig = def.sym.originally_defined_in;
                    if !orig.is_null() {
                        if let Data::Module(module) = &self.sema.node(orig).data {
                            if module.name.as_ref() == "TLC" {
                                return true;
                            }
                        }
                    }
                }
            }
            return false;
        }
        false
    }

    fn is_level_independent_tlc_get_arg(&self, arg: Option<Nid>) -> bool {
        let Some(mut node) = arg else {
            return false;
        };
        for _ in 0..MAX_RESOLVE_HOPS {
            if node.is_null() {
                return false;
            }
            match &self.sema.node(node).data {
                Data::Label(label) => {
                    node = label.body;
                }
                Data::Numeral(_) => return true,
                Data::Str { value } => {
                    return LEVEL_INDEPENDENT_KEYS.contains(&value.as_ref());
                }
                _ => return false,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use tla_value::Fp64;

    use crate::spec::{construct, SpecSource};
    use crate::tool::Tool;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn build_tool(name: &str, body: &str, cfg: &str) -> Tool {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tlcrs-le-{name}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join(format!("{name}.tla")), body).expect("write spec");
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

    #[test]
    fn plain_spec_does_not_need_level_exact() {
        let _gate = tla_intern::exclusive();
        let body = "\
---- MODULE Plain ----
EXTENDS Naturals
VARIABLE x
Init == x = 0
Next == x < 3 /\\ x' = x + 1
Inv == x \\in 0..3
====
";
        let tool = build_tool("Plain", body, "INIT Init\nNEXT Next\nINVARIANT Inv\n");
        assert!(!tool.needs_level_exact());
    }

    #[test]
    fn unused_toolbox_does_not_need_level_exact() {
        let _gate = tla_intern::exclusive();
        let body = "\
---- MODULE UnusedToolbox ----
EXTENDS Naturals, Toolbox
VARIABLE x
Init == x = 0
Next == x < 2 /\\ x' = x + 1
====
";
        let tool = build_tool("UnusedToolbox", body, "INIT Init\nNEXT Next\n");
        assert!(!tool.needs_level_exact());
    }

    #[test]
    fn integer_tlc_get_does_not_need_level_exact() {
        let _gate = tla_intern::exclusive();
        let body = "\
---- MODULE IntTlcGet ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x < 2 /\\ x' = x + 1
Constraint == TLCSet(1, x) /\\ TLCGet(1) >= 0
====
";
        let tool = build_tool(
            "IntTlcGet",
            body,
            "INIT Init\nNEXT Next\nCONSTRAINT Constraint\n",
        );
        assert!(!tool.needs_level_exact());
    }

    #[test]
    fn level_tlc_get_in_constraint_needs_level_exact() {
        let _gate = tla_intern::exclusive();
        let body = "\
---- MODULE LevelConstraint ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x < 5 /\\ x' = x + 1
Constraint == TLCGet(\"level\") <= 2
====
";
        let tool = build_tool(
            "LevelConstraint",
            body,
            "INIT Init\nNEXT Next\nCONSTRAINT Constraint\n",
        );
        assert!(tool.needs_level_exact());
    }

    #[test]
    fn level_tlc_get_via_helper_needs_level_exact() {
        let _gate = tla_intern::exclusive();
        let body = "\
---- MODULE HelperLevel ----
EXTENDS Naturals, TLC
VARIABLE x
Depth == TLCGet(\"level\")
Within == Depth <= 2
Init == x = 0
Next == x < 5 /\\ x' = x + 1
====
";
        let tool = build_tool(
            "HelperLevel",
            body,
            "INIT Init\nNEXT Next\nCONSTRAINT Within\n",
        );
        assert!(tool.needs_level_exact());
    }

    #[test]
    fn dynamic_tlc_get_needs_level_exact() {
        let _gate = tla_intern::exclusive();
        let body = "\
---- MODULE DynamicTlcGet ----
EXTENDS Naturals, TLC
VARIABLE x
Key == \"level\"
Init == x = 0
Next == x < 5 /\\ x' = x + 1
Constraint == TLCGet(Key) <= 2
====
";
        let tool = build_tool(
            "DynamicTlcGet",
            body,
            "INIT Init\nNEXT Next\nCONSTRAINT Constraint\n",
        );
        assert!(tool.needs_level_exact());
    }
}
