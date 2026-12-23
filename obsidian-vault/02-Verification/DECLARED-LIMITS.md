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

`tlc-rs` passes all `108` directed CLI cases in `xtask/cli-fixtures/cases.tsv` (`98` `same`, `7` `agent-help`, and `3` `help-refused`).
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
| Lifetime | A concrete state lives while a pending late node or the expansion that lists it holds it; `release` frees the rest |
| Representative cache | At most `16,384` replayed BFS states (`representatives.rs`); on overflow the older half goes, and a miss replays the chain again |
| Scope | Only runs with `SYMMETRY` or `VIEW` and a tableau; other runs keep the stored path |
| Count line | `tlc-rs` adds, per branch, each late successor fingerprint that the search did not reach (the jar's `UNDONE` node, `LiveCheck.java:750`) |
| Count cost | The line prints after every branch product is walked; a violation in an early branch still walks the other branches |
| Evaluation error | An error in a late expansion stops the check: jar text `TLC threw an unexpected exception`, exit `255` |
| Replay error | An error while `tlc-rs` replays a BFS state or its successors also stops the check, with the same text and exit |
| Limit | A `--tlcrs-max-*` limit that trips in a late expansion stops the run with exit `4`, as in the search |
| Trace replay | A trace state that does not replay ends with `EvalException` `TLC_FAILED_TO_RECOVER_NEXT` (or `_INIT`), exit `1`, no `Finished` line |
| Stuttering | A cycle that ends on the start fingerprint prints `State <start + 1>: Stuttering` (`LiveWorker.java:959-961`) |
| Random values | A late expansion runs in its own worker random context, seeded from the expanding BFS state after its own successors |
| Random limit | The jar draws again for each late node. `tlc-rs` draws once for each concrete state and keeps that result. A count line can then differ by the late successors |
| Initial states | A late initial state replays `Init` from the seed in the main random context, as the search does |
| `TLCSet` | A late expansion saves the `TLCSet` values and the stop request first and restores them after. It does not change what the search reads |
| Discovery parent | `tlc-rs` rebuilds a BFS state from its first parent in expansion order. With `-workers 1` this parent made the state first |
| Parent race | With `-workers N`, another parent can store the state first. The adapter compares each successor with the BFS fingerprint and uses the stored path on a mismatch |
| Current state | `TLCGet("level")` in a late expansion reads the expanding BFS state, as `IdThread` does in the jar |
| Directed cases | `liveness-late-unknown-successor-fp0`, `liveness-view-unrecoverable-fp0`, `liveness-stuttering-cycle-state-fp0`, `liveness-late-random-successor-fp12` |
| Gate | `liveness-check` at `-fp 0,3,12,46`: `92` of `92` runs equal on the `23` census specs of the review corpus (`5` census specs absent there) |
| Sweep | `26` `SYMMETRY` or `VIEW` liveness cases at `-fp 0..130`: `3,406` of `3,406` runs equal |
| Other modes | `-lncheck` default: `156` of `156` equal; `-workers 2` and `4`: `412` of `416` verdicts and totals equal, `4` where the jar changes between runs |
| Threads | With the adapter, the solutions run one after another in the calling thread, also with `-workers N` |
| Thread cost | No parallel branch check for these specs; scoped threads have no evaluator setup, and the count line needs every branch |

Procedure to rebuild a concrete late state:

1. Find the BFS parent of each state: the first expanded state with an edge to it.
2. Replay the representative from the initial states along these parents.
3. Generate the in-model successors of the representative in generation order.
4. Select the successor that the stored edge position names.
5. Evaluate the state predicates, the actions and the tableau on that concrete state.
6. Do the steps without output (`sink::silenced`) and without coverage counts (`coverage::paused`).
7. Restore the caller's random state and current state after each step (`RandomContext`).

Open gaps after the `#103` review (`-workers 1`, `-lncheck final`, `-deadlock`):

| Gap | Reproducer | Jar | `tlc-rs` |
|---|---|---|---|
| Totals after a late evaluation error | `LateEvaluationError` `-fp 0` | Totals when the BFS state failed: `11` generated, `5` distinct, `2` on queue | Totals at the end of the search: `20`, `6`, `0` |
| Cycle start under `SYMMETRY` | `LivenessCycleStart` `-fp 0`, `1` and `84` | Cycle starts at state `3` | Other start state; some cycles do not replay (exit `1`, jar exit `13`) |
| `VIEW` without a tableau | `SymmetryViewVerdict` `-fp 1` | No error at `-fp 1, 2, 3, 5, 7..19` | Violation at every `-fp`; `VIEW` alone also gives another trace |
| `-coverage` with a tableau | `tm/symmetry` `SymmetryLivenessTableauMC` and `NoSymmetryLivenessTableauMC`, `-fp 3 -coverage 1` | Counts each sub-expression, late expansions too (`Req` `72:810`) | Other coverage text, also without `SYMMETRY`; late expansions are not counted (`72:552`) |

The first three reproducers are in `xtask/cli-fixtures`. All four gaps existed before the change for `#103`.

Run concurrent jar processes only with separate temporary folders (`-Djava.io.tmpdir`).
Without them, `70` of `2,227` sweep runs failed in the jar (empty output or a lexical error at `<EOF>`).

Multi-worker measurements (not a declared limit):

| Case | Jar | `tlc-rs` |
|---|---|---|
| `LivenessSymmetryOrder`, `-workers 4` | Exit `0` in `5` of `6` runs (drops the violation) | Exit `13` in `6` of `6` runs |
| `NQ/MC`, `NQ/MCa`, `-workers 2 -fp 0` | `6` states, `3` of `3` runs equal | `7` states, `3` of `3` runs equal |

This page claims jar parity for counterexamples at `-workers 1` only.
