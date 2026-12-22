use std::sync::Arc;

use tla_value::lazy::{
    SetCap, SetCup, SetDiff, SetOfFcns, SetOfRcds, SetOfTuples, SetSubset, SetUnion,
};
use tla_value::{Fp64, Value};

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

fn field_names() -> [tla_intern::Tok; 4] {
    [
        tla_intern::intern("a"),
        tla_intern::intern("b"),
        tla_intern::intern("c"),
        tla_intern::intern("d"),
    ]
}

fn gen_atom(rng: &mut SplitMix64) -> Value {
    match rng.gen_range(5) {
        0 => Value::Bool(rng.gen_range(2) == 1),
        1 => Value::Int((rng.gen_range(5) as i32) - 2),
        2 => {
            const LABELS: [&str; 3] = ["x", "y", "z"];
            Value::string(LABELS[rng.gen_range(LABELS.len())])
        }
        3 => {
            const MODELS: [&str; 3] = ["m1", "m2", "m3"];
            Value::model(MODELS[rng.gen_range(MODELS.len())])
        }
        _ => {
            let low = rng.gen_range(3) as i32;
            let span = rng.gen_range(2) as i32;
            Value::interval(low, low + span)
        }
    }
}

fn gen_small_set(rng: &mut SplitMix64, depth: usize) -> Value {
    if depth == 0 {
        let len = 1 + rng.gen_range(2);
        let mut elems = Vec::with_capacity(len);
        for _ in 0..len {
            elems.push(Value::Int(rng.gen_range(3) as i32));
        }
        let v = Value::set(elems, false);
        if let Value::Set(ref set) = v {
            let _ = set.normalized_elems();
        }
        return v;
    }
    let len = 1 + rng.gen_range(2);
    let mut elems = Vec::with_capacity(len);
    for _ in 0..len {
        elems.push(gen_value(rng, depth - 1));
    }
    let v = Value::set(elems, false);
    if rng.gen_range(2) == 0 {
        if let Value::Set(ref set) = v {
            let _ = set.normalized_elems();
        }
    }
    v
}

fn gen_record(rng: &mut SplitMix64, depth: usize) -> Value {
    let all = field_names();
    let len = 1 + rng.gen_range(2);
    let mut names = Vec::with_capacity(len);
    let mut values = Vec::with_capacity(len);
    let child_depth = depth.saturating_sub(1);
    for &tok in all.iter().take(len) {
        names.push(tok);
        values.push(gen_value(rng, child_depth));
    }
    let v = Value::record(names, values, false);
    if rng.gen_range(2) == 0 {
        if let Value::Record(ref rec) = v {
            let _ = rec.normalized_parts();
        }
    }
    v
}

fn gen_nested_fcn(rng: &mut SplitMix64, depth: usize) -> Value {
    let len = 1 + rng.gen_range(2);
    let mut domain = Vec::with_capacity(len);
    let mut values = Vec::with_capacity(len);
    let child_depth = depth.saturating_sub(1);
    for _ in 0..len {
        let key = match rng.gen_range(4) {
            0 if depth >= 2 => gen_nested_fcn(rng, child_depth),
            1 => gen_record(rng, child_depth),
            2 => gen_small_set(rng, child_depth),
            _ => gen_value(rng, child_depth),
        };
        domain.push(key);
        values.push(gen_value(rng, child_depth));
    }
    let v = Value::fcn(domain, values, false);
    if rng.gen_range(2) == 0 {
        if let Value::Fcn(ref fcn) = v {
            let _ = fcn.normalized_parts();
        }
    }
    v
}

fn gen_value(rng: &mut SplitMix64, depth: usize) -> Value {
    if depth == 0 {
        return gen_atom(rng);
    }
    match rng.gen_range(16) {
        0..=1 => gen_atom(rng),
        2..=3 => gen_small_set(rng, depth),
        4 => {
            let len = rng.gen_range(3);
            let mut elems = Vec::with_capacity(len);
            for _ in 0..len {
                elems.push(gen_value(rng, depth - 1));
            }
            Value::tuple(elems)
        }
        5 => gen_record(rng, depth),
        6..=9 => gen_nested_fcn(rng, depth),
        10 => {
            let len = 1 + rng.gen_range(2);
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(gen_value(rng, depth - 1));
            }
            Value::fcn_interval(1, len as i32, values)
        }
        11 => {
            let s1 = gen_small_set(rng, depth - 1);
            let s2 = gen_small_set(rng, depth - 1);
            match rng.gen_range(3) {
                0 => Value::Cup(Arc::new(SetCup::new(s1, s2))),
                1 => Value::Cap(Arc::new(SetCap::new(s1, s2))),
                _ => Value::Diff(Arc::new(SetDiff::new(s1, s2))),
            }
        }
        12 => Value::Subset(Arc::new(SetSubset::new(gen_small_set(rng, depth - 1)))),
        13 => {
            let dom = gen_small_set(rng, (depth - 1).min(1));
            let range = gen_small_set(rng, (depth - 1).min(1));
            Value::SetOfFcns(Arc::new(SetOfFcns::new(dom, range)))
        }
        14 => {
            let all = field_names();
            let names = vec![all[0], all[1]];
            let vals = vec![
                gen_small_set(rng, (depth - 1).min(1)),
                gen_small_set(rng, (depth - 1).min(1)),
            ];
            match SetOfRcds::new(names, vals, false) {
                Ok(rcd) => Value::SetOfRcds(Arc::new(rcd)),
                Err(_) => Value::interval(1, 2),
            }
        }
        _ => {
            if rng.gen_range(2) == 0 {
                let sets = vec![
                    gen_small_set(rng, (depth - 1).min(1)),
                    gen_small_set(rng, (depth - 1).min(1)),
                ];
                Value::SetOfTuples(Arc::new(SetOfTuples::new(sets)))
            } else {
                let inner = gen_small_set(rng, (depth - 1).min(1));
                let outer = Value::set(vec![inner], true);
                Value::Union(Arc::new(SetUnion::new(outer)))
            }
        }
    }
}

