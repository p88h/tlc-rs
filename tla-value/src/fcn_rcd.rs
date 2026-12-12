//! A função definida por enumeração `(d1 :> v1 @@ d2 :> v2)`: domínio e valores, ou um intervalo e valores; normalizada pela ordem dos elementos do domínio.
//!
//! Derivado de `tlc2/value/impl/FcnRcdValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::error::{fail, VResult};
use crate::interval::Interval;
use crate::shared::{LocalSealedCache, SharedList};
use crate::spin::{lock, Spin};
use crate::value::Value;

/// `FcnRcdValue`. Com `intv`, o domínio é o intervalo e `domain` é nulo; senão `domain` guarda os
/// elementos. O domínio é compartilhado entre cópias (`takeExcept`, `deepCopy`) e se ordena no
/// lugar, como no original. Normalizado, ele vira só de leitura (CD-TLARS-104).
#[derive(Debug)]
pub struct FcnRcd {
    domain: Option<Arc<SharedList<Value>>>,
    pub intv: Option<Interval>,
    pub values: Spin<Vec<Value>>,
    norm: AtomicBool,
}

type IntervalDomainEntry = ((i32, i32), Arc<SharedList<Value>>);

thread_local! {
    static LOCAL_DOMAINS: std::cell::RefCell<LocalSealedCache<Value>> =
        const { std::cell::RefCell::new(LocalSealedCache::new()) };
    static INTERVAL_DOMAINS: std::cell::RefCell<Vec<IntervalDomainEntry>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl FcnRcd {
    /// `new FcnRcdValue(domain, values, isNorm)`.
    pub fn interval_domain_list(low: i32, high: i32) -> Arc<SharedList<Value>> {
        let len = (i64::from(high) - i64::from(low) + 1).max(0) as usize;
        if len <= 4096 {
            return INTERVAL_DOMAINS.with(|cell| {
                let mut cache = cell.borrow_mut();
                if let Some((_, found)) = cache.iter().find(|(k, _)| *k == (low, high)) {
                    return Arc::clone(found);
                }
                let dom = Arc::new(SharedList::sealed((low..=high).map(Value::Int).collect()));
                if cache.len() >= 16 {
                    cache.remove(0);
                }
                cache.push(((low, high), Arc::clone(&dom)));
                dom
            });
        }
        Arc::new(SharedList::sealed((low..=high).map(Value::Int).collect()))
    }

    pub fn from_domain(domain: Vec<Value>, values: Vec<Value>, is_norm: bool) -> FcnRcd {
        let domain = if is_norm {
            SharedList::sealed(domain)
        } else {
            SharedList::open(domain)
        };
        FcnRcd::with_shared_domain(Arc::new(domain), values, is_norm)
    }

    /// O mesmo domínio, compartilhado, com outros valores.
    pub fn with_shared_domain(
        domain: Arc<SharedList<Value>>,
        values: Vec<Value>,
        is_norm: bool,
    ) -> FcnRcd {
        FcnRcd {
            domain: Some(domain),
            intv: None,
            values: Spin::new(values),
            norm: AtomicBool::new(is_norm),
        }
    }

    /// `new FcnRcdValue(intv, values)`: um domínio que é um intervalo (sempre normalizado).
    pub fn from_interval(intv: Interval, values: Vec<Value>) -> FcnRcd {
        FcnRcd {
            domain: None,
            intv: Some(intv),
            values: Spin::new(values),
            norm: AtomicBool::new(true),
        }
    }

    /// `new FcnRcdValue(fcn, values)`: a mesma forma de domínio e a mesma marca, outros valores.
    pub fn with_values(&self, values: Vec<Value>) -> FcnRcd {
        FcnRcd {
            domain: self.domain.clone(),
            intv: self.intv,
            values: Spin::new(values),
            norm: AtomicBool::new(self.norm.load(Ordering::Relaxed)),
        }
    }

    pub fn is_normalized(&self) -> bool {
        self.norm.load(Ordering::Acquire)
    }

    #[inline]
    pub fn shared_domain_arc(&self) -> Option<&Arc<SharedList<Value>>> {
        self.domain.as_ref()
    }

    /// Os valores, com a leitura que o estado da função permite: sem trava quando ela está
    /// normalizada (design D3), com a trava quando ainda pode mudar.
    #[inline]
    fn read_values<R>(&self, read: impl FnOnce(&[Value]) -> R) -> R {
        if self.is_normalized() {
            // SAFETY: normalizada, `normalize` já publicou a marca com `Release` e ninguém mais
            // escreve nos valores; ver `Spin::peek_unlocked`.
            let values = unsafe { self.values.peek_unlocked() };
            read(values)
        } else {
            read(&lock(&self.values))
        }
    }

    pub fn raw_len(&self) -> usize {
        self.read_values(|values| values.len())
    }

    pub fn value_at(&self, index: usize) -> Value {
        self.read_values(|values| values[index].clone())
    }

    pub fn read_values_vec(&self) -> Vec<Value> {
        self.read_values(<[Value]>::to_vec)
    }

    #[inline]
    pub fn with_raw_parts<R>(&self, read: impl FnOnce(Option<&[Value]>, &[Value]) -> R) -> R {
        match &self.domain {
            Some(domain) => domain.with(|dom| self.read_values(|values| read(Some(dom), values))),
            None => self.read_values(|values| read(None, values)),
        }
    }

    /// O valor da posição `index`, lido no lugar: quem só lê não paga a cópia.
    pub fn with_value<R>(
        &self,
        index: usize,
        read: impl FnOnce(&Value) -> VResult<R>,
    ) -> VResult<R> {
        self.read_values(|values| read(&values[index]))
    }

    #[inline]
    pub fn normalized_parts(&self) -> VResult<(Option<&[Value]>, &[Value])> {
        if !self.is_normalized() {
            self.normalize()?;
        }
        let domain = self
            .domain
            .as_ref()
            .map(|d| d.frozen().expect("função normalizada sela o domínio"));
        let values = unsafe { self.values.peek_unlocked() };
        Ok((domain, values))
    }

    /// O domínio é uma lista (`domain != null`), e não um intervalo.
    pub fn has_domain_list(&self) -> bool {
        self.domain.is_some()
    }

    /// O elemento `index` do domínio em forma de lista (`domain[i]`): com o domínio em intervalo
    /// o array é nulo no original, e usá-lo é `NullPointerException`.
    pub fn domain_at(&self, index: usize) -> Value {
        match &self.domain {
            Some(domain) => domain.item(index),
            None => crate::value::npe(),
        }
    }

    /// O elemento `index` do domínio, lido no lugar; sem domínio em lista é `npe`.
    pub fn with_domain<R>(
        &self,
        index: usize,
        read: impl FnOnce(&Value) -> VResult<R>,
    ) -> VResult<R> {
        match &self.domain {
            Some(domain) => domain.with_at(index, read),
            None => crate::value::npe(),
        }
    }

    /// Roda `test` sobre `domain[index]`. Um domínio selado se empresta: sem cópia e sem trava.
    /// Um domínio aberto se copia antes, e a trava fica livre enquanto `test` roda.
    pub fn with_domain_unlocked<R>(
        &self,
        index: usize,
        test: impl FnOnce(&Value) -> VResult<R>,
    ) -> VResult<R> {
        match &self.domain {
            Some(domain) => match domain.frozen() {
                Some(items) => test(&items[index]),
                None => test(&domain.item(index)),
            },
            None => crate::value::npe(),
        }
    }

    pub fn domain_len(&self) -> usize {
        self.domain.as_ref().map_or(0, |domain| domain.len())
    }

    /// O valor associado a `arg` num domínio em lista: quando o domínio já está selado, percorre a
    /// fatia direto sem reconsultar `OnceLock` a cada posição.
    #[inline]
    pub fn select_domain(&self, arg: &Value) -> VResult<Option<Value>> {
        Ok(self.find_domain_index(arg)?.map(|i| self.value_at(i)))
    }

    /// A posição de `arg` no domínio em lista para `select` (`domain[i].equals(arg)`).
    #[inline]
    pub fn find_interval_index(&self, arg: &Value) -> Option<usize> {
        let intv = self.intv?;
        let Value::Int(idx) = arg else {
            return None;
        };
        if *idx >= intv.low && *idx <= intv.high {
            Some((*idx - intv.low) as usize)
        } else {
            None
        }
    }

    #[inline]
    fn search_frozen_items(items: &[Value], arg: &Value) -> VResult<Option<usize>> {
        match arg {
            Value::Int(target) => {
                if items.len() >= 2 {
                    if let (Some(Value::Int(lo)), Some(Value::Int(hi))) =
                        (items.first(), items.last())
                    {
                        if i64::from(*hi) - i64::from(*lo) == items.len() as i64 - 1
                            && *target >= *lo
                            && *target <= *hi
                        {
                            let idx = (i64::from(*target) - i64::from(*lo)) as usize;
                            if matches!(items[idx], Value::Int(v) if v == *target)
                                && items[..idx].iter().all(|e| matches!(e, Value::Int(_)))
                            {
                                return Ok(Some(idx));
                            }
                        }
                    }
                }
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Int(val) => {
                            if val == target {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if element.equals(arg)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                Ok(None)
            }
            Value::Model(target) if target.ty == 0 => {
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Model(m) if m.ty == 0 => {
                            if m.index == target.index {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if element.equals(arg)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                Ok(None)
            }
            Value::Str(target) => {
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Str(tok) => {
                            if tok == target {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if element.equals(arg)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                Ok(None)
            }
            _ => {
                for (i, element) in items.iter().enumerate() {
                    if element.equals(arg)? {
                        return Ok(Some(i));
                    }
                }
                Ok(None)
            }
        }
    }

    #[inline]
    pub fn find_domain_index(&self, arg: &Value) -> VResult<Option<usize>> {
        let Some(domain) = &self.domain else {
            return Ok(None);
        };
        if let Some(items) = domain.frozen() {
            return Self::search_frozen_items(items, arg);
        }
        let len = domain.len();
        for i in 0..len {
            if domain.item(i).equals(arg)? {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    #[inline]
    pub fn find_domain_index_for_except(&self, arg: &Value) -> VResult<Option<usize>> {
        let Some(domain) = &self.domain else {
            return Ok(None);
        };
        if let Some(items) = domain.frozen() {
            if let Value::Int(target) = arg {
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Int(val) => {
                            if val == target {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if arg.equals(element)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                return Ok(None);
            }
            for (i, element) in items.iter().enumerate() {
                if arg.equals(element)? {
                    return Ok(Some(i));
                }
            }
            return Ok(None);
        }
        let len = domain.len();
        for i in 0..len {
            if arg.equals(&domain.item(i))? {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    #[inline]
    pub fn select_ref(&self, arg: &Value) -> VResult<Option<Option<&Value>>> {
        if !self.is_normalized() {
            return Ok(None);
        }
        let values = unsafe { self.values.peek_unlocked() };
        if let Some(intv) = self.intv {
            let Value::Int(idx) = arg else {
                return fail(format!(
                    "Attempted to apply function with integer domain to the non-integer argument {}",
                    arg.ppr()?
                ));
            };
            if *idx >= intv.low && *idx <= intv.high {
                return Ok(Some(Some(&values[(*idx - intv.low) as usize])));
            }
            return Ok(Some(None));
        }
        let Some(domain) = &self.domain else {
            return Ok(Some(None));
        };
        let Some(items) = domain.frozen() else {
            return Ok(None);
        };
        Ok(Some(
            Self::search_frozen_items(items, arg)?.map(|i| &values[i]),
        ))
    }

    /// Copia o vetor de valores substituindo a posição `index` por `updated` sem clonar o valor
    /// antigo daquela posição.
    pub fn replace_value(&self, index: usize, updated: Value) -> Vec<Value> {
        self.read_values(|values| {
            let mut out = Vec::with_capacity(values.len());
            out.extend_from_slice(&values[..index]);
            out.push(updated);
            out.extend_from_slice(&values[index + 1..]);
            out
        })
    }

    /// Uma cópia dos elementos do domínio em lista.
    pub fn domain_vec(&self) -> Vec<Value> {
        self.domain_list().to_vec()
    }

    /// O domínio isolado para a thread corrente (`unshared_copy`).
    #[inline]
    pub fn unshared_domain(&self) -> Arc<SharedList<Value>> {
        if self.is_normalized() {
            let domain = self.domain_list();
            if let Some(local) = LOCAL_DOMAINS.with(|cell| {
                cell.borrow_mut().get_or_insert(domain, |items| {
                    items.iter().map(Value::unshared_copy).collect()
                })
            }) {
                return local;
            }
        }
        let elems = self
            .domain_vec()
            .into_iter()
            .map(|v| v.unshared_copy())
            .collect();
        Arc::new(if self.is_normalized() {
            SharedList::sealed(elems)
        } else {
            SharedList::open(elems)
        })
    }

    /// O domínio para um `takeExcept`: compartilhado se a função está normalizada, dividindo a
    /// contagem de referência quando um mesmo domínio passa de 256 referências ativas, senão uma
    /// cópia aberta.
    #[inline]
    pub fn domain_for_copy(&self) -> Arc<SharedList<Value>> {
        if self.is_normalized() {
            let domain = self.domain_list();
            if Arc::strong_count(domain) <= 256 {
                return Arc::clone(domain);
            }
            return self.unshared_domain();
        }
        Arc::new(SharedList::open(self.domain_vec()))
    }

    /// O mesmo domínio, compartilhado (`permute`).
    pub fn share_domain(&self) -> Arc<SharedList<Value>> {
        Arc::clone(self.domain_list())
    }

    fn domain_list(&self) -> &Arc<SharedList<Value>> {
        self.domain
            .as_ref()
            .expect("função sem intervalo tem domínio")
    }

    /// A trava da lista aberta do domínio; os testes a seguram para provar que uma leitura selada não a toma.
    #[cfg(test)]
    pub(crate) fn hold_domain_for_test(&self) -> impl Sized + '_ {
        self.domain_list().hold_live()
    }

    /// A trava dos valores; os testes a seguram para provar que a leitura de um objeto normalizado não a toma (CD-TLARS-108).
    #[cfg(test)]
    pub(crate) fn hold_values_for_test(&self) -> impl Sized + '_ {
        lock(&self.values)
    }

    /// `normalize()`: ordena o domínio (e os valores junto); erro se um elemento repete.
    /// Um domínio aberto é compartilhado por quem o copiou (`deepCopy`): quem o ordena segura a
    /// trava dele do começo ao fim, e outra thread que normaliza uma cópia espera e depois vê o
    /// domínio já ordenado, como se as duas normalizações rodassem uma depois da outra
    /// (CD-TLARS-108, ST-0077). A marca de normalizado sai com `Release`.
    pub fn normalize(&self) -> VResult<()> {
        if self.norm.load(Ordering::Acquire) {
            return Ok(());
        }
        let domain = self.domain_list();
        // um domínio selado já está ordenado e sem repetição: os laços não mudariam nada
        if !domain.is_sealed() {
            if let Some(sorted) = domain.edit(|items| self.sort_in_place(items)) {
                sorted?;
            }
            domain.seal();
        }
        self.norm.store(true, Ordering::Release);
        Ok(())
    }

    /// Os dois laços do original, sobre o domínio que esta thread tem na mão.
    fn sort_in_place(&self, items: &mut [Value]) -> VResult<()> {
        let dlen = items.len();
        for i in 1..dlen {
            let cmp = items[0].compare_to(&items[i])?;
            if cmp == 0 {
                return fail(format!(
                    "The value\n{}\noccurs multiple times in the function domain.",
                    items[i].to_text()
                ));
            } else if cmp > 0 {
                items.swap(0, i);
                lock(&self.values).swap(0, i);
            }
        }
        for i in 2..dlen {
            let d = items[i].clone();
            let v = lock(&self.values)[i].clone();
            let mut j = i;
            let mut cmp;
            loop {
                cmp = d.compare_to(&items[j - 1])?;
                if cmp >= 0 {
                    break;
                }
                items[j] = items[j - 1].clone();
                let moved = lock(&self.values)[j - 1].clone();
                lock(&self.values)[j] = moved;
                j -= 1;
            }
            if cmp == 0 {
                return fail(format!(
                    "The value\n{}\noccurs multiple times in the function domain.",
                    items[i].to_text()
                ));
            }
            items[j] = d;
            lock(&self.values)[j] = v;
        }
        Ok(())
    }
}
