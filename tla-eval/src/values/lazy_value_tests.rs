use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Instant;

use tla_value::error::VResult;
use tla_value::{Fp64, Value};

use tla_sema::graph::{Data, Nid};

use crate::context::Context;
use crate::lock::{lock, Spin};
use crate::obj::Obj;
use crate::opcode::eval_control;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::{StateFunctor, Tool};
use crate::values::LazyValue;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

const SPEC: &str = "\
---- MODULE LazyCell ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x' = x
P == LET a == Print(\"lazy-p\", x + 1) IN a + a + a = 3
Q == LET a == Print(\"lazy-q\", {x + 2}) IN (a \\cup a) \\ a = {}
R == LET a == Print(\"lazy-r\", x + 1) IN a + a = 2
S == LET b == x + 6 IN b = 6
====
";

fn load() -> (Tool, State) {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-lazy-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("LazyCell.tla"), SPEC).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "LazyCell".to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT P\nINVARIANT Q\nINVARIANT R\nINVARIANT S\n"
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

fn lazy_of(tool: &Tool, cachable: bool) -> Value {
    let pred = lock(&tool.spec).invariants[0].0.pred;
    LazyValue::new(tool, pred, Context::empty(), cachable)
}

fn int(value: Option<&Value>) -> Option<i32> {
    match value {
        Some(Value::Int(n)) => Some(*n),
        None => None,
        Some(other) => panic!("integer expected, got {other:?}"),
    }
}

fn prints(tool: &Tool, state: &State, idx: usize, next: bool, tag: &str) -> usize {
    let act = lock(&tool.spec).invariants[idx].0.clone();
    tla_msg::sink::reset();
    let s1 = if next { Some(state) } else { None };
    let value = tool
        .eval(act.pred, &act.con, state, s1, eval_control::CLEAR)
        .expect("eval");
    assert!(matches!(value, Value::Bool(true)), "{value:?}");
    tla_msg::sink::take()
        .iter()
        .filter(|line| line.contains(tag))
        .count()
}

#[test]
fn an_uncachable_lazy_value_does_not_store_a_value() {
    let _gate = tla_intern::exclusive();
    let (tool, _) = load();
    let value = lazy_of(&tool, false);
    let lazy = LazyValue::of(&value).expect("lazy");
    assert!(lazy.is_uncachable());
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        lazy.set_value(Value::Int(1))
    }));
    assert!(refused.is_err());
    assert!(!lazy.has_cached_value());
    assert_eq!(int(lazy.cached()), None);
    assert_eq!(int(lazy.get_value().as_ref()), None);
}

#[test]
fn a_cachable_lazy_value_stores_the_first_value_once() {
    let _gate = tla_intern::exclusive();
    let (tool, _) = load();
    let value = lazy_of(&tool, true);
    let lazy = LazyValue::of(&value).expect("lazy");
    assert!(!lazy.is_uncachable());
    assert!(!lazy.has_cached_value());
    lazy.set_value(Value::Int(7));
    assert!(lazy.has_cached_value());
    assert_eq!(int(lazy.cached()), Some(7));
    lazy.set_value(Value::Int(8));
    assert_eq!(int(lazy.get_value().as_ref()), Some(7));
}

#[test]
fn concurrent_first_readers_share_one_stored_value() {
    let _gate = tla_intern::exclusive();
    let (tool, _) = load();
    for _ in 0..50 {
        let value = lazy_of(&tool, true);
        let barrier = Barrier::new(8);
        let seen: Vec<(bool, Value)> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let (value, barrier) = (&value, &barrier);
                    scope.spawn(move || {
                        let lazy = LazyValue::of(value).expect("lazy");
                        barrier.wait();
                        let missed = lazy.cached().is_none();
                        if missed {
                            lazy.set_value(Value::Int(i));
                        }
                        (missed, lazy.get_value().expect("stored"))
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("join"))
                .collect()
        });
        let stored = LazyValue::of(&value).and_then(LazyValue::get_value);
        assert!(seen.iter().any(|(missed, _)| *missed));
        assert!(seen
            .iter()
            .all(|(_, got)| int(Some(got)) == int(stored.as_ref())));
    }
}

#[test]
fn print_in_a_lazy_value_runs_as_often_as_before() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    assert_eq!(prints(&tool, &state, 0, true, "lazy-p"), 1);
    assert_eq!(prints(&tool, &state, 0, false, "lazy-p"), 3);
    assert_eq!(prints(&tool, &state, 1, true, "lazy-q"), 1);
    assert_eq!(prints(&tool, &state, 1, false, "lazy-q"), 3);
    assert_eq!(prints(&tool, &state, 2, true, "lazy-r"), 1);
    assert_eq!(prints(&tool, &state, 2, false, "lazy-r"), 2);
}

