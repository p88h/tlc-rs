use std::sync::Arc;

use tla_intern::intern;
use tla_value::perm::permutation_subgroup;
use tla_value::symmetry_fp::compare_under_perms;
use tla_value::{Fp64, MVPerm, Value};

use crate::{Domain, Field, FiniteType, LayoutError, StateLayout, SymmetryPlan, Universe};

fn fresh() -> tla_intern::Exclusive {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    tla_value::model::init();
    gate
}

fn fp64() -> Fp64 {
    Fp64::from_index(0).expect("fp64")
}

fn make_s3(names: &[&str]) -> Vec<MVPerm> {
    let ms: Vec<Value> = names.iter().map(|n| Value::model(n)).collect();
    tla_value::model::set_values();
    let f_swap = Value::fcn(
        ms.clone(),
        vec![ms[1].clone(), ms[0].clone(), ms[2].clone()],
        false,
    );
    let f_rot = Value::fcn(
        ms.clone(),
        vec![ms[1].clone(), ms[2].clone(), ms[0].clone()],
        false,
    );
    permutation_subgroup(&Value::set(vec![f_swap, f_rot], false)).expect("subgroup")
}

fn ref_symmetry_fp(values: &[Value], perms: &[MVPerm], fp64: &Fp64) -> u64 {
    let mut best: Option<usize> = None;
    'next: for (idx, perm) in perms.iter().enumerate() {
        let best_perm = best.map(|i| &perms[i]);
        for v in values {
            let cmp = compare_under_perms(v, Some(perm), v, best_perm).expect("cmp");
            if cmp > 0 {
                continue 'next;
            }
            if cmp < 0 {
                best = Some(idx);
                break;
            }
        }
    }
    let mut fp = fp64.new_fp();
    match best {
        None => {
            for v in values {
                fp = v.fingerprint(fp64, fp).expect("fp");
            }
        }
        Some(idx) => {
            for v in values {
                let pv = v.permute(&perms[idx]).expect("perm");
                fp = pv.fingerprint(fp64, fp).expect("fp");
            }
        }
    }
    fp
}

fn assert_parity(layout: &StateLayout, perms: &[MVPerm], state: &[Value]) {
    let plan = SymmetryPlan::build(layout, perms)
        .expect("build")
        .expect("non-trivial plan");
    let mut slots = vec![0u64; layout.slots()];
    layout.encode(state, &mut slots).expect("encode");
    let got = plan.fingerprint(layout, &fp64(), &slots).expect("sym fp");
    let want = ref_symmetry_fp(state, perms, &fp64());
    assert_eq!(got, want, "mismatch on state {state:?}");
}

