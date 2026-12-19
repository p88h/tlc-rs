---
title: Fingerprint Reuse for Successors (issue 92)
project: tlc-rs
version: v0.4.0
updated: 2026-12-19
---

# Fingerprint Reuse for Successors (issue 92)

## 1. Problem

Each successor fingerprint folds every slot again.
Unchanged slots are the same objects as the parent slots.

## 2. Algebra

The fold is affine over GF(2) in its seed:
`fold(fp, v) = fp * x^(8*len(v)) mod P xor fold(0, v)`.

| Name | Content |
| :--- | :--- |
| `Fp64Term` | `fold(0, v)` and `len(v)`, the byte length of the encoding of `v` |
| `Fp64::shift(fp, n)` | `fp * x^(8n) mod P`: one 4-bit table per set bit of `n/8`, then `n mod 8` zero bytes |
| `apply(fp)` | `shift(fp, len) xor fold(0, v)` |

## 3. Design (`tla-eval/src/tool/fp_reuse.rs`)

1. `get_next_states` pushes a frame with the parent state.
2. PR-B: the frame keeps the parent fingerprint from the worker `set_current_state` hook, if the hook names the same `Arc`.
3. PR-B: a state whose every slot is the parent object gets the parent fingerprint, before the SYMMETRY search.
4. PR-C: the first use of a shared compound slot folds it and makes its term. Later uses apply the term.
5. PR-C: a slot with `len < 64` bytes keeps the plain fold. A thread hint remembers it for 256 frames.

## 4. Guards

| Guard | Effect |
| :--- | :--- |
| `VIEW` | No PR-B |
| No hook, main-thread hook, other `Arc` | No PR-B |
| Call stack, coverage, value source recording | Plain fold |
| `TLARS_FP_STATS` on | Plain fold (the counters measure the baseline) |
| Slot is `Ext`, lazy, `Undef` or null, at any depth | Plain fold |

Debug builds compare every reused fingerprint with the plain fold (`debug_assert_eq`).

## 5. Counters

1. Build: `cargo build --release -p tla-cli --features fp-stats`.
2. Run: `TLARS_FP_STATS=1 tlc-rs ...`. The report goes to stderr at exit.

Samples, `-workers 1`, 20 s or complete:

| Model | Identical successors | Shared compound bytes | Of them, 64+ bytes | Later uses per first use |
| :--- | ---: | ---: | ---: | ---: |
| `ElevatorSafetyMedium` | 4.5% | 54.5% | 50.3% | 2.93 |
| `MCKVSSafetyMedium` | 0% | 35.1% | 0% | 13.90 |
| dijkstra `MC.cfg` | 0% | 47.0% | 4.9% | 2.57 |
| `MCCheckpointCoordination` | 0% | 67.5% | 45.0% | 8.77 |
| `MCDisruptor_MPMC` | 0% | 34.8% | 22.0% | 1.79 |
| bench `UploadPipeline` | 0% | 53.3% | 7.8% | 2.76 |
| bench `Wallet` | 28.7% | 25.1% | 0% | 12.07 |

SYMMETRY models fold most successors under a permutation. Reuse does not apply there.

## 6. Micro-benchmarks

Command: `cargo test --release -p tla-eval --lib fp_reuse_bench -- --ignored --nocapture`.

| Case (22 slots, 1M fingerprints) | Plain | Reuse |
| :--- | ---: | ---: |
| One slot changed, 1 successor per frame | 985 ns | 1228 ns |
| One slot changed, 4 per frame | 985 ns | 634 ns |
| One slot changed, 16 per frame | 985 ns | 479 ns |
| Identical successor (PR-B) | 977 ns | 37 ns |
| All slots changed | 995 ns | 809 ns |

## 7. End-to-end (cycles per generated state, median of 5, `-workers 1`)

| Model | PR-B only | PR-B and PR-C |
| :--- | ---: | ---: |
| `ElevatorSafetyMedium`, 2 elevators | -0.8% | -2.1% |
| bench `Sets` | -0.7% | -0.5% |
| bench `UploadPipeline` | +1.3% | +1.6% |
| bench `Wallet` | -1.4% | -0.1% |
| `MCCheckpointCoordinationFailure` | +2.0% | +1.4% |

The noise between runs on this laptop is about 2%.
