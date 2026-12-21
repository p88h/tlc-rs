---
title: LazyValue Cache Rule (TLC 1.8.0)
project: tlc-rs
version: post-v0.4.0
updated: 2026-12-21
---

# LazyValue Cache Rule (TLC `1.8.0`)

Issue: `#112`.

## 1. Purpose

1. TLC evaluates an operator argument and a `LET` definition lazily (`LazyValue`).
2. `TLCSet`, `TLCGet`, `Print` and `RandomElement` make the number of evaluations visible.
3. `tlc-rs` follows the TLC `1.8.0` rule for when a lazy value is evaluated again.
4. Strict fast paths evaluate an argument eagerly only when the `1.8.0` rule gives the same result.

## 2. Rule in TLC `1.7.4` and TLC `1.8.0`

| Item | TLC `1.7.4` (`5a47802`) | TLC `1.8.0` (`7c00e6c`) |
| :--- | :--- | :--- |
| `s1` is null | Evaluate again, keep nothing (`Tool.java:1531`). | Evaluate with `TLCState.Null`, keep nothing (`Tool.java:1953`). |
| `ENABLED` or uncachable | Evaluate again, keep nothing (`Tool.java:1533`). | No `ENABLED` case. The control flags are part of the key. |
| Reuse | First stored value, for the life of the value (`LazyValue.java:70-79`). | Stored value if the states and control agree (`LazyValue.java:164-175`). |
| Store | Only if level is `<= ConstantLevel` (`Init`) or `<= VariableLevel` (`Tool.java:1617-1628`). | Always, with copies of `s0` and `s1` (`LazyValue.java:191-204`). |
| State agreement | Not used. | Every variable set in the stored state has an equal value (`TLCState.java:259-291`). |
| Control agreement | Not used. | Equal after ignoring `KeepLazy`, `Init` and `Const` (`EvalControl.java:108-128`). |
| `getInitStates` | Stored value if one exists (`Tool.java:492-499`). | `getCachedValue(ps, null, Clear)` (`Tool.java:611-617`). |
| `getNextStates` | Stored value if one exists (`Tool.java:965-971`). | `getCachedValue(s0, s1, Clear)` (`Tool.java:1147-1153`). |
| Argument binding | A bound `LazyValue` is passed on (`SymbolNodeValueLookupProvider.java:89-101`). | Always a new `LazyValue` (`SymbolNodeValueLookupProvider.java:124-131`). |
| Threads | One field `val`, written without a lock. | One `volatile Cache` entry, replaced as a whole (`LazyValue.java:99-123`). |

1. A prime evaluates its argument with `s1 = TLCState.Null` (`Tool.java:2759`).
2. Thus a lazy value read under a prime does not use the cache.
3. An empty stored state agrees with every state, also with `TLCState.Null`.

## 3. Design in `tlc-rs`

| Part | File | Role |
| :--- | :--- | :--- |
| `LazyCache` | `tla-eval/src/values/lazy_cache.rs` | Holds the value, the two states and the control flags. |
| `StateCopy` | `tla-eval/src/state_copy.rs` | The state copy that the cache keeps, and the port of `TLCState.isSubset`. |
| `eval_lazy` | `tla-eval/src/tool/eval_appl.rs` | Port of `evalAppl` and `LazyValue.getValue`. |
| `eager_is_unobservable` | `tla-eval/src/tool/eager_args.rs` | Tells when an eager argument equals the lazy one. |

### 3.1 State copies

1. A state with no variable set is not kept. It agrees with every state.
2. A complete state is kept as its `Arc` snapshot. A copy is one reference count.
3. A partial state is kept as the list of its set variables.
4. Thus the cache does not share the live next state, and a later bind does not copy it.
5. The cache compares the `Arc` pointer first, then the shared value slice.
6. Then the cache compares the values one variable at a time, identity first, as `Objects.equals` does.
7. A value comparison that fails counts as a miss, as `PartialBoolean.MAYBE` does.

### 3.2 Thread safety

1. The first entry goes into a `OnceLock`. A reader reads it without a lock.
2. A later entry with other states replaces the current entry under a `Spin` lock.
3. After a replacement, readers read only the latest entry, as TLC does.
4. Only the first entry can lend a reference (`lend_for`). A replaced cache lends nothing.
5. The code adds no `unsafe` block to `tla-eval`.

### 3.3 Lazy values that ignore the next state