#[test]
fn enum_fcn_subset_record_tuple_seq_match_reference() {
    let _gate = fresh();
    let ts: Vec<Value> = ["t1", "t2", "t3"].iter().map(|n| Value::model(n)).collect();
    let ks: Vec<Value> = ["k1", "k2"].iter().map(|n| Value::string(n)).collect();
    let vs: Vec<Value> = [Value::model("v1"), Value::model("noval")].to_vec();
    let perms = make_s3(&["t1", "t2", "t3"]);

    let t_ty = FiniteType::enumeration(Universe::new(ts.clone()).expect("u_t"));
    let k_u = Arc::new(Universe::new(ks.clone()).expect("u_k"));
    let t_u = Arc::new(Universe::new(ts.clone()).expect("u_t2"));
    let v_ty = FiniteType::enumeration(Universe::new(vs.clone()).expect("u_v"));
    let sub_ty = FiniteType::subset(t_ty.clone(), ts.clone()).expect("sub");
    let store_ty = FiniteType::fcn(Domain::Keys(k_u), v_ty.clone()).expect("store");
    let snap_ty = FiniteType::fcn(Domain::Keys(t_u), store_ty).expect("snap");
    let rec_ty = FiniteType::record(vec![
        Field {
            name: intern("owner"),
            ty: t_ty.clone(),
        },
        Field {
            name: intern("tag"),
            ty: FiniteType::int(0, 2),
        },
    ])
    .expect("rec");
    let seq_ty = FiniteType::seq(t_ty.clone(), 2).expect("seq");
    let tup_ty = FiniteType::tuple(vec![t_ty.clone(), sub_ty.clone()]).expect("tup");
    let union_ty = FiniteType::union(vec![t_ty.clone(), FiniteType::bool()]).expect("union");

    let layout = StateLayout::new(vec![
        (intern("who"), t_ty),
        (intern("active"), sub_ty),
        (intern("snap"), snap_ty),
        (intern("rec"), rec_ty),
        (intern("sq"), seq_ty),
        (intern("tp"), tup_ty),
        (intern("un"), union_ty),
    ])
    .expect("layout");

    let empty_store = Value::fcn(ks.clone(), vec![vs[1].clone(), vs[1].clone()], false);
    let hot_store = Value::fcn(ks.clone(), vec![vs[0].clone(), vs[1].clone()], false);

    let states = vec![
        vec![
            ts[2].clone(),
            Value::set(vec![ts[0].clone(), ts[2].clone()], false),
            Value::fcn(
                ts.clone(),
                vec![empty_store.clone(), empty_store.clone(), hot_store.clone()],
                false,
            ),
            Value::record(
                vec![intern("owner"), intern("tag")],
                vec![ts[1].clone(), Value::Int(2)],
                false,
            ),
            Value::tuple(vec![ts[2].clone(), ts[0].clone()]),
            Value::tuple(vec![ts[1].clone(), Value::set(vec![ts[2].clone()], false)]),
            ts[2].clone(),
        ],
        vec![
            ts[0].clone(),
            Value::set(vec![ts[1].clone()], false),
            Value::fcn(
                ts.clone(),
                vec![hot_store, empty_store.clone(), empty_store],
                false,
            ),
            Value::record(
                vec![intern("owner"), intern("tag")],
                vec![ts[2].clone(), Value::Int(0)],
                false,
            ),
            Value::tuple(vec![ts[0].clone()]),
            Value::tuple(vec![ts[0].clone(), Value::set(vec![], true)]),
            Value::Bool(true),
        ],
    ];
    for state in &states {
        assert_parity(&layout, &perms, state);
    }
    let mut s_a = vec![0u64; layout.slots()];
    let mut s_b = vec![0u64; layout.slots()];
    layout.encode(&states[0], &mut s_a).expect("enc a");
    let permed: Vec<Value> = states[0]
        .iter()
        .map(|v| v.permute(&perms[2]).expect("perm"))
        .collect();
    layout.encode(&permed, &mut s_b).expect("enc b");
    let plan = SymmetryPlan::build(&layout, &perms)
        .expect("build")
        .expect("plan");
    assert_eq!(
        plan.fingerprint(&layout, &fp64(), &s_a).expect("fp a"),
        plan.fingerprint(&layout, &fp64(), &s_b).expect("fp b")
    );
}

#[test]
fn subset_order_matches_tlc_and_non_closed_is_refused() {
    let _gate = fresh();
    let perms = make_s3(&["n1", "n2", "n3"]);
    let ns: Vec<Value> = ["n1", "n2", "n3"].iter().map(|n| Value::model(n)).collect();
    let n_ty = FiniteType::enumeration(Universe::new(ns.clone()).expect("u_n"));
    let sub_ty = FiniteType::subset(n_ty, ns.clone()).expect("sub");
    let layout = StateLayout::new(vec![(intern("s"), sub_ty)]).expect("layout");
    for mask in 0u8..8 {
        let mut elems = Vec::new();
        for (i, n) in ns.iter().enumerate() {
            if (mask >> i) & 1 == 1 {
                elems.push(n.clone());
            }
        }
        assert_parity(&layout, &perms, &[Value::set(elems, false)]);
    }

    let partial_ty = FiniteType::enumeration(
        Universe::new(vec![ns[0].clone(), ns[1].clone()]).expect("partial"),
    );
    let partial_layout = StateLayout::new(vec![(intern("p"), partial_ty)]).expect("pl");
    let err = SymmetryPlan::build(&partial_layout, &perms).expect_err("non-closed must fail");
    assert!(matches!(err, LayoutError::Unsupported(_)));

    let r1 = Value::record(vec![intern("a")], vec![ns[0].clone()], false);
    let r2 = Value::record(vec![intern("a")], vec![ns[1].clone()], false);
    let bad_sub = FiniteType::subset(FiniteType::bool(), vec![r2, r1]).expect("unsorted");
    let bad_layout = StateLayout::new(vec![(intern("b"), bad_sub)]).expect("bl");
    assert!(SymmetryPlan::build(&bad_layout, &perms).is_err());
}

