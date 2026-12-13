---
title: v0.4.0 F0 Profile of the Slow Models and Gate G0
project: tlc-rs
version: v0.3.0
updated: 2026-12-13
---

# v0.4.0 F0 Profile and Gate G0

This note records where the `v0.3.0` binary spends time on the four slow models.
It decides gate `G0` of the v0.4.0 plan (`CD-TLCRS-012`).

## 1. Method

1. Build: `target/release/tlc-rs` `0.3.0`, `aarch64`, `macOS 27.2.1`, `10` cores.
2. Run: `-workers 4 -fp 0 -seed 1`, one model at a time, machine otherwise idle.
3. Sample: `sample <pid> 20` after a warm-up of `25` to `40` seconds.
4. Reduce: `python3 xtask/generators/sample_split.py <file>...`.
5. Attribute each worker sample to the innermost frame that matches a category.

| Category | Frames that match |
| :--- | :--- |
| `succ_gen` | `tla_eval::tool::next*`, `get_next_states*`, and all evaluation below them |
| `fingerprint` | `tla_value::fingerprint`, `state_fp`, `symmetry_fp`, `fp64` |
| `store` | `tla_check::store` (fingerprint set, codec, decode, `lz4`) |
| `other` | Everything else (invariants, drops, queue) |

Run the capture with `xtask/generators/profile_slow_models.sh`.

## 2. Result (share of worker samples)

| Model | `succ_gen` | `fingerprint` | `store` | `other` | Idle |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `ElevatorSafetyMedium` | `82.1%` | `9.4%` | `5.6%` | `2.8%` | `0%` |
| `MCKVSSafetyMedium` | `74.9%` | `13.6%` | `9.9%` | `1.6%` | `0%` |
| dijkstra `MC.cfg` | `69.3%` | `10.4%` | `16.1%` | `4.3%` | `0%` |
| `ElevatorSafetyLarge` | `77.3%` | `11.7%` | `8.1%` | `2.9%` | `0%` |

The four workers stay busy in every run.
The cost is compute, not lock wait.

## 3. Top self-time symbols

| Model | Top symbols (self samples) |
| :--- | :--- |
| `ElevatorSafetyMedium` | `eval_borrowed` `5588`, `eval_impl` `4483`, `fingerprint_body` `2655`, `eval_function_op` `2563` |
| `MCKVSSafetyMedium` | `probe_bucket` `4141`, `eval_borrowed` `4139`, `fingerprint_body` `2920`, `eval_impl` `2473` |
| dijkstra `MC.cfg` | `eval_borrowed` `7139`, `probe_bucket` `4719`, `fingerprint_body` `4002`, `get_next_states_switch` `3968` |
| `ElevatorSafetyLarge` | `eval_borrowed` `5197`, `eval_impl` `4046`, `fingerprint_body` `3387`, `probe_bucket` `2710` |

`MCKVSSafetyMedium` also spends `symmetry_fp` time on permutation hashing.

## 4. Gate G0 decision

| Rule | Evidence | Verdict |
| :--- | :--- | :--- |
| `succ_gen` below `40%` means attack fingerprint and store first | `69.3%` to `82.1%` | Not triggered |
| `succ_gen` sets the ceiling of F1 | Ceiling `3.3x` to `5.6x` if successor cost reached zero | F1 proceeds |

1. Proceed with F1 (action IR) and F2 (flat layout).
2. Keep fingerprint (`9.4%` to `13.6%`) and store (`5.6%` to `16.1%`) as second targets.
3. F2 flat layout also lowers fingerprint cost, because the layout hashes slots directly.
4. dijkstra `MC.cfg` has the largest store share (`16.1%`). Review `probe_bucket` after F2.
5. Do not expect more than `3x` overall from F1 alone. Gate `G1` measures the real gain.

## 5. IR coverage on `ElevatorSafetySmall` (input for F1)

The run used `--features ir-stats` and `TLARS_IR_STATS=1`.

| Metric | Value |
| :--- | ---: |
| Generated states | `14296` |
| `eval` calls | `2692932` (`188` per generated state) |
| Operator applications | `2625440` |
| Defined operators with an IR | `3` of `57` (`TypeInvariant`, `SafetyInvariant`, `Init`) |
| IR hits on `Next` operators | `0` of `210732` attempts |

Constructs that stop the current IR compiler on the `Elevator` actions:

| Opcode | Construct | Example in `Elevator.tla` |
| :--- | :--- | :--- |
| `OPCODE_NRFS` | Function definition `f[x \in S] == ...` | `CanServiceCall`, `PeopleWaiting` |
| `OPCODE_EXC` | `EXCEPT` | `PersonState' = [PersonState EXCEPT ![p] = ...]` |
| `OPCODE_RC` | Record constructor | `[floor \|-> ..., direction \|-> ...]` |
| `OPCODE_SOA` | Set map `{e : x \in S}` | `destinations` |
| `OPCODE_SSO` | Set filter `{x \in S : P}` | `gettingOff`, `stationary` |
| `CHOOSE` | `CHOOSE x \in S : P` | `DispatchElevator` |
| Argument class | Operator arguments are limited to `Int` and `Bool` | `p`, `e`, `c` are model values and records |

F1 starts with these seven items.
Each new IR node must bail with `None` on any warning, error, or lazy value, so the interpreter keeps the reference behavior.
