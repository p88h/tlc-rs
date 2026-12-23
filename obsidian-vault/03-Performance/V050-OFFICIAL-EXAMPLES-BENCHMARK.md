---
title: v0.5.0 Official tlaplus/Examples and Leslie Lamport Benchmark Report
project: tlc-rs
version: v0.5.0
updated: 2026-12-23
---

# v0.5.0 Official `tlaplus/Examples` and Leslie Lamport Benchmark Report

## 1. Executive Summary (5W2H)

| Field | Value |
| :--- | :--- |
| **WHO** | `Java TLC 1.8.0` (`rev 7c00e6c`), `tlc-rs` (0 external crates), and `tlc-rs-jit` (Cranelift `Auto`) |
| **WHAT** | Two benchmark campaigns over official `tlaplus/Examples` models, including Leslie Lamport specifications |
| **WHERE** | `next` commit `00ed6cf` (includes PRs `#121`, `#122`, `#123`, and `#125`) |
| **WHEN** | Campaign 1 (`2026-12-22`), Campaign 2 (`2026-12-22` to `2026-12-23`, sequential `10h18m`) |
| **WHY** | Measure parity, wall time, and Peak RSS before the `v0.5.0` Release Candidate cut |
| **HOW** | Sequential isolated runs with `-fp 0 -seed 1 -noGenerateSpecTE` and `/usr/bin/time -l` |

Across both campaigns, `tlc-rs` and `tlc-rs-jit` produced `0` semantic mismatches on every completed model.
In Campaign 2 (`-workers 4`, `n = 18` completed), `tlc-rs-jit` ran `2.18x` faster in aggregate than `TLC 1.8.0` (`6.47x` median).
It used `13.1x` less median Peak RSS (`229.7 MiB` vs `3,001.9 MiB`), while `tlc-rs` used `25.6x` less (`117.4 MiB`).
On the `7` models compiled purely by `flat-jit`, `tlc-rs-jit` ran `22.99x` faster than `TLC 1.8.0` and `4.03x` faster than `tlc-rs`.

## 2. Test Environment and Methodology

| Parameter | Value |
| :--- | :--- |
| Hardware | Apple M5 (`10` CPU cores, `32 GiB` unified RAM) |
| Operating system | macOS `27.2.1` (`BuildVersion: 26B131`) |
| Rust toolchain | `rustc 1.100.1` (`20ddd0171 2026-11-25`, release `lto = "fat"`) |
| Java runtime | OpenJDK `21.0.12` (Homebrew 64-bit, `-XX:+UseParallelGC`) |
| Oracle jar | `tla2tools-1.8.0.jar` (`TLC2 rev 7c00e6c`, `-Duser.language=en -Duser.country=US`) |
| Common flags | `-fp 0 -seed 1 -noGenerateSpecTE -metadir <isolated_dir>` |
| Timeout isolation | `subprocess.Popen(..., start_new_session=True)` with `os.killpg(pid, SIGKILL)` |
| Memory measurement | Peak RSS (`maximum resident set size`) via `/usr/bin/time -l` |

1. Run each engine sequentially inside a clean temporary directory copy of the model folder.
2. Delete the working directory and `-metadir` after each run.
3. Checkpoint JSON metrics atomically after every single engine run.
4. Do not run parallel compilation or other benchmarks during timing runs.

## 3. Campaign 1 — Full Official Corpus (`245` Models, `-workers 1`, `20s` Cap)

Campaign 1 ran on `next` prior to PR `#123` and `#125` to establish full-corpus coverage against `TLC 1.8.0`.

| Metric | Value |
| :--- | :--- |
| Total paired `.cfg` configurations | `245` |
| Completed in `TLC 1.8.0` (`<= 20s`) | `203` (`42` timed out) |
| Searched models in `TLC 1.8.0` | `132` (`125` non-zero distinct states) |
| `exit` + `dist` parity (`tlc-rs` vs `TLC 1.8.0`) | `131/132` (`TokenRing` uses `ALIAS` cfg keyword, exit `151`) |
| `tlc-rs` vs `tlc-rs-jit` parity (`exit`/`dist`/`depth`) | `244/245` (`bosco` timed out on `tlc-rs`, finished in `17.18s` on `tlc-rs-jit`) |
| `flat-jit` activations in `Auto` mode | `26` (`21` pure `0`-fallback, `5` hybrid) |

