use std::path::PathBuf;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3d_r14_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

fn probe(tag: &str, name: &str, tla: &str, cfg: &str, learn: usize) -> LayoutProbe {
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 1000,
        learn,
        flat: true,
        engine: None,
        bench: 0,
    })
}

fn construct_tool(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, tla_eval::tool::Tool) {
    let (tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: name.to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    (tmp, tool)
}

#[test]
fn round14_strict_intermediate_multiword_set_ops_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R14MultiwordStrictSetWantSpuriousTrap ----
EXTENDS Integers, FiniteSets
VARIABLES mid, s, x, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ s \in SUBSET {0, 1} /\ x \in {0, 63} /\ ok \in BOOLEAN
Init == mid = {63} /\ s = {1} /\ x = 0 /\ ok = TRUE
Next ==
    /\ mid' = mid /\ s' = s
    /\ x' = (IF x = 0 THEN 63 ELSE 0)
    /\ ok' = ((x \in (mid \cup {x})) /\ ((x = 0) => (0 \in ({x} \ mid))) /\ (5000 \in (mid \cup {y * 5000 : y \in s})))
Spec == Init /\ [][Next]_<<mid, s, x, ok>>
====
"#;
    const SAFE_OPS: &str = r#"---- MODULE R14MultiwordStrictSetSafeOps ----
EXTENDS Integers, FiniteSets
VARIABLES mid, x, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ x \in {0, 63} /\ ok \in BOOLEAN
Init == mid = {63} /\ x = 0 /\ ok = TRUE
Next ==
    /\ mid' = mid
    /\ x' = (IF x = 0 THEN 63 ELSE 0)
    /\ ok' = ((x \in (mid \cup {x})) /\ ((x = 0) => (0 \in ({x} \ mid))))
Spec == Init /\ [][Next]_<<mid, x, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";

    let LayoutProbe::Checked { flat, .. } = probe(
        "r14_safe_ops",
        "R14MultiwordStrictSetSafeOps",
        SAFE_OPS,
        cfg,
        0,
    ) else {
        panic!("safe ops probe did not check");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert_eq!(report.skipped, 0, "{report:?}");

    let _gate = tla_intern::exclusive();
    let (_tmp, tool) = construct_tool(
        "r14_full",
        "R14MultiwordStrictSetWantSpuriousTrap",
        FULL,
        cfg,
    );
    let layout = tool.infer_layout().layout.expect("inferred layout");
    assert!(
        tool.compile_flat(&layout).is_err(),
        "R14MultiwordStrictSetWantSpuriousTrap must refuse"
    );
}

#[test]
fn round14_scratch_rvalue_composites_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R14MultiwordScratchRvalueSpuriousTrap ----
EXTENDS Integers, Sequences
VARIABLES r, r0, q, s, x, ok
MidU == 60..130
TypeOK ==
    /\ r \in [s : SUBSET MidU]
    /\ r0 \in [a : 0..0]
    /\ s \in SUBSET {0, 63}
    /\ x \in 0..1
    /\ ok \in BOOLEAN
Init == r = [s |-> {63}] /\ r0 = [a |-> 0] /\ q = <<60..125>> /\ s = {0} /\ x = 1 /\ ok = TRUE
Next ==
    /\ r' = r /\ r0' = r0
    /\ q' = (IF x = 1 THEN <<{63, 130}>> ELSE <<60..125>>)
    /\ s' = (IF s = {0} THEN {63} ELSE {0})
    /\ x' = 1 - x
    /\ ok' = ((r # [r EXCEPT !.s = s]) /\ (r # [r EXCEPT !.s = {0}]) /\ (Len(Append(q, s)) = 2) /\ (r0 # [a |-> x]))
Spec == Init /\ [][Next]_<<r, r0, q, s, x, ok>>
====
"#;
    const EXC_VAR: &str = r#"---- MODULE R14ScratchExcVar ----
EXTENDS Integers
VARIABLES r, s, ok
MidU == 60..130
TypeOK == r \in [s : SUBSET MidU] /\ s \in SUBSET {0, 63} /\ ok \in BOOLEAN
Init == r = [s |-> {63}] /\ s = {0} /\ ok = TRUE
Next == r' = r /\ s' = (IF s = {0} THEN {63} ELSE {0}) /\ ok' = (r # [r EXCEPT !.s = s])
Spec == Init /\ [][Next]_<<r, s, ok>>
====
"#;
    const EXC_LIT: &str = r#"---- MODULE R14ScratchExcLit ----
EXTENDS Integers
VARIABLES r, ok
MidU == 60..130
TypeOK == r \in [s : SUBSET MidU] /\ ok \in BOOLEAN
Init == r = [s |-> {63}] /\ ok = TRUE
Next == r' = r /\ ok' = (r # [r EXCEPT !.s = {0}])
Spec == Init /\ [][Next]_<<r, ok>>
====
"#;
    const APPEND_VAR: &str = r#"---- MODULE R14ScratchAppendVar ----
EXTENDS Integers, Sequences
VARIABLES q, s, x, ok
TypeOK == s \in SUBSET {0, 63} /\ x \in 0..1 /\ ok \in BOOLEAN
Init == q = <<60..125>> /\ s = {0} /\ x = 1 /\ ok = TRUE
Next ==
    /\ q' = (IF x = 1 THEN <<{63, 130}>> ELSE <<60..125>>)
    /\ s' = (IF s = {0} THEN {63} ELSE {0})
    /\ x' = 1 - x
    /\ ok' = (Len(Append(q, s)) = 2)
Spec == Init /\ [][Next]_<<q, s, x, ok>>
====
"#;
    const REC_CTOR: &str = r#"---- MODULE R14ScratchRecCtor ----
EXTENDS Integers
VARIABLES r0, x, ok
TypeOK == r0 \in [a : 0..0] /\ x \in 0..1 /\ ok \in BOOLEAN
Init == r0 = [a |-> 0] /\ x = 1 /\ ok = TRUE
Next == r0' = r0 /\ x' = 1 - x /\ ok' = (r0 # [a |-> x])
Spec == Init /\ [][Next]_<<r0, x, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    for (tag, name, tla) in [
        ("full", "R14MultiwordScratchRvalueSpuriousTrap", FULL),
        ("exc_var", "R14ScratchExcVar", EXC_VAR),
        ("exc_lit", "R14ScratchExcLit", EXC_LIT),
        ("append_var", "R14ScratchAppendVar", APPEND_VAR),
        ("rec_ctor", "R14ScratchRecCtor", REC_CTOR),
    ] {
        let LayoutProbe::Checked { flat, .. } = probe(tag, name, tla, cfg, 5000) else {
            panic!("{name} probe did not check");
        };
        let report = flat.expect("flat report");
        if report.compiled {
            assert!(report.diffs.is_empty(), "{name}: {:?}", report.diffs);
            assert_eq!(report.skipped, 0, "{name}: {report:?}");
        }
    }
}

#[test]
fn round15_subset_scratch_rvalues_and_enabled_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R15MultiwordScratchRvalueTrap ----
EXTENDS Integers, Sequences
VARIABLES r, ro, q, s, x, ok
MidU == 60..130
TypeOK ==
    /\ r \in [s : SUBSET MidU, b : BOOLEAN]
    /\ ro \in [inner : [s : SUBSET MidU], b : BOOLEAN]
    /\ s \in SUBSET {0, 63}
    /\ x \in {0, 63}
    /\ ok \in BOOLEAN
Init ==
    /\ r = [s |-> {63}, b |-> TRUE]
    /\ ro = [inner |-> [s |-> {63}], b |-> TRUE]
    /\ q = <<60..125>>
    /\ s = {0}
    /\ x = 0
    /\ ok = TRUE
Sub == [r EXCEPT !.s = s].b /\ UNCHANGED <<r, ro, q, s, x, ok>>
Next ==
    /\ r' = r /\ ro' = ro
    /\ q' = (IF x = 0 THEN <<{63, 130}>> ELSE <<60..125, {63}>>)
    /\ s' = (IF s = {0} THEN {63} ELSE {0})
    /\ x' = (IF x = 0 THEN 63 ELSE 0)
    /\ ok' =
        /\ [r EXCEPT !.s = {x}].b
        /\ [ro EXCEPT !.inner = [s |-> {0}]].b
        /\ ((Len(q) < 2) => (Len(Append(q, {x})) > 1))
        /\ ENABLED Sub
Spec == Init /\ [][Next]_<<r, ro, q, s, x, ok>>
====
"#;
    const EXC_ELEM: &str = r#"---- MODULE R15ExcElem ----
EXTENDS Integers
VARIABLES r, x, ok
MidU == 60..130
TypeOK == r \in [s : SUBSET MidU, b : BOOLEAN] /\ x \in {0, 63} /\ ok \in BOOLEAN
Init == r = [s |-> {63}, b |-> TRUE] /\ x = 0 /\ ok = TRUE
Next == r' = r /\ x' = (IF x = 0 THEN 63 ELSE 0) /\ ok' = [r EXCEPT !.s = {x}].b
Spec == Init /\ [][Next]_<<r, x, ok>>
====
"#;
    const NESTED_REC: &str = r#"---- MODULE R15NestedRec ----
EXTENDS Integers
VARIABLES ro, ok
MidU == 60..130
TypeOK == ro \in [inner : [s : SUBSET MidU], b : BOOLEAN] /\ ok \in BOOLEAN
Init == ro = [inner |-> [s |-> {63}], b |-> TRUE] /\ ok = TRUE
Next == ro' = ro /\ ok' = [ro EXCEPT !.inner = [s |-> {0}]].b
Spec == Init /\ [][Next]_<<ro, ok>>
====
"#;
    const APPEND_ELEM: &str = r#"---- MODULE R15AppendElem ----
EXTENDS Integers, Sequences
VARIABLES q, x, ok
TypeOK == x \in {0, 63} /\ ok \in BOOLEAN
Init == q = <<60..125>> /\ x = 0 /\ ok = TRUE
Next ==
    /\ q' = (IF x = 0 THEN <<{63, 130}>> ELSE <<60..125, {63}>>)
    /\ x' = (IF x = 0 THEN 63 ELSE 0)
    /\ ok' = ((Len(q) < 2) => (Len(Append(q, {x})) > 1))
Spec == Init /\ [][Next]_<<q, x, ok>>
====
"#;
    const ENABLED_SUB: &str = r#"---- MODULE R15EnabledSub ----
EXTENDS Integers
VARIABLES r, s, ok
MidU == 60..130
TypeOK == r \in [s : SUBSET MidU, b : BOOLEAN] /\ s \in SUBSET {0, 63} /\ ok \in BOOLEAN
Init == r = [s |-> {63}, b |-> TRUE] /\ s = {0} /\ ok = TRUE
Sub == [r EXCEPT !.s = s].b /\ UNCHANGED <<r, s, ok>>
Next == r' = r /\ s' = (IF s = {0} THEN {63} ELSE {0}) /\ ok' = ENABLED Sub
Spec == Init /\ [][Next]_<<r, s, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    for (tag, name, tla) in [
        ("r15_full", "R15MultiwordScratchRvalueTrap", FULL),
        ("r15_exc_elem", "R15ExcElem", EXC_ELEM),
        ("r15_nested_rec", "R15NestedRec", NESTED_REC),
        ("r15_append", "R15AppendElem", APPEND_ELEM),
        ("r15_enabled", "R15EnabledSub", ENABLED_SUB),
    ] {
        let LayoutProbe::Checked { flat, .. } = probe(tag, name, tla, cfg, 5000) else {
            panic!("{name} probe did not check");
        };
        let report = flat.expect("flat report");
        if report.compiled {
            assert!(report.diffs.is_empty(), "{name}: {:?}", report.diffs);
            assert_eq!(report.skipped, 0, "{name}: {report:?}");
        }
    }
}

