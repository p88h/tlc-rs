use std::path::PathBuf;
use std::sync::Arc;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};
use tla_layout::{Domain, Field, FiniteType, StateLayout, Universe};
use tla_value::Value;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3d_r13_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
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

fn probe_learned(tag: &str, name: &str, tla: &str, cfg: &str) -> LayoutProbe {
    let (_tmp, tla_path, cfg_path) = write_spec(tag, name, tla, cfg);
    layout_probe(LayoutProbeRequest {
        tla: tla_path,
        cfg: cfg_path,
        max_states: 100,
        learn: 5000,
        flat: true,
        engine: None,
        bench: 0,
    })
}

fn layout_for(
    tool: &tla_eval::tool::Tool,
    mapping: &[(tla_intern::Tok, FiniteType)],
) -> StateLayout {
    let vars = tool
        .variable_toks()
        .into_iter()
        .map(|tok| {
            let ty = mapping
                .iter()
                .find(|(k, _)| *k == tok)
                .map(|(_, t)| t.clone())
                .expect("missing var type");
            (tok, ty)
        })
        .collect();
    StateLayout::new(vars).expect("layout")
}

#[test]
fn round13_rfs_subset_union_and_record_fcn_apply_refuse() {
    const RFS_UNION: &str = r#"---- MODULE R13RfsSubsetUnionSpuriousTrap ----
EXTENDS Integers
VARIABLES kind, u, ok
F[x \in SUBSET u] == IF x = {} THEN 1 ELSE F[{}]
TypeOK == kind \in {"nil", "set"} /\ ok \in BOOLEAN
Init == kind = "nil" /\ u = "nil" /\ ok = TRUE
Next ==
    /\ kind' = (IF kind = "nil" THEN "set" ELSE "nil")
    /\ u' = (IF kind = "nil" THEN {0} ELSE "nil")
    /\ ok' = (F[{}] = 1)
Spec == Init /\ [][Next]_<<kind, u, ok>>
====
"#;
    const REC_FCN: &str = r#"---- MODULE R13UnionRecordFcnDynamicApplySpuriousTrap ----
VARIABLES u, k, ok
TypeOK == k \in {"a", "b"} /\ ok \in BOOLEAN
Init == u = [a |-> 1] /\ k = "a" /\ ok = TRUE
Next ==
    /\ u' = (IF k = "a" THEN [x \in {"b"} |-> 1] ELSE [a |-> 1])
    /\ k' = (IF k = "a" THEN "b" ELSE "a")
    /\ ok' = (u[k] = 1)
Spec == Init /\ [][Next]_<<u, k, ok>>
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";

    let p_rfs = probe_learned("rfs_probe", "R13RfsSubsetUnionSpuriousTrap", RFS_UNION, cfg);
    if let LayoutProbe::Checked {
        flat: Some(report), ..
    } = p_rfs
    {
        assert!(
            !report.compiled,
            "R13RfsSubsetUnionSpuriousTrap unexpectedly compiled: {report:?}"
        );
    }
    let p_rf = probe_learned(
        "rf_probe",
        "R13UnionRecordFcnDynamicApplySpuriousTrap",
        REC_FCN,
        cfg,
    );
    if let LayoutProbe::Checked {
        flat: Some(report), ..
    } = p_rf
    {
        assert!(
            !report.compiled,
            "R13UnionRecordFcnDynamicApplySpuriousTrap unexpectedly compiled: {report:?}"
        );
    }

    let _gate = tla_intern::exclusive();
    let (_tmp, rfs_tool) =
        construct_tool("rfs_man", "R13RfsSubsetUnionSpuriousTrap", RFS_UNION, cfg);
    let sub_zero = FiniteType::subset(FiniteType::int(0, 0), vec![Value::Int(0)]).expect("sub");
    let nil_ty = FiniteType::enumeration(
        Universe::new(vec![Value::Str(tla_intern::intern("nil"))]).expect("nil_u"),
    );
    let rfs_u_ty = FiniteType::union(vec![sub_zero, nil_ty]).expect("rfs_u");
    let kind_ty = FiniteType::enumeration(
        Universe::new(vec![
            Value::Str(tla_intern::intern("nil")),
            Value::Str(tla_intern::intern("set")),
        ])
        .expect("kind_u"),
    );
    let rfs_layout = layout_for(
        &rfs_tool,
        &[
            (tla_intern::intern("kind"), kind_ty),
            (tla_intern::intern("u"), rfs_u_ty),
            (tla_intern::intern("ok"), FiniteType::bool()),
        ],
    );
    assert!(
        rfs_tool.compile_flat(&rfs_layout).is_err(),
        "R13RfsSubsetUnionSpuriousTrap must refuse"
    );

    let (_tmp2, rf_tool) = construct_tool(
        "rf_man",
        "R13UnionRecordFcnDynamicApplySpuriousTrap",
        REC_FCN,
        cfg,
    );
    let rec_ty = FiniteType::record(vec![Field {
        name: tla_intern::intern("a"),
        ty: FiniteType::int(1, 1),
    }])
    .expect("rec");
    let fcn_ty = FiniteType::fcn(
        Domain::Keys(Arc::new(
            Universe::new(vec![Value::Str(tla_intern::intern("b"))]).expect("b_u"),
        )),
        FiniteType::int(1, 1),
    )
    .expect("fcn");
    let rf_u_ty = FiniteType::union(vec![rec_ty, fcn_ty]).expect("rf_u");
    let k_ty = FiniteType::enumeration(
        Universe::new(vec![
            Value::Str(tla_intern::intern("a")),
            Value::Str(tla_intern::intern("b")),
        ])
        .expect("k_u"),
    );
    let rf_layout = layout_for(
        &rf_tool,
        &[
            (tla_intern::intern("u"), rf_u_ty),
            (tla_intern::intern("k"), k_ty),
            (tla_intern::intern("ok"), FiniteType::bool()),
        ],
    );
    assert!(
        rf_tool.compile_flat(&rf_layout).is_err(),
        "R13UnionRecordFcnDynamicApplySpuriousTrap must refuse"
    );
}

