use std::path::PathBuf;
use std::sync::Mutex;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};
use tla_flat::{Compiled, Engine, Reference};

static SHAPE_LOCK: Mutex<()> = Mutex::new(());

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn capture_engine(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
    tla_flat::validate(&compiled.next).map_err(|err| err.to_string())?;
    Ok(Box::new(Reference::new(compiled)))
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3c_reg_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

fn compile_direct(
    tag: &str,
    name: &str,
    tla: &str,
    cfg: &str,
) -> (TempDir, Result<Compiled, Vec<tla_flat::Refusal>>) {
    let (tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: name.to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    let compiled = tool.compile_flat(&layout);
    (tmp, compiled)
}

fn check_inline_or_refused(tag: &str, name: &str, tla: &str, cfg: &str, learn: usize) {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 32,
        learn,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("{name} did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.diffs.is_empty(), "{name}: {:?}", report.diffs);
}

#[test]
fn f01_rfs_enum_return_does_not_corrupt_value() {
    let spec = r#"---- MODULE RfsEnumReg ----
EXTENDS Integers
VARIABLES x, y
TypeOK == x \in {0, 10} /\ y \in {0, 10}
Init == x = 10 /\ y = 0
Next ==
    /\ x' = x
    /\ LET F[i \in 0..1] ==
           IF i = 0 THEN x ELSE (IF F[i - 1] = 1 THEN 0 ELSE 1) * 10
       IN y' = F[1]
Spec == Init /\ [][Next]_<<x, y>>
====
"#;
    check_inline_or_refused(
        "f01",
        "RfsEnumReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        0,
    );
}

#[test]
fn f02_rfs_self_call_inside_fcn_constructor_fails_closed() {
    let _gate = tla_intern::exclusive();
    let spec = r#"---- MODULE RfsFcnDepthReg ----
EXTENDS Integers
VARIABLES x, g
TypeOK == x \in 0..30 /\ g \in [1..2 -> 0..10]
Init == x = 0 /\ g = [y \in 1..2 |-> 7]
Next ==
    /\ g' = g
    /\ LET F[i \in 0..1] ==
           IF i = 1 THEN 7
           ELSE IF g = [y \in 1..2 |-> F[1]] THEN 10 ELSE 20
       IN x' = F[0]
Spec == Init /\ [][Next]_<<x, g>>
====
"#;
    let (_tmp, compiled) = compile_direct(
        "f02",
        "RfsFcnDepthReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    assert!(compiled.is_err(), "RFS inside Fcn constructor must refuse");
}

#[test]
fn f03_rfs_lazy_eval_avoids_unreachable_base_trap() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let spec = r#"---- MODULE RfsLazyReg ----
EXTENDS Integers
VARIABLES x
TypeOK == x \in 0..50
Init == x = 0
Next ==
    LET G[i \in 0..2] == IF i = 2 THEN 42 ELSE G[i - 1]
    IN x' = G[2]
Spec == Init /\ [][Next]_x
====
"#;
    let (_tmp, tla_path, cfg_path) = write_spec(
        "f03_lazy",
        "RfsLazyReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 16,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("RfsLazyReg did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "RfsLazyReg: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "RfsLazyReg: {:?}", report.diffs);
}

#[test]
fn f04_nested_and_impure_set_pred_fail_closed_and_cup_folds() {
    let _gate = tla_intern::exclusive();
    let nested = r#"---- MODULE NestedSpReg ----
EXTENDS Integers, FiniteSets
VARIABLES s, ok
Big == {t \in SUBSET (1..30) : Cardinality(t) = 1}
Nested == {u \in Big : 1 \in u}
TypeOK == s \in SUBSET (1..2) /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next == s' = {1} /\ ok' = (s' \in Nested)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    let (_t1, c1) = compile_direct(
        "f04_nest",
        "NestedSpReg",
        nested,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    assert!(c1.is_err(), "nested unbounded SetPred must fail closed");

    let impure = r#"---- MODULE ImpureSpReg ----
EXTENDS Integers, TLC
VARIABLES s, ok
Imp == {t \in SUBSET (1..2) : TLCGet("distinct") > 0}
TypeOK == s \in SUBSET (1..2) /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next == s' = {1} /\ ok' = (s' \in Imp)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    let (_t2, c2) = compile_direct(
        "f04_imp",
        "ImpureSpReg",
        impure,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    assert!(c2.is_err(), "impure SetPred must not fold");
    drop(_gate);

    let cup_spec = r#"---- MODULE CupSpReg ----
EXTENDS Integers, FiniteSets
VARIABLES s, ok
Pairs == {t \in SUBSET (1..3) : Cardinality(t) = 2}
TypeOK == s \in SUBSET (1..3) /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next == s' = {1, 2} /\ ok' = (s' \in (Pairs \cup {{1}}))
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    check_inline_or_refused(
        "f04_cup",
        "CupSpReg",
        cup_spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        0,
    );
}

#[test]
fn f05_subset_join_and_domain_matches_bounds() {
    let join_spec = r#"---- MODULE SubsetJoinReg ----
EXTENDS Integers, FiniteSets
VARIABLES a, b
TypeOK == a \in SUBSET {1, 2} /\ b \in SUBSET {2, 3}
Init == a = {1} /\ b = {3}
Next == UNCHANGED <<a, b>>
Safe == Cardinality(IF FALSE THEN a ELSE b) = 1
Spec == Init /\ [][Next]_<<a, b>>
====
"#;
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_t0, tla_path, cfg_path) = write_spec(
        "f05_join",
        "SubsetJoinReg",
        join_spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 16,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("SubsetJoinReg did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "SubsetJoinReg: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "SubsetJoinReg: {:?}", report.diffs);
    drop(_guard);

    let _gate = tla_intern::exclusive();
    let big_dom = r#"---- MODULE BigDomReg ----
EXTENDS Integers
VARIABLES f, ok
TypeOK == f \in [{1} -> 1..2] /\ ok \in BOOLEAN
Init == f = [i \in {1} |-> 1] /\ ok = FALSE
Next == f' = f /\ ok' = (f \in [SUBSET (1..30) -> 1..2])
Spec == Init /\ [][Next]_<<f, ok>>
====
"#;
    let (_t1, c1) = compile_direct(
        "f05_big",
        "BigDomReg",
        big_dom,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    assert!(c1.is_err(), "huge domain_matches must fail closed");

    let mixed_dom = r#"---- MODULE MixedDomReg ----
EXTENDS Integers
VARIABLES f, ok
TypeOK == f \in [{1} -> 1..2] /\ ok \in BOOLEAN
Init == f = [i \in {1} |-> 1] /\ ok = FALSE
Next == f' = f /\ ok' = (f \in [{"a"} -> 1..2])
Spec == Init /\ [][Next]_<<f, ok>>
====
"#;
    let (_t2, c2) = compile_direct(
        "f05_mix",
        "MixedDomReg",
        mixed_dom,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    assert!(c2.is_err(), "incompatible domain_matches must fail closed");
}

#[test]
fn f06_hybrid_merge_keeps_wider_learned_type_on_violation() {
    let spec = r#"---- MODULE HybridWiderReg ----
EXTENDS Integers
VARIABLES pc, x
TypeOK == x \in 0..1
Init == pc = "a" /\ x = 0
Next ==
    \/ /\ pc = "a" /\ pc' = "b" /\ x' = 2
    \/ /\ pc = "b" /\ pc' = "b" /\ x' = 2
Spec == Init /\ [][Next]_<<pc, x>>
====
"#;
    check_inline_or_refused(
        "f06",
        "HybridWiderReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        10,
    );
}

#[test]
fn f07_module_recursive_fcn_compiles_and_matches() {
    let spec = r#"---- MODULE ModRecFcnReg ----
EXTENDS Integers
VARIABLES x, y
RECURSIVE F
F[i \in 0..3] == IF i = 0 THEN x + 5 ELSE F[i - 1] + 2
TypeOK == x \in 0..3 /\ y \in 0..20
Init == x = 0 /\ y = 5
Next == x < 3 /\ x' = x + 1 /\ y' = F[x']
Spec == Init /\ [][Next]_<<x, y>>
====
"#;
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_tmp, tla_path, cfg_path) = write_spec(
        "f07",
        "ModRecFcnReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 16,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("ModRecFcnReg did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "ModRecFcnReg: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "ModRecFcnReg: {:?}", report.diffs);
}

#[test]
fn n01_set_pred_hull_does_not_short_circuit_membership() {
    let spec = r#"---- MODULE SetPredHullReg ----
EXTENDS Integers, FiniteSets
VARIABLES s, ok
Pairs == {t \in SUBSET (1..4) : Cardinality(t) = 2}
TypeOK == s \in SUBSET (1..4) /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next == s' = s /\ ok' = (s \in Pairs)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    check_inline_or_refused(
        "n01",
        "SetPredHullReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        0,
    );
}

#[test]
fn n02_join_ty_keeps_subset_members_sorted() {
    let spec = r#"---- MODULE JoinSortReg ----
EXTENDS Integers
VARIABLES a, b, ok
TypeOK == a \in SUBSET {1} /\ b \in SUBSET {2, 3} /\ ok \in BOOLEAN
Init == a = {1} /\ b = {3} /\ ok = FALSE
Next == a' = a /\ b' = b /\ ok' = ((IF FALSE THEN b ELSE a) = {1})
Spec == Init /\ [][Next]_<<a, b, ok>>
====
"#;
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_tmp, tla_path, cfg_path) = write_spec(
        "n02",
        "JoinSortReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 16,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("JoinSortReg did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "JoinSortReg: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "JoinSortReg: {:?}", report.diffs);
}

#[test]
fn n03_rfs_does_not_seed_narrow_subset_from_caller_want() {
    let spec = r#"---- MODULE RfsNarrowSeedReg ----
EXTENDS Integers
VARIABLES k, s
TypeOK == k \in 1..3 /\ s \in SUBSET {1, 2}
Init == k = 3 /\ s = {1}
Next ==
    LET F[i \in 0..1] ==
            IF i = 0 THEN {k} ELSE IF 3 \in F[0] THEN {1} ELSE {2}
    IN /\ k' = k
       /\ \/ (s' = (IF s = F[1] THEN {1} ELSE {2}) /\ s' = {1})
          \/ s' = {2}
Spec == Init /\ [][Next]_<<k, s>>
====
"#;
    check_inline_or_refused(
        "n03",
        "RfsNarrowSeedReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        0,
    );
}

#[test]
fn n04_cap_with_huge_set1_fails_closed_without_oom() {
    let _gate = tla_intern::exclusive();
    let spec = r#"---- MODULE CapHugeReg ----
EXTENDS Integers
VARIABLES s, ok
Big == {t \in ((SUBSET (1..30)) \cap {{1}}) : TRUE}
TypeOK == s \in SUBSET (1..2) /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next == s' = {1} /\ ok' = (s' \in Big)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    let (_tmp, compiled) = compile_direct(
        "n04",
        "CapHugeReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    assert!(
        compiled.is_err(),
        "Cap with huge enumerable set1 must refuse"
    );
}

#[test]
fn r3_01_singleton_bool_set_is_not_full_bool_carrier() {
    let spec = r#"---- MODULE BoolSingReg ----
EXTENDS Integers
VARIABLES b, r, ok
TypeOK == b \in BOOLEAN /\ r \in [a : BOOLEAN] /\ ok \in BOOLEAN
Init == b = FALSE /\ r = [a |-> FALSE] /\ ok = FALSE
Next == b' = b /\ r' = r /\ ok' = ((b \in {TRUE}) \/ (r \in [a : {TRUE}]))
Spec == Init /\ [][Next]_<<b, r, ok>>
====
"#;
    check_inline_or_refused(
        "r3_01",
        "BoolSingReg",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        0,
    );
    let _gate = tla_intern::exclusive();
    let inv_spec = r#"---- MODULE BoolSingInvReg ----
VARIABLES b
OnlyTrue == b \in {TRUE}
Init == b = TRUE
Next == b' = FALSE
Spec == Init /\ [][Next]_b
====
"#;
    let (_tmp, compiled) = compile_direct(
        "r3_01_inv",
        "BoolSingInvReg",
        inv_spec,
        "SPECIFICATION Spec\nINVARIANT OnlyTrue\n",
    );
    let compiled = compiled.expect("compile");
    let mut pred = Reference::new(compiled);
    assert_eq!(pred.holds(0, &[1]), Ok(true));
    assert_eq!(pred.holds(0, &[0]), Ok(false));
    let mut out = Vec::new();
    let mut parents = Vec::new();
    assert_eq!(pred.expand_level(&[1], &mut out, &mut parents), Ok(1));
    assert_eq!(out, vec![0]);
}