#[test]
fn cross_variant_union_wide_subset_bounds_and_layout_mismatch() {
    let _gate = fresh();
    let mut all_names: Vec<String> = (0..67).map(|i| format!("m{i:02}")).collect();
    all_names.extend(["u1", "u2"].iter().map(|s| s.to_string()));
    let all_vals: Vec<Value> = all_names.iter().map(|n| Value::model(n)).collect();
    tla_value::model::set_values();

    let (Value::Model(m0), Value::Model(m65), Value::Model(mu1), Value::Model(mu2)) = (
        all_vals[0].clone(),
        all_vals[65].clone(),
        all_vals[67].clone(),
        all_vals[68].clone(),
    ) else {
        unreachable!()
    };
    let mut perm = MVPerm::new();
    perm.put(&m0, &m65).expect("p1");
    perm.put(&m65, &m0).expect("p2");
    perm.put(&mu1, &mu2).expect("p3");
    perm.put(&mu2, &mu1).expect("p4");
    let perms = vec![perm];

    let wide_members = all_vals[..67].to_vec();
    let wide_enum = FiniteType::enumeration(Universe::new(wide_members.clone()).expect("u_wide"));
    let wide_sub = FiniteType::subset(wide_enum, wide_members.clone()).expect("wide_sub");
    let wide_layout = StateLayout::new(vec![(intern("w"), wide_sub)]).expect("wide_layout");
    let wide_state = vec![Value::set(
        vec![wide_members[0].clone(), wide_members[64].clone()],
        false,
    )];
    assert_parity(&wide_layout, &perms, &wide_state);

    let wide_plan = SymmetryPlan::build(&wide_layout, &perms)
        .expect("build")
        .expect("plan");
    assert!(matches!(
        wide_plan.fingerprint(&wide_layout, &fp64(), &[0u64, 1u64 << 60]),
        Err(LayoutError::Outside(_))
    ));
    let other_layout = StateLayout::new(vec![
        (intern("a"), FiniteType::bool()),
        (intern("b"), FiniteType::bool()),
    ])
    .expect("other");
    assert!(matches!(
        wide_plan.fingerprint(&other_layout, &fp64(), &[0u64, 0u64]),
        Err(LayoutError::Unsupported(_))
    ));

    let u_enum = FiniteType::enumeration(
        Universe::new(vec![all_vals[67].clone(), all_vals[68].clone()]).expect("u_pair"),
    );
    let u_dom =
        Arc::new(Universe::new(vec![all_vals[67].clone(), all_vals[68].clone()]).expect("u_dom"));
    let u_cmp = FiniteType::union(vec![u_enum.clone(), FiniteType::int(0, 1)]).expect("u_cmp");
    let f_cmp = FiniteType::fcn(Domain::Keys(Arc::clone(&u_dom)), u_cmp).expect("f_cmp");
    let u_cmp_layout = StateLayout::new(vec![(intern("f"), f_cmp)]).expect("u_cmp_layout");
    let f_cmp_val = Value::fcn(
        vec![all_vals[67].clone(), all_vals[68].clone()],
        vec![all_vals[68].clone(), Value::Int(1)],
        false,
    );
    assert_parity(&u_cmp_layout, &perms, &[f_cmp_val]);
    let u_cmp_plan = SymmetryPlan::build(&u_cmp_layout, &perms)
        .expect("build")
        .expect("plan");
    assert!(matches!(
        u_cmp_plan.fingerprint(&u_cmp_layout, &fp64(), &[0, 99, 0, 0]),
        Err(LayoutError::Outside(_))
    ));

    let u_incomp =
        FiniteType::union(vec![u_enum, FiniteType::int(0, 1), FiniteType::bool()]).expect("u_inc");
    let f_incomp = FiniteType::fcn(Domain::Keys(u_dom), u_incomp).expect("f_incomp");
    let u_incomp_layout = StateLayout::new(vec![(intern("z"), f_incomp)]).expect("u_incomp_l");
    let u_incomp_plan = SymmetryPlan::build(&u_incomp_layout, &perms)
        .expect("build")
        .expect("plan");
    let mut bad_buf = vec![0u64; u_incomp_layout.slots()];
    let f_incomp_val = Value::fcn(
        vec![all_vals[67].clone(), all_vals[68].clone()],
        vec![Value::Int(1), Value::Bool(true)],
        false,
    );
    u_incomp_layout
        .encode(&[f_incomp_val], &mut bad_buf)
        .expect("enc incomp");
    assert!(matches!(
        u_incomp_plan.fingerprint(&u_incomp_layout, &fp64(), &bad_buf),
        Err(LayoutError::Value(_))
    ));
}
