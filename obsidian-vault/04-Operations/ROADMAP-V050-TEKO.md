---
title: Roadmap Post-v0.4.0 and Teko Formal Orchestrator Plan
project: tlc-rs
version: post-v0.4.0-plan
updated: 2026-12-21
---

# Roadmap Post-`v0.4.0` and Teko Formal Orchestrator Plan

This document coordinates three development tracks on `next` after `v0.4.0` (`4ecfbb8`).
It aligns compiled execution (`Epic #62`), TLC `1.8.0` parity, and the **Teko** orchestrator roadmap (`teko-pacote-completo-v2.zip`).

## 1. Baseline (`v0.4.0`) and Versioning Policy

`v0.4.0` is tagged and published on `main` (`4ecfbb8`) from the validated `rc/v0.4.0` tree (`eb510f1`).

| Area | Current State |
| :--- | :--- |
| **Mainline (`main`)** | `4ecfbb8` (tag `v0.4.0`, PR `#87`) |
| **Integration (`next`)** | `7a282a6` (includes `#65`, `#84`, `#86`, `#88`, `#95`, `#96`, `#97`, `#98`) |
| **Oracle Parity (`v1.7.4`)** | `check 267/267`, `eval 297/297`, `cli 295/295`, `liveness 27/27`, `help 315/315` |
| **Liveness Parity (`v1.8.0`)** | `141/141` exact match (`LivenessSymmetryOrder`, `LivenessSymmetryMC`, `LivenessViewOrder`) |
| **Supply Chain** | `0` external crates in core `Cargo.lock` |

### Versioning Policy (Wave-Based Releases)

1. Do not increment a MINOR version for each Epic.
2. Ship patches and defect fixes on `v0.4.x` (`v0.4.1`, `v0.4.2`).
3. Group completed Epics into Waves (`Wave 1`, `Wave 2`, `Wave 3`) on `next`.
4. Let only the repository owner decide when a wave cuts `v0.5.0` or `v1.0.0`.

## 2. Track A — Compiled Execution Engine (`Epic #62`, `Wave 1`)

Track A adds a flat state engine, Cranelift CPU JIT, and opt-in Metal GPU backend behind explicit ports.

| Stage | PR / Branch | Kanban Epic | Wave | Scope |
| :--- | :--- | :--- | :--- | :--- |
| **F2** | `#65` (landed `76f2a7a`) | `EP-TLCRS-003` | `Wave 1` | Infer finite types and add flat state layout with identical fingerprints. |
| **F3** | `#66` (landed) | `EP-TLCRS-004` | `Wave 1` | Add `tla-flat` execution port, Cranelift CPU JIT in `jit/`, and differential mode. Add `tla-flat` to `deny.toml`. |
| **F4** | `#67`, `#113` (`d1aaa79`), `#114` (`cdf716b`) | `EP-TLCRS-005` | `Wave 1` | Wire flat frontier queue, store, symmetry, multi-word `Kind::Subset`, liveness, and `TLCRS_ENGINE` selection. |
| **F5** | `#69` (landed) | `EP-TLCRS-006` | `Wave 1` | Add opt-in Metal GPU backend and `TLCRS_METAL_TRACE` Spock verification. |
| **F6** | `feat/release-f6-dual-packaging` | `EP-TLCRS-007` | `Wave 1` | Ship two artifacts: zero-dependency `tlc-rs` and optional `tlc-rs-jit`. |

## 3. Track B — TLC `1.8.0` Parity (`Wave 1`)

Track B aligns behavior additively with official TLC `1.8.0` (`rev 7c00e6c4`).
Existing `v1.7.4` Tier 2 goldens stay intact until a dedicated parity transition.

| Item | Status | Scope |
| :--- | :--- | :--- |
| **Pinned jar** | Landed (`#70`) | `.refs/tla2tools-1.8.0.jar` fetched with `--with-tlc18`. |
| **Fixture ruler** | Landed (`#82`, `#86`) | `tlc18-check` runs inside `.github/workflows/oracle.yml` `rulers` job. |
| **CLI flags** | Landed (`#68`, `#84`) | `POSTCONDITION`, `TLCGet("stats")`, `-noGenerateSpecTE`, `-noTE`, `-noTEBin`. |
| **Known ledger** | Open (`26` cases) | Resolve `xtask/tlc18-fixtures/known.tsv` entries incrementally and remove stale rows. |

## 4. Track C — Teko Formal Orchestrator (`Wave 1` to `Wave 3`)

### 4.1 Brand Identity (`@teko_geometric`)

**Teko** comes from Tupi-Guarani and Nheengatu *tekó*: law, precept, and valid system behavior.
The brand unifies model checking, static specification audit, deductive proofs, and cryptographic sealing under one name.

