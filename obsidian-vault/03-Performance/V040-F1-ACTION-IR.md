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
6. Keep every source file at `540` lines or fewer.

## 4. Acceptance criteria

| Id | Criterion |
| :--- | :--- |
| `AC1` | Primed assignment, `\E`, `UNCHANGED`, `EXCEPT` and `LET` compile to the IR. |
| `AC2` | `TLARS_IR_STATS` counts hits and refusals for each action. |
| `AC3` | Oracle parity is `17/17` on the slow models. |
| `AC4` | `eval-check`, `check-check` and `liveness-check` pass. |

## 5. Evidence

Measurement lives in the ACVC campaign `v040-compiled-engine`.
Baseline variant: `60baf623`.
