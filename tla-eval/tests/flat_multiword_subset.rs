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
    let dir = std::env::temp_dir().join(format!("tlc_rs_3d_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

fn probe_clean(tag: &str, name: &str, tla: &str, cfg: &str, max_states: usize) -> (u32, u32, u32) {
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states,
        learn: 0,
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
    let shape = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("captured shape");
    eprintln!(
        "{name}: states={states} state={} scratch={} regs={}",
        shape.0, shape.1, shape.2
    );
    shape
}

const MULTIWORD_OPS_SPEC: &str = r#"---- MODULE MultiwordOps ----
EXTENDS Integers, FiniteSets
VARIABLES s, card, mem, sub_ok, eq_ok, filt, mapped
U == 0..143
Allowed == {0, 63, 64, 127, 128, 143}
TypeOK ==
    /\ s \in SUBSET U
    /\ card \in 0..10
    /\ mem \in BOOLEAN
    /\ sub_ok \in BOOLEAN
    /\ eq_ok \in BOOLEAN
    /\ filt \in SUBSET U
    /\ mapped \in SUBSET {0, 1, 2}
Init ==
    /\ s = {}
    /\ card = 0
    /\ mem = FALSE
    /\ sub_ok = TRUE
    /\ eq_ok = TRUE
    /\ filt = {}
    /\ mapped = {}
Next ==
    \/ \E x \in Allowed :
        /\ s' = s \cup {x}
        /\ card' = Cardinality(s')
        /\ mem' = (x \in s' /\ 143 \in (s' \cup {143}) /\ 999 \notin s')
        /\ sub_ok' = (s' \in SUBSET Allowed /\ s' \subseteq Allowed /\ {0, 128} \subseteq (s' \cup {0, 128}))
        /\ filt' = {y \in s' : y >= 64}
        /\ mapped' = {y \div 64 : y \in s'}
        /\ eq_ok' = (filt' = (s' \cap (64..143)) /\ (s' \ filt') = (s' \cap (0..63)))
    \/ /\ s # {}
       /\ \E x \in s :
            /\ x >= 128
            /\ s' = s \ {x}
            /\ card' = Cardinality(s')
            /\ mem' = (x \in s')
            /\ sub_ok' = (s' \subseteq s)
            /\ filt' = {y \in s' : y >= 64}
            /\ mapped' = {y \div 64 : y \in s'}
            /\ eq_ok' = (s' # s)
Spec == Init /\ [][Next]_<<s, card, mem, sub_ok, eq_ok, filt, mapped>>
====
"#;

const MULTIWORD_SKIP_CHOOSE_SPEC: &str = r#"---- MODULE MultiwordSkipChoose ----
EXTENDS Integers, FiniteSets
VARIABLES s, picked, has_high, all_even
U == 0..199
InitSet == {0, 2, 63, 64, 127, 128, 199}
TypeOK ==
    /\ s \in SUBSET U
    /\ picked \in 0..199
    /\ has_high \in BOOLEAN
    /\ all_even \in BOOLEAN
Init ==
    /\ s = InitSet
    /\ picked = 0
    /\ has_high = TRUE
    /\ all_even = FALSE
Next ==
    \E x \in s :
        /\ x >= 128
        /\ s' = s \ {x}
        /\ picked' = CHOOSE y \in s : y >= 64
        /\ has_high' = (\E y \in s' : y >= 128)
        /\ all_even' = (\A y \in s' : y % 2 = 0)
Spec == Init /\ [][Next]_<<s, picked, has_high, all_even>>
====
"#;

const MULTIWORD_CROSS_SPEC: &str = r#"---- MODULE MultiwordCross ----
EXTENDS Integers, FiniteSets
VARIABLES big, small, mid, ok_sub, ok_eq, ok_cap, ok_diff
BigU == 0..143
SmallU == {0, 1, 63}
MidU == 60..130
TypeOK ==
    /\ big \in SUBSET BigU
    /\ small \in SUBSET SmallU
    /\ mid \in SUBSET MidU
    /\ ok_sub \in BOOLEAN
    /\ ok_eq \in BOOLEAN
    /\ ok_cap \in BOOLEAN
    /\ ok_diff \in BOOLEAN
Init ==
    /\ big = {0, 63, 64, 128}
    /\ small = {0, 63}
    /\ mid = {63, 64, 128}
    /\ ok_sub = FALSE
    /\ ok_eq = FALSE
    /\ ok_cap = FALSE
    /\ ok_diff = FALSE
