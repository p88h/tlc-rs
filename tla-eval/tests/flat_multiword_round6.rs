use std::path::PathBuf;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_spec(tag: &str, name: &str, tla: &str, cfg: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tlc_rs_3d_r6_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla_path, tla).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (TempDir(dir), tla_path, cfg_path)
}

const CFG: &str = "SPECIFICATION Spec\nINVARIANT TypeOK\n";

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
fn round6_ite_join_and_asymmetric_helpers_refuse() {
    const ITE_SWALLOW: &str = r#"---- MODULE R6MultiwordIteSwallow ----
EXTENDS Integers
VARIABLES a, c, ok
TypeOK == a \in SUBSET (0..143) /\ c \in BOOLEAN /\ ok \in BOOLEAN
Init == a = {0} /\ c = FALSE /\ ok = TRUE
Next ==
    \/ /\ a' = a /\ c' = c /\ ok' = (a = (IF c THEN a ELSE 42)) /\ FALSE
    \/ /\ a' = a /\ c' = c /\ ok' = TRUE
Spec == Init /\ [][Next]_<<a, c, ok>>
====
"#;
    const JOIN_CONST_TRAP: &str = r#"---- MODULE R6JoinConstTrap ----
EXTENDS Integers
VARIABLES a, c, ok
TypeOK == a \in SUBSET (0..143) /\ c \in BOOLEAN /\ ok \in BOOLEAN
Init == a = {0} /\ c = FALSE /\ ok = TRUE
Next == a' = a /\ c' = c /\ ok' = ([s |-> a] # (IF c THEN [s |-> a] ELSE [s |-> {999}]))
Spec == Init /\ [][Next]_<<a, c, ok>>
====
"#;
    const POS_ASYM: &str = r#"---- MODULE R6PosAsymTupleStr ----
EXTENDS Integers
VARIABLES s, ok
TypeOK == s \in SUBSET ((0..64) \X {1}) /\ ok \in BOOLEAN
Init == s = { <<0, 1>> } /\ ok = TRUE
Next == s' = s /\ ok' = (("abc" \in s) \/ ({"abc"} \subseteq s) \/ ({"abc"} = s))
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    const CONST_WORDS_ASYM: &str = r#"---- MODULE R6ConstWordsAsym ----
EXTENDS Integers
VARIABLES s, ok
TypeOK == s \in SUBSET {"ab", "cd"} /\ ok \in BOOLEAN
Init == s = {"ab"} /\ ok = TRUE
Next == s' = s /\ ok' = ((s \cap { <<0>> }) = {})
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    compile_expect_err("ite_swallow", "R6MultiwordIteSwallow", ITE_SWALLOW);
    compile_expect_err("join_const_trap", "R6JoinConstTrap", JOIN_CONST_TRAP);
    compile_expect_err("pos_asym", "R6PosAsymTupleStr", POS_ASYM);
    compile_expect_err("const_words_asym", "R6ConstWordsAsym", CONST_WORDS_ASYM);
}

#[test]
fn round6_empty_set_op_union_refuses() {
    const EMPTY_SET_OP_UNION: &str = r#"---- MODULE R6EmptySetOpUnion ----
EXTENDS Integers
VARIABLES s, u, ok
Init == s = {} /\ u = "nil" /\ ok = TRUE
Next ==
    /\ s' = (IF u = "nil" THEN {0} ELSE {})
    /\ u' = (IF u = "nil" THEN {0} ELSE "nil")
    /\ ok' = ((({} \cap u) = {}) /\ ((s \cap u) = {}) /\ ((s \ u) = {}))
Spec == Init /\ [][Next]_<<s, u, ok>>
====
"#;
    let _gate = tla_intern::exclusive();
    let (_tmp, tla_path, cfg_path) = write_spec(
        "empty_set_op_union",
        "R6EmptySetOpUnion",
        EMPTY_SET_OP_UNION,
        "SPECIFICATION Spec\n",
    );
    let source = tla_eval::spec::SpecSource {
        spec_dir: tla_path.parent().expect("dir").to_path_buf(),
        root_name: "R6EmptySetOpUnion".to_string(),
        config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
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
        "R6EmptySetOpUnion must refuse"
    );
}

