//! O módulo `TLC`: impressão, asserção, conversão em cadeia, construção e combinação de funções, ordenação de sequências, permutações e avaliação ansiosa.
//!
//! Derivado de `tlc2/module/TLC.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::{ec, sink};
use tla_value::error::VResult;
use tla_value::Value;

use super::support::{eval_error, npe, ppr};
use crate::opcode::eval_control;

/// `TLC.Print(v1, v2)`: escreve `v1  v2` na saída e devolve `v2`.
pub fn print(args: &[Value]) -> VResult<Value> {
    super::mark_impure();
    let (v1, v2) = (&args[0], &args[1]);
    let v1c = v1.deep_copy()?;
    let v2c = v2.deep_copy()?;
    v1c.deep_normalize()?;
    v2c.deep_normalize()?;
    let shown = format!(
        "{}  {}",
        tla_value::ppr(&v1c.to_string_unchecked()?),
        tla_value::ppr(&v2c.to_string_unchecked()?)
    );
    sink::user_println(&shown);
    Ok(v2.clone())
}

/// `TLC.PrintT(v)`: escreve `v` na saída e devolve `TRUE`.
pub fn print_t(args: &[Value]) -> VResult<Value> {
    super::mark_impure();
    let v1c = args[0].deep_copy()?;
    v1c.deep_normalize()?;
    sink::user_println(&tla_value::ppr(&v1c.to_string_unchecked()?));
    Ok(Value::Bool(true))
}

/// `TLC.ToString(v)`: a cadeia com a representação de `v`.
pub fn to_string(args: &[Value]) -> VResult<Value> {
    Ok(Value::string(&args[0].to_string_unchecked()?))
}

/// `TLC.Assert(v1, v2)`: `v1` se é `TRUE`; senão um erro com `v2` como mensagem.
pub fn assert(args: &[Value]) -> VResult<Value> {
    if let Value::Bool(true) = &args[0] {
        return Ok(args[0].clone());
    }
    Err(eval_error(ec::TLC_VALUE_ASSERT_FAILED, &[&ppr(&args[1])?]))
}

/// `TLC.JavaTime()`: o relógio, sem o bit de sinal.
pub fn java_time(_args: &[Value]) -> VResult<Value> {
    super::mark_impure();
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0);
    Ok(Value::Int((millis as i32) & 0x7FFF_FFFF))
}

