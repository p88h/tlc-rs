use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tla_sema::ast::{LET_IN_KIND, USER_DEFINED_OP_KIND};
use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::Fp64;

use crate::lock::lock;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::collect_substituted_ops;
use crate::tool::op_purity::OpPurity;
use crate::tool::{StateFunctor, Tool};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

fn build(name: &str, module: &str) -> Tool {
    build_with(name, module, "INIT Init\nNEXT Next\n")
}

fn build_with(name: &str, module: &str, config: &str) -> Tool {
    build_modules(name, &[(name, module)], config)
}

fn build_modules(name: &str, modules: &[(&str, &str)], config: &str) -> Tool {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-op-{name}-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    for (file, text) in modules {
        std::fs::write(dir.join(format!("{file}.tla")), text).expect("write spec");
    }
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: name.to_string(),
        config_text: config.to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let _ = std::fs::remove_dir_all(&dir);
    tool
}

fn op(tool: &Tool, name: &str) -> Nid {
    (0..tool.sema.node_count() as u32)
        .map(Nid)
        .find(|&node| {
            tool.sema.kind(node) == USER_DEFINED_OP_KIND && tool.sema.name(node).to_string() == name
        })
        .unwrap_or_else(|| panic!("operator {name}"))
}

fn strict(tool: &Tool, name: &str) -> bool {
    tool.info(op(tool, name))
        .expect("frozen table")
        .strict_params
        .is_some()
}

fn module(name: &str, defs: &str) -> String {
    format!(
        "---- MODULE {name} ----\nEXTENDS Naturals, TLC\nVARIABLE x\n{defs}\nInit == x = 0\nNext == x' = x\n===="
    )
}

#[test]
fn a_self_recursive_pure_operator_is_pure_and_gets_strict_params() {
    let _gate = tla_intern::exclusive();
    let defs = "RECURSIVE Sum(_, _)\nSum(s, i) == IF i = 0 THEN 0 ELSE s + Sum(s, i - 1)";
    let tool = build("SelfRec", &module("SelfRec", defs));
    let purity = OpPurity::build(&tool, &collect_substituted_ops(&tool.sema));
    assert!(purity.is_pure(op(&tool, "Sum")));
    assert!(strict(&tool, "Sum"));
}

#[test]
fn a_mutual_pure_pair_is_pure() {
    let _gate = tla_intern::exclusive();
    let defs = "RECURSIVE Even(_), Odd(_)\nEven(n) == IF n = 0 THEN TRUE ELSE Odd(n - 1)\nOdd(n) == IF n = 0 THEN FALSE ELSE Even(n - 1)";
    let tool = build("MutualPure", &module("MutualPure", defs));
    let purity = OpPurity::build(&tool, &collect_substituted_ops(&tool.sema));
    assert!(purity.is_pure(op(&tool, "Even")));
    assert!(purity.is_pure(op(&tool, "Odd")));
    assert!(strict(&tool, "Even"));
    assert!(strict(&tool, "Odd"));
}

#[test]
fn a_mutual_pair_with_print_is_impure() {
    let _gate = tla_intern::exclusive();
    let defs = "RECURSIVE Ping(_), Pong(_)\nPing(n) == IF n = 0 THEN 0 ELSE Pong(n - 1)\nPong(n) == Print(n, Ping(n))\nUser(n) == Ping(n) + 1";
    let tool = build("MutualPrint", &module("MutualPrint", defs));
    let purity = OpPurity::build(&tool, &collect_substituted_ops(&tool.sema));
    for name in ["Ping", "Pong", "User"] {
        assert!(!purity.is_pure(op(&tool, name)), "{name}");
        assert!(!strict(&tool, name), "{name}");
    }
}

#[test]
fn a_recursive_operator_whose_body_has_a_prime_is_impure() {
    let _gate = tla_intern::exclusive();
    let defs =
        "RECURSIVE Step(_)\nStep(n) == IF n = 0 THEN x' ELSE Step(n - 1)\nUser(n) == Step(n) + 1";
    let tool = build("PrimeRec", &module("PrimeRec", defs));
    let purity = OpPurity::build(&tool, &collect_substituted_ops(&tool.sema));
    for name in ["Step", "User"] {
        assert!(!purity.is_pure(op(&tool, name)), "{name}");
        assert!(!strict(&tool, name), "{name}");
    }
}

