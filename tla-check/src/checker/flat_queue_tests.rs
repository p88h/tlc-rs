use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_value::Value;

use super::{AbortedItem, FlatBatch, FlatRowQueue, PoppedItem};
use crate::checker::{Entry, EntryQueue};

fn entry(loc: usize, fp: u64, level: u32, tag: i32) -> Entry {
    Entry {
        state: Arc::new(StateMut::from_values(vec![Value::Int(tag)])),
        loc,
        fingerprint: fp,
        level,
    }
}

fn state_tag(entry: &Entry) -> i32 {
    match entry.state.values().into_iter().next().flatten() {
        Some(Value::Int(v)) => v,
        other => panic!("unexpected value: {other:?}"),
    }
}

#[test]
fn mixed_rows_and_states_stay_aligned_for_zero_and_wide_slots() {
    for width in [0usize, 4usize] {
        let mut q = FlatRowQueue::new(width);
        let mut batch = FlatBatch::new(width);
        let r0: Vec<u64> = (0..width as u64).map(|i| 10 + i).collect();
        let r1: Vec<u64> = (0..width as u64).map(|i| 20 + i).collect();
        let r2: Vec<u64> = (0..width as u64).map(|i| 30 + i).collect();

        batch.push_row(1, 101, 2, &r0);
        batch.push_state(entry(2, 102, 2, 77));
        batch.push_row(3, 103, 2, &r1);
        batch.push_row(4, 104, 2, &r2);
        let popped = batch.pop_last().expect("pop last row");
        assert_eq!(popped.loc, 4);
        assert!(popped.is_slots);
        assert_eq!(batch.len(), 3);
        q.enqueue_batch(batch);

        let mut extra = FlatBatch::new(width);
        extra.push_state(entry(5, 105, 2, 88));
        let popped_state = extra.pop_last().expect("pop last state");
        assert!(!popped_state.is_slots);
        assert!(extra.is_empty());

        let taken = q.pop_batch(10, 2);
        assert_eq!(taken.len(), 3);
        assert!(q.is_empty());
        assert_eq!(q.front_level(), None);

        let mut cursor = taken.into_cursor();
        let mut buf = Vec::new();
        match cursor.next_into(&mut buf).expect("item 0") {
            PoppedItem::Row {
                loc,
                fingerprint,
                level,
            } => {
                assert_eq!((loc, fingerprint, level), (1, 101, 2));
                assert_eq!(buf, r0);
            }
            PoppedItem::State(_) => panic!("expected row"),
        }
        match cursor.next_into(&mut buf).expect("item 1") {
            PoppedItem::State(e) => {
                assert_eq!((e.loc, e.fingerprint, e.level), (2, 102, 2));
                assert_eq!(state_tag(&e), 77);
            }
            PoppedItem::Row { .. } => panic!("expected state"),
        }
        match cursor.next_into(&mut buf).expect("item 2") {
            PoppedItem::Row {
                loc,
                fingerprint,
                level,
            } => {
                assert_eq!((loc, fingerprint, level), (3, 103, 2));
                assert_eq!(buf, r1);
            }
            PoppedItem::State(_) => panic!("expected row"),
        }
        assert!(cursor.next_into(&mut buf).is_none());
    }
}

#[test]
fn out_of_order_enqueue_pushes_lower_level_to_front() {
    let mut q = FlatRowQueue::new(2);
    let mut hi = FlatBatch::new(2);
    hi.push_row(10, 1000, 3, &[1, 2]);
    hi.push_state(entry(11, 1001, 3, 5));
    q.enqueue_batch(hi);
    assert_eq!(q.front_level(), Some(3));

    let mut lo = FlatBatch::new(2);
    lo.push_row(1, 100, 1, &[9, 8]);
    lo.push_row(2, 101, 1, &[7, 6]);
    q.enqueue_batch(lo);
    assert_eq!(q.front_level(), Some(1));
    assert_eq!(q.len(), 4);

    let first = q.pop_batch(10, 3);
    assert_eq!(first.len(), 2);
    assert_eq!(q.front_level(), Some(3));

    let mut cursor = first.into_cursor();
    let mut buf = Vec::new();
    match cursor.next_into(&mut buf).expect("lo 0") {
        PoppedItem::Row { loc, level, .. } => {
            assert_eq!((loc, level), (1, 1));
            assert_eq!(buf, vec![9, 8]);
        }
        PoppedItem::State(_) => panic!("expected row"),
    }
    match cursor.next_into(&mut buf).expect("lo 1") {
        PoppedItem::Row { loc, level, .. } => {
            assert_eq!((loc, level), (2, 1));
            assert_eq!(buf, vec![7, 6]);
        }
        PoppedItem::State(_) => panic!("expected row"),
    }

    let second = q.pop_batch(10, 3);
    assert_eq!(second.len(), 2);
    let mut c2 = second.into_cursor();
    match c2.next_into(&mut buf).expect("hi 0") {
        PoppedItem::Row { loc, level, .. } => {
            assert_eq!((loc, level), (10, 3));
            assert_eq!(buf, vec![1, 2]);
        }
        PoppedItem::State(_) => panic!("expected row"),
    }
    match c2.next_into(&mut buf).expect("hi 1") {
        PoppedItem::State(e) => {
            assert_eq!((e.loc, e.level), (11, 3));
            assert_eq!(state_tag(&e), 5);
        }
        PoppedItem::Row { .. } => panic!("expected state"),
    }
    assert!(q.is_empty());
}

