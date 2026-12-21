use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tla_value::error::VResult;
use tla_value::Fp64;

use crate::action::Action;
use crate::lock::lock;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, StateFunctor, Tool};

static SEQ: AtomicU64 = AtomicU64::new(0);

const REPLAY: &str = "\
---- MODULE LazyShapeReplay ----
EXTENDS Naturals, Sequences
VARIABLES ks, lg
RECURSIVE Replay(_, _, _, _)
Replay(k, l, i, j) == IF i > j THEN k ELSE Replay(k \\cup {l[i]}, l, i + 1, j)
Wrap(a, b) == Replay(ks, lg, a, b)
Init == ks = {} /\\ lg = <<3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 3, 2, 3, 8, 4>>
Next == UNCHANGED <<ks, lg>>
Inv == LET r == Wrap(1, Len(lg)) IN {e \\in r : e >= 0} = r
====
";

const DEEP: &str = "\
---- MODULE LazyShapeDeep ----
EXTENDS Naturals
VARIABLES f, x
N == 8
Step(p) == LET v == f[p]
               w == v + f[(p % N) + 1]
           IN \\/ x' = v /\\ f' = [f EXCEPT ![p] = w % 5]
              \\/ x' = w /\\ f' = [f EXCEPT ![p] = v]
Init == f = [i \\in 1..N |-> i % 5] /\\ x = 0
Next == \\E p \\in 1..N : Step(p)
Inv == LET g == [i \\in 1..N |-> f[i] + 1] IN \\A i \\in 1..N : g[i] > 0
====
";

const PICK: &str = "\
---- MODULE LazyShapePick ----
EXTENDS Naturals, FiniteSets
VARIABLES f, x
N == 8
RECURSIVE Pick(_, _, _)
Pick(c, a, b) == IF c THEN a ELSE b
Step(p) == LET v == Pick(p > 4, f[p], f[1])
               w == v + Pick(x > 2, f[(p % N) + 1], p)
               s == {e \\in 1..N : Pick(e = p, TRUE, f[e] # v)}
           IN \\/ x' = w % 5 /\\ f' = [f EXCEPT ![p] = Cardinality(s) % 5]
              \\/ x' = v /\\ f' = [f EXCEPT ![p] = v]
Init == f = [i \\in 1..N |-> i % 5] /\\ x = 0
Next == \\E p \\in 1..N : Step(p)
Inv == \\A i \\in 1..N : Pick(i > 4, f[i], f[1] + 1) >= 0
====
";

const ACT: &str = "\
---- MODULE LazyShapeAct ----
EXTENDS Naturals
VARIABLES f, x
N == 8
Step(p) == LET v == f[p]
               w == (v + p) % 5
           IN /\\ p + v < 20
              /\\ \\/ x' = w /\\ f' = [f EXCEPT ![p] = w]
                 \\/ x' = v /\\ UNCHANGED f
Init == f = [i \\in 1..N |-> i % 5] /\\ x = 0
Next == \\E p \\in 1..N : Step(p)
Inv == x \\in 0..10
====
";

const CALL: &str = "\
---- MODULE StrictShapeCall ----
EXTENDS Naturals
VARIABLES x
Inner(q) == q + 1
Outer(p) == Inner(p) * 2
Add(a, b) == a + b
Init == x = 0
Next == x' = (x + 1) % 3
Inv == \\A i \\in 1..64 : Outer(i + x) > 0 /\\ Add(x, i) > 0
====
";

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

struct Count(u64);

impl NextStateFunctor for Count {
    fn add_next(&mut self, _: &State, _: &Action, _: Arc<StateMut>) -> VResult<()> {
        self.0 += 1;
        Ok(())
    }
}

fn load(name: &str, spec: &str) -> (Tool, State) {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-strict-shape-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join(format!("{name}.tla")), spec).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: name.to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT Inv\n".to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let _ = std::fs::remove_dir_all(&dir);
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let state = init.0.pop().expect("one initial state");
    (tool, state)
}

fn rounds() -> u64 {
    std::env::var("STRICT_SHAPE_ROUNDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(20_000)
}

fn measure(name: &str, spec: &str) {
    if std::env::var("STRICT_SHAPE_ONLY").is_ok_and(|only| !name.ends_with(&only)) {
        return;
    }
    let (tool, state) = load(name, spec);
    let inv = lock(&tool.spec).invariants[0].0.clone();
    let rounds = rounds();
    let start = Instant::now();
    for _ in 0..rounds {
        assert!(tool.is_valid_in(&inv, &state).expect("invariant"));
    }
    let inv_ns = start.elapsed().as_nanos() as f64 / rounds as f64;
    let start = Instant::now();
    let mut count = Count(0);
    for _ in 0..rounds {
        tool.get_next_states(&mut count, &state).expect("next");
    }
    let next_ns = start.elapsed().as_nanos() as f64 / rounds as f64;
    println!(
        "{name} invariant ns={inv_ns:.0} next ns={next_ns:.0} successors={}",
        count.0 / rounds
    );
}

#[test]
#[ignore]
fn micro_benchmark_strict_shapes() {
    let _gate = tla_intern::exclusive();
    for _ in 0..3 {
        measure("LazyShapeReplay", REPLAY);
        measure("LazyShapeDeep", DEEP);
        measure("LazyShapePick", PICK);
        measure("LazyShapeAct", ACT);
        measure("StrictShapeCall", CALL);
    }
}
