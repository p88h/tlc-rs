---
title: Technical Documentation Index
project: tlc-rs
version: v0.2.0
updated: 2026-12-08
---

# `tlc-rs` Technical Documentation

`tlc-rs` ports the SANY semantic analyzer, PlusCal translator, and TLC 2.19 model checker to Rust.
The pinned `.refs/tla2tools.jar` (`v1.7.4`, commit `5a47802`) defines behavioral correctness.
All documents in this vault follow the ASD-STE100 Simplified Technical English standard.

## Document Map

| Area | Document | Scope |
|---|---|---|
| **Architecture** | [`01-Architecture/ARCHITECTURE.md`](01-Architecture/ARCHITECTURE.md) | `11` workspace crates, execution pipeline, data layouts, and lock-free search |
| **CLI & Seals** | [`01-Architecture/CLI-REFERENCE.md`](01-Architecture/CLI-REFERENCE.md) | `tlc2.TLC` flags, exit codes, `--tlcrs-*` extensions, and `tla-seal` help |
| **Beyond-TLC RFC** | [`01-Architecture/RFC-V060-BEYOND-TLC.md`](01-Architecture/RFC-V060-BEYOND-TLC.md) | `--tlcrs-ext` contract, Wave 1 architecture, independent oracles, and proposed `AGENTS.md` §3 update |
| **Wave 2 RFC** | [`01-Architecture/RFC-V070-WAVE2.md`](01-Architecture/RFC-V070-WAVE2.md) | `v0.7.0` Wave 2 (`-+->`, `\cdot`, `SYMMETRY` Emerson–Sistla, discrete compaction, `--tlcrs-audit`) |
| **Verification** | [`02-Verification/PARITY-AND-EQUIVALENCE.md`](02-Verification/PARITY-AND-EQUIVALENCE.md) | Oracle pin, `Fp64` and `Tok` invariants, normalization, and `12` `xtask` rulers |
| **Strict Arguments** | [`02-Verification/STRICT-ARGUMENTS.md`](02-Verification/STRICT-ARGUMENTS.md) | When an eager argument equals the TLC `1.7.4` lazy argument, and the goldens |
| **Limits** | [`02-Verification/DECLARED-LIMITS.md`](02-Verification/DECLARED-LIMITS.md) | Platform boundaries, non-deterministic jar cases, exit-`2` refusals, and filters |
| **CPU Scaling** | [`03-Performance/CPU-SCALING-CAMPAIGN.md`](03-Performance/CPU-SCALING-CAMPAIGN.md) | Multi-core CPU scaling ledger (`Seed` through `H9` at `v0.1.0`) |
| **Operator Purity** | [`03-Performance/OP-PURITY-SCC.md`](03-Performance/OP-PURITY-SCC.md) | Purity of user operators by call-graph SCC, for strict parameters of recursive operators |
| **Census** | [`03-Performance/PERFORMANCE-CENSUS.md`](03-Performance/PERFORMANCE-CENSUS.md) | Measured optimizations, rejected dead ends, and benchmark rules |
| **Infrastructure** | [`03-Performance/INFRASTRUCTURE-IMPACT.md`](03-Performance/INFRASTRUCTURE-IMPACT.md) | Cloud `vCPU·s`, Peak RSS, `GiB·s`, and tier sizing on complex state machines |
| **Operations** | [`04-Operations/PROJECT-STATUS.md`](04-Operations/PROJECT-STATUS.md) | Measured `v0.2.0` status, verified platforms, and CI runbooks |
| **External PR Review** | [`04-Operations/EXTERNAL-PR-REVIEW-106-100.md`](04-Operations/EXTERNAL-PR-REVIEW-106-100.md) | Zero-trust dossier, A/B metrics, and cross-model verdicts for PRs `#106` and `#100` |
| **Roadmap** | [`04-Operations/ROADMAP-V050-TEKO.md`](04-Operations/ROADMAP-V050-TEKO.md) | `v0.5.0+` compiled engine, TLC `1.8.0` parity, and Teko orchestrator plan |
| **Security** | [`04-Operations/SECURITY-POSTURE.md`](04-Operations/SECURITY-POSTURE.md) | Zero-dependency supply chain, isolated `unsafe` audit, MCP confinement, and SAST baseline |

## Reading Order

1. Read [`04-Operations/PROJECT-STATUS.md`](04-Operations/PROJECT-STATUS.md) for current parity numbers, performance metrics, and CI gates.
2. Read [`02-Verification/PARITY-AND-EQUIVALENCE.md`](02-Verification/PARITY-AND-EQUIVALENCE.md) for the oracle contract and equivalence proofs.
3. Read [`01-Architecture/ARCHITECTURE.md`](01-Architecture/ARCHITECTURE.md) and [`01-Architecture/CLI-REFERENCE.md`](01-Architecture/CLI-REFERENCE.md) before modifying code.
4. Read [`02-Verification/DECLARED-LIMITS.md`](02-Verification/DECLARED-LIMITS.md) before triaging corpus exclusions or CLI refusals.
5. Read [`03-Performance/CPU-SCALING-CAMPAIGN.md`](03-Performance/CPU-SCALING-CAMPAIGN.md), [`03-Performance/PERFORMANCE-CENSUS.md`](03-Performance/PERFORMANCE-CENSUS.md), and [`03-Performance/INFRASTRUCTURE-IMPACT.md`](03-Performance/INFRASTRUCTURE-IMPACT.md) before sizing infrastructure or proposing optimizations.
6. Read [`04-Operations/ROADMAP-V050-TEKO.md`](04-Operations/ROADMAP-V050-TEKO.md) for `v0.5.0+` tracks and Teko orchestrator phases.
