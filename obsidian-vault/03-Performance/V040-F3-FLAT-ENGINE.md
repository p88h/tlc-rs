---
title: v0.4.0 F3 Flat Engine Port and JIT
project: tlc-rs
version: v0.3.0
updated: 2026-12-13
---

# v0.4.0 F3 Flat Engine Port and JIT

## 1. Problem

The interpreter spends `69%` to `82%` of its time in successor generation (gate `G0`).
F1 compiles actions over `Value` trees. It gains `0.76x` of the wall time.
A JIT needs a typed program over flat `u64` slots. F2 gives the slot layout.

## 2. Boundaries

| Layer | Content | External crates |
| :--- | :--- | :--- |
| Core `tla-flat` | Flat IR, validator, reference interpreter, engine port. | `0` |
| Core `tla-eval` | Compiler from the semantic graph and the layout to the flat IR. | `0` |
| `jit/` workspace | `tla-jit`: Cranelift lowering of the flat IR. | Allowlist only |

1. The core never depends on `tla-jit`.
2. `tlc-rs-jit` composes the core and `tla-jit`.
3. A model outside the compiled subset gets a refusal with the exact reason before the run starts.

## 3. Flat IR

| Element | Meaning |
| :--- | :--- |
| Registers | `i64` virtual registers. Booleans are `0` or `1`. Sets are bitmasks. |
| Regions | `State` (read only), `Next`, `Scratch`, `Const` (read only tables). |
| Address | Static base plus an optional register times a stride. |
| `Skip` | Leaves the innermost branch when the condition is false. This is a guard. |
| `Break` | Leaves the innermost loop. |
| `ForBits` | Iterates set bits in ascending order. This is `\E x \in S`. |
| `ForRange` | Iterates an inclusive integer range. |
| `Emit` | Appends the `Next` region as one successor. |
| `Trap` | Structured runtime error. Integer overflow is a trap, not a wrap. |

1. Loops have no unbounded form. Every program terminates.
2. Every path of an action writes all variables. The compiler proves this.
3. Ascending bit order equals the normalized set order of TLC. `CHOOSE` takes the first bit.

## 4. Engine port

The trait `Engine` has `successors` and `holds`.
The interpreter `Reference` implements it. `tla-jit` implements it later.
The differential mode runs two engines on every state and compares successors in order.

## 5. Compiler strategy

| Rule | Reason |
| :--- | :--- |
| Fold every subexpression that does not read a variable or a bound name. | Constants, `Floor`, `NoVal` and `Key` become tables and masks. |
| Type every expression with a `FiniteType` from F2. | Slots, strides and bit positions are static. |
| Refuse with the exact reason when a construct has no flat form. | No silent fallback. |
| Write composite results into their destination place. | No allocation per state. |

## 6. Milestones

| Id | Content | State |
| :--- | :--- | :--- |
| `M1` | `tla-flat`: IR, validator, interpreter, port, `Const` region. | Done. 10 tests. |
| `M2` | Compiler subset for `KeyValueStore`: functions, `EXCEPT`, sets as masks, `\E`, `UNCHANGED`. | Done. |
| `M3` | Differential harness: flat engine against the interpreter on every probed state. | Done. `xtask flat-check`. |
| `M4` | Compiler coverage for `Elevator`: records, `CHOOSE`, set filter and map, `ENABLED`. | Open |
| `M5` | Compiler coverage for `dijkstra-mutex`: unions, string labels. | Open |
| `M6` | `jit/tla-jit`: Cranelift lowering and differential against `Reference`. | Open |
| `M7` | Gate `G2`: JIT against F1 on the four models. | Open |

## 7. Results of M2 and M3

| Run | Result |
| :--- | :--- |
| `KeyValueStore` Medium | `131485` states, `2496337` successors, `262970` invariant checks. Zero diffs. |
| Corpus A, `3000` states, learned layout | `61` equal, `0` DIFF, `27` idle, `104` refused, `51` skipped, `4` no layout. |
| Integration test `flat_differential` | Declared layout and learned layout. Both equal. |

1. A learned layout arrives late. The harness replays the early states after the layout is known.
2. `idle` means the spec has no reachable state with an action.
3. Command: `xtask flat-check --max-states 3000 --learn 3000`.

### Refusal work list (top reasons, corpus A)

| Count | Reason | Milestone |
| :--- | :--- | :--- |
| `~140` | Operators of `Naturals` and `Integers`: `+ - * < <= >= ..` | `M4` |
| `~70` | Operators of `Sequences`: `Len`, `Append`, `Head`, `Tail` | `M4` |
| `31` | A value does not fit the target type | `M4` |
| `16` | An argument may fall outside the function domain | `M4` |
| `13` | `x' \in S` | `M4` |
| `14` | Operators not compiled yet (opcode `1`) | `M4` |

## 8. Risks

1. Symmetry (`MCKVSSafetyMedium`) needs a canonical form on slots. This is an F4 item.
2. Runtime traps must reproduce the exact TLC message. The checker re-evaluates the state with the interpreter only to build that message.
3. Sets wider than `64` members need several words. The compiler refuses them first.
