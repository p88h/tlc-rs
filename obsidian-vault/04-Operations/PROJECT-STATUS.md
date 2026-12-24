---
title: Project Status and Verification Runbook
project: tlc-rs
version: v0.6.0
updated: 2026-12-24
---

# Project Status (`v0.6.0`)

`tlc-rs` ships dual artifacts: `tlc-rs` (zero external crates) and `tlc-rs-jit` (Cranelift `flat-jit` compiled engine).
Both artifacts maintain parity with **Java TLC** (`v1.7.4`, `5a47802`, and `v1.8.0`, `8650790`) across all active rulers.

## 1. Parity and Verification Summary

| Gate / Ruler | Measured Result | Reference Manifest / Mode |
| :--- | :--- | :--- |
| `check-check` | `267 / 267` | `golden/check-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `eval-check` | `297 / 297` (`1` excluded: `UserModuleOverride`) | `golden/eval-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `cli-check` | `295 / 295`, decisions `294 / 294`, directed `98 / 98` | `golden/cli-corpus.tsv` + `.refs/` corpus (`0` JVMs) |
| `liveness-check` | `108 / 108` at `-fp 0,3,12,46` (`1` spec excluded, `0` `LIVE-SYM-LATE`) | `golden/liveness-excluded.tsv` + live jar |
| `tlc18-check` | `known 26`, `changed 0`, `new 0`, `stale 0` | Official `tla2tools-1.8.0.jar` (`rev 8650790`) |
| `help-check` | `336 / 336` | `golden/help-seals.tsv` (`0` JVMs) |
| `spock` | `122 / 122` models passed (`0.15 s`) | `formal/spock/` (`--no-cache`) |
| `pre-rc-gate.sh` | `6 / 6` gates (`PRE_RC_GATE_OK`) | Issues, `RefCell` audit (`14/14`), Tier 1, Spock, Oracle, `examples-parity.py` |
| `examples-parity.py` | `tlc-rs` `229` ok + `16` known; `tlc-rs-jit` `228` ok + `16` known + `1` `2PCwithBTM` | `245` official `tlaplus/Examples` specs vs `TLC 1.8.0` |
| `pcal-*` (5 rulers) | `port 89/89`, `labels 93/93`, `ast-raw 89/89`, `gen 88/88`, `crc 10/10` | `corpus/pcal-test-model` and `corpus/pcal-examples` |

## 2. Release Artifacts

| Target | Archives |
| :--- | :--- |
| `x86_64-unknown-linux-gnu` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `aarch64-unknown-linux-gnu` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `aarch64-apple-darwin` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `x86_64-apple-darwin` | `tlc-rs`, `tlc-rs-jit` (`.tar.gz`) |
| `x86_64-pc-windows-msvc` | `tlc-rs`, `tlc-rs-jit` (`.zip`) |

## 3. Verification Runbooks

### 3.1 Pre-RC Full Gate

Run the automated six-gate release script before cutting a Release Candidate:

```sh
scripts/pre-rc-gate.sh
```

### 3.2 Tier 1 Pre-Push Gate

Run these commands without Java or `.refs/`:

```sh
cargo +1.97.1 fmt --all -- --check
cargo +1.97.1 clippy --workspace --all-targets -- -D warnings
cargo +1.97.1 test --workspace --locked
(cd jit && cargo +1.97.1 fmt --all -- --check && cargo +1.97.1 clippy --workspace --all-targets -- -D warnings && cargo +1.97.1 test --workspace --locked)
```

### 3.3 Tier 2 Oracle Gate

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
