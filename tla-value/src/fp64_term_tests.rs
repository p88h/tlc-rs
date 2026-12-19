use super::*;
use crate::test_support::fresh;

const ONE: u64 = 0x8000_0000_0000_0000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn int(&mut self) -> i32 {
        match self.below(4) {
            0 => self.next() as i32,
            1 => -(self.below(1000) as i32),
            _ => self.below(16) as i32,
        }
    }
}

const WORDS: [&str; 8] = ["", "a", "bc", "def", "ghij", "long word here", "é", "😀x"];
const FIELDS: [&str; 6] = ["f", "g", "pc", "msgs", "value", "x1"];
const MODELS: [&str; 3] = ["p1", "p2", "p3"];

fn atom(rng: &mut Rng) -> Value {
    match rng.below(6) {
        0 => Value::Int(rng.int()),
        1 => Value::Bool(rng.below(2) == 0),
        2 => Value::string(WORDS[rng.below(WORDS.len() as u64) as usize]),
        3 => Value::model(MODELS[rng.below(MODELS.len() as u64) as usize]),
        4 => {
            let low = rng.below(8) as i32 - 4;
            Value::interval(low, low + rng.below(6) as i32 - 1)
        }
        _ => Value::Int(rng.below(4) as i32),
    }
}

fn shuffled<T>(rng: &mut Rng, mut items: Vec<T>) -> Vec<T> {
    for i in (1..items.len()).rev() {
        items.swap(i, rng.below(i as u64 + 1) as usize);
    }
    items
}

fn element(rng: &mut Rng, kind: u64) -> Value {
    match kind {
        0 => Value::Int(rng.int()),
        1 => Value::string(WORDS[rng.below(WORDS.len() as u64) as usize]),
        2 => Value::tuple(vec![Value::Int(rng.int()), Value::Int(rng.int())]),
        3 => Value::set(vec![Value::Int(rng.int()), Value::Int(rng.int())], false),
        4 => {
            let names = vec![tla_intern::intern("f"), tla_intern::intern("g")];
            let values = vec![Value::Int(rng.int()), Value::Bool(rng.below(2) == 0)];
            Value::record(names, values, false)
        }
        _ => Value::model(MODELS[rng.below(MODELS.len() as u64) as usize]),
    }
}

fn random_value(rng: &mut Rng, depth: u32) -> Value {
    if depth == 0 || rng.below(4) == 0 {
        return atom(rng);
    }
    let len = rng.below(5) as usize;
    let children =
        |rng: &mut Rng| -> Vec<Value> { (0..len).map(|_| random_value(rng, depth - 1)).collect() };
    match rng.below(7) {
        0 => {
            let kind = rng.below(6);
            Value::set((0..len).map(|_| element(rng, kind)).collect(), false)
        }
        1 => Value::tuple(children(rng)),
        2 => {
            let names = shuffled(rng, FIELDS.to_vec());
            let names: Vec<_> = names[..len].iter().map(|n| tla_intern::intern(n)).collect();
            Value::record(names, children(rng), false)
        }
        3 => {
            let domain = shuffled(
                rng,
                (0..len as i32).map(|i| Value::Int(i * 3 - 2)).collect(),
            );
            Value::fcn(domain, children(rng), false)
        }
        4 => {
            let low = rng.below(5) as i32 - 2;
            Value::fcn_interval(low, low + len as i32 - 1, children(rng))
        }
        5 => {
            let domain = shuffled(rng, WORDS[..len].iter().map(|w| Value::string(w)).collect());
            Value::fcn(domain, children(rng), false)
        }
        _ => {
            if rng.below(2) == 0 {
                Value::set(Vec::new(), true)
            } else {
                Value::tuple(Vec::new())
            }
        }
    }
}

