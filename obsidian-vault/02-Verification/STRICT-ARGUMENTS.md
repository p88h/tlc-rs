---
title: Strict Arguments and the TLC 1.7.4 Lazy Rule
project: tlc-rs
version: post-v0.4.0
updated: 2026-12-21
---

# Strict Arguments and the TLC `1.7.4` Lazy Rule

Issue: `#112`.

## 1. Purpose

1. TLC evaluates an operator argument and a `LET` definition lazily (`LazyValue`).
2. `tlc-rs` keeps the TLC `1.7.4` rule for lazy values (`eval_lazy` in `tla-eval/src/tool/eval_appl.rs`).
3. Fast paths evaluate some arguments and `LET` definitions eagerly ("strict").
4. An eager evaluation must give the same values, effects and errors as the lazy path of `tlc-rs`.
5. This document gives the conditions. The TLC `1.8.0` cache rule is not part of this change.

## 2. The lazy path that the fast paths must equal

| Item | TLC `1.7.4` rule in `eval_lazy` |
| :--- | :--- |
| `s1` is null | Evaluate again at each read. Keep nothing. |
| Uncachable value or `ENABLED` | Evaluate again at each read. Keep nothing. |
| Store | Only if the level is `<= ConstantLevel` (`Init`) or `<= VariableLevel`. |
| Reuse | The stored value, for the life of the lazy value. |
| Argument that names a bound lazy value | `get_val` passes the same lazy value on. |

## 3. Conditions for an eager evaluation

An eager evaluation equals the lazy path when all conditions are true:

1. `s1` is not null, and `s0` is a complete mutable state (`eager_is_unobservable`, `tla-eval/src/tool/eager_args.rs`). The partial state of `ENABLED` (`State::Fun`) fails this condition. Under a prime, `s1` must also be complete.
2. The strict analysis proves that the body reads the parameter first, before any read that can fail or have an effect.
3. A second read of the argument does not evaluate it again (`reread_is_unobservable`):
   1. A literal or a concrete value: true.
   2. An argument that names a bound lazy value: the value is cachable, and it is stored or its level allows a store.
   3. Another argument: its level allows a store.
   4. Under `ENABLED`, a lazy value is not stored. Only a literal or a concrete value that is not lazy passes.
4. The eager arguments are a prefix of the strict arguments in read order (`eager_prefix`). When condition 3 fails for one argument, the later strict arguments are lazy too. Otherwise a later argument has its effect before an earlier one.

For condition 2, `scan_infallible_prefix_u64` (`tla-eval/src/tool/strict_analysis.rs`) accepts only these reads before the parameter:

1. A number or a string.
2. A variable that no `INSTANCE` replaces.
3. A constant that no `INSTANCE` replaces and that the `.cfg` gives a value.
4. A strict parameter. Across ordered operands, the indices of new parameters increase in read order (`scan_ordered_seq`).

A function application `f[a]` scans only `f`. TLC checks that `f` is a function before it reads `a`.

An operator has strict parameters only when its body is pure. `OpPurity` gives the purity of each callee by call-graph SCC, so a recursive operator and its callers can have strict parameters (`03-Performance/OP-PURITY-SCC.md`). The conditions in this section apply to them without change.

A parameter of an enclosing operator can be a lazy value that fails or has an effect. A second scan also reads through such parameters (`tla-eval/src/tool/strict_cond.rs`):

1. The second scan records each enclosing parameter that it reads.
2. `NodeInfo::strict_if_concrete` keeps the second mask and the recorded parameters, if the mask is different.
3. At run time, `strict_mask_in` uses the second mask only when each recorded parameter has a value that is not `Ext`, `Undef` or `Null`.
4. Otherwise the first mask applies.

## 4. Fast paths

