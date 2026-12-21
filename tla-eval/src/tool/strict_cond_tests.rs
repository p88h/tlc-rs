use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::{Fp64, Value};

use crate::context::Context;
use crate::lock::lock;
use crate::obj::Obj;
use crate::opcode::eval_control;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::{StateFunctor, Tool};
use crate::values::LazyValue;

static SEQ: AtomicU64 = AtomicU64::new(0);

const SPEC: &str = "\
---- MODULE StrictCond ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x' = x
Op(p) == LET v == 10 \\div x IN <<p, v>> = <<1, 1>>
Plain == Op(1)
Loud == Op(Print(\"strict-cond-p\", 1))
Pair(b) == <<b, b>>
Fwd(a) == Pair(a)
Twice == Fwd(Print(\"strict-fwd\", x')) = <<0, 0>>
Pair2(a, b) == <<a, b>>
Order == Pair2(Print(\"order-a\", x'), Print(\"order-b\", 1)) = <<0, 1>>
====
";

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

fn load() -> (Tool, State) {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-strict-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("StrictCond.tla"), SPEC).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "StrictCond".to_string(),
        config_text:
            "INIT Init\nNEXT Next\nINVARIANT Plain\nINVARIANT Loud\nACTION_CONSTRAINT Twice\nACTION_CONSTRAINT Order\n"
                .to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let _ = std::fs::remove_dir_all(&dir);
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let state = init.0.pop().expect("one initial state");
    (tool, state)
}

fn op_parts(tool: &Tool) -> (Nid, Nid) {
    let pred = lock(&tool.spec).invariants[0].0.pred;
    let op = tool.sema.op_appl(pred).operator;
    let def = tool.sema.op_def(op);
    (def.params.as_deref().expect("params")[0], def.body)
}

#[test]
fn a_let_definition_is_strict_after_a_parameter_only_when_the_parameter_is_concrete() {
    let _gate = tla_intern::exclusive();
    let (tool, _) = load();
    let (param, let_node) = op_parts(&tool);
    let info = tool.info(let_node).expect("info");
    assert_eq!(info.let_strict_mask, 0);
    let cond = info.strict_if_concrete.as_deref().expect("condition");
    let bound = |value: Value| Context::empty().cons(param, Obj::Value(value));
    let lazy = LazyValue::new(&tool, let_node, Context::empty(), true);
    assert_eq!(cond.mask_in(&bound(Value::Int(1))), Some(1));
    assert_eq!(cond.mask_in(&bound(lazy)), None);
    assert_eq!(cond.mask_in(&Context::empty()), None);
}

#[test]
fn a_lazy_parameter_is_read_before_a_failing_let_definition() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let act = lock(&tool.spec).invariants[1].0.clone();
    tla_msg::sink::reset();
    let result = tool.eval(
        act.pred,
        &act.con,
        &state,
        Some(&state),
        eval_control::CLEAR,
    );
    assert!(result.is_err());
    let printed = tla_msg::sink::take();
    assert!(printed.iter().any(|line| line.contains("strict-cond-p")));
}

#[test]
fn a_forwarded_action_level_argument_is_read_at_each_read() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let body = lock(&tool.spec).action_constraints[0];
    tla_msg::sink::reset();
    let value = tool
        .eval(
            body,
            &Context::empty(),
            &state,
            Some(&state),
            eval_control::CLEAR,
        )
        .expect("eval");
    assert!(matches!(value, Value::Bool(true)), "{value:?}");
    let printed = tla_msg::sink::take();
    let reads = printed
        .iter()
        .filter(|line| line.contains("strict-fwd"))
        .count();
    assert_eq!(reads, 2);
}

#[test]
fn a_strict_argument_after_a_lazy_one_is_not_evaluated_first() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let body = lock(&tool.spec).action_constraints[1];
    tla_msg::sink::reset();
    let value = tool
        .eval(
            body,
            &Context::empty(),
            &state,
            Some(&state),
            eval_control::CLEAR,
        )
        .expect("eval");
    assert!(matches!(value, Value::Bool(true)), "{value:?}");
    let printed = tla_msg::sink::take();
    let first = |tag: &str| printed.iter().position(|line| line.contains(tag));
    assert!(first("order-a").expect("a") < first("order-b").expect("b"));
}
