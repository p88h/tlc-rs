---
title: Declared Limits, Refusals, and Corpus Exclusions
project: tlc-rs
version: v0.2.0
updated: 2026-12-19
---

# Declared Limits and Exclusions

Each item records either a non-deterministic `.refs/tla2tools.jar` case or a platform boundary without a JVM.
No exclusion enters `golden/` without a command and a measured result.

## 1. Platform and Reference Jar Exclusions

| # | Case | Affected Rulers | Manifest Record | Measured Reason |
|---:|---|---|---|---|
| `1` | `UserModuleOverride` | `eval-check`, `check-check`, `cli-check` (`1` excluded) | `golden/eval-excluded.tsv`, `golden/cli-census.tsv` | Loads custom Java `.class` bytecode overrides; `tlc-rs` embeds no JVM |
| `2` | `EWD840/MC` | `liveness-check` (`1` excluded) | `golden/liveness-excluded.tsv` | Jar (`300 s`) and `tlc-rs` (`180 s`) time out enumerating `2^20` initial states |
| `3` | `EWD840/MC06` | `cli-check` (`1` excluded) | `golden/cli-excluded.tsv` | Jar verdict flips with CPU speed (`exit 13` under `taskpolicy -b` vs `exit 11` full speed) |
| `4` | `checkpoint/InfiniteStateSpace` | `check-check`, `cli-check` | `golden/check-census.tsv`, `golden/cli-census.tsv` | The jar hits timeout by design; no finite reference verdict exists |
| `5` | `symmetry/SymmetryLivenessTableauMC@fp3`, `@fp46`; `symmetry/OneBitMutex/OneBitMutexMC@fp12`, `@fp46` | `liveness-check` (`4` spec/fp pairs) | `golden/liveness-excluded.tsv` | Open parity gap `LIVE-SYM-LATE`, issue `#103` (see section 5) |

## 2. Non-Reproducible Jar Artifacts on Specific Options

- **`-generateSpecTE` on error**: Upstream `tlc2.TLC` embeds `System.currentTimeMillis()` in `def_ov_<ms><1000*n>`; error-free runs match (`generatespecte-option` = `same`).
- **`-debug` on error**: Upstream `MP` prefixes worker trace lines with JVM thread IDs (`40\t`); error-free runs match (`debug-option` = `same`).
- **Binary checkpoints**: `tlc2.TLC` writes binary checkpoints; `tlc-rs` writes text checkpoints and rejects foreign files with exit `2` (`tla-cli/src/refusal.rs:30`).
- **Branching `-dfid`**: `tlc2.TLC` shuffles outdegree `> 1` successors with a clock-seeded RNG; outdegree `<= 1` specs match (`dfid-option` = `same`).

## 3. Explicit Exit-`2` Refusals

`tlc-rs` passes all `102` directed CLI cases in `xtask/cli-fixtures/cases.tsv` (`92` `same`, `7` `agent-help`, and `3` `help-refused`).
`-dfid` runs with `-dump`, `-checkpoint`, `-coverage`, `-continue`, and `-tool` (`cases.tsv:91-96`).
`-simulate` checks temporal properties on each completed trace. It writes no trace file for a violating trace.
`tlc-rs` refuses `3` unsupported runtime paths in writing on stderr with exit code `2`:

1. `-dfid` combined with `-recover` (`tla-check/src/run.rs:335`).
2. `--tlcrs-dump-mermaid` combined with `-dfid` or `-simulate` (`tla-check/src/run.rs:342`).
3. `-generateSpecTE` when model checking finds an error (`tla-check/src/run.rs:401`).

## 4. Corpus Naming Exclusion (`SKIPPED_GROUPS`)

- **Rule**: `SKIPPED_GROUPS` (`xtask/src/domain/spec_case.rs:80`) excludes the `CodePlexBug08` directory group across all corpus discovery runs by owner naming policy.
- **Application**: `FsCorpus` calls `corpus.drop_skipped()` (`xtask/src/infra/fs_corpus.rs:50`), covered by unit tests at `xtask/src/domain/spec_case.rs:119-140`.
- **Manifest counts**: `267` `check-corpus.tsv`, `298` `eval-corpus.tsv` (`297` compared + `1` excluded), `295` `cli-corpus.tsv` (`3` census exclusions), and `382` `sema-corpus.tsv`.

## 5. Open Parity Gap `LIVE-SYM-LATE` (Liveness Under `SYMMETRY`)

| Item | Measured Result |
|---|---|
| Symptom | Same verdict, exit `13` and totals; other counterexample at `-workers 1` |
| Cases | `SymmetryLivenessTableauMC` at `-fp 3, 46, 64, 82, 84`; `OneBitMutexMC` at `-fp 12, 46` |
| Jar path | `LiveCheck.java:661` and `:756` call the late `addNextState` with the concrete successor state |
| `tlc-rs` path | `fill_private` (`compact_product.rs:228`) uses the stored BFS representative |
| Proof | A jar patched to use the BFS representative prints the `tlc-rs` trace at all `7` pairs |
| Gate | `liveness-check` runs `-fp 0,3,12,46`; `4` pairs carry an `id@fpN` trace-gap exclusion |
| Gap check | Both sides run each `id@fpN` pair; status, verdict and totals must be equal; an equal trace fails as a stale exclusion |

Fix procedure for the follow-up:

1. Keep the concrete successor that records each late product node.
2. Evaluate the successors, actions and state predicates of that concrete state.
3. Remove the `4` `@fpN` rows from `golden/liveness-excluded.tsv` (`liveness-check` fails on each stale row).
4. Add `SymmetryLivenessTableauMC` at `-fp 3` and `OneBitMutexMC` at `-fp 12` as directed cases.

Multi-worker measurements (not a declared limit):

| Case | Jar | `tlc-rs` |
|---|---|---|
| `LivenessSymmetryOrder`, `-workers 4` | Exit `0` in `5` of `6` runs (drops the violation) | Exit `13` in `6` of `6` runs |
| `NQ/MC`, `NQ/MCa`, `-workers 2 -fp 0` | `6` states, `3` of `3` runs equal | `7` states, `3` of `3` runs equal |

`tlc-rs` claims jar parity for counterexamples only at `-workers 1`.