#[test]
fn pop_batch_respects_level_and_cursor_requeues_aborted_items() {
    let mut q = FlatRowQueue::new(2);
    let mut batch = FlatBatch::new(2);
    batch.push_row(1, 11, 1, &[1, 10]);
    batch.push_state(entry(2, 22, 1, 20));
    batch.push_row(3, 33, 1, &[3, 30]);
    batch.push_row(4, 44, 2, &[4, 40]);
    q.enqueue_batch(batch);

    let popped = q.pop_batch(10, 2);
    assert_eq!(popped.len(), 3);
    assert_eq!(q.front_level(), Some(2));

    let mut cursor = popped.into_cursor();
    let mut buf = Vec::new();
    let first = cursor.next_into(&mut buf).expect("first item");
    assert!(matches!(first, PoppedItem::Row { loc: 1, .. }));
    assert_eq!(buf, vec![1, 10]);

    let aborted = AbortedItem::Row {
        loc: 1,
        fingerprint: 11,
        level: 1,
        row: buf.clone(),
    };
    let mut leftover = FlatBatch::new(2);
    leftover.push_aborted(aborted);
    leftover.extend_from(cursor.into_remaining());
    q.push_front_batch(leftover);
    assert_eq!(q.len(), 4);
    assert_eq!(q.front_level(), Some(1));

    let re_popped = q.pop_batch(10, 1);
    assert_eq!(re_popped.len(), 3);
    let mut c = re_popped.into_cursor();
    assert!(matches!(
        c.next_into(&mut buf),
        Some(PoppedItem::Row { loc: 1, .. })
    ));
    assert_eq!(buf, vec![1, 10]);
    match c.next_into(&mut buf) {
        Some(PoppedItem::State(e)) => {
            assert_eq!(e.loc, 2);
            assert_eq!(state_tag(&e), 20);
        }
        _ => panic!("expected state 2"),
    }
    assert!(matches!(
        c.next_into(&mut buf),
        Some(PoppedItem::Row { loc: 3, .. })
    ));
    assert_eq!(buf, vec![3, 30]);
    assert!(c.next_into(&mut buf).is_none());

    let empty = q.pop_batch(10, 1);
    assert!(empty.is_empty());
    let lvl2 = q.pop_batch(10, 2);
    assert_eq!(lvl2.len(), 1);
}

#[test]
fn from_flat_queues_sorts_by_front_level_and_preserves_enqueue() {
    let mut q_high = FlatRowQueue::new(2);
    let mut b_high = FlatBatch::new(2);
    b_high.push_row(20, 200, 4, &[4, 5]);
    q_high.enqueue_batch(b_high);

    let q_empty = FlatRowQueue::new(2);

    let mut q_low = FlatRowQueue::new(2);
    let mut b_low = FlatBatch::new(2);
    b_low.push_row(10, 100, 2, &[2, 3]);
    q_low.enqueue_batch(b_low);

    let mut eq = EntryQueue::from_flat_queues(2, vec![q_high, q_empty, q_low]);
    assert_eq!(eq.len(), 2);
    assert_eq!(eq.front_level(), Some(2));
    assert_eq!(eq.collect_locs(), vec![10, 20]);

    eq.enqueue(entry(30, 300, 5, 99));
    assert_eq!(eq.len(), 3);
    assert_eq!(eq.collect_locs(), vec![10, 20, 30]);
    let mut row = Vec::new();
    assert!(matches!(
        eq.dequeue_row(&mut row),
        Some(crate::checker::entry_queue::Taken::Row { loc: 10, .. })
    ));
    assert_eq!(row, vec![2, 3]);
}