#[test]
fn round13_tuple_seq_const_apply_matches_interpreter() {
    const TUP_SEQ: &str = r#"---- MODULE R13UnionTupleSeqConstApplySpuriousTrap ----
EXTENDS Integers, Sequences
VARIABLES u, ok
Init == u = <<0, 0>> /\ ok = TRUE
Next ==
    /\ u' = (IF u = <<0, 0>> THEN <<0>> ELSE <<0, 0>>)
    /\ ok' = (u[1] = 0)
Spec == Init /\ [][Next]_<<u, ok>>
====
"#;
    let _gate = tla_intern::exclusive();
    let (_tmp, tool) = construct_tool(
        "tup_seq",
        "R13UnionTupleSeqConstApplySpuriousTrap",
        TUP_SEQ,
        "SPECIFICATION Spec\n",
    );
    let tup_ty = FiniteType::tuple(vec![FiniteType::int(0, 0), FiniteType::int(0, 0)]).expect("t");
    let seq_ty = FiniteType::seq(FiniteType::int(0, 0), 1).expect("s");
    let u_ty = FiniteType::union(vec![tup_ty, seq_ty]).expect("u");
    let u_tok = tla_intern::intern("u");
    let ok_tok = tla_intern::intern("ok");
    let layout = layout_for(&tool, &[(u_tok, u_ty), (ok_tok, FiniteType::bool())]);
    if let Ok(compiled) = tool.compile_flat(&layout) {
        let mut init_vals = Vec::new();
        for tok in tool.variable_toks() {
            if tok == u_tok {
                init_vals.push(Value::tuple(vec![Value::Int(0), Value::Int(0)]));
            } else {
                init_vals.push(Value::Bool(true));
            }
        }
        let mut state = vec![0u64; layout.slots()];
        layout.encode(&init_vals, &mut state).expect("encode init");
        let mut machine = tla_flat::Machine::new(compiled.next);
        let mut out = Vec::new();
        let count = machine.successors(&state, &mut out).expect("no trap");
        assert_eq!(count, 1);
        let next_vals = layout.decode(&out[..layout.slots()]).expect("decode");
        let ok_pos = tool
            .variable_toks()
            .iter()
            .position(|&t| t == ok_tok)
            .expect("ok pos");
        assert!(matches!(next_vals[ok_pos], Value::Bool(true)));
    }
}