| Fast path | Condition |
| :--- | :--- |
| Strict parameters in `eval_appl` | Conditions 1 to 3. |
| Compiled operator (`eval_compiled`) | Strict arguments: conditions 1 to 3. Other arguments must be pure. |
| Compiled operator bail | A strict argument is not evaluated again. The body runs with the values already computed. |
| Strict `LET` definitions in `eval_let_in` | Conditions 1 and 2. A pure definition at `VariableLevel` or lower is stored at its first read. |
| `LET` definition read in the next state | `detect_let_masks` clears pure and strict bits for definitions read under next-state or temporal operators (`let_primed.rs`). The interprocedural scan handles parameters, nested `LET`, `SubstIn`, and over-64 definitions. |
| Strict `LET` definitions in `get_next_states_let` | Condition 2. This path always has a complete `s0` and an `s1`. |
| Strict `LET` definitions in the `ENABLED` `LET` path (`enabled_let`) | Condition 2, and `s0` is complete (`fully_assigned`). `ENABLED` passes on the `s0` of its caller, which is partial in `Init`. |
| Liveness setup (`ast_to_live`, `tla-check`) | It evaluates with an empty `s0` and an empty `s1`, as `Tool.eval(expr, c, s0)` of TLC `1.7.4` does. Thus condition 1 fails, and a lazy argument is stored at its first read. |
| Pure argument check (`pure_argument`) | A bound name must hold a concrete value (not `Ext`, `Undef` or `Null`). A bound lazy value is pure only when `s1` is not null, the value is cachable and stored with a concrete value, and the call is not under `ENABLED`. An unbound name is not pure. A free variable is pure only when `s0` is complete and the read is not primed. |

## 5. Goldens and ledger

| Fixture | Ruler | TLC `1.7.4` | TLC `1.8.0` | Covers |
| :--- | :--- | :--- | :--- | :--- |
| `LazyArgLiveness` | `check-fixtures`, `tlc18` | `75` | `75` | Case A: no eager argument in an empty state. |
| `LazyArgForward` | `check-fixtures`, `tlc18` | `12` | `12` | Case B: a forwarded action-level argument is read at each read. |
| `LazyArgPrimed` | `check-fixtures`, `tlc18` | `0` | `0` | Case C: a primed call reads its argument at each read. |
| `LazyArgPrimedForward` | `check-fixtures` | `0` | `0` | A primed forwarded call. |
| `LazyArgInitPartial` | `check-fixtures`, `eval-fixtures` | `75` | `75` | No eager argument before all variables have values. |
| `LazyArgOuterParam` | `check-fixtures` | `12` | `12` | A parameter of an enclosing operator stops the strict prefix. |
| `LazyArgOuterParamError` | `check-fixtures`, `eval-fixtures` | `75` | `75` | Same, with the error of the enclosing parameter first. |
| `LazyArgSubstOrder` | `check-fixtures`, `eval-fixtures` | `0` | `0` | A variable that `INSTANCE` replaces stops the strict prefix. |
| `LazyArgSubstPass` | `check-fixtures` | `12` | `12` | Same, with an effect in the replaced variable. |
| `LazyArgSubstUnread` | `check-fixtures` | `12` | `12` | A compiled operator does not read an unused replaced variable. |
| `LazyArgSubstUnreadError` | `check-fixtures`, `eval-fixtures` | `0` | `0` | Same, with an error in the replaced variable. |
| `Order1`, `Order2` (probe specs) | unit test `a_strict_argument_after_a_lazy_one_is_not_evaluated_first` | `0` | `0` | A strict argument after a lazy one keeps the read order. |
| `LiveOpLazyArg` (probe spec) | unit test `an_operator_argument_is_kept_after_its_first_read` | `0` | `13` | The jars disagree. The liveness setup follows TLC `1.7.4`. |
| `LazyArgCache` | `tlc18`, `known.tsv` | `0` | `12` | The jars disagree. `tlc-rs` follows TLC `1.7.4`. |
| `LazyArgCacheSwap` | `tlc18`, `known.tsv` | `0` | `12` | Same, with the parameters in the other order. |
| `LazyArgDisjuncts` | `tlc18`, `known.tsv` | `3` distinct | `4` distinct | Same, across disjuncts. |

1. The `1.7.4` goldens come from `oracle-run --repeat 2`, `check-oracle` and `eval-oracle`.
2. The `tlc18` expected texts come from `tlc18-oracle`.
3. Where the jars disagree, `known.tsv` records the `tlc-rs` text. `tlc-rs` follows TLC `1.7.4`, the rule of its own lazy path.

## 6. Measurements

1. The ignored test `micro_benchmark_strict_shapes` (`tla-eval/src/tool/strict_shape_bench.rs`) times five small specs in one process. It runs no model check.
2. The owner runs all model check timings on the RNO cluster.
3. Do not claim an 8-worker result from a laptop.
