//! O valor do TLC e as formas de construí-lo. Cada tipo de valor do original é uma variante; os valores com estado mutável (conjuntos, registros, funções) são compartilhados, como os objetos de Java.
//!
//! Derivado de `tlc2/value/impl/Value.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use tla_intern::Tok;

use crate::error::VResult;
use crate::ext::{ExtCell, ExtKind};
use crate::fcn_rcd::FcnRcd;
use crate::interval::Interval;
use crate::kind;
use crate::lazy::{
    SetCap, SetCup, SetDiff, SetOfFcns, SetOfRcds, SetOfTuples, SetSubset, SetUnion,
};
use crate::model::{self, ModelValue};
use crate::record::Record;
use crate::set_enum::SetEnum;
use crate::tuple::Tuple;

/// Um valor do TLC (o `Value` do original): booleano, inteiro de 32 bits, cadeia (um nome
/// internado), valor de modelo, indefinido, conjunto enumerado, intervalo, tupla, registro ou
/// função.
#[derive(Debug, Clone)]
pub enum Value {
    Bool(bool),
    Int(i32),
    Str(Tok),
    Model(ModelValue),
    Undef,
    Set(Arc<SetEnum>),
    Interval(Interval),
    Tuple(Arc<Tuple>),
    Record(Arc<Record>),
    Fcn(Arc<FcnRcd>),
    /// Os conjuntos preguiçosos de `tlc2.value.impl`: guardam os conjuntos de que são feitos e só
    /// enumeram quando preciso.
    Cup(Arc<SetCup>),
    Cap(Arc<SetCap>),
    Diff(Arc<SetDiff>),
    Union(Arc<SetUnion>),
    Subset(Arc<SetSubset>),
    SetOfFcns(Arc<SetOfFcns>),
    SetOfRcds(Arc<SetOfRcds>),
    SetOfTuples(Arc<SetOfTuples>),
    /// Um valor que o avaliador define (`LazyValue`, `FcnLambdaValue`, `OpLambdaValue`,
    /// `SetPredValue`, `MethodValue`, `OpRcdValue`, `UserValue`), com o protocolo de `ExtValue`.
    ///
    /// A caixa dentro da contagem de referência existe para que o ponteiro seja fino: `Arc<dyn _>`
    /// tem 16 bytes e faria todo `Value` (e todo `Result<Value, _>` do avaliador) ter 24; com o
    /// ponteiro fino o valor tem 16 bytes e o resultado volta em dois registradores.
    Ext(Arc<ExtCell>),
    /// O `null` de Java dentro de um array de valores: `TupleValue.takeExcept` com um índice fora
    /// da tupla devolve uma tupla de `null`. Usar este valor é `NullPointerException`.
    Null,
}

thread_local! {
    static EMPTY_SET: Value = Value::Set(Arc::new(SetEnum::new(Vec::new(), true)));
    static EMPTY_TUPLE: Value = Value::Tuple(Arc::new(Tuple { elems: Vec::new() }));
}

impl Value {
    /// Um valor que o avaliador define (`LazyValue`, `FcnLambdaValue`, ...).
    pub fn ext<T: ExtKind>(object: T) -> Value {
        Value::Ext(Arc::new(ExtCell::new(object)))
    }

    /// `new StringValue(str)`: a cadeia é internada.
    pub fn string(text: &str) -> Value {
        Value::Str(tla_intern::intern(text))
    }

    /// `ModelValue.make(name)`.
    pub fn model(name: &str) -> Value {
        model::make(name)
    }

    /// `new SetEnumValue(elems, isNorm)`.
    pub fn set(elems: Vec<Value>, is_norm: bool) -> Value {
        if elems.is_empty() && is_norm {
            return EMPTY_SET.with(Value::clone);
        }
        Value::Set(Arc::new(SetEnum::new(elems, is_norm)))
    }

    /// `new IntervalValue(low, high)`.
    pub fn interval(low: i32, high: i32) -> Value {
        Value::Interval(Interval::new(low, high))
    }

    /// `new TupleValue(elems)`.
    pub fn tuple(elems: Vec<Value>) -> Value {
        if elems.is_empty() {
            return EMPTY_TUPLE.with(Value::clone);
        }
        Value::Tuple(Arc::new(Tuple { elems }))
    }

    /// `new RecordValue(names, values, isNorm)`.
    pub fn record(names: Vec<Tok>, values: Vec<Value>, is_norm: bool) -> Value {
        Value::Record(Arc::new(Record::new(names, values, is_norm)))
    }