#[test]
fn round7_asymmetric_join_and_incomparable_layout_refuse() {
    const JOIN_ASYM_SUBSET: &str = r#"---- MODULE R7JoinAsymSubset ----
EXTENDS Integers
VARIABLES s, c1, c2, ok
TypeOK == s \in SUBSET ((0..64) \X {1}) /\ c1 \in BOOLEAN /\ c2 \in BOOLEAN /\ ok \in BOOLEAN
Init == s = { <<0, 1>> } /\ c1 = TRUE /\ c2 = FALSE /\ ok = TRUE
Next == s' = s /\ c1' = c1 /\ c2' = c2 /\ ok' = ((IF c1 THEN {"abc"} ELSE s) = (IF c2 THEN {"abc"} ELSE s))
Spec == Init /\ [][Next]_<<s, c1, c2, ok>>
====
"#;
    const TYPED_MODEL_JOIN: &str = r#"---- MODULE R7TypedModelJoin ----
EXTENDS Integers
CONSTANTS A, B
VARIABLES x, c, ok
TypeOK == x \in {A} /\ c \in BOOLEAN /\ ok \in BOOLEAN
Init == x = A /\ c = FALSE /\ ok = TRUE
Next == x' = x /\ c' = c /\ ok' = ((IF c THEN B ELSE x) = B)
Spec == Init /\ [][Next]_<<x, c, ok>>
====
"#;
    const SELF_INCOMP_SPEC: &str = r#"---- MODULE R7SelfIncompLayout ----
EXTENDS Integers
VARIABLES s, ok
Init == s = { <<0, 1>> } /\ ok = TRUE
Next == s' = s /\ ok' = (s = s)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    compile_expect_err("r7_join_asym_subset", "R7JoinAsymSubset", JOIN_ASYM_SUBSET);
    let _gate = tla_intern::exclusive();
    {
        let cfg = "CONSTANT A = a_1\nCONSTANT B = b_1\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r7_typed_model_join",
            "R7TypedModelJoin",
            TYPED_MODEL_JOIN,
            cfg,
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R7TypedModelJoin".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R7TypedModelJoin must refuse"
        );
    }
    {
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r7_self_incomp",
            "R7SelfIncompLayout",
            SELF_INCOMP_SPEC,
            "SPECIFICATION Spec\n",
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R7SelfIncompLayout".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let tup = tla_value::Value::tuple(vec![tla_value::Value::Int(0), tla_value::Value::Int(1)]);
        let s_val = tla_value::Value::Str(tla_intern::intern("abc"));
        let members = vec![tup, s_val];
        let elem_ty = tla_layout::FiniteType::from_values(&members).expect("elem_ty");
        let bad_sub = tla_layout::FiniteType::subset(elem_ty, members).expect("bad_sub");
        let layout = tla_layout::StateLayout::new(vec![
            (tla_intern::intern("s"), bad_sub),
            (tla_intern::intern("ok"), tla_layout::FiniteType::bool()),
        ])
        .expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R7SelfIncompLayout must refuse"
        );
    }
}

