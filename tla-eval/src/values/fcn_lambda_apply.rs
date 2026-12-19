//! A aplicação de uma função definida por expressão e a conversão dela em função enumerada: confere o argumento contra o domínio, liga os parâmetros, avalia o corpo e aplica os `EXCEPT` pendentes.
//!
//! Derivado de `tlc2/value/impl/FcnLambdaValue.java (apply, toFcnRcd)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_value::error::{fail, VResult};
use tla_value::{Value, ValueExcept};

use super::fcn_lambda::FcnLambdaValue;
use crate::context::Context;
use crate::obj::Obj;

impl FcnLambdaValue {
    /// O contexto do corpo para o argumento `args`: confere o domínio e liga os parâmetros.
    /// `None` é o `null` do original (a tupla não tem o tamanho dos parâmetros).
    pub(super) fn bind_args(
        &self,
        me: &Value,
        args: &Value,
        applying: bool,
    ) -> VResult<Option<Context>> {
        let mut c1 = self.body_con(Some(me));
        let formals = &self.params.formals;
        let domains = &self.params.domains;
        let is_tuples = &self.params.is_tuples;
        if self.params.length() == 1 {
            if !domains[0].member(args)? {
                if !applying {
                    return Ok(None);
                }
                return fail(format!(
                    "In applying the function\n{},\nthe first argument is:\n{}\nwhich is not in its domain.\n",
                    self.text(me)?,
                    args.ppr()?
                ));
            }
            if is_tuples[0] {
                let ids = &formals[0];
                let Some(Value::Tuple(arg)) = args.to_tuple()? else {
                    return fail(format!(
                        "In applying the function\n{},\nthe first argument is:\n{}\nwhich does not match its formal parameter.\n",
                        self.text(me)?,
                        args.ppr()?
                    ));
                };
                if arg.elems.len() != ids.len() {
                    return Ok(None);
                }
                for (id, elem) in ids.iter().zip(&arg.elems) {
                    c1 = c1.cons(*id, Obj::Value(elem.clone()));
                }
            } else {
                c1 = c1.cons(formals[0][0], Obj::Value(args.clone()));
            }
        } else {
            let Some(Value::Tuple(tv)) = args.to_tuple()? else {
                return fail(format!(
                    "In applying the function\n{},\nthe argument list is:\n{}\nwhich does not match its formal parameter.\n",
                    self.text(me)?,
                    args.ppr()?
                ));
            };
            let elems = &tv.elems;
            let mut argn = 0;
            for (i, ids) in formals.iter().enumerate() {
                let domain = &domains[i];
                if is_tuples[i] {
                    let member = domain.member(&elems[argn])?;
                    if !member {
                        if !applying {
                            return Ok(None);
                        }
                        return fail(format!(
                            "In applying the function\n{},\nthe argument number {} is:\n{}\nwhich is not in its domain.\n",
                            self.text(me)?,
                            argn + 1,
                            elems[argn].ppr()?
                        ));
                    }
                    let current = elems[argn].clone();
                    argn += 1;
                    let Some(Value::Tuple(tv1)) = current.to_tuple()? else {
                        if applying {
                            return fail(format!(
                                "In applying the function\n{},\nthe argument number {} is:\n{}\nwhich does not match its formal parameter.\n",
                                self.text(me)?,
                                argn,
                                current.ppr()?
                            ));
                        }
                        return fail(format!(
                            "In applying the function\n{},\nthe argument number {} is:\n{}\nwhich does not match its formal parameter.\n",
                            self.text(me)?,
                            argn,
                            elems[argn - 1].ppr()?
                        ));
                    };
                    if tv1.elems.len() != ids.len() {
                        if applying {
                            return fail(format!(
                                "In applying the function\n{},\nthe argument number {} is:\n{}\nwhich does not match its formal parameter.\n",
                                self.text(me)?,
                                argn,
                                elems[argn - 1].ppr()?
                            ));
                        }
                        return Ok(None);
                    }
                    for (id, elem) in ids.iter().zip(&tv1.elems) {
                        c1 = c1.cons(*id, Obj::Value(elem.clone()));
                    }
                } else {
                    for id in ids {
                        let member = domain.member(&elems[argn])?;
                        if !member {
                            if !applying {
                                return Ok(None);
                            }
                            return fail(format!(
                                "In applying the function\n{},\nthe argument number {} is:\n{}\nwhich is not in its domain.\n",
                                self.text(me)?,
                                argn + 1,
                                elems[argn].ppr()?
                            ));
                        }
                        c1 = c1.cons(*id, Obj::Value(elems[argn].clone()));
                        argn += 1;
                    }
                }
            }
        }
        Ok(Some(c1))
    }

