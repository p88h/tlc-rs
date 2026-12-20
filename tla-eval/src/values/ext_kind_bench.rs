use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::{kind, ExtKind, ExtValue, Fp64, Value};

use crate::context::Context;
use crate::spec::{construct, SpecSource};
use crate::values::{LazyValue, MethodValue, OpRcdValue};

const CALLS: usize = 10_000_000;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn native(_args: &[Value]) -> VResult<Value> {
    Ok(Value::Int(0))
}

fn mixed_values() -> Vec<Value> {
    let _gate = tla_intern::exclusive();
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-extkind-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("ExtKind.tla"),
        "---- MODULE ExtKind ----\nVARIABLE x\nInit == x = 0\nNext == x' = x\n====\n",
    )
    .expect("write spec");
    let source = SpecSource {
        spec_dir: dir.clone(),
        root_name: "ExtKind".to_string(),
        config_text: "INIT Init\nNEXT Next\n".to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    let _ = std::fs::remove_dir_all(&dir);
    vec![
        LazyValue::new(&tool, Nid(0), Context::empty(), true),
        MethodValue::new(
            native,
            "public static IntValue Naturals.Plus(IntValue,IntValue)",
            0,
        ),
        OpRcdValue::new(),
        Value::Int(7),
        Value::set(vec![Value::Int(1)], true),
        LazyValue::new(&tool, Nid(0), Context::empty(), false),
        MethodValue::new(
            native,
            "public static IntValue Naturals.Minus(IntValue,IntValue)",
            0,
        ),
        Value::Bool(true),
    ]
}

#[test]
#[ignore]
fn ext_kind_of_micro_benchmark() {
    let values = mixed_values();
    let mask = values.len() - 1;
    let mut hits = 0usize;
    let started = Instant::now();
    for index in 0..CALLS {
        let value = black_box(&values[index & mask]);
        if index & 1 == 0 {
            hits += usize::from(LazyValue::of(value).is_some());
        } else {
            hits += usize::from(MethodValue::of(value).is_some());
        }
    }
    let elapsed = started.elapsed();
    assert_eq!(hits, CALLS / 4);
    println!(
        "ext_kind_of: calls={CALLS} total_ms={:.1} ns_per_call={:.3}",
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e9 / CALLS as f64
    );
}

#[test]
fn each_ext_cell_holds_the_kind_constant_of_its_type() {
    let values = mixed_values();
    let cell = |index: usize| match &values[index] {
        Value::Ext(cell) => cell,
        other => panic!("not an Ext value: {other:?}"),
    };
    let (lazy, method, rcd) = (cell(0), cell(1), cell(2));
    assert_eq!(lazy.kind(), <LazyValue as ExtKind>::KIND);
    assert_eq!(method.kind(), <MethodValue as ExtKind>::KIND);
    assert_eq!(rcd.kind(), <OpRcdValue as ExtKind>::KIND);
    assert_eq!(lazy.kind(), tla_value::kind::LAZYVALUE);
    assert_eq!(method.kind(), tla_value::kind::METHODVALUE);
    assert_eq!(rcd.kind(), tla_value::kind::OPRCDVALUE);
    assert!(lazy.cast::<LazyValue>().is_some());
    assert!(lazy.cast::<MethodValue>().is_none());
    assert!(method.cast::<MethodValue>().is_some());
    assert!(method.cast::<LazyValue>().is_none());
    assert!(rcd.cast::<OpRcdValue>().is_some());
    assert!(rcd.cast::<MethodValue>().is_none());
    for value in &values {
        if let Value::Ext(cell) = value {
            let object: &dyn ExtValue = &***cell;
            assert_eq!(cell.kind(), object.kind());
            assert_eq!(cell.is_op_value(), object.is_op_value());
            assert_eq!(cell.is_op_value(), kind::is_op_kind(cell.kind()));
            assert_eq!(cell.is_op_value(), value.is_op_value());
        }
    }
    assert!(method.is_op_value() && rcd.is_op_value());
    assert!(!lazy.is_op_value());
}