#[test]
fn round8_const_synth_shared_prefix_and_asym_member_refuse() {
    const CONST_SYNTH_TM: &str = r#"---- MODULE R8ConstSynthTypedModel ----
EXTENDS Integers
CONSTANTS A, B
VARIABLES c, ok
F == [k \in {0, 1} |-> IF k = 0 THEN A ELSE B]
TypeOK == c \in BOOLEAN /\ ok \in BOOLEAN
Init == c = TRUE /\ ok = TRUE
Next ==
    /\ c' = ~c
    /\ ok' = ((\E x \in {A, B} : c /\ (x = B)) \/ ((IF c THEN F ELSE F)[1] = A))
Spec == Init /\ [][Next]_<<c, ok>>
====
"#;
    const FCN_SHARED_PFX: &str = r#"---- MODULE R8FcnSharedPrefix ----
EXTENDS Integers
VARIABLES f, ok
TypeOK == f \in [{"a", "b"} -> SUBSET (0..143)] /\ ok \in BOOLEAN
Init == f = [k \in {"a", "b"} |-> {0}] /\ ok = TRUE
Next == f' = f /\ ok' = (f # [k \in {"a", "c"} |-> 42])
Spec == Init /\ [][Next]_<<f, ok>>
====
"#;
    const RCD_SHARED_PFX: &str = r#"---- MODULE R8RecordSharedPrefix ----
EXTENDS Integers
VARIABLES s, ok
TypeOK == s \in SUBSET [a : 0..64, b : {1}] /\ ok \in BOOLEAN
Init == s = { [a |-> 0, b |-> 1] } /\ ok = TRUE
Next == s' = s /\ ok' = ([a |-> "str", c |-> 1] \in s)
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    const ENCODE_SUB_ASYM: &str = r#"---- MODULE R8EncodeSubsetAsym ----
VARIABLES s, ok
TypeOK == s \in SUBSET ({"a", "b"} \X {"a", "b"}) /\ ok \in BOOLEAN
Init == s = { <<"a", "b">> } /\ ok = TRUE
Next == s' = s /\ ok' = ((({"ab"} \cup {"ab"}) = s))
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    const FOLD_NORM_MEM_ASYM: &str = r#"---- MODULE R8FoldNormMemberAsym ----
EXTENDS Integers
VARIABLES s, ok
TypeOK == s \in SUBSET ((0..64) \X {1}) /\ ok \in BOOLEAN
Init == s = { <<0, 1>> } /\ ok = TRUE
Next == s' = s /\ ok' = (s \subseteq {IF TRUE THEN "abc" ELSE "def"})
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    const INTV_FCN_NO_PANIC: &str = r#"---- MODULE R8IntervalFcnNoPanic ----
EXTENDS Integers
VARIABLES f, ok
TypeOK == f \in [1..2 -> SUBSET (0..143)] /\ ok \in BOOLEAN
Init == f = [i \in 1..2 |-> {0}] /\ ok = TRUE
Next == f' = f /\ ok' = (f # [i \in 1..3 |-> {0}])
Spec == Init /\ [][Next]_<<f, ok>>
====
"#;
    compile_expect_err("r8_fcn_pfx", "R8FcnSharedPrefix", FCN_SHARED_PFX);
    compile_expect_err("r8_rcd_pfx", "R8RecordSharedPrefix", RCD_SHARED_PFX);
    compile_expect_err("r8_enc_sub_asym", "R8EncodeSubsetAsym", ENCODE_SUB_ASYM);
    compile_expect_err(
        "r8_fold_mem_asym",
        "R8FoldNormMemberAsym",
        FOLD_NORM_MEM_ASYM,
    );
    let _gate = tla_intern::exclusive();
    {
        let cfg = "CONSTANT A = a_1\nCONSTANT B = b_1\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r8_const_synth_tm",
            "R8ConstSynthTypedModel",
            CONST_SYNTH_TM,
            cfg,
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R8ConstSynthTypedModel".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R8ConstSynthTypedModel must refuse"
        );
    }
    {
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r8_intv_fcn",
            "R8IntervalFcnNoPanic",
            INTV_FCN_NO_PANIC,
            CFG,
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R8IntervalFcnNoPanic".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(
            tool.compile_flat(&layout).is_ok(),
            "R8IntervalFcnNoPanic must compile cleanly without panicking"
        );
    }
}