    /// Procura nos `EXCEPT` guardados o valor que vale para `arg`, do último ao primeiro: o valor
    /// final, e a lista dos que ainda têm caminho a percorrer.
    pub(super) fn find_excepts(&self, arg: &Value) -> VResult<(Option<Value>, Vec<ValueExcept>)> {
        let mut pending: Vec<ValueExcept> = Vec::new();
        let Some(excepts) = &self.excepts else {
            return Ok((None, pending));
        };
        for ex in excepts.iter().rev() {
            if ex.current().equals(arg)? {
                if ex.is_last() {
                    return Ok((Some(ex.value.clone()), pending));
                }
                pending.push(ex.with_index(ex.index() + 1));
            }
        }
        Ok((None, pending))
    }

    pub(super) fn finish_excepts(res: Value, pending: Vec<ValueExcept>) -> VResult<Value> {
        if pending.is_empty() {
            return Ok(res);
        }
        let mut ordered = pending;
        ordered.reverse();
        res.take_excepts(&ordered)
    }

    /// `apply(args, control)`.
    pub(super) fn apply_arg(&self, me: &Value, args: &Value, control: i32) -> VResult<Value> {
        if let Some(rcd) = self.cached_rcd() {
            return rcd.apply_with(args, control);
        }
        let (found, pending) = self.find_excepts(args)?;
        let res = match found {
            Some(res) => res,
            None => match self.bind_args(me, args, true)? {
                Some(c1) => {
                    self.tool
                        .eval(self.body, &c1, &self.state, self.pstate.as_ref(), control)?
                }
                None => return Ok(Value::Null),
            },
        };
        Self::finish_excepts(res, pending)
    }

    /// `toFcnRcd()`: a função enumerada, calculada uma vez.
    pub(super) fn to_fcn_rcd_value(&self) -> VResult<Value> {
        if let Some(rcd) = self.cached_rcd() {
            return Ok(rcd);
        }
        let size = self.params.size(&self.tool)? as usize;
        let formals = &self.params.formals;
        let is_tuples = &self.params.is_tuples;
        let mut domain = Vec::with_capacity(size);
        let mut values = Vec::with_capacity(size);
        let mut elements = self.params.elements()?;
        let base = self.body_con(None);
        while let Some(arg) = elements.next_element()? {
            domain.push(arg.clone());
            let mut c1 = base.clone();
            if self.params.length() == 1 {
                if is_tuples[0] {
                    let Value::Tuple(tuple) = &arg else {
                        panic!("ClassCastException: o argumento não é uma tupla");
                    };
                    for (id, elem) in formals[0].iter().zip(&tuple.elems) {
                        c1 = c1.cons(*id, Obj::Value(elem.clone()));
                    }
                } else {
                    c1 = c1.cons(formals[0][0], Obj::Value(arg.clone()));
                }
            } else {
                let Value::Tuple(list) = &arg else {
                    panic!("ClassCastException: o argumento não é uma tupla");
                };
                let mut argn = 0;
                for (i, ids) in formals.iter().enumerate() {
                    if is_tuples[i] {
                        let Value::Tuple(avals) = &list.elems[argn] else {
                            panic!("ClassCastException: o argumento não é uma tupla");
                        };
                        argn += 1;
                        for (id, elem) in ids.iter().zip(&avals.elems) {
                            c1 = c1.cons(*id, Obj::Value(elem.clone()));
                        }
                    } else {
                        for id in ids {
                            c1 = c1.cons(*id, Obj::Value(list.elems[argn].clone()));
                            argn += 1;
                        }
                    }
                }
            }
            values.push(self.tool.eval(
                self.body,
                &c1,
                &self.state,
                self.pstate.as_ref(),
                self.control(),
            )?);
        }
        let mut rcd = Value::fcn(domain, values, false);
        *crate::lock::lock(&self.fcn_rcd) = Some(rcd.clone());
        if let Some(excepts) = &self.excepts {
            rcd = rcd.take_excepts(excepts)?;
            *crate::lock::lock(&self.fcn_rcd) = Some(rcd.clone());
        }
        Ok(rcd)
    }
}
