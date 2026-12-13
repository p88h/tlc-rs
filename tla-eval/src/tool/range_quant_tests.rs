use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tla_value::error::VResult;
use tla_value::Fp64;

use crate::lock::lock;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::StateFunctor;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Collect(Vec<State>);

impl StateFunctor for Collect {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.0.push(State::Mut(state));
        Ok(())
    }
}

#[test]
fn bounded_quantifiers_normalize_duplicate_set_bounds_without_skipping_or_panicking() {
    let _gate = tla_intern::exclusive();
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-range-quant-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let spec_path = dir.join("QuantNorm.tla");
    let spec_body = "\
---- MODULE QuantNorm ----
EXTENDS Naturals
VARIABLE x
S == {1, 1, 2}
T == {2, 2, 1}
ASSUME \\A a \\in S : a \\in S
ASSUME \\A a, b \\in S : (a \\in S) /\\ (b \\in S)
ASSUME \\A a, b, c \\in S : (a \\in S) /\\ (b \\in S) /\\ (c \\in S)
ASSUME \\A a \\in S, b \\in T : (a \\in S) /\\ (b \\in T)
ASSUME \\E a \\in T : (a \\in T) /\\ (a = 1)
ASSUME \\E a, b \\in T : (a \\in T) /\\ (a = 1) /\\ (b = 1)
ASSUME \\E a, b, c \\in T : (a = 1) /\\ (b = 2) /\\ (c = 1)
Init == x = 1
Next == x' = x
Inv ==
  LET D == {x + 1, x + 1, x}
      E == {x + 1, x + 1, x}
  IN /\\ \\A a \\in D : a \\in D
     /\\ \\E a \\in D : (a \\in D) /\\ (a = 1)
     /\\ \\A a, b \\in E : (a \\in E) /\\ (b \\in E)
     /\\ \\A a, b, c \\in E : (a \\in E) /\\ (b \\in E) /\\ (c \\in E)
     /\\ \\E a \\in D, b \\in E : (a = 1) /\\ (b = 2)
====
";
    std::fs::write(&spec_path, spec_body).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "QuantNorm".to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT Inv\n".to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let assumptions = lock(&tool.spec).assumptions.clone();
    assert_eq!(assumptions.len(), 7);
    for expr in assumptions {
        assert!(tool.is_valid_expr(expr).expect("assume eval"));
    }
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init states");
    assert_eq!(init.0.len(), 1);
    let invariants = lock(&tool.spec).invariants.clone();
    assert_eq!(invariants.len(), 1);
    let empty = tool.empty_state();
    assert!(tool
        .is_valid(&invariants[0].0, &init.0[0], &empty)
        .expect("inv eval"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pred_domain_cache_handles_pure_nested_capture_tuple_in_and_subst_in() {
    let _gate = tla_intern::exclusive();
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-pred-cache-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let sub_path = dir.join("SubMod.tla");
    let sub_body = "\
---- MODULE SubMod ----
EXTENDS Naturals
CONSTANT N
Dom == 1..N
AllLeq(limit) == \\A v \\in Dom : v <= limit
====
";
    std::fs::write(&sub_path, sub_body).expect("write sub");
    let spec_path = dir.join("PredCache.tla");
    let spec_body = "\
---- MODULE PredCache ----
EXTENDS Naturals, FiniteSets
VARIABLE q
I(k) == INSTANCE SubMod WITH N <- k
OpId == UNION { [p : {p}, i : 1..q[p]] : p \\in {\"a\", \"b\"} }
TotalOrders ==
  { R \\in SUBSET (OpId \\X OpId) :
      /\\ \\A x, y \\in OpId : (<<x, y>> \\in R) \\/ (<<y, x>> \\in R)
      /\\ \\A x, y \\in OpId : ((<<x, y>> \\in R) /\\ (<<y, x>> \\in R)) => (x = y)
      /\\ \\A x, y, z \\in OpId : ((<<x, y>> \\in R) /\\ (<<y, z>> \\in R)) => (<<x, z>> \\in R)
      /\\ \\A x \\in OpId : <<x, x>> \\in R
  }
SubstSet == { k \\in 1..3 : I(k)!AllLeq(2) }
NestedSet ==
  { k \\in 1..2 :
      \\E S \\in { T \\in SUBSET OpId : \\A x \\in OpId : x \\in T \\/ x \\notin T } :
        Cardinality(S) = k
  }
CaptureCheck ==
  \\A a, b \\in 1..2 :
    LET P == { z \\in 1..2 : z = a /\\ z = b }
    IN (a = b) => (Cardinality(P) = 1)
Init == q = [p \\in {\"a\", \"b\"} |-> 1]
Next == q' = q
Inv ==
  /\\ Cardinality(TotalOrders) = 2
  /\\ SubstSet = {1, 2}
  /\\ NestedSet = {1, 2}
  /\\ CaptureCheck
  /\\ <<1, 2>> \\in {<<1, 2>>, <<2, 1>>}
  /\\ <<1, 3>> \\notin {<<1, 2>>, <<2, 1>>}
====
";
    std::fs::write(&spec_path, spec_body).expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "PredCache".to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT Inv\n".to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let mut init = Collect(Vec::new());
    tool.get_init_states(&mut init).expect("init states");
    assert_eq!(init.0.len(), 1);
    let invariants = lock(&tool.spec).invariants.clone();
    assert_eq!(invariants.len(), 1);
    let empty = tool.empty_state();
    assert!(tool
        .is_valid(&invariants[0].0, &init.0[0], &empty)
        .expect("inv eval"));
    let _ = std::fs::remove_dir_all(&dir);
}
