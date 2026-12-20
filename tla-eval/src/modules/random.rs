//! O módulo `Randomization` e a aleatoriedade do TLC: o gerador `java.util.Random` semeado por `RandomEnumerableValues` e os subconjuntos e elementos aleatórios que as funções do módulo `TLC` e deste módulo sorteiam com ele.
//!
//! Derivado de `tlc2/module/Randomization.java`, `tlc2/module/TLC.java (RandomElement)`, `tlc2/value/RandomEnumerableValues.java` e `tlc2/value/impl/{EnumerableValue,SetEnumValue,IntervalValue,SetOfFcnsValue,SetOfRcdsValue}.java (getRandomSubset)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b), e o algoritmo documentado de `java.util.Random` (gerador congruencial linear de 48 bits). Licença MIT do original: veja
//! NOTICE.

use std::cell::RefCell;
use std::sync::{Arc, Weak};

use crate::state::StateMut;

use tla_msg::ec;
use tla_value::error::{fail, VResult};
use tla_value::fcn_rcd::FcnRcd;
use tla_value::record::Record;
use tla_value::Value;

use super::support::{cast_int, eval_error, ppr};

const MULTIPLIER: i64 = 0x5DEE_CE66D;
const MASK: i64 = (1 << 48) - 1;

/// `java.util.Random`: o gerador congruencial linear de 48 bits.
#[derive(Debug, Clone)]
pub struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    pub fn new(seed: i64) -> JavaRandom {
        JavaRandom {
            seed: (seed ^ MULTIPLIER) & MASK,
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(MULTIPLIER).wrapping_add(0xB)) & MASK;
        (self.seed >> (48 - bits)) as i32
    }

    /// `nextInt()`: 32 bits do gerador.
    #[cfg(test)]
    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `nextInt(bound)`: o laço de rejeição que evita o viés do módulo.
    pub fn next_int_bound(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            panic!("IllegalArgumentException: bound must be positive");
        }
        let mut r = self.next(31);
        let m = bound - 1;
        if bound & m == 0 {
            return ((i64::from(bound) * i64::from(r)) >> 31) as i32;
        }
        let mut u = r;
        loop {
            r = u % bound;
            if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                return r;
            }
            u = self.next(31);
        }
    }

    /// `nextDouble()`.
    pub fn next_double(&mut self) -> f64 {
        let high = i64::from(self.next(26)) << 27;
        let low = i64::from(self.next(27));
        (high + low) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// `nextLong()`: dois sorteios de 32 bits, o primeiro é a metade alta (com sinal).
    pub fn next_long(&mut self) -> i64 {
        let high = i64::from(self.next(32));
        let low = i64::from(self.next(32));
        (high << 32).wrapping_add(low)
    }
}

#[derive(Clone)]
pub enum StateId {
    State(Weak<StateMut>),
    Flat(u64),
}

impl StateId {
    pub fn from_state(state: &Arc<StateMut>) -> Self {
        Self::State(Arc::downgrade(state))
    }

    pub fn from_flat(id: u64) -> Self {
        Self::Flat(id)
    }
}

