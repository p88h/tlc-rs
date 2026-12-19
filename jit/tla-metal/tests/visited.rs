#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use tla_metal::{available, VisitedTable};

#[test]
fn the_visited_table_inserts_once_and_rejects_duplicates() {
    if !available() {
        return;
    }
    let mut table = VisitedTable::new(1 << 12).expect("table");
    let mut flags = Vec::new();
    table
        .insert_batch(&[1u64, 2, 3, 2, 1], &mut flags)
        .expect("insert");
    assert_eq!(flags, vec![true, true, true, false, false]);
    assert_eq!(table.len(), 3);
    table.insert_batch(&[3u64, 4], &mut flags).expect("again");
    assert_eq!(flags, vec![false, true]);
    assert_eq!(table.len(), 4);
}

#[test]
fn the_visited_table_handles_large_parallel_batches_with_duplicates() {
    if !available() {
        return;
    }
    let mut table = VisitedTable::new(1 << 12).expect("table");
    let mut batch = Vec::with_capacity(4096);
    for index in 0..4096u64 {
        batch.push((index % 128) + 1);
    }
    let mut flags = Vec::new();
    table.insert_batch(&batch, &mut flags).expect("batch");
    assert_eq!(table.len(), 128);
    assert_eq!(flags.iter().filter(|flag| **flag).count(), 128);
    let mut kept: Vec<u64> = batch
        .iter()
        .zip(flags.iter())
        .filter(|(_, flag)| **flag)
        .map(|(fp, _)| *fp)
        .collect();
    kept.sort_unstable();
    assert_eq!(kept, (1u64..=128).collect::<Vec<_>>());
}

#[test]
fn the_visited_table_distinguishes_zero_and_u64_max() {
    if !available() {
        return;
    }
    let mut table = VisitedTable::new(1 << 8).expect("table");
    let mut flags = Vec::new();
    table
        .insert_batch(&[0u64, u64::MAX, 0u64, u64::MAX], &mut flags)
        .expect("insert extremes");
    assert_eq!(flags, vec![true, true, false, false]);
    assert_eq!(table.len(), 2);
}
