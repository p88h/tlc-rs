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
    let dir = std::env::temp_dir().join(format!("tlc_rs_scratch_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

const SCRATCH_REUSE_SPEC: &str = r#"---- MODULE ScratchReuse ----
EXTENDS Integers, Sequences
VARIABLES f, u, is_rec, s
K == {"a", "b", "c"}
Rec == [x : 0..7, y : 0..7, z : 0..7]
TypeOK ==
    /\ f \in [K -> Rec]
    /\ is_rec \in BOOLEAN
    /\ Len(s) <= 2
Init ==
    /\ f = [k \in K |-> [x |-> 1, y |-> 2, z |-> 3]]
    /\ u = 0
    /\ is_rec = FALSE
    /\ s \in {<<>>, <<1>>, <<1, 2>>}
A1 ==
    /\ f' = [f EXCEPT !["a"] = [@ EXCEPT !.x = (@ + 1) % 8, !.y = (@ + 2) % 8, !.z = (@ + 3) % 8],
                      !["b"] = [@ EXCEPT !.x = (@ + 3) % 8, !.y = (@ + 1) % 8, !.z = (@ + 2) % 8],
                      !["c"] = [@ EXCEPT !.x = (@ + 2) % 8, !.y = (@ + 3) % 8, !.z = (@ + 1) % 8]]
    /\ u' = [x |-> 5, y |-> 6, z |-> 7]
    /\ is_rec' = TRUE
    /\ UNCHANGED s
A2 ==
    /\ f' = [f EXCEPT !["a"] = [x |-> 7, y |-> 7, z |-> 7],
                      !["b"] = [x |-> 6, y |-> 6, z |-> 6],
                      !["c"] = [x |-> 5, y |-> 5, z |-> 5]]
    /\ u' = 3
    /\ is_rec' = FALSE
    /\ UNCHANGED s
A3 ==
    /\ Len(s) < 2
    /\ s' = Append(s, (Len(s) + 1) % 3)
    /\ UNCHANGED <<f, u, is_rec>>
A4 ==
    /\ Len(s) > 0
    /\ s' = Tail(s)
    /\ u' = IF is_rec THEN 0 ELSE u
    /\ is_rec' = FALSE
    /\ UNCHANGED f
A5 ==
    /\ f["a"].x # 9
    /\ f["b"].y # 9
    /\ (IF is_rec THEN u.x >= 0 ELSE u >= 0)
    /\ f' = [f EXCEPT !["a"] = [@ EXCEPT !.x = 4], !["b"] = [@ EXCEPT !.y = 4]]
    /\ u' = u
    /\ is_rec' = is_rec
    /\ s' = IF Len(s) >= 2 THEN Tail(s) \o <<1>> ELSE s
Next == A1 \/ A2 \/ A3 \/ A4 \/ A5
Spec == Init /\ [][Next]_<<f, u, is_rec, s>>
Safe == IF is_rec THEN u.x \in 0..7 ELSE (u >= 0 /\ u <= 7)
====
"#;

const SOFT_VIOLATION_SCRATCH_SPEC: &str = r#"---- MODULE SoftScratch ----
EXTENDS Integers
VARIABLES r, x
TypeOK == r \in [a : 1..2, b : 1..2] /\ x \in 0..2
Init == r = [a |-> 1, b |-> 1] /\ x = 0
Dirty ==
    /\ x = 0
    /\ r' = [r EXCEPT !.a = 2, !.b = 2]
    /\ x' = 1
CheckBad ==
    /\ x = 1
    /\ r' = [r EXCEPT !.a = 99]
    /\ x' = 2
Next == Dirty \/ CheckBad
Spec == Init /\ [][Next]_<<r, x>>
====
"#;

const DEAD_BRANCH_INT_DOMAIN_SPEC: &str = r#"---- MODULE DeadBranchInt ----
EXTENDS Integers
VARIABLES s, f, r, out
Pair == [x : 1..2, y : 1..2]
TypeOK ==
    /\ s \in SUBSET Pair
    /\ f \in [1..2 -> 1..2]
    /\ r \in [a : 1..2, b : 1..2]
    /\ out \in Pair
Init ==
    /\ s = {[x |-> 1, y |-> 1]}
    /\ f = [i \in 1..2 |-> i]
    /\ r = [a |-> 1, b |-> 1]
    /\ out = [x |-> 1, y |-> 1]
Step ==
    \E v \in s :
        \/ /\ out' = [x |-> ([f EXCEPT ![([r EXCEPT !.a = r.a - 1]).a] = 2])[1], y |-> 1]
           /\ FALSE
           /\ UNCHANGED <<s, f, r>>
        \/ /\ out' = v
           /\ UNCHANGED <<s, f, r>>
Next == Step
Spec == Init /\ [][Next]_<<s, f, r, out>>
Safe == out.y = 1
====
"#;

const DEAD_BRANCH_COMPOSITE_LOOKUP_SPEC: &str = r#"---- MODULE DeadBranchLookup ----
EXTENDS Integers
VARIABLES f, r, b
Rec == [a : 5..6, b : 5..6]
TypeOK ==
    /\ f \in [1..1 -> Rec]
    /\ r \in Rec
    /\ b \in BOOLEAN
Init ==
    /\ f = [i \in 1..1 |-> [a |-> 5, b |-> 5]]
    /\ r = [a |-> 5, b |-> 5]
    /\ b = FALSE