impl PartialEq for StateId {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::State(a), Self::State(b)) => Weak::ptr_eq(a, b),
            (Self::Flat(a), Self::Flat(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for StateId {}

/// O gerador de uma thread do jar (`RandomEnumerableValues.RANDOMS`), mais o estado corrente da
/// thread (`IdThread.currentState`).
#[derive(Clone)]
struct Slot {
    rng: Option<JavaRandom>,
    current: Option<(StateId, i64, u32)>,
    initialized_for: Option<StateId>,
}

impl Slot {
    const fn new() -> Slot {
        Slot {
            rng: None,
            current: None,
            initialized_for: None,
        }
    }
}

/// A semente e os dois geradores que a execução usa: o da thread principal (que gera os estados
/// iniciais e reexecuta a expansão depois de um erro) e o do worker (que expande a fila e refaz o
/// traço). No verificador de modelos o gerador do worker é o `TLCStateRandom`: a cada estado
/// expandido ele recomeça da impressão digital do estado combinada com a semente; o da thread
/// principal nunca tem estado corrente e segue a sequência da semente.
#[derive(Clone)]
struct RandomState {
    seed: i64,
    main: Slot,
    worker: Slot,
    in_worker: bool,
}

thread_local! {
    static RANDOM: RefCell<RandomState> = const {
        RefCell::new(RandomState {
            seed: 0,
            main: Slot::new(),
            worker: Slot::new(),
            in_worker: false,
        })
    };
}

/// `RandomEnumerableValues.setSeed(seed)`: guarda a semente e descarta os geradores.
pub fn set_random_seed(seed: i64) {
    RANDOM.with(|random| {
        *random.borrow_mut() = RandomState {
            seed,
            main: Slot::new(),
            worker: Slot::new(),
            in_worker: false,
        }
    });
}

/// `RandomEnumerableValues.reset()`: descarta o gerador da thread corrente; o próximo sorteio
/// recomeça da semente guardada.
pub fn reset_random() {
    RANDOM.with(|random| {
        let mut random = random.borrow_mut();
        let slot = if random.in_worker {
            &mut random.worker
        } else {
            &mut random.main
        };
        slot.rng = None;
        slot.initialized_for = None;
    });
}

/// Passa a usar o gerador do worker (`true`) ou o da thread principal (`false`): o verificador
/// de modelos roda a expansão num worker e o resto na thread principal.
pub fn set_random_worker(in_worker: bool) {
    RANDOM.with(|random| random.borrow_mut().in_worker = in_worker);
}

pub fn random_worker() -> bool {
    RANDOM.with(|random| random.borrow().in_worker)
}

struct RandomGuard(RandomState);

impl Drop for RandomGuard {
    fn drop(&mut self) {
        RANDOM.with(|random| *random.borrow_mut() = self.0.clone());
    }
}

pub fn with_saved_random<R>(run: impl FnOnce() -> R) -> R {
    let saved = RANDOM.with(|random| random.borrow().clone());
    let _guard = RandomGuard(saved);
    run()
}

#[derive(Clone)]
pub struct RandomContext(RandomState);

impl RandomContext {
    pub fn worker_for(state: Option<(StateId, u64, u32)>) -> RandomContext {
        let mut context = RANDOM.with(|random| random.borrow().clone());
        context.in_worker = true;
        context.worker = Slot::new();
        context.worker.current =
            state.map(|(state_id, fingerprint, level)| (state_id, fingerprint as i64, level));
        RandomContext(context)
    }

    pub fn drew(&self) -> bool {
        self.0.worker.rng.is_some()
    }

    pub fn run<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let installed = std::mem::replace(&mut self.0, RandomState::empty());
        let caller = RANDOM.with(|random| std::mem::replace(&mut *random.borrow_mut(), installed));
        let _guard = RandomGuard(caller);
        let result = run();
        self.0 = RANDOM.with(|random| random.borrow().clone());
        result
    }
}

impl RandomState {
    fn empty() -> RandomState {
        RandomState {
            seed: 0,
            main: Slot::new(),
            worker: Slot::new(),
            in_worker: false,
        }
    }
}

/// `IdThread.setCurrentState(state)` e `resetCurrentState()`: o estado cujos sucessores a thread
/// corrente gera, com a impressão digital e o nível dele. Sem ele (estados iniciais) o gerador do
/// worker também segue a sequência da semente.
pub fn set_current_state(state: Option<(StateId, u64, u32)>) {
    RANDOM.with(|random| {
        let mut random = random.borrow_mut();
        let slot = if random.in_worker {
            &mut random.worker
        } else {
            &mut random.main
        };
        slot.current =
            state.map(|(state_id, fingerprint, level)| (state_id, fingerprint as i64, level));
    });
}

/// O nível do estado corrente da thread (`IdThread.getCurrentState().getLevel()`), se há.
pub fn current_level() -> Option<u32> {
    RANDOM.with(|random| {
        let random = random.borrow();
        let slot = if random.in_worker {
            &random.worker
        } else {
            &random.main
        };
        slot.current.as_ref().map(|(_, _, level)| *level)
    })
}

fn with_random<T>(use_random: impl FnOnce(&mut JavaRandom) -> T) -> T {
    super::mark_impure();
    RANDOM.with(|random| {
        let mut random = random.borrow_mut();
        let seed = random.seed;
        let worker = random.in_worker;
        let slot = if worker {
            &mut random.worker
        } else {
            &mut random.main
        };
        let Slot {
            rng,
            current,
            initialized_for,
        } = slot;
        let rng = rng.get_or_insert_with(|| JavaRandom::new(seed));
        if worker {
            // `TLCStateRandom.initialize()`: um estado novo (por identidade) reinicia o gerador.
            if let Some((state_id, fingerprint, _)) = current {
                if initialized_for.as_ref() != Some(state_id) {
                    *rng = JavaRandom::new(*fingerprint ^ seed);
                    *initialized_for = Some(state_id.clone());
                }
            }
        }
        use_random(rng)
    })
}

/// `EnumerableValue.SubsetEnumerator`: os índices `(x * i + a) % n` de uma amostra de `k` entre
/// `n` elementos, com `a` sorteado.
struct SubsetIndices {
    x: i64,
    a: i64,
    n: i32,
    k: i32,
    i: i64,
}

impl SubsetIndices {
    fn new(k: i32, n: i32) -> SubsetIndices {
        let x = if n < 191 { 191 } else { i64::from(i32::MAX) };
        let (k, a) = if n > 0 {
            (k, i64::from(with_random(|random| random.next_int_bound(n))))
        } else {
            (0, 0)
        };
        SubsetIndices { x, a, n, k, i: 0 }
    }

    fn next(&mut self) -> Option<i32> {
        if self.i >= i64::from(self.k) {
            return None;
        }
        if self.n <= 0 {
            self.i += 1;
            return Some(0);
        }
        let index = ((self.x * self.i + self.a) % i64::from(self.n)) as i32;
        self.i += 1;
        Some(index)
    }
}

/// `getRandomSubset(k)` de qualquer valor enumerável.
fn random_subset_of(set: &Value, k: i32) -> VResult<Value> {
    match set {
        Value::Interval(interval) => {
            let n = interval.size()?;
            let mut indices = SubsetIndices::new(k, n);
            let mut picked = Vec::new();
            while let Some(index) = indices.next() {
                picked.push(Value::Int(interval.low.wrapping_add(index)));
            }
            Ok(Value::set(picked, false))
        }
        Value::SetOfFcns(fcns) => {
            let n = set.size()?;
            if needs_big_integer(&[fcns.range.size()?; 1], fcns.domain.size()?) {
                return big_integer_unported();
            }
            let Some(Value::Set(domain)) = fcns.domain.to_set_enum()? else {
                return fail("RandomSubset: o domínio não é um conjunto enumerável");
            };
            domain.normalize()?;
            let domain_elems: Vec<Value> =
                (0..domain.raw_len()).map(|i| domain.raw_at(i)).collect();
            let Some(Value::Set(range)) = fcns.range.to_set_enum()? else {
                return fail("RandomSubset: a imagem não é um conjunto enumerável");
            };
            let range_elems: Vec<Value> = (0..range.raw_len()).map(|i| range.raw_at(i)).collect();
            let modulus = fcns.range.size()?;
            let mut indices = SubsetIndices::new(k, n);
            let mut picked = Vec::new();
            while let Some(idx) = indices.next() {
                let mut values = vec![Value::Null; domain_elems.len()];
                for i in 0..domain_elems.len() {
                    let scaled = (f64::from(idx) / f64::from(modulus).powi(i as i32)).floor();
                    let at = (scaled as i64 % i64::from(modulus)) as usize;
                    let last = values.len() - 1 - i;
                    values[last] = range_elems.get(at).cloned().unwrap_or(Value::Null);
                }
                picked.push(Value::Fcn(Arc::new(FcnRcd::from_domain(
                    domain_elems.clone(),
                    values,
                    true,
                ))));
            }
            Ok(Value::set(picked, false))
        }
        Value::SetOfRcds(rcds) => {
            let n = set.size()?;
            let sizes = rcds
                .values
                .iter()
                .map(Value::size)
                .collect::<VResult<Vec<_>>>()?;
            if needs_big_integer(&sizes, 1) {
                return big_integer_unported();
            }
            let mut converted: Vec<Vec<Value>> = Vec::new();
            let mut rescale_by = vec![1i32; rcds.values.len()];
            let mut elems_so_far = 1i32;
            for i in (0..rcds.values.len()).rev() {
                let Some(Value::Set(values)) = rcds.values[i].to_set_enum()? else {
                    return fail("RandomSubset: um componente não é um conjunto enumerável");
                };
                rescale_by[i] = elems_so_far;
                elems_so_far = elems_so_far.wrapping_mul(values.raw_len() as i32);
                converted.insert(0, (0..values.raw_len()).map(|j| values.raw_at(j)).collect());
            }
            let names = rcds.names.to_vec();
            let mut indices = SubsetIndices::new(k, n);
            let mut picked = Vec::new();
            while let Some(idx) = indices.next() {
                let mut fields = Vec::with_capacity(names.len());
                for i in 0..names.len() {
                    let modulus = converted[i].len() as i32;
                    let rescaled = idx / rescale_by[i];
                    fields.push(converted[i][(rescaled % modulus) as usize].clone());
                }
                picked.push(Value::Record(Arc::new(Record::new(
                    names.clone(),
                    fields,
                    false,
                ))));
            }
            Ok(Value::set(picked, false))
        }
        Value::Set(_) => set_enum_subset(set, k),
        other => match other.to_set_enum()? {
            Some(converted @ Value::Set(_)) => set_enum_subset(&converted, k),
            _ => fail(format!(
                "RandomSubset: {} não se converte em conjunto enumerado",
                other.java_class()
            )),
        },
    }
}

fn set_enum_subset(set: &Value, k: i32) -> VResult<Value> {
    let Value::Set(set) = set else {
        unreachable!("conjunto enumerado")
    };
    set.normalize()?;
    let n = set.size()? as i32;
    let mut indices = SubsetIndices::new(k, n);
    let mut picked = Vec::new();
    while let Some(index) = indices.next() {
        picked.push(set.raw_at(index as usize));
    }
    Ok(Value::set(picked, false))
}

/// `needBigInteger()`: o produto dos tamanhos passa de 32 bits.
fn needs_big_integer(sizes: &[i32], exponent: i32) -> bool {
    let mut size: i64 = 1;
    for _ in 0..exponent.max(0) {
        for each in sizes {
            size *= i64::from(*each);
            if size < i64::from(i32::MIN) || size > i64::from(i32::MAX) {
                return true;
            }
        }
    }
    false
}

/// O sorteio com `BigInteger` (conjuntos com mais de 2^31 elementos) ainda não foi portado.
fn big_integer_unported() -> VResult<Value> {
    fail("RandomSubset sobre um conjunto de mais de 2^31 elementos usa BigInteger, que ainda não foi portado")
}

pub fn random_subset(args: &[Value]) -> VResult<Value> {
    let (v1, v2) = (&args[0], &args[1]);
    if !matches!(v1, Value::Int(_)) {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["first", "RandomSubset", "nonnegative integer", &ppr(v1)?],
        ));
    }
    if !v2.is_enumerable() {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "RandomSubset", "a finite set", &ppr(v2)?],
        ));
    }
    random_subset_of(v2, cast_int(v1))
}

