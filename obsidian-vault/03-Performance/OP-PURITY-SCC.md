---
title: Operator Purity by Call-Graph SCC
project: tlc-rs
version: post-v0.4.0
updated: 2026-12-22
---

# Operator Purity by Call-Graph SCC

Issue: `#94`. First change: `#100`. This version applies on top of `#116`.

## 1. Problem

1. The strict-parameter analysis walked into each callee body to a depth of `28`.
2. A `RECURSIVE` operator did not finish this walk, so it was impure.
3. Each caller of a recursive operator was impure too.
4. These calls took the lazy `get_op_context` path, with one `LazyValue` per argument.

## 2. Change

| Step | Action |
| :--- | :--- |
| 1 | `OpPurity::build` (`tool/op_purity.rs`) checks each user operator body one time, with the `is_pure_in_scope` rules. |
| 2 | A call to a user operator is an edge (`Callees::Record`). The local check does not go into the callee. |
| 3 | `CallScc` (`tool/call_scc.rs`) finds the strongly connected components (SCC) with an iterative Tarjan pass. |
| 4 | An SCC is pure only when each member body is locally pure and each successor SCC is pure. |
| 5 | `detect_strict_params` asks `OpPurity::is_pure` for each callee (`Callees::Scc`). |
| 6 | `detect_let_masks` keeps the depth-bounded callee walk (`Callees::Walk`). Its verdicts do not change. |
| 7 | `\cdot` (`OPCODE_CDOT`) joins the list of impure operators. |

The depth limit `28` applies only to the check of one body. The Tarjan pass has no recursion, so a deep call graph cannot overflow the stack.

`FoldPurity` (`flat/purity.rs`) and `OpPurity` share `CallScc`. Each one gives its own local rule. Do not add a second Tarjan pass.

## 3. Pure leaves

| Leaf | Pure when |
| :--- | :--- |
| Formal parameter | Arity `0`. A parameter such as `F(_)` can stand for an operator with `'`. |
| `CONSTANT`, `VARIABLE` | Arity `0`, and no `INSTANCE ... WITH` substitution names it (`Scope::refuses`). |
| Bound symbol | Always. |
| User operator | `lookup` gives the operator itself. A `.cfg` `<-` or a Java override (`Print`, `PrintT`, `RandomElement`, `TLCEval`) makes it impure. |

`OpPurity` also marks an SCC member impure when `lookup` does not give the member itself.

These rules do not change:

1. A body with `'`, `UNCHANGED`, `ENABLED`, `[A]_e`, `<<A>>_e`, `\cdot` or a temporal operator is impure.
2. A call to `Print`, `PrintT`, `Assert`, `TLCGet`, `TLCSet`, `RandomElement` or another non-pure Java override is impure.
3. An SCC that reaches one of these is impure, and each caller of that SCC is impure.
4. The strict path stays off under coverage and call-stack recording.

## 4. Eager arguments

The SCC change only decides which operators have strict parameters. It does not change when a strict argument is evaluated eagerly.

1. Read `02-Verification/STRICT-ARGUMENTS.md` for the eager conditions (`eager_is_unobservable`, `reread_is_unobservable`, `eager_prefix`, `pure_argument`).
2. Read the same document for the prefix scan (`scan_infallible_prefix_u64`) and for the stop at a parameter of an enclosing operator (`strict_cond.rs`).
3. These conditions apply to a recursive operator and to its callers as they apply to other operators.
4. Do not add an eager rule that depends on the SCC verdict.

## 5. Evidence

| Check | Result |
| :--- | :--- |
| Unit tests | `tla-eval/src/tool/op_purity_tests.rs`: leaf rules, overrides, SCC, `\cdot`, `LET` masks, prefix order, a chain of `10000` operators. |
| Micro-benchmark | `bench_a_recursive_sum_in_an_invariant` (`#[ignore]`). `#100` measured `4.2` us before and `2.7` us after, for each evaluation. |
| Strict operators, TLC test corpus | `#100` measured `12976` before and `12983` after (`267` specs). This port does not measure it again. |

Goldens (TLC `1.7.4`, `check-fixtures` and, where marked, `eval-fixtures`):

| Golden | Rulers | Shape |
| :--- | :--- | :--- |
| `RecOpError`, `RecOpNextError` | check, eval | An error inside a strict recursive call, in `Inv` and in `Next`. |
| `RecOpArgError` | check, eval | An error in the argument of a recursive operator. |
| `RecOpPrintPair` | check, eval | A mutual pair with `Print`. It must stay impure. |
| `RecOpPrimed` | check, eval | `Sum(e)'` and a caller under a prime. |
| `RecOpPrimedCount` | check, eval | `Sum(e)'`, where `e` calls `TLCSet`. |
| `RecOpCallerCount` | check, eval | `Wrap(e)'`, where `Wrap` calls a recursive operator. |
| `RecOpEnabledCount` | check, eval | `ENABLED (x' = Sum(e))`, where `e` calls `TLCSet`. |
| `SoundnessBug1` | check, eval | `HO(PrimeArg)`, where `HO(F(_))` calls `F(v)` and a recursive operator. |
| `RecOrderInit`, `RecOrderNext` | check | `R(a, b)` in `Init` and `Next`, where `b` calls `TLCSet` and `a` reads it. |
| `LetParamRecPass`, `LetParamRecViolation` | check | `Outer(p) == LET Q(a) == <<p, a, Rc(a)>>`, where `a` calls `TLCSet` and `p` reads it. |
| `LetParamRecSet` | check | The same order with `<<p, a>> = <<TRUE, 7>> /\ R(1) = 0`. |
