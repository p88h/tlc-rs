use super::*;
use crate::fp64::Fp64;

fn fresh() -> tla_intern::Exclusive {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    crate::model::init();
    gate
}

#[test]
fn compare_and_fingerprint_under_perms_match_materialized_permute() {
    let _gate = fresh();
    let fp64 = Fp64::from_index(0).expect("fp64");
    let (s1, s2, s3) = (Value::model("s1"), Value::model("s2"), Value::model("s3"));
    crate::model::set_values();
    let (Value::Model(m1), Value::Model(m2), Value::Model(m3)) =
        (s1.clone(), s2.clone(), s3.clone())
    else {
        unreachable!()
    };
    let mut swap12 = MVPerm::new();
    swap12.put(&m1, &m2).unwrap();
    swap12.put(&m2, &m1).unwrap();
    assert!(swap12.is_bijection() && swap12.stabilizes_range(0, 3));
    let mut cyc = MVPerm::new();
    cyc.put(&m1, &m2).unwrap();
    cyc.put(&m2, &m3).unwrap();
    cyc.put(&m3, &m1).unwrap();
    assert!(cyc.is_bijection() && cyc.stabilizes_range(0, 3));
    let mut non_bij = MVPerm::new();
    non_bij.put(&m1, &m2).unwrap();
    assert!(!non_bij.is_bijection());
    let (k_src, k_bal) = (tla_intern::intern("src"), tla_intern::intern("bal"));
    let msg_a = Value::record(vec![k_src, k_bal], vec![s2.clone(), Value::Int(1)], false);
    let msg_b = Value::record(vec![k_src, k_bal], vec![s1.clone(), Value::Int(2)], false);
    let msgs = Value::set(vec![msg_a, msg_b], false);
    let node = Value::fcn(
        vec![s1.clone(), s2.clone(), s3.clone()],
        vec![Value::Int(10), Value::Int(20), Value::Int(30)],
        false,
    );
    let slots = Value::Fcn(Arc::new(FcnRcd::with_shared_domain(
        FcnRcd::interval_domain_list(1, 3),
        vec![s2, s3, s1],
        true,
    )));
    let state = Value::tuple(vec![msgs, node, slots]);
    assert!(prepare_fast_symmetry(&state).unwrap());
    for pa in [None, Some(&swap12), Some(&cyc)] {
        let mat_a = permute_if(&state, pa).unwrap();
        for pb in [None, Some(&swap12), Some(&cyc)] {
            let mat_b = permute_if(&state, pb).unwrap();
            assert_eq!(
                compare_under_perms(&state, pa, &state, pb)
                    .unwrap()
                    .signum(),
                mat_a.compare_to(&mat_b).unwrap().signum()
            );
        }
        if let Some(p) = pa {
            assert_eq!(
                fingerprint_under_perm(&state, &fp64, fp64.new_fp(), p).unwrap(),
                mat_a.fingerprint(&fp64, fp64.new_fp()).unwrap()
            );
        }
    }
}
