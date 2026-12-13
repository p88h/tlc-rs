//! O registro `[a |-> 1, b |-> 2]`: nomes de campo internados e valores, normalizados pela ordem de internação dos nomes.
//!
//! Derivado de `tlc2/value/impl/RecordValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tla_intern::Tok;

use crate::error::{fail, VResult};
use crate::shared::{LocalSealedCache, SharedList};
use crate::spin::{lock, Spin};
use crate::value::Value;

/// `RecordValue`. Os nomes e os valores são arrays que o original ordena e altera no lugar
/// (`normalize`, `assign`), e `takeExcept` e `permute` repartem o array de nomes entre registros
/// quando ele já está normalizado: por isso os nomes são compartilhados (veja `crate::shared`).
#[derive(Debug)]
pub struct Record {
    names: Arc<SharedList<Tok>>,
    pub values: Spin<Vec<Value>>,
    norm: AtomicBool,
}

thread_local! {
    static LOCAL_NAMES: std::cell::RefCell<LocalSealedCache<Tok>> =
        const { std::cell::RefCell::new(LocalSealedCache::new()) };
}

impl Record {
    /// `new RecordValue(names, values, isNorm)`.
    pub fn new(names: Vec<Tok>, values: Vec<Value>, is_norm: bool) -> Record {
        let names = if is_norm {
            SharedList::sealed(names)
        } else {
            SharedList::open(names)
        };
        Record::with_shared_names(Arc::new(names), values, is_norm)
    }

    /// O mesmo array de nomes, compartilhado, com outros valores (`new RecordValue(newNames, ...)`
    /// quando o registro já está normalizado).
    pub fn with_shared_names(
        names: Arc<SharedList<Tok>>,
        values: Vec<Value>,
        is_norm: bool,
    ) -> Record {
        Record {
            names,
            values: Spin::new(values),
            norm: AtomicBool::new(is_norm),
        }
    }

    pub fn is_normalized(&self) -> bool {
        self.norm.load(Ordering::Acquire)
    }

    #[inline]
    pub fn shared_names_arc(&self) -> &Arc<SharedList<Tok>> {
        &self.names
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn name_at(&self, index: usize) -> Tok {
        self.names.item(index)
    }

    /// Uma cópia dos nomes.
    pub fn names_vec(&self) -> Vec<Tok> {
        self.names.to_vec()
    }

    /// Os nomes isolados para a thread corrente (`unshared_copy`).
    #[inline]
    pub fn unshared_names(&self) -> Arc<SharedList<Tok>> {
        if self.is_normalized() {
            if let Some(local) = LOCAL_NAMES.with(|cell| {
                cell.borrow_mut()
                    .get_or_insert(&self.names, <[Tok]>::to_vec)
            }) {
                return local;
            }
        }
        Arc::new(if self.is_normalized() {
            SharedList::sealed(self.names_vec())
        } else {
            SharedList::open(self.names_vec())
        })
    }

    /// Os nomes para um `takeExcept`: compartilhados se o registro está normalizado, dividindo a
    /// contagem de referência quando passa de 256 referências ativas, senão uma cópia aberta.
    #[inline]
    pub fn names_for_copy(&self) -> Arc<SharedList<Tok>> {
        if self.is_normalized() {
            if Arc::strong_count(&self.names) <= 256 {
                return Arc::clone(&self.names);
            }
            return self.unshared_names();
        }
        Arc::new(SharedList::open(self.names_vec()))
    }

    /// O mesmo array de nomes, compartilhado (`permute`).
    pub fn share_names(&self) -> Arc<SharedList<Tok>> {
        Arc::clone(&self.names)
    }

    /// A trava da lista aberta dos nomes; os testes a seguram para provar que uma leitura selada não a toma.
    #[cfg(test)]
    pub(crate) fn hold_names_for_test(&self) -> impl Sized + '_ {
        self.names.hold_live()
    }