Next ==
    /\ \E x \in {0, 63, 64, 128} :
        /\ small' = (IF x \in SmallU THEN small \cup {x} ELSE small)
        /\ mid' = (IF x \in MidU THEN mid \cup {x} ELSE mid)
        /\ big' = (small' \cup mid')
        /\ ok_sub' = (small' \subseteq big' /\ ~(big' \subseteq small') /\ ~(mid' \subseteq small'))
        /\ ok_eq' = ((small' = mid') = FALSE /\ (big' = big') /\ (small' = (big' \cap SmallU)))
        /\ ok_cap' = (Cardinality(big' \cap mid') = Cardinality(mid'))
        /\ ok_diff' = (Cardinality((big' \ mid') \cap small') = 1)
Spec == Init /\ [][Next]_<<big, small, mid, ok_sub, ok_eq, ok_cap, ok_diff>>
====
"#;

const MULTIWORD_STORE_REMAP_SPEC: &str = r#"---- MODULE MultiwordStoreRemap ----
EXTENDS Integers
VARIABLES big, small
BigU == 0..143
SmallU == {0, 1, 63}
TypeOK == big \in SUBSET BigU /\ small \in SUBSET SmallU
Init == big = {} /\ small = {}
Next ==
    \/ /\ small = {}
       /\ small' = {0, 63}
       /\ big' = small'
    \/ /\ big \subseteq SmallU
       /\ small' = big
       /\ big' = big \cup {128}
Spec == Init /\ [][Next]_<<big, small>>
====
"#;

const MULTIWORD_RECORD_KEYS_SPEC: &str = r#"---- MODULE MultiwordRecordKeys ----
EXTENDS Integers, FiniteSets
VARIABLES msgs, count, has_hi
Msg == [k : 0..71, v : {"a", "b"}]
TypeOK == msgs \in SUBSET Msg /\ count \in 0..10 /\ has_hi \in BOOLEAN
Init == msgs = {} /\ count = 0 /\ has_hi = FALSE
Next ==
    \E k \in {0, 31, 32, 63, 64, 71} :
        LET m == [k |-> k, v |-> IF k % 2 = 0 THEN "a" ELSE "b"]
        IN /\ msgs' = msgs \cup {m}
           /\ count' = Cardinality(msgs')
           /\ has_hi' = (\E x \in msgs' : x.k >= 64)
Spec == Init /\ [][Next]_<<msgs, count, has_hi>>
====
"#;

const MULTIWORD_CFG: &str = "SPECIFICATION Spec\nINVARIANT TypeOK\n";

#[test]
fn multiword_subset_ops_match_interpreter() {
    let _shape = probe_clean(
        "ops",
        "MultiwordOps",
        MULTIWORD_OPS_SPEC,
        MULTIWORD_CFG,
        128,
    );
}

#[test]
fn multiword_skip_and_choose_propagate_across_words() {
    let _shape = probe_clean(
        "skip_choose",
        "MultiwordSkipChoose",
        MULTIWORD_SKIP_CHOOSE_SPEC,
        MULTIWORD_CFG,
        64,
    );
}

#[test]
fn multiword_cross_universe_algebra_and_eq_match_interpreter() {
    let _shape = probe_clean(
        "cross",
        "MultiwordCross",
        MULTIWORD_CROSS_SPEC,
        MULTIWORD_CFG,
        64,
    );
}

#[test]
fn multiword_store_remap_both_directions_matches_interpreter() {
    let _shape = probe_clean(
        "remap",
        "MultiwordStoreRemap",
        MULTIWORD_STORE_REMAP_SPEC,
        MULTIWORD_CFG,
        32,
    );
}

#[test]
fn multiword_record_elements_match_interpreter() {
    let _shape = probe_clean(
        "rcd",
        "MultiwordRecordKeys",
        MULTIWORD_RECORD_KEYS_SPEC,
        MULTIWORD_CFG,
        64,
    );
}

#[test]
fn multiword_choose_no_match_traps() {
    const NO_MATCH: &str = r#"---- MODULE MultiwordChooseTrap ----
EXTENDS Integers
VARIABLES s, p
U == 0..143
TypeOK == s \in SUBSET U /\ p \in 0..143
Init == s = {0, 64, 128} /\ p = 0
Next == s' = s /\ p' = CHOOSE y \in s : y = 99
Spec == Init /\ [][Next]_<<s, p>>
====
"#;
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec(
        "choose_trap",
        "MultiwordChooseTrap",
        NO_MATCH,
        MULTIWORD_CFG,
    );
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "MultiwordChooseTrap".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    let compiled = tool.compile_flat(&layout).expect("compile");
    let mut engine = Reference::new(compiled);
    let mut state = vec![0u64; layout.slots()];
    for var in layout.vars() {
        if let tla_layout::Kind::Subset { .. } = var.ty.kind() {
            state[var.offset] = 1;
            state[var.offset + 1] = 1;
            state[var.offset + 2] = 1;
        }
    }
    let mut out = Vec::new();
    let mut parents = Vec::new();
    let err = engine
        .expand_level(&state, &mut out, &mut parents)
        .expect_err("CHOOSE no-match should trap");
    let msg = err.to_string();
    assert!(
        msg.contains("CHOOSE found no element"),
        "unexpected trap: {msg}"
    );
}

