---
title: tlc-rs v0.5.0 Release Notes
project: tlc-rs
version: v0.5.0
updated: 2026-12-23
---

# `tlc-rs v0.5.0` — Compiled `flat-jit` Engine, Dual Packaging, and TLC `1.8.0` Parity

`tlc-rs v0.5.0` introduces the compiled `flat-jit` engine (`tlc-rs-jit`), dual-artifact packaging, and major soundness and performance fixes.
The core `tlc-rs` binary stays at zero external crates.

## 1. Compiled Evaluation Engine and Dual Packaging (`F1`–`F6`)

1. **Action IR and finite flat layout (`#65`)**: Compiles state transitions into flat typed layouts.
2. **Flat compiler and Cranelift JIT (`#66`, `#67`)**: Compiles flat actions to native code and integrates them into the checker.
3. **Apple Silicon Metal backend (`#69`, `#109`)**: Adds an isolated GPU backend, scoped flat scratch reuse, and raised Metal caps.
4. **Expanded flat coverage (`#105`, `#107`, `#108`, `#110`, `#111`, `#113`, `#114`)**: Adds `SYMMETRY`, parallel flat queue, `FiniteSets`, parameterized `LET`, bounded `RFS`, multi-word `Subset` (`> 64` bits), and flat-to-liveness feeding.
5. **Dual-artifact release packaging (`#117`)**: Publishes both `tlc-rs` (zero dependencies) and `tlc-rs-jit` (Cranelift) for Linux, macOS, and Windows.
6. **Static AST pre-check and bounded `Auto` learning (`#123`)**: Rejects uncompilable specs statically and bounds `Auto` layout sampling to `250ms`.

## 2. Official `tlaplus/Examples` and Leslie Lamport Benchmarks (`#126`)

See [`../03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md`](../03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md) for full tables and reproducibility steps.
Both campaigns recorded `0` semantic mismatches on every completed model against `Java TLC 1.8.0` (`rev 7c00e6c`).

| Subset (`-workers 4`, `Apple M5`, `32 GiB` RAM) | `TLC 1.8.0` | `tlc-rs` | `tlc-rs-jit` |
| :--- | ---: | ---: | ---: |
| Campaign 2 completed (`18` models) | `2,356.10s` | `1,268.41s` (`1.86x` agg / `2.19x` med) | `1,078.46s` (`2.18x` agg / `6.47x` med) |
| Flagship official (`12` models) | `1,700.35s` | `267.67s` (`6.35x` agg) | `81.84s` (`20.78x` agg / `3.27x` vs `rs`) |
| `flat-jit-pure` (`7` models) | `1,511.60s` | `264.61s` (`5.71x` agg) | `65.74s` (`22.99x` agg / `4.03x` vs `rs`) |
| Median Peak RSS (`18` models) | `3,001.9 MiB` | `117.4 MiB` (`25.6x` less) | `229.7 MiB` (`13.1x` less) |

Highlights include `bosco` (`32.82x`, `2.75s` vs `90.25s`), `ElevatorLivenessLarge` (`70.92x`, `15.27s` vs `1,082.96s`), and `MCKVSSafetyMedium` (`7.01x` with `SYMMETRY`).
On `MCInnerSerial`, PR `#123` cut `tlc-rs-jit` wall time from `201.55s` to `71.23s` (`40.7x` less RAM than `TLC 1.8.0`).

## 3. Correctness, Soundness, and TLC `1.8.0` Parity

