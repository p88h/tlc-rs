use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use tla_value::error::VResult;
use tla_value::{ExtValue, Fp64, Value};

use crate::lock::lock;
use crate::opcode::eval_control;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::{StateFunctor, Tool};
use crate::values::FcnLambdaValue;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

const SPEC: &str = "\
---- MODULE RecFcn ----
EXTENDS Naturals
VARIABLE x
Init == x = 5
Next == x' = x
F == LET f[i \\in 0..x] == IF i = 0 THEN 0 ELSE f[i-1] + i IN f
G == LET f[i \\in 0..x] == IF i = 0 THEN 0 ELSE f[i-1] + i IN [f EXCEPT ![3] = 100]
H == LET f[i \\in 0..x] == [j \\in {i} |-> IF i = 0 THEN 0 ELSE f[i-1][i-1] + i] IN f
====
";

fn load() -> (Tool, State) {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-rfs-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("RecFcn.tla"), SPEC).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "RecFcn".to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT F\nINVARIANT G\nINVARIANT H\n".to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let _ = std::fs::remove_dir_all(&dir);
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let state = init.0.pop().expect("one initial state");
    (tool, state)
}

fn eval_def(tool: &Tool, state: &State, idx: usize) -> Value {
    let act = lock(&tool.spec).invariants[idx].0.clone();
    let value = tool
        .eval(act.pred, &act.con, state, None, eval_control::CLEAR)
        .expect("eval");
    assert!(
        FcnLambdaValue::of(&value).is_some(),
        "lazy function expected"
    );
    value
}

fn weak(value: &Value) -> Weak<Box<dyn ExtValue>> {
    match value {
        Value::Ext(ext) => Arc::downgrade(ext),
        _ => panic!("extension value expected"),
    }
}

fn int(value: VResult<Value>) -> i32 {
    match value.expect("value") {
        Value::Int(n) => n,
        other => panic!("integer expected, got {other:?}"),
    }
}

fn at(fcn: &Value, arg: i32) -> i32 {
    int(fcn.apply_with(&Value::Int(arg), eval_control::CLEAR))
}

#[test]
fn recursive_function_value_is_freed_after_apply_and_enumeration() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let fval = eval_def(&tool, &state, 0);
    let probe = weak(&fval);
    assert_eq!(at(&fval, 5), 15);
    let rcd = fval.to_fcn_rcd().expect("enumerate").expect("function");
    assert_eq!(rcd.size().expect("size"), 6);
    let fp64 = Fp64::from_index(0).expect("fp64");
    let fp = fval.fingerprint(&fp64, 0).expect("fingerprint");
    assert_eq!(fp, rcd.fingerprint(&fp64, 0).expect("fingerprint"));
    assert!(fval.equals(&rcd).expect("equals"));
    drop(rcd);
    drop(fval);
    assert!(probe.upgrade().is_none(), "recursive function value leaked");
}

#[test]
fn recursion_through_except_copy_reads_the_original_function() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let gval = eval_def(&tool, &state, 1);
    let probe = weak(&gval);
    assert!(lock(&FcnLambdaValue::of(&gval).expect("lambda").fcn_rcd).is_none());
    assert_eq!(at(&gval, 3), 100);
    assert_eq!(at(&gval, 4), 10);
    assert_eq!(at(&gval, 5), 15);
    let rcd = gval.to_fcn_rcd().expect("enumerate").expect("function");
    let expect = [0, 1, 3, 100, 10, 15];
    for (i, want) in expect.iter().enumerate() {
        assert_eq!(at(&rcd, i as i32), *want);
    }
    drop(rcd);
    drop(gval);
    assert!(probe.upgrade().is_none(), "EXCEPT copy leaked");
}

#[test]
fn enumerated_values_that_capture_the_function_do_not_keep_it_alive() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let hval = eval_def(&tool, &state, 2);
    let probe = weak(&hval);
    let five = hval
        .apply_with(&Value::Int(5), eval_control::CLEAR)
        .expect("apply");
    assert_eq!(at(&five, 5), 15);
    let rcd = hval.to_fcn_rcd().expect("enumerate").expect("function");
    let four = rcd
        .apply_with(&Value::Int(4), eval_control::CLEAR)
        .expect("apply");
    assert_eq!(at(&four, 4), 10);
    drop((five, four, rcd));
    drop(hval);
    assert!(
        probe.upgrade().is_none(),
        "enumerated values keep the function alive"
    );
}