#[test]
fn multiword_setdiff_const_outside_universe_refuses() {
    const DIFF_OOB: &str = r#"---- MODULE MultiwordDiffOob ----
EXTENDS Integers
VARIABLES s, d
U == 0..143
TypeOK == s \in SUBSET U /\ d \in SUBSET U
Init == s = {0, 64} /\ d = {}
Next == s' = s /\ d' = ({0, 999} \ s)
Spec == Init /\ [][Next]_<<s, d>>
====
"#;
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) =
        write_spec("diff_oob", "MultiwordDiffOob", DIFF_OOB, MULTIWORD_CFG);
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "MultiwordDiffOob".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    let Err(refusals) = tool.compile_flat(&layout) else {
        panic!("const lhs outside universe must refuse");
    };
    assert!(
        refusals
            .iter()
            .any(|r| r.reason.contains("outside the typed universe")),
        "unexpected refusals: {refusals:?}"
    );
}

#[test]
fn paxos_commit_compiles_and_matches_interpreter_sample() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("benchmark/tlaplus-examples/specifications/transaction_commit");
    let tla_path = base.join("PaxosCommit.tla");
    let cfg_path = base.join("PaxosCommit.cfg");
    if !tla_path.exists() || !cfg_path.exists() {
        return;
    }
    let _guard = SHAPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 500,
        learn: 0,
        flat: true,
        engine: Some(capture_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { states, flat, .. } = out else {
        panic!("PaxosCommit did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "refusals: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "diffs: {:?}", report.diffs);
    assert!(report.compared > 0, "expected compared states");
    assert!(report.successors > 0, "expected compared successors");
    assert_eq!(report.holds, report.compared, "holds != compared");
    let (state_slots, scratch_slots, regs) = LAST_SHAPE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expect("captured shape");
    eprintln!("PaxosCommit: states={states} report={report:?} state={state_slots} scratch={scratch_slots} regs={regs}");
    assert!(state_slots <= 128, "state_slots {state_slots} > 128");
    assert!(scratch_slots <= 512, "scratch_slots {scratch_slots} > 512");
    assert!(regs <= 16384, "regs {regs} > 16384");
}

fn compile_expect_refusal(tag: &str, name: &str, tla: &str) {
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, MULTIWORD_CFG);
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: name.to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    assert!(tool.compile_flat(&layout).is_err(), "{name} must refuse");
}

#[test]
fn setdiff_const_oob_1word_and_union_cap_refuse() {
    const DIFF64: &str = "---- MODULE Diff64Oob ----\nEXTENDS Integers, FiniteSets\nVARIABLES s, c\nTypeOK == s \\in SUBSET (0..63) /\\ c \\in 0..10\nInit == s = {} /\\ c = 0\nNext == s' = s /\\ c' = Cardinality({0, 999} \\ s)\nSpec == Init /\\ [][Next]_<<s, c>>\n====\n";
    const INCOMP_EQ: &str = "---- MODULE IncompEq ----\nEXTENDS Integers\nVARIABLES s, b\nTypeOK == s \\in SUBSET (0..143) /\\ b \\in BOOLEAN\nInit == s = {0} /\\ b = FALSE\nNext == s' = s /\\ b' = (s # 42)\nSpec == Init /\\ [][Next]_<<s, b>>\n====\n";
    const INCOMP_SUB: &str = "---- MODULE IncompSub ----\nEXTENDS Integers\nVARIABLES s, b\nTypeOK == s \\in SUBSET (0..143) /\\ b \\in BOOLEAN\nInit == s = {0} /\\ b = FALSE\nNext == s' = s /\\ b' = ({\"hello\"} \\subseteq s)\nSpec == Init /\\ [][Next]_<<s, b>>\n====\n";
    const UNION_CAP: &str = "---- MODULE UnionCap ----\nEXTENDS Integers\nVARIABLES a, b, ok\nTypeOK == a \\in SUBSET (0..2999) /\\ b \\in SUBSET (3000..5999) /\\ ok \\in BOOLEAN\nInit == a = {0} /\\ b = {3000} /\\ ok = FALSE\nNext == a' = a /\\ b' = b /\\ ok' = (3000 \\in (a \\cup b))\nSpec == Init /\\ [][Next]_<<a, b, ok>>\n====\n";
    compile_expect_refusal("diff64", "Diff64Oob", DIFF64);
    compile_expect_refusal("incomp_eq", "IncompEq", INCOMP_EQ);
    compile_expect_refusal("incomp_sub", "IncompSub", INCOMP_SUB);
    compile_expect_refusal("union_cap", "UnionCap", UNION_CAP);
}

