---
title: Supply-Chain, Runtime Controls, and Static Analysis Posture
project: tlc-rs
version: v0.2.0
updated: 2026-12-08
---

# Security Posture

`tlc-rs` ships a zero-dependency Rust binary and isolates all `39` Python and `8` Java offline scripts inside `xtask/`.

## 1. Supply-Chain Baseline (`Cargo.lock` at `v0.2.0`)

| Metric | Measured Value | Verification Command |
|---|---:|---|
| Workspace packages in `Cargo.lock` | `11` | `rg '^name = ' Cargo.lock` |
| External registry or Git crates (`source =`) | `0` | `rg '^source = ' Cargo.lock` |
| Custom `build.rs` scripts | `0` | `find tla-* xtask -name build.rs` |
| Shipped binary dependencies (`tlc-rs`) | `0` external (`std` only) | `tla-cli/Cargo.toml:17-20` |

Adding any third-party crate requires explicit owner approval, a pinned version, and a fresh dependency vulnerability scan.

### 1.1 Layered Crate Policy (`v0.4.0`)

| Layer | External crates | Control |
|---|---|---|
| Core workspace and the `tlc-rs` artifact | `0` | Root `deny.toml` (no registry, no git) and the `supply-chain` CI job |
| `jit/` workspace and the `tlc-rs-jit` artifact | Exact-version allowlist | `jit/deny.toml`, `cargo deny`, `cargo audit`, Snyk SBOM scan, `CODEOWNERS` |

1. Keep `jit/` in its own workspace with its own `Cargo.lock`.
2. Do not make any core crate depend on a `jit/` crate.
3. Scan a lockfile with `python3 xtask/generators/cargo_sbom.py <dir> <file>` and `snyk_sbom_scan`.
4. Read the evidence in `obsidian-vault/04-Operations/V040-DEPENDENCY-SPIKE.md`.

## 2. Isolated `unsafe` Surface and Runtime Security Controls (`v0.2.0`)

`tlc-rs` confines `unsafe` Rust to `6` narrow low-level modules and contains `0` `unsafe` blocks in `tla-syntax`, `tla-pcal`, `tla-sema`, `tla-eval`, `tla-check`, or `tla-seal`:

| Module | Isolated `unsafe` Scope | Purpose |
|---|---|---|
| `tla-value/src/spin.rs` | `UnsafeCell` inside `Spin<T>` (`Send`/`Sync`, `peek_unlocked`) | Synchronizes lazy value normalization before `OnceLock` sealing |
| `tla-cli/src/allocator.rs` | `GlobalAlloc` implementation (`Counting` + thread-local slab pools) | Enforces `--tlcrs-max-memory` byte tracking and small-object pooling |
| `tla-msg/src/clock.rs` | POSIX `localtime_r` FFI call | Formats local wall-clock timestamps without external time crates |
| `tla-cli/src/diskspace.rs` | POSIX `statvfs` FFI call | Reads free filesystem bytes for `--tlcrs-max-disk` percentage caps |
| `tla-cli/src/priority.rs` | POSIX `getpriority` / `setpriority` FFI calls | Applies and verifies `--tlcrs-priority` (`low` / `background`) |
| `tla-cli/src/perfcores.rs` | macOS `sysctlbyname` FFI call (`hw.nperflevels`, `hw.perflevelN.name`, `hw.perflevelN.logicalcpu`) | Reads the performance levels for the search thread cap |

Runtime, MCP, and distribution controls enforced in `v0.2.0`:

- **MCP workspace and write confinement**: `--tlcrs-mcp-root <abs_dir>` rejects paths outside `<abs_dir>`, and `--tlcrs-mcp-mode readonly` enforces `0` disk writes.
- **Untrusted specification output isolation**: `--tlcrs-llm` (`SPEC_DATA`) and `--tlcrs-trace-json` (`"spec_data"`) segregate `Print`/`PrintT`/`Assert` strings from machine verdicts.
- **Cooperative resource ceilings**: `--tlcrs-max-time`, `--tlcrs-max-memory`, `--tlcrs-max-output`, and `--tlcrs-max-disk` halt runaway runs cleanly with `EXIT_LIMIT = 4`.
- **Integrity-sealed help and release digests**: `tla-seal` verifies embedded `--help-llm` SHA-256 digests (`EXIT_DEFECT = 3` on mismatch), while `install.sh` and `samuraisatoshi/homebrew-tap` verify `64`-character `SHA256SUMS.txt` archive digests.

## 3. Static Code Analysis Baseline (Snyk Code `v1.1305.1`, `2026-10-30`)

Recorded at tree `62c6ac1` (`9` `tla-*` crates + `xtask` at snapshot time; `tla-seal` added later with `0` `unsafe` blocks and `0` external crates):

| Target Scope | Critical / High | Medium | Low | Notes |
|---|---:|---:|---:|---|
| Rust crates (`tla-*` and `xtask/src/`) | `0` | `0` | `0` | `0` SAST findings in Rust code |
| `xtask/generators/*.py` (`19` files flagged) | `0` | `1` (`CWE-78`) | `43` (`CWE-23`) | Local developer corpus generators only |
| `xtask/oracle-tools/*.java` (`8` files flagged) | `0` | `0` | `13` (`CWE-23`) | Local JVM probes run against `.refs/tla2tools.jar` |

## 4. Triage of Development-Tool Findings

- **Medium finding (`xtask/generators/run_eval_batch.py:30`, `CWE-78`)**: `run_eval_batch.py` calls `subprocess.Popen([xtask, "eval-run", tla, cfg])` (`shell=False`) on local corpus paths.
- **Low findings (`43` Python + `13` Java, `CWE-23`)**: These offline scripts open developer-supplied local corpus and output paths by design.
- **No `.snyk` suppression file**: The repository omits `.snyk` path exclusions on `xtask/` so future scans audit all generator changes.
- **Help seal guard**: `tla-seal` (`tla-seal/src/lib.rs:13`) verifies SHA-256 help digests, and `--help-llm` truncates unknown tokens at `40` characters.
