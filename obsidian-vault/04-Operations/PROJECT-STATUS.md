---
title: Project Status and Verification Runbook
project: tlc-rs
version: v0.2.0
updated: 2026-12-08
---

# Project Status (`v0.2.0`)

`tlc-rs` passes all `12` parity rulers and outperforms `tla2tools.jar` (`v1.7.4`, commit `5a47802`) across desktop and cloud hosts.

## 1. Parity Summary (`12 / 12` Rulers Green)

| Ruler | Measured Result | Reference Manifest / Mode |
|---|---|---|
| `check-check` | `267 / 267` | `golden/check-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `eval-check` | `297 / 297` (`1` excluded: `UserModuleOverride`) | `golden/eval-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `cli-check` | `295 / 295`, decisions `294 / 294`, directed `87 / 0` | `golden/cli-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `pcal-port` | `89 / 89` comparable | `golden/pcal/port-baseline.tsv` (`corpus/pcal-test-model`) |
| `pcal-labels` | `93 / 93` | `golden/pcal/labels-baseline.tsv` (`corpus/pcal-test-model`) |
| `pcal-ast-raw` | `89 / 89` | `golden/pcal/ast-raw-baseline.tsv` (`corpus/pcal-test-model`) |
| `pcal-gen` | `88 / 88` | `golden/pcal/gen-baseline.tsv` (`corpus/pcal-test-model`) |
| `pcal-crc` | `10 / 10` | `golden/pcal-crc/` (`corpus/pcal-examples`) |
| `help-check` | `285 / 285` | `golden/help-seals.tsv` (`0` JVMs) |
| `liveness-check` | `104 / 104` runs at `-fp 0,3,12,46` (`1` spec excluded: `EWD840/MC`; `4` spec/fp pairs excluded: `LIVE-SYM-LATE`) | `golden/liveness-excluded.tsv` + live jar |
| `limits-check` | `18 / 18` scenarios (`0` diffs) | `xtask/limit-fixtures` + live jar |
| `robust-check` | `699` cases (`671` equal, `0` diffs, `0` panics) | `golden/robust-baseline.tsv` + live jar |

## 2. Performance Summary

### 2.1 Apple Silicon Workstation (`Apple M2 Max`, `8` P-Cores + `4` E-Cores)

| Workload & Metric | `tlc-rs` | `tla2tools.jar v1.7.4` | Ratio |
|---|---:|---:|---|
| `DieHard` (`252` states, `1` worker wall) | `0.065 s` | `0.702 s` | `10.8x` faster (`0` JVM startup) |
| `MCLamportMutex` (`1` worker wall) | `12.14 s` | `~15.0 s` | `1.24x` faster |
| `MCLamportMutex` (multi-worker wall) | `2.05 s` (`8` workers) | `3.84 s` (`12` workers) | `1.87x` faster |
| `MCLamportMutex` (total CPU time) | `16.22 s` (`8` workers) | `19.37 s` (`4` workers) | `1.19x` less CPU (`98.8%` 8-core efficiency) |
| `MCLamportMutex` (peak RSS) | `129 MB` | `167 MB` (`-Xmx48m`) | `1.29x` less memory |
| `SapPricingBr27UfStCnae` (`8.96M` gen / `6.19M` dist, `4` workers) | `22.00 s` (`848 MiB`) | `48.79 s` (`3,721 MiB`) | `2.22x` faster · `4.39x` less RAM |
| `WideFrontierProf` (`62.18M` gen / `8.48M` dist, `4` workers) | `27.90 s` (`438 MiB`) | `90.97 s` (`3,234 MiB`) | `3.26x` faster · `7.38x` less RAM |
| `K2_MultiQuant3Vars_7` (`4.75M` gen / `726k` dist, `4` workers) | `3.94 s` (`264 MiB`) | `14.36 s` (`2,949 MiB`) | `3.64x` faster · `11.17x` less RAM |
| `K4_LetAndParamOps_Fixed` (`14.80M` gen / `1.95M` dist, `4` workers) | `4.22 s` (`273 MiB`) | `11.87 s` (`3,095 MiB`) | `2.81x` faster · `11.34x` less RAM |

### 2.2 Cloud VM (`Intel Xeon @ 2.30 GHz`, `2` vCPUs, `7.8 GiB` RAM, Ubuntu `24.04` `x86_64`)

Measured with `OpenJDK 21.0.13` (`-XX:+UseParallelGC`), `rustc 1.100.0`, and `-fp 0 -seed 1` (see [`../03-Performance/INFRASTRUCTURE-IMPACT.md`](../03-Performance/INFRASTRUCTURE-IMPACT.md)):

| Workload (`Workers`, `Heap`) | Wall (`s`) `rust` vs `jar` | CPU (`vCPU·s`) `rust` vs `jar` | Peak RSS (`MiB`) `rust` vs `jar` | `GiB·s` Saving |
|---|---|---|---|---|
| `ACP_NB_WRONG` (`1W`, `59k` gen) | **`0.356`** vs `2.220` (**`6.24x`**) | **`0.351`** vs `3.454` (**`9.83x`**) | **`12.6`** vs `153.7` (**`12.17x`**) | **`75.80x`** |
| `MCDisruptor_MPMC` (`2W`, `423k` gen) | **`4.848`** vs `5.723` (**`1.18x`**) | **`9.616`** vs `10.275` (**`1.07x`**) | **`36.0`** vs `605.2` (**`16.83x`**) | **`19.93x`** |
| `UploadPipeline` (`2W`, `3.01M` gen) | **`14.011`** vs `15.772` (**`1.13x`**) | **`27.798`** vs `29.475` (**`1.06x`**) | **`78.7`** vs `816.9` (**`10.38x`**) | **`11.66x`** |
| `MCLamportMutex_c6` (`2W`, `default`) | **`19.396`** vs `21.984` (**`1.13x`**) | **`38.349`** vs `41.358` (**`1.08x`**) | **`116.1`** vs `835.8` (**`7.20x`**) | **`8.08x`** |
| `MCLamportMutex_c6` (`2W`, `-Xmx128m`) | **`19.295`** vs `31.553` (**`1.64x`**) | **`38.291`** vs `59.359` (**`1.55x`**) | **`116.2`** vs `211.2` (**`1.82x`**) | **`2.97x`** |
| `MCLamportMutex_c6` (`2W`, `-Xmx64m`) | **`19.031`** vs `140.48` (**Java OOM**) | **`37.795`** vs `266.01` (**`7.04x`**) | **`117.4`** vs `153.8` (**`1.31x`**) | **`9.67x`** |
| `MCLamportMutex_c7` (`2W`, `5.69M` gen) | **`39.719`** vs `40.491` (**`1.02x`**) | `79.104` vs `76.623` (`0.97x`) | **`196.6`** vs `907.3` (**`4.61x`**) | **`4.66x`** |
| `MultiPaxos_SMR` (`2W`, `SYMMETRY`) | `31.101` vs `27.398` (`0.88x`) | `61.728` vs `53.012` (`0.86x`) | **`130.0`** vs `987.2` (**`7.60x`**) | **`6.69x`** |
| `MCFlashWithMutexLive` (`1W`, `8` `WF`/`SF`) | `28.513` vs `19.660` (`0.69x`) | `28.335` vs `25.530` (`0.90x`) | **`227.1`** vs `712.2` (**`3.14x`**) | **`2.16x`** |

## 3. Verified Platforms

| Platform | Compiler | Verified Gates |
|---|---|---|
| macOS `26.6.2` `aarch64` (`12` cores) | `rustc 1.97.1` | `build`, `test`, `clippy -D warnings`, `fmt --check`, and all `12` rulers |
| Linux `aarch64` (Debian `12`, kernel `7.1.8`, `6` vCPU) | `rustc 1.97.1` | `build`, `test` (`1,147` tests, `0` failed), `clippy -D warnings`, `fmt --check`, `5` PlusCal rulers, `limits-check` |
| Linux `x86_64` (Ubuntu `24.04`, kernel `6.18.65`, `2`-vCPU Intel Xeon `@ 2.30 GHz`) | `rustc 1.100.0` | `build`, `test` (`1,190` tests, `0` failed), `clippy -D warnings`, `fmt --check`, `5` PlusCal rulers, `help/eval/check/cli` rulers, `13`-config `A/B` benchmark |
| Ubuntu `latest` `x86_64` (GitHub Actions) | `rustc 1.97.1` | Tier 1 push gates (`ci.yml`) and Tier 2 scheduled/manual oracle + `bench-check` (`oracle.yml`) |

## 4. Verification Runbooks

### 4.1 Tier 1 Pre-Push Gate (No Java or `.refs/` Required)

Run these commands in sequence and stop on any non-zero exit code:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
./target/release/xtask pcal-port --corpus corpus/pcal-test-model
./target/release/xtask pcal-labels --corpus corpus/pcal-test-model
./target/release/xtask pcal-ast-raw --corpus corpus/pcal-test-model
./target/release/xtask pcal-gen --corpus corpus/pcal-test-model
./target/release/xtask pcal-crc --corpus corpus/pcal-examples
./target/release/xtask help-check --binary target/release/tlc-rs --work .oracle-out/help-run
```

### 4.2 Tier 2 Corpus and Live-Oracle Gate (Requires `.refs/` and Java)

Fetch and verify pinned oracle artifacts first, then run each ruler in a fresh `--work` directory:

```sh
./target/release/xtask fetch-oracle
./target/release/xtask doctor
./target/release/xtask check-check
./target/release/xtask eval-check
./target/release/xtask cli-check --binary target/release/tlc-rs --work .oracle-out/cli-run
./target/release/xtask liveness-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --work .oracle-out/live-run
./target/release/xtask limits-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs
./target/release/xtask robust-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --specs 27 --concurrent-specs 18 --work .oracle-out/robust-run
```