#[test]
fn mid_level_enqueue_keeps_front_level_equal_to_min_level() {
    for width in [0usize, 2usize] {
        let mut q = FlatRowQueue::new(width);
        let r3: Vec<u64> = (0..width as u64).map(|i| 30 + i).collect();
        let r4: Vec<u64> = (0..width as u64).map(|i| 40 + i).collect();
        let r5: Vec<u64> = (0..width as u64).map(|i| 50 + i).collect();

        let mut b35 = FlatBatch::new(width);
        b35.push_row(3, 300, 3, &r3);
        b35.push_row(5, 500, 5, &r5);
        q.enqueue_batch(b35);
        assert_eq!(q.front_level(), Some(3));

        let mut b4 = FlatBatch::new(width);
        b4.push_row(4, 400, 4, &r4);
        b4.push_state(entry(41, 401, 4, 41));
        q.enqueue_batch(b4);
        assert_eq!(q.front_level(), Some(3));
        assert_eq!(q.len(), 4);

        let p3 = q.pop_batch(10, 5);
        assert_eq!(p3.len(), 1);
        assert_eq!(q.front_level(), Some(4));

        let p4 = q.pop_batch(10, 5);
        assert_eq!(p4.len(), 2);
        let mut c4 = p4.into_cursor();
        let mut buf = Vec::new();
        assert!(matches!(
            c4.next_into(&mut buf),
            Some(PoppedItem::Row {
                loc: 4,
                level: 4,
                ..
            })
        ));
        assert_eq!(buf, r4);
        match c4.next_into(&mut buf) {
            Some(PoppedItem::State(e)) => {
                assert_eq!((e.loc, e.level), (41, 4));
                assert_eq!(state_tag(&e), 41);
            }
            _ => panic!("expected state 41"),
        }
        assert_eq!(q.front_level(), Some(5));

        let p5 = q.pop_batch(10, 5);
        assert_eq!(p5.len(), 1);
        let mut c5 = p5.into_cursor();
        assert!(matches!(
            c5.next_into(&mut buf),
            Some(PoppedItem::Row {
                loc: 5,
                level: 5,
                ..
            })
        ));
        assert_eq!(buf, r5);
        assert!(q.is_empty());
        assert_eq!(q.front_level(), None);
    }
}

#[test]
fn from_flat_queues_merges_interleaved_levels_in_ascending_order() {
    let mut q0 = FlatRowQueue::new(2);
    let mut b0 = FlatBatch::new(2);
    b0.push_row(2, 20, 2, &[2, 20]);
    b0.push_row(4, 40, 4, &[4, 40]);
    q0.enqueue_batch(b0);

    let mut q1 = FlatRowQueue::new(2);
    let mut b1 = FlatBatch::new(2);
    b1.push_row(3, 30, 3, &[3, 30]);
    b1.push_state(entry(31, 31, 3, 99));
    q1.enqueue_batch(b1);

    let mut eq = EntryQueue::from_flat_queues(2, vec![q0, q1]);
    assert_eq!(eq.len(), 4);
    assert_eq!(eq.front_level(), Some(2));
    assert_eq!(eq.collect_locs(), vec![2, 3, 31, 4]);

    let mut row = Vec::new();
    assert!(matches!(
        eq.dequeue_row(&mut row),
        Some(crate::checker::entry_queue::Taken::Row {
            loc: 2,
            level: 2,
            ..
        })
    ));
    assert_eq!(row, vec![2, 20]);
    assert!(matches!(
        eq.dequeue_row(&mut row),
        Some(crate::checker::entry_queue::Taken::Row {
            loc: 3,
            level: 3,
            ..
        })
    ));
    assert_eq!(row, vec![3, 30]);
    match eq.dequeue_row(&mut row) {
        Some(crate::checker::entry_queue::Taken::State(e)) => {
            assert_eq!((e.loc, e.level), (31, 3));
            assert_eq!(state_tag(&e), 99);
        }
        _ => panic!("expected state 31"),
    }
    assert!(matches!(
        eq.dequeue_row(&mut row),
        Some(crate::checker::entry_queue::Taken::Row {
            loc: 4,
            level: 4,
            ..
        })
    ));
    assert_eq!(row, vec![4, 40]);
    assert!(eq.is_empty());
}