| Token | Value | Role |
| :--- | :--- | :--- |
| **Handle** | `@teko_geometric` | Brand identity handle |
| **Background** | `#151D22` (`sRGB`) | Primary dark canvas for banners, docs, and diagrams |
| **Primary** | `#2BB5C8` (`sRGB`) | Verified nodes, octagonal star, and active structure |
| **Accent** | `#D9F2F5` (`sRGB`) | Primary text on dark background and wordmark |
| **Secondary** | `#D6A85C` (`sRGB`) | Deductive arcs and seal indicators |
| **Typography** | `Space Grotesk` (`700`) / `Inter` (`400`) | Headings and wordmark / body text and tables |

Visual assets stay outside Git until `CD-TLCRS-030` imports the SVG logos and design tokens cleanly.

### 4.2 Wave-Based Evolution Plan

| Phase | Wave | Kanban Epic | Deliverables | Exit Gate |
| :--- | :--- | :--- | :--- | :--- |
| **T1 — Brand & Dual-Binary CLI** | `Wave 1` | `EP-TLCRS-008` | Import Teko SVG logos and tokens (`brand/`, `assets/logos/`). Add `teko` binary (`check`, `prove`, `refine`, `seal`, `mcp`) with `argv[0]` compatibility for `tlc-rs` and `--tlcrs-*`. | `100%` classic CLI and oracle parity. |
| **T2 — Audit, `teko.toml` & Lean 4** | `Wave 2` | `EP-TLCRS-009` | Add `teko check --stage audit` (`teko_spec_audit`), declarative `teko.toml` runner, zero-dep STDIO/NDJSON Lean 4 bridge (`teko.lean.v1` in `addons/`), and `teko.seal.v1` (`tla-seal`). | End-to-end `Audit -> SANY -> TLC BFS -> Lean 4` seal. |
| **T3 — Refinement & Extensions** | `Wave 3` | `EP-TLCRS-010` | Add `teko refine` (`SpecConcrete => SpecAbstract` with `refinement.toml` and `STEP_DELTA`). Add opt-in `--ext float-interval` and `--ext adt`. | Refinement detects concrete-vs-abstract divergence cleanly. |
| **T4 — Unified MCP v2** | `Wave 3` | `EP-TLCRS-011` | Publish MCP v2 tools (`teko_spec_audit`, `teko_spec_validate`, `teko_states_verify`, `teko_deductive_prove`, `teko_refinement_check`, `teko_journey_seal`) with deprecated `tlcrs_*` aliases. | All hosts emit unified `teko.seal.v1`. |

### 4.3 Static Pre-Proof Audit Contract (`T2`)

The static audit runs before expensive BFS or Lean proof passes.
When the quality score falls below threshold, it returns `QUALITY_WEAK` with interview questions for the human owner.

| Finding Code | Meaning |
| :--- | :--- |
| `TRIVIAL_INVARIANT` | Invariant checks a weak condition without linking failure or transition rules. |
| `UNDER_SAMPLED_CONCURRENCY` | Constant bounds prevent real concurrent interleavings. |
| `MISSING_FAILURE_MODES` | Actions omit timeouts, retries, duplicates, or partial failures. |
| `DISCONNECTED_STATE` | Declared variable does not participate in any invariant or temporal property. |
| `OVERCONSTRAINED_OBLIGATION` | Lean obligation assumes its conclusion or contains `sorry`. |

## 5. Execution Sequence and Governance Gates

1. Track A `F2`..`F6` (`EP-TLCRS-003`..`EP-TLCRS-007`) completes in `Wave 1` on `next`.
2. Land Track C `T1` (`EP-TLCRS-008`: brand assets and dual-binary `teko` CLI) in `Wave 1`.
3. Resolve Track B `known.tsv` cases incrementally alongside `next` pull requests in `Wave 1`.
4. Advance Track C `T2` in `Wave 2`, then `T3` and `T4` in `Wave 3`.
5. Request explicit owner approval before bumping any MINOR or MAJOR version tag.

Every pull request on all tracks must obey these invariants:

| Invariant | Rule |
| :--- | :--- |
| **Architecture** | Hexagonal ports and adapters, SOLID principles, and Domain-Driven Design. |
| **File ceiling** | Every Rust source file stays at `LOC <= 540`. |
| **Comments** | `0` added comments in Rust source diffs. |
| **Supply chain** | `0` external crates in core `Cargo.lock`. External crates stay only in `jit/deny.toml`. |
| **External provers** | Lean 4 and add-ons run strictly as isolated child processes over STDIO/NDJSON. |
| **External PRs** | Follow Section 6 zero-trust review protocol in `AGENTS.md`. |
| **Documentation** | EN-US ASD-STE100 active voice and sentence-length limits. |
