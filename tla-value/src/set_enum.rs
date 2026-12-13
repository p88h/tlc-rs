//! O conjunto enumerado `{a, b, ...}`: os elementos, a marca de normalizado e as operações de busca e ordenação do vetor de valores.
//!
//! Derivado de `tlc2/value/impl/SetEnumValue.java e ValueVec.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::error::{VResult, ValueError};
use crate::spin::{lock, Spin};
use crate::value::Value;

/// `TLCGlobals.setBound`: o máximo de elementos de um conjunto construído (1.000.000, ou o que
/// `-maxSetSize` pediu).
static SET_BOUND: AtomicUsize = AtomicUsize::new(1_000_000);

/// O máximo de elementos de um conjunto construído.
pub fn set_bound() -> usize {
    SET_BOUND.load(Ordering::Relaxed)
}

/// `TLCGlobals.setBound = bound` (a opção `-maxSetSize`).
pub fn set_set_bound(bound: usize) {
    SET_BOUND.store(bound, Ordering::Relaxed);
}

/// `SetEnumValue`. O vetor de elementos e a marca "normalizado" mudam no lugar (`normalize()`
/// ordena e tira as repetições do próprio objeto), e o mesmo conjunto pode ser visto por vários
/// valores: por isso é compartilhado, com mutabilidade interior (veja `crate::lock`).
#[derive(Debug)]
pub struct SetEnum {
    pub elems: Spin<Vec<Value>>,
    norm: AtomicBool,
}

impl SetEnum {
    /// `new SetEnumValue(elems, isNorm)`.
    pub fn new(elems: Vec<Value>, is_norm: bool) -> SetEnum {
        SetEnum {
            elems: Spin::new(elems),
            norm: AtomicBool::new(is_norm),
        }
    }

    pub fn is_normalized(&self) -> bool {
        self.norm.load(Ordering::Acquire)
    }

