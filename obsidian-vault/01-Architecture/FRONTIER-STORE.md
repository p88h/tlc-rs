---
tags:
    - architecture
    - store
    - hexagonal
    - performance
title: Frontier Store Architecture
---
# Frontier Store Architecture

## 1. Bounded Context

The Frontier Store bounded context (`tla-check/src/store`) stores unexpanded BFS states in RAM slabs and spills overflow slabs to disk.
All modules use zero external crates and stay at `LOC <= 540`.

## 2. Hexagonal Structure

| Layer | Module | Responsibility |
|---|---|---|
| Composition Root | `mod.rs` | Wire `SlabQueue` with `SegmentedSpillStore<Lz4BlockCodec, ProcessDiskMeter>`. |
| Domain Ports | `spill_port.rs` | Define `EncodedSlab`, `DecompressFn`, `DiskSlabHandle`, `SpillError`, `RamSlabBudget`, `BlockCompressor`, `DiskMeter`, `SpillStore`. |
| Domain Wire | `wire.rs` | Encode and decode LEB128 varints, zigzag `i32`, and compact 1-byte value tags. |
| Domain Cache | `schema_cache.rs` | Intern record field schemas, function domains, and `ModelValue` atoms in thread-local caches. |
| Domain Ref Index | `ref_table.rs` | Map repeated `Arc` pointers within one encoded batch using an `O(1)` generation-stamped table. |
| Domain Encoder | `state_codec.rs` | Serialize states with sibling slot deltas, selective `TAG_DEF_REF` indexing, and fast `loc` scanning. |
| Domain Decoder | `state_decode.rs` | Deserialize compact slab bytes into `StateMut` batches that share decoded `Arc` references. |
| Domain Aggregate | `slab_queue.rs` | Maintain FIFO BFS ordering across hot entries, adaptive RAM slabs, and the `SpillStore` port. |
| Compression Adapter | `lz4_block.rs` | Implement `BlockCompressor` using pure-Rust safe LZ4 raw block compression and `decompress_fn`. |
| Disk Adapter | `slab_spill.rs` | Implement `SpillStore` over disposable 32 MiB sequential segments with packed reads and `DiskMeter` accounting. |

## 3. Compact Wire Format and Slab-Local Reference Deduplication

1. Hoist `level` to `EncodedSlab` because every record in one slab shares the same BFS level.
2. Frame each state record with `payload_len: var_u32`, `loc: var_u64`, `fp: u64`, `num_vars: var_u32`, and slot values.
3. Emit `0x00` (`payload_len = 0`) at batch boundaries to reset the decoder reference table.
4. Emit `TAG_SAME_PREV` (`19`) when a variable slot matches the previous state slot via `Arc::ptr_eq` or multi-byte scalar equality.
5. Emit `TAG_DEF_REF` (`21`) only for shared compound values (`Arc::strong_count > 1`) up to `SLAB_REF_MAX` (`4,000`).
6. Encode later references to indexed `Arc` values as 1-byte inline tags `0x20..=0x7F` (`0..=95`) or `TAG_REF` (`20`) + `var_u32`.
7. Encode frequent TLA+ values as 1-byte inline tags:
   - `0x20..=0x7F`: slab-local shared `Arc` references `0..=95`
   - `0x80..=0xBF`: integers `-16..=47`
   - `0xC0..=0xC7`: tuples of length `0..=7`
   - `0xC8..=0xCF`: normalized sets of length `0..=7`
   - `0xD0..=0xD7`: interned record schemas `0..=7`
   - `0xD8..=0xDF`: interned function domain schemas `0..=7`
   - `0xE0..=0xFF`: interned `ModelValue` atoms `0..=31`

## 4. Adaptive RAM Compression and Lock-Free Decompression

1. Account `RamSlabBudget` by exact live `EncodedSlab::mem_bytes()`.
2. Keep `ram_tail` slabs uncompressed in pooled buffers while live bytes stay below `min(limit_bytes / 4, 8 MiB)`.
3. Compress newly sealed `ram_tail` slabs with `Lz4BlockCodec` once live bytes reach the threshold or the budget fills.
4. Carry `decompress: Option<DecompressFn>` on `EncodedSlab` so `ram_head` and `PoppedWork::Slab` keep slabs packed across mutex release.
5. Promote `ram_tail` slabs to `ram_head` in `O(1)` without decompression or budget changes.
6. Read spilled disk slabs via `SpillStore::read_slab_packed` inside the queue lock and decompress inside `PoppedWork::into_entries` outside the lock.

## 5. Segmented Disk Spill and Quota Metering

1. Write already-compressed `ram_tail` slabs straight to disk with zero second compression pass.
2. Compress uncompressed slabs with `Lz4BlockCodec` on spill when output is smaller than `93.75%` of raw length.
3. Call `DiskMeter::admit` before writing any bytes to disk.
4. Keep the slab in `ram_tail` when `SpillError::DiskLimitExceeded` occurs so FIFO order stays intact while workers stop.
5. Append slabs sequentially into unlinked 32 MiB segment files with zero slot padding and zero oversized-slab leaks.
6. Reclaim drained front segments immediately on `read_slab` or `read_slab_packed` and truncate a sole drained segment to `0` bytes.
7. Call `DiskMeter::release` inside `SpillSegment::drop` and `SpillSegment::reset` so metered bytes stay exact.