### 3.1 Aggregate Speedups (`124` Matched Non-Zero Searched Models)

| Engine | Total Wall Time | Aggregate Speedup | Median Speedup | Max Speedup (Model) |
| :--- | ---: | ---: | ---: | ---: |
| `Java TLC 1.8.0` | `198.19s` | `1.00x` | `1.00x` | — |
| `tlc-rs` | `84.08s` | `2.36x` | `24.67x` | `53.92x` (`Prisoner`) |
| `tlc-rs-jit` | `88.71s` | `2.23x` | `7.25x` | `21.34x` (`MCFlashWithMutexLive`) |

On the `78`-model Leslie Lamport subset (`45` searched, `40` non-zero, `10` timeouts), parity reached `45/45`.
Total Lamport wall time fell from `37.61s` (`TLC 1.8.0`) to `6.30s` (`tlc-rs`, `5.97x` aggregate) and `7.92s` (`tlc-rs-jit`, `4.75x`).

### 3.2 Known Non-Semantic Differences (`16` Items)

| Count | Category | Explanation |
| :--- | :--- | :--- |
| `7` | Empty-`Init` depth (`0` vs `1`) | Format delta between `TLC 1.8.0` and pinned `TLC 1.7.4` behavior |
| `1` | `MCRealTimeHourClock` depth line | Liveness summary line format delta |
| `4` | Missing `SVG` / `SequencesExt` modules | Exit code `150` vs `255` |
| `2` | Apalache `.cfg` files | Exit code `151` vs `255` |
| `1` | `ewd426/TokenRing` | `TLC 1.8.0` `ALIAS` configuration keyword (exit `151`) |
| `1` | `2PCwithBTM` generated count | `5,019` (`flat-jit`) vs `5,841` (`tlc-rs` / `TLC 1.8.0`); identical `1,245` distinct and depth `15` |

## 4. Campaign 2 — Heavy Official Suite (`19` Models, `-workers 4`, `10800s` Cap)

Campaign 2 ran cleanly on `next` `00ed6cf` with a `3`-hour (`10800s`) timeout per engine run.
`CarTalkPuzzle/Model_3` was excluded after `Java TLC 1.8.0` exceeded `10800s` on its single-threaded `0`-state constant `ASSUME`.

### 4.1 Aggregate Results (`18` Models Completed by All Three Engines)

| Subset (`n`) | `TLC 1.8.0` | `tlc-rs` (vs `1.8.0`) | `tlc-rs-jit` (vs `1.8.0` / vs `tlc-rs`) | Median RSS (`1.8.0` / `rs` / `jit`) |
| :--- | ---: | ---: | ---: | ---: |
| All completed (`18`) | `2,356.10s` | `1,268.41s` (`1.86x` agg / `2.19x` med) | `1,078.46s` (`2.18x` agg / `6.47x` med / `1.18x` vs `rs`) | `3,001.9` / `117.4` / `229.7 MiB` |
| Flagship official (`12`) | `1,700.35s` | `267.67s` (`6.35x` agg / `2.71x` med) | `81.84s` (`20.78x` agg / `9.67x` med / `3.27x` vs `rs`) | `3,405.6` / `138.8` / `299.3 MiB` |
| `flat-jit-pure` (`7`) | `1,511.60s` | `264.61s` (`5.71x` agg / `1.96x` med) | `65.74s` (`22.99x` agg / `7.99x` med / `4.03x` vs `rs`) | `3,502.2` / `167.5` / `524.9 MiB` |
| All `flat-jit` (`8`) | `1,513.39s` | `265.14s` (`5.71x` agg / `1.96x` med) | `66.30s` (`22.83x` agg / `7.83x` med / `4.00x` vs `rs`) | `3,405.6` / `140.9` / `439.0 MiB` |
| Lamport completed (`6`) | `655.75s` | `1,000.74s` (`0.66x` agg / `2.15x` med) | `996.62s` (`0.66x` agg / `3.93x` med / `1.00x` vs `rs`) | `2,937.2` / `117.4` / `147.4 MiB` |
| Lamport excl. `SpanTree5` (`5`) | `323.52s` | `164.95s` (`1.96x` agg) | `136.33s` (`2.37x` agg / `1.21x` vs `rs`) | — |

