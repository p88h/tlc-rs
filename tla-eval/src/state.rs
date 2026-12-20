//! O estado: os valores das variáveis, por posição (`TLCStateMut`), ou uma lista persistente de ligações (`TLCStateFun`, que o `ENABLED` usa).
//!
//! Derivado de `tlc2/tool/TLCState.java, TLCStateMut.java e TLCStateFun.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use tla_intern::Tok;
use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::{Fp64, MVPerm, Value};

use crate::obj::Obj;
use crate::vars;

/// `TLCStateMut`: um valor por variável (`None` é o `null` de uma variável sem valor).
///
/// O original guarda um `Value[]` — um vetor de referências — e copia um estado com `arraycopy`,
/// sem trava e sem contagem de referência. Aqui o vetor é uma fotografia imutável atrás de um
/// `Arc`: `copy()` é um `Arc::clone` e uma leitura é um empréstimo (card CD-TLARS-099).
///
/// Escrever pede o estado por `&mut`: quem expande tem o estado só para si, como a thread do
/// original, e a escrita copia a fotografia com `Arc::make_mut` quando ela está partilhada — o
/// mesmo custo do `arraycopy` de quem copia, e só quando alguém já guardou a fotografia.
#[derive(Debug, Clone)]
pub struct StateMut {
    values: Arc<[Option<Value>]>,
    assigned_mask: u64,
    full_mask: u64,
}

#[inline]
fn full_mask_for(len: usize) -> u64 {
    if len >= 64 {
        u64::MAX
    } else if len == 0 {
        0
    } else {
        (1u64 << len) - 1
    }
}

#[inline]
fn mask_of_opt_slice(values: &[Option<Value>]) -> u64 {
    let mut mask = 0u64;
    for (i, slot) in values.iter().take(64).enumerate() {
        if slot.is_some() {
            mask |= 1u64 << i;
        }
    }
    mask
}

impl StateMut {
    pub fn empty() -> StateMut {
        let count = vars::var_count();
        StateMut {
            values: Arc::from(vec![None; count].into_boxed_slice()),
            assigned_mask: 0,
            full_mask: full_mask_for(count),
        }
    }

    pub fn from_values(values: Vec<Value>) -> StateMut {
        let full = full_mask_for(values.len());
        StateMut {
            values: Arc::from(
                values
                    .into_iter()
                    .map(Some)
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            ),
            assigned_mask: full,
            full_mask: full,
        }
    }

    #[inline]
    pub fn from_assigned(values: impl ExactSizeIterator<Item = Value>) -> StateMut {
        let full = full_mask_for(values.len());
        StateMut {
            values: values.map(Some).collect::<Arc<[Option<Value>]>>(),
            assigned_mask: full,
            full_mask: full,
        }
    }

    #[inline]
    pub fn from_opt_values(values: Vec<Option<Value>>) -> StateMut {
        let full = full_mask_for(values.len());
        let assigned = mask_of_opt_slice(&values);
        StateMut {
            values: Arc::from(values.into_boxed_slice()),
            assigned_mask: assigned,
            full_mask: full,
        }
    }

    /// `bind(name, value)`: uma variável fora da tabela é `ArrayIndexOutOfBoundsException`.
    pub fn bind(&mut self, name: Tok, value: Value) {
        let loc = var_slot(name);
        self.bind_at(loc, value);
    }

    /// `bind(name, value)` com um valor que pode ser nulo: nulo deixa a variável sem valor.
    pub fn bind_opt(&mut self, name: Tok, value: Option<Value>) {
        let loc = var_slot(name);
        self.bind_opt_at(loc, value);
    }

    /// `unbind(name)`.
    pub fn unbind(&mut self, name: Tok) {
        let loc = var_slot(name);
        self.unbind_at(loc);
    }

    /// `lookup(var)`: `None` para uma variável sem valor ou um nome que não é variável. O valor
    /// vem por empréstimo: quem precisa de o guardar clona (`lookup_owned`).
    pub fn lookup(&self, name: Tok) -> Option<&Value> {
        let loc = vars::var_loc(name)?;
        self.value_at(loc)
    }

