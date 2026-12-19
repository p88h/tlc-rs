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

## 2. Design (`tla-eval/src/tool/fp_reuse.rs`)

1. `get_next_states` pushes a frame with the parent state, when the parent fingerprint is known or the counters are on.
2. PR-B: the frame keeps the parent fingerprint from the worker `set_current_state` hook, if the hook names the same `Arc`.
3. PR-B: a state whose every slot is the parent object gets the parent fingerprint, before the SYMMETRY search.

## 3. PR-C is not in this change

PR-C reused a term `fold(0, v)` and `len(v)` for a shared compound slot. Its measurements did not show a gain larger than the noise.

| Evidence | Value |
| :--- | ---: |
| Micro-benchmark, plain fold, 22 slots | 994 ns |
| PR-C, 1 successor per frame | 1311 ns (+32%) |
| PR-C, 4 successors per frame | 638 ns |
| `TwoPhaseCommit`, successors per frame | 2.07 |
| End-to-end, PR-B and PR-C, `-workers 1` | -2.1% to +1.6% |
| Noise between runs | about 2% |

The first use of a slot walked the value two times: the fold, then a byte length walk.
That walk was a third copy of the TLC encoding layout.
Do not add PR-C again before these steps:

1. Make the term and the byte length in one counting fold.
2. Run the issue 92 A/B plan: 5 pairs, `-workers 1` and `-workers 8`, CPU seconds per distinct state, with spread.
3. Show a gain larger than the spread.

## 4. Guards

| Guard | Effect |
| :--- | :--- |
| `VIEW` | No PR-B |
| No hook, main-thread hook, other `Arc` | No PR-B |
| Call stack, coverage, value source recording | Plain fold |
| `TLARS_FP_STATS` on | Plain fold (the counters measure the baseline) |
| Slot is `Ext`, lazy, `Undef` or null | Plain fold |

Debug builds compare every reused fingerprint with the plain fold (`debug_assert_eq`).

## 5. Counters

1. Build: `cargo build --release -p tla-cli --features fp-stats`.
2. Run: `TLARS_FP_STATS=1 tlc-rs ...`. The report goes to stderr at exit.
3. Use an fp-stats build for counting only. Do not time it, also with `TLARS_FP_STATS` unset: each `Fp64` slice writes a thread-local byte counter.

Samples after the counter fixes, `-workers 1`, complete runs.
"PR-B" is the share of successors that take the parent fingerprint.
"64+ bytes" is the share of all bytes folded.

| Model | Successors per frame | PR-B | Shared compound bytes | 64+ bytes | Later uses per first use |
| :--- | ---: | ---: | ---: | ---: | ---: |
| example `TwoPhaseCommit` | 2.07 | 21.7% | 45.8% | 0% | 0.74 |
| bench `Wallet` | 45.04 | 28.7% | 25.1% | 0% | 12.07 |
| bench `UploadPipeline` | 4.95 | 0% | 53.3% | 7.8% | 2.76 |
| bench `Sets` | 13.94 | 0% | 51.2% | 0% | 5.97 |

Samples before the counter fixes, `-workers 1`, 20 s or complete.
"Identical" counted every successor whose slots were the parent objects.
A state with 64 or more variables showed too few later uses.

| Model | Identical | Shared compound bytes | 64+ bytes | Later uses per first use |
| :--- | ---: | ---: | ---: | ---: |
| `ElevatorSafetyMedium` | 4.5% | 54.5% | 50.3% | 2.93 |
| `MCKVSSafetyMedium` | 0% | 35.1% | 0% | 13.90 |
| dijkstra `MC.cfg` | 0% | 47.0% | 4.9% | 2.57 |
| `MCCheckpointCoordination` | 0% | 67.5% | 45.0% | 8.77 |
| `MCDisruptor_MPMC` | 0% | 34.8% | 22.0% | 1.79 |

SYMMETRY models fold most successors under a permutation. Reuse does not apply there.

## 6. Micro-benchmarks

Command: `cargo test --release -p tla-eval --lib fp_reuse_bench -- --ignored --nocapture`.

| Case (22 slots, 1M fingerprints) | Plain | PR-B frame |
| :--- | ---: | ---: |
| One slot changed, 1 successor per frame | 1017 ns | 1030 ns |
| One slot changed, 4 per frame | 1017 ns | 1028 ns |
| Identical successor, 1 per frame | 1011 ns | 40 ns |
| Identical successor, 4 per frame | 1011 ns | 31 ns |

## 7. End-to-end (cycles per generated state, median of 5, `-workers 1`)

| Model | PR-B |
| :--- | ---: |
| `ElevatorSafetyMedium`, 2 elevators | -0.8% |
| bench `Sets` | -0.7% |
| bench `UploadPipeline` | +1.3% |
| bench `Wallet` | -1.4% |
| `MCCheckpointCoordinationFailure` | +2.0% |

The noise between runs on this laptop is about 2%.
These medians do not complete the issue 92 plan.
Before merge, put the A/B pairs for `-workers 1` and `-workers 8`, with spread, in the PR body.