1. `closed_lazy_nodes` (`tla-eval/src/tool/closed_pure.rs`) marks operator arguments and `LET` bodies.
2. A marked expression has a level of `VariableLevel` or lower.
3. It has no prime, `UNCHANGED`, `ENABLED` or temporal operator, also in the operators it calls.
4. It calls only methods of `Naturals`, `Integers`, `FiniteSets` and `Sequences`.
5. It reads no constant or variable that an `INSTANCE` replaces.
6. A closed expression reads no formal parameter of an enclosing operator.
7. A parameter expression reads such parameters. The analysis keeps their list in `NodeInfo::pure_params`.
8. A lazy value of a parameter expression ignores `s1` only when each listed parameter has one of these bindings:
   1. A value that is not `Ext`, `Undef` or `Null`.
   2. A lazy value that ignores `s1` by the same rule.
9. `LazyValue::is_s1_free` finds the result at the first store and keeps it in an `AtomicU8`.
10. A lazy value that ignores `s1` keeps no copy of `s1`. It compares `s0` and the control flags only.
11. TLC `1.8.0` evaluates such a value again when `s1` changes. The new value is equal and the evaluation has no effect.
12. Thus the reuse is not observable. It removes most state copies and evaluations in the next-state relation.
13. A store does not examine the rule when `s1` has no variable set. The key is the same in both cases.

### 3.4 Argument pass-through

1. TLC `1.8.0` makes a new `LazyValue` for each argument (`SymbolNodeValueLookupProvider.java:124-131`).
2. `get_val` (`tla-eval/src/tool/lookup.rs`) passes on a bound lazy value that ignores `s1`.
3. The argument must be a reference without operands to a symbol that is not a variable.
4. A read of the passed value gives the same value as a read of a new value, and has no effect.
5. The pass-through is off when the call stack or the coverage recorder is on.

## 4. Fast Paths

An eager argument is equal to the lazy argument when all conditions are true:

1. `s1` is not null. Otherwise TLC evaluates the argument at each read.
2. `s0` has a value for each variable. Otherwise a variable read can fail before the argument.
3. The strict analysis proves that the body reads the parameter before any other read that can fail or have an effect.

For condition 3, `scan_infallible_prefix_u64` (`tla-eval/src/tool/strict_analysis.rs`) accepts only these reads before the parameter:

1. A number or a string.
2. A variable that no `INSTANCE` replaces.
3. A constant that no `INSTANCE` replaces and that the `.cfg` gives a value.
4. An earlier strict parameter, in parameter order.

The scan stops at all other reads. For example, it stops at a parameter of an enclosing operator, because that parameter is a lazy value that can fail or have an effect. It also stops at a variable or constant that an `INSTANCE` replaces with an expression.

A parameter of an enclosing operator can be a lazy value that fails or has an effect. A second scan also reads through such parameters (`tla-eval/src/tool/strict_cond.rs`):

1. The second scan records each enclosing parameter that it reads.
2. `NodeInfo::strict_if_concrete` keeps the second mask and the recorded parameters, if the mask is different.
3. At run time, `strict_mask_in` uses the second mask only when each recorded parameter has a value that is not `Ext`, `Undef` or `Null`.
4. Such a read cannot fail and has no effect. Otherwise the first mask applies.
5. `eval_appl`, `eval_compiled` and `eval_let_in` use the second mask. `get_next_states_let` and `ENABLED` keep the first mask.

| Fast path | Condition now |
| :--- | :--- |
| Strict parameters in `eval_appl` | Conditions 1 to 3. |
| Strict `LET` definitions in `eval_let_in` | Conditions 1 to 3. |
| Strict `LET` definitions in `get_next_states_let` (`next.rs`) | Conditions 1 to 3. The next-state relation always has a complete `s0` and an `s1`. |
| Strict `LET` definitions in `bind_let_mask` under `ENABLED` (`enabled_unchanged.rs`) | Conditions 1 to 3. `ENABLED` always has a complete `s0` and an `s1`. |
| Compiled operator (`eval_compiled`) | Strict arguments need conditions 1 to 3. Other arguments must be pure. |
| Compiled operator bail | A strict argument is not evaluated again. The body runs with the values already computed. The purity of a strict argument is examined only at the bail, after its evaluation. |
| Borrowed lazy value (`borrow_value`) | The stored entry agrees with `s0`, `s1` and the control flags. |
| Pure argument check (`pure_argument`, `pure_s0_pred_arg`) | A lazy argument is pure only when its stored entry agrees. A variable or constant that the context binds to a lazy value is pure only under the same rule. A free variable is pure only when `s0` is complete. A free constant is pure only when the `.cfg` gives it a value. |

## 5. Goldens and Ledger