fn build_deep_nested_fcn(levels: usize, variant: i32) -> Value {
    let mut current = Value::fcn(vec![Value::Int(1)], vec![Value::Int(variant)], true);
    for level in 0..levels {
        let domain_elem = current;
        let dom = Value::set(vec![domain_elem], true);
        let mapped = Value::fcn(
            vec![Value::Int(level as i32)],
            vec![Value::Int(variant)],
            true,
        );
        let fcn = Value::fcn(vec![dom], vec![mapped], false);
        if let Value::Fcn(ref f) = fcn {
            let _ = f.normalized_parts();
        }
        current = fcn;
    }
    let set = Value::set(vec![current], false);
    if let Value::Set(ref s) = set {
        let _ = s.normalized_elems();
    }
    set
}

fn build_valid_normalized_cases(count: usize) -> Vec<(Value, u64)> {
    let fp64 = Fp64::from_index(0).expect("fp64 poly 0");
    let seed = fp64.new_fp();
    let mut out = Vec::with_capacity(count);
    for depth in 2..=4 {
        for variant in 0..4 {
            let v = build_deep_nested_fcn(depth, variant);
            let fp = v.fingerprint(&fp64, seed).expect("deep nested fp");
            out.push((v, fp));
        }
    }
    let mut rng = SplitMix64::new(0x5A17_BEEF_1190_0001);
    while out.len() < count {
        let depth = 1 + rng.gen_range(5);
        let v = gen_value(&mut rng, depth);
        if let Ok(fp) = v.fingerprint(&fp64, seed) {
            out.push((v, fp));
        }
    }
    out
}

#[test]
fn nested_random_trees_survive_unshared_deep_copy_fp_and_compare() {
    let fp64 = Fp64::from_index(0).expect("fp64 poly 0");
    let seed = fp64.new_fp();
    let mut rng = SplitMix64::new(0xC0FF_EE11_9000_0001);
    let mut trees = vec![build_deep_nested_fcn(4, 7), build_deep_nested_fcn(5, 13)];
    let names = field_names();
    trees.push(Value::record(
        vec![names[0], names[1]],
        vec![build_deep_nested_fcn(4, 3), build_deep_nested_fcn(3, 5)],
        false,
    ));
    for _ in 0..256 {
        let depth = 1 + rng.gen_range(5);
        trees.push(gen_value(&mut rng, depth));
    }

    let mut fingerprinted = 0usize;
    for value in &trees {
        let unshared = value.unshared_copy();
        let _ = value.deep_copy();
        let _ = value.compare_to(&unshared);
        let _ = value.equals(&unshared);
        if let Ok(fp) = value.fingerprint(&fp64, seed) {
            fingerprinted += 1;
            assert_eq!(unshared.fingerprint(&fp64, seed).ok(), Some(fp));
            assert_eq!(value.equals(&unshared).ok(), Some(true));
            if let Ok(dc) = value.deep_copy() {
                assert_eq!(dc.fingerprint(&fp64, seed).ok(), Some(fp));
                assert_eq!(value.equals(&dc).ok(), Some(true));
            }
        }
    }
    assert!(
        fingerprinted >= 64,
        "expected >= 64 valid fingerprinted nested trees, got {fingerprinted}"
    );
}

#[test]
fn concurrent_nested_unshared_copy_and_fingerprint_across_four_threads() {
    let cases = Arc::new(build_valid_normalized_cases(128));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let shared = Arc::clone(&cases);
        handles.push(std::thread::spawn(move || {
            let fp64 = Fp64::from_index(0).expect("fp64 poly 0");
            let seed = fp64.new_fp();
            for _ in 0..3 {
                for (value, expected_fp) in shared.iter() {
                    let copy = value.unshared_copy();
                    assert_eq!(copy.fingerprint(&fp64, seed).ok(), Some(*expected_fp));
                    assert_eq!(value.equals(&copy).ok(), Some(true));
                }
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker thread panicked");
    }
}
