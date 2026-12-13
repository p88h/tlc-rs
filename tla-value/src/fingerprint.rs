//! A impressão digital de um valor (`fingerPrint(long fp)` de cada tipo) e a de um estado: os valores das variáveis, na ordem, cada um estendendo a impressão do anterior.
//!
//! Derivado de `tlc2/value/impl/*Value.java (fingerPrint e hashCode) e tlc2/tool/TLCStateMut.java (fingerPrint)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::enumerate::lazy_variants;
use crate::error::{fail, VResult};
use crate::fp64::Fp64;
use crate::kind;
use crate::value::{npe, Value};

impl Value {
    /// `fingerPrint(fp)`: estende a impressão digital `fp` com este valor. Conjuntos, registros e
    /// funções normalizam no lugar antes, como no original; um valor indefinido não tem impressão
    /// digital.
    ///
    /// Diferença conhecida: o laço de um intervalo cujo extremo alto é `i32::MAX` não termina no
    /// original (o índice dá a volta em `int`); aqui ele termina em `i32::MAX`.
    pub fn fingerprint(&self, fp64: &Fp64, fp: u64) -> VResult<u64> {
        if crate::source::is_recording() {
            self.fingerprint_inner::<true>(fp64, fp)
        } else {
            self.fingerprint_inner::<false>(fp64, fp)
        }
    }

    #[inline]
    pub(crate) fn fingerprint_inner<const RECORDING: bool>(
        &self,
        fp64: &Fp64,
        fp: u64,
    ) -> VResult<u64> {
        if RECORDING {
            crate::source::guard(self, || self.fingerprint_body::<true>(fp64, fp))
        } else {
            self.fingerprint_body::<false>(fp64, fp)
        }
    }

    fn fingerprint_body<const RECORDING: bool>(&self, fp64: &Fp64, fp: u64) -> VResult<u64> {
        match self {
            Value::Null => npe(),
            Value::Bool(value) => {
                Ok(fp64.extend_byte_byte(fp, kind::BOOLVALUE, if *value { b't' } else { b'f' }))
            }
            Value::Int(value) => Ok(fp64.extend_byte_int(fp, kind::INTVALUE, *value)),
            Value::Str(tok) => Ok(fp64.extend_str_tok(fp, *tok)),
            Value::Model(model) => {
                Ok(fp64.extend_byte_int(fp, kind::MODELVALUE, model.val.get() as i32))
            }
            Value::Undef => fail(format!(
                "TLC has found a state in which the value of a variable contains {}",
                crate::ppr("UNDEF")
            )),
            Value::Set(set) => {
                let elems = set.normalized_elems()?;
                let mut fp = fp64.extend_byte_int(fp, kind::SETENUMVALUE, elems.len() as i32);
                for elem in elems {
                    fp = elem.fingerprint_inner::<RECORDING>(fp64, fp)?;
                }
                Ok(fp)
            }
            Value::Interval(interval) => {
                let mut fp = fp64.extend_byte_int(fp, kind::SETENUMVALUE, interval.size()?);
                for i in interval.low..=interval.high {
                    fp = fp64.extend_byte_int(fp, kind::INTVALUE, i);
                }
                Ok(fp)
            }
            Value::Tuple(tuple) => {
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, tuple.elems.len() as i32);
                for (i, elem) in tuple.elems.iter().enumerate() {
                    fp = fp64.extend_byte_int(fp, kind::INTVALUE, i as i32 + 1);
                    fp = elem.fingerprint_inner::<RECORDING>(fp64, fp)?;
                }
                Ok(fp)
            }
            Value::Record(record) => {
                let (names, values) = record.normalized_parts()?;
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, names.len() as i32);
                for (&name, value) in names.iter().zip(values) {
                    fp = fp64.extend_str_tok(fp, name);
                    fp = value.fingerprint_inner::<RECORDING>(fp64, fp)?;
                }
                Ok(fp)
            }
            Value::Fcn(fcn) => {
                let (domain, values) = fcn.normalized_parts()?;
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, values.len() as i32);
                match fcn.intv {
                    None => {
                        let dom = domain.unwrap_or_else(|| crate::value::npe());
                        for (d, v) in dom.iter().zip(values) {
                            fp = d.fingerprint_inner::<RECORDING>(fp64, fp)?;
                            fp = v.fingerprint_inner::<RECORDING>(fp64, fp)?;
                        }
                    }
                    Some(intv) => {
                        for (i, v) in values.iter().enumerate() {
                            fp = fp64.extend_byte_int(
                                fp,
                                kind::INTVALUE,
                                (i as i32).wrapping_add(intv.low),
                            );
                            fp = v.fingerprint_inner::<RECORDING>(fp64, fp)?;
                        }
                    }
                }
                Ok(fp)
            }
            lazy_variants!() => self
                .lazy()
                .expect("um conjunto preguiçoso")
                .fingerprint(self, fp64, fp),
            Value::Ext(ext) => ext.fingerprint(self, fp64, fp),
        }
    }

    /// `hashCode()`: a impressão digital a partir da semente, com as duas metades somadas por
    /// ou-exclusivo.
    pub fn hash_code(&self, fp64: &Fp64) -> VResult<i32> {
        let fp = self.fingerprint(fp64, fp64.new_fp())?;
        Ok(((fp >> 32) as u32 ^ fp as u32) as i32)
    }
}

pub fn state_fingerprint(fp64: &Fp64, values: &[Value]) -> VResult<u64> {
    let mut fp = fp64.new_fp();
    if crate::source::is_recording() {
        for value in values {
            fp = value.fingerprint_inner::<true>(fp64, fp)?;
        }
    } else {
        for value in values {
            fp = value.fingerprint_inner::<false>(fp64, fp)?;
        }
    }
    Ok(fp)
}

