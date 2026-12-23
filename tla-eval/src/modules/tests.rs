//! Os testes das funções nativas dos módulos: os resultados e os erros que o jar produz (medidos com `ModuleProbe` e com chamadas diretas às classes de `tlc2.module`), e o embrulho de erro de `MethodValue`.

use tla_msg::{ec, sink};
use tla_value::error::ErrorClass;
use tla_value::{Value, ValueError};

use super::{bags, finite_sets, integers, naturals, random, sequences, tlc, tlc_fcn};
use crate::opcode::eval_control;
use crate::values::MethodValue;

fn int(value: i32) -> Value {
    Value::Int(value)
}

fn ints(values: &[i32]) -> Value {
    Value::tuple(values.iter().copied().map(Value::Int).collect())
}

fn text(value: &Value) -> String {
    value.text().expect("imprimir")
}

fn error_of(result: Result<Value, ValueError>) -> ValueError {
    result.expect_err("era para falhar")
}

#[test]
fn addition_and_multiplication_report_overflow_like_the_jar() {
    assert_eq!(naturals::plus(&[int(2), int(3)]).unwrap().to_text(), "5");
    let error = error_of(naturals::plus(&[int(i32::MAX), int(1)]));
    assert_eq!(
        (error.class, error.code),
        (ErrorClass::Eval, ec::TLC_MODULE_OVERFLOW)
    );
    assert_eq!(error.message, "Overflow when computing 2147483647+1");
    let error = error_of(naturals::times(&[int(65536), int(65536)]));
    assert_eq!(error.message, "Overflow when computing 65536*65536");
}

#[test]
fn division_rounds_toward_minus_infinity_and_rejects_zero() {
    assert_eq!(
        naturals::divide(&[int(-7), int(2)]).unwrap().to_text(),
        "-4"
    );
    assert_eq!(
        integers::divide(&[int(-7), int(2)]).unwrap().to_text(),
        "-4"
    );
    assert_eq!(
        integers::divide(&[int(7), int(-2)]).unwrap().to_text(),
        "-4"
    );
    assert_eq!(
        naturals::divide(&[int(-1), int(2)]).unwrap().to_text(),
        "-1"
    );
    assert_eq!(
        integers::divide(&[int(-1), int(2)]).unwrap().to_text(),
        "-1"
    );
    assert_eq!(
        naturals::divide(&[int(1), int(-2)]).unwrap().to_text(),
        "-1"
    );
    assert_eq!(
        integers::divide(&[int(1), int(-2)]).unwrap().to_text(),
        "-1"
    );
    assert_eq!(
        naturals::divide(&[int(-2), int(3)]).unwrap().to_text(),
        "-1"
    );
    assert_eq!(
        integers::divide(&[int(2), int(-3)]).unwrap().to_text(),
        "-1"
    );
    assert_eq!(integers::divide(&[int(0), int(-2)]).unwrap().to_text(), "0");
    assert_eq!(
        error_of(integers::divide(&[int(1), int(0)])).code,
        ec::TLC_MODULE_DIVISION_BY_ZERO
    );
    let nat_overflow = error_of(naturals::divide(&[int(i32::MIN), int(-1)]));
    assert_eq!(
        nat_overflow.message,
        "Overflow when computing -2147483648 \\div -1"
    );
    let error = error_of(integers::divide(&[int(i32::MIN), int(-1)]));
    assert_eq!(
        error.message,
        "Overflow when computing -2147483648 \\div -1"
    );
}

#[test]
fn modulo_and_power_follow_the_module_rules() {
    assert_eq!(naturals::modulo(&[int(-7), int(3)]).unwrap().to_text(), "2");
    let error = error_of(naturals::modulo(&[int(5), int(0)]));
    assert_eq!(error.code, ec::TLC_MODULE_ARGUMENT_ERROR);
    assert_eq!(
        naturals::expt(&[int(2), int(10)]).unwrap().to_text(),
        "1024"
    );
    assert_eq!(naturals::expt(&[int(5), int(0)]).unwrap().to_text(), "1");
    assert_eq!(
        error_of(naturals::expt(&[int(0), int(0)])).code,
        ec::TLC_MODULE_NULL_POWER_NULL
    );
    assert_eq!(
        error_of(naturals::expt(&[int(10), int(10)])).code,
        ec::TLC_MODULE_OVERFLOW
    );
}