    /// `new FcnRcdValue(new IntervalValue(low, high), values)`.
    pub fn fcn_interval(low: i32, high: i32, values: Vec<Value>) -> Value {
        Value::Fcn(Arc::new(FcnRcd::from_interval(
            Interval::new(low, high),
            values,
        )))
    }

    /// `new FcnRcdValue(domain, values, isNorm)`.
    pub fn fcn(domain: Vec<Value>, values: Vec<Value>, is_norm: bool) -> Value {
        Value::Fcn(Arc::new(FcnRcd::from_domain(domain, values, is_norm)))
    }

    /// `getKind()`.
    pub fn kind(&self) -> u8 {
        match self {
            Value::Bool(_) => kind::BOOLVALUE,
            Value::Int(_) => kind::INTVALUE,
            Value::Str(_) => kind::STRINGVALUE,
            Value::Model(_) => kind::MODELVALUE,
            Value::Undef => kind::UNDEFVALUE,
            Value::Set(_) => kind::SETENUMVALUE,
            Value::Interval(_) => kind::INTERVALVALUE,
            Value::Tuple(_) => kind::TUPLEVALUE,
            Value::Record(_) => kind::RECORDVALUE,
            Value::Fcn(_) => kind::FCNRCDVALUE,
            Value::Cup(_)
            | Value::Cap(_)
            | Value::Diff(_)
            | Value::Union(_)
            | Value::Subset(_)
            | Value::SetOfFcns(_)
            | Value::SetOfRcds(_)
            | Value::SetOfTuples(_) => self.lazy().expect("um conjunto preguiçoso").kind(),
            Value::Ext(ext) => ext.kind(),
            Value::Null => npe(),
        }
    }

    /// `getKindString()`: a descrição do tipo do valor.
    pub fn kind_string(&self) -> &'static str {
        kind::image(self.kind())
    }

    /// `toString()`: o texto do valor; erro se imprimir o valor falha.
    pub fn text(&self) -> VResult<String> {
        let mut out = String::new();
        self.print(&mut out, 0, true)?;
        Ok(out)
    }

    /// `Values.ppr(v)`: o texto do valor no formatador de colunas.
    pub fn ppr(&self) -> VResult<String> {
        Ok(crate::ppr(&self.text()?))
    }

    /// `toString()` quando se sabe que não falha (átomos, ou valores já impressos antes).
    pub fn to_text(&self) -> String {
        self.text()
            .unwrap_or_else(|error| panic!("{}: {}", error.class.java_name(), error.message))
    }

    /// A mesma identidade de objeto de Java (`a == b` entre referências): iguais se são o mesmo
    /// objeto compartilhado, ou o mesmo valor imediato.
    pub fn same_object(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Undef, Value::Undef) => true,
            (Value::Interval(a), Value::Interval(b)) => a == b,
            (Value::Model(a), Value::Model(b)) => a.val == b.val,
            (Value::Set(a), Value::Set(b)) => Arc::ptr_eq(a, b),
            (Value::Tuple(a), Value::Tuple(b)) => Arc::ptr_eq(a, b),
            (Value::Record(a), Value::Record(b)) => Arc::ptr_eq(a, b),
            (Value::Fcn(a), Value::Fcn(b)) => Arc::ptr_eq(a, b),
            (Value::Cup(a), Value::Cup(b)) => Arc::ptr_eq(a, b),
            (Value::Cap(a), Value::Cap(b)) => Arc::ptr_eq(a, b),
            (Value::Diff(a), Value::Diff(b)) => Arc::ptr_eq(a, b),
            (Value::Union(a), Value::Union(b)) => Arc::ptr_eq(a, b),
            (Value::Subset(a), Value::Subset(b)) => Arc::ptr_eq(a, b),
            (Value::SetOfFcns(a), Value::SetOfFcns(b)) => Arc::ptr_eq(a, b),
            (Value::SetOfRcds(a), Value::SetOfRcds(b)) => Arc::ptr_eq(a, b),
            (Value::SetOfTuples(a), Value::SetOfTuples(b)) => Arc::ptr_eq(a, b),
            (Value::Ext(a), Value::Ext(b)) => Arc::ptr_eq(a, b),
            (Value::Null, Value::Null) => true,
            _ => false,
        }
    }
}

/// Chamar um método de um valor `null`.
pub(crate) fn npe() -> ! {
    panic!("NullPointerException: valor nulo")
}
