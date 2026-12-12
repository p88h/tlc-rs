use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tla_value::error::VResult;
use tla_value::Fp64;

use crate::action::Action;
use crate::lock::lock;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, StateFunctor};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

impl NextStateFunctor for Collect {
    fn add_next(
        &mut self,
        _current: &State,
        _action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.0.push(State::Mut(successor));
        Ok(())
    }
}

fn run_spec(name: &str, files: &[(&str, &str)], cfg: &str) -> crate::tool::Tool {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-cf-{name}-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    for (fname, body) in files {
        std::fs::write(dir.join(fname), body).expect("write spec");
    }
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
fn const_fold_evaluates_closed_sets_and_respects_instance_substitutions() {
    let _gate = tla_intern::exclusive();
    let inner = "\
---- MODULE Inner ----
EXTENDS Naturals
CONSTANT C
S == {<<p, \"E0\">> : p \\in C}
F == {x \\in 1..5 : x > 2}
U == UNION {{1, 2}, {2, 3}}
====
";
    let main = "\
---- MODULE Main ----
EXTENDS Naturals, FiniteSets
I1 == INSTANCE Inner WITH C <- {1, 2}
I2 == INSTANCE Inner WITH C <- {3, 4, 5}
VARIABLE x
Init == x = 0
Next == x' = x
Inv ==
  /\\ I1!S = {<<1, \"E0\">>, <<2, \"E0\">>}
  /\\ I2!S = {<<3, \"E0\">>, <<4, \"E0\">>, <<5, \"E0\">>}
  /\\ I1!F = {3, 4, 5}
  /\\ I1!U = {1, 2, 3}
  /\\ ({1, 2} \\cup {2, 3}) = {1, 2, 3}
  /\\ ({1, 2} \\subseteq {1, 2, 3})
  /\\ ~({1, 4} \\subseteq {1, 2, 3})
====
";
    let tool = run_spec(
        "Main",
        &[("Inner.tla", inner), ("Main.tla", main)],
        "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    );
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    assert_eq!(init.0.len(), 1);
    let invs = lock(&tool.spec).invariants.clone();
    let empty = tool.empty_state();
    assert!(tool.is_valid(&invs[0].0, &init.0[0], &empty).expect("inv"));
}

#[test]
fn const_fold_rejects_huge_sets_and_preserves_unnormalized_interval_set_error() {
    let _gate = tla_intern::exclusive();
    let main = "\
---- MODULE HugeAndErr ----
EXTENDS Naturals
VARIABLE x
Big == {k \\in 1..1000000 : k > 999999}
Init == x = 1
Next == x' = x
Inv == x \\in {1..2}
====
";
    let tool = run_spec(
        "HugeAndErr",
        &[("HugeAndErr.tla", main)],
        "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    );
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let invs = lock(&tool.spec).invariants.clone();
    let empty = tool.empty_state();
    let err = tool
        .is_valid(&invs[0].0, &init.0[0], &empty)
        .expect_err("type error expected");
    assert!(
        err.message
            .contains("Attempted to check equality of the set"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn const_fold_does_not_fold_impure_tlc_print_set() {
    let _gate = tla_intern::exclusive();
    let main = "\
---- MODULE Impure ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 1
Next == x' = x
Inv == IF x = 2 THEN {Print(\"SHOULD_NOT_RUN\", 1)} = {1} ELSE TRUE
====
";
    let tool = run_spec(
        "Impure",
        &[("Impure.tla", main)],
        "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    );
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    let invs = lock(&tool.spec).invariants.clone();
    let empty = tool.empty_state();
    assert!(tool.is_valid(&invs[0].0, &init.0[0], &empty).expect("inv"));
}

#[test]
fn borrowed_primed_tuple_and_cardinality_sso_fast_paths_and_errors() {
    let _gate = tla_intern::exclusive();
    let main = "\
---- MODULE FastPaths ----
EXTENDS Naturals, FiniteSets
VARIABLE rcvd
Init == rcvd = [p \\in {1, 2} |-> {<<1, \"E0\">>, <<2, \"E1\">>}]
Next ==
  /\\ rcvd' = [rcvd EXCEPT ![1] = @ \\cup {<<3, \"E0\">>}]
  /\\ {<<1, \"E0\">>, <<3, \"E0\">>} \\subseteq rcvd'[1]
  /\\ Cardinality({m \\in rcvd'[1] : m[2] = \"E0\"}) = 2
  /\\ Cardinality({k \\in 1..6 : k % 2 = 0}) = 3
  /\\ Cardinality({k \\in {1, 1, 2, 2, 3} : k >= 2}) = 2
  /\\ Cardinality({s \\in SUBSET {1, 2} : 1 \\in s}) = 2
BadPred == Cardinality({k \\in 1..3 : k}) = 1
BadTuple == \\E m \\in rcvd[1] : m[3] = \"x\"
====
";
    let tool = run_spec(
        "FastPaths",
        &[("FastPaths.tla", main)],
        "INIT Init\nNEXT Next\nINVARIANT BadPred\nINVARIANT BadTuple\n",
    );
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init");
    assert_eq!(init.0.len(), 1);
    let mut nexts = Collect(Vec::new());
    tool.get_next_states(&mut nexts, &init.0[0]).expect("next");
    assert_eq!(nexts.0.len(), 1);

    let invs = lock(&tool.spec).invariants.clone();
    let empty = tool.empty_state();
    let pred_err = tool
        .is_valid(&invs[0].0, &init.0[0], &empty)
        .expect_err("non-boolean pred must fail");
    assert!(
        pred_err.message.contains("{x \\in S : P(x)}"),
        "unexpected pred error: {}",
        pred_err.message
    );
    let tup_err = tool
        .is_valid(&invs[1].0, &init.0[0], &empty)
        .expect_err("tuple oob must fail");
    assert!(
        tup_err.message.contains("out of domain") || tup_err.message.contains("3"),
        "unexpected tuple error: {}",
        tup_err.message
    );
}
