---
title: v0.4.0 F4 Checker Integration
project: tlc-rs
version: v0.3.0
updated: 2026-12-14
---

# v0.4.0 F4 Checker Integration

## 1. Problem

F3 proves the flat engine on isolated runs. The checker still expands every state with the interpreter.
F4 connects the engine to the real search. The verdict, the counts, the exit code and the trace must stay identical.

## 2. Selection

| Value of `TLCRS_ENGINE` | Behavior |
| :--- | :--- |
| `interp` | Tree interpreter. Default in `tlc-rs`. |
| `auto` | Flat engine when the model allows it. Else `interp`. Default in `tlc-rs-jit`. |
| `flat` | Flat engine required. A refusal stops the run with exit code `1`. |

1. `tlc-rs` uses the reference flat interpreter. `tlc-rs-jit` installs the Cranelift engine.
2. Any other value is a usage error.

## 3. Eligibility

The flat path runs only when all conditions hold.

| Condition | Reason |
| :--- | :--- |
| Several workers | Each worker owns one engine. The queue keeps interpreter states and workers encode them. |
| No symmetry, `VIEW`, action constraints, action properties | The engine has no slot form for them yet. |
| No liveness, coverage, dump, checkpoint, recover, `dfid` | These need full states. |
| Next compiles to the flat IR | Else the refusal names the construct. |

## 4. Layout

1. Use the declared layout from the `TypeOK` sets when `infer_layout` succeeds.
2. Else learn the layout from `4096` interpreter states. Learning runs under `sink::silenced`. Output stays identical.
3. A state outside the layout runs on the interpreter for that state only.

## 5. Search Loop

| Step | Rule |
| :--- | :--- |
| Queue | Flat rows in `FlatRows`. Interpreter states stay as state rows. |
| Expand | `engine.successors` writes slot rows. A `Trap` sends the state to the interpreter. |
| Fingerprint | `StateLayout::fingerprint`. The value equals the `Value` fingerprint. |
| Invariant | `engine.holds`. A false result or a trap runs the interpreter check on a decoded state. |
| Disagreement | Flat says violated, interpreter says valid. The checker panics. It does not hide the defect. |
| Trace | Rebuilt by the interpreter from the fingerprint log. `materialize` makes a real state for `print_trace`. |

## 6. Fingerprint Plan

The plan compiles the layout to byte-emission ops. Constants merge into padded chunks.
Enum and subset members use precomputed byte tables. Sequence and union nodes stay dynamic.
One `extend_bytes` call hashes the whole stream. The recursive version stays as `fingerprint_reference`. Tests compare both.

## 7. Output

| Channel | Content |
| :--- | :--- |
| `stderr` | One line `tlc-rs engine: <name> (requested <kind>) flat-states=<n> interpreted-states=<n> ...`. |
| `--tlcrs-llm` | `WHO` adds `engine`, `flat_states`, `interpreted_states`, `engine_refused`. |
| `--tlcrs-trace-json` | Key `engine` with the same facts. Absent for `interp` runs. |

## 8. Results

Spec: `DijkstraMutex` Safety-4-processors. `33288512` distinct states. One worker. Release build.

| Step | Wall time | Ratio to `interp` |
| :--- | :--- | :--- |
| `interp` | `88 s` | `1.00` |
| Flat hybrid, first version | `93 s` | `1.06` |
| Layout encode fix | `72 s` | `0.82` |
| Slot queue | `41 s` | `0.47` |
| Fingerprint plan | `32 s` | `0.36` |

Output is byte identical to `interp`.

Spec: `MultiCarElevator` `ElevatorSafetyMedium`. `17997111` distinct states. `120792180` states generated. One worker.

| Engine | Wall time | Ratio to `interp` |
| :--- | :--- | :--- |
| `interp` | `229 s` | `1.00` |
| `flat-jit` | `50 s` | `0.22` |

Java TLC 2.19 reports the same counts.

## 9. Successor Multiplicity

TLC repeats the rest of an action once per witness of an unprimed `\E` or `\A` in action position.
The state count `states generated` includes these repeats.

1. The compiler computes a count register for `\A` and `=>` in action position.
2. `Emit` repeats the count. The successor does not depend on the witness.
3. After all variables are assigned, the interpreter checks the rest as booleans. The compiler does the same.
4. The `WitnessCount` fixture and the Elevator counts prove the rule.

## 10. State Constraints

1. `compile_flat` compiles each `CONSTRAINT` as a predicate after the invariants. Index = invariant count + constraint index.
2. The checker evaluates every constraint for every successor before it commits any. A `Trap` sends the whole state to the interpreter.
3. A successor outside the model is not put in the fingerprint set and not queued. Invariants still run on it, as in TLC.
4. Layout learning widens the shape with out-of-model successors. Without it, the boundary states trap on range checks.

## 11. Parallel Search

1. `Shared.flat` holds the layout, the compiled program and the engine factory. Each worker builds its own engine.
2. `expand` calls `FlatWorker::prepare`. A `None` result sends that state to the interpreter successor loop.
3. The worker encodes the entry, expands it, and decodes only the unseen in-model successors into queue entries.
4. Invariant violations and traps run `Adapter::check_invariants` on the decoded successor. A disagreement panics.
5. Counters go to the engine report when the workers end.

| Elevator Medium | `interp` | `flat-jit` | Ratio |
| :--- | :--- | :--- | :--- |
| 4 workers | 66.6 s | 22.1 s | 0.33 |
| 8 workers | 49.7 s | 21.7 s | 0.44 |

Counts match: `120792180` generated, `17997111` distinct. The speedup stops growing after 4 workers.

## 12. Open Work

1. Slot queue for the parallel path. It removes the decode of each unseen successor and the encode of each entry.
2. Slot form for symmetry, `VIEW`, action constraints and liveness.
3. Remaining cost: fingerprint set `put` and `extend_bytes`.
