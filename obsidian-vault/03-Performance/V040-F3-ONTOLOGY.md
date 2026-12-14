# V040 F3 Ontology of the Flat Compiler

Purpose: keep one map from each TLA+ construct to its flat form, its error, its proof, and its milestone.
Update this note in the same commit that changes the compiler.

## 1. Concepts

| Concept | Meaning | Where it lives |
| :--- | :--- | :--- |
| `Construct` | A TLA+ expression or operator. | Semantic graph |
| `FiniteType` | Static type with fixed slots. | `tla-layout` |
| `FlatOp` | One instruction of the flat IR. | `tla-flat/src/ir.rs` |
| `Trap` | Runtime error with the TLC meaning. | `tla-flat/src/error.rs` |
| `Refusal` | Compile-time reason with no flat form. | `tla-eval/src/flat` |
| `Proof` | Test that shows equal behavior. | `flat_differential`, `tla-flat` tests |
| `Milestone` | Plan step that closes the construct. | `V040-F3-FLAT-ENGINE.md` |

## 2. Relations

| Relation | Reads as |
| :--- | :--- |
| `typed_by` | A construct has one `FiniteType`. |
| `lowers_to` | A construct becomes one or more `FlatOp`. |
| `fails_with` | A construct can raise one `Trap`. |
| `refused_as` | A construct has no form yet. The compiler states one `Refusal`. |
| `proved_by` | A construct has one `Proof`. |
| `closed_by` | A construct belongs to one `Milestone`. |

## 3. Constructs

| Construct | `lowers_to` | `fails_with` or `refused_as` | `proved_by` | `closed_by` |
| :--- | :--- | :--- | :--- | :--- |
| `+` `-` `*` | `AddI32` `SubI32` `MulI32` | `Trap::Overflow` | `integer_overflow_is_a_trap_not_a_wrap` | `M4` |
| `\div` | `DivFloorI32` | `Trap::DivisionByZero` | `floor_division_*` | `M4` |
| `%` | `ModPosI32` | `Trap::BadModulus` | `positive_modulus_*` | `M4` |
| Value leaves Int range | Soft flag per path, check before `Emit` | Trap on an emitting path only | `Elevator` differential | `M4` |
| `LET`, operator arguments | None. Evaluated at use. | None | `Arith` action `Lazy` | `M4` |
| `CHOOSE` | `ForBits` plus `Select` | Refusal if the set is untyped | `Arith` action `Pick` | `M4` |
| Set filter and map | `ForBits` plus bit set | Refusal if the type is open | `Arith` action `Pick` | `M4` |
| `ENABLED` | Inline guard, primes to `Scratch` | None | `Arith` action `Stuck` | `M4` |
| Constant function | Table in `Const` region | Trap outside the domain | `Elevator` differential | `M4` |
| Record, tuple | Slot copy by field | None | `Elevator` differential | `M4` |
| Impure operator | Never folded | None | `Elevator` `RandomElement` | `M4` |
| `x' \in S` | `ForRange`, `ForBits` or a `Const` table, then the rest of the action | Refusal if a member lies outside the layout | `NonDet` differential | `M4` |
| `=` and `#` on composite values | `ForRange` slot compare | Refusal if the types differ | `Seqs` differential | `M4` |
| `Seq` type | `1 + cap * elem` slots, zero padding | Guard when a length exceeds `cap` | `tests_seq` | `M4` |
| `Len` `Head` `Tail` `Append` `\o` `s[i]` `<<a, b>>` | Slot loads, `Copy`, `ForRange` | `Trap` on empty `Head` and `Tail`, bad index, or capacity | `Seqs` differential | `M4` |
| `a..b` with runtime bounds | None | Refusal: `DotDot` | None | `M4` open |
| `SubSeq`, `SelectSeq`, `s \in Seq(S)` | None | Refusal | None | `M4` open |
| `TLC!Assert` | None | Refusal | None | `M4` open |
| Store into a `Union` | Tag, zeroed payload, payload store | Refusal if two variants can hold the value | `Unions` differential, `dijkstra-mutex` | `M5` |
| Scalar or set read from a `Union` | Tag check, payload place | `Trap` on another variant | `Unions` differential | `M5` |
| `u.f`, `u[k]` on a `Union` | Tag check or one arm per variant | `Trap` on a variant without the key | `Unions` differential | `M5` |
| `EXCEPT` through a `Union` | None | Refusal | None | `M5` open |
| Value outside the learned universe | Soft flag per path | State leaves the layout | `dijkstra-mutex` | `M5` |
| Function argument of another type | Table with `ABSENT` | `Trap` when absent | `dijkstra-mutex`, corpus A | `M5` |
| Any `FlatOp` in the JIT | One Cranelift instruction sequence | Same `Trap` as `Machine` | `random_programs_match_the_reference_machine`, `jit-check` | `M6` |
| `DivFloorI32` of `i64::MIN` by `-1` | Checked negation when the divisor is `-1` | `Trap::Overflow` on `i64::MIN` | `tla-flat` test, JIT fuzzer | `M6` |
| `\A` and `=>` in action position, before all variables are assigned | Count register per path. `Emit` repeats the count. | Same count as TLC: one successor per witness of an inner `\E` | `WitnessCount` fixture, `ElevatorSafetyMedium` generated count `120792180` | `F4` |

## 4. Rules for the map

1. Add one row before you add a compiler path.
2. Name the `Proof` in the row. Do not close a row without one.
3. Keep a `Refusal` row until a `Proof` replaces it.
4. Do not change a `Trap` text without a row change.
