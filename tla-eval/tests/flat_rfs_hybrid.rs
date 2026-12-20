use std::path::PathBuf;
use std::sync::Mutex;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};
use tla_flat::{Compiled, Engine, Reference};

static SHAPE_LOCK: Mutex<()> = Mutex::new(());
static LAST_SHAPE: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn capture_engine(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
    tla_flat::validate(&compiled.next).map_err(|err| err.to_string())?;
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = Some((
        compiled.next.state_slots,
        compiled.next.scratch_slots,
        compiled.next.regs,
    ));
    Ok(Box::new(Reference::new(compiled)))
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3c_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

const RFS_MAX_SPEC: &str = r#"---- MODULE RfsMaxFlat ----
EXTENDS Integers
VARIABLES s, m
Base == {-2, 0, 3, 5}
Maximum(S) ==
    LET Max[T \in SUBSET S] ==
        IF T = {} THEN -10
        ELSE LET n == CHOOSE n \in T : TRUE
                 rmax == Max[T \ {n}]
             IN IF n >= rmax THEN n ELSE rmax
    IN Max[S]
TypeOK == s \in SUBSET Base /\ m \in -10..5
Init == s = {} /\ m = -10
Next ==
    \E x \in Base :
        /\ s' = s \cup {x}
        /\ m' = Maximum(s')
Spec == Init /\ [][Next]_<<s, m>>
====
"#;

const RFS_RANGE_REV_SPEC: &str = r#"---- MODULE RfsRangeFlat ----
EXTENDS Integers
VARIABLES n, f, r
Fact(k) ==
    LET F[i \in 0..5] ==
        IF i = 0 THEN 1 ELSE i * F[i - 1]
    IN F[k]
Rev(k) ==
    LET R[i \in 0..3] ==
        IF i = 3 THEN 7 ELSE R[i + 1] + 1
    IN R[k]
TypeOK == n \in 0..5 /\ f \in 0..120 /\ r \in 0..15
Init == n = 0 /\ f = 1 /\ r = 10
Next ==
    /\ n < 5
    /\ n' = n + 1
    /\ f' = Fact(n')
    /\ r' = IF n' <= 3 THEN Rev(n') ELSE Rev(0)
Spec == Init /\ [][Next]_<<n, f, r>>
====
"#;

const RFS_CYCLE_SPEC: &str = r#"---- MODULE RfsCycleFlat ----
EXTENDS Integers
VARIABLES x, y
Cyc(k) ==
    LET C[i \in 0..1] == C[1 - i]
    IN C[k]
TypeOK == x \in 0..1 /\ y \in 0..1
Init == x = 0 /\ y = 0
Next == x' = 1 - x /\ y' = Cyc(x')
Spec == Init /\ [][Next]_<<x, y>>
====
"#;

const SET_PRED_FOLD_SPEC: &str = r#"---- MODULE SetPredFoldFlat ----
EXTENDS Integers, FiniteSets
VARIABLES s, ok
Base == 1..4
Pairs == {t \in SUBSET Base : Cardinality(t) = 2}
TypeOK == s \in SUBSET Base /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next ==
    \E p \in Pairs :
        /\ s' = p
        /\ ok' = (p \in Pairs)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;

const STRUCT_MEMBER_SPEC: &str = r#"---- MODULE StructMemberFlat ----
EXTENDS Integers
VARIABLES f, t, ok
Small == [k : 1..2, v : {"a", "b"}]
TargetFcn == [{1, 2} -> [{1} -> [k : {1}, v : {"a", "b"}]]]
MismatchFcn == [{1} -> [{1} -> Small]]
TargetTup == (1..2) \times {"a", "b"}
TypeOK ==
    /\ f \in [{1, 2} -> [{1} -> Small]]
    /\ t \in (1..2) \times {"a", "b"}
    /\ ok \in BOOLEAN
Init ==
    /\ f = [i \in {1, 2} |-> [j \in {1} |-> [k |-> i, v |-> "a"]]]
    /\ t = <<1, "a">>
    /\ ok = FALSE
Next ==
    /\ f' = [i \in {1, 2} |-> [j \in {1} |-> [k |-> 1, v |-> "b"]]]
    /\ t' = <<2, "b">>
    /\ ok' = ((f \in TargetFcn) /\ (f' \in TargetFcn) /\ ~(f' \in MismatchFcn) /\ (t' \in TargetTup))
Spec == Init /\ [][Next]_<<f, t, ok>>
====
"#;

const COMPOSITE_CHOOSE_SPEC: &str = r#"---- MODULE CompChooseFlat ----
EXTENDS Integers
VARIABLES msgs, out
MsgA == [type : {"a"}, bal : 1..2, val : {"x", "y"}]
MsgB == [type : {"b"}, bal : 1..2, val : {"z"}]
Message == MsgA \cup MsgB
TypeOK == out \in {"none", "x", "y", "z"}
Init == msgs = {[type |-> "a", bal |-> 1, val |-> "x"]} /\ out = "none"
Next ==
    /\ msgs' = msgs \cup {[type |-> "a", bal |-> 2, val |-> "y"]}
    /\ LET chosen == CHOOSE m \in msgs' : m.bal = 2
       IN out' = chosen.val
