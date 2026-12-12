// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::collections::HashMap;
use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_value::Value;

use super::super::spill_port::{
    DiskSlabHandle, EncodedSlab, RamSlabBudget, SpillError, SpillStore,
};
use super::super::state_codec::SideTable;
use super::GenericSlabQueue;

#[derive(Debug, Default)]
struct MemSpillStore {
    next_id: u64,
    slabs: HashMap<u64, Vec<u8>>,
    bytes: u64,
    limit: Option<u64>,
}

impl SpillStore for MemSpillStore {
    fn write_slab(&mut self, slab: &EncodedSlab) -> Result<DiskSlabHandle, SpillError> {
        let len = slab.bytes.len() as u64;
        if self.limit.is_some_and(|max| self.bytes + len > max) {
            return Err(SpillError::DiskLimitExceeded);
        }
        self.next_id += 1;
        self.slabs.insert(self.next_id, slab.bytes.clone());
        self.bytes += len;
        Ok(DiskSlabHandle {
            segment_id: self.next_id,
            offset: 0,
            disk_len: len as u32,
            raw_len: len as u32,
            count: slab.count,
            level: slab.level,
            compressed: false,
        })
    }

    fn read_slab(&mut self, handle: DiskSlabHandle) -> EncodedSlab {
        let bytes = self.slabs.remove(&handle.segment_id).expect("stored");
        self.bytes -= bytes.len() as u64;
        EncodedSlab::raw(bytes, handle.count, handle.level)
    }

    fn peek_slab(&self, handle: DiskSlabHandle) -> EncodedSlab {
        let bytes = self.slabs.get(&handle.segment_id).expect("stored").clone();
        EncodedSlab::raw(bytes, handle.count, handle.level)
    }

    fn disk_bytes(&self) -> u64 {
        self.bytes
    }

    fn active_segments(&self) -> usize {
        self.slabs.len()
    }
}

fn make_state(idx: i32) -> Arc<StateMut> {
    let rcd = Value::record(
        vec![tla_intern::intern("a"), tla_intern::intern("b")],
        vec![Value::Int(idx), Value::Bool(idx % 2 == 0)],
        false,
    );
    let _ = rcd.deep_normalize();
    Arc::new(StateMut::from_opt_values(vec![
        Some(Value::Int(idx)),
        Some(rcd),
    ]))
}

#[test]
fn disk_limit_fallback_keeps_fifo_and_releases_budget_on_drain() {
    let budget = RamSlabBudget::new(2);
    let side = SideTable::new();
    let spill = MemSpillStore {
        limit: Some(1),
        ..MemSpillStore::default()
    };
    let mut q = GenericSlabQueue::with_spill(Arc::clone(&budget), side, spill);
    let total = 2_000usize;
    for i in 0..total {
        q.enqueue((i, i as u64, (i / 500) as u32 + 1, make_state(i as i32)));
    }
    assert_eq!(q.disk_slab_count(), 0);
    assert_eq!(q.disk_bytes(), 0);
    for expected in 0..total {
        let (loc, _, lvl, _) = q.dequeue().expect("entry");
        assert_eq!(loc, expected);
        assert_eq!(lvl, (expected / 500) as u32 + 1);
    }
    assert!(q.is_empty());
    assert_eq!(budget.live_slabs(), 0);
}

#[test]
fn slab_ref_dedup_shares_repeated_arcs_across_siblings() {
    let side = SideTable::new();
    let shared_inner = Value::record(
        vec![tla_intern::intern("x"), tla_intern::intern("y")],
        vec![Value::Int(7), Value::Bool(true)],
        false,
    );
    let _ = shared_inner.deep_normalize();
    let shared_slot = Value::tuple(vec![shared_inner.clone(), Value::Int(99)]);
    let s1 = Arc::new(StateMut::from_opt_values(vec![
        Some(shared_slot.clone()),
        Some(Value::tuple(vec![shared_inner.clone(), Value::Int(1)])),
    ]));
    let s2 = Arc::new(StateMut::from_opt_values(vec![
        Some(shared_slot.clone()),
        Some(Value::tuple(vec![shared_inner.clone(), Value::Int(2)])),
    ]));
    let items = vec![(10usize, 100u64, 1u32, s1), (11usize, 200u64, 1u32, s2)];
    let raw = super::super::state_codec::encode_raw_batch_buf(&items, &side);
    let decoded = super::super::state_decode::decode_slab_records(&raw, 2, 1, &side);
    assert_eq!(decoded.len(), 2);
    let v0_s1 = decoded[0].3.value_at_owned(0).expect("slot 0");
    let v0_s2 = decoded[1].3.value_at_owned(0).expect("slot 0");
    match (&v0_s1, &v0_s2) {
        (Value::Tuple(a), Value::Tuple(b)) => assert!(Arc::ptr_eq(a, b)),
        _ => panic!("expected shared tuple"),
    }
    let v1_s1 = decoded[0].3.value_at_owned(1).expect("slot 1");
    let v1_s2 = decoded[1].3.value_at_owned(1).expect("slot 1");
    match (&v1_s1, &v1_s2) {
        (Value::Tuple(a), Value::Tuple(b)) => match (&a.elems[0], &b.elems[0]) {
            (Value::Record(ra), Value::Record(rb)) => assert!(Arc::ptr_eq(ra, rb)),
            _ => panic!("expected shared nested record"),
        },
        _ => panic!("expected tuples"),
    }
}

#[test]
fn pop_work_returns_packed_slab_for_outside_lock_decompression() {
    let budget = RamSlabBudget::new(2);
    let side = SideTable::new();
    let mut q = super::super::SlabQueue::new(Arc::clone(&budget), Arc::clone(&side));
    for i in 0..3_000usize {
        q.enqueue((i, i as u64, 1, make_state(i as i32)));
    }
    let mut saw_packed = false;
    let mut count = 0usize;
    loop {
        match q.pop_work(64, u32::MAX) {
            super::PoppedWork::Empty => break,
            work => {
                if let super::PoppedWork::Slab(ref slab, _) = work {
                    if slab.is_compressed() {
                        saw_packed = true;
                    }
                }
                for (loc, _, _, _) in work.into_entries(false) {
                    assert_eq!(loc, count);
                    count += 1;
                }
            }
        }
    }
    assert!(saw_packed);
    assert_eq!(count, 3_000);
    assert_eq!(budget.live_slabs(), 0);
}
