---
title: v0.4.0 Dependency Spike for the JIT and GPU Adapters
project: tlc-rs
version: v0.3.0
updated: 2026-12-13
---

# v0.4.0 Dependency Spike

This note records the supply-chain evidence for `CD-TLCRS-013`.
It decides whether the `tlc-rs-jit` artifact may use Cranelift and `objc2-metal`.

## 1. Method

1. Create three throwaway crates outside the repository.
2. Resolve the real transitive tree with `cargo tree` for the five release targets.
3. Generate a CycloneDX SBOM with `xtask/generators/cargo_sbom.py` and scan it with Snyk (`snyk_sbom_scan`).
4. Run `cargo audit` and `cargo deny check`.
5. Build in release mode and record time and size on `aarch64-apple-darwin` and `x86_64-apple-darwin`.

Snyk does not read `Cargo.lock` directly (`Could not detect supported target files`).
The SBOM route with `pkg:cargo` purls works and replaces `snyk_sca_scan` for Rust.

## 2. Dependency trees

| Spike | Crates | Direct crates | External crates (host tree) |
| :--- | :--- | :--- | ---: |
| `cranelift-jit` path | `cranelift-codegen`, `-frontend`, `-jit`, `-module`, `-native` `0.138.1` | `5` | `36` |
| `cranelift-codegen` only (own memory mapper) | `cranelift-codegen`, `-frontend`, `-native` `0.138.1` | `3` | `27` |
| Metal path | `objc2`, `objc2-foundation`, `objc2-metal` | `3` | `9` |

| Union over the `5` targets, `normal` and `build` edges | Count |
| :--- | ---: |
| Distinct crate versions in the allowlist | `54` |
| Crates with a `build.rs` (Cranelift path, all platforms) | `20` |
| Crates with a `build.rs` (Metal path) | `2` (`libc`, `objc2`) |

The Cranelift build adds build-time crates (`cranelift-codegen-meta`, `cranelift-isle`, `cranelift-srcgen`, `heck`).
The core workspace has `0` `build.rs` scripts today.

## 3. Vulnerability and license results

| Check | Cranelift path | Metal path |
| :--- | :--- | :--- |
| `cargo audit` (`1641` advisories) | `0` findings | `0` findings |
| Snyk SBOM scan | `0` issues (`61` components) | `0` issues (`9` components) |
| `cargo deny` advisories | ok | ok |
| `cargo deny` sources | ok | ok |
| Licenses | `MIT`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`, `Zlib` | `MIT`, `Zlib OR Apache-2.0 OR MIT` |

`cargo deny` reports `2` duplicate versions (`hashbrown`, `mach2`) and `windows-sys`.
The policy keeps them as warnings.

## 4. Maintenance status

| Group | Maintainer | Verdict |
| :--- | :--- | :--- |
| `cranelift-*`, `regalloc2`, `target-lexicon`, `wasmtime-internal-*` | Bytecode Alliance | Active (release `0.138.1`, `wasmtime 51`) |
| `objc2*`, `block2`, `dispatch2` | `madsmtm` and contributors | Active (`objc2-metal 0.3.2`) |
| `libc`, `bitflags`, `smallvec`, `indexmap`, `hashbrown`, `log`, `anyhow` | Rust project and wide ecosystem | Active |

## 5. Build time and size (this machine, `rustc 1.100.1`)

| Spike | Target | Clean release build | Binary |
| :--- | :--- | ---: | ---: |
| `cranelift-jit` (JIT `add`, prints `42`) | `aarch64-apple-darwin` | `27.1 s` | `3.2 MB` |
| `cranelift-jit` | `x86_64-apple-darwin` | `27.2 s` | `6.2 MB` |
| `cranelift-codegen` only | `aarch64-apple-darwin` | `25.5 s` | `3.1 MB` |
| `objc2-metal` (prints `Apple M5`) | `aarch64-apple-darwin` | `7.0 s` | `0.46 MB` |

The current `tlc-rs` binary is `6.3 MB` on `aarch64-apple-darwin`.
Linux (`x86_64`, `aarch64`) and Windows (`msvc`) timings come from CI in `CD-TLCRS-020`.

## 6. Findings that shape the design

1. Dropping `cranelift-jit` saves only `9` crates and `0.17 MB`. Keep `cranelift-jit` and avoid a custom executable-memory mapper.
2. Isolate the external crates in a separate workspace `jit/` with its own `Cargo.lock`. The core `Cargo.lock` keeps `0` `source =` lines.
3. Use two `deny.toml` files. Root: no registry, no git, only workspace crates. `jit/deny.toml`: exact-version allowlist.
4. Run build scripts only in CI jobs without release secrets.
5. Metal needs only macOS `aarch64`. The `x86_64` and Windows builds of `tlc-rs-jit` carry Cranelift only.
6. Windows adds `windows-*` crates through `region` and `memmap2`. The allowlist includes them.

## 7. Decision

| Question | Answer |
| :--- | :--- |
| Keep the Cranelift JIT in the plan | Yes |
| Keep the Metal GPU adapter in the plan | Yes, behind gate `G3` |
| Blocking CVE or unmaintained crate found | No |
| Required controls | Separate workspace, exact allowlist, `cargo deny` and `cargo audit` in CI, Snyk SBOM scan on each lockfile change |