| Fixture | Ruler | TLC `1.7.4` | TLC `1.8.0` | Covers |
| :--- | :--- | :--- | :--- | :--- |
| `LazyArgLiveness` | `check-fixtures`, `tlc18` | `75` | `75` | No eager argument in an empty state. |
| `LazyArgForward` | `check-fixtures`, `tlc18` | `12` | `12` | A forwarded argument is read once. |
| `LazyArgPrimed` | `check-fixtures`, `tlc18` | `0` | `0` | A primed call reads its argument at each read. |
| `LazyArgPrimedForward` | `check-fixtures` | `0` | `0` | A primed forwarded call. |
| `LazyArgInitPartial` | `check-fixtures`, `eval-fixtures` | `75` | `75` | No eager argument before all variables have values. |
| `LazyArgOuterParam` | `check-fixtures` | `12` | `12` | A parameter of an enclosing operator stops the strict prefix. |
| `LazyArgOuterParamError` | `check-fixtures`, `eval-fixtures` | `75` | `75` | Same, with the error of the enclosing parameter first. |
| `LazyArgSubstOrder` | `check-fixtures`, `eval-fixtures` | `0` | `0` | A variable that `INSTANCE` replaces stops the strict prefix. |
| `LazyArgSubstPass` | `check-fixtures` | `12` | `12` | Same, with an effect in the replaced variable. |
| `LazyArgSubstUnread` | `check-fixtures` | `12` | `12` | A compiled operator does not read an unused replaced variable. |
| `LazyArgSubstUnreadError` | `check-fixtures`, `eval-fixtures` | `0` | `0` | Same, with an error in the replaced variable. |
| `LazyArgCache` | `tlc18` | `0` | `12` | The `1.8.0` cache keeps the value for equal states. |
| `LazyArgCacheSwap` | `tlc18` | `0` | `12` | Same, with the parameters in the other order. |
| `LazyArgDisjuncts` | `tlc18` | `3` distinct | `4` distinct | A stored partial next state across disjuncts. |

1. The `1.7.4` goldens come from `oracle-run --repeat 2`, `check-oracle` and `eval-oracle`.
2. The `tlc18` expected texts come from `tlc18-oracle`.
3. `known.tsv` records only the output differences that are not part of this rule.
4. On `next`, `check-fixtures` fails `9` of these cases, `eval-fixtures` fails `4`, and `tlc18-check` reports `6` changed cases.

## 6. Measurements

Laptop, Apple Silicon, `-workers 1 -fp 0 -seed 1`, runs of `next` (`fd6e3ed`) and this change interleaved.

| Spec | Distinct states | `next` median | Change median | Ratio |
| :--- | ---: | ---: | ---: | ---: |
| `test-model/suite/test27` (`5` runs) | `63,504` | `0.598 s` | `0.568 s` | `0.950` |
| `test-model/pcal/StarkMutex` (`5` runs) | `23,168` | `0.370 s` | `0.367 s` | `0.992` |
| `test-model/pcal/MacroQuicksort` (`3` runs) | `31,092` | `3.098 s` | `2.945 s` | `0.951` |
| `test-model/pcal/MacroRealQuicksort` (`3` runs) | `27,336` | `7.155 s` | `6.881 s` | `0.962` |
| `examples/07-sap-pricing-br-2027/SapPricingBr27UfStCnae` (`3` runs) | `6,186,240` | `35.87 s` | `35.69 s` | `0.995` |

1. Without section 3.3, the `SapPricingBr27UfStCnae` run was `6` to `11` % slower. The state copies of the next state caused the cost.
2. The ignored test `micro_benchmark_cache_hit_reads` measures one cache hit at about `3` ns. The `1.7.4` `OnceLock` read takes about `0.5` ns.
3. Do not claim an 8-worker result from a laptop.
4. The ignored test `micro_benchmark_lazy_shapes` (`tla-eval/src/values/lazy_shape_bench.rs`) times three small specs in one process. It runs no model check.

| Shape | Path | `next` | Commit `9439d2d` | This change |
| :--- | :--- | ---: | ---: | ---: |
| `LazyShapeReplay` (recursive operator, `LET`) | invariant | `1.00` | `1.60` | `1.09` to `1.12` |
| `LazyShapePick` (`LET` and arguments with an enclosing parameter) | next state, `TLARS_ACT_IR=0` | `1.00` | `1.15` (with section 3.4) | `1.03` to `1.05` |
| `LazyShapeDeep` (no lazy value) | next state | `1.00` | `1.00` | `1.00` |

5. The ratios are medians of `5` interleaved runs on a laptop with other load. The noise is about `3` %.
6. The remaining cost is the key work of each store and read: the `s0` reference count, the key compare and the larger entry.
7. The owner runs all model check timings on the RNO cluster.
