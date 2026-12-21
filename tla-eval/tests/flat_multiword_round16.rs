use std::path::PathBuf;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3d_r16_{tag}_{}", std::process::id()));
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
fn round16_primed_read_under_equal_catches_out_of_layout_exit() {
    const SPEC: &str = r#"---- MODULE R16MultiwordMissedLayoutExit ----
EXTENDS Integers
VARIABLES mid, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ ok \in BOOLEAN
Init == mid = {63} /\ ok = FALSE
Next ==
    \/ ( /\ mid' = {0}
         /\ mid' # {}
         /\ ok' = TRUE )
    \/ ( /\ mid' = {63}
         /\ ok' = TRUE )
Spec == Init /\ [][Next]_<<mid, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    let _gate = tla_intern::exclusive();
    let (_tmp, tool) = construct_tool("r16_missed", "R16MultiwordMissedLayoutExit", SPEC, cfg);
    let layout = tool.infer_layout().layout.expect("inferred layout");
    if let Ok(compiled) = tool.compile_flat(&layout) {
        let mid_tok = tla_intern::intern("mid");
        let init_vals: Vec<tla_value::Value> = tool
            .variable_toks()
            .into_iter()
            .map(|tok| {
                if tok == mid_tok {
                    tla_value::Value::set(vec![tla_value::Value::Int(63)], true)
                } else {
                    tla_value::Value::Bool(false)
                }
            })
            .collect();
        let mut state = vec![0u64; layout.slots()];
        layout.encode(&init_vals, &mut state).expect("encode init");
        let mut machine = tla_flat::Machine::new(compiled.next);
        let mut out = Vec::new();
        assert!(
            machine.successors(&state, &mut out).is_err(),
            "R16MultiwordMissedLayoutExit must trap on mid' = {{0}} layout exit"
        );
    }
}

#[test]
fn round16_except_rvalue_and_overwritten_clause_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R16MultiwordExceptRvalueAndOverwriteTrap ----
EXTENDS Integers
VARIABLES r, ro, x, out_s, ok
MidU == 60..130
TypeOK ==
    /\ r \in [s : SUBSET MidU, a : 0..0, b : BOOLEAN]
    /\ ro \in [inner : [a : 0..0], s : SUBSET MidU]
    /\ x \in 0..1
    /\ out_s \in SUBSET MidU
    /\ ok \in BOOLEAN
Init ==
    /\ r = [s |-> {63, 129}, a |-> 0, b |-> TRUE]
    /\ ro = [inner |-> [a |-> 0], s |-> {63, 129}]
    /\ x = 1
    /\ out_s = {63}
    /\ ok = TRUE
Sub == [r EXCEPT !.a = x].b /\ UNCHANGED <<r, ro, x, out_s, ok>>
Next ==
    /\ r' = [r EXCEPT !.s = {0}, !.s = {63, 129}]
    /\ ro' = ro
    /\ x' = 1 - x
    /\ out_s' = [ro EXCEPT !.inner = [a |-> x]].s
    /\ ok' = ([r EXCEPT !.a = x].b /\ ENABLED Sub)
Spec == Init /\ [][Next]_<<r, ro, x, out_s, ok>>
====
"#;
    const OVERWRITE: &str = r#"---- MODULE R16ExceptOverwrite ----
EXTENDS Integers
VARIABLES r, ok
MidU == 60..130
TypeOK == r \in [s : SUBSET MidU, a : 0..0, b : BOOLEAN] /\ ok \in BOOLEAN
Init == r = [s |-> {63, 129}, a |-> 0, b |-> TRUE] /\ ok = TRUE
Next == r' = [r EXCEPT !.s = {0}, !.s = {63, 129}] /\ ok' = ok
Spec == Init /\ [][Next]_<<r, ok>>
====
"#;
    const NESTED_NON_SUBSET: &str = r#"---- MODULE R16ExceptNestedNonSubset ----
EXTENDS Integers
VARIABLES ro, x, out_s
MidU == 60..130
TypeOK == ro \in [inner : [a : 0..0], s : SUBSET MidU] /\ x \in 0..1 /\ out_s \in SUBSET MidU
Init == ro = [inner |-> [a |-> 0], s |-> {63, 129}] /\ x = 1 /\ out_s = {63}
Next == ro' = ro /\ x' = 1 - x /\ out_s' = [ro EXCEPT !.inner = [a |-> x]].s
Spec == Init /\ [][Next]_<<ro, x, out_s>>
====
"#;
    const RVALUE_ENABLED: &str = r#"---- MODULE R16ExceptRvalueEnabled ----
EXTENDS Integers
VARIABLES r, x, ok
MidU == 60..130
TypeOK == r \in [s : SUBSET MidU, a : 0..0, b : BOOLEAN] /\ x \in 0..1 /\ ok \in BOOLEAN
Init == r = [s |-> {63, 129}, a |-> 0, b |-> TRUE] /\ x = 1 /\ ok = TRUE
Sub == [r EXCEPT !.a = x].b /\ UNCHANGED <<r, x, ok>>
Next == r' = r /\ x' = 1 - x /\ ok' = ([r EXCEPT !.a = x].b /\ ENABLED Sub)
Spec == Init /\ [][Next]_<<r, x, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    for (tag, name, tla) in [
        (
            "r16_full_exc",
            "R16MultiwordExceptRvalueAndOverwriteTrap",
            FULL,
        ),
        ("r16_overwrite", "R16ExceptOverwrite", OVERWRITE),
        (
            "r16_nested_ns",
            "R16ExceptNestedNonSubset",
            NESTED_NON_SUBSET,
        ),
        ("r16_rval_en", "R16ExceptRvalueEnabled", RVALUE_ENABLED),
    ] {
        let LayoutProbe::Checked { flat, .. } = probe(tag, name, tla, cfg, 0) else {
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
fn round16_rfs_body_and_seq_rvalues_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R16RfsAndSeqRvalueSpuriousTrap ----
EXTENDS Integers, Sequences
VARIABLES q, x, y, ok
f[k \in {0, 1}] ==
    IF k = 0 THEN 0
    ELSE (IF Len(q) = 1 THEN (q \o <<x>>)[2] ELSE 0) + f[0]
TypeOK == x \in 0..1 /\ y \in 0..1 /\ ok \in BOOLEAN
Safe == (Len(q) = 1) => (f[1] = 1)
Init == q = <<0>> /\ x = 1 /\ y = 1 /\ ok = TRUE
Next ==
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE <<0>>)
    /\ x' = x
    /\ y' = (IF Len(q) = 1 THEN (q \o <<x>>)[2] ELSE 1)
    /\ ok' = ((Len(q) < 2) => (Len(Append(q, x)) > 1))
Spec == Init /\ [][Next]_<<q, x, y, ok>>
====
"#;
    const CONCAT_IDX: &str = r#"---- MODULE R16SeqConcatIdx ----
EXTENDS Integers, Sequences
VARIABLES q, x, y
TypeOK == x \in 0..1 /\ y \in 0..1
Init == q = <<0>> /\ x = 1 /\ y = 1
Next ==
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE <<0>>)
    /\ x' = x
    /\ y' = (IF Len(q) = 1 THEN (q \o <<x>>)[2] ELSE 1)
Spec == Init /\ [][Next]_<<q, x, y>>
====
"#;
    const LEN_APPEND: &str = r#"---- MODULE R16SeqLenAppend ----
EXTENDS Integers, Sequences
VARIABLES q, x, ok
TypeOK == x \in 0..1 /\ ok \in BOOLEAN
Init == q = <<0>> /\ x = 1 /\ ok = TRUE
Next ==
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE <<0>>)
    /\ x' = x
    /\ ok' = ((Len(q) < 2) => (Len(Append(q, x)) > 1))
Spec == Init /\ [][Next]_<<q, x, ok>>
====
"#;
    for (tag, name, tla, cfg) in [
        (
            "r16_rfs_seq",
            "R16RfsAndSeqRvalueSpuriousTrap",
            FULL,
            "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n",
        ),
        (
            "r16_cat_idx",
            "R16SeqConcatIdx",
            CONCAT_IDX,
            "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        ),
        (
            "r16_len_app",
            "R16SeqLenAppend",
            LEN_APPEND,
            "SPECIFICATION Spec\nINVARIANT TypeOK\n",
        ),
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
fn round17_except_base_and_non_subset_rvalue_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R17MultiwordExceptBaseAndNonSubsetRvalueTrap ----
EXTENDS Integers
VARIABLES mid, r, ro, x, ok
MidU == 60..130
TypeOK ==
    /\ mid \in SUBSET MidU
    /\ r \in [a : 0..0, b : BOOLEAN]
    /\ ro \in [inner : [a : 0..0], s : SUBSET MidU]
    /\ x \in 0..1
    /\ ok \in BOOLEAN
Init ==
    /\ mid = {63, 129}
    /\ r = [a |-> 0, b |-> TRUE]
    /\ ro = [inner |-> [a |-> 0], s |-> {63, 129}]
    /\ x = 1
    /\ ok = TRUE
Sub == [r EXCEPT !.a = x].b /\ UNCHANGED <<mid, r, ro, x, ok>>
Next ==
    /\ mid' = mid
    /\ r' = r
    /\ ro' = [ro EXCEPT !.inner = [[a |-> x] EXCEPT !.a = 0]]
    /\ x' = 1 - x
    /\ ok' = ([r EXCEPT !.a = x].b /\ ENABLED Sub)
Spec == Init /\ [][Next]_<<mid, r, ro, x, ok>>
====
"#;
    const BASE_OVERWRITE: &str = r#"---- MODULE R17ExceptBaseOverwrite ----
EXTENDS Integers
VARIABLES mid, ro, x
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ ro \in [inner : [a : 0..0], s : SUBSET MidU] /\ x \in 0..1
Init == mid = {63, 129} /\ ro = [inner |-> [a |-> 0], s |-> {63, 129}] /\ x = 1
Next == mid' = mid /\ ro' = [ro EXCEPT !.inner = [[a |-> x] EXCEPT !.a = 0]] /\ x' = 1 - x
Spec == Init /\ [][Next]_<<mid, ro, x>>
====
"#;
    const RVALUE_NON_SUBSET: &str = r#"---- MODULE R17ExceptRvalueNonSubset ----
EXTENDS Integers
VARIABLES mid, r, x, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ r \in [a : 0..0, b : BOOLEAN] /\ x \in 0..1 /\ ok \in BOOLEAN
Init == mid = {63, 129} /\ r = [a |-> 0, b |-> TRUE] /\ x = 1 /\ ok = TRUE
Next == mid' = mid /\ r' = r /\ x' = 1 - x /\ ok' = [r EXCEPT !.a = x].b
Spec == Init /\ [][Next]_<<mid, r, x, ok>>
====
"#;
    const ENABLED_SUB: &str = r#"---- MODULE R17ExceptEnabledSub ----
EXTENDS Integers
VARIABLES mid, r, x, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ r \in [a : 0..0, b : BOOLEAN] /\ x \in 0..1 /\ ok \in BOOLEAN
Init == mid = {63, 129} /\ r = [a |-> 0, b |-> TRUE] /\ x = 1 /\ ok = TRUE
Sub == [r EXCEPT !.a = x].b /\ UNCHANGED <<mid, r, x, ok>>
Next == mid' = mid /\ r' = r /\ x' = 1 - x /\ ok' = ENABLED Sub
Spec == Init /\ [][Next]_<<mid, r, x, ok>>
====
"#;
    const RECORD_BASE_WRAP: &str = r#"---- MODULE R17ExceptRecordBaseWrap ----
EXTENDS Integers
VARIABLES ro, x
MidU == 60..130
TypeOK == ro \in [inner : [a : 0..0], s : SUBSET MidU] /\ x \in 0..1
Init == ro = [inner |-> [a |-> 0], s |-> {63}] /\ x = 1
Next == ro' = [inner |-> [[a |-> x] EXCEPT !.a = 0], s |-> {63}] /\ x' = 1 - x
Spec == Init /\ [][Next]_<<ro, x>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    for (tag, name, tla) in [
        (
            "r17_full_exc",
            "R17MultiwordExceptBaseAndNonSubsetRvalueTrap",
            FULL,
        ),
        ("r17_base_ov", "R17ExceptBaseOverwrite", BASE_OVERWRITE),
        ("r17_rval_ns", "R17ExceptRvalueNonSubset", RVALUE_NON_SUBSET),
        ("r17_en_sub", "R17ExceptEnabledSub", ENABLED_SUB),
        ("r17_rec_wrap", "R17ExceptRecordBaseWrap", RECORD_BASE_WRAP),
    ] {
        let LayoutProbe::Checked { flat, .. } = probe(tag, name, tla, cfg, 0) else {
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
fn round17_wrapped_seq_tail_and_member_never_trap_spuriously() {
    const FULL: &str = r#"---- MODULE R17WrappedSeqTailAndMemberSpuriousTrap ----
EXTENDS Integers, Sequences
VARIABLES mid, q, x, y, ok
MidU == 60..130
Push(s, v) == Append(s, v)
TypeOK == mid \in SUBSET MidU /\ x \in 0..1 /\ y \in 0..0 /\ ok \in BOOLEAN
Init == mid = {63, 129} /\ q = <<0>> /\ x = 1 /\ y = 0 /\ ok = TRUE
Next ==
    /\ mid' = mid
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE Tail(Append(<<x>>, 0)))
    /\ x' = 1 - x
    /\ y' = (IF Len(q) = 1 THEN Push(q, x)[1] ELSE 0)
    /\ ok' = (IF Len(q) = 1 THEN (Append(q, x) \in {<<0, 1>>}) ELSE TRUE)
Spec == Init /\ [][Next]_<<mid, q, x, y, ok>>
====
"#;
    const PUSH_IDX: &str = r#"---- MODULE R17SeqPushIdx ----
EXTENDS Integers, Sequences
VARIABLES mid, q, x, y
MidU == 60..130
Push(s, v) == Append(s, v)
TypeOK == mid \in SUBSET MidU /\ x \in 0..1 /\ y \in 0..0
Init == mid = {63, 129} /\ q = <<0>> /\ x = 1 /\ y = 0
Next ==
    /\ mid' = mid
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE <<0>>)
    /\ x' = 1 - x
    /\ y' = (IF Len(q) = 1 THEN Push(q, x)[1] ELSE 0)
Spec == Init /\ [][Next]_<<mid, q, x, y>>
====
"#;
    const TAIL_APPEND: &str = r#"---- MODULE R17SeqTailAppend ----
EXTENDS Integers, Sequences
VARIABLES mid, q, x
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ x \in 0..1
Init == mid = {63, 129} /\ q = <<0>> /\ x = 1
Next ==
    /\ mid' = mid
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE Tail(Append(<<x>>, 0)))
    /\ x' = 1 - x
Spec == Init /\ [][Next]_<<mid, q, x>>
====
"#;
    const APPEND_MEMBER: &str = r#"---- MODULE R17SeqAppendMember ----
EXTENDS Integers, Sequences
VARIABLES mid, q, x, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ x \in 0..1 /\ ok \in BOOLEAN
Init == mid = {63, 129} /\ q = <<0>> /\ x = 1 /\ ok = TRUE
Next ==
    /\ mid' = mid
    /\ q' = (IF Len(q) = 1 THEN <<0, 0>> ELSE <<0>>)
    /\ x' = 1 - x
    /\ ok' = (IF Len(q) = 1 THEN (Append(q, x) \in {<<0, 1>>}) ELSE TRUE)
Spec == Init /\ [][Next]_<<mid, q, x, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    for (tag, name, tla) in [
        (
            "r17_seq_full",
            "R17WrappedSeqTailAndMemberSpuriousTrap",
            FULL,
        ),
        ("r17_push_idx", "R17SeqPushIdx", PUSH_IDX),
        ("r17_tail_app", "R17SeqTailAppend", TAIL_APPEND),
        ("r17_app_mem", "R17SeqAppendMember", APPEND_MEMBER),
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
fn round18_dead_branch_at_and_primed_never_trap_spuriously() {
    const SPEC: &str = r#"---- MODULE R18DeadBranchAtAndPrimedSpuriousTrap ----
EXTENDS Integers
VARIABLES mid, r, x
MidU == 60..130
TypeOK ==
    /\ mid \in SUBSET MidU
    /\ r \in [s : SUBSET MidU, a : 0..1]
    /\ x \in 0..1
Init ==
    /\ mid = {63, 129}
    /\ r = [s |-> {63, 129}, a |-> 1]
    /\ x = 1
Next ==
    \/ /\ mid' = {0}
       /\ r' = [r EXCEPT !.a = 1 - @]
       /\ x' = x
       /\ FALSE
    \/ /\ mid' = {0}
       /\ [r EXCEPT !.a = 1 - @].a = 2
       /\ r' = r
       /\ x' = x
    \/ /\ mid' = {0}
       /\ r' = r
       /\ x' = x
       /\ x' = 2
    \/ /\ r' = [r EXCEPT !.s = {0}, !.a = 1 - @]
       /\ mid' = mid
       /\ x' = x
       /\ FALSE
    \/ /\ mid' = {63}
       /\ r' = [r EXCEPT !.a = 1 - @]
       /\ x' = 1 - x
Spec == Init /\ [][Next]_<<mid, r, x>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    let LayoutProbe::Checked { states, flat, .. } = probe(
        "r18_at_primed",
        "R18DeadBranchAtAndPrimedSpuriousTrap",
        SPEC,
        cfg,
        0,
    ) else {
        panic!("R18DeadBranchAtAndPrimedSpuriousTrap probe did not check");
    };
    let report = flat.expect("flat report");
    assert_eq!(states, 3);
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert_eq!(report.skipped, 0, "{report:?}");
}
