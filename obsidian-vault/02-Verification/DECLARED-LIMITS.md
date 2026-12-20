---
title: Declared Limits, Refusals, and Corpus Exclusions
project: tlc-rs
version: v0.2.0
updated: 2026-12-20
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

## 2. Non-Reproducible Jar Artifacts on Specific Options

- **`-generateSpecTE` on error**: Upstream `tlc2.TLC` embeds `System.currentTimeMillis()` in `def_ov_<ms><1000*n>`; error-free runs match (`generatespecte-option` = `same`).
- **`-debug` on error**: Upstream `MP` prefixes worker trace lines with JVM thread IDs (`40\t`); error-free runs match (`debug-option` = `same`).
- **Binary checkpoints**: `tlc2.TLC` writes binary checkpoints; `tlc-rs` writes text checkpoints and rejects foreign files with exit `2` (`tla-cli/src/refusal.rs:30`).
- **Branching `-dfid`**: `tlc2.TLC` shuffles outdegree `> 1` successors with a clock-seeded RNG; outdegree `<= 1` specs match (`dfid-option` = `same`).

## 3. Explicit Exit-`2` Refusals

`tlc-rs` passes all `104` directed CLI cases in `xtask/cli-fixtures/cases.tsv` (`94` `same`, `7` `agent-help`, and `3` `help-refused`).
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

## 5. Closed Parity Gap `LIVE-SYM-LATE` (Liveness Under `SYMMETRY`)

Issue `#103` is closed in `tlc-rs`. No `id@fpN` row remains in `golden/liveness-excluded.tsv`.

| Item | Result |
|---|---|
| Old symptom | Same verdict, exit `13` and totals; other counterexample at `-workers 1` |
| Old cases | `SymmetryLivenessTableauMC` at `-fp 3, 46, 64, 82, 84`; `OneBitMutexMC` at `-fp 12, 46` |
| Jar rule | `LiveCheck.java:661`, `:723` and `:756` call the late `addNextState` with the concrete state |
| Jar node key | The late node keeps the fingerprint of the class (`s1.fingerPrint()`, `LiveCheck.java:643` and `:739`) |
| `tlc-rs` rule | `fill_private` (`compact_product.rs:124`) asks the port `LateStates` for the concrete successor |
| Adapter | `ConcreteLateStates` (`checker/liveness/late.rs`) rebuilds that state from the BFS representative |
| Lifetime | A concrete state lives while a pending late node holds it; `release` frees the rest after the product build |
| Scope | Only runs with `SYMMETRY` or `VIEW` and a tableau; other runs keep the stored path |
| Directed cases | `liveness-symmetry-tableau-trace-fp3` and `liveness-onebitmutex-trace-fp12` in `xtask/cli-fixtures` |
| Gate | `liveness-check` at `-fp 0,3,12,46`: `108` equal, `0` different, `1` spec excluded (`EWD840/MC`) |
| Sweep | `17` `SYMMETRY` liveness cases at `-fp 0..130`: `2,227` of `2,227` runs equal |
| Threads | With the adapter, the liveness check runs the solutions in the calling thread |

Procedure to rebuild a concrete late state:

1. Find the BFS parent of each state: the first expanded state with an edge to it.
2. Replay the representative from the initial states along these parents.
3. Generate the in-model successors of the representative in generation order.
4. Select the successor that the stored edge position names.
5. Evaluate the state predicates, the actions and the tableau on that concrete state.
6. Do the steps without output (`sink::silenced`) and without coverage counts (`coverage::paused`).

Run concurrent jar processes only with separate temporary folders (`-Djava.io.tmpdir`).
Without them, `70` of `2,227` sweep runs failed in the jar (empty output or a lexical error at `<EOF>`).

Multi-worker measurements (not a declared limit):

| Case | Jar | `tlc-rs` |
|---|---|---|
| `LivenessSymmetryOrder`, `-workers 4` | Exit `0` in `5` of `6` runs (drops the violation) | Exit `13` in `6` of `6` runs |
| `NQ/MC`, `NQ/MCa`, `-workers 2 -fp 0` | `6` states, `3` of `3` runs equal | `7` states, `3` of `3` runs equal |

Jar parity for counterexamples is claimed at `-workers 1` only.