#[test]
fn round15_rfs_subset_domain_oob_is_not_swallowed_by_skip() {
    const SPEC: &str = r#"---- MODULE R15RfsSubsetDomainSwallowed ----
EXTENDS Integers, FiniteSets
VARIABLES base, m
f[S \in SUBSET base] == Cardinality(S)
TypeOK == base \in SUBSET {1, 2} /\ m \in 0..2
Init == base = {1, 2} /\ m = 0
Next ==
    \E v \in {0, 1} :
        /\ m' = f[{v}]
        /\ v = 1
        /\ base' = base
Spec == Init /\ [][Next]_<<base, m>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    let _gate = tla_intern::exclusive();
    let (_tmp, tool) = construct_tool("r15_rfs_oob", "R15RfsSubsetDomainSwallowed", SPEC, cfg);
    let layout = tool.infer_layout().layout.expect("inferred layout");
    if let Ok(compiled) = tool.compile_flat(&layout) {
        let base_tok = tla_intern::intern("base");
        let init_vals: Vec<tla_value::Value> = tool
            .variable_toks()
            .into_iter()
            .map(|tok| {
                if tok == base_tok {
                    tla_value::Value::set(
                        vec![tla_value::Value::Int(1), tla_value::Value::Int(2)],
                        true,
                    )
                } else {
                    tla_value::Value::Int(0)
                }
            })
            .collect();
        let mut state = vec![0u64; layout.slots()];
        layout.encode(&init_vals, &mut state).expect("encode init");
        let mut machine = tla_flat::Machine::new(compiled.next);
        let mut out = Vec::new();
        assert!(
            machine.successors(&state, &mut out).is_err(),
            "R15RfsSubsetDomainSwallowed must trap instead of swallowing v=0 domain error"
        );
    }
}
