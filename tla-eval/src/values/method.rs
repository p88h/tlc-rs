//! O operador de módulo que o TLC implementa em Java (`MethodValue`): uma função nativa que recebe os valores dos argumentos.
//!
//! Derivado de `tlc2/value/impl/MethodValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;

use tla_msg::ec;
use tla_value::error::{
    catch_throwable, fail_params, java_class_of_panic, java_message, ErrorClass, Thrown, VResult,
};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Value, ValueError, ValueExcept};

/// Uma função nativa de módulo.
pub type NativeFn = fn(&[Value]) -> VResult<Value>;

/// Os operadores binários de `Naturals` e `Integers` que o avaliador resolve direto quando os dois
/// argumentos são inteiros: o resultado é o da função nativa, sem montar o vetor de argumentos nem
/// passar pela captura de exceção. Qualquer outro caso (tipos que não são inteiros, estouro,
/// divisão por zero) segue pela função nativa, que tem as mensagens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FastOp {
    None,
    Plus,
    Minus,
    Times,
    Lt,
    Le,
    Gt,
    Geq,
    Mod,
    Div,
    DotDot,
    Neg,
    Cardinality,
    IsFiniteSet,
    SeqLen,
    SeqHead,
    SeqTail,
    SeqAppend,
    SeqConcat,
}

impl FastOp {
    fn of_signature(signature: &str) -> FastOp {
        let Some(start) = signature.find("tlc2.module.") else {
            return FastOp::None;
        };
        let rest = &signature[start + "tlc2.module.".len()..];
        let Some((module, method)) = rest.split_once('.') else {
            return FastOp::None;
        };
        let name = method.split('(').next().unwrap_or_default();
        match module {
            "Naturals" | "Integers" => match name {
                "Plus" => FastOp::Plus,
                "Minus" => FastOp::Minus,
                "Times" => FastOp::Times,
                "LT" => FastOp::Lt,
                "LE" => FastOp::Le,
                "GT" => FastOp::Gt,
                "GEQ" => FastOp::Geq,
                "Mod" => FastOp::Mod,
                "Divide" => FastOp::Div,
                "DotDot" => FastOp::DotDot,
                "Neg" => FastOp::Neg,
                _ => FastOp::None,
            },
            "FiniteSets" => match name {
                "Cardinality" => FastOp::Cardinality,
                "IsFiniteSet" => FastOp::IsFiniteSet,
                _ => FastOp::None,
            },
            "Sequences" => match name {
                "Len" => FastOp::SeqLen,
                "Head" => FastOp::SeqHead,
                "Tail" => FastOp::SeqTail,
                "Append" => FastOp::SeqAppend,
                "Concat" => FastOp::SeqConcat,
                _ => FastOp::None,
            },
            _ => FastOp::None,
        }
    }
}

/// `MethodValue`.
#[derive(Debug)]
pub struct MethodValue {
    pub native: NativeFn,
    /// `Method.toString()`: a assinatura que as mensagens de erro mostram.
    pub signature: &'static str,
    min_level: i32,
    fast: FastOp,
}

impl MethodValue {
    pub fn new(native: NativeFn, signature: &'static str, min_level: i32) -> Value {
        Value::ext(MethodValue {
            native,
            signature,
            min_level,
            fast: FastOp::of_signature(signature),
        })
    }