fn check(fp64: &Fp64, value: &Value, rng: &mut Rng) {
    let term = Fp64Term::of(fp64, value).expect("a fold").expect("a term");
    for fp in [0, ONE, u64::MAX, fp64.new_fp(), rng.next(), rng.next()] {
        let folded = value.fingerprint(fp64, fp).expect("a fingerprint");
        assert_eq!(
            term.apply(fp64, fp),
            folded,
            "fp {fp:#x} value {}",
            value.to_text()
        );
        let len = Fp64Term::byte_len(fp64, value)
            .expect("a walk")
            .expect("a length");
        assert_eq!(Fp64Term::after_fold(fp64, fp, folded, len), term);
    }
}

#[test]
fn a_term_gives_the_fold_for_every_polynomial_and_seed() {
    let _gate = fresh();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for index in 0..131 {
        let fp64 = Fp64::from_index(index).expect("a polynomial");
        if index % 2 == 1 {
            fp64.freeze_interned();
        }
        for _ in 0..24 {
            let value = random_value(&mut rng, 4);
            check(&fp64, &value, &mut rng);
        }
    }
}

#[test]
fn a_term_covers_atoms_empty_values_and_deep_nesting() {
    let _gate = fresh();
    let mut rng = Rng(7);
    let fp64 = Fp64::from_index(0).expect("a polynomial");
    let mut deep = Value::Int(1);
    for level in 0..40 {
        deep = match level % 3 {
            0 => Value::tuple(vec![deep, Value::string("x")]),
            1 => Value::set(vec![deep], false),
            _ => Value::fcn_interval(1, 1, vec![deep]),
        };
    }
    let values = [
        Value::Int(0),
        Value::Int(i32::MIN),
        Value::Bool(true),
        Value::string(""),
        Value::model("p1"),
        Value::interval(1, 0),
        Value::interval(-3, 9),
        Value::set(Vec::new(), true),
        Value::tuple(Vec::new()),
        Value::fcn_interval(1, 0, Vec::new()),
        deep,
    ];
    for value in &values {
        check(&fp64, value, &mut rng);
    }
}

#[test]
fn a_term_of_an_unnormalized_set_is_the_term_of_the_normalized_set() {
    let _gate = fresh();
    let fp64 = Fp64::from_index(5).expect("a polynomial");
    let raw = Value::set(vec![Value::Int(3), Value::Int(1), Value::Int(3)], false);
    let sorted = Value::set(vec![Value::Int(1), Value::Int(3)], true);
    let a = Fp64Term::of(&fp64, &raw).expect("a fold");
    let b = Fp64Term::of(&fp64, &sorted).expect("a fold");
    assert_eq!(a, b);
    assert_eq!(a.map(|term| term.len()), Some(15));
    let atom = Fp64Term::of(&fp64, &Value::Bool(true)).expect("a fold");
    assert_eq!(atom.map(|term| term.len()), Some(2));
}

#[test]
fn a_value_without_a_fingerprint_or_a_byte_length_has_no_term() {
    let _gate = fresh();
    let fp64 = Fp64::from_index(0).expect("a polynomial");
    let bad = Value::tuple(vec![Value::Int(1), Value::Undef]);
    assert!(Fp64Term::of(&fp64, &bad).is_err());
    let null = Value::tuple(vec![Value::Int(1), Value::Null]);
    assert_eq!(Fp64Term::byte_len(&fp64, &null).ok(), Some(None));
}

#[test]
fn a_shift_by_n_zero_bytes_is_n_zero_byte_steps() {
    let mut rng = Rng(99);
    for index in [0, 3, 130] {
        let fp64 = Fp64::from_index(index).expect("a polynomial");
        for len in [
            0u64,
            1,
            7,
            8,
            9,
            63,
            64,
            65,
            1000,
            4097,
            8 << 20,
            (8 << 20) + 13,
        ] {
            let fp = rng.next();
            let mut slow = fp;
            let mut left = len;
            while left > 0 {
                let step = left.min(u64::from(u32::MAX));
                slow = fp64.extend_zeros(slow, step as u32);
                left -= step;
            }
            assert_eq!(fp64.shift(fp, len), slow, "poly {index} len {len}");
        }
    }
}