#[test]
fn round9_from_values_encode_lazy_prefix_and_union_eq_guards() {
    const FROM_VAL_SEQ: &str = r#"---- MODULE R9FromValuesSeqTypedModel ----
EXTENDS Naturals, Sequences
CONSTANT A
VARIABLES x, ok
TypeOK == x \in 1..1 /\ ok \in BOOLEAN
Init == x = 1 /\ ok = TRUE
Next == x' = x /\ ok' = (\E t \in { <<A>>, <<1, 1>> } : Head(t) = x)
Spec == Init /\ [][Next]_<<x, ok>>
====
"#;
    const CROSS_ENC: &str = r#"---- MODULE R9CrossFormEncodeSubsetAsym ----
EXTENDS Integers
VARIABLES f, ok
TypeOK == f \in [1..2 -> SUBSET ({"a", "b"} \X {"a", "b"})] /\ ok \in BOOLEAN
Init == f = [i \in 1..2 |-> { <<"a", "b">> }] /\ ok = TRUE
Next == f' = f /\ ok' = (<< {"ab"}, {"ab"} >> = f)
Spec == Init /\ [][Next]_<<f, ok>>
====
"#;
    const STORE_ENC: &str = r#"---- MODULE R9StoreEncodeSubsetAsym ----
EXTENDS Integers
VARIABLES s, step, ok
TypeOK == s \in SUBSET ({"a", "b"} \X {"a", "b"}) /\ step \in 0..1 /\ ok \in BOOLEAN
Init == s = { <<"a", "b">> } /\ step = 0 /\ ok = TRUE
Next ==
    \/ /\ step = 0 /\ s' = ({"ab"} \cup {"ab"}) /\ step' = 1 /\ ok' = TRUE
    \/ /\ step = 1 /\ s' = s /\ step' = 1 /\ ok' = (s = { <<"a", "a">> })
Spec == Init /\ [][Next]_<<s, step, ok>>
====
"#;
    const LARGE_LAZY_MEM: &str = r#"---- MODULE R9LargeLazySetMemberAsym ----
EXTENDS Integers
VARIABLES s, ok
TypeOK == s \in SUBSET { [i \in 1..20 |-> <<"a", "b">>] } /\ ok \in BOOLEAN
Init == s = { [i \in 1..20 |-> <<"a", "b">>] } /\ ok = TRUE
Next == s' = s /\ ok' = (s \subseteq [1..20 -> { IF TRUE THEN "ab" ELSE "cd", "ef" }])
Spec == Init /\ [][Next]_<<s, ok>>
====
"#;
    const SET_OF_RCDS_PFX: &str = r#"---- MODULE R9SetOfRcdsSharedPrefix ----
EXTENDS Integers
VARIABLES r, ok
TypeOK == r \in [a : 0..1, b : 0..1] /\ ok \in BOOLEAN
Init == r = [a |-> 0, b |-> 0] /\ ok = TRUE
Next == r' = r /\ ok' = (r \in [a : {"str"}, c : {0}])
Spec == Init /\ [][Next]_<<r, ok>>
====
"#;
    const INT_ENUM_EQ: &str = r#"---- MODULE R9IntEnumIncomparableEq ----
EXTENDS Integers
VARIABLES i, s, ok
TypeOK == i \in 0..1 /\ s \in {"a", "b"} /\ ok \in BOOLEAN
Init == i = 0 /\ s = "a" /\ ok = TRUE
Next == i' = i /\ s' = s /\ ok' = ((i # s) /\ ~({i} \subseteq {s}))
Spec == Init /\ [][Next]_<<i, s, ok>>
====
"#;
    const UNION_EQ_GUARD: &str = r#"---- MODULE R9UnguardedUnionEq ----
VARIABLES u, step, ok
Init == u = "nil" /\ step = 0 /\ ok = TRUE
Next ==
    \/ /\ step = 0 /\ u' = {0} /\ step' = 1 /\ ok' = TRUE
    \/ /\ step = 1 /\ u' = "nil" /\ step' = 2 /\ ok' = (u # {})
    \/ /\ step = 2 /\ UNCHANGED <<u, step>> /\ ok' = (u # {})
Spec == Init /\ [][Next]_<<u, step, ok>>
====
"#;
    compile_expect_err("r9_cross_enc", "R9CrossFormEncodeSubsetAsym", CROSS_ENC);
    compile_expect_err("r9_store_enc", "R9StoreEncodeSubsetAsym", STORE_ENC);
    compile_expect_err("r9_large_lazy", "R9LargeLazySetMemberAsym", LARGE_LAZY_MEM);
    compile_expect_err("r9_rcd_pfx", "R9SetOfRcdsSharedPrefix", SET_OF_RCDS_PFX);
    compile_expect_err("r9_int_enum", "R9IntEnumIncomparableEq", INT_ENUM_EQ);
    let _gate = tla_intern::exclusive();
    {
        let cfg = "CONSTANT A = a_1\nSPECIFICATION Spec\nINVARIANT TypeOK\n";
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r9_from_val_seq",
            "R9FromValuesSeqTypedModel",
            FROM_VAL_SEQ,
            cfg,
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R9FromValuesSeqTypedModel".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let layout = tool.infer_layout().layout.expect("layout");
        assert!(
            tool.compile_flat(&layout).is_err(),
            "R9FromValuesSeqTypedModel must refuse"
        );
    }
    {
        let (_tmp, tla_path, cfg_path) = write_spec(
            "r9_union_eq",
            "R9UnguardedUnionEq",
            UNION_EQ_GUARD,
            "SPECIFICATION Spec\n",
        );
        let source = tla_eval::spec::SpecSource {
            spec_dir: tla_path.parent().expect("dir").to_path_buf(),
            root_name: "R9UnguardedUnionEq".to_string(),
            config_text: std::fs::read_to_string(&cfg_path).expect("read cfg"),
            standard_modules: None,
        };
        let tool =
            tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp64"))
                .expect("construct");
        let nil_ty = tla_layout::FiniteType::enumeration(
            tla_layout::Universe::new(vec![tla_value::Value::Str(tla_intern::intern("nil"))])
                .expect("nil_u"),
        );
        let sub_ty = tla_layout::FiniteType::subset(
            tla_layout::FiniteType::int(0, 0),
            vec![tla_value::Value::Int(0)],
        )
        .expect("sub_ty");
        let u_ty = tla_layout::FiniteType::union(vec![nil_ty, sub_ty]).expect("u_ty");
        let u_tok = tla_intern::intern("u");
        let step_tok = tla_intern::intern("step");
        let ok_tok = tla_intern::intern("ok");
        let toks = tool.variable_toks();
        let vars: Vec<_> = toks
            .iter()
            .map(|&tok| {
                if tok == u_tok {
                    (tok, u_ty.clone())
                } else if tok == step_tok {
                    (tok, tla_layout::FiniteType::int(0, 2))
                } else {
                    (tok, tla_layout::FiniteType::bool())
                }
            })
            .collect();
        let layout = tla_layout::StateLayout::new(vars).expect("layout");
        let compiled = tool.compile_flat(&layout).expect("compile");
        let mut engine = tla_flat::Reference::new(compiled);
        let mut s1 = Vec::new();
        let mut s2 = Vec::new();
        for &tok in &toks {
            if tok == u_tok {
                s1.extend([1u64, 1]);
                s2.extend([0u64, 0]);
            } else if tok == step_tok {
                s1.push(1);
                s2.push(2);
            } else if tok == ok_tok {
                s1.push(1);
                s2.push(1);
            }
        }
        let mut out = Vec::new();
        let mut parents = Vec::new();
        assert!(
            tla_flat::Engine::expand_level(&mut engine, &s1, &mut out, &mut parents).is_ok(),
            "u={{0}} must not trap"
        );
        out.clear();
        parents.clear();
        assert!(
            tla_flat::Engine::expand_level(&mut engine, &s2, &mut out, &mut parents).is_err(),
            "u=\"nil\" must trap on u # {{}}"
        );
    }
}