    /// `lookup(var)` para quem guarda o valor (o avaliador devolve `Value` de `Obj::Value`).
    pub fn lookup_owned(&self, name: Tok) -> Option<Value> {
        self.lookup(name).cloned()
    }

    /// Os valores na ordem das variáveis, sem clonar o vetor: quem chama lê os `Option<Value>` no
    /// lugar (a impressão digital não precisa da cópia intermediária).
    pub fn with_values<R>(&self, read: impl FnOnce(&[Option<Value>]) -> R) -> R {
        read(&self.values)
    }

    /// `lookup(var)` por posição, quando a posição já é conhecida (card CD-TLARS-030).
    pub fn value_at(&self, loc: usize) -> Option<&Value> {
        self.values.get(loc)?.as_ref()
    }

    /// `lookup(var)` por posição para quem guarda o valor.
    pub fn value_at_owned(&self, loc: usize) -> Option<Value> {
        self.value_at(loc).cloned()
    }

    pub fn bind_at(&mut self, loc: usize, value: Value) {
        Arc::make_mut(&mut self.values)[loc] = Some(value);
        if loc < 64 {
            self.assigned_mask |= 1u64 << loc;
        }
    }

    pub fn bind_opt_at(&mut self, loc: usize, value: Option<Value>) {
        let has_val = value.is_some();
        Arc::make_mut(&mut self.values)[loc] = value;
        if loc < 64 {
            if has_val {
                self.assigned_mask |= 1u64 << loc;
            } else {
                self.assigned_mask &= !(1u64 << loc);
            }
        }
    }

    pub fn unbind_at(&mut self, loc: usize) {
        Arc::make_mut(&mut self.values)[loc] = None;
        if loc < 64 {
            self.assigned_mask &= !(1u64 << loc);
        }
    }

    #[inline]
    pub fn with_slots_mut<R>(&mut self, f: impl FnOnce(&mut [Option<Value>], &mut u64) -> R) -> R {
        let slots = Arc::make_mut(&mut self.values);
        f(slots, &mut self.assigned_mask)
    }

    /// `copy()`: os mesmos valores (o mesmo objeto de cada um), em outro estado. A fotografia é
    /// imutável, então a cópia é uma contagem de referência.
    pub fn copy(&self) -> StateMut {
        self.clone()
    }

    /// Uma cópia profunda do estado com objetos `Arc` independentes para isolar uma thread quando
    /// rouba trabalho de outra fila.
    pub fn unshared_copy(&self) -> StateMut {
        let values: Vec<Option<Value>> = self
            .values
            .iter()
            .map(|slot| slot.as_ref().map(Value::unshared_copy))
            .collect();
        StateMut {
            values: Arc::from(values.into_boxed_slice()),
            assigned_mask: self.assigned_mask,
            full_mask: self.full_mask,
        }
    }

    #[inline]
    pub fn shares_values(&self, other: &StateMut) -> bool {
        Arc::ptr_eq(&self.values, &other.values)
    }

    #[inline]
    pub fn has_assigned(&self) -> bool {
        self.assigned_mask != 0
            || (self.values.len() > 64 && self.values[64..].iter().any(Option::is_some))
    }

    #[inline]
    pub fn all_assigned(&self) -> bool {
        if self.assigned_mask != self.full_mask {
            return false;
        }
        self.values.len() <= 64 || self.values[64..].iter().all(Option::is_some)
    }

    /// Os valores, na ordem das variáveis.
    pub fn values(&self) -> Vec<Option<Value>> {
        self.values.to_vec()
    }

    /// `deepNormalize()`.
    pub fn deep_normalize(&self) -> VResult<()> {
        for value in self.values.iter().flatten() {
            value.deep_normalize()?;
        }
        Ok(())
    }

    /// `fingerPrint()` sem simetria nem visão: as variáveis na ordem, a partir da semente. Uma
    /// variável sem valor é `NullPointerException`.
    pub fn fingerprint_plain(&self, fp64: &Fp64) -> VResult<u64> {
        let mut fp = fp64.new_fp();
        for slot in self.values.iter() {
            fp = match slot {
                Some(value) => value.fingerprint(fp64, fp)?,
                None => Value::Null.fingerprint(fp64, fp)?,
            };
        }
        Ok(fp)
    }

