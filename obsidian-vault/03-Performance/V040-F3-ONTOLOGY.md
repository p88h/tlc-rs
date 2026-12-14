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
| `x' \in S` | None | Refusal: prime on a non-variable | None | `M4` open |
| `Sequences` | None | Refusal: `Head` `Concat` `Len` `Append` | None | `M4` open |
| `a..b` with runtime bounds | None | Refusal: `DotDot` | None | `M4` open |
| `TLC!Assert` | None | Refusal | None | `M4` open |
| `Union` temp, string labels | None | Refusal: slot count above one | None | `M5` |

## 4. Rules for the map

1. Add one row before you add a compiler path.
2. Name the `Proof` in the row. Do not close a row without one.
3. Keep a `Refusal` row until a `Proof` replaces it.
4. Do not change a `Trap` text without a row change.