#[test]
fn nonstrict_cap_diff_and_subseteq_enum_match_interpreter() {
    const SPEC: &str = r#"---- MODULE NonStrictOps ----
EXTENDS Integers, FiniteSets
VARIABLES mid, x, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ x \in {0, 63, 128} /\ ok \in BOOLEAN
Init == mid = {63, 64, 128} /\ x = 0 /\ ok = TRUE
Next ==
    /\ mid' = mid \ {x}
    /\ x' = IF x = 0 THEN 63 ELSE IF x = 63 THEN 128 ELSE 0
    /\ ok' = (((mid \cap {x}) = {}) = (x = 0) /\ ({x} \subseteq mid) = (x # 0) /\ (({x} \cap mid) = {}) = (x = 0))
Spec == Init /\ [][Next]_<<mid, x, ok>>
====
"#;
    let _ = probe_clean("nonstrict", "NonStrictOps", SPEC, MULTIWORD_CFG, 16);
}

#[test]
fn boundary_64_65_520_words_and_1word_cross_eq() {
    const SPEC: &str = r#"---- MODULE MultiwordBounds ----
EXTENDS Integers, FiniteSets
VARIABLES s64, s65, s520, a, b, ok
TypeOK ==
    /\ s64 \in SUBSET (0..63)
    /\ s65 \in SUBSET (0..64)
    /\ s520 \in SUBSET (0..519)
    /\ a \in SUBSET {1, 2, 3}
    /\ b \in SUBSET {2, 3, 4}
    /\ ok \in BOOLEAN
Init == s64 = {0, 63} /\ s65 = {0, 63, 64} /\ s520 = {0, 64, 519} /\ a = {2, 3} /\ b = {2, 3} /\ ok = TRUE
Next ==
    /\ s64' = s64 \cup {1}
    /\ s65' = {y \in s65 \cup {64} : y >= 0}
    /\ s520' = (s520 \cup {255}) \ {64}
    /\ a' = a
    /\ b' = b
    /\ ok' = (a = b /\ Cardinality(s520') = 3 /\ s520' \subseteq (s520 \cup {255}) /\ s520' \in SUBSET (0..519) /\ ~(s520' \in SUBSET (0..518)))
Spec == Init /\ [][Next]_<<s64, s65, s520, a, b, ok>>
====
"#;
    let _ = probe_clean("bounds", "MultiwordBounds", SPEC, MULTIWORD_CFG, 16);
}

#[test]
fn interval_index_1048576_does_not_collide_with_absent() {
    const SPEC: &str = r#"---- MODULE AbsentInterval ----
EXTENDS Integers
VARIABLES f, k, v
Init == f = [i \in 0..0 |-> FALSE] /\ k = 0 /\ v = FALSE
Next == f' = f /\ k' = 1048576 /\ v' = f[k']
Spec == Init /\ [][Next]_<<f, k, v>>
====
"#;
    const CFG: &str = "SPECIFICATION Spec\n";
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec("absent_idx", "AbsentInterval", SPEC, CFG);
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "AbsentInterval".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let f_ty = tla_layout::FiniteType::fcn(
        tla_layout::Domain::Interval {
            low: 0,
            high: 1_048_576,
        },
        tla_layout::FiniteType::bool(),
    )
    .expect("f_ty");
    let k_ty = tla_layout::FiniteType::enumeration(
        tla_layout::Universe::new(vec![
            tla_value::Value::Int(0),
            tla_value::Value::Int(1_048_576),
        ])
        .expect("k_univ"),
    );
    let layout = tla_layout::StateLayout::new(vec![
        (tla_intern::intern("f"), f_ty),
        (tla_intern::intern("k"), k_ty),
        (tla_intern::intern("v"), tla_layout::FiniteType::bool()),
    ])
    .expect("layout");
    let compiled = tool.compile_flat(&layout).expect("compile");
    let mut engine = Reference::new(compiled);
    let mut state = vec![0u64; layout.slots()];
    let f_var = &layout.vars()[0];
    let v_var = &layout.vars()[2];
    state[f_var.offset + 1_048_576] = 1;
    let mut out = Vec::new();
    let mut parents = Vec::new();
    engine
        .expand_level(&state, &mut out, &mut parents)
        .expect("index 1048576 must not trap");
    assert!(!out.is_empty(), "expected successor");
    assert_eq!(out[v_var.offset], 1, "expected v' = TRUE");
}