    /// A trava dos valores; os testes a seguram para provar que a leitura de um objeto normalizado não a toma (CD-TLARS-108).
    #[cfg(test)]
    pub(crate) fn hold_values_for_test(&self) -> impl Sized + '_ {
        lock(&self.values)
    }

    /// Os valores, com a leitura que o estado do registro permite: sem trava quando ele está
    /// normalizado (design D3), com a trava quando ainda pode mudar.
    #[inline]
    fn read_values<R>(&self, read: impl FnOnce(&[Value]) -> R) -> R {
        if self.is_normalized() {
            // SAFETY: normalizado quer dizer que `normalize` já publicou a marca com `Release` e
            // que ninguém mais escreve nos valores; ver `Spin::peek_unlocked`.
            let values = unsafe { self.values.peek_unlocked() };
            read(values)
        } else {
            read(&lock(&self.values))
        }
    }

    pub fn value_at(&self, index: usize) -> Value {
        self.read_values(|values| values[index].clone())
    }

    #[inline]
    pub fn with_raw_parts<R>(&self, read: impl FnOnce(&[Tok], &[Value]) -> R) -> R {
        self.names
            .with(|names| self.read_values(|values| read(names, values)))
    }

    pub fn select(&self, name: Tok) -> Option<Value> {
        if let Some(val) = self.select_ref(name) {
            return Some(val.clone());
        }
        let index = self.find_field_index(name)?;
        Some(self.value_at(index))
    }

    #[inline]
    pub fn find_field_index(&self, name: Tok) -> Option<usize> {
        if let Some(names) = self.names.frozen() {
            if names.len() > 8 && self.is_normalized() {
                let target = name.get();
                return names.binary_search_by_key(&target, |n| n.get()).ok();
            }
            return names.iter().position(|&n| n == name);
        }
        self.names
            .with(|names| names.iter().position(|&n| n == name))
    }

    #[inline]
    pub fn select_ref(&self, name: Tok) -> Option<&Value> {
        if !self.is_normalized() {
            return None;
        }
        let names = self.names.frozen()?;
        let index = if names.len() > 8 {
            let target = name.get();
            names.binary_search_by_key(&target, |n| n.get()).ok()?
        } else {
            names.iter().position(|&n| n == name)?
        };
        let values = unsafe { self.values.peek_unlocked() };
        Some(&values[index])
    }

    pub fn replace_value(&self, index: usize, updated: Value) -> Vec<Value> {
        self.read_values(|values| {
            let mut out = Vec::with_capacity(values.len());
            out.extend_from_slice(&values[..index]);
            out.push(updated);
            out.extend_from_slice(&values[index + 1..]);
            out
        })
    }

    /// O valor da posição `index`, lido no lugar: quem só lê (a impressão digital, a comparação)
    /// não paga a cópia.
    pub fn with_value<R>(
        &self,
        index: usize,
        read: impl FnOnce(&Value) -> VResult<R>,
    ) -> VResult<R> {
        self.read_values(|values| read(&values[index]))
    }

    #[inline]
    pub fn normalized_parts(&self) -> VResult<(&[Tok], &[Value])> {
        if !self.norm.load(Ordering::Acquire) {
            self.normalize_slow()?;
        }
        let names = self
            .names
            .frozen()
            .expect("registro normalizado sela os nomes");
        let values = unsafe { self.values.peek_unlocked() };
        Ok((names, values))
    }

    fn text_of(name: Tok) -> String {
        tla_intern::text_of(name)
            .map(|text| text.to_string())
            .unwrap_or_default()
    }

    #[inline]
    pub fn normalize(&self) -> VResult<()> {
        if self.norm.load(Ordering::Acquire) {
            return Ok(());
        }
        self.normalize_slow()
    }

    #[cold]
    #[inline(never)]
    fn normalize_slow(&self) -> VResult<()> {
        if !self.names.is_sealed() {
            if let Some(sorted) = self.names.edit(|names| self.sort_in_place(names)) {
                sorted?;
            }
            self.names.seal();
        }
        self.norm.store(true, Ordering::Release);
        Ok(())
    }

    /// Os dois laços do original, sobre os nomes que esta thread tem na mão.
    fn sort_in_place(&self, names: &mut [Tok]) -> VResult<()> {
        let len = names.len();
        for i in 1..len {
            let cmp = names[0].compare(names[i]);
            if cmp == 0 {
                return fail(format!(
                    "Field name {} occurs multiple times in record.",
                    Record::text_of(names[i])
                ));
            } else if cmp > 0 {
                names.swap(0, i);
                lock(&self.values).swap(0, i);
            }
        }
        for i in 2..len {
            let mut j = i;
            let st = names[i];
            let val = lock(&self.values)[i].clone();
            let mut cmp;
            loop {
                cmp = st.compare(names[j - 1]);
                if cmp >= 0 {
                    break;
                }
                names[j] = names[j - 1];
                let moved_value = lock(&self.values)[j - 1].clone();
                lock(&self.values)[j] = moved_value;
                j -= 1;
            }
            if cmp == 0 {
                return fail(format!(
                    "Field name {} occurs multiple times in record.",
                    Record::text_of(names[i])
                ));
            }
            names[j] = st;
            lock(&self.values)[j] = val;
        }
        Ok(())
    }
}