### 4.2 Per-Model Results (`-workers 4`, `10800s` Cap)

| Group | Model | Distinct | `TLC 1.8.0` | `tlc-rs` | `tlc-rs-jit` | `rs` Spd | `jit` Spd | Mode | Depth (`1.8`/`rs`/`jit`) |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | :--- | :--- |
| lamport | `DijkstraMutex/LSpec-model` | `90,882` | `9.52s` / `2900.1M` | `1.84s` / `120.4M` | `1.67s` / `132.6M` | `5.17x` | `5.70x` | `interp` | `54`/`54`/`54` |
| lamport | `DijkstraMutex/Safety-4-proc` | `33,288,512` | `112.31s` / `4168.2M` | `48.06s` / `1219.6M` | `47.42s` / `1227.9M` | `2.34x` | `2.37x` | `interp` | `89`/`89`/`89` |
| lamport | `PaxosCommit` | `1,321,761` | `37.86s` / `3029.5M` | `19.35s` / `114.4M` | `6.89s` / `524.9M` | `1.96x` | `5.49x` | `flat-jit-pure` | `28`/`28`/`28` |
| lamport | `MCInnerSerial` | `195` | `109.70s` / `2823.0M` | `86.83s` / `60.0M` | `71.23s` / `69.3M` | `1.26x` | `1.54x` | `interp` | `5`/`5`/`5` |
| lamport | `MisraReachability/MCReachable` | `8` | `54.13s` / `985.0M` | `8.87s` / `54.4M` | `9.12s` / `64.4M` | `6.10x` | `5.94x` | `interp` | `6`/`6`/`6` |
| lamport | `SpanTreeTest5Nodes` | `410,112` | `332.23s` / `2974.4M` | `835.79s` / `151.3M` | `860.29s` / `162.3M` | `0.40x` | `0.39x` | `interp` | `5`/`5`/`5` |
| lamport | `MC_HDiskSynod` | — | `TO(10800s)` | `TO(10800s)` | `TO(10801s)` | — | — | `interp` | — |
| flagship | `bosco` | `1,072,452` | `90.25s` / `3502.2M` | `63.60s` / `110.2M` | `2.75s` / `213.9M` | `1.42x` | `32.82x` | `flat-jit-pure` | `10`/`10`/`10` |
| flagship | `ElevatorSafetyMedium` | `17,997,111` | `107.33s` / `4100.3M` | `67.35s` / `1000.6M` | `13.43s` / `2926.2M` | `1.59x` | `7.99x` | `flat-jit-pure` | `54`/`55`/`55` |
| flagship | `ElevatorLivenessMedium` | `4,122` | `3.86s` / `2178.9M` | `0.25s` / `68.1M` | `0.34s` / `245.4M` | `15.44x` | `11.35x` | `flat-jit-pure` | `36`/`36`/`37` |
| flagship | `ElevatorLivenessLarge` | `50,653` | `1082.96s` / `7639.8M` | `15.27s` / `167.5M` | `15.65s` / `353.2M` | `70.92x` | `69.20x` | `flat-jit-pure` | `39`/`40`/`40` |
| flagship | `MCKVSSafetySmall` | `3,409,605` | `25.78s` / `3309.1M` | `15.25s` / `297.1M` | `3.36s` / `661.9M` | `1.69x` | `7.67x` | `flat-jit-pure` | `23`/`24`/`24` |
| flagship | `MCKVSSafetyMedium` | `17,220,672` | `163.56s` / `4115.4M` | `83.54s` / `1055.3M` | `23.32s` / `2945.7M` | `1.96x` | `7.01x` | `flat-jit-pure` | `23`/`22`/`22` |
| flagship | `CoffeeCan1000Beans` | `501,500` | `15.24s` / `2896.9M` | `1.10s` / `372.3M` | `1.12s` / `380.2M` | `13.85x` | `13.61x` | `interp` | `1`/`1`/`1` |
| flagship | `CoffeeCan3000Beans` | `4,504,500` | `157.99s` / `7118.6M` | `13.39s` / `3231.6M` | `13.52s` / `2779.4M` | `11.80x` | `11.69x` | `interp` | `1`/`1`/`1` |
| flagship | `MCLeastCircularSubstringMedium` | `1,007,232` | `41.00s` / `3731.1M` | `1.58s` / `88.4M` | `1.63s` / `97.8M` | `25.95x` | `25.15x` | `interp` | `131`/`131`/`131` |
| flagship | `MultiPaxos_MC_small` | `343,796` | `4.15s` / `2911.6M` | `2.04s` / `79.1M` | `2.15s` / `93.8M` | `2.03x` | `1.93x` | `interp` | `28`/`28`/`28` |
| flagship | `FastPaxos` | `25,617` | `6.44s` / `2816.3M` | `3.77s` / `63.6M` | `4.01s` / `72.6M` | `1.71x` | `1.61x` | `interp` | `22`/`22`/`22` |
| flagship | `SlushSmall` | `274,678` | `1.79s` / `1334.9M` | `0.53s` / `67.2M` | `0.56s` / `163.3M` | `3.38x` | `3.20x` | `flat-jit-hybrid` | `43`/`43`/`47` |

