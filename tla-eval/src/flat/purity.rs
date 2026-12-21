use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use super::cx::Cx;
use super::fold::is_foldable_value;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::call_scc::CallScc;
use crate::tool::ToolInner;
use crate::values::MethodValue;

pub(super) struct FoldPurity {
    scc: CallScc,
}

impl FoldPurity {
    pub(super) fn build(tool: &ToolInner, substituted: &HashSet<Nid>) -> FoldPurity {
        let scc = CallScc::build(tool, |op, callees| {
            !substituted.contains(&op) && resolve_op_purity(tool, substituted, op, callees)
        });
        FoldPurity { scc }
    }

    pub(super) fn is_pure(&self, op: Nid) -> bool {
        self.scc.is_pure(op)
    }
}

impl Cx<'_> {
    pub fn impure(&self, node: Nid) -> bool {
        let mut callees = Vec::new();
        let ok = walk_expr(self.tool, &self.substituted, node, &mut callees);
        !ok || callees.iter().any(|&callee| !self.purity.is_pure(callee))
    }
}

fn resolve_op_purity(
    tool: &ToolInner,
    substituted: &HashSet<Nid>,
    op: Nid,
    callees: &mut Vec<Nid>,
) -> bool {
    if let Some((module, name)) = std_method_of(tool, op) {
        return pure_method(&module, &name);
    }
    match tool.lookup(op, &Context::empty(), false) {
        Obj::Value(val) => {
            MethodValue::of(&val).is_none()
                && (is_foldable_value(&val) || crate::values::SetPredValue::of(&val).is_some())
                && walk_expr(tool, substituted, tool.sema.op_def(op).body, callees)
        }
        Obj::Node(target) if target != op => {
            !substituted.contains(&target) && tool.sema.kind(target) == USER_DEFINED_OP_KIND && {
                callees.push(target);
                true
            }
        }
        Obj::Node(_) => {
            let body = tool.sema.op_def(op).body;
            walk_expr(tool, substituted, body, callees)
        }
    }
}

fn check_op_ref(
    tool: &ToolInner,
    substituted: &HashSet<Nid>,
    op: Nid,
    callees: &mut Vec<Nid>,
) -> bool {
    if op.is_null() || substituted.contains(&op) {
        return false;
    }
    match tool.sema.kind(op) {
        FORMAL_PARAM_KIND => tool.sema.arity(op) == 0,
        CONSTANT_DECL_KIND => {
            if tool.sema.arity(op) != 0 {
                return false;
            }
            if let Some((module, name)) = std_method_of(tool, op) {
                return pure_method(&module, &name);
            }
            match tool.lookup(op, &Context::empty(), false) {
                Obj::Value(val) => MethodValue::of(&val).is_none() && is_foldable_value(&val),
                Obj::Node(target) if target != op => {
                    !substituted.contains(&target)
                        && tool.sema.kind(target) == USER_DEFINED_OP_KIND
                        && {
                            callees.push(target);
                            true
                        }
                }
                Obj::Node(_) => false,
            }
        }
        BUILT_IN_KIND => !is_impure_opcode(tool.op_code_of(op)),
        USER_DEFINED_OP_KIND => {
            if let Some((module, name)) = std_method_of(tool, op) {
                return pure_method(&module, &name);
            }
            match tool.lookup(op, &Context::empty(), false) {
                Obj::Value(val) => {
                    MethodValue::of(&val).is_none()
                        && (is_foldable_value(&val)
                            || crate::values::SetPredValue::of(&val).is_some())
                        && {
                            callees.push(op);
                            true
                        }
                }
                Obj::Node(target) => {
                    !substituted.contains(&target)
                        && tool.sema.kind(target) == USER_DEFINED_OP_KIND
                        && {
                            callees.push(target);
                            true
                        }
                }
            }
        }
        _ => false,
    }
}

