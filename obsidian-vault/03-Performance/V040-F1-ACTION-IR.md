---
title: v0.4.0 F1 Action IR Scope
project: tlc-rs
version: v0.4.0
updated: 2026-12-13
---

# v0.4.0 F1 Action IR

Card: `CD-TLCRS-015`. Epic: `EP-TLCRS-002`. Gate: `G1`.

## 1. Problem

1. The interpreter builds every successor by walking the syntax tree.
2. `ElevatorSafetySmall` makes `188` `eval` calls for each generated state.
3. The current IR covers `3` of `57` operators and has `0` hits on `Next`.

## 2. Value

1. Fewer instructions for each generated state.
2. A typed front end that F2 (layout) and F3 (JIT) reuse.

## 3. Boundaries

1. No external crates.
2. Compile only actions that the IR covers fully.
3. Keep the enumeration order of successors.
4. Keep the generated-state count and the distinct-state count.
5. Bail to the interpreter on any warning, error, or lazy value.
   A register read under a prime bails too, unless the register holds a bound symbol. A `LET` definition or an inlined parameter keeps the value of the current state, and TLC evaluates it again in the next state.
6. Keep every source file at `540` lines or fewer.

## 4. Acceptance criteria

| Id | Criterion |
| :--- | :--- |
| `AC1` | Primed assignment, `\E`, `UNCHANGED`, `EXCEPT` and `LET` compile to the IR. |
| `AC2` | `TLARS_IR_STATS` counts hits and refusals for each action. |
| `AC3` | Oracle parity is `17/17` on the slow models. |
| `AC4` | `eval-check`, `check-check` and `liveness-check` pass. |

## 5. Evidence

Measurement lives in the campaign `v040-compiled-engine`.
Baseline variant: `60baf623`.

## 6. Gate G1 result

Same session, 4 workers, base is the pre-F1 binary.

| Model | Base (s) | F1 (s) | Ratio |
| :--- | ---: | ---: | ---: |
| `dijkstra-mutex` 4 processors | 50.7 | 26.8 | 0.53 |
| `ElevatorSafetyMedium` | 114.6 | 65.8 | 0.57 |
| `ElevatorSafetyLarge` | 333.0 | 200.3 | 0.60 |
| `MCKVSSafetyMedium` | 103.9 | 81.8 | 0.79 |
| Slow-17 total | 1273 | 974 | 0.76 |

1. All 17 models match the jar on generated and distinct counts.
2. `eval-check` is `297/297`, also with `TLARS_ACT_IR=check`.
3. `check-check` is `267/267` with `TLARS_ACT_IR=check`.
4. `liveness-check` is `27/27`.
5. Four models gain nothing: `bosco`, `cf1s_folklore`, `MCReachable`, `MCInnerSerial`. Their actions do not compile yet.

## Provenance

| File | Origin |
| :--- | :--- |
| `tla-eval/src/tool/next_tail.rs` | Derived from `tlc2/tool/impl/Tool.java` (`getNextStates0`), TLA+ Tools v1.7.4, commit `5a47802b`. |

1. The original is under the MIT license. See `NOTICE`.
2. The file has no code comments, by repository rule.