    /// O `MethodValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&MethodValue> {
        match value {
            Value::Ext(ext) => ext.cast::<MethodValue>(),
            _ => None,
        }
    }

    /// O operador binário é um dos que se resolvem direto sobre dois inteiros (`fast_binary`).
    #[inline]
    pub fn has_fast_binary(&self) -> bool {
        self.fast != FastOp::None
    }

    #[inline]
    pub fn is_cardinality(&self) -> bool {
        self.fast == FastOp::Cardinality
    }

    /// O resultado do operador sobre dois inteiros, ou `None` quando a função nativa tem de
    /// decidir (outros tipos, ou um estouro, que ela reporta com a mensagem própria).
    #[inline]
    pub fn fast_unary(&self, arg: &Value) -> Option<Value> {
        match self.fast {
            FastOp::Neg => match arg {
                Value::Int(a) => a.checked_neg().map(Value::Int),
                _ => None,
            },
            FastOp::Cardinality => match arg {
                Value::Set(set) => set
                    .size()
                    .ok()
                    .and_then(|n| i32::try_from(n).ok())
                    .map(Value::Int),
                Value::Interval(intv) => intv.size().ok().map(Value::Int),
                _ => None,
            },
            FastOp::IsFiniteSet => match arg {
                Value::Set(_) | Value::Interval(_) => Some(Value::Bool(true)),
                _ => None,
            },
            FastOp::SeqLen => match arg {
                Value::Tuple(tup) => i32::try_from(tup.elems.len()).ok().map(Value::Int),
                _ => None,
            },
            FastOp::SeqHead => match arg {
                Value::Tuple(tup) if !tup.elems.is_empty() => Some(tup.elems[0].clone()),
                _ => None,
            },
            FastOp::SeqTail => match arg {
                Value::Tuple(tup) if !tup.elems.is_empty() => {
                    Some(Value::tuple(tup.elems[1..].to_vec()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    #[inline]
    pub fn fast_binary(&self, left: &Value, right: &Value) -> Option<Value> {
        match self.fast {
            FastOp::SeqAppend => {
                if let Value::Tuple(tup) = left {
                    let mut out = Vec::with_capacity(tup.elems.len() + 1);
                    out.extend_from_slice(&tup.elems);
                    out.push(right.clone());
                    return Some(Value::tuple(out));
                }
                return None;
            }
            FastOp::SeqConcat => {
                if let (Value::Tuple(a), Value::Tuple(b)) = (left, right) {
                    if a.elems.is_empty() {
                        return Some(right.clone());
                    }
                    if b.elems.is_empty() {
                        return Some(left.clone());
                    }
                    let mut out = Vec::with_capacity(a.elems.len() + b.elems.len());
                    out.extend_from_slice(&a.elems);
                    out.extend_from_slice(&b.elems);
                    return Some(Value::tuple(out));
                }
                return None;
            }
            _ => {}
        }
        let (Value::Int(a), Value::Int(b)) = (left, right) else {
            return None;
        };
        let (a, b) = (*a, *b);
        match self.fast {
            FastOp::Plus => a.checked_add(b).map(Value::Int),
            FastOp::Minus => a.checked_sub(b).map(Value::Int),
            FastOp::Times => a.checked_mul(b).map(Value::Int),
            FastOp::Lt => Some(Value::Bool(a < b)),
            FastOp::Le => Some(Value::Bool(a <= b)),
            FastOp::Gt => Some(Value::Bool(a > b)),
            FastOp::Geq => Some(Value::Bool(a >= b)),
            // `%` exige divisor positivo; sem isso, a função nativa dá a mensagem do jar.
            FastOp::Mod => {
                if b <= 0 {
                    return None;
                }
                let remainder = a.wrapping_rem(b);
                Some(Value::Int(if remainder < 0 {
                    remainder + b
                } else {
                    remainder
                }))
            }
            // `\div` é a divisão que arredonda para baixo; zero cai na função nativa.
            FastOp::Div => {
                if b == 0 || (a == i32::MIN && b == -1) {
                    return None;
                }
                let mut quotient = a.wrapping_div(b);
                if ((a < 0) != (b < 0)) && quotient.wrapping_mul(b) != a {
                    quotient -= 1;
                }
                Some(Value::Int(quotient))
            }
            FastOp::DotDot => Some(Value::interval(a, b)),
            _ => None,
        }
    }

    /// `MethodValue.apply(args, control)`: um `EvalException` da função passa como está; qualquer
    /// outro erro (inclusive o `Assert.fail` de dentro dela e o `ClassCastException` de um
    /// parâmetro de tipo errado) vira o erro de método sobrescrito, com a assinatura e a mensagem;
    /// um `NullPointerException` vira o mesmo erro como `EvalException`.
    fn call(&self, args: &[Value]) -> VResult<Value> {
        match catch_throwable(|| (self.native)(args)) {
            Ok(value) => Ok(value),
            Err(thrown) => self.failed(thrown),
        }
    }

    /// O que `apply` faz com a exceção que a função lançou. Fora do caminho quente: o texto da
    /// assinatura só se copia quando há erro.
    #[cold]
    fn failed(&self, thrown: Thrown) -> VResult<Value> {
        let signature = self.signature.to_string();
        match thrown {
            Thrown::Error(error) => {
                if error.class == ErrorClass::Eval {
                    Err(error)
                } else {
                    fail_params(
                        ec::TLC_MODULE_VALUE_JAVA_METHOD_OVERRIDE,
                        &[signature, error.message.clone()],
                    )
                }
            }
            Thrown::Panic(payload) => {
                let message = java_message(payload.as_ref());
                if java_class_of_panic(payload.as_ref()) == "NullPointerException" {
                    Err(ValueError::eval(
                        ec::TLC_MODULE_VALUE_JAVA_METHOD_OVERRIDE,
                        &[signature, message],
                    ))
                } else {
                    fail_params(
                        ec::TLC_MODULE_VALUE_JAVA_METHOD_OVERRIDE,
                        &[signature, message],
                    )
                }
            }
        }
    }

    /// `getMinLevel()`.
    pub fn min_level(&self) -> i32 {
        self.min_level
    }
}

impl ExtKind for MethodValue {
    const KIND: u8 = kind::METHODVALUE;
}

impl ExtValue for MethodValue {
    fn kind(&self) -> u8 {
        kind::METHODVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, _me: &Value, other: &Value) -> VResult<i32> {
        // o texto do original perde o começo por um erro de precedência: sobra só o valor
        tla_value::error::fail(other.ppr()?)
    }

    fn equals(&self, _me: &Value, other: &Value) -> VResult<bool> {
        tla_value::error::fail(other.ppr()?)
    }

    fn member(&self, me: &Value, elem: &Value) -> VResult<bool> {
        tla_value::error::fail(format!(
            "{}\nis an element of operator {}",
            elem.ppr()?,
            me.text()?
        ))
    }

    fn is_finite(&self, me: &Value) -> VResult<bool> {
        tla_value::error::fail(format!(
            "Attempted to check if the operator {} is a finite set.",
            me.text()?
        ))
    }

    fn size(&self, me: &Value) -> VResult<i32> {
        tla_value::error::fail(format!(
            "Attempted to compute the number of elements in the operator {}.",
            me.text()?
        ))
    }

    fn is_normalized(&self) -> bool {
        panic!("WrongInvocationException: It is a TLC bug: Attempted to normalize an operator.")
    }

    fn normalize(&self) -> VResult<()> {
        Err(tla_value::ValueError::wrong_invocation(
            "It is a TLC bug: Attempted to normalize an operator.",
        ))
    }

    fn deep_normalize(&self) -> VResult<()> {
        Ok(())
    }

    fn is_defined(&self) -> bool {
        true
    }

    fn take_except(&self, me: &Value, _ex: &ValueExcept) -> VResult<Value> {
        tla_value::error::fail(format!(
            "Attempted to appy EXCEPT construct to the operator {}.",
            me.text()?
        ))
    }

    fn take_excepts(&self, me: &Value, _exs: &[ValueExcept]) -> VResult<Value> {
        tla_value::error::fail(format!(
            "Attempted to apply EXCEPT construct to the operator {}.",
            me.text()?
        ))
    }

    fn print(&self, _me: &Value, out: &mut String, _offset: i32, _swallow: bool) -> VResult<()> {
        out.push_str(&format!("<Java Method: {}>", self.signature));
        Ok(())
    }

    fn applicable(&self) -> bool {
        true
    }

    fn is_op_value(&self) -> bool {
        true
    }

    fn apply_args(&self, _me: &Value, args: &[Value], _control: i32) -> Option<VResult<Value>> {
        Some(self.call(args))
    }
}