#[test]
fn comparison_arguments_must_be_integers() {
    assert_eq!(naturals::lt(&[int(1), int(2)]).unwrap().to_text(), "TRUE");
    let error = error_of(naturals::lt(&[Value::string("a"), int(2)]));
    assert_eq!(error.code, ec::TLC_MODULE_ARGUMENT_ERROR_AN);
    assert!(
        error.message.contains("first argument of < should"),
        "{}",
        error.message
    );
    // o texto de `>=` de Naturals mostra `>` (o original copiou o de GT)
    let naturals_error = error_of(naturals::geq(&[Value::string("a"), int(2)]));
    let integers_error = error_of(integers::geq(&[Value::string("a"), int(2)]));
    assert!(
        naturals_error.message.contains("argument of > should"),
        "{}",
        naturals_error.message
    );
    assert!(
        integers_error.message.contains("argument of >= should"),
        "{}",
        integers_error.message
    );
}

#[test]
fn sequences_work_on_tuples_and_on_strings() {
    let s = ints(&[10, 20, 30]);
    assert_eq!(
        sequences::len(std::slice::from_ref(&s)).unwrap().to_text(),
        "3"
    );
    assert_eq!(
        sequences::head(std::slice::from_ref(&s)).unwrap().to_text(),
        "10"
    );
    assert_eq!(
        text(&sequences::tail(std::slice::from_ref(&s)).unwrap()),
        "<<20, 30>>"
    );
    assert_eq!(
        text(&sequences::append(&[s.clone(), int(40)]).unwrap()),
        "<<10, 20, 30, 40>>"
    );
    assert_eq!(
        text(&sequences::sub_seq(&[s, int(2), int(3)]).unwrap()),
        "<<20, 30>>"
    );
    let word = Value::string("héllo");
    assert_eq!(
        sequences::len(std::slice::from_ref(&word))
            .unwrap()
            .to_text(),
        "5"
    );
    assert_eq!(
        text(&sequences::head(std::slice::from_ref(&word)).unwrap()),
        "\"h\""
    );
    assert_eq!(text(&sequences::tail(&[word]).unwrap()), "\"éllo\"");
    let error = error_of(sequences::head(&[ints(&[])]));
    assert_eq!(
        error.message,
        "Attempted to apply Head to the empty sequence."
    );
}

#[test]
fn cardinality_needs_an_enumerable_set() {
    let interval = Value::interval(1, 4);
    assert_eq!(
        finite_sets::cardinality(std::slice::from_ref(&interval))
            .unwrap()
            .to_text(),
        "4"
    );
    assert_eq!(
        finite_sets::is_finite_set(&[interval]).unwrap().to_text(),
        "TRUE"
    );
    let nat = naturals::nat(&[]).unwrap();
    assert_eq!(
        finite_sets::is_finite_set(std::slice::from_ref(&nat))
            .unwrap()
            .to_text(),
        "FALSE"
    );
    assert_eq!(
        error_of(finite_sets::cardinality(&[nat])).code,
        ec::TLC_MODULE_COMPUTING_CARDINALITY
    );
}

#[test]
fn print_writes_both_values_and_returns_the_second() {
    sink::reset();
    let shown = tlc::print(&[Value::string("a"), int(7)]).unwrap();
    assert_eq!(shown.to_text(), "7");
    let printed = tlc::print_t(&[Value::set(vec![int(2), int(1), int(2)], false)]).unwrap();
    assert_eq!(printed.to_text(), "TRUE");
    assert_eq!(
        sink::take(),
        vec!["\"a\"  7".to_string(), "{1, 2}".to_string()]
    );
}

#[test]
fn permutations_enumerate_all_bijections_in_the_jar_order() {
    let set = Value::set(vec![int(1), int(2), int(3)], false);
    let perms = tlc_fcn::permutations(&[set]).unwrap();
    assert_eq!(perms.size().unwrap(), 6);
    let Value::Set(perms) = perms else {
        panic!("conjunto")
    };
    let first = text(&perms.raw_at(0));
    let last = text(&perms.raw_at(5));
    // uma função com domínio 1..3 se imprime como tupla
    assert_eq!(first, "<<1, 2, 3>>");
    assert_eq!(last, "<<3, 2, 1>>");
}

#[test]
fn bags_add_counts_and_reject_non_bags() {
    let b1 = Value::fcn(vec![int(1), int(2)], vec![int(1), int(2)], true);
    let b2 = Value::fcn(vec![int(2), int(3)], vec![int(1), int(1)], true);
    let sum = bags::bag_cup(&[b1.clone(), b2]).unwrap();
    assert_eq!(
        bags::bag_cardinality(std::slice::from_ref(&sum))
            .unwrap()
            .to_text(),
        "5"
    );
    assert_eq!(bags::copies_in(&[int(2), sum]).unwrap().to_text(), "3");
    assert_eq!(bags::is_a_bag(&[b1]).unwrap().to_text(), "TRUE");
    assert_eq!(bags::is_a_bag(&[int(3)]).unwrap().to_text(), "FALSE");
}

