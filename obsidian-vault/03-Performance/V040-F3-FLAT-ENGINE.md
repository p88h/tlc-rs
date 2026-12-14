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
| `M2` | Compiler subset for `KeyValueStore`: functions, `EXCEPT`, sets as masks, `\E`, `UNCHANGED`. | Open |
| `M3` | Differential harness: flat engine against the interpreter on every probed state. | Open |
| `M4` | Compiler coverage for `Elevator`: records, `CHOOSE`, set filter and map, `ENABLED`. | Open |
| `M5` | Compiler coverage for `dijkstra-mutex`: unions, string labels. | Open |
| `M6` | `jit/tla-jit`: Cranelift lowering and differential against `Reference`. | Open |
| `M7` | Gate `G2`: JIT against F1 on the four models. | Open |

## 7. Risks

1. Symmetry (`MCKVSSafetyMedium`) needs a canonical form on slots. This is an F4 item.
2. Runtime traps must reproduce the exact TLC message. The checker re-evaluates the state with the interpreter only to build that message.
3. Sets wider than `64` members need several words. `M2` refuses them first.