#[test]
fn an_operator_whose_body_has_action_composition_is_impure() {
    let _gate = tla_intern::exclusive();
    let defs = "Comp(a) == (a = 1) \\cdot (a = 2)\nUser(a) == Comp(a) /\\ a = 1";
    let tool = build("CdotOp", &module("CdotOp", defs));
    let purity = OpPurity::build(&tool, &collect_substituted_ops(&tool.sema));
    for name in ["Comp", "User"] {
        assert!(!purity.is_pure(op(&tool, name)), "{name}");
        assert!(!strict(&tool, name), "{name}");
    }
}

#[test]
fn a_caller_of_a_recursive_pure_operator_gets_strict_params() {
    let _gate = tla_intern::exclusive();
    let defs = "RECURSIVE Sum(_, _)\nSum(s, i) == IF i = 0 THEN 0 ELSE s + Sum(s, i - 1)\nTotal(k) == Sum(k, 3) + k";
    let tool = build("Caller", &module("Caller", defs));
    assert!(
        OpPurity::build(&tool, &collect_substituted_ops(&tool.sema)).is_pure(op(&tool, "Total"))
    );
    assert!(strict(&tool, "Total"));
}

#[test]
fn a_deep_call_chain_does_not_overflow_the_stack() {
    let _gate = tla_intern::exclusive();
    let mut defs = String::from("Op0(n) == n");
    for k in 1..10_000 {
        defs.push_str(&format!("\nOp{k}(n) == Op{}(n) + 1", k - 1));
    }
    let tool = build("DeepChain", &module("DeepChain", &defs));
    let purity = OpPurity::build(&tool, &collect_substituted_ops(&tool.sema));
    assert!(purity.is_pure(op(&tool, "Op9999")));
    assert!(strict(&tool, "Op9999"));
}

fn pure(tool: &Tool, name: &str) -> bool {
    OpPurity::build(tool, &collect_substituted_ops(&tool.sema)).is_pure(op(tool, name))
}

#[test]
fn a_higher_order_parameter_is_not_a_pure_leaf() {
    let _gate = tla_intern::exclusive();
    let text = "---- MODULE HoParam ----\nEXTENDS Naturals\nVARIABLES x, y\nRECURSIVE Zero(_)\nZero(n) == IF n = 0 THEN 0 ELSE Zero(n - 1)\nPrimeArg(z) == z'\nHO(F(_)) == LET Inner(v) == F(v) + Zero(1) IN Inner(x)\nInit == x = 0 /\\ y = 0\nNext == x = 0 /\\ x' = 1 /\\ y' = HO(PrimeArg)\n====";
    let tool = build("HoParam", text);
    assert!(pure(&tool, "Zero"));
    for name in ["HO", "Inner"] {
        assert!(!pure(&tool, name), "{name}");
        assert!(!strict(&tool, name), "{name}");
    }
}

#[test]
fn a_substituted_constant_or_variable_is_not_a_pure_leaf() {
    let _gate = tla_intern::exclusive();
    let inner = "---- MODULE SubLeaf ----\nEXTENDS Naturals\nCONSTANTS N, F(_)\nVARIABLE v\nUseN(a) == <<N, a>>\nUseV(a) == <<v, a>>\nUseF(a) == <<a, F(a)>>\n====";
    let outer = "---- MODULE SubOuter ----\nEXTENDS Naturals, TLC\nVARIABLE x\nId(k) == k\nI == INSTANCE SubLeaf WITH N <- PrintT(1), v <- x, F <- Id\nInit == x = 0\nNext == x' = x\n====";
    let tool = build_modules(
        "SubOuter",
        &[("SubLeaf", inner), ("SubOuter", outer)],
        "INIT Init\nNEXT Next\n",
    );
    for name in ["UseN", "UseV", "UseF"] {
        assert!(!pure(&tool, name), "{name}");
        assert!(!strict(&tool, name), "{name}");
    }
}

#[test]
fn an_overridden_operator_is_not_pure() {
    let _gate = tla_intern::exclusive();
    let defs = "OvTarget(v) == v\nKeep(v) == v";
    let config = "INIT Init\nNEXT Next\nCONSTANT OvTarget <- PrintT\n";
    let tool = build_with("OvPure", &module("OvPure", defs), config);
    assert!(pure(&tool, "Keep"));
    for name in ["OvTarget", "Print", "PrintT", "RandomElement", "TLCEval"] {
        assert!(!pure(&tool, name), "{name}");
    }
}

