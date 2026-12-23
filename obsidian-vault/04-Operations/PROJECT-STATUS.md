---
title: Project Status and Verification Runbook
project: tlc-rs
version: v0.5.0
updated: 2026-12-23
---

# Project Status (`v0.5.0`)

`tlc-rs` ships dual artifacts: `tlc-rs` (zero external crates) and `tlc-rs-jit` (Cranelift `flat-jit` compiled engine).
Both artifacts maintain parity with **Java TLC** (`v1.7.4`, `5a47802`, and `v1.8.0`, `7c00e6c`) across all active rulers.

## 1. Parity and Verification Summary

| Gate / Ruler | Measured Result | Reference Manifest / Mode |
| :--- | :--- | :--- |
| `check-check` | `267 / 267` | `golden/check-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `eval-check` | `297 / 297` (`1` excluded: `UserModuleOverride`) | `golden/eval-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `cli-check` | `295 / 295`, decisions `294 / 294`, directed `92 / 92` | `golden/cli-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `liveness-check` | `104 / 104` at `-fp 0,3,12,46` (`1` spec and `4` `LIVE-SYM-LATE` excluded) | `golden/liveness-excluded.tsv` + live jar |
| `tlc18-check` | `known 26`, `changed 0`, `new 0`, `stale 0` | Official `tla2tools-1.8.0.jar` (`rev 7c00e6c`) |
| `help-check` | `323 / 323` | `golden/help-seals.tsv` (`0` JVMs) |
| `spock` | `88 / 88` models passed | `formal/spock/` (`--no-cache`) |
| `pre-rc-gate.sh` | `6 / 6` gates (`PRE_RC_GATE_OK`) | Issues, `RefCell` audit, Tier 1, Spock, Oracle, `examples-parity.py` |
| `pcal-*` (5 rulers) | `port 89/89`, `labels 93/93`, `ast-raw 89/89`, `gen 88/88`, `crc 10/10` | `corpus/pcal-test-model` and `corpus/pcal-examples` |

## 2. `v0.5.0` Performance Summary (`Apple M5`, `10` Cores, `32 GiB` RAM, `-workers 4`)

See [`../03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md`](../03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md) for the full dataset.
Both benchmark campaigns recorded `0` semantic mismatches across all completed models.

| Subset (`n`) | `TLC 1.8.0` | `tlc-rs` (vs `1.8.0`) | `tlc-rs-jit` (vs `1.8.0` / vs `tlc-rs`) | Median RSS (`1.8.0` / `rs` / `jit`) |
| :--- | ---: | ---: | ---: | ---: |
| Campaign 2 completed (`18`) | `2,356.10s` | `1,268.41s` (`1.86x` agg / `2.19x` med) | `1,078.46s` (`2.18x` agg / `6.47x` med) | `3,001.9` / `117.4` / `229.7 MiB` |
| Flagship official (`12`) | `1,700.35s` | `267.67s` (`6.35x` agg) | `81.84s` (`20.78x` agg / `3.27x` vs `rs`) | `3,405.6` / `138.8` / `299.3 MiB` |
| `flat-jit-pure` (`7`) | `1,511.60s` | `264.61s` (`5.71x` agg) | `65.74s` (`22.99x` agg / `4.03x` vs `rs`) | `3,502.2` / `167.5` / `524.9 MiB` |
| Lamport excl. `SpanTree5` (`5`) | `323.52s` | `164.95s` (`1.96x` agg) | `136.33s` (`2.37x` agg / `1.21x` vs `rs`) | — |

## 3. Release Artifacts

| Target | Archives |
| :--- | :--- |
| `x86_64-unknown-linux-gnu` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `aarch64-unknown-linux-gnu` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `aarch64-apple-darwin` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `x86_64-apple-darwin` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `x86_64-pc-windows-msvc` | `tlc-rs`, `tlc-rs-jit` (`.zip`) |

## 4. Verification Runbooks

### 4.1 Pre-RC Full Gate

Run the automated six-gate release script before cutting a Release Candidate:

```sh
scripts/pre-rc-gate.sh
```

### 4.2 Tier 1 Pre-Push Gate

Run these commands without Java or `.refs/`:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
(cd jit && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace --locked)
```

### 4.3 Tier 2 Oracle Gate

Fetch pinned oracle jars and run each differential ruler:

```sh
./target/release/xtask fetch-oracle --with-tlc18
./target/release/xtask eval-check
./target/release/xtask check-check
./target/release/xtask cli-check --binary target/release/tlc-rs --work .oracle-out/cli-run
./target/release/xtask liveness-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --work .oracle-out/live-run
./target/release/xtask tlc18-check --binary target/release/tlc-rs --work .oracle-out/tlc18-run
./target/release/xtask help-check --binary target/release/tlc-rs --work .oracle-out/help-run
```
