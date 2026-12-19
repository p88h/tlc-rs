---
title: Ext Kind Tag and Method Tail Flag
project: tlc-rs
version: v0.4.0
updated: 2026-12-19
---

# Ext Kind Tag and Method Tail Flag

Issue: `#91`.

## 1. Problem

1. Each `::of` helper on `Value::Ext` called `as_any().downcast_ref::<T>()`.
2. That call is a vtable call and a `TypeId` compare.
3. One operator application ran it up to three times.

## 2. Change

| Phase | Site | Change |
| :--- | :--- | :--- |
| A | `tla-eval/src/tool/node_info.rs` | `NODE_FLAG_TAIL_METHOD` marks a symbol whose resolved tail is a `MethodValue`. |
| A | `tla-eval/src/tool/eval_appl.rs` | `eval_appl_impl` tests the flag before `lookup_cutoff_ref`. |
| B | `tla-value/src/ext.rs` | `ExtCell { kind, obj }` holds the kind tag next to the object. |
| B | `tla-value/src/ext.rs` | `ExtCell::cast<T>` compares the tag before `downcast_ref`. |
| B | `tla-value/src/ext.rs` | `ExtCell::is_op_value` reads the tag (`kind::is_op_kind`). |

1. `Value::Ext(Arc<ExtCell>)` keeps the one-field form.
2. `size_of::<Value>()` stays `16` bytes.
3. The code uses no `unsafe` block.

## 3. Parity rules

1. The tag comes from `ExtKind::KIND`, one constant for each type. Equal values get equal kinds.
2. The shortcut runs only when `!c.may_bind(op_node)`. Bindings keep priority.
3. Coverage and call-stack recording keep the old path.
4. Fingerprints, liveness and output text do not change.

### 3.1 Why rule 2 is necessary

1. `INSTANCE M WITH F <- Mine` binds the `OpDecl` of `F` in the context.
2. A `.cfg` line `F <- Len` gives that same `OpDecl` a `MethodValue` tail.
3. Without rule 2, `I!K` reads the `Len` tail and ignores the binding `Mine`.
4. TLC reads the binding first, so `I!K` gives `42`.

### 3.2 Why a `<-` override needs no extra rule

1. The shortcut and the old path read the same `info.tail`.
2. When `c.may_bind(op_node)` is false, `lookup_cutoff_ref` returns `None`.
3. Then the old path also falls through to `info.tail`.
4. Thus the flag stays on for `<-` targets such as `MyLen <- Len`.

## 4. Goldens

| Fixture | Case | Role |
| :--- | :--- | :--- |
| `InstanceOverrideBind` | `F <- Len` in the `.cfg` and `INSTANCE ... WITH F <- Mine`. | Fails when rule 2 is removed. |
| `LetShadowModuleOp` | A `LET` shadows an operator of a named `INSTANCE`. | General parity guard. |
| `OverrideOpMethod` | `Add <- Mul` and `MyLen <- Len` in the `.cfg`. | General parity guard. |

1. The `v1.7.4` jar produced each golden through `eval-oracle`, `oracle-run --repeat 2` and `check-oracle`.
2. The rows are in `xtask/eval-fixtures/manifest.tsv` and `xtask/check-fixtures/check-corpus.tsv`.
3. `InstanceOverrideBindInner.tla` is the instantiated module. It has no `.cfg`.
4. A `LET` definition is a new `OpDef` node with no `MethodValue` tail. It does not reach rule 2.

## 5. Micro-benchmark

Run `cargo test --release -p tla-eval --lib ext_kind_of_micro_benchmark -- --ignored --nocapture`.

| Build | `ns` per call (5 runs) |
| :--- | :--- |
| `76f2a7a` | `1.170` to `1.248` |
| This change | `0.736` to `0.841` |

1. The loop makes `10^7` calls of `LazyValue::of` and `MethodValue::of` over `8` mixed values.
2. Scope: one Apple laptop, one session. Do not extrapolate to other hosts.