fn let_pure_mask(tool: &Tool, def_name: &str) -> u64 {
    let node = (0..tool.sema.node_count() as u32)
        .map(Nid)
        .find(|&node| {
            tool.sema.kind(node) == LET_IN_KIND
                && matches!(&tool.sema.node(node).data, Data::LetIn(let_in)
                    if let_in.op_defs.iter().any(|&d| tool.sema.name(d).to_string() == def_name))
        })
        .unwrap_or_else(|| panic!("LET {def_name}"));
    tool.info(node).expect("frozen table").let_pure_mask
}

#[test]
fn let_masks_keep_the_depth_bounded_callee_walk() {
    let _gate = tla_intern::exclusive();
    let text = "---- MODULE LetWalk ----\nEXTENDS Naturals\nVARIABLE x\nRECURSIVE Sum(_, _)\nSum(s, i) == IF i = 0 THEN 0 ELSE s + Sum(s, i - 1)\nDouble(k) == k + k\nInit == x = 0\nNext == LET u == Sum(x, 2) = 4 IN LET v == Double(x) IN x' = IF u THEN v ELSE 1\n====";
    let tool = build("LetWalk", text);
    assert!(strict(&tool, "Sum"));
    assert_eq!(let_pure_mask(&tool, "u"), 0);
    assert_ne!(let_pure_mask(&tool, "v"), 0);
}

#[test]
#[ignore]
fn bench_a_recursive_sum_in_an_invariant() {
    let _gate = tla_intern::exclusive();
    let text = "---- MODULE SumBench ----\nEXTENDS Naturals\nVARIABLE x\nRECURSIVE Sum(_, _)\nSum(s, i) == IF i = 0 THEN 0 ELSE s + Sum(s, i - 1)\nInit == x \\in 0..999\nNext == x' = x\nInv == Sum(x, 24) >= 0\n====";
    let tool = build_with("SumBench", text, "INIT Init\nNEXT Next\nINVARIANT Inv\n");
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let invariant = lock(&tool.spec).invariants[0].0.clone();
    let empty = tool.empty_state();
    let rounds = 200;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        for state in &init.0 {
            assert!(tool.is_valid(&invariant, state, &empty).expect("inv"));
        }
    }
    let elapsed = started.elapsed();
    let evaluations = rounds * init.0.len();
    eprintln!(
        "recursive Sum invariant: strict={} evaluations={evaluations} total={elapsed:?} per_eval_ns={}",
        strict(&tool, "Sum"),
        elapsed.as_nanos() / evaluations as u128
    );
}

fn strict_mask(tool: &Tool, name: &str) -> Option<u8> {
    tool.info(op(tool, name))
        .expect("frozen table")
        .strict_params
        .map(|(_, _, mask)| mask)
}

fn concrete_mask(tool: &Tool, name: &str) -> Option<u64> {
    tool.info(op(tool, name))
        .expect("frozen table")
        .strict_if_concrete
        .as_deref()
        .map(|cond| cond.mask())
}

#[test]
fn a_parameter_of_an_enclosing_operator_ends_the_strict_prefix() {
    let _gate = tla_intern::exclusive();
    let defs = "RECURSIVE Rc(_)\nRc(n) == IF n = 0 THEN 0 ELSE Rc(n - 1)\nOuter(p) == LET OutQ(a) == <<p, a, Rc(a)>> IN OutQ(1)\nInner(p) == LET InS(a) == <<a, p, Rc(a)>> IN InS(1)\nFlat(p) == LET FlatF(a) == <<p, a>> IN FlatF(1)\nTop(a) == <<x, a>>";
    let tool = build("OuterParam", &module("OuterParam", defs));
    assert_eq!(strict_mask(&tool, "OutQ"), Some(0));
    assert_eq!(concrete_mask(&tool, "OutQ"), Some(1));
    assert_eq!(strict_mask(&tool, "InS"), Some(1));
    assert_eq!(concrete_mask(&tool, "InS"), None);
    assert_eq!(strict_mask(&tool, "FlatF"), Some(0));
    assert_eq!(concrete_mask(&tool, "FlatF"), Some(1));
    assert_eq!(strict_mask(&tool, "Top"), Some(1));
}

#[test]
fn a_recursive_operator_keeps_the_strict_prefix_order() {
    let _gate = tla_intern::exclusive();
    let defs = "RECURSIVE R(_, _)\nR(a, b) == IF <<b, a>> = <<0, 0>> THEN 0 ELSE R(0, 0)\nS(a, b) == IF b = 0 THEN R(a, b) ELSE a";
    let tool = build("RecOrder", &module("RecOrder", defs));
    assert!(pure(&tool, "R"));
    assert_eq!(strict_mask(&tool, "R"), Some(2));
    assert_eq!(strict_mask(&tool, "S"), Some(2));
}