#[test]
fn java_util_random_is_reproduced_for_seed_one() {
    // A sequência que `new java.util.Random(1)` devolve, medida no jar.
    let mut generator = random::JavaRandom::new(1);
    assert_eq!(generator.next_int(), -1_155_869_325);
    let small: Vec<i32> = (0..6).map(|_| generator.next_int_bound(10)).collect();
    assert_eq!(small, [8, 7, 3, 4, 4, 4]);
    let big: Vec<i32> = (0..3)
        .map(|_| generator.next_int_bound(1_000_000))
        .collect();
    assert_eq!(big, [906_606, 239_978, 301_748]);
    assert_eq!(generator.next_int_bound(64), 0);
    assert_eq!(generator.next_double(), 0.152_736_201_341_521_77);
    assert_eq!(generator.next_double(), 0.159_578_054_247_280_78);
}

#[test]
fn a_wrong_argument_type_is_wrapped_like_method_value_apply_does() {
    let plus = MethodValue::new(
        naturals::plus,
        "public static IntValue Naturals.Plus(IntValue,IntValue)",
        0,
    );
    let error = plus
        .apply_args_with(&[Value::string("a"), int(1)], eval_control::CLEAR)
        .expect_err("tipo errado");
    assert_eq!(
        (error.class, error.code),
        (
            ErrorClass::TlcRuntime,
            ec::TLC_MODULE_VALUE_JAVA_METHOD_OVERRIDE
        )
    );
    assert!(
        error
            .message
            .contains("Cannot cast tlc2.value.impl.StringValue to tlc2.value.impl.IntValue"),
        "{}",
        error.message
    );
    // um erro de avaliação da própria função passa como está
    let overflow = plus
        .apply_args_with(&[int(i32::MAX), int(1)], eval_control::CLEAR)
        .unwrap_err();
    assert_eq!(overflow.class, ErrorClass::Eval);
}

#[test]
fn select_seq_accepts_method_value_and_rejects_non_operator() {
    fn always_true(args: &[Value]) -> tla_value::error::VResult<Value> {
        assert_eq!(args.len(), 1);
        Ok(Value::Bool(true))
    }
    let method = MethodValue::new(
        always_true,
        "public static BoolValue Test.AlwaysTrue(Value)",
        0,
    );
    let seq = ints(&[1, 2]);
    let selected = sequences::select_seq(&[seq.clone(), method]).expect("method value accepted");
    assert_eq!(text(&selected), text(&seq));
    let error = error_of(sequences::select_seq(&[seq, int(1)]));
    assert_eq!(error.code, ec::TLC_MODULE_ARGUMENT_ERROR);
}

#[test]
fn a_random_context_draws_apart_from_the_caller_and_continues_between_runs() {
    let set = Value::set((0..1000).map(Value::Int).collect(), true);
    let draw = || random::random_element_of(&set).expect("draw").to_text();
    random::set_random_seed(5);
    let alone: Vec<String> = (0..3).map(|_| draw()).collect();
    random::set_random_seed(5);
    let mut caller = vec![draw()];
    let mut context =
        random::RandomContext::worker_for(Some((random::StateId::from_flat(1), 77, 1)));
    let mut inside: Vec<String> = context.run(|| (0..2).map(|_| draw()).collect());
    inside.push(context.run(draw));
    caller.extend((0..2).map(|_| draw()));
    assert_eq!(caller, alone);
    let mut again = random::RandomContext::worker_for(Some((random::StateId::from_flat(1), 77, 1)));
    let replay: Vec<String> = again.run(|| (0..3).map(|_| draw()).collect());
    assert_eq!(replay, inside);
    assert_ne!(inside, alone);
}

#[test]
fn a_saved_checker_view_keeps_locals_and_the_stop_request() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let stops = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&stops);
    super::install_checker();
    super::install_stop_provider(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    super::set_local_value(0, Value::Int(1));
    super::with_saved_checker_view(|| {
        super::set_local_value(0, Value::Int(2));
        super::set_local_value(3, Value::Int(5));
        super::request_stop();
        assert!(matches!(super::local_value(0), Some(Value::Int(2))));
    });
    assert!(matches!(super::local_value(0), Some(Value::Int(1))));
    assert!(super::local_value(3).is_none());
    assert!(!super::stop_requested());
    assert_eq!(stops.load(Ordering::SeqCst), 0);
    super::request_stop();
    assert_eq!(stops.load(Ordering::SeqCst), 1);
    super::remove_checker();
}