Step ==
    \/ /\ b' = (([f EXCEPT ![1] = [a |-> 99, b |-> r.b]][1]) \in {[a |-> 5, b |-> 5]})
       /\ FALSE
       /\ UNCHANGED <<f, r>>
    \/ /\ b' = ~b
       /\ UNCHANGED <<f, r>>
Next == Step
Spec == Init /\ [][Next]_<<f, r, b>>
====
"#;

const PARTIAL_ENUM_AND_SUBSET_SPEC: &str = r#"---- MODULE PartialSubset ----
EXTENDS Integers
VARIABLES er, src, f, s2, b
Small == {"a", "c"}
Wide == {"a", "b", "c"}
TypeOK ==
    /\ er \in [e : Small, y : 1..2]
    /\ src \in Wide
    /\ f \in [Small -> 1..2]
    /\ s2 \in SUBSET (1..65)
    /\ b \in BOOLEAN
Init ==
    /\ er = [e |-> "a", y |-> 1]
    /\ src = "b"
    /\ f = [k \in Small |-> 1]
    /\ s2 = {}
    /\ b = FALSE
Step ==
    \/ /\ b' = (([er EXCEPT !.e = src]) \in {[e |-> "a", y |-> 1]})
       /\ s2' = {999}
       /\ FALSE
       /\ UNCHANGED <<er, src, f>>
    \/ /\ b' = ~b
       /\ UNCHANGED <<er, src, f, s2>>
Next == Step
Spec == Init /\ [][Next]_<<er, src, f, s2, b>>
====
"#;

#[test]
fn disjoint_actions_and_except_clauses_reuse_scratch_without_diffs() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla, cfg) = write_spec(
        "reuse",
        "ScratchReuse",
        SCRATCH_REUSE_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 200,
        learn: 500,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { states, flat, .. } = out else {
        panic!("probe did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    let (state_slots, scratch_slots, regs) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("shape");
    eprintln!(
        "ScratchReuse: states={states} compared={} skipped={} state_slots={state_slots} scratch_slots={scratch_slots} regs={regs}",
        report.compared, report.skipped
    );
    assert!(report.compared >= 100);
    assert_eq!(report.skipped, 0);
    assert!(state_slots > 0);
    assert!(scratch_slots <= 16, "scratch_slots={scratch_slots}");
}

#[test]
fn soft_violation_after_dirty_scratch_traps_cleanly() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla, cfg) = write_spec(
        "soft",
        "SoftScratch",
        SOFT_VIOLATION_SCRATCH_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 20,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("probe did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert!(report.skipped >= 1, "{report:?}");
    let (_, scratch_slots, _) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("shape");
    assert!(scratch_slots > 0, "expected scratch allocation");
}

#[test]
fn dead_branch_soft_violation_preserves_live_outer_scratch_int_domain() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla, cfg) = write_spec(
        "dead_int",
        "DeadBranchInt",
        DEAD_BRANCH_INT_DOMAIN_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 20,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("probe did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert!(report.compared >= 1, "{report:?}");
    let (_, scratch_slots, _) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("shape");
    assert!(scratch_slots > 0, "expected scratch allocation");
}

#[test]
fn dead_branch_composite_lookup_soft_violation_does_not_trap() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla, cfg) = write_spec(
        "dead_lookup",
        "DeadBranchLookup",
        DEAD_BRANCH_COMPOSITE_LOOKUP_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 20,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("probe did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert!(report.compared >= 1, "{report:?}");
}

#[test]
fn dead_branch_partial_enum_and_multiword_subset_soft_violations() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla, cfg) = write_spec(
        "partial_subset",
        "PartialSubset",
        PARTIAL_ENUM_AND_SUBSET_SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK\n",
    );
    let out = layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 20,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { flat, .. } = out else {
        panic!("probe did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert!(report.compared >= 1, "{report:?}");
    let (_, scratch_slots, _) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("shape");
    assert!(scratch_slots > 0, "expected scratch allocation");
}

#[test]
fn elevator_medium_and_large_fit_within_metal_caps() {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../benchmark/tlaplus-examples/specifications/MultiCarElevator");
    if !base.join("Elevator.tla").exists() {
        return;
    }
    for cfg_name in ["ElevatorSafetyMedium.cfg", "ElevatorSafetyLarge.cfg"] {
        *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let out = layout_probe(LayoutProbeRequest {
            tla: base.join("Elevator.tla"),
            cfg: base.join(cfg_name),
            max_states: 64,
            learn: 0,
            flat: true,
            engine: Some(capture_engine),
            bench: 0,
        });
        let LayoutProbe::Checked { flat, .. } = out else {
            panic!("{cfg_name} did not check: {out:?}");
        };
        let report = flat.expect("flat report");
        assert!(report.compiled, "{cfg_name}: {:?}", report.refusals);
        assert!(report.diffs.is_empty(), "{cfg_name}: {:?}", report.diffs);
        let (state_slots, scratch_slots, regs) = LAST_SHAPE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .expect("shape");
        eprintln!(
            "{cfg_name}: state_slots={state_slots} scratch_slots={scratch_slots} regs={regs}"
        );
        assert!(
            state_slots <= 128,
            "{cfg_name}: state_slots={state_slots} > 128"
        );
        assert!(
            scratch_slots <= 512,
            "{cfg_name}: scratch_slots={scratch_slots} > 512"
        );
        assert!(regs <= 16384, "{cfg_name}: regs={regs} > 16384");
    }
}
