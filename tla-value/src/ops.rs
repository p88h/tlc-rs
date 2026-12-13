//! As operações de conjunto e de estrutura sobre um valor: pertinência, finitude, tamanho, normalização e `EXCEPT`, com os erros do TLC para os tipos que não as têm.
//!
//! Derivado de `tlc2/value/impl/*Value.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::enumerate::lazy_variants;
use crate::error::{fail, VResult};
use crate::except::ValueExcept;
use crate::value::Value;

impl Value {
    /// `member(elem)`: `elem` pertence a este conjunto? Só conjuntos e intervalos respondem; os
    /// outros tipos dão erro.
    pub fn member(&self, elem: &Value) -> VResult<bool> {
        crate::source::guard(self, || self.member_unguarded(elem))
    }

    /// `member` sem o embrulho da exceção (`source::guard`).
    fn member_unguarded(&self, elem: &Value) -> VResult<bool> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(set) => set.member(elem),
            Value::Interval(interval) => {
                if let Value::Int(x) = elem {
                    return Ok(*x >= interval.low && *x <= interval.high);
                }
                let typed_model = matches!(elem, Value::Model(model) if model.ty != 0);
                if interval.low <= interval.high
                    && (!matches!(elem, Value::Model(_)) || typed_model)
                {
                    return fail(format!(
                        "Attempted to check if the value:\n{}\nis in the integer interval {}",
                        elem.ppr()?,
                        self.ppr()?
                    ));
                }
                Ok(false)
            }
            Value::Tuple(_) => fail("Attempted to check set membership in a tuple value."),
            Value::Record(_) => fail(format!(
                "Attempted to check if element:\n{}\nis in the record:\n{}",
                elem.ppr()?,
                self.ppr()?
            )),
            Value::Fcn(_) => fail(format!(
                "Attempted to check if the value:\n{}\nis an element of the function {}",
                elem.ppr()?,
                self.ppr()?
            )),
            Value::Undef => fail(format!(
                "Attempted to check if the value:\n{}\nis an element {}",
                elem.ppr()?,
                self.ppr()?
            )),
            Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_) => fail(format!(
                "Attempted to check if the value:\n{}\nis an element of the {} {}",
                elem.ppr()?,
                self.noun(),
                self.ppr()?
            )),
            lazy_variants!() => self
                .lazy()
                .expect("um conjunto preguiçoso")
                .member(self, elem),
            Value::Ext(ext) => ext.member(self, elem),
        }
    }

    /// `isEmpty()`: conjuntos e intervalos vazios; os conjuntos preguiçosos enumeram até o
    /// primeiro elemento; `SUBSET S` nunca é vazio; os outros tipos dão erro.
    pub fn is_empty(&self) -> VResult<bool> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(set) => Ok(set.raw_len() == 0),
            Value::Interval(interval) => Ok(interval.size()? == 0),
            Value::Subset(_) => Ok(false),
            Value::Cup(_)
            | Value::Cap(_)
            | Value::Diff(_)
            | Value::Union(_)
            | Value::SetOfFcns(_)
            | Value::SetOfRcds(_)
            | Value::SetOfTuples(_) => {
                let mut elements = self
                    .elements()?
                    .expect("um conjunto preguiçoso é enumerável");
                Ok(elements.next_element()?.is_none())
            }
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_) => fail(format!("Shouldn't call isEmpty() on value {}", self.ppr()?)),
            Value::Ext(ext) => ext.is_empty(self),
        }
    }

    /// `isSubsetEq(other)` de um valor enumerável (`None` se este valor não é enumerável, o
    /// `ClassCastException` do `(Enumerable)`): o intervalo e as partes de um conjunto têm um
    /// atalho; os outros enumeram e perguntam a `other`.
    pub fn is_subset_eq(&self, other: &Value) -> VResult<Option<bool>> {
        crate::source::guard(self, || self.is_subset_eq_unguarded(other))
    }

    /// `is_subset_eq` sem o embrulho da exceção (`source::guard`).
    fn is_subset_eq_unguarded(&self, other: &Value) -> VResult<Option<bool>> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(a) => {
                let a_elems = a.normalized_elems()?;
                if let Value::Set(b) = other {
                    if b.is_normalized() {
                        let b_elems = b.normalized_elems()?;
                        return crate::source::guard(other, || {
                            for elem in a_elems {
                                if matches!(elem, Value::Null) {
                                    break;
                                }
                                if !crate::set_enum::search_final(b_elems, elem, true)? {
                                    return Ok(Some(false));
                                }
                            }
                            Ok(Some(true))
                        });
                    }
                }
                for elem in a_elems {
                    if matches!(elem, Value::Null) {
                        break;
                    }
                    if !other.member(elem)? {
                        return Ok(Some(false));
                    }
                }
                return Ok(Some(true));
            }
            Value::Interval(interval) => {
                if let Value::Interval(wider) = other {
                    if wider.low <= interval.low && wider.high >= interval.high {
                        return Ok(Some(true));
                    }
                }
            }
            Value::Subset(subset) => {
                if let Value::Subset(other_subset) = other {
                    if subset.set.is_enumerable() {
                        return subset.set.is_subset_eq(&other_subset.set);
                    }
                }
            }
            _ => {}
        }
        let Some(mut elements) = self.elements()? else {
            return Ok(None);
        };
        while let Some(elem) = elements.next_element()? {
            if !other.member(&elem)? {
                return Ok(Some(false));
            }
        }
        Ok(Some(true))
    }

    /// O substantivo que o TLC usa nas mensagens de erro para o tipo do valor.
    fn noun(&self) -> &'static str {
        match self {
            Value::Bool(_) => "boolean",
            Value::Int(_) => "integer",
            Value::Str(_) => "string",
            Value::Model(_) => "model value",
            Value::Undef
            | Value::Set(_)
            | Value::Interval(_)
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_)
            | lazy_variants!()
            | Value::Ext(_)
            | Value::Null => "value",
        }
    }

    /// `isFinite()`: conjuntos, intervalos, tuplas, registros e funções são finitos; os átomos
    /// dão erro.
    pub fn is_finite(&self) -> VResult<bool> {
        crate::source::guard(self, || self.is_finite_unguarded())
    }

    /// `is_finite` sem o embrulho da exceção (`source::guard`).
    fn is_finite_unguarded(&self) -> VResult<bool> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(_)
            | Value::Interval(_)
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_) => Ok(true),
            Value::Undef => fail(format!(
                "Attempted to check if the value {} is a finite set.",
                self.ppr()?
            )),
            Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_) => fail(format!(
                "Attempted to check if the {} {} is a finite set.",
                self.noun(),
                self.ppr()?
            )),
            lazy_variants!() => self.lazy().expect("um conjunto preguiçoso").is_finite(self),
            Value::Ext(ext) => ext.is_finite(self),
        }
    }

    /// `size()`: o número de elementos (conjuntos, intervalos), de posições (tuplas), de campos
    /// (registros) ou do domínio (funções); os átomos dão erro. Conjuntos e funções normalizam.
    pub fn size(&self) -> VResult<i32> {
        crate::source::guard(self, || self.size_unguarded())
    }

    /// `size` sem o embrulho da exceção (`source::guard`).
    fn size_unguarded(&self) -> VResult<i32> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(set) => Ok(set.size()? as i32),
            Value::Interval(interval) => interval.size(),
            Value::Tuple(tuple) => Ok(tuple.elems.len() as i32),
            Value::Record(record) => Ok(record.len() as i32),
            Value::Fcn(fcn) => {
                fcn.normalize()?;
                Ok(fcn.raw_len() as i32)
            }
            Value::Undef => fail(format!(
                "Attempted to compute the number of elements in the value {}.",
                self.ppr()?
            )),
            Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_) => fail(format!(
                "Attempted to compute the number of elements in the {} {}.",
                self.noun(),
                self.ppr()?
            )),
            lazy_variants!() => self.lazy().expect("um conjunto preguiçoso").size(self),
            Value::Ext(ext) => ext.size(self),
        }
    }

    /// `isNormalized()`.
    pub fn is_normalized(&self) -> bool {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(set) => set.is_normalized(),
            Value::Record(record) => record.is_normalized(),
            Value::Fcn(fcn) => fcn.is_normalized(),
            lazy_variants!() => self.lazy().expect("um conjunto preguiçoso").is_normalized(),
            Value::Ext(ext) => ext.is_normalized(),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Interval(_)
            | Value::Tuple(_) => true,
        }
    }

    /// `normalize()`: ordena conjuntos, campos de registros e domínios de funções, no lugar.
    pub fn normalize(&self) -> VResult<()> {
        crate::source::guard(self, || self.normalize_unguarded())
    }

    /// `normalize` sem o embrulho da exceção (`source::guard`).
    fn normalize_unguarded(&self) -> VResult<()> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(set) => set.normalize(),
            Value::Record(record) => record.normalize(),
            Value::Fcn(fcn) => fcn.normalize(),
            lazy_variants!() => self.lazy().expect("um conjunto preguiçoso").normalize(),
            Value::Ext(ext) => ext.normalize(),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Interval(_)
            | Value::Tuple(_) => Ok(()),
        }
    }

    /// `deepNormalize()`: normaliza os componentes e depois o próprio valor.
    pub fn deep_normalize(&self) -> VResult<()> {
        crate::source::guard(self, || self.deep_normalize_unguarded())
    }

    /// `deep_normalize` sem o embrulho da exceção (`source::guard`).
    fn deep_normalize_unguarded(&self) -> VResult<()> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Set(set) => {
                let mut i = 0;
                while i < set.raw_len() {
                    set.raw_at(i).deep_normalize()?;
                    i += 1;
                }
                set.normalize()
            }
            Value::Tuple(tuple) => {
                for elem in &tuple.elems {
                    elem.deep_normalize()?;
                }
                Ok(())
            }
            Value::Record(record) => {
                for i in 0..record.len() {
                    record.value_at(i).deep_normalize()?;
                }
                record.normalize()
            }
            Value::Fcn(fcn) => {
                for i in 0..fcn.raw_len() {
                    fcn.value_at(i).deep_normalize()?;
                }
                fcn.normalize()
            }
            lazy_variants!() => self
                .lazy()
                .expect("um conjunto preguiçoso")
                .deep_normalize(),
            Value::Ext(ext) => ext.deep_normalize(),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Interval(_) => Ok(()),
        }
    }

    /// `isDefined()`: falso se há um `UNDEF` em algum componente.
    pub fn is_defined(&self) -> bool {
        match self {
            Value::Null => crate::value::npe(),
            Value::Undef => false,
            Value::Set(set) => (0..set.raw_len()).all(|i| set.raw_at(i).is_defined()),
            Value::Tuple(tuple) => tuple.elems.iter().all(Value::is_defined),
            Value::Record(record) => (0..record.len()).all(|i| record.value_at(i).is_defined()),
            Value::Fcn(fcn) => {
                (fcn.intv.is_some() || (0..fcn.raw_len()).all(|i| fcn.domain_at(i).is_defined()))
                    && (0..fcn.raw_len()).all(|i| fcn.value_at(i).is_defined())
            }
            lazy_variants!() => self.lazy().expect("um conjunto preguiçoso").is_defined(),
            Value::Ext(ext) => ext.is_defined(),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Interval(_) => true,
        }
    }

    /// `takeExcept(ValueExcept ex)`: o valor com o `EXCEPT` aplicado. Registros, tuplas e funções
    /// descem pelo caminho; os outros tipos dão erro se ainda há caminho e devolvem o valor novo
    /// se não.
    pub fn take_except(&self, ex: &ValueExcept) -> VResult<Value> {
        crate::source::guard(self, || self.take_except_unguarded(ex))
    }

    /// `take_except` sem o embrulho da exceção (`source::guard`).
    fn take_except_unguarded(&self, ex: &ValueExcept) -> VResult<Value> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Tuple(_) => self.tuple_take_except(ex),
            Value::Record(_) => self.record_take_except(ex),
            Value::Fcn(_) => self.fcn_take_except(ex),
            Value::Ext(ext) => ext.take_except(self, ex),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Set(_)
            | Value::Interval(_)
            | lazy_variants!() => {
                if ex.has_more() {
                    return fail(self.except_message(true)?);
                }
                Ok(ex.value.clone())
            }
        }
    }

    /// `takeExcept(ValueExcept[] exs)`: aplica um `EXCEPT` depois do outro.
    pub fn take_excepts(&self, exs: &[ValueExcept]) -> VResult<Value> {
        crate::source::guard(self, || self.take_excepts_unguarded(exs))
    }

    /// `take_excepts` sem o embrulho da exceção (`source::guard`).
    fn take_excepts_unguarded(&self, exs: &[ValueExcept]) -> VResult<Value> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Ext(ext) => ext.take_excepts(self, exs),
            Value::Tuple(_) | Value::Record(_) | Value::Fcn(_) => {
                let mut value = self.clone();
                for ex in exs {
                    value = value.take_except(ex)?;
                }
                Ok(value)
            }
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Set(_)
            | Value::Interval(_)
            | lazy_variants!() => {
                if !exs.is_empty() {
                    return fail(self.except_message(false)?);
                }
                Ok(self.clone())
            }
        }
    }

    /// O texto do erro de aplicar `EXCEPT` a um valor que não o aceita. A forma de um só
    /// `ValueExcept` do inteiro tem um erro de digitação ("appy") que o original tem.
    fn except_message(&self, single: bool) -> VResult<String> {
        if let Some(lazy) = self.lazy() {
            return lazy.except_message(self, single);
        }
        let shown = self.ppr()?;
        Ok(match self {
            Value::Set(_) => format!("Attempted to apply EXCEPT to the set {shown}."),
            Value::Interval(_) => {
                format!("Attempted to apply EXCEPT construct to the interval value {shown}.")
            }
            Value::Int(_) if single => {
                format!("Attempted to appy EXCEPT construct to the integer {shown}.")
            }
            Value::Undef => format!("Attempted to apply EXCEPT construct to the value {shown}."),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_)
            | lazy_variants!()
            | Value::Ext(_)
            | Value::Null => format!(
                "Attempted to apply EXCEPT construct to the {} {shown}.",
                self.noun()
            ),
        })
    }
}