    /// A trava dos elementos; os testes a seguram para provar que a leitura de um conjunto normalizado não a toma (CD-TLARS-108).
    #[cfg(test)]
    pub(crate) fn hold_elems_for_test(&self) -> impl Sized + '_ {
        lock(&self.elems)
    }

    /// Os elementos, com a leitura que o estado do conjunto permite: sem trava quando ele está
    /// normalizado (design D3), com a trava quando ainda pode mudar.
    #[inline]
    fn read_elems<R>(&self, read: impl FnOnce(&[Value]) -> R) -> R {
        if self.is_normalized() {
            // SAFETY: normalizado, `normalize` já publicou a marca com `Release` e ninguém mais
            // escreve nos elementos; ver `Spin::peek_unlocked`.
            read(unsafe { self.elems.peek_unlocked() })
        } else {
            read(&lock(&self.elems))
        }
    }

    /// `elems.size()`, sem normalizar.
    pub fn raw_len(&self) -> usize {
        self.read_elems(|elems| elems.len())
    }

    #[inline]
    pub fn with_raw_elems<R>(&self, read: impl FnOnce(&[Value]) -> R) -> R {
        self.read_elems(read)
    }

    /// O elemento da posição `index`, sem normalizar.
    pub fn raw_at(&self, index: usize) -> Value {
        self.read_elems(|elems| elems[index].clone())
    }

    /// O elemento da posição `index`, lido no lugar.
    pub fn with_elem<R>(
        &self,
        index: usize,
        read: impl FnOnce(&Value) -> VResult<R>,
    ) -> VResult<R> {
        if self.is_normalized() {
            // SAFETY: normalizado, o vetor não muda mais (`normalize` devolve cedo quando a marca
            // está ligada).
            read(unsafe { &self.elems.peek_unlocked()[index] })
        } else {
            let elem = lock(&self.elems)[index].clone();
            read(&elem)
        }
    }

    #[inline]
    pub fn normalize(&self) -> VResult<()> {
        if !self.norm.load(Ordering::Acquire) {
            self.normalize_slow()?;
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn normalize_slow(&self) -> VResult<()> {
        sort(&self.elems, true)?;
        self.norm.store(true, Ordering::Release);
        Ok(())
    }

    pub fn size(&self) -> VResult<usize> {
        self.normalize()?;
        Ok(self.raw_len())
    }

    #[inline]
    pub fn normalized_elems(&self) -> VResult<&[Value]> {
        if !self.norm.load(Ordering::Acquire) {
            self.normalize_slow()?;
        }
        Ok(unsafe { self.elems.peek_unlocked() })
    }

    pub fn member(&self, elem: &Value) -> VResult<bool> {
        if self.is_normalized() {
            return search_final(unsafe { self.elems.peek_unlocked() }, elem, true);
        }
        search(&self.elems, elem, false)
    }

    pub fn member_tuple(&self, elems: &[&Value]) -> VResult<Option<bool>> {
        if crate::source::is_recording() || !self.is_normalized() {
            return Ok(None);
        }
        let slice = unsafe { self.elems.peek_unlocked() };
        let (mut low, mut high) = (0usize, slice.len());
        while low < high {
            let mid = (low + high) >> 1;
            let Value::Tuple(cand) = &slice[mid] else {
                return Ok(None);
            };
            let mut cmp = elems.len() as i32 - cand.elems.len() as i32;
            if cmp == 0 {
                for (a, b) in elems.iter().zip(&cand.elems) {
                    cmp = a.compare_to_fast(b)?;
                    if cmp != 0 {
                        break;
                    }
                }
            }
            if cmp == 0 {
                return Ok(Some(true));
            }
            if cmp < 0 {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        Ok(Some(false))
    }
}

/// `ValueVec.addElement`: erro ao passar de `SET_BOUND` elementos.
pub fn check_room(len: usize) -> VResult<()> {
    check_room_in(len, 0)
}

/// `ValueVec.addElement` num vetor criado com a capacidade inicial `capacity` (`new ValueVec(n)`):
/// o vetor cresce até `SET_BOUND` e só dá erro quando está cheio com essa capacidade; um vetor
/// criado já maior que o limite só dá erro quando enche.
pub fn check_room_in(len: usize, capacity: usize) -> VResult<()> {
    let bound = set_bound();
    if len >= bound.max(capacity) {
        return Err(ValueError::wrong_invocation(format!(
            "Attempted to construct a set with too many elements (>{bound})."
        )));
    }
    Ok(())
}

/// `ValueVec.search(elem, sorted)`: busca binária num vetor ordenado, linear senão. A trava é
/// tomada a cada leitura e solta antes de comparar, porque comparar um elemento com `elem` pode
/// normalizar este mesmo vetor.
pub fn search(vec: &Spin<Vec<Value>>, elem: &Value, sorted: bool) -> VResult<bool> {
    let count = lock(vec).len();
    if sorted {
        let (mut low, mut high) = (0usize, count);
        while low < high {
            let mid = (low + high) >> 1;
            let candidate = lock(vec)[mid].clone();
            let cmp = elem.compare_to(&candidate)?;
            if cmp == 0 {
                return Ok(true);
            }
            if cmp < 0 {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
    } else {
        // o limite do laço é o tamanho do vetor lido a cada volta: comparar um elemento com `elem`
        // pode normalizar este mesmo vetor (se `elem` é o próprio conjunto) e encolhê-lo
        let mut i = 0;
        while i < lock(vec).len() {
            let candidate = lock(vec)[i].clone();
            if candidate.equals(elem)? {
                return Ok(true);
            }
            i += 1;
        }
    }
    Ok(false)
}

/// A mesma busca sobre um vetor que já não muda (conjunto normalizado): sem trava nenhuma.
pub(crate) fn search_final(elems: &[Value], elem: &Value, sorted: bool) -> VResult<bool> {
    if sorted {
        let (mut low, mut high) = (0usize, elems.len());
        while low < high {
            let mid = (low + high) >> 1;
            let cmp = elem.compare_to_fast(&elems[mid])?;
            if cmp == 0 {
                return Ok(true);
            }
            if cmp < 0 {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        Ok(false)
    } else {
        for candidate in elems {
            if candidate.equals_fast(elem)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// `ValueVec.sort(noDup)`: ordenação por inserção com busca binária, no lugar. Num erro de
/// comparação o vetor fica como o original o deixaria (reordenado até onde foi). A trava fica na
/// mão do começo ao fim: outra thread que ordena o mesmo conjunto espera e depois vê o vetor já
/// ordenado (CD-TLARS-108, ST-0077). Os elementos que se comparam são partes do vetor, e comparar
/// duas partes nunca pede a trava do próprio vetor (um valor não contém a si mesmo).
pub fn sort(vec: &Spin<Vec<Value>>, no_dup: bool) -> VResult<()> {
    let mut data = lock(vec);
    let count = data.len();
    let mut new_count = usize::from(count != 0);
    for i in 1..count {
        let (mut cmp, mut idx, mut low, mut high) = (0, 0usize, 0usize, new_count);
        while low < high {
            idx = (low + high) >> 1;
            cmp = data[i].compare_to(&data[idx])?;
            if cmp == 0 {
                break;
            }
            if cmp < 0 {
                high = idx;
            } else {
                low = idx + 1;
            }
        }
        if cmp != 0 || !no_dup {
            idx = if cmp < 0 { idx } else { idx + 1 };
            if new_count == i {
                data[idx..=i].rotate_right(1);
            } else {
                let elem = data[i].clone();
                data[idx..=new_count].rotate_right(1);
                data[idx] = elem;
            }
            new_count += 1;
        }
    }
    data.truncate(new_count);
    Ok(())
}
