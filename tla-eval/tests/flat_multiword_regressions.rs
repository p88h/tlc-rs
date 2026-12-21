use std::path::PathBuf;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};
use tla_flat::{Compiled, Engine, Reference};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ref_engine(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
    tla_flat::validate(&compiled.next).map_err(|err| err.to_string())?;
    Ok(Box::new(Reference::new(compiled)))
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3d_r2_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

const CFG: &str = "SPECIFICATION Spec\nINVARIANT TypeOK\n";

fn probe_clean(tag: &str, name: &str, tla: &str, max_states: usize) {
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, CFG);
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states,
        learn: 0,
        flat: true,
        engine: Some(ref_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { states, flat, .. } = out else {
        panic!("{name} did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{name}: {:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{name}: {:?}", report.diffs);
    assert_eq!(report.compared, states, "{name}: compared != states");
}

fn compile_expect_err(tag: &str, name: &str, tla: &str) {
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, CFG);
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
fn soa_operand_probes_natural_universe_without_false_trap() {
    const SPEC: &str = r#"---- MODULE SoaNatural ----
EXTENDS Integers, FiniteSets
VARIABLES s, mid, x, ok
MidU == 60..130
TypeOK == s \in SUBSET {0, 1} /\ mid \in SUBSET MidU /\ x \in {0, 63} /\ ok \in BOOLEAN
Init == s = {0, 1} /\ mid = {63, 64, 128} /\ x = 0 /\ ok = TRUE
Next ==
    /\ s' = s
    /\ mid' = mid
    /\ x' = IF x = 0 THEN 63 ELSE 0
    /\ ok' = ((~({y * 100 : y \in s} \subseteq mid)) /\ (Cardinality(mid \cup {y * 100 : y \in s}) = 5) /\ (({x} \cap {y \div 64 : y \in mid}) = {}) /\ (({y * 100 : y \in s} \ mid) = {0, 100}))
Spec == Init /\ [][Next]_<<s, mid, x, ok>>
====
"#;
    probe_clean("soa_nat", "SoaNatural", SPEC, 8);
}

#[test]
fn subseteq_enum_lhs_evaluates_rhs_and_checks_comparability() {
    const EMPTY_PRIME: &str = "---- MODULE EmptyPrime ----\nEXTENDS Integers\nVARIABLES s, ok\nTypeOK == s \\in SUBSET (0..10) /\\ ok \\in BOOLEAN\nInit == s = {} /\\ ok = TRUE\nNext == ({} \\subseteq s') /\\ s' = s /\\ ok' = ok\nSpec == Init /\\ [][Next]_<<s, ok>>\n====\n";
    const HET_LHS: &str = "---- MODULE HetLhs ----\nEXTENDS Integers\nVARIABLES x, ok\nTypeOK == x \\in 0..10 /\\ ok \\in BOOLEAN\nInit == x = 0 /\\ ok = TRUE\nNext == x' = x /\\ ok' = ({x, \"hello\"} \\subseteq {})\nSpec == Init /\\ [][Next]_<<x, ok>>\n====\n";
    const VALID_PAIR: &str = r#"---- MODULE SubEnumPair ----
EXTENDS Integers
VARIABLES msgs, x, y, ok
TypeOK == msgs \in SUBSET (0..143) /\ x \in {0, 64} /\ y \in {64, 128} /\ ok \in BOOLEAN
Init == msgs = {0, 64} /\ x = 0 /\ y = 64 /\ ok = TRUE
Next ==
    /\ msgs' = msgs
    /\ x' = x
    /\ y' = y
    /\ ok' = (({x, y} \subseteq msgs) /\ ({} \subseteq msgs) /\ ({x} \subseteq (L :: {0, 64})))
Spec == Init /\ [][Next]_<<msgs, x, y, ok>>
====
"#;
    compile_expect_err("empty_prime", "EmptyPrime", EMPTY_PRIME);
    compile_expect_err("het_lhs", "HetLhs", HET_LHS);
    probe_clean("sub_enum_pair", "SubEnumPair", VALID_PAIR, 8);
}

#[test]
fn composite_and_union_subset_incomparable_const_refuses() {
    const RCD_INCOMP: &str = "---- MODULE RcdIncomp ----\nEXTENDS Integers\nVARIABLES r, ok\nTypeOK == r \\in [s : SUBSET (0..143)] /\\ ok \\in BOOLEAN\nInit == r = [s |-> {0}] /\\ ok = TRUE\nNext == r' = r /\\ ok' = (r # [s |-> 42])\nSpec == Init /\\ [][Next]_<<r, ok>>\n====\n";
    const UNION_INCOMP: &str = "---- MODULE UnionIncomp ----\nEXTENDS Integers\nVARIABLES u, ok\nInit == u = \"nil\" /\\ ok = TRUE\nNext == u' = u /\\ ok' = (u # 42)\nSpec == Init /\\ [][Next]_<<u, ok>>\n====\n";
    compile_expect_err("rcd_incomp", "RcdIncomp", RCD_INCOMP);
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec(
        "union_incomp",
        "UnionIncomp",
        UNION_INCOMP,
        "SPECIFICATION Spec\n",
    );
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "UnionIncomp".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let sub_ty = tla_layout::FiniteType::subset(
        tla_layout::FiniteType::int(0, 143),
        (0..=143).map(tla_value::Value::Int).collect(),
    )
    .expect("sub_ty");
    let nil_ty = tla_layout::FiniteType::enumeration(
        tla_layout::Universe::new(vec![tla_value::Value::Str(tla_intern::intern("nil"))])
            .expect("nil_u"),
    );
    let u_ty = tla_layout::FiniteType::union(vec![sub_ty, nil_ty]).expect("u_ty");
    let layout = tla_layout::StateLayout::new(vec![
        (tla_intern::intern("u"), u_ty),
        (tla_intern::intern("ok"), tla_layout::FiniteType::bool()),
    ])
    .expect("layout");
    assert!(
        tool.compile_flat(&layout).is_err(),
        "UnionIncomp must refuse"
    );
}

#[test]
fn nonstrict_wrappers_and_untyped_model_values_match_interpreter() {
    const WRAPPERS: &str = r#"---- MODULE NonStrictWrap ----
EXTENDS Integers
VARIABLES mid, x, c, ok
MidU == 60..130
Wrap(v) == {v}
TypeOK == mid \in SUBSET MidU /\ x \in {0, 63} /\ c \in BOOLEAN /\ ok \in BOOLEAN
Init == mid = {63, 64, 128} /\ x = 0 /\ c = TRUE /\ ok = TRUE
Next ==
    /\ mid' = mid \ (IF c THEN {x} ELSE {})
    /\ x' = x
    /\ c' = ~c
    /\ ok' = (((LET S == {x} IN (S \cap mid) = {}) /\ (LET S == {x} IN ~(S \subseteq mid))) /\ ((mid \ Wrap(x)) = mid))
Spec == Init /\ [][Next]_<<mid, x, c, ok>>
====
"#;
    const MODEL_EQ: &str = r#"---- MODULE SubsetModelEq ----
EXTENDS Integers
CONSTANT Nil
VARIABLES s1, s2, ok
TypeOK == s1 \in SUBSET (0..10) /\ s2 \in SUBSET (0..143) /\ ok \in BOOLEAN
Init == s1 = {0} /\ s2 = {0, 128} /\ ok = TRUE
Next == s1' = s1 /\ s2' = s2 /\ ok' = (s1 # Nil /\ s2 # Nil /\ ~(s1 = Nil) /\ ~(s2 = Nil))
Spec == Init /\ [][Next]_<<s1, s2, ok>>
====
"#;
    const MODEL_CFG: &str = "CONSTANT Nil = Nil\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
    probe_clean("wrappers", "NonStrictWrap", WRAPPERS, 8);
    let (_tmp, tla_path, cfg_path) = write_spec("model_eq", "SubsetModelEq", MODEL_EQ, MODEL_CFG);
    let out = layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 8,
        learn: 0,
        flat: true,
        engine: Some(ref_engine),
        bench: 0,
    });
    let LayoutProbe::Checked { states, flat, .. } = out else {
        panic!("SubsetModelEq did not check: {out:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert_eq!(report.compared, states);
}

#[test]
fn join_ty_guards_want_and_preserves_same_large_subset() {
    const BAD_WANT: &str = "---- MODULE JoinBadWant ----\nEXTENDS Integers\nVARIABLES a, b, c, flag, ok\nTypeOK == a \\in SUBSET (0..2999) /\\ b \\in SUBSET (3000..5999) /\\ c \\in SUBSET (0..2999) /\\ flag \\in BOOLEAN /\\ ok \\in BOOLEAN\nInit == a = {0} /\\ b = {3000} /\\ c = {0} /\\ flag = FALSE /\\ ok = TRUE\nNext == a' = a /\\ b' = b /\\ flag' = ~flag /\\ c' = (c \\ (IF flag THEN a ELSE b)) /\\ ok' = TRUE\nSpec == Init /\\ [][Next]_<<a, b, c, flag, ok>>\n====\n";
    const SAME_BIG: &str = r#"---- MODULE JoinSameBig ----
EXTENDS Integers
VARIABLES big, flag, ok
TypeOK == big \in SUBSET (0..4199) /\ flag \in BOOLEAN /\ ok \in BOOLEAN
Init == big = {0, 4199} /\ flag = TRUE /\ ok = TRUE
Next == big' = big /\ flag' = ~flag /\ ok' = ((IF flag THEN big ELSE big) = big)
Spec == Init /\ [][Next]_<<big, flag, ok>>
====
"#;
    compile_expect_err("bad_want", "JoinBadWant", BAD_WANT);
    probe_clean("same_big", "JoinSameBig", SAME_BIG, 8);
}

#[test]
fn empty_subseteq_oob_traps_at_runtime() {
    const SPEC: &str = "---- MODULE EmptyOob ----\nEXTENDS Integers\nVARIABLES f, k, ok\nTypeOK == f \\in [0..1 -> BOOLEAN] /\\ k \\in 0..2 /\\ ok \\in BOOLEAN\nInit == f = [i \\in 0..1 |-> TRUE] /\\ k = 2 /\\ ok = TRUE\nNext == f' = f /\\ k' = k /\\ ok' = ({} \\subseteq (IF f[k] THEN {0} ELSE {1}))\nSpec == Init /\\ [][Next]_<<f, k, ok>>\n====\n";
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec("empty_oob", "EmptyOob", SPEC, CFG);
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "EmptyOob".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
        .expect("construct");
    let layout = tool.infer_layout().layout.expect("layout");
    let compiled = tool.compile_flat(&layout).expect("compile");
    let mut engine = Reference::new(compiled);
    let state = vec![1u64, 1u64, 2u64, 1u64];
    let mut out = Vec::new();
    let mut parents = Vec::new();
    assert!(
        engine.expand_level(&state, &mut out, &mut parents).is_err(),
        "empty subseteq must still evaluate RHS and trap on f[2]"
    );
}

#[test]
fn round3_equal_ite_empty_and_wrappers_match_interpreter() {
    const SPEC: &str = r#"---- MODULE Round3Parity ----
EXTENDS Integers, FiniteSets
VARIABLES s, mid, x, c, ok
SMod == {x}
Wrap(v) == {v}
MidU == 60..130
TypeOK == s \in SUBSET {0, 1} /\ mid \in SUBSET MidU /\ x \in {0, 63} /\ c \in BOOLEAN /\ ok \in BOOLEAN
Init == s = {0, 1} /\ mid = {63, 64, 128} /\ x = 0 /\ c = TRUE /\ ok = TRUE
Next ==
    /\ s' = s
    /\ mid' = mid
    /\ x' = IF x = 0 THEN 63 ELSE 0
    /\ c' = ~c
    /\ ok' = ((mid # {y * 100 : y \in s}) /\ (mid # {x}) /\ (Cardinality(mid \cup (IF c THEN {y * 100 : y \in s} ELSE {})) = IF c THEN 5 ELSE 3) /\ (((IF c THEN {x} ELSE {}) \subseteq mid) = (IF c THEN x # 0 ELSE TRUE)) /\ (((IF c THEN {} ELSE {}) \cup s) = s) /\ (Cardinality(IF c THEN {} ELSE {}) = 0) /\ ((((LET S == {x} IN S) \cap mid) = {}) = (x = 0)) /\ ((Wrap(x) \subseteq mid) = (x # 0)) /\ (((Wrap(x) \cap mid) = {}) = (x = 0)) /\ (((SMod \cap mid) = {}) = (x = 0)))
Spec == Init /\ [][Next]_<<s, mid, x, c, ok>>
====
"#;
    probe_clean("r3_parity", "Round3Parity", SPEC, 16);
}

#[test]
fn round3_invalid_subset_and_cross_form_constants_refuse() {
    const EMPTY_NONSET: &str = "---- MODULE EmptyNonSet ----\nEXTENDS Integers\nVARIABLES k, ok\nTypeOK == k \\in 0..2 /\\ ok \\in BOOLEAN\nInit == k = 0 /\\ ok = TRUE\nNext == k' = k /\\ ok' = ({} \\subseteq k)\nSpec == Init /\\ [][Next]_<<k, ok>>\n====\n";
    const NIL_HET: &str = "---- MODULE NilHet ----\nEXTENDS Integers\nCONSTANT Nil\nVARIABLES x, ok\nTypeOK == x \\in 0..2 /\\ ok \\in BOOLEAN\nInit == x = 0 /\\ ok = TRUE\nNext == x' = x /\\ ok' = ({Nil, x, \"hello\"} \\subseteq {})\nSpec == Init /\\ [][Next]_<<x, ok>>\n====\n";
    const ENUM_HET: &str = "---- MODULE EnumHet ----\nEXTENDS Integers\nCONSTANT Nil\nVARIABLES u, ok\nTypeOK == u \\in {Nil, 0} /\\ ok \\in BOOLEAN\nInit == u = 0 /\\ ok = TRUE\nNext == u' = u /\\ ok' = ({u, \"hello\"} \\subseteq {})\nSpec == Init /\\ [][Next]_<<u, ok>>\n====\n";
    const SUB_HET: &str = "---- MODULE SubHet ----\nEXTENDS Integers\nVARIABLES s, ok\nTypeOK == s \\in SUBSET (0..10) /\\ ok \\in BOOLEAN\nInit == s = {0} /\\ ok = TRUE\nNext == s' = s /\\ ok' = ({s, {\"hello\"}} \\subseteq {})\nSpec == Init /\\ [][Next]_<<s, ok>>\n====\n";
    const FCN_TUP: &str = "---- MODULE FcnTup ----\nEXTENDS Integers\nVARIABLES f, ok\nTypeOK == f \\in [1..2 -> SUBSET (0..143)] /\\ ok \\in BOOLEAN\nInit == f = [i \\in 1..2 |-> {0}] /\\ ok = TRUE\nNext == f' = f /\\ ok' = (f # <<42, 42>>)\nSpec == Init /\\ [][Next]_<<f, ok>>\n====\n";
    const FCN_RCD: &str = "---- MODULE FcnRcd ----\nEXTENDS Integers\nVARIABLES f, ok\nTypeOK == f \\in [{\"a\", \"b\"} -> SUBSET (0..143)] /\\ ok \\in BOOLEAN\nInit == f = [k \\in {\"a\", \"b\"} |-> {0}] /\\ ok = TRUE\nNext == f' = f /\\ ok' = (f # [a |-> 42, b |-> 42])\nSpec == Init /\\ [][Next]_<<f, ok>>\n====\n";
    const FCN_DOM: &str = "---- MODULE FcnDom ----\nEXTENDS Integers\nVARIABLES f, ok\nTypeOK == f \\in [1..2 -> SUBSET (0..143)] /\\ ok \\in BOOLEAN\nInit == f = [i \\in 1..2 |-> {0}] /\\ ok = TRUE\nNext == f' = f /\\ ok' = (f # [k \\in {\"a\", \"b\"} |-> {0}])\nSpec == Init /\\ [][Next]_<<f, ok>>\n====\n";
    const SEQ_FCN: &str = "---- MODULE SeqFcn ----\nEXTENDS Integers, Sequences\nVARIABLES s, ok\nInit == s = <<{0}>> /\\ ok = TRUE\nNext == s' = s /\\ ok' = (s # [i \\in 1..1 |-> 42])\nSpec == Init /\\ [][Next]_<<s, ok>>\n====\n";
    const SEQ_STR: &str = "---- MODULE SeqStr ----\nEXTENDS Integers, Sequences\nVARIABLES s, ok\nInit == s = <<{0}>> /\\ ok = TRUE\nNext == s' = s /\\ ok' = (s # \"a\")\nSpec == Init /\\ [][Next]_<<s, ok>>\n====\n";
    compile_expect_err("r3_empty_nonset", "EmptyNonSet", EMPTY_NONSET);
    compile_expect_err("r3_sub_het", "SubHet", SUB_HET);
    compile_expect_err("r3_fcn_tup", "FcnTup", FCN_TUP);
    compile_expect_err("r3_fcn_rcd", "FcnRcd", FCN_RCD);
    compile_expect_err("r3_fcn_dom", "FcnDom", FCN_DOM);
    for (tag, name, tla) in [
        ("r3_seq_fcn", "SeqFcn", SEQ_FCN),
        ("r3_seq_str", "SeqStr", SEQ_STR),
    ] {
        let _gate = tla_intern::exclusive();
        let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, "SPECIFICATION Spec\n");
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: name.to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let sub_ty = tla_layout::FiniteType::subset(
            tla_layout::FiniteType::int(0, 143),
            (0..=143).map(tla_value::Value::Int).collect(),
        )
        .expect("sub_ty");
        let seq_ty = tla_layout::FiniteType::seq(sub_ty, 2).expect("seq_ty");
        let layout = tla_layout::StateLayout::new(vec![
            (tla_intern::intern("s"), seq_ty),
            (tla_intern::intern("ok"), tla_layout::FiniteType::bool()),
        ])
        .expect("layout");
        assert!(tool.compile_flat(&layout).is_err(), "{name} must refuse");
    }
    for (tag, name, tla) in [
        ("r3_nil_het", "NilHet", NIL_HET),
        ("r3_enum_het", "EnumHet", ENUM_HET),
    ] {
        let _gate = tla_intern::exclusive();
        let cfg = "CONSTANT Nil = Nil\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
        let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: name.to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(tool.compile_flat(&layout).is_err(), "{name} must refuse");
    }
}

#[test]
fn round4_ite_equal_nrfs_and_let_recursive_match_interpreter() {
    const ITE_EQ: &str = r#"---- MODULE Round4IteEq ----
EXTENDS Integers
VARIABLES mid, x, c, ok
MidU == 60..130
TypeOK == mid \in SUBSET MidU /\ x \in {0, 63} /\ c \in BOOLEAN /\ ok \in BOOLEAN
Init == mid = {63, 64, 128} /\ x = 0 /\ c = TRUE /\ ok = TRUE
Next ==
    /\ mid' = mid
    /\ x' = IF x = 0 THEN 63 ELSE 0
    /\ c' = ~c
    /\ ok' = ((mid # (IF c THEN {x} ELSE {})) /\ (((IF c THEN {x} ELSE {}) = mid) = FALSE))
Spec == Init /\ [][Next]_<<mid, x, c, ok>>
====
"#;
    const ITE_FALLBACK_BOTH: &str = "---- MODULE Round4IteBoth ----\nEXTENDS Integers\nVARIABLES x, c, ok\nTypeOK == x \\in {0, 63} /\\ c \\in BOOLEAN /\\ ok \\in BOOLEAN\nInit == x = 0 /\\ c = TRUE /\\ ok = TRUE\nNext == x' = x /\\ c' = ~c /\\ ok' = ({x} = (IF c THEN {} ELSE {}))\nSpec == Init /\\ [][Next]_<<x, c, ok>>\n====\n";
    const ENUM_CONST_FALLBACK: &str = "---- MODULE Round4EnumConst ----\nEXTENDS Integers\nVARIABLES x, ok\nSConst == 0..1\nTypeOK == x \\in {0, 63} /\\ ok \\in BOOLEAN\nInit == x = 0 /\\ ok = TRUE\nNext == x' = x /\\ ok' = ({x} = SConst)\nSpec == Init /\\ [][Next]_<<x, ok>>\n====\n";
    const NRFS_SET: &str = r#"---- MODULE Round4NrfsSet ----
EXTENDS Integers
VARIABLES mid, x, ok
MidU == 60..130
F[v \in {0, 1}] == {v + x}
TypeOK == mid \in SUBSET MidU /\ x \in {0, 63} /\ ok \in BOOLEAN
Init == mid = {63, 64, 128} /\ x = 0 /\ ok = TRUE
Next ==
    /\ mid' = mid
    /\ x' = IF x = 0 THEN 63 ELSE 0
    /\ ok' = (((mid \cap F[0]) = (IF x = 0 THEN {} ELSE {63})) /\ ((mid \ F[0]) = (IF x = 0 THEN mid ELSE {64, 128})) /\ ((mid \subseteq F[0]) = FALSE))
Spec == Init /\ [][Next]_<<mid, x, ok>>
====
"#;
    const LET_REC: &str = r#"---- MODULE Round4LetRec ----
EXTENDS Integers
VARIABLES x, ok
TypeOK == x \in {0, 6} /\ ok \in BOOLEAN
Init == x = 6 /\ ok = TRUE
Next ==
    /\ x' = IF x = 6 THEN 0 ELSE 6
    /\ ok' = (((LET RECURSIVE G(_) G(n) == IF n = 0 THEN 1 ELSE n * G(n - 1) IN G(3)) = x) = (x = 6))
Spec == Init /\ [][Next]_<<x, ok>>
====
"#;
    probe_clean("r4_ite_eq", "Round4IteEq", ITE_EQ, 16);
    probe_clean("r4_ite_both", "Round4IteBoth", ITE_FALLBACK_BOTH, 16);
    probe_clean("r4_enum_const", "Round4EnumConst", ENUM_CONST_FALLBACK, 16);
    probe_clean("r4_nrfs_set", "Round4NrfsSet", NRFS_SET, 16);
    probe_clean("r4_let_rec", "Round4LetRec", LET_REC, 16);
}

#[test]
fn round4_composite_subset_and_deep_comparability_refuse() {
    const RCD_ENUM: &str = "---- MODULE R4RcdEnum ----\nEXTENDS Integers\nVARIABLES r, x, ok\nTypeOK == r \\in [s : SUBSET (60..130)] /\\ x \\in {0, 63} /\\ ok \\in BOOLEAN\nInit == r = [s |-> {63}] /\\ x = 0 /\\ ok = TRUE\nNext == r' = r /\\ x' = x /\\ ok' = (r # [s |-> {x}])\nSpec == Init /\\ [][Next]_<<r, x, ok>>\n====\n";
    const RCD_SOA: &str = "---- MODULE R4RcdSoa ----\nEXTENDS Integers\nVARIABLES r, s, ok\nTypeOK == r \\in [s : SUBSET (60..130)] /\\ s \\in SUBSET {0, 1} /\\ ok \\in BOOLEAN\nInit == r = [s |-> {63}] /\\ s = {1} /\\ ok = TRUE\nNext == r' = r /\\ s' = s /\\ ok' = (r # [s |-> {y * 100 : y \\in s}])\nSpec == Init /\\ [][Next]_<<r, s, ok>>\n====\n";
    const HET_SET_CARD: &str = "---- MODULE R4HetSetCard ----\nEXTENDS Integers\nVARIABLES s, ok\nTypeOK == s \\in SUBSET (0..10) /\\ ok \\in BOOLEAN\nInit == s = {0} /\\ ok = TRUE\nNext == s' = s /\\ ok' = ({s, {\"a\", \"b\"}} \\subseteq {})\nSpec == Init /\\ [][Next]_<<s, ok>>\n====\n";
    const HET_SEQ_CARD: &str = "---- MODULE R4HetSeqCard ----\nEXTENDS Integers, Sequences\nVARIABLES q, ok\nInit == q = <<0>> /\\ ok = TRUE\nNext == q' = q /\\ ok' = ({q, <<\"a\", \"b\">>} \\subseteq {})\nSpec == Init /\\ [][Next]_<<q, ok>>\n====\n";
    const HET_TUP_PFX: &str = "---- MODULE R4HetTupPfx ----\nEXTENDS Integers\nVARIABLES x, y, ok\nTypeOK == x \\in 0..2 /\\ y \\in 0..2 /\\ ok \\in BOOLEAN\nInit == x = 0 /\\ y = 1 /\\ ok = TRUE\nNext == x' = x /\\ y' = y /\\ ok' = ({<<x, y>>, <<0, \"a\">>} \\subseteq {})\nSpec == Init /\\ [][Next]_<<x, y, ok>>\n====\n";
    const FCN_DOM_NIL: &str = "---- MODULE R4FcnDomNil ----\nEXTENDS Integers\nCONSTANT Nil\nVARIABLES f, ok\nTypeOK == f \\in [{Nil, \"a\"} -> SUBSET (0..143)] /\\ ok \\in BOOLEAN\nInit == f = [k \\in {Nil, \"a\"} |-> {0}] /\\ ok = TRUE\nNext == f' = f /\\ ok' = (f # [k \\in {Nil, 2} |-> {0}])\nSpec == Init /\\ [][Next]_<<f, ok>>\n====\n";
    compile_expect_err("r4_rcd_enum", "R4RcdEnum", RCD_ENUM);
    compile_expect_err("r4_rcd_soa", "R4RcdSoa", RCD_SOA);
    compile_expect_err("r4_het_set_card", "R4HetSetCard", HET_SET_CARD);
    compile_expect_err("r4_het_tup_pfx", "R4HetTupPfx", HET_TUP_PFX);
    let _gate = tla_intern::exclusive();
    {
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r4_het_seq_card",
            "R4HetSeqCard",
            HET_SEQ_CARD,
            "SPECIFICATION Spec\n",
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R4HetSeqCard".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let seq_ty =
            tla_layout::FiniteType::seq(tla_layout::FiniteType::int(0, 2), 2).expect("seq");
        let layout = tla_layout::StateLayout::new(vec![
            (tla_intern::intern("q"), seq_ty),
            (tla_intern::intern("ok"), tla_layout::FiniteType::bool()),
        ])
        .expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R4HetSeqCard must refuse"
        );
    }
    {
        let cfg = "CONSTANT Nil = Nil\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
        let (_tmp, tla_path, cfg_path) =
            write_spec("r4_fcn_dom_nil", "R4FcnDomNil", FCN_DOM_NIL, cfg);
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R4FcnDomNil".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R4FcnDomNil must refuse"
        );
    }
}

