//! O conjunto das partes de um conjunto, `SUBSET S`.
//!
//! Derivado de `tlc2/value/impl/SubsetValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tla_msg::ec;

use crate::enumerate::{Elements, ElementsSource};
use crate::error::{catch_throwable, fail, fail_code, rethrow, VResult};
use crate::kind;
use crate::lazy::{expand, shown, LazyCache, LazySet};
use crate::set_enum::SetEnum;
use crate::value::{npe, Value};

/// `SubsetValue`.
#[derive(Debug)]
pub struct SetSubset {
    pub set: Value,
    cache: LazyCache,
    /// O enumerador do conjunto vazio, que o original guarda no objeto e reaproveita: duas
    /// enumerações de um mesmo `SUBSET {}` ao mesmo tempo dividem este estado.
    empty_done: Arc<AtomicBool>,
}

impl SetSubset {
    pub fn new(set: Value) -> SetSubset {
        SetSubset {
            set,
            cache: LazyCache::default(),
            empty_done: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn unshared_copy(&self) -> SetSubset {
        SetSubset {
            set: self.set.unshared_copy(),
            cache: self.cache.unshared_copy(),
            empty_done: Arc::new(AtomicBool::new(self.empty_done.load(Ordering::Relaxed))),
        }
    }

    /// `elementsNormalized()`: os subconjuntos por tamanho e, dentro do tamanho, por índices
    /// crescentes, cada um já normalizado.
    fn elements_normalized(&self) -> VResult<Elements> {
        let n = self.set.size()?;
        if n == 0 {
            self.empty_done.store(false, Ordering::Relaxed);
            return Ok(Elements::Lazy(Box::new(EmptyOnce {
                done: Arc::clone(&self.empty_done),
            })));
        }
        // `set.toSetEnum().normalize()`: um valor que não vira conjunto enumerado é
        // `NullPointerException`
        let Some(Value::Set(enumerated)) = self.set.to_set_enum()? else {
            npe()
        };
        enumerated.normalize()?;
        Ok(Elements::Lazy(Box::new(SubsetElements {
            n: n as usize,
            elems: enumerated,
            k: 0,
            indices: vec![0; n as usize],
        })))
    }
}

impl LazySet for SetSubset {
    fn cache(&self) -> &LazyCache {
        &self.cache
    }

    fn kind(&self) -> u8 {
        kind::SUBSETVALUE
    }

    fn elements(&self, _me: &Value) -> VResult<Elements> {
        match self.cache.ready() {
            None => self.elements_normalized(),
            Some(set) => Ok(Value::Set(set)
                .elements()?
                .expect("um conjunto enumerado é enumerável")),
        }
    }

    fn member(&self, me: &Value, val: &Value) -> VResult<bool> {
        if !crate::source::is_recording() {
            if let Value::Set(set) = val {
                for elem in set.normalized_elems()? {
                    if !self.set.member(elem)? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
            if let Value::Interval(intv) = val {
                for i in intv.low..=intv.high {
                    if !self.set.member(&Value::Int(i))? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
        }
        match val.elements()? {
            Some(mut elements) => {
                while let Some(elem) = elements.next_element()? {
                    if !self.set.member(&elem)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            None => fail(format!(
                "Attempted to check if the non-enumerable value\n{}\nis element of\n{}",
                shown(val)?,
                shown(me)?
            )),
        }
    }

    fn is_finite(&self, _me: &Value) -> VResult<bool> {
        self.set.is_finite()
    }

    fn size(&self, me: &Value) -> VResult<i32> {
        let size = self.set.size()?;
        if size >= 31 {
            return fail_code(
                ec::TLC_MODULE_OVERFLOW,
                format!("the number of elements in:\n{}", shown(me)?),
            );
        }
        Ok(1 << size)
    }

    fn is_normalized(&self) -> bool {
        self.cache.ready().is_some_and(|set| set.is_normalized())
    }

    fn normalize(&self) -> VResult<()> {
        match self.cache.ready() {
            None => self.set.normalize(),
            Some(set) => set.normalize(),
        }
    }

    fn deep_normalize(&self) -> VResult<()> {
        self.set.deep_normalize()?;
        match self.cache.mark_for_deep_normalize() {
            Some(set) => Value::Set(set).deep_normalize(),
            None => Ok(()),
        }
    }

    fn is_defined(&self) -> bool {
        self.set.is_defined()
    }

    /// `new ValueVec(this.size())`: o tamanho é calculado antes de enumerar, e pode falhar.
    fn vec_capacity(&self, me: &Value) -> VResult<usize> {
        Ok(self.size(me)? as usize)
    }

    /// A enumeração devolve os subconjuntos em ordem normalizada.
    fn enumerated_is_normalized(&self) -> bool {
        true
    }

    fn compare_to(&self, me: &Value, other: &Value) -> VResult<i32> {
        if let Value::Subset(other) = other {
            return self.set.compare_to(&other.set);
        }
        Value::Set(self.convert_and_cache(me)?).compare_to(other)
    }

    fn equals(&self, me: &Value, other: &Value) -> VResult<bool> {
        if let Value::Subset(other) = other {
            return self.set.equals(&other.set);
        }
        Value::Set(self.convert_and_cache(me)?).equals(other)
    }

    fn print(&self, me: &Value, out: &mut String, offset: i32, swallow: bool) -> VResult<()> {
        let mut unlazy = expand();
        if unlazy {
            match catch_throwable(|| Ok(self.set.size()? < 7)) {
                Ok(small) => unlazy = small,
                Err(_) if swallow => unlazy = false,
                Err(thrown) => return rethrow(thrown),
            }
        }
        if unlazy {
            let set = self.to_set_enum(me)?;
            Value::Set(set).print(out, offset, swallow)
        } else {
            out.push_str("SUBSET ");
            self.set.print(out, offset, swallow)
        }
    }

    fn except_message(&self, me: &Value, _single: bool) -> VResult<String> {
        Ok(format!(
            "Attempted to apply EXCEPT to the set {}.",
            shown(me)?
        ))
    }
}

/// O enumerador de `SUBSET {}`: devolve o conjunto vazio uma vez.
#[derive(Debug)]
struct EmptyOnce {
    done: Arc<AtomicBool>,
}

impl ElementsSource for EmptyOnce {
    fn reset(&mut self) -> VResult<()> {
        self.done.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn next_element(&mut self) -> VResult<Option<Value>> {
        if self.done.load(Ordering::Relaxed) {
            return Ok(None);
        }
        self.done.store(true, Ordering::Relaxed);
        Ok(Some(Value::set(Vec::new(), true)))
    }
}

/// O enumerador de `elementsNormalized()`: o conjunto vazio, depois os subconjuntos de 1
/// elemento, de 2, e assim até `n`; dentro de cada tamanho, os índices (posições no conjunto
/// normalizado) crescem como um odômetro cujo dígito mais à direita gira mais rápido.
#[derive(Debug)]
struct SubsetElements {
    n: usize,
    elems: Arc<SetEnum>,
    k: usize,
    indices: Vec<usize>,
}

impl SubsetElements {
    fn reset_to(&mut self, k: usize) {
        self.k = k;
        if k > self.n {
            return;
        }
        for (i, slot) in self.indices.iter_mut().enumerate().take(k) {
            *slot = i;
        }
    }
}

impl ElementsSource for SubsetElements {
    fn reset(&mut self) -> VResult<()> {
        self.reset_to(0);
        Ok(())
    }

    fn next_element(&mut self) -> VResult<Option<Value>> {
        if self.k > self.n {
            return Ok(None);
        }
        if self.k == 0 {
            self.reset_to(1);
            return Ok(Some(Value::set(Vec::new(), true)));
        }
        let (k, n) = (self.k, self.n);
        let mut vals = vec![Value::Null; k];
        let mut i = k as isize - 1;
        for j in (0..k).rev() {
            vals[j] = self.elems.raw_at(self.indices[j]);
            if self.indices[j] + k - j == n {
                i = j as isize - 1;
            }
        }
        let result = Value::set(vals, true);
        if self.indices[0] == n - k {
            // acabou o tamanho k: o próximo elemento é o primeiro de tamanho k + 1
            self.reset_to(k + 1);
            return Ok(Some(result));
        }
        let at = i as usize;
        self.indices[at] += 1;
        for right in at + 1..k {
            self.indices[right] = self.indices[right - 1] + 1;
        }
        Ok(Some(result))
    }
}