All `18` completed models matched `exit = 0`, `gen`, `dist`, and `queue = 0` across all three engines.
Small BFS depth differences (`±1` to `±4`) reflect normal `-workers 4` scheduling order across concurrent workers.
All `7` `flat-jit-pure` runs recorded `interpreted-states=0`, `outside-layout=0`, and `trapped=0`.
`SlushSmall` ran in `flat-jit-hybrid` mode (`79,216` flat states, `195,462` interpreted states, `39,342` trapped).

## 5. Key Engineering Findings

1. **PR `#123` static AST pre-check and `250ms` `Auto` budget**: Before PR `#123`, `tlc-rs-jit` spent `201.55s` on `MCInnerSerial` inside layout learning. After PR `#123`, it refused flat mode statically and ran in `71.23s`. That is `2.83x` faster than before and uses `40.7x` less RAM than `TLC 1.8.0`.
2. **Compiled `flat-jit` scaling**: `bosco` ran `32.82x` faster than `TLC 1.8.0` and `23.13x` faster than `tlc-rs`. `ElevatorSafetyMedium` (`17.99M` distinct) ran `7.99x` faster (`5.01x` vs `tlc-rs`). `MCKVSSafetyMedium` (`17.22M` distinct with `SYMMETRY`) ran `7.01x` faster (`3.58x` vs `tlc-rs`).
3. **Interpreter liveness and memory wins**: `ElevatorLivenessLarge` ran `70.92x` faster on `tlc-rs` (`15.27s` vs `1,082.96s`) and used `45.6x` less RAM (`167.5 MiB` vs `7,639.8 MiB`). `CoffeeCan3000Beans` and `MCLeastCircularSubstringMedium` ran `11.80x` and `25.95x` faster than `TLC 1.8.0`.
4. **Post-`v0.5.0` optimization target**: `SpanTreeTest5Nodes` runs an `Init` filter over `SUBSET (SUBSET Nodes)` (`2^32` subsets) in one thread. `tlc-rs` used `19.7x` less RAM (`151.3 MiB` vs `2,974.4 MiB`), but took `835.79s` vs `332.23s` in `TLC 1.8.0`.

## 6. Reproducibility Commands

1. Build both release binaries with locked dependencies.

```bash
cargo build --release --locked -p tla-cli
cargo build --manifest-path jit/Cargo.toml --release --locked -p tlc-rs-jit
```

2. Run the automated official corpus parity script.

```bash
python3 scripts/examples-parity.py
```

3. Run all pre-release candidate gates before cutting `rc/v0.5.0`.

```bash
scripts/pre-rc-gate.sh
```
