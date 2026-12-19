---
title: Roadmap v0.5.0+ and Teko Formal Orchestrator Plan
project: tlc-rs
version: v0.5.0-plan
updated: 2026-12-19
---

# Roadmap `v0.5.0+` and Teko Formal Orchestrator Plan

This document coordinates three development tracks on `next` after `v0.4.0` promotion (`4ecfbb8`).
It aligns compiled execution (`Epic #62`), TLC `1.8.0` parity, and the **Teko** orchestrator roadmap (`teko-pacote-completo-v2.zip`).

## 1. Baseline (`v0.4.0`)

`main` (`4ecfbb8`) holds the validated tree of `rc/v0.4.0` (`eb510f1`).
No `v0.4.0` Git tag exists until the repository owner issues an explicit release command.

| Area | Current State |
| :--- | :--- |
| **Mainline (`main`)** | `4ecfbb8` (`v0.4.0` promotion PR `#87`, `0` bytes diff vs `rc/v0.4.0`) |
| **Integration (`next`)** | `aa05bba` (includes `-noTE`/`-noTEBin` `#84` and `tlc18-check` workflow `#86`) |
| **Oracle Parity (`v1.7.4`)** | `check 267/267`, `eval 297/297`, `cli 295/295`, `liveness 27/27`, `help 315/315` |
| **Liveness Parity (`v1.8.0`)** | `141/141` exact match (`LivenessSymmetryOrder`, `LivenessSymmetryMC`, `LivenessViewOrder`) |
| **Supply Chain** | `0` external crates in core `Cargo.lock` |

## 2. Track A — Compiled Execution Engine (`Epic #62`, Target `v0.5.0`)

Track A adds a flat state engine, Cranelift CPU JIT, and opt-in Metal GPU backend behind explicit ports.

| Stage | PR / Branch | Kanban Epic | Scope |
| :--- | :--- | :--- | :--- |
| **F2** | `#65` (`feat/eval-f2-layout`) | `EP-TLCRS-003` | Infer finite types and add flat state layout with identical fingerprints. |
| **F3** | `#66` (`feat/eval-f3-flat`) | `EP-TLCRS-004` | Add `tla-flat` execution port, Cranelift CPU JIT in `jit/`, and differential mode. Add `tla-flat` to `deny.toml`. |
| **F4** | `#67` (`feat/eval-f4-checker`) | `EP-TLCRS-005` | Wire flat frontier queue, store, symmetry, `VIEW`, liveness, and `TLCRS_ENGINE` selection. |
| **F5** | `#69` (`feat/eval-f5-metal`) | `EP-TLCRS-006` | Add opt-in Metal GPU backend and `TLCRS_METAL_TRACE` Spock verification. |
| **F6** | Release train | `EP-TLCRS-007` | Ship two artifacts: zero-dependency `tlc-rs` and optional `tlc-rs-jit`. |

## 3. Track B — TLC `1.8.0` Parity (Target `v0.5.0`)

Track B aligns behavior additively with official TLC `1.8.0` (`rev 7c00e6c4`).
Existing `v1.7.4` Tier 2 goldens stay intact until a dedicated parity transition.

| Item | Status | Scope |
| :--- | :--- | :--- |
| **Pinned jar** | Landed (`#70`) | `.refs/tla2tools-1.8.0.jar` fetched with `--with-tlc18`. |
| **Fixture ruler** | Landed (`#82`, `#86`) | `tlc18-check` runs inside `.github/workflows/oracle.yml` `rulers` job. |
| **CLI flags** | Landed (`#68`, `#84`) | `POSTCONDITION`, `TLCGet("stats")`, `-noGenerateSpecTE`, `-noTE`, `-noTEBin`. |
| **Known ledger** | Open (`20` cases) | Resolve `xtask/tlc18-fixtures/known.tsv` entries incrementally and remove stale rows. |

## 4. Track C — Teko Formal Orchestrator (`v0.5.0` to `v1.0.0`)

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

### 4.2 Four-Phase Evolution Plan

| Phase | Target | Kanban Epic | Deliverables | Exit Gate |
| :--- | :--- | :--- | :--- | :--- |
| **T1 — Brand & Dual-Binary CLI** | `v0.5.0` | `EP-TLCRS-008` | Import Teko SVG logos and tokens (`brand/`, `assets/logos/`). Add `teko` binary (`check`, `prove`, `refine`, `seal`, `mcp`) with `argv[0]` compatibility for `tlc-rs` and `--tlcrs-*`. | `100%` classic CLI and oracle parity. |
| **T2 — Audit, `teko.toml` & Lean 4** | `v0.6.0` | `EP-TLCRS-009` | Add `teko check --stage audit` (`teko_spec_audit`), declarative `teko.toml` runner, zero-dep STDIO/NDJSON Lean 4 bridge (`teko.lean.v1` in `addons/`), and `teko.seal.v1` (`tla-seal`). | End-to-end `Audit -> SANY -> TLC BFS -> Lean 4` seal. |
| **T3 — Refinement & Extensions** | `v0.7.0` | `EP-TLCRS-010` | Add `teko refine` (`SpecConcrete => SpecAbstract` with `refinement.toml` and `STEP_DELTA`). Add opt-in `--ext float-interval` and `--ext adt`. | Refinement detects concrete-vs-abstract divergence cleanly. |
| **T4 — Unified MCP v2** | `v1.0.0` | `EP-TLCRS-011` | Publish MCP v2 tools (`teko_spec_audit`, `teko_spec_validate`, `teko_states_verify`, `teko_deductive_prove`, `teko_refinement_check`, `teko_journey_seal`) with deprecated `tlcrs_*` aliases. | All hosts emit unified `teko.seal.v1`. |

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

1. Tag and publish `v0.4.0` from `main` (`4ecfbb8`) after explicit owner command.
2. Land Track A `#65` (`F2`) and `#66` (`F3`) on `next`.
3. Land Track C `T1` (`EP-TLCRS-008`: brand assets and dual-binary `teko` CLI) on `next`.
4. Land Track A `#67` (`F4`), `#69` (`F5`), and `EP-TLCRS-007` (`F6`) on `next`.
5. Resolve Track B `known.tsv` cases incrementally alongside `next` PRs.
6. Advance Track C `T2` (`v0.6.0`), `T3` (`v0.7.0`), and `T4` (`v1.0.0`) after `v0.5.0`.

Every pull request on all tracks must obey these invariants:

| Invariant | Rule |
| :--- | :--- |
| **Architecture** | Hexagonal ports and adapters, SOLID principles, and Domain-Driven Design. |
| **File ceiling** | Every Rust source file stays at `LOC <= 540`. |
| **Comments** | `0` added comments in Rust source diffs. |
| **Supply chain** | `0` external crates in core `Cargo.lock`. External crates stay only in `jit/deny.toml`. |
| **External provers** | Lean 4 and add-ons run strictly as isolated child processes over STDIO/NDJSON. |
| **Documentation** | EN-US ASD-STE100 active voice and sentence-length limits. |
