---
title: v0.4.0 F2 Finite Types and Flat Layout
project: tlc-rs
version: v0.4.0
updated: 2026-12-13
---

# v0.4.0 F2 Finite Types and Flat Layout

Baseline: `tlc-rs` v0.3.0. Branch: `feat/eval-f2-layout`, stacked on `feat/eval-f1-actions`.

## 1. Problem

1. The state is a tree of `Value` objects behind `Arc` pointers.
2. A compiled engine needs a state of fixed size without pointers.
3. The layout must keep the `Fp64` of the `Value`.

## 2. Boundaries

1. No external crates.
2. The crate `tla-layout` depends only on `tla-value` and `tla-intern`.
3. The inference lives in `tla-eval`. It reads only the INVARIANT conjuncts `var \in Set`.
4. A model outside the subset is refused with the exact reason. No silent fallback.
5. Keep every source file at `540` lines or fewer.

## 3. Delivered

| Part | Content |
| :--- | :--- |
| `tla-layout` | `FiniteType`, `Universe`, `Domain`, `StateLayout`: encode, decode, `Fp64`. |
| `ToolInner::infer_layout` | Type of each variable from `x \in S` conjuncts of the INVARIANTs. |
| `dump::layout_probe` | Bounded search. Checks round trip and `Fp64` of every state. |
| `xtask layout-check` | Runs the probe for each spec in a child process with a timeout. |

Supported types:

| Type | Slots |
| :--- | :--- |
| Boolean, integer range, string enum, model value enum | 1 |
| Function over interval or scalar keys | keys times range |
| Record, tuple | sum of fields |
| Subset of a scalar universe | bitmask, 64 elements per slot |

## 4. Measurements

Probe: 3000 states per spec, `-fp 0` polynomial.

| Corpus | Equal | Refused | Skipped | Divergent |
| :--- | ---: | ---: | ---: | ---: |
| Slow-17 | 4 | 13 | 0 | 0 |
| tlaplus Examples (206 cfg) | 26 | 114 | 66 | 0 |

1. Every encoded state round trips. `Fp64` is identical to the `Value` path.
2. The unit corpus has `11` tests. The probe has `2` integration tests.

## 5. Gate finding

The four gate models are all refused.

| Model | Reason |
| :--- | :--- |
| `ElevatorSafetyMedium`, `ElevatorSafetyLarge` | `SUBSET` of records, and the union `Floor \cup Elevator` mixes integers and model values. |
| `MCKVSSafetyMedium` | The invariant types `tx` with `\subseteq`, not `\in SUBSET`. |
| `dijkstra-mutex` | No invariant gives a type. Types need Init and Next. |

## 6. Gaps to close

| Id | Gap | Cost |
| :--- | :--- | :--- |
| `G-1` | Accept `x \subseteq S` as `x \in SUBSET S`. | Low |
| `G-2` | `SUBSET` of a composite universe (bitmask over enumerated records). | Medium |
| `G-3` | Union types with a tag slot (`Floor \cup Elevator`). | Medium |
| `G-4` | Bounded sequences (`Seq(S)` with a length bound). | Medium |
| `G-5` | Types from Init and Next when no type invariant exists. | High. Needs an owner decision on soundness. |
