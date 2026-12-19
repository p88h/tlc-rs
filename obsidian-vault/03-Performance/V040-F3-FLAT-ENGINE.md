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

1. The core does not depend on `tla-jit`.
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

The construct map is in `V040-F3-ONTOLOGY.md`.

| Id | Content | State |
| :--- | :--- | :--- |
| `M1` | `tla-flat`: IR, validator, interpreter, port, `Const` region. | Done. 10 tests. |
| `M2` | Compiler subset for `KeyValueStore`: functions, `EXCEPT`, sets as masks, `\E`, `UNCHANGED`. | Done. |
| `M3` | Differential harness: flat engine against the interpreter on every probed state. | Done. `xtask flat-check`. |
| `M4` | Compiler coverage for `Elevator`: records, `CHOOSE`, set filter and map, `ENABLED`. | Done for the `Elevator` subset. Open items in section 7. |
| `M5` | Compiler coverage for `dijkstra-mutex`: unions, string labels. | Done. Open items in section 7. |
| `M6` | `jit/tla-jit`: Cranelift lowering and differential against `Reference`. | Done. Section 9. |
| `M7` | Gate `G2`: JIT against F1 on the four models. | Done. Section 10. Gate passed. |

## 7. Results of M2 to M5

| Run | Result |
| :--- | :--- |
| `KeyValueStore` Medium, `1000000` limit | `373772` states, `7392043` successors, `747544` invariant checks. Zero diffs. |
| `Elevator` Small | `4122` states, `14232` successors, `8244` invariant checks. Zero diffs. |
| `Elevator` Medium | `20595` states, `183248` successors, `41190` invariant checks. Zero diffs. |
| `Elevator` Large, `1500000` limit | `541025` states, `7430471` successors, `1082050` invariant checks. Zero diffs. |
| `dijkstra-mutex` Safety-4-processors, `20000` limit | `13839` states compared, `61026` successors, `13935` invariant checks. Zero diffs. |
| Corpus A, `3000` states, learned layout | `92` equal, `0` DIFF, `28` idle, `72` refused, `51` skipped, `4` no layout. |
| Integration test `flat_differential` | Declared layout, learned layout, and the `Arith`, `NonDet`, `Seqs` and `Unions` specs. All equal. |
| Unit tests `tla-flat` | `15` tests. Five cover floor division and positive modulus. |

1. A learned layout arrives late. The harness replays the early states after the layout is known.
2. `idle` means the spec has no reachable state with an action.
3. `skipped` in a flat line counts states whose interpreter successors leave the layout. They are not diffs.
4. Set `--max-states` above the number of Init states. Otherwise the probe compares nothing.
5. Command: `xtask flat-check --max-states 3000 --learn 3000`.

### M4 rules

| Rule | Effect |
| :--- | :--- |
| `LET` definitions and operator arguments are lazy. | An unused `1 \div 0` does not trap, as in TLC. |
| Impure operators are not folded. | `Print`, `Assert`, `TLCGet`, `RandomElement` run at the right time. |
| `ENABLED` compiles inline with primes redirected to `Scratch`. | No side effect on the next state. |
| A value outside the Int range sets a per-path flag. | The action traps before `Emit` only when that path emits. |
| `DivFloorI32` traps on zero. `ModPosI32` traps on a divisor `<= 0`. | Same errors as TLC. |

### Sequences and `x' \in S`

| Item | Decision |
| :--- | :--- |
| Type | `Seq{elem, cap}`: slot `0` holds the length. Unused slots stay zero. |
| Learning | Tuples and `1..n` functions of different lengths merge into one `Seq`. The element may be a `Union`. |
| Guard | A length above `cap` is outside the layout. The check reports it. |
| `x' \in S` | A loop over the set. Each member fills the primed variable. The rest of the action runs inside the loop. |
| Composite equality | A slot loop. Zero padding makes the compare exact. |

### Unions and soft violations (M5)

| Item | Decision |
| :--- | :--- |
| Store into a `Union` | Pick the first variant that holds every value of the source. Write the tag. Zero the unused payload. |
| Ambiguity | The compiler refuses a store when an earlier variant can hold the same value. |
| Read of a scalar or set | `pick` selects the one variant the use needs. A tag check traps on another variant. |
| Selection `u.f`, `u[k]` | One variant applies: tag check, then direct place. Several apply: one arm per variant, result in `Scratch`. |
| `EXCEPT` through a `Union` | Refused. The result would not alias the stored value. |
| Constant or enum value outside the layout | A soft flag marks the path. The state leaves the layout. The check reports it. |
| Function argument outside the domain | Lookup table with `ABSENT`. A trap fires only when the argument is absent. |

### Refusal work list (top reasons, corpus A, after M5)

| Count | Reason | Milestone |
| :--- | :--- | :--- |
| `23` | `TLC!Print` | `M4` open |
| `15` | Operator with code `49` | `M4` open |
| `12` | `Naturals!DotDot` with runtime bounds | `M4` open |
| `11` | `Nat` as a value | `M4` open |
| `10` | Operator with code `29` | `M4` open |
| `8` | `TLC!Assert` | `M4` open |
| `6` | A bound symbol over a set of composite constants | `M4` open |