fn walk_expr(
    tool: &ToolInner,
    substituted: &HashSet<Nid>,
    root: Nid,
    callees: &mut Vec<Nid>,
) -> bool {
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        if node.is_null() {
            continue;
        }
        match &tool.sema.node(node).data {
            Data::Numeral(_) | Data::Decimal(_) | Data::Str { .. } | Data::At { .. } => {}
            Data::Label(label) => work.push(label.body),
            Data::LetIn(let_in) => {
                if !let_in.insts.is_empty() {
                    return false;
                }
                work.push(let_in.body);
                for &def in &let_in.op_defs {
                    work.push(tool.sema.op_def(def).body);
                }
            }
            Data::OpArg(arg) => {
                if !check_op_ref(tool, substituted, arg.op, callees) {
                    return false;
                }
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                work.push(subst.body);
                for item in &subst.substs {
                    work.push(item.expr);
                }
            }
            Data::OpAppl(appl) => {
                let opcode = tool.op_code_of(appl.operator);
                if is_impure_opcode(opcode) {
                    return false;
                }
                if opcode == 0 && !check_op_ref(tool, substituted, appl.operator, callees) {
                    return false;
                }
                work.extend(appl.operands.iter().copied());
                work.extend(appl.ranges.iter().copied());
            }
            _ => return false,
        }
    }
    true
}

fn is_impure_opcode(opcode: i32) -> bool {
    matches!(
        opcode,
        OPCODE_PRIME
            | OPCODE_UNCHANGED
            | OPCODE_ENABLED
            | OPCODE_AA
            | OPCODE_SA
            | OPCODE_CDOT
            | OPCODE_SF
            | OPCODE_WF
            | OPCODE_TE
            | OPCODE_TF
            | OPCODE_LEADTO
            | OPCODE_ARROW
            | OPCODE_BOX
            | OPCODE_DIAMOND
    )
}

fn std_method_of(tool: &ToolInner, op: Nid) -> Option<(String, String)> {
    let Obj::Value(value) = tool.lookup(op, &Context::empty(), false) else {
        return None;
    };
    let method = MethodValue::of(&value)?;
    let rest = &method.signature[method.signature.find("tlc2.module.")? + 12..];
    let (module, tail) = rest.split_once('.')?;
    let name = tail.split('(').next()?;
    Some((module.to_string(), name.to_string()))
}