1. **`TLC 1.8.0` oracle tooling (`#70`, `#82`, `#84`, `#86`)**: Pins `tla2tools-1.8.0.jar`, adds `tlc18-check`, and accepts `-noTE` and `-noTEBin`.
2. **Evaluator speed and safety (`#73`, `#95`, `#96`, `#97`, `#101`)**: Adds machine thread caps, `OnceLock` `LazyValue`, `Context::push`, lenient borrow guard, and `Ext` kind tags.
3. **Strict-argument and liveness verification (`#104`, `#116`, `#118`, `#120`)**: Fixes eager-vs-lazy argument equivalence, checks liveness at four `-fp` indexes, and adds Spock models.
4. **Re-entrancy and random-state fixes (`#121`)**: Fixes nested function domain `RefCell` panic (`#119`) and `TLCStateRandom` identity (`#115`).
5. **Pre-RC governance gate (`#122`)**: Adds `scripts/pre-rc-gate.sh`, `scripts/examples-parity.py`, PR Oracle trigger, and nested value fuzz tests.
6. **`LET`-under-prime soundness fix (`#125`, ref `#124`)**: Evaluates `LET` definitions read under prime interprocedurally across parameters, nested `LET`, `SubstIn`, over-`64` aliases, and `MODULE_INSTANCE_KIND` entries.

## 4. Contributors and Acknowledgments

Thank you to **Staszek Paśko ([`@p88h`](https://github.com/p88h))** for extraordinary contributions across this release cycle.
His merged Pull Requests in `v0.5.0` are `#70`, `#73`, `#82`, `#84`, `#95`, `#96`, `#101`, `#104`, and `#116`.
He also discovered and reported critical soundness defects `#115` and `#124`, including the `Action IR` `compile_reg` guard.
Thank you to **`@BeLazy167`** for reporting the nested function domain `RefCell` panic (`#119`, fixed in `#121`).
See [`../../CONTRIBUTORS.md`](../../CONTRIBUTORS.md) for the full contributor ledger.

## 5. Verification Gates

| Gate | Result |
| :--- | :--- |
| `scripts/pre-rc-gate.sh` (6 gates) | Gates `1/6`–`5/6` PASS; Gate `6/6` `243/245` (`0` real regressions) |
| `scripts/examples-parity.py` (`245` specs) | `229` OK, `15` known CLI deltas, `1` `2PCwithBTM` gen delta, `2` verified (`APbcastFolklore` `2s`/`10s`/`16s` isolated, `BufferedRandomAccessFile` `ALIAS` cfg) |
| `RefCell` thread-local audit | `14` thread-local cells audited, `0` re-entrancy violations |
| `spock check --no-cache formal/spock/` | `88 / 88` passed |
| `xtask eval-check` | `297 / 297` equal (`1` excluded) |
| `xtask check-check` | `267 / 267` equal (`0` diff) |
| `xtask cli-check` | `295 / 295` equal (`92 / 92` directed) |
| `xtask liveness-check` (`-fp 0,3,12,46`) | `104 / 104` equal (`0` stale) |
| `xtask tlc18-check` | `known 26`, `changed 0`, `new 0`, `stale 0` |
| `xtask help-check` | `323 / 323` checked (`0` problems) |
| Core supply chain | `0` external crates in `Cargo.lock` |

## 6. Install `v0.5.0`

### Homebrew (macOS and Linux)

```sh
brew upgrade tlc-rs
```

### Shell Installer (macOS and Linux)

```sh
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/download/v0.5.0/install.sh \
  | sh -s -- --version v0.5.0
```

### Windows PowerShell

```powershell
$Tag = "v0.5.0"
$Zip = "tlc-rs-$Tag-x86_64-pc-windows-msvc.zip"
$Base = "https://github.com/samuraisatoshi/tlc-rs/releases/download/$Tag"
curl.exe -fsSLO "$Base/$Zip"
curl.exe -fsSLO "$Base/SHA256SUMS.txt"
$Expected = (Select-String -Path .\SHA256SUMS.txt -Pattern ([regex]::Escape($Zip))).Line.Split()[0].ToLower()
$Actual = (Get-FileHash -Algorithm SHA256 .\$Zip).Hash.ToLower()
if ($Actual -ne $Expected) { throw "SHA-256 mismatch" }
Expand-Archive -Force .\$Zip -DestinationPath .
.\tlc-rs-v0.5.0-x86_64-pc-windows-msvc\tlc-rs.exe --version
```

Replace `tlc-rs` with `tlc-rs-jit` in the archive name to install the Cranelift compiled binary.