/// `RandomSetOfSubsets` e `RandomSubsetSet` usam `SubsetValue.getRandomSetOfSubsets`, que ainda
/// não foi portado.
fn needs_subset_sampler(name: &str) -> VResult<Value> {
    fail(format!(
        "{name} usa o sorteio de subconjuntos de SubsetValue, que ainda não foi portado (CD-TLARS-005)"
    ))
}

pub fn random_set_of_subsets(_args: &[Value]) -> VResult<Value> {
    needs_subset_sampler("RandomSetOfSubsets")
}

pub fn random_subset_set(_args: &[Value]) -> VResult<Value> {
    needs_subset_sampler("RandomSubsetSet")
}

/// `TLC.RandomElement(val)`.
pub fn random_element_of(val: &Value) -> VResult<Value> {
    match val {
        Value::SetOfFcns(fcns) => {
            val.normalize()?;
            let Some(Value::Set(domain)) = fcns.domain.to_set_enum()? else {
                return Err(eval_error(
                    ec::TLC_MODULE_APPLYING_TO_WRONG_VALUE,
                    &["RandomElement", "a finite set", &ppr(val)?],
                ));
            };
            domain.normalize()?;
            let mut dom = Vec::new();
            let mut vals = Vec::new();
            for i in 0..domain.raw_len() {
                dom.push(domain.raw_at(i));
                vals.push(random_element_of(&fcns.range)?);
            }
            Ok(Value::fcn(dom, vals, true))
        }
        Value::SetOfRcds(rcds) => {
            val.normalize()?;
            let mut vals = Vec::new();
            for component in &rcds.values {
                vals.push(random_element_of(component)?);
            }
            let names = rcds.names.to_vec();
            Ok(Value::record(names, vals, true))
        }
        Value::SetOfTuples(tuples) => {
            val.normalize()?;
            let mut vals = Vec::new();
            for component in &tuples.sets {
                vals.push(random_element_of(component)?);
            }
            Ok(Value::tuple(vals))
        }
        other => {
            let Some(Value::Set(set)) = other.to_set_enum()? else {
                return Err(eval_error(
                    ec::TLC_MODULE_APPLYING_TO_WRONG_VALUE,
                    &["RandomElement", "a finite set", &ppr(other)?],
                ));
            };
            let size = set.size()?;
            let index = (with_random(JavaRandom::next_double) * size as f64).floor() as usize;
            Ok(if index < set.raw_len() {
                set.raw_at(index)
            } else {
                Value::Null
            })
        }
    }
}