    /// Os valores permutados, para escolher o representante da simetria.
    pub fn permuted_values(&self, perm: &MVPerm) -> VResult<Vec<Value>> {
        self.values
            .iter()
            .map(|value| value.clone().unwrap_or(Value::Null).permute(perm))
            .collect()
    }
}

fn var_slot(name: Tok) -> usize {
    match vars::var_loc(name) {
        Some(loc) => loc,
        None => panic!("ArrayIndexOutOfBoundsException: Index -1 out of bounds"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O endereço do vetor de valores: o mesmo em dois estados que partilham a fotografia.
    fn slots_ptr(state: &StateMut) -> *const Option<Value> {
        state.with_values(|slots| slots.as_ptr())
    }

    /// `TLCStateMut.copy()` é a cópia do `Value[]` do original, e um `Value[]` é um vetor de
    /// referências: copiar um estado não copia valor nenhum (card CD-TLARS-099).
    #[test]
    fn copy_partilha_a_fotografia_dos_valores() {
        let a = StateMut::from_values(vec![Value::Int(1), Value::Int(2), Value::Int(3)]);
        let b = a.copy();
        assert_eq!(
            slots_ptr(&a),
            slots_ptr(&b),
            "copy() não pode clonar o vetor de valores"
        );
    }

    /// Um estado é um ponteiro para a fotografia e nada mais: sem palavra de trava, uma leitura
    /// não tem trava que pegar. A `Spin` custava 8 bytes (a bandeira) além do `Vec` (24).
    #[test]
    fn o_estado_nao_tem_palavra_de_trava() {
        assert_eq!(
            std::mem::size_of::<StateMut>(),
            std::mem::size_of::<Arc<[Option<Value>]>>() + 2 * std::mem::size_of::<u64>(),
            "o estado guarda a fotografia atrás de um só `Arc` e as duas máscaras `u64`, sem trava"
        );
    }

    /// Escrever numa cópia não pode mudar o estado de origem: o `Arc` da fotografia é partilhado
    /// e a escrita copia antes de tocar (`Arc::make_mut`), como o `arraycopy` do original.
    #[test]
    fn escrever_numa_copia_nao_muda_a_origem() {
        let a = StateMut::from_values(vec![Value::Bool(true)]);
        let mut b = a.copy();
        b.bind_at(0, Value::Bool(false));
        assert!(a.value_at(0).unwrap().equals(&Value::Bool(true)).unwrap());
        assert!(b.value_at(0).unwrap().equals(&Value::Bool(false)).unwrap());
    }

    /// Uma leitura devolve um empréstimo para a fotografia: nem trava, nem contagem de referência,
    /// nem alocação.
    #[test]
    fn uma_leitura_empresta_a_fotografia() {
        let a = StateMut::from_values(vec![Value::Int(7)]);
        let inside = a.with_values(|slots| slots[0].as_ref().map(|value| value as *const Value));
        let read = a.value_at(0).map(|value| value as *const Value);
        assert_eq!(inside, read, "value_at devolve o valor no lugar");
    }

    /// O sucessor entregue à fila guarda a fotografia do momento; a escrita seguinte da travessia
    /// (o estado que a expansão tem só para si) diverge e não muda o que a fila recebeu. É o
    /// contrato do `getNextStates`: um sucessor completo vai a `nss`, a travessia continua na
    /// cópia.
    #[test]
    fn a_escrita_da_expansao_nao_muda_o_sucessor_entregue() {
        let mut s = Arc::new(StateMut::from_values(vec![Value::Int(0)]));
        let mut handed: Vec<Arc<StateMut>> = vec![Arc::clone(&s)];
        Arc::make_mut(&mut s).bind_at(0, Value::Int(1));
        handed.push(Arc::clone(&s));
        assert!(handed[0]
            .value_at(0)
            .unwrap()
            .equals(&Value::Int(0))
            .unwrap());
        assert!(handed[1]
            .value_at(0)
            .unwrap()
            .equals(&Value::Int(1))
            .unwrap());
    }
}

#[derive(Debug)]
struct FunLink {
    node: Nid,
    name: Tok,
    value: Value,
    next: StateFun,
}

/// `TLCStateFun`: uma lista persistente de ligações; `bind` devolve um estado novo.
#[derive(Debug, Clone, Default)]
pub struct StateFun(Option<Arc<FunLink>>);

impl StateFun {
    /// `TLCStateFun.Empty`.
    pub fn empty() -> StateFun {
        StateFun(None)
    }

    /// `bind(SymbolNode id, value)`.
    pub fn bind(&self, node: Nid, name: Tok, value: Value) -> StateFun {
        StateFun(Some(Arc::new(FunLink {
            node,
            name,
            value,
            next: self.clone(),
        })))
    }

    /// `lookup(var)`.
    pub fn lookup(&self, name: Tok) -> Option<Value> {
        let mut cur = self;
        while let Some(link) = &cur.0 {
            if link.name == name {
                return Some(link.value.clone());
            }
            cur = &link.next;
        }
        None
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    #[inline]
    pub fn same_list(&self, other: &StateFun) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    pub(crate) fn latest_bindings(&self) -> Vec<(Tok, &Value)> {
        let mut found: Vec<(Tok, &Value)> = Vec::new();
        let mut cur = self;
        while let Some(link) = &cur.0 {
            if !found.iter().any(|(name, _)| *name == link.name) {
                found.push((link.name, &link.value));
            }
            cur = &link.next;
        }
        found
    }

    /// `addToContext(c)`: cada ligação vira um par do contexto, da mais recente à mais antiga.
    pub fn add_to_context(&self, context: &crate::context::Context) -> crate::context::Context {
        let mut result = context.clone();
        let mut cur = self;
        while let Some(link) = &cur.0 {
            result.push(link.node, Obj::Value(link.value.clone()));
            cur = &link.next;
        }
        result
    }
}

/// O `TLCState` que a avaliação recebe: o estado das variáveis ou a lista de ligações.
#[derive(Debug, Clone)]
pub enum State {
    Mut(Arc<StateMut>),
    Fun(StateFun),
}

impl State {
    /// `lookup(var)`: o valor sai do estado (vai para um `Obj::Value` do avaliador), então é a
    /// cópia que o chamador pede — um empréstimo não sobrevive à avaliação.
    pub fn lookup(&self, name: Tok) -> Option<Value> {
        match self {
            State::Mut(state) => state.lookup_owned(name),
            State::Fun(state) => state.lookup(name),
        }
    }

    /// `lookup(var)` pela posição, quando ela já é conhecida: `None` quando o estado é a lista de
    /// ligações (`TLCStateFun`), que não tem posições.
    pub fn value_at(&self, loc: usize) -> Option<Option<Value>> {
        match self {
            State::Mut(state) => Some(state.value_at_owned(loc)),
            State::Fun(_) => None,
        }
    }

    /// `lookup(var)` por posição, emprestando o valor sem clonar o `Arc`.
    #[inline]
    pub fn value_ref_at(&self, loc: usize) -> Option<Option<&Value>> {
        match self {
            State::Mut(state) => Some(state.value_at(loc)),
            State::Fun(_) => None,
        }
    }

    /// `copy()` (de um `TLCStateFun` é a mesma lista).
    pub fn copy(&self) -> State {
        match self {
            State::Mut(state) => State::Mut(Arc::new(state.copy())),
            State::Fun(state) => State::Fun(state.clone()),
        }
    }

    /// `allAssigned()`.
    pub fn all_assigned(&self) -> bool {
        match self {
            State::Mut(state) => state.all_assigned(),
            State::Fun(_) => true,
        }
    }

    pub fn has_assigned(&self) -> bool {
        match self {
            State::Mut(state) => state.has_assigned(),
            State::Fun(state) => !state.is_empty(),
        }
    }

    /// O `Arc<StateMut>` interno de um estado mutável.
    #[inline]
    pub fn as_mut_arc(&self) -> &Arc<StateMut> {
        match self {
            State::Mut(state) => state,
            State::Fun(_) => unreachable!("estado de geração de sucessores é sempre State::Mut"),
        }
    }

    /// `Arc::make_mut` sobre o `StateMut` interno.
    #[inline]
    pub fn make_mut(&mut self) -> &mut StateMut {
        match self {
            State::Mut(state) => Arc::make_mut(state),
            State::Fun(_) => unreachable!("estado de geração de sucessores é sempre State::Mut"),
        }
    }
}