// `TLC.startTime`: a hora em que a classe foi carregada, de onde `TLCGet("duration")` conta.
thread_local! {
    static START: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// O inicializador estático guarda a hora de carga da classe.
pub(super) fn record_start_time() {
    START.with(|start| start.set(Some(std::time::Instant::now())));
}

/// `Math.toIntExact(total)`: um total que não cabe em 32 bits é `ArithmeticException`, e o jar o
/// converte em `TLC_MODULE_OVERFLOW`.
fn to_int_exact(total: i64) -> VResult<Value> {
    match i32::try_from(total) {
        Ok(int) => Ok(Value::Int(int)),
        Err(_) => Err(eval_error(ec::TLC_MODULE_OVERFLOW, &[&total.to_string()])),
    }
}

/// `TLCGet(v)`. Com o verificador de modelos (`TLCGlobals.mainChecker`) um índice lê o valor local
/// do worker e os nomes `diameter`, `distinct`, `queue` e `level` leem o estado da busca;
/// sem ele o jar não tem de onde ler: um índice lê o simulador, que não existe
/// (`NullPointerException`), e só `duration` tem valor.
pub fn tlc_get(args: &[Value]) -> VResult<Value> {
    super::mark_impure();
    let vidx = &args[0];
    let counts = super::counts();
    match vidx {
        Value::Int(idx) if *idx >= 0 => match counts {
            Some(_) => match super::local_value(*idx as usize) {
                Some(value) => Ok(value),
                None => Err(eval_error(ec::TLC_MODULE_TLCGET_UNDEFINED, &[&idx.to_string()])),
            },
            None => npe("Cannot invoke \"tlc2.tool.Simulator.getLocalValue(int)\" because \"tlc2.TLCGlobals.simulator\" is null"),
        },
        Value::Str(tok) => {
            let name = tla_intern::text_of(*tok).map(|text| text.to_string()).unwrap_or_default();
            if name == "duration" {
                let seconds = START.with(|start| start.get().map(|at| at.elapsed().as_secs()).unwrap_or(0));
                return Ok(Value::Int(seconds.min(i32::MAX as u64) as i32));
            }
            let Some(counts) = counts else {
                return Err(eval_error(ec::TLC_MODULE_TLCGET_UNDEFINED, &[&name]));
            };
            match name.as_str() {
                "diameter" => to_int_exact(counts.diameter),
                "distinct" => to_int_exact(counts.distinct),
                "queue" => to_int_exact(counts.queue),
                // Fora de uma expansão (os estados iniciais) o nível é 0, por definição.
                "level" => Ok(Value::Int(super::current_level().map_or(0, |level| level as i32))),
                "stats" => {
                    let seconds = START.with(|start| start.get().map(|at| at.elapsed().as_secs()).unwrap_or(0));
                    let names = ["queue", "distinct", "initial", "generated", "diameter", "duration", "worker"]
                        .iter()
                        .map(|name| tla_intern::intern(name))
                        .collect();
                    let values = vec![
                        to_int_exact(counts.queue)?,
                        to_int_exact(counts.distinct)?,
                        to_int_exact(counts.initial)?,
                        to_int_exact(counts.generated)?,
                        to_int_exact(counts.diameter)?,
                        Value::Int(seconds.min(i32::MAX as u64) as i32),
                        Value::Int(0),
                    ];
                    Ok(Value::record(names, values, false))
                }
                _ => Err(eval_error(ec::TLC_MODULE_TLCGET_UNDEFINED, &[&name])),
            }
        }
        _ => Err(eval_error(
            ec::TLC_MODULE_ONE_ARGUMENT_ERROR,
            &["TLCGet", "nonnegative integer", &ppr(vidx)?],
        )),
    }
}

/// `TLCSet(v, val)`. Com o verificador de modelos um índice grava o valor local do worker e
/// `exit` pede a parada da busca; sem ele o jar cai no simulador ou no verificador, que não
/// existem (`NullPointerException`).
pub fn tlc_set(args: &[Value]) -> VResult<Value> {
    super::mark_impure();
    let (vidx, val) = (&args[0], &args[1]);
    let installed = super::checker_installed();
    match vidx {
        Value::Int(idx) if *idx >= 0 => {
            if installed {
                super::set_local_value(*idx as usize, val.clone());
                return Ok(Value::Bool(true));
            }
            npe(
                "Cannot invoke \"tlc2.tool.Simulator.setAllValues(int, tlc2.value.IValue)\" because \"tlc2.TLCGlobals.simulator\" is null",
            )
        }
        Value::Str(tok) => {
            let name = tla_intern::text_of(*tok)
                .map(|text| text.to_string())
                .unwrap_or_default();
            if name == "exit" {
                if matches!(val, Value::Bool(true)) {
                    if installed {
                        super::request_stop();
                    } else {
                        npe("Cannot invoke \"tlc2.tool.AbstractChecker.stop()\" because \"tlc2.TLCGlobals.mainChecker\" is null");
                    }
                }
                return Ok(Value::Bool(true));
            }
            if name == "pause" {
                return Ok(Value::Bool(true));
            }
            Err(set_argument_error(vidx)?)
        }
        _ => Err(set_argument_error(vidx)?),
    }
}

fn set_argument_error(vidx: &Value) -> VResult<tla_value::ValueError> {
    Ok(eval_error(
        ec::TLC_MODULE_ARGUMENT_ERROR,
        &["first", "TLCSet", "nonnegative integer", &ppr(vidx)?],
    ))
}

/// `TLC.Any()`.
pub fn any(args: &[Value]) -> VResult<Value> {
    super::strings::any(args)
}

/// `TLC.TLCEval(v)`: o conjunto enumerado ou a função enumerada em que `v` se converte, ou `v`.
pub fn tlc_eval(args: &[Value]) -> VResult<Value> {
    let val = &args[0];
    if let Some(converted) = val.to_set_enum()? {
        return Ok(converted);
    }
    if let Some(converted) = val.to_fcn_rcd()? {
        return Ok(converted);
    }
    Ok(val.clone())
}

/// `TLC.SortSeq(s, cmp)`: ordenação por inserção com o operador de comparação.
pub fn sort_seq(args: &[Value]) -> VResult<Value> {
    let (s, cmp) = (&args[0], &args[1]);
    let Some(elems) = super::sequences::elements(s)? else {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["first", "SortSeq", "natural number", &ppr(s)?],
        ));
    };
    if !cmp.is_applicable() {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "SortSeq", "function", &ppr(cmp)?],
        ));
    }
    if elems.is_empty() {
        return Ok(s.to_tuple()?.expect("já é tupla"));
    }
    let mut sorted: Vec<Value> = vec![elems[0].clone()];
    for elem in elems.iter().skip(1) {
        let mut j = sorted.len();
        sorted.push(elem.clone());
        let mut pair = [elem.clone(), sorted[j - 1].clone()];
        while compare(cmp, &pair)? {
            sorted[j] = sorted[j - 1].clone();
            j -= 1;
            if j == 0 {
                break;
            }
            pair[1] = sorted[j - 1].clone();
        }
        sorted[j] = pair[0].clone();
    }
    Ok(Value::tuple(sorted))
}

fn compare(cmp: &Value, args: &[Value; 2]) -> VResult<bool> {
    match cmp.apply_args_with(args, eval_control::CLEAR)? {
        Value::Bool(flag) => Ok(flag),
        other => Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "SortSeq", "boolean function", &ppr(&other)?],
        )),
    }
}

/// `TLC.RandomElement(val)`.
pub fn random_element(args: &[Value]) -> VResult<Value> {
    super::random::random_element_of(&args[0])
}
