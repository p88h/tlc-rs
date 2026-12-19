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
| Boolean, integer range, enum of integers, strings and model values | 1 |
| Function over interval or scalar keys | keys times range |
| Record, tuple | sum of fields |
| Subset of any enumerated universe, scalar or composite | bitmask, 64 elements per slot |

## 4. Measurements

Probe: `-fp 0` polynomial. Declared mode uses 3000 states. Learned mode learns from 2000 states and checks up to 20000.

| Class | Meaning |
| :--- | :--- |
| equal | Layout from the INVARIANT sets. Every state round trips. |
| learned | Layout from sampled states. Every checked state is inside. |
| guard | Layout from sampled states. A later state left the layout. The probe counts it. |
| refused | No layout. The reason names the variable. |

| Corpus | Equal | Learned | Guard | Refused | Skipped | Divergent |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| Slow-17 declared | 9 | 0 | 0 | 8 | 0 | 0 |
| Slow-17 learned | 9 | 0 | 6 | 1 | 0 | 0 |
| Examples (206 cfg) declared | 35 | 0 | 0 | 105 | 66 | 0 |
| Examples (206 cfg) learned | 35 | 66 | 35 | 3 | 66 | 0 |

1. Every encoded state round trips. `Fp64` is identical to the `Value` path.
2. The unit corpus has `18` tests. The probe has `4` integration tests.
3. The skipped specs fail to construct. The cause is not the layout.

## 5. Gate finding

All four gate models have a layout.

| Model | Source | State |
| :--- | :--- | :--- |
| `ElevatorSafetyMedium`, `ElevatorSafetyLarge` | Declared | Equal. 22 and 18 slots. |
| `MCKVSSafetyMedium` | Declared | Equal. 14 slots. |
| `dijkstra-mutex` | Learned | 300000 states, 0 outside, 21 slots. Needs a window of 20000 states. A window of 2000 misses 256 `pc` labels. |

## 6. Gaps

| Id | Gap | State |
| :--- | :--- | :--- |
| `G-1` | Accept `x \subseteq S` as `x \in SUBSET S`. | Closed |
| `G-2` | `SUBSET` of a composite universe. | Closed. Bitmask over the sorted members. |
| `G-3` | Mixed universes (`Floor \cup Elevator`). | Closed. One enum slot, no tag. |
| `G-4` | Sequences. | Closed for up to 8 distinct lengths. A union variant per length. |
| `G-5` | Types from sampled states, with a guard. | Closed. `StateShape` learns, `encode` returns `Outside` with the variable name. |

## 7. Types added in this step

| Type | Slots |
| :--- | :--- |
| Union of up to 8 variants | 1 tag slot plus the widest variant. |
| Tuple with mixed element types | Sum of elements. |

## 8. Risk for F3 and F4

1. A learned layout is a sample. A later state can leave it.
2. The engine must stop with an explicit error. It must not fall back without a message.
3. Six of the 17 Slow-17 models hit the guard. The causes are late integers and growing sets of messages.
4. F4 needs an owner decision. Options: wider learning window, or a restart with a widened layout.