#[test]
fn round13_disjoint_int_enum_union_refuses_ambiguous_and_runs_disjoint() {
    const FULL: &str = r#"---- MODULE R13UnionDisjointIntEnumSpuriousTrap ----
EXTENDS Integers
VARIABLES f, g, u, ok
Init == f = [k \in 0..1 |-> TRUE] /\ g = [k \in {0, 2} |-> TRUE] /\ u = 0 /\ ok = TRUE
Next ==
    /\ f' = f /\ g' = g
    /\ u' = (IF u = 0 THEN 5 ELSE 0)
    /\ ok' = (IF u = 0 THEN (f[u] /\ g[u] /\ (u + 1 = 1)) ELSE TRUE)
Spec == Init /\ [][Next]_<<f, g, u, ok>>
====
"#;
    const F_ONLY: &str = r#"---- MODULE R13UnionIntEnumFOverlap ----
EXTENDS Integers
VARIABLES f, g, u, ok
Init == f = [k \in 0..1 |-> TRUE] /\ g = [k \in {0, 2} |-> TRUE] /\ u = 0 /\ ok = TRUE
Next ==
    /\ f' = f /\ g' = g
    /\ u' = (IF u = 0 THEN 1 ELSE 0)
    /\ ok' = (IF u = 0 THEN f[u] ELSE TRUE)
Spec == Init /\ [][Next]_<<f, g, u, ok>>
====
"#;
    const G_ONLY: &str = r#"---- MODULE R13UnionIntEnumGOverlap ----
EXTENDS Integers
VARIABLES f, g, u, ok
Init == f = [k \in 0..1 |-> TRUE] /\ g = [k \in {0, 2} |-> TRUE] /\ u = 0 /\ ok = TRUE
Next ==
    /\ f' = f /\ g' = g
    /\ u' = (IF u = 0 THEN 2 ELSE 0)
    /\ ok' = (IF u = 0 THEN g[u] ELSE TRUE)
Spec == Init /\ [][Next]_<<f, g, u, ok>>
====
"#;
    const DISJOINT_SAFE: &str = r#"---- MODULE R13UnionIntEnumDisjointSafe ----
EXTENDS Integers
VARIABLES f, g, u, ok
Init == f = [k \in 0..1 |-> TRUE] /\ g = [k \in {0, 2} |-> TRUE] /\ u = 0 /\ ok = TRUE
Next ==
    /\ f' = f /\ g' = g
    /\ u' = (IF u = 0 THEN 5 ELSE 0)
    /\ ok' = (IF u = 0 THEN (f[u] /\ g[u]) ELSE TRUE)
Spec == Init /\ [][Next]_<<f, g, u, ok>>
====
"#;
    let _gate = tla_intern::exclusive();
    let f_ty =
        FiniteType::fcn(Domain::Interval { low: 0, high: 1 }, FiniteType::bool()).expect("f");
    let g_ty = FiniteType::fcn(
        Domain::Keys(Arc::new(
            Universe::new(vec![Value::Int(0), Value::Int(2)]).expect("g_u"),
        )),
        FiniteType::bool(),
    )
    .expect("g");
    let enum_0_nil = FiniteType::enumeration(
        Universe::new(vec![Value::Int(0), Value::model("nil")]).expect("en"),
    );
    let f_tok = tla_intern::intern("f");
    let g_tok = tla_intern::intern("g");
    let u_tok = tla_intern::intern("u");
    let ok_tok = tla_intern::intern("ok");

    for (tag, name, tla, lo) in [
        ("full", "R13UnionDisjointIntEnumSpuriousTrap", FULL, 5),
        ("f_ov", "R13UnionIntEnumFOverlap", F_ONLY, 1),
        ("g_ov", "R13UnionIntEnumGOverlap", G_ONLY, 2),
    ] {
        let (_tmp, tool) = construct_tool(tag, name, tla, "SPECIFICATION Spec\n");
        let u_ty = FiniteType::union(vec![FiniteType::int(lo, 5), enum_0_nil.clone()]).expect("u");
        let layout = layout_for(
            &tool,
            &[
                (f_tok, f_ty.clone()),
                (g_tok, g_ty.clone()),
                (u_tok, u_ty),
                (ok_tok, FiniteType::bool()),
            ],
        );
        assert!(tool.compile_flat(&layout).is_err(), "{name} must refuse");
    }

    let (_tmp, tool) = construct_tool(
        "safe",
        "R13UnionIntEnumDisjointSafe",
        DISJOINT_SAFE,
        "SPECIFICATION Spec\n",
    );
    let u_ty = FiniteType::union(vec![FiniteType::int(5, 5), enum_0_nil]).expect("u");
    let layout = layout_for(
        &tool,
        &[
            (f_tok, f_ty),
            (g_tok, g_ty),
            (u_tok, u_ty),
            (ok_tok, FiniteType::bool()),
        ],
    );
    let compiled = tool.compile_flat(&layout).expect("disjoint safe compiles");
    let mut init_vals = Vec::new();
    for tok in tool.variable_toks() {
        if tok == f_tok {
            init_vals.push(Value::fcn_interval(
                0,
                1,
                vec![Value::Bool(true), Value::Bool(true)],
            ));
        } else if tok == g_tok {
            init_vals.push(Value::fcn(
                vec![Value::Int(0), Value::Int(2)],
                vec![Value::Bool(true), Value::Bool(true)],
                true,
            ));
        } else if tok == u_tok {
            init_vals.push(Value::Int(0));
        } else {
            init_vals.push(Value::Bool(true));
        }
    }
    let mut state = vec![0u64; layout.slots()];
    layout.encode(&init_vals, &mut state).expect("encode init");
    let mut machine = tla_flat::Machine::new(compiled.next);
    let mut out = Vec::new();
    let count = machine.successors(&state, &mut out).expect("no trap");
    assert_eq!(count, 1);
    let next_vals = layout.decode(&out[..layout.slots()]).expect("decode");
    let ok_pos = tool
        .variable_toks()
        .iter()
        .position(|&t| t == ok_tok)
        .expect("ok pos");
    assert!(matches!(next_vals[ok_pos], Value::Bool(true)));
}