pub fn state_fingerprint_opt(fp64: &Fp64, slots: &[Option<Value>]) -> VResult<u64> {
    let mut fp = fp64.new_fp();
    if crate::source::is_recording() {
        for slot in slots {
            fp = match slot {
                Some(value) => value.fingerprint_inner::<true>(fp64, fp)?,
                None => Value::Null.fingerprint_inner::<true>(fp64, fp)?,
            };
        }
    } else {
        for slot in slots {
            fp = match slot {
                Some(value) => value.fingerprint_inner::<false>(fp64, fp)?,
                None => Value::Null.fingerprint_inner::<false>(fp64, fp)?,
            };
        }
    }
    Ok(fp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp64() -> Fp64 {
        Fp64::from_index(0).expect("o polinômio 0 existe")
    }

    fn fp(value: &Value) -> u64 {
        value
            .fingerprint(&fp64(), fp64().new_fp())
            .expect("a impressão digital")
    }

    fn fresh() -> tla_intern::Exclusive {
        let gate = tla_intern::exclusive();
        tla_intern::reset();
        crate::model::init();
        gate
    }

    #[test]
    fn atoms_have_the_fingerprints_measured_in_the_jar() {
        let _gate = fresh();
        assert_eq!(fp(&Value::Bool(true)), 0x6716_0b34_d23c_0a57);
        assert_eq!(fp(&Value::Bool(false)), 0xd912_ae59_071c_ef72);
        assert_eq!(fp(&Value::Int(0)), 0xd0ba_3e88_0dcd_d983);
        assert_eq!(fp(&Value::Int(1)), 0xf678_93cf_a654_c4b3);
        assert_eq!(
            Value::Bool(true).hash_code(&fp64()).unwrap(),
            -1_255_538_333
        );
    }

    #[test]
    fn an_interval_has_the_fingerprint_of_the_set_of_its_elements() {
        let _gate = fresh();
        let set = Value::set(vec![Value::Int(1), Value::Int(2), Value::Int(3)], true);
        assert_eq!(fp(&Value::interval(1, 3)), fp(&set));
        assert_eq!(fp(&Value::interval(3, 1)), fp(&Value::set(vec![], true)));
    }

    #[test]
    fn a_tuple_has_the_fingerprint_of_the_function_of_one_to_n() {
        let _gate = fresh();
        let a = Value::string("a");
        let tuple = Value::tuple(vec![a.clone(), Value::Int(7)]);
        let function = Value::fcn_interval(1, 2, vec![a.clone(), Value::Int(7)]);
        let listed = Value::fcn(
            vec![Value::Int(1), Value::Int(2)],
            vec![a, Value::Int(7)],
            true,
        );
        assert_eq!(fp(&tuple), fp(&function));
        assert_eq!(fp(&tuple), fp(&listed));
    }

    #[test]
    fn a_record_has_the_fingerprint_of_the_function_of_its_field_names() {
        let _gate = fresh();
        let (a, b) = (tla_intern::intern("a"), tla_intern::intern("b"));
        let record = Value::record(vec![a, b], vec![Value::Int(1), Value::Int(2)], true);
        let function = Value::fcn(
            vec![Value::string("a"), Value::string("b")],
            vec![Value::Int(1), Value::Int(2)],
            true,
        );
        assert_eq!(fp(&record), fp(&function));
    }

    #[test]
    fn fingerprinting_a_set_normalizes_it_in_place() {
        let _gate = fresh();
        let Value::Set(set) = Value::set(vec![Value::Int(3), Value::Int(1), Value::Int(3)], false)
        else {
            unreachable!("um conjunto")
        };
        let value = Value::Set(set.clone());
        let sorted = Value::set(vec![Value::Int(1), Value::Int(3)], true);
        assert!(!set.is_normalized());
        assert_eq!(fp(&value), fp(&sorted));
        assert!(set.is_normalized());
        assert_eq!(set.raw_len(), 2, "as repetições saem");
    }

    #[test]
    fn a_model_value_enters_by_its_interning_number_and_not_by_its_name() {
        let _gate = fresh();
        let first = Value::string("z");
        let Value::Model(model) = Value::model("a") else {
            unreachable!("um valor de modelo")
        };
        assert_eq!(model.val.get(), 2, "o nome foi internado depois do \"z\"");
        let expected = fp64().extend_int(fp64().extend_byte(fp64().new_fp(), kind::MODELVALUE), 2);
        assert_eq!(fp(&Value::Model(model)), expected);
        assert_ne!(fp(&first), expected);
    }

    #[test]
    fn a_state_folds_the_variables_in_order() {
        let _gate = fresh();
        let (one, two) = (Value::Int(1), Value::Int(2));
        let fp64 = fp64();
        let folded = fp(&two);
        let both = two.fingerprint(&fp64, fp(&one)).unwrap();
        assert_eq!(
            state_fingerprint(&fp64, &[one.clone(), two.clone()]).unwrap(),
            both
        );
        assert_ne!(state_fingerprint(&fp64, &[two, one]).unwrap(), both);
        assert_eq!(state_fingerprint(&fp64, &[]).unwrap(), fp64.new_fp());
        assert_ne!(folded, both);
    }

    #[test]
    fn an_undefined_value_has_no_fingerprint_even_inside_another() {
        let _gate = fresh();
        let inside = Value::tuple(vec![Value::Int(1), Value::Undef]);
        for value in [Value::Undef, inside] {
            let error = value.fingerprint(&fp64(), fp64().new_fp()).unwrap_err();
            assert_eq!(
                error.message,
                "TLC has found a state in which the value of a variable contains UNDEF"
            );
        }
    }
}