fn pure_method(module: &str, name: &str) -> bool {
    match module {
        "Naturals" | "Integers" | "Sequences" | "FiniteSets" | "Bags" => true,
        "TLC" => !matches!(
            name,
            "Print"
                | "PrintT"
                | "Assert"
                | "TLCGet"
                | "TLCSet"
                | "JavaTime"
                | "RandomElement"
                | "TLCEval"
                | "Trace"
                | "TLCDefer"
                | "Any"
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tla_value::Fp64;

    use super::*;
    use crate::spec::{construct, SpecSource};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn load(name: &str, module: &str, cfg: &str) -> crate::tool::Tool {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tlcrs-fp-{name}-{}-{id}", std::process::id()));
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

    fn expr_is_pure(tool: &ToolInner, purity: &FoldPurity, name: &str) -> bool {
        let op = op_id(tool, name);
        purity.is_pure(op)
    }

    #[test]
    fn detects_impure_op_arg_subst_in_override_cdot_and_ho_param() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldImpure ----
EXTENDS Naturals, Sequences, TLC
VARIABLE x
Imp(v) == PrintT(v)
CallArg == SelectSeq(<<1, 2>>, Imp)
CallPrintArg == SelectSeq(<<1, 2>>, PrintT)
CdotOp == (x = 0) \cdot (x = 1)
HO(F(_)) == F(1)
OvTarget(v) == v
OvCaller == OvTarget(1)
Init == x = 0
Next == x' = x
====
"#;
        let cfg = "INIT Init\nNEXT Next\nCONSTANT OvTarget <- PrintT\n";
        let tool = load("FoldImpure", spec, cfg);
        let purity = FoldPurity::build(&tool, &HashSet::new());
        assert!(!expr_is_pure(&tool, &purity, "Imp"));
        assert!(!expr_is_pure(&tool, &purity, "CallArg"));
        assert!(!expr_is_pure(&tool, &purity, "CallPrintArg"));
        assert!(!expr_is_pure(&tool, &purity, "CdotOp"));
        assert!(!expr_is_pure(&tool, &purity, "HO"));
        assert!(!expr_is_pure(&tool, &purity, "OvTarget"));
        assert!(!expr_is_pure(&tool, &purity, "OvCaller"));

        let inner_spec =
            "---- MODULE Inner ----\nEXTENDS Naturals\nCONSTANT c\nUse == IF c THEN 1 ELSE 2\n====\n";
        let outer_spec =
            "---- MODULE Outer ----\nEXTENDS Naturals, TLC\nVARIABLE x\nI == INSTANCE Inner WITH c <- PrintT(1)\nCall == I!Use\nInit == x = 0\nNext == x' = x\n====\n";
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tlcrs-fp-sub-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("Inner.tla"), inner_spec).expect("write inner");
        std::fs::write(dir.join("Outer.tla"), outer_spec).expect("write outer");
        let tool2 = construct(
            &SpecSource {
                spec_dir: dir.clone(),
                root_name: "Outer".to_string(),
                config_text: "INIT Init\nNEXT Next\n".to_string(),
                standard_modules: None,
            },
            Fp64::from_index(0).expect("fp64"),
        )
        .expect("construct outer");
        let _ = std::fs::remove_dir_all(&dir);
        let purity2 = FoldPurity::build(&tool2, &HashSet::new());
        assert!(!expr_is_pure(&tool2, &purity2, "Call"));

        let const_spec = r#"---- MODULE FoldConstOv ----
EXTENDS Naturals, TLC
CONSTANT C, D
VARIABLE x
Imp0 == PrintT(1)
UseC == C
UseD == D
Init == x = 0
Next == x' = x
====
"#;
        let const_cfg = "INIT Init\nNEXT Next\nCONSTANT C <- JavaTime\nCONSTANT D <- Imp0\n";
        let tool3 = load("FoldConstOv", const_spec, const_cfg);
        let purity3 = FoldPurity::build(&tool3, &HashSet::new());
        assert!(!expr_is_pure(&tool3, &purity3, "UseC"));
        assert!(!expr_is_pure(&tool3, &purity3, "UseD"));
    }

    #[test]
    fn preserves_recursive_pure_bags_and_pure_tlc_helpers() {
        let _gate = tla_intern::exclusive();
        let spec = r#"---- MODULE FoldPure ----
EXTENDS Naturals, Bags, TLC
VARIABLE x
RECURSIVE Zero(_)
Zero(n) == IF n = 0 THEN 0 ELSE Zero(n - 1)
PureBag == BagToSet(SetToBag({1, 2}))
PureMap == (1 :> 2) @@ (3 :> 4)
NoVal == CHOOSE v : v \notin {1, 2}
Init == x = 0
Next == x' = x
====
"#;
        let tool = load("FoldPure", spec, "INIT Init\nNEXT Next\n");
        let purity = FoldPurity::build(&tool, &HashSet::new());
        assert!(expr_is_pure(&tool, &purity, "Zero"));
        assert!(expr_is_pure(&tool, &purity, "PureBag"));
        assert!(expr_is_pure(&tool, &purity, "PureMap"));
        assert!(expr_is_pure(&tool, &purity, "NoVal"));
    }

    #[test]
    fn handles_deep_user_operator_chain_without_overflow() {
        let _gate = tla_intern::exclusive();
        let mut src = String::from("---- MODULE FoldDeep ----\nEXTENDS Naturals\nVARIABLE x\n");
        src.push_str("O0 == 1\n");
        for i in 1..=500 {
            src.push_str(&format!("O{i} == O{} + 0\n", i - 1));
        }
        src.push_str("Init == x = 0\nNext == x' = x\n====\n");
        let tool = load("FoldDeep", &src, "INIT Init\nNEXT Next\n");
        let purity = FoldPurity::build(&tool, &HashSet::new());
        assert!(expr_is_pure(&tool, &purity, "O500"));
    }
}