fn stale_binding(tool: &Tool, stale: i32) -> (Nid, Context) {
    let pred = lock(&tool.spec).invariants[3].0.pred;
    let Data::LetIn(let_in) = &tool.sema.node(pred).data else {
        panic!("LET expected")
    };
    let b = let_in.op_defs[0];
    let value = LazyValue::new(tool, tool.sema.op_def(b).body, Context::empty(), true);
    LazyValue::of(&value)
        .expect("lazy")
        .set_value(Value::Int(stale));
    (let_in.body, Context::empty().cons(b, Obj::Value(value)))
}

#[test]
fn a_cached_lazy_value_is_lent_only_on_the_eval_lazy_hit_condition() {
    let _gate = tla_intern::exclusive();
    let (tool, state) = load();
    let (body, con) = stale_binding(&tool, 100);
    let eval = |s1: Option<&State>, control: i32| match tool
        .eval(body, &con, &state, s1, control)
        .expect("eval")
    {
        Value::Bool(b) => b,
        other => panic!("boolean expected, got {other:?}"),
    };
    assert!(!eval(Some(&state), eval_control::CLEAR));
    assert!(eval(None, eval_control::CLEAR));
    assert!(eval(Some(&state), eval_control::ENABLED));
    assert!(!eval(Some(&state), eval_control::CLEAR));
}

#[test]
fn a_cached_lazy_value_is_not_unwrapped_for_non_strict_arguments_under_enabled() {
    let _gate = tla_intern::exclusive();
    let spec = "\
---- MODULE LazyBorrowEnabled ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x' = x
MakeFcn(p) == [g \\in [1..1 -> 1..1] |-> p]
InvPrint ==
    LET a == Print(\"lazy-en\", x + 1)
    IN /\\ a = 1
       /\\ \\E f \\in {MakeFcn(a)} :
              ENABLED (IF f[[i \\in 1..1 |-> 1]] = 1 THEN x' = x ELSE FALSE)
InvState ==
    LET a == TLCGet(1)
    IN /\\ TLCSet(1, 10)
       /\\ a = 10
       /\\ \\E f \\in {MakeFcn(a)} :
              /\\ TLCSet(1, 20)
              /\\ ENABLED (IF f[[i \\in 1..1 |-> 1]] = 20 THEN x' = x ELSE FALSE)
====
";
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-lazy-en-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("LazyBorrowEnabled.tla"), spec).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "LazyBorrowEnabled".to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT InvPrint\nINVARIANT InvState\n".to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let _ = std::fs::remove_dir_all(&dir);
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let state = init.0.pop().expect("one initial state");
    assert_eq!(prints(&tool, &state, 0, true, "lazy-en"), 2);
    let inv_state = lock(&tool.spec).invariants[1].0.clone();
    crate::modules::install_checker();
    let result = tool.eval(
        inv_state.pred,
        &inv_state.con,
        &state,
        Some(&state),
        eval_control::CLEAR,
    );
    crate::modules::remove_checker();
    let value = result.expect("eval InvState");
    assert!(matches!(value, Value::Bool(true)), "{value:?}");
}

fn bench(label: &str, threads: usize, reads: u64, read: impl Fn() -> bool + Sync) {
    let start = Instant::now();
    let hits: u64 = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let read = &read;
                scope.spawn(move || (0..reads).filter(|_| read()).count() as u64)
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("join")).sum()
    });
    let total = reads * threads as u64;
    assert_eq!(hits, total);
    let ns = start.elapsed().as_nanos() as f64 / reads as f64;
    println!("{label} threads={threads} reads/thread={reads} ns/read={ns:.2}");
}

#[test]
#[ignore]
fn micro_benchmark_cache_hit_reads() {
    let _gate = tla_intern::exclusive();
    let (tool, _) = load();
    let value = lazy_of(&tool, true);
    let lazy = LazyValue::of(&value).expect("lazy");
    lazy.set_value(Value::Int(1));
    let old = Spin::new(Some(Value::Int(1)));
    let reads: u64 = std::env::var("LAZY_BENCH_READS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(20_000_000);
    for threads in [1, 8] {
        bench("spin-cell", threads, reads, || {
            matches!(std::hint::black_box(&*lock(&old)), Some(Value::Int(1)))
        });
        bench("once-lock", threads, reads, || {
            !lazy.is_uncachable()
                && matches!(std::hint::black_box(lazy.cached()), Some(Value::Int(1)))
        });
    }
}
