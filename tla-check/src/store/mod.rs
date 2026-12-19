// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::sync::Arc;

mod fingerprints;
mod fp_shard;
mod lz4_block;
mod outdegree;
mod queue;
mod ref_table;
mod schema_cache;
mod slab_queue;
mod slab_spill;
mod spill_port;
mod state_codec;
mod state_decode;
mod trace;
mod wire;

pub use fingerprints::{FingerprintSet, PARALLEL_FP_SHARDS, PARALLEL_FP_SHIFT};
pub use fp_shard::AtomicFpShard;
pub use outdegree::OutDegree;
pub use queue::StateQueue;
pub use slab_queue::{GenericSlabQueue, PoppedWork, RawQueueEntry};
pub use spill_port::RamSlabBudget;
pub use state_codec::{encode_raw_batch_buf, SideTable};
pub use trace::{TraceLog, TraceRecord};

use lz4_block::Lz4BlockCodec;
use slab_spill::{ProcessDiskMeter, SegmentedSpillStore};

pub type DefaultSpillStore = SegmentedSpillStore<Lz4BlockCodec, ProcessDiskMeter>;
pub type SlabQueue = GenericSlabQueue<DefaultSpillStore>;

impl Default for SlabQueue {
    fn default() -> Self {
        Self::new(RamSlabBudget::shared_from_env(), SideTable::new())
    }
}

impl SlabQueue {
    pub fn new(budget: Arc<RamSlabBudget>, side: Arc<SideTable>) -> SlabQueue {
        let spill = SegmentedSpillStore::new(Lz4BlockCodec, Arc::new(ProcessDiskMeter));
        GenericSlabQueue::with_spill(budget, side, spill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tla_eval::state::StateMut;
    use tla_value::model::ModelValue;
    use tla_value::Value;

    fn make_dag_state(idx: i32) -> Arc<StateMut> {
        let m1 = Value::Model(ModelValue {
            val: tla_intern::intern("n1"),
            index: 0,
            ty: 0,
        });
        let m2 = Value::Model(ModelValue {
            val: tla_intern::intern("n2"),
            index: 1,
            ty: 0,
        });
        let mut edges = Vec::with_capacity(16);
        for k in 0..16i32 {
            let src = Value::tuple(vec![m1.clone(), Value::Int(k)]);
            let dst = Value::tuple(vec![m2.clone(), Value::Int((idx + k) % 40)]);
            edges.push(Value::tuple(vec![src, dst]));
        }
        let edge_set = Value::set(edges, false);
        let _ = edge_set.deep_normalize();
        let rcd = Value::record(
            vec![tla_intern::intern("dag"), tla_intern::intern("round")],
            vec![edge_set, Value::Int(idx % 30)],
            false,
        );
        let _ = rcd.deep_normalize();
        Arc::new(StateMut::from_opt_values(vec![
            Some(Value::Int(idx)),
            Some(rcd),
            Some(m1),
        ]))
    }

    #[test]
    fn slab_queue_spills_compressed_segments_and_reclaims_all_disk_on_drain() {
        let budget = RamSlabBudget::new(2);
        let side = SideTable::new();
        let mut q = SlabQueue::new(Arc::clone(&budget), Arc::clone(&side));
        let total = 3_000usize;
        for i in 0..total {
            let lvl = (i / 500) as u32 + 1;
            q.enqueue((i, (i as u64) * 13 + 7, lvl, make_dag_state(i as i32)));
        }
        assert_eq!(q.len(), total);
        assert!(q.disk_slab_count() > 0);
        assert!(q.disk_bytes() > 0);
        assert!(budget.live_slabs() <= 3);

        let locs = q.collect_locs();
        assert_eq!(locs.len(), total);
        assert_eq!(locs[0], 0);
        assert_eq!(locs[total - 1], total - 1);

        let mut seen = 0usize;
        while let Some((loc, fp, lvl, st)) = q.dequeue() {
            assert_eq!(loc, seen);
            assert_eq!(fp, (seen as u64) * 13 + 7);
            assert_eq!(lvl, (seen / 500) as u32 + 1);
            assert!(st
                .value_at(0)
                .is_some_and(|v| v.equals(&Value::Int(seen as i32)).unwrap()));
            seen += 1;
        }
        assert_eq!(seen, total);
        assert!(q.is_empty());
        assert_eq!(q.disk_bytes(), 0);
        assert_eq!(budget.live_slabs(), 0);
    }

    #[test]
    fn oversized_pre_encoded_batches_reclaim_disk_without_leaking() {
        let budget = RamSlabBudget::new(1);
        let side = SideTable::new();
        let mut q = SlabQueue::new(Arc::clone(&budget), Arc::clone(&side));
        for batch in 0..20usize {
            let items: Vec<_> = (0..128usize)
                .map(|j| {
                    let loc = batch * 128 + j;
                    (loc, loc as u64 * 31, 1u32, make_dag_state(loc as i32))
                })
                .collect();
            let raw = encode_raw_batch_buf(&items, &side);
            q.enqueue_pre_encoded(1, items.len(), raw);
        }
        assert!(q.disk_slab_count() > 0);
        let peak_disk = q.disk_bytes();
        assert!(peak_disk > 0);

        let mut count = 0usize;
        loop {
            match q.pop_work(64, u32::MAX) {
                PoppedWork::Empty => break,
                work => {
                    let entries = work.into_entries(false);
                    for (loc, _, _, _) in entries {
                        assert_eq!(loc, count);
                        count += 1;
                    }
                }
            }
        }
        assert_eq!(count, 20 * 128);
        assert_eq!(q.disk_bytes(), 0);
        assert_eq!(budget.live_slabs(), 0);
    }
}
