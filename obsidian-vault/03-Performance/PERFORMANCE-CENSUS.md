---
title: Performance Design Space Census and Dead Ends
project: tlc-rs
version: v0.2.0
updated: 2026-12-08
---

# Performance Design Space Census

Every optimization trial in `tlc-rs` carries a measured verdict or a falsifying counter-measurement.
Benchmarks run `MCLamportMutex` (`724,274` distinct states, `-fp 0 -seed 1`) on an Apple M2 Max (`8` P-cores, `4` E-cores).

## 1. Shipped Techniques in `v0.2.0`

| Category | Technique | Code Location | Measured Effect |
|---|---|---|---|
| **Layout** | `16 B` `Value` and `16 B` `Option<Value>` niche | `tla-value/src/value.rs:27` | `129 MB` RSS vs `167 MB` jar at `-Xmx48m` (`1.29x` less RAM) |
| **Layout** | Inline `8 B` `Copy` `ModelValue` | `tla-value/src/model.rs` | Removes atomic `Arc` contention on model constants (`H5`) |
| **Layout** | Sealed `SharedList<T>` (`48 B` inline) | `tla-value/src/shared.rs:11` | `-3.1%` 1W CPU; removes shared domain/record-name read locks |
| **Evaluator** | Stack `NextActs<'a>` (`40 B` `Copy`) | `tla-eval/src/tool/next.rs:28` | Eliminates heap `ActionItemList` nodes (`H4`, `-33.6 B` inst) |
| **Evaluator** | Stack 1/2-var quantifiers & `FastOp::DotDot` | `tla-eval/src/tool/range_quant.rs` | Eliminates `ContextEnumerator` allocations (`H3`, `-45.7 B` inst) |
| **Evaluator** | `eval_borrowed`, `lookup_ref`, `select_ref` | `tla-eval/src/tool/eval.rs` | Borrows `&Value` without cloning intermediate `Arc<FcnRcd>` |
| **Evaluator** | Pre-resolved `NodeInfo` slots & CoW 1/2-level `EXCEPT` | `tla-eval/src/tool/eval_except.rs` | Cuts `11.9 B` instructions (`H6`) and `~10x` allocations via `Arc::get_mut` |
| **Evaluator** | Positional `u64` `assigned_mask`, `LET` DAG & `StateIr` | `tla-eval/src/tool/state_ir.rs` | `-22.4%` to `-42.4%` retired instructions on wide `[Agent -> Record]` models |
| **Evaluator** | Pure integer compiled IR (`level <= 1`) | `tla-eval/src/tool/compiled.rs` | `-62.5%` CPU on pure arithmetic (`Goldbach N=300`: `6.27 s` to `2.35 s`) |
| **Hashing** | `Fp64::extend_ascii_str` `8 B` step & `fingerprint_plain` | `tla-value/src/fp64.rs:161` | Single-step ASCII header+char hashing with `0` heap allocations |
| **Parallel** | `1,024`-shard `2`-choice `64 B` `AtomicFpShard` (`fp >> 54`) | `tla-check/src/store/fp_shard.rs` | Lock-free `2`-choice `8`-way buckets with `4x` tier growth up to `1,048,576` slots |
| **Storage** | Bounded `SlabQueue`, `SchemaBook`, & `pread`/`pwrite` spill | `tla-check/src/store/slab_queue.rs` | Caps RAM slabs (`384 MiB` default) and verifies `45M–60M+` states in `< 1.3 GiB` RSS |
| **Parallel** | `128 B`-aligned `WorkerQueue` with level stealing | `tla-check/src/checker/pool.rs:40` | Cuts involuntary context switches by `90.7%` (`38,505` to `3,592`, `H8`) |
| **Parallel** | Per-worker unsharing (`worker_copy`, `unshared_copy`) | `tla-eval/src/tool/mod.rs:150` | Drops 8W cycles from `54.25 B` to `38.96 B` (`98.8%` cycle efficiency, `H9`) |
| **Allocator** | Thread-local slab allocator (`32 KiB` chunks) | `tla-cli/src/allocator.rs` | Saves `20–40 ns` per small object vs system `malloc` |
| **Build** | `lto = "fat"`, `codegen-units = 1`, and PGO script | `Cargo.toml:6-7`, `xtask/generators/build_pgo.sh` | PGO cuts `16.3%` CPU on top of release `lto = "fat"` |

## 2. Rejected Dead Ends (Do Not Reopen Without New Premise)

| Rejected Technique | Measured Outcome | Falsification Reason |
|---|---|---|
| Value index arena replacing `Arc` trees | `2.13x` CPU, `59x` RSS | Index indirection and uncollected state arenas inflate cache misses and memory |
| Bitmask replacing `Option<Value>` | `0 B` saved | `Option<Value>` already equals `16 B` through Rust discriminant niche optimization |
| Compiled IR on stateful `UploadPipeline` / `MCLamportMutex` | `12,539,583` attempts, `0` hits | Graph specs mutate sets, records, and functions outside pure integer IR |
| Unconditional `32`-state delayed `enqueue_all` (`H2`) | `+0.27 s` wall, `+8 MB` RSS | Delaying initial frontier publication starves idle worker threads |
| `mimalloc` replacing `tla-cli` slab allocator | `+21%` wall, `+7%` RSS | Project slab allocator outperforms general-purpose thread caches on `Value` churn |
| Bounded slab free lists (`256` blocks returned to OS) | `-2.3%` RSS, `+13.0%` CPU | Kernel page syscalls cost `2.7 s` CPU for `2 MB` saved |
| Unsynchronized read of unsealed `Spin` storage | `+4.5%` CPU at `4` threads | Atomic load barriers without `OnceLock` sealing add overhead without cutting wall time |
| Sub-hash memoization on `Fp64` | Parity violation | `Fp64` chains polynomial state from parent bytes; child hashes depend on prefix state |
| Partial-order reduction (`POR`) | Parity violation | Alters reachable state counts against `tlc2.TLC` |
| Multi-process state partitioning | Parity violation | Breaks shared reachability and duplicates `tla-intern` `Tok` tables |
| Search threads on efficiency cores (`12` threads on M2 Max) | `5.75 s` vs `5.74 s` wall, `+27%` CPU | Scheduling workers onto `4` efficiency cores stalls batch coordination. The thread cap (`tla-check/src/threads.rs`) excludes efficiency cores on macOS, so it stays `8` on the M2 Max. |
| `SLAB_TARGET_BYTES = 128 KiB` (`HOT_DIRECT_CAP = 4,096`) | `3.94 s` to `7.35 s` (`1.86x` slower) | Coarse `4,000`-state RAM slabs starve `3` of `4` work-stealing workers (`16 KiB` optimal) |

## 3. Benchmark Protocol Rules

1. **Minimum jar heap**: Measure Java RSS at the smallest completing `-Xmx` (`-Xmx48m` = `167 MB`), do not inflate with `-Xmx1g` (`1,069 MB`).
2. **Idle machine**: Run benchmarks with `0` concurrent builds or background load.
3. **Interleaved A/B**: Execute at least `5` interleaved pairs (`base, new, new, base`) and report median, minimum, and spread.
4. **Sequential hash gate**: Verify `md5` equality on normalized `-workers 1` output after every hot-path change.
