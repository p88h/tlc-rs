use super::*;
use std::hint::black_box;
use std::time::Instant;
use tla_value::Value;

fn int(context: &Context, name: u32) -> Option<i32> {
    match context.lookup(Nid(name)) {
        Some(Obj::Value(Value::Int(value))) => Some(value),
        _ => None,
    }
}

fn int_cutoff(context: &Context, name: u32) -> Option<i32> {
    match context.lookup_cutoff(Nid(name), true) {
        Some(Obj::Value(Value::Int(value))) => Some(value),
        _ => None,
    }
}

#[test]
fn empty_context_finds_nothing() {
    assert!(Context::empty().lookup(Nid(1)).is_none());
    assert!(Context::empty().lookup_cutoff(Nid(1), true).is_none());
}

#[test]
fn cons_shadows_an_earlier_binding_and_keeps_the_original_intact() {
    let first = Context::empty().cons(Nid(1), Obj::Value(Value::Int(10)));
    let second = first
        .cons(Nid(2), Obj::Value(Value::Int(20)))
        .cons(Nid(1), Obj::Value(Value::Int(30)));
    assert_eq!(int(&first, 1), Some(10));
    assert_eq!(int(&first, 2), None);
    assert_eq!(int(&second, 1), Some(30));
    assert_eq!(int(&second, 2), Some(20));
}

#[test]
fn branch_stops_a_cutoff_lookup_and_is_transparent_without_cutoff() {
    let before = Context::empty().cons(Nid(1), Obj::Value(Value::Int(10)));
    let branched = Context::branch(&before).cons(Nid(2), Obj::Value(Value::Int(20)));
    assert_eq!(int(&branched, 1), Some(10));
    assert_eq!(int_cutoff(&branched, 1), None);
    assert_eq!(int_cutoff(&branched, 2), Some(20));
}

#[test]
fn rebind_top_preserves_captured_snapshots_when_shared() {
    let base = Context::empty();
    let mut loop_ctx = base.cons(Nid(1), Obj::Value(Value::Int(1)));
    let captured = loop_ctx.clone();
    loop_ctx.rebind_top(Nid(1), Obj::Value(Value::Int(2)), &base);
    assert_eq!(int(&captured, 1), Some(1));
    assert_eq!(int(&loop_ctx, 1), Some(2));
    loop_ctx.rebind_top(Nid(1), Obj::Value(Value::Int(3)), &base);
    assert_eq!(int(&loop_ctx, 1), Some(3));
}

fn obj(value: i32) -> Obj {
    Obj::Value(Value::Int(value))
}

fn links(context: &Context) -> Vec<(Option<Nid>, Option<i32>, u64)> {
    let mut out = Vec::new();
    let mut cur = context;
    while let Some(link) = &cur.0 {
        let value = match &link.value {
            Some(Obj::Value(Value::Int(value))) => Some(*value),
            Some(_) => Some(i32::MIN),
            None => None,
        };
        out.push((link.name, value, link.mask));
        cur = &link.next;
    }
    out
}

fn build_cons(base: &Context, count: u32) -> Context {
    let mut c1 = base.clone();
    for i in 0..count {
        c1 = c1.cons(Nid(i), obj(i as i32));
    }
    c1
}

fn build_push(base: &Context, count: u32) -> Context {
    let mut c1 = base.clone();
    for i in 0..count {
        c1.push(Nid(i), obj(i as i32));
    }
    c1
}

#[test]
fn push_builds_the_same_chain_as_cons() {
    let root = Context::empty().cons(Nid(70), obj(7));
    let base = Context::branch(&root).cons(Nid(80), obj(8));
    let names = [3u32, 900, 3, 64, 1 << 20];
    let mut with_cons = base.clone();
    let mut with_push = base.clone();
    for (i, name) in names.iter().enumerate() {
        with_cons = with_cons.cons(Nid(*name), obj(i as i32));
        with_push.push(Nid(*name), obj(i as i32));
    }
    assert_eq!(links(&with_cons), links(&with_push));
    assert_eq!(with_cons.raw_mask(), with_push.raw_mask());
    for name in [3u32, 900, 64, 1 << 20, 70, 80, 5] {
        assert_eq!(int(&with_cons, name), int(&with_push, name));
        assert_eq!(int_cutoff(&with_cons, name), int_cutoff(&with_push, name));
        assert_eq!(with_cons.may_bind(Nid(name)), with_push.may_bind(Nid(name)));
    }
    assert_eq!(int(&with_push, 3), Some(2));
    assert_eq!(int(&with_push, 70), Some(7));
    assert_eq!(int_cutoff(&with_push, 70), None);
    assert_eq!(int_cutoff(&with_push, 80), Some(8));
}

#[test]
fn push_on_an_empty_context_matches_cons() {
    let mut pushed = Context::empty();
    pushed.push(Nid(9), obj(1));
    let consed = Context::empty().cons(Nid(9), obj(1));
    assert_eq!(links(&pushed), links(&consed));
}

#[test]
fn push_keeps_the_snapshot_of_a_captured_clone() {
    let mut c1 = Context::empty().cons(Nid(1), obj(1));
    let captured = c1.clone();
    let before = links(&captured);
    c1.push(Nid(1), obj(2));
    c1.push(Nid(2), obj(3));
    assert_eq!(links(&captured), before);
    assert_eq!(int(&captured, 1), Some(1));
    assert_eq!(int(&captured, 2), None);
    assert_eq!(int(&c1, 1), Some(2));
    assert_eq!(int(&c1, 2), Some(3));
    drop(c1);
    assert_eq!(links(&captured), before);
}

#[test]
fn a_shared_tail_survives_the_drop_of_its_head() {
    let tail = build_push(&Context::empty(), 3);
    let head = build_push(&tail, 3);
    let before = links(&tail);
    drop(head);
    assert_eq!(links(&tail), before);
}

#[test]
fn a_million_link_context_drops_without_stack_overflow() {
    let mut c1 = Context::empty();
    for i in 0..1_000_000u32 {
        c1.push(Nid(i), obj(i as i32));
    }
    let captured = build_push(&c1, 2);
    assert_eq!(int(&captured, 999_999), Some(999_999));
    drop(c1);
    assert_eq!(int(&captured, 0), Some(0));
    drop(captured);
}

#[test]
fn concurrent_deep_context_drop_does_not_overflow_the_stack() {
    let mut root = Context::empty();
    for i in 0..100_000u32 {
        root.push(Nid(i), obj(i as i32));
    }
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let clone = root.clone();
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                drop(clone);
            });
        }
        drop(root);
    });
}

fn bench(threads: usize, build: fn(&Context, u32) -> Context) -> f64 {
    let base = build_push(&Context::empty(), 2);
    let iters = 2_000_000u32;
    let start = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let local = base.clone();
            scope.spawn(move || {
                for _ in 0..iters {
                    drop(black_box(build(black_box(&local), 4)));
                }
            });
        }
    });
    start.elapsed().as_nanos() as f64 / f64::from(iters)
}

#[test]
#[ignore]
fn bench_cons_against_push_for_a_four_link_context() {
    for threads in [1usize, 8] {
        for round in 0..3 {
            let cons = bench(threads, build_cons);
            let push = bench(threads, build_push);
            println!(
                "threads={threads} round={round} cons_ns={cons:.1} push_ns={push:.1} ratio={:.3}",
                push / cons
            );
        }
    }
}