Spec == Init /\ [][Next]_<<msgs, out>>
====
"#;

const HYBRID_LAYOUT_SPEC: &str = r#"---- MODULE HybridLayoutFlat ----
EXTENDS Integers
VARIABLES pc, msg
Message == [type : {"a"}, v : 1..2] \cup [type : {"b"}, w : {"x", "y"}]
TypeOK == msg \in Message
Init == pc = "start" /\ msg = [type |-> "a", v |-> 1]
Next ==
    \/ /\ pc = "start"
       /\ pc' = "mid"
       /\ msg' = [type |-> "b", w |-> "y"]
    \/ /\ pc = "mid"
       /\ pc' = "done"
       /\ msg' = [type |-> "a", v |-> 2]
Spec == Init /\ [][Next]_<<pc, msg>>
====
"#;

fn check_inline(tag: &str, name: &str, tla: &str, cfg: &str, max_states: usize, learn: usize) {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states,
        learn,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { states, flat, .. } = out else {
        panic!("{name} did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{name}: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{name}: {:?}", report.diffs);
    assert_eq!(report.compared, states, "{name}: compared != states");
    let (state_slots, scratch_slots, regs) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("shape");
    eprintln!("{name}: states={states} state={state_slots} scratch={scratch_slots} regs={regs}");
}

#[test]
fn rfs_maximum_over_subset_matches_interpreter() {
    check_inline(
        "rfs_max",
        "RfsMaxFlat",
        RFS_MAX_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        100,
        0,
    );
}

#[test]
fn rfs_range_forward_and_reverse_match_interpreter() {
    check_inline(
        "rfs_range",
        "RfsRangeFlat",
        RFS_RANGE_REV_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        50,
        0,
    );
}

#[test]
fn rfs_cycle_traps_without_divergence() {
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec(
        "rfs_cycle",
        "RfsCycleFlat",
        RFS_CYCLE_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "RfsCycleFlat".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    let compiled = tool.compile_flat(&layout).expect("compile");
    let mut engine = Reference::new(compiled);
    let mut out = Vec::new();
    let mut parents = Vec::new();
    let err = engine
        .expand_level(&[0, 0], &mut out, &mut parents)
        .expect_err("cyclic RFS should trap");
    let msg = err.to_string();
    assert!(
        msg.contains("recursive function did not converge"),
        "unexpected trap: {msg}"
    );
}

#[test]
fn unbounded_set_pred_does_not_oom() {
    let _gate = tla_intern::exclusive();
    let spec = r#"---- MODULE UnboundedSetPred ----
EXTENDS Integers, FiniteSets
VARIABLES s, ok
Big == {t \in SUBSET (1..30) : Cardinality(t) = 1}
TypeOK == s \in SUBSET (1..2) /\ ok \in BOOLEAN
Init == s = {} /\ ok = FALSE
Next ==
    /\ s' = {1}
    /\ ok' = (s' \in Big)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    let (_tmp, tla_path, cfg_path) = write_spec(
        "unbounded_sp",
        "UnboundedSetPred",
        spec,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "UnboundedSetPred".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    let compiled = tool.compile_flat(&layout);
    assert!(compiled.is_err(), "unbounded SetPred should fail closed");
}

#[test]
fn constant_set_pred_folds_cleanly() {
    check_inline(
        "set_pred_fold",
        "SetPredFoldFlat",
        SET_PRED_FOLD_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        50,
        0,
    );
}

#[test]
fn structural_membership_checks_domain_and_fields() {
    check_inline(
        "struct_member",
        "StructMemberFlat",
        STRUCT_MEMBER_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        50,
        0,
    );
}

#[test]
fn composite_choose_returns_union_record_value() {
    check_inline(
        "comp_choose",
        "CompChooseFlat",
        COMPOSITE_CHOOSE_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        50,
        50,
    );
}

#[test]
fn hybrid_layout_preserves_inferred_union_and_learns_pc() {
    check_inline(
        "hybrid_layout",
        "HybridLayoutFlat",
        HYBRID_LAYOUT_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        50,
        3,
    );
}

fn probe_benchmark(dir: &str, tla: &str, cfg: &str, learn: usize) {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../benchmark/tlaplus-examples/specifications")
        .join(dir);
    if !base.join(tla).exists() || !base.join(cfg).exists() {
        return;
    }
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let out = layout_probe(LayoutProbeRequest {
        tla: base.join(tla),
        cfg: base.join(cfg),
        max_states: learn.max(64),
        learn,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("{cfg} did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{cfg} refusals: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{cfg} diffs: {:?}", report.diffs);
    let (state_slots, scratch_slots, regs) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("shape");
    eprintln!("{cfg}: state={state_slots} scratch={scratch_slots} regs={regs}");
}

#[test]
fn slush_small_compiles_without_refusals_or_diffs() {
    probe_benchmark("SlushProtocol", "Slush.tla", "SlushSmall.cfg", 2048);
}

#[test]
fn slush_medium_compiles_without_refusals_or_diffs() {
    probe_benchmark("SlushProtocol", "Slush.tla", "SlushMedium.cfg", 2048);
}
