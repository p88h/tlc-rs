//! A origem de um valor: a expressão que o criou, que o jar guarda em cada valor (`setSource`) só quando a reexecução do estado que falhou usa o avaliador que registra a pilha. Qualquer operação sobre um valor marcado embrulha a exceção que sai dela (`FingerprintException.getNewHead`); a cadeia de valores marcados por onde a exceção passou é a pilha de impressão digital.
//!
//! Derivado de `tlc2/value/impl/Value.java (setSource, getSource, hasSource)`, de `tlc2/tool/FingerprintException.java` e do `catch (RuntimeException | OutOfMemoryError e)` de cada operação em `tlc2/value/impl/*Value.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.
//!
//! O jar guarda a marca no objeto. Aqui os valores compartilhados são `Arc`, e a marca fica numa tabela da thread, indexada pelo endereço do objeto; a tabela guarda uma referência ao valor marcado, de modo que o endereço não é reaproveitado enquanto a marca vale. Valores sem objeto próprio (booleanos, inteiros, cadeias, intervalos) não têm marca: o jar os marca só onde uma conta devolve um intervalo (domínio de função, operações de conjunto reduzíveis), e essa diferença está declarada no card CD-TLARS-017.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::error::{catch_throwable, Thrown, VResult, ValueError};
use crate::value::Value;

/// Quantas threads estão registrando neste processo. A leitura é o único custo de cada operação de
/// valor fora da reexecução; a tabela de marcas e o estado de registrar são de cada thread, então
/// uma thread que não registra nunca acha uma marca.
static RECORDING: AtomicUsize = AtomicUsize::new(0);

struct Mark {
    /// O valor marcado, guardado para que o endereço da marca não volte a ser de outro objeto.
    _kept: Value,
    origin: u32,
}

/// O que cada thread guarda: se ela está registrando, se marca valores novos (o avaliador que não
/// registra não marca) e as marcas, por endereço do objeto.
#[derive(Default)]
struct Marks {
    on: bool,
    paused: bool,
    by_address: HashMap<usize, Mark>,
}

thread_local! {
    static MARKS: RefCell<Marks> = RefCell::new(Marks::default());
}

/// Começa a registrar a origem dos valores nesta thread, com a tabela vazia.
pub fn begin() {
    MARKS.with(|marks| {
        let mut marks = marks.borrow_mut();
        if !marks.on {
            RECORDING.fetch_add(1, Ordering::Relaxed);
        }
        marks.on = true;
        marks.paused = false;
        marks.by_address.clear();
    });
}

/// Para de registrar e esquece as marcas.
pub fn end() {
    MARKS.with(|marks| {
        let mut marks = marks.borrow_mut();
        if marks.on {
            RECORDING.fetch_sub(1, Ordering::Relaxed);
        }
        marks.on = false;
        marks.paused = false;
        marks.by_address.clear();
    });
}

/// Enquanto vive, os valores novos não recebem origem, mas os que já têm continuam embrulhando a
/// exceção: é o que acontece quando o jar avalia algo com o avaliador comum (a `VIEW` de um estado)
/// no meio da reexecução, em que os valores do estado são os marcados.
pub struct Unmarked(bool);

impl Unmarked {
    pub fn begin() -> Unmarked {
        Unmarked(MARKS.with(|marks| std::mem::replace(&mut marks.borrow_mut().paused, true)))
    }
}

impl Drop for Unmarked {
    fn drop(&mut self) {
        MARKS.with(|marks| marks.borrow_mut().paused = self.0);
    }
}

#[inline]
fn recording() -> bool {
    RECORDING.load(Ordering::Relaxed) != 0
}

#[inline]
pub(crate) fn is_recording() -> bool {
    recording()
}

/// O endereço do objeto que o valor compartilha, ou nada nos valores sem objeto próprio.
fn identity(value: &Value) -> Option<usize> {
    Some(match value {
        Value::Set(object) => Arc::as_ptr(object) as usize,
        Value::Tuple(object) => Arc::as_ptr(object) as usize,
        Value::Record(object) => Arc::as_ptr(object) as usize,
        Value::Fcn(object) => Arc::as_ptr(object) as usize,
        Value::Cup(object) => Arc::as_ptr(object) as usize,
        Value::Cap(object) => Arc::as_ptr(object) as usize,
        Value::Diff(object) => Arc::as_ptr(object) as usize,
        Value::Union(object) => Arc::as_ptr(object) as usize,
        Value::Subset(object) => Arc::as_ptr(object) as usize,
        Value::SetOfFcns(object) => Arc::as_ptr(object) as usize,
        Value::SetOfRcds(object) => Arc::as_ptr(object) as usize,
        Value::SetOfTuples(object) => Arc::as_ptr(object) as usize,
        Value::Ext(object) => Arc::as_ptr(object) as *const () as usize,
        Value::Bool(_)
        | Value::Int(_)
        | Value::Str(_)
        | Value::Model(_)
        | Value::Undef
        | Value::Interval(_)
        | Value::Null => return None,
    })
}

/// `setSource(expr, value)` com a origem `origin` (o número do nó da expressão): marca o objeto do
/// valor, trocando a marca que ele já tivesse, e não faz nada se a reexecução não está
/// registrando. Devolve o próprio valor.
#[inline]
pub fn mark(value: Value, origin: u32) -> Value {
    if recording() {
        mark_recorded(&value, origin);
    }
    value
}

fn mark_recorded(value: &Value, origin: u32) {
    if let Some(address) = identity(value) {
        MARKS.with(|marks| {
            let mut marks = marks.borrow_mut();
            if marks.on && !marks.paused {
                marks.by_address.insert(
                    address,
                    Mark {
                        _kept: value.clone(),
                        origin,
                    },
                );
            }
        });
    }
}

/// O valor passa a não ter origem. O avaliador que registra a pilha devolve, no lugar de alguns
/// valores definidos pelo avaliador, uma cópia nova sem origem (`new SetPredValue(value, this)`);
/// como o valor aqui é o mesmo objeto compartilhado, o equivalente é esquecer a marca dele.
pub fn unmark(value: &Value) {
    if !recording() {
        return;
    }
    if let Some(address) = identity(value) {
        MARKS.with(|marks| {
            marks.borrow_mut().by_address.remove(&address);
        });
    }
}

/// `getSource()` do valor, se ele tem (`hasSource()`).
pub fn origin_of(value: &Value) -> Option<u32> {
    if !recording() {
        return None;
    }
    let address = identity(value)?;
    MARKS.with(|marks| {
        marks
            .borrow()
            .by_address
            .get(&address)
            .map(|mark| mark.origin)
    })
}

/// O `try { ... } catch (RuntimeException | OutOfMemoryError e) { if (hasSource()) throw
/// FingerprintException.getNewHead(this, e); else throw e; }` de cada operação de um valor. Fora
/// da reexecução, ou num valor sem marca, é só a chamada de `operation`.
#[inline]
pub(crate) fn guard<T>(value: &Value, operation: impl FnOnce() -> VResult<T>) -> VResult<T> {
    if !recording() {
        return operation();
    }
    guard_recorded(value, operation)
}

#[inline(never)]
fn guard_recorded<T>(value: &Value, operation: impl FnOnce() -> VResult<T>) -> VResult<T> {
    let Some(origin) = origin_of(value) else {
        return operation();
    };
    match catch_throwable(operation) {
        Ok(result) => Ok(result),
        Err(Thrown::Error(error)) => Err(error.wrapped_by(origin)),
        Err(Thrown::Panic(payload)) => Err(ValueError::wrapping_panic(&*payload, origin)),
    }
}

#[cfg(test)]
mod tests;