#[test]
fn round5_asymmetric_lenient_and_union_subseteq_refuse() {
    const ASYM_TUP_STR: &str = "---- MODULE R5AsymTupleStr ----\nEXTENDS Integers\nVARIABLES x, ok\nTypeOK == x \\in 0..1 /\\ ok \\in BOOLEAN\nInit == x = 0 /\\ ok = TRUE\nNext == x' = x /\\ ok' = (x = 0 /\\ ({ <<0>>, \"ab\" } \\subseteq {}))\nSpec == Init /\\ [][Next]_<<x, ok>>\n====\n";
    const NIL_LAZY_CUP: &str = "---- MODULE R5NilLazyCup ----\nEXTENDS Integers\nCONSTANT Nil\nVARIABLES u, ok\nTypeOK == u \\in {Nil} /\\ ok \\in BOOLEAN\nInit == u = Nil /\\ ok = TRUE\nNext == u' = u /\\ ok' = (({1} \\cup {\"a\"}) = u)\nSpec == Init /\\ [][Next]_<<u, ok>>\n====\n";
    const LENIENT_HET: &str = "---- MODULE R5LenientEnumHet ----\nEXTENDS Integers\nVARIABLES s, x, ok\nTypeOK == s \\in SUBSET ((0..64) \\X {1}) /\\ x \\in 0..1 /\\ ok \\in BOOLEAN\nInit == s = { <<0, 1>> } /\\ x = 0 /\\ ok = TRUE\nNext == s' = s /\\ x' = x /\\ ok' = (({ <<99, x>>, <<99, \"hello\">> } \\cap s) = {})\nSpec == Init /\\ [][Next]_<<s, x, ok>>\n====\n";
    const EMPTY_SUB_UNION: &str = "---- MODULE R5EmptySubsetUnion ----\nEXTENDS Integers\nVARIABLES s, u, ok\nInit == s = {} /\\ u = \"nil\" /\\ ok = TRUE\nNext == s' = (IF u = \"nil\" THEN {0} ELSE {}) /\\ u' = (IF u = \"nil\" THEN {0} ELSE \"nil\") /\\ ok' = (({} \\subseteq u) /\\ (s \\subseteq u))\nSpec == Init /\\ [][Next]_<<s, u, ok>>\n====\n";
    compile_expect_err("r5_asym_tup_str", "R5AsymTupleStr", ASYM_TUP_STR);
    compile_expect_err("r5_lenient_het", "R5LenientEnumHet", LENIENT_HET);
    let _gate = tla_intern::exclusive();
    {
        let cfg = "CONSTANT Nil = Nil\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
        let (_tmp, tla_path, cfg_path) =
            write_spec("r5_nil_lazy_cup", "R5NilLazyCup", NIL_LAZY_CUP, cfg);
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R5NilLazyCup".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R5NilLazyCup must refuse"
        );
    }
    {
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r5_empty_sub_union",
            "R5EmptySubsetUnion",
            EMPTY_SUB_UNION,
            "SPECIFICATION Spec\n",
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R5EmptySubsetUnion".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let sub_ty = tla_layout::FiniteType::subset(
            tla_layout::FiniteType::int(0, 0),
            vec![tla_value::Value::Int(0)],
        )
        .expect("sub_ty");
        let nil_ty = tla_layout::FiniteType::enumeration(
            tla_layout::Universe::new(vec![tla_value::Value::Str(tla_intern::intern("nil"))])
                .expect("nil_u"),
        );
        let u_ty = tla_layout::FiniteType::union(vec![sub_ty.clone(), nil_ty]).expect("u_ty");
        let layout = tla_layout::StateLayout::new(vec![
            (tla_intern::intern("s"), sub_ty),
            (tla_intern::intern("u"), u_ty),
            (tla_intern::intern("ok"), tla_layout::FiniteType::bool()),
        ])
        .expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R5EmptySubsetUnion must refuse"
        );
    }
}