## 8. JIT design (M6)

| Item | Decision |
| :--- | :--- |
| Workspace | `jit/` is a separate workspace. The core `Cargo.lock` has no `source =` line. |
| Crates | Five `cranelift-*` crates at `=0.138.1`. `jit/deny.toml` lists every version allowed. |
| Entry | `fn(*mut Ctx) -> i64`. Status `0` is success. Another value is a trap kind. |
| Registers | One Cranelift `Variable` for each IR register. All registers start at `0` in each call. |
| Arithmetic | `*_overflow` instructions and an `i32` range check. A divisor of `-1` uses checked negation. |
| Dynamic address | Unsigned bounds check. The trap carries the slot and the region. |
| `Emit` | Calls the helper `tla_emit`. The helper copies the `Next` region into the output vector. |
| `unsafe` | Only in `runtime.rs`. Other modules use `#![deny(unsafe_code)]`. |
| Memory | `Drop` calls `JITModule::free_memory`. |
| Predicates | Each unit has its own `Next` and `Scratch`. `holds` does not copy the state into `Next`, as `Machine` does. |

## 9. Results of M6

| Run | Result |
| :--- | :--- |
| Fuzzer `random_programs_match_the_reference_machine` | `1500` random programs, `4` states each. `Jit` equals `Machine` in result, traps and output. |
| `Elevator` Small | `4122` states, `14232` successors, `8244` checks. Equal to `Reference`. |
| `Elevator` Large, `1500000` limit | `541025` states, `7430471` successors, `1082050` checks. Equal. |
| `dijkstra-mutex` Safety-4-processors | `13839` compared, `61026` successors, `13935` checks. Equal. |
| Corpus A, `3000` states, learned layout | `157` compiled lines equal to `Reference`, `0` diffs. Refusals are the same set. |
| Supply chain | `cargo deny` and `cargo audit` on `jit/Cargo.lock`: no error. |

1. Command: `jit/target/release/jit-check --tla <f> --cfg <f> --max-states N --learn N`.
2. The differential reuses the full interpreter-against-flat harness through `EngineFactory`.
3. The gate `G2` speed measure is `M7`.

## 10. Gate G2 result (M7)

Measure: `jit-check --bench 100000`. The first `100000` compared states of the breadth-first walk.
Both sides run on the same states, in one thread, after a warm-up pass. Each value is the best of `3` runs.
The interpreter side is `get_next_states` with the F1 action IR on, with a counting functor.
The JIT side is `Engine::successors` in slot form.

| Model | States | Successors | F1 interpreter (ms) | JIT (ms) | JIT / F1 | Invariants JIT / F1 |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `ElevatorSafetyMedium` | 49329 | 395199 | 370.2 | 9.0 | 0.024 | 0.016 |
| `MCKVSSafetyMedium` | 30956 | 543781 | 255.9 | 4.8 | 0.019 | 0.025 |
| dijkstra `MC.cfg` | 68918 | 313534 | 68.8 | 4.1 | 0.060 | 0.045 |
| `ElevatorSafetyLarge` | 100000 | 1478125 | 600.4 | 14.3 | 0.024 | 0.022 |

1. Compile time of the JIT: `2` to `49` ms for each model.
2. `ElevatorSafetyMedium` with `Reference` (flat interpreter): `111.3` ms. The JIT is `12` times faster than `Reference`.
3. `ElevatorSafetyMedium` with F1 off: `699.8` ms. F1 alone gives `1.9` times on this measure.
4. Zero diffs and zero dropped states in all four runs.

### Projection to wall time

Premise: F1 removed time only from successor generation. Then the share after F1 is `(s0 - (1 - q)) / q`.
`s0` is the F0 share. `q` is the G1 wall ratio. The rest of the time stays the F1 cost.

| Model | F1 wall (s) | Share after F1 | Projected wall (s) | Projected / F1 |
| :--- | ---: | ---: | ---: | ---: |
| dijkstra `MC.cfg` | 26.8 | 0.42 | 16.2 | 0.61 |
| `ElevatorSafetyMedium` | 65.8 | 0.69 | 21.6 | 0.33 |
| `ElevatorSafetyLarge` | 200.3 | 0.62 | 78.6 | 0.39 |
| `MCKVSSafetyMedium` | 81.8 | 0.68 | 27.1 | 0.33 |

1. Decision: `G2` passes. The JIT beats F1 clearly on all four models, from `1.7` to `3.1` times in the projection.
2. The projection is an estimate. The real wall time needs F4.
3. The fingerprint of a slot vector costs `141` to `284` ns for each successor. The JIT generates a successor in `9` to `23` ns.
4. After F4, the fingerprint and the store set the limit. F4 must add a fast fingerprint in slot form.

## 11. Risks

1. Symmetry (`MCKVSSafetyMedium`) needs a canonical form on slots. This is an F4 item.
2. Runtime traps must reproduce the exact TLC message. The checker re-evaluates the state with the interpreter only to build that message.
3. Sets wider than `64` members need several words. The compiler refuses them first.
