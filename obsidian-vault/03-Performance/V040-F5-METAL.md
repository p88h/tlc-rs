---
title: v0.4.0 F5 Metal GPU Backend
project: tlc-rs
version: v0.3.0
updated: 2026-12-18
---

# v0.4.0 F5 Metal GPU Backend

## 1. Problem

The CPU JIT still expands one state at a time on the host. GPU-friendly models stay slower than a GPU checker.
F5 adds an opt-in Metal backend on macOS aarch64. Gate G3 decides if it ships in `rc/v0.4.0`.

## 2. Selection

| Value of `TLCRS_ENGINE` | Behavior |
| :--- | :--- |
| `interp` / `auto` / `flat` | Unchanged from F4. |
| `metal` | Level BFS on Metal. Opt-in only in `tlc-rs-jit`. |

1. `metal` is a usage error in the classic `tlc-rs` binary.
2. No Metal device, or a model outside the subset, refuses before the search starts.
3. There is no silent fallback to CPU.

## 3. Ontology

| Entity | Role |
| :--- | :--- |
| Flat IR (`Program`) | Source of truth for Next, invariants and constraints. |
| MSL emitter | Turns each program into Metal Shading Language. |
| Fingerprint plan | Host already has byte emission. GPU uses the same layout words. |
| Visited table | Power-of-two slots in unified memory. Insert uses two 32-bit CAS words. |
| Frontier pair | Current and next level buffers of packed slot rows. |
| Level timeout | A hang becomes a structured limit stop. Do not wait forever. |

## 4. Eligibility

| Condition | Reason |
| :--- | :--- |
| macOS aarch64 with a Metal device | The crate does not compile elsewhere. |
| Same blockers as the flat CPU path | Symmetry, `VIEW`, action constraints, liveness and friends stay off. |
| Next and predicates compile to flat IR | Else the refusal names the construct. |
| Layout fits the GPU buffers | Else refuse before start. |

## 5. Search Loop

1. Encode the initial states into the current frontier.
2. For each level, dispatch one expand kernel. One thread expands one state.
3. The kernel writes in-model successors into the next frontier and inserts fingerprints.
4. Swap frontiers. Stop when the next frontier is empty, or a limit, or an error bit is set.
5. Reconstruct a violation trace on the host from the fingerprint log.

## 6. Gate G3

1. Run the Slow-17 models without a hang.
2. Match generated and distinct counts, diameter and trace validity.
3. Beat the CPU flat JIT in the same session on the same machine.
4. Fail any of these and keep Metal off the `rc/v0.4.0` path.

## 7. Deliveries

1. Crate, device probe, MSL emitter, compile pipeline and `TLCRS_ENGINE=metal` refusal path.
2. Level BFS host loop and expand kernel with differential counts against the CPU flat engine.
3. Checker wiring, limits, LLM surface and hang timeout.
4. Slow-17 run and gate G3 measurement.

## 8. Open Work

1. Dense bitmap path for one-word states.
2. Symmetry on the GPU.
3. Compact fingerprint encoding relative to the slot.

## 9. Progress

| Milestone | State |
| :--- | :--- |
| M1 crate, emitter, `TLCRS_ENGINE=metal` | Done. Metal compiles the emitted MSL. |
| M2 expand kernel | Done. `ExpandKernel` matches `Reference`. Skip/Branch flow fixed. |
| M2 level BFS | Done. Host batches parents through `expand_level`. Deadlock and outdegree match flat-jit. |
| M3 hang timeout | Done. `TLCRS_METAL_LEVEL_MS` (default 120000). Hang is a structured limit stop. |
| M3 GPU visited table | Wired. Level path seeds and filters through `VisitedTable`. |
| M3 GPU `extend_bytes` | Wired. Fallback when the plan has Seq/Union. |
| M3 GPU plan fingerprint | Wired. Bytes/Int/Bool/Enum/Subset interpreter + hash on Metal. |
| M3 checker wiring | Done. Level path is the Metal default. Buffer reuse keeps small models fast. |
| M4 Slow-17 and G3 | Passed. All 4 eligible Slow-17 models beat `flat-jit` (`1.71x` to `9.54x`) with exact parity and `trapped=0`. The remaining 13 models refuse cleanly before search starts (`exit=2`). |

### Slow-17 Gate G3 Results (`-workers 1 -fp 0 -seed 1`)

| Model | `flat-jit` Wall | `flat-metal` Wall | Speedup | Generated States | Distinct States | Depth |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `KeyValueStore::MCKVSSafetySmall` | `10.68 s` | `1.12 s` | `9.54x` | `56,349,379` | `3,409,605` | `23` |
| `dijkstra-mutex::MC` | `32.71 s` | `4.44 s` | `7.37x` | `146,157,716` | `33,288,512` | `89` |
| `MultiCarElevator::ElevatorSafetyMedium` | `43.47 s` | `25.46 s` | `1.71x` | `120,792,180` | `17,997,111` | `54` |
| `MultiCarElevator::ElevatorSafetyLarge` | `164.72 s` | `76.83 s` | `2.14x` | `545,537,067` | `59,007,145` | `44` |

Total wall time across all 4 models drops from `251.58 s` (`flat-jit`) to `107.85 s` (`flat-metal`).
All 4 runs match Java TLC `1.7.4` state counts and `flat-jit` depth with `0` traps and `0` hangs.
