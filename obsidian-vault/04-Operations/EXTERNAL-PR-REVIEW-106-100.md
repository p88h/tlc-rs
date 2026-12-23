---
title: Zero-Trust Review Dossier for External PRs #106 and #100
project: tlc-rs
version: v0.5.0
updated: 2026-12-23
---

# Zero-Trust Review Dossier: External PRs `#106` and `#100`

This document records local zero-trust evaluations against `origin/next` (`7039be3`).
Neither external Pull Request is merged.
Owner sign-off is required before any merge (`AGENTS.md` §6.2).

## 1. Executive Summary

| PR | Head SHA | Issue | Author | Cross-Model Verdict (`Gemini Carbon (High)`) | Recommendation |
| :--- | :--- | :--- | :--- | :--- | :--- |
| [`#106`](https://github.com/samuraisatoshi/tlc-rs/pull/106) | `03e4bf3` | `#103` | `@p88h` | `REQUEST_CHANGES` (`2 HIGH`, `3 MEDIUM`, `1 LOW`) | Do not merge yet; fix `HIGH-1`, `HIGH-2`, and `MEDIUM-2` first |
| [`#100`](https://github.com/samuraisatoshi/tlc-rs/pull/100) | `816414a` | `#94` | `@p88h` | `APPROVE_WITH_NOTES` (`0 CRITICAL`, `0 HIGH`, `0 MEDIUM`, `3 LOW`) | Safe for owner-approved merge (optional `LOW` follow-up) |

## 2. Automated Static Security and Governance Audit

| Check | PR `#106` (`7039be3..03e4bf3`) | PR `#100` (`7039be3..816414a`) |
| :--- | :--- | :--- |
| Merge tree vs `origin/next` | Clean (`rc=0`) | Clean (`rc=0`) |
| Binary files in diff | `0` | `0` |
| BiDi Unicode control chars | `0` | `0` |
| Added `unsafe` blocks | `0` | `0` |
| External crates in `Cargo.lock` | `0` | `0` |
| Added comments in `.rs` lines | `0` | `0` |
| `.rs` files exceeding `540` LOC | `0` (max `527`) | `0` (max `533`) |
| `thread_local! RefCell` defects | `0` new defects | `0` new defects |

## 3. Local Verification Gates

| Gate | PR `#106` on `7039be3` | PR `#100` on `7039be3` |
| :--- | :--- | :--- |
| `cargo test --workspace` | PASS (`rc=0`) | PASS (`rc=0`) |
| `tla-cli/tests/let_prime.rs` (PR `#125`) | Covered by workspace test | PASS (`rc=0`) |
| `spock check --no-cache formal/spock/` | PASS (`rc=0`) | PASS (`rc=0`) |
| `xtask eval-check` | PASS (`rc=0`, `1` excluded) | PASS (`rc=0`, `1` excluded) |
| `xtask check-check` | PASS (`267/267`) | PASS (`267/267`) |
| `xtask cli-check` | PASS (`294` equal, `98` directed, `0` diff) | PASS (`294` equal, `92` directed, `0` diff) |
| `xtask liveness-check` (`-fp 0,3,12,46`) | PASS (`108` equal, `0` diff, `0` stale, `1` excluded) | PASS (`rc=0`, `LIVE-SYM-LATE` + `EWD840/MC` excluded) |
| `xtask tlc18-check` | PASS (`rc=0`) | PASS (`rc=0`) |

## 4. Same-Machine Interleaved A/B Benchmarks (Apple M5, `3` Rounds Median)

### PR `#106` vs `next` (`7039be3`)

| Case | `next` Median | PR `#106` Median | Ratio | Exit Code | States (`gen/dist`) |
| :--- | ---: | ---: | ---: | :---: | :--- |
| `SymmetryLivenessTableauMC@fp3` (`-workers 1`) | `0.0155s` | `0.0141s` | `0.911x` | `13/13` | `779/168` vs `779/168` |
| `OneBitMutexMC@fp12` (`-workers 1`) | `0.0080s` | `0.0082s` | `1.028x` | `13/13` | `133/68` vs `133/68` |
| `MCKVSSafetySmall` (`-workers 1`) | `0.0033s` | `0.0035s` | `1.047x` | `150/150` | `n/a` (expected parse exit) |

### PR `#100` vs `next` (`7039be3`)

| Case | `next` Median | PR `#100` Median | Ratio | Exit Code | States (`gen/dist`) |
| :--- | ---: | ---: | ---: | :---: | :--- |
| `Huang` (`-workers 1`) | `0.0085s` | `0.0084s` | `0.987x` | `150/150` | `n/a` (expected parse exit) |
| `Chameneos` (`-workers 1`, `RECURSIVE`) | `0.0927s` | `0.0908s` | `0.980x` | `0/0` | `104697/34534` vs `104697/34534` |
| `RecOpCallerCount` (`-workers 1`) | `0.0057s` | `0.0054s` | `0.954x` | `12/12` | `2/2` vs `2/2` |

Local A/B runs on `Chameneos` (`-2.0%`) and `RecOpCallerCount` (`-4.6%`) match the `-4.3%` gain reported by `@p88h` on `MCOne`.

## 5. Detailed Adversarial Findings

### PR `#106` (`REQUEST_CHANGES`)

| ID | Severity | Location | Finding | Required Action |
| :--- | :--- | :--- | :--- | :--- |
| `106-H1` | `HIGH` | `checker/behavior.rs:148-160`, `checker/mod.rs:436-452`, `run.rs:130-136,282-286` | `ErrorClass::LimitReached` exits as `Outcome::Exited(1)` and prints a bogus `tlc-rs.LimitReached` exception instead of `EXIT_LIMIT`. | Route `LimitReached` to `stopped_by_limit_now()` and check limit state before `outcome.exited`. |
| `106-H2` | `HIGH` | `checker/liveness/late.rs:109,134-135` | `first_initial` keeps advanced `RANDOM` state and `.ok()?` discards `ValueError`, silently degrading late nodes to `fill_stored`. | Reset `RandomContext` for `first_initial` and propagate replay errors through `self.failure`. |
| `106-M1` | `MEDIUM` | `checker/liveness/late.rs:64-80,265-279`, `checker/parallel.rs:236-315` | Under `-workers > 1`, batched `local_live_steps` can make `discovery_parents` reconstruct a non-canonical symmetric state. | Track canonical winning parent during `fps.put` or restrict replay claims explicitly. |
| `106-M2` | `MEDIUM` | `formal/spock/` (`0` models added) | New `LateSlots`, `Representatives`, `RandomContext`, and `Outcome::Exited` lifecycles lack Spock models (`AGENTS.md` §7.5). | Add a Spock model covering `LateSlots` reclamation and limit/error exit routing. |
| `106-M3` | `MEDIUM` | `checker/liveness/late.rs:176,318-322` | `quietly` does not snapshot `checker_view::VIEW` (`TLCSet` leaks); per-state cache can alter `RandomElement` edges across tableau nodes. | Save and restore `VIEW` inside `quietly`; update `DECLARED-LIMITS.md:67`. |
| `106-L1` | `LOW` | `tla-cli/src/llm/parse.rs:285-289`, `ARCHITECTURE.md:77`, `DECLARED-LIMITS.md:61,107` | Telemetry maps `Outcome::Exited(1)` to `USAGE_OR_IO_ERROR`; two doc lines exceed ASD-STE100 rules. | Map replay exit failures separately; shorten `ARCHITECTURE.md:77` and fix `DECLARED-LIMITS.md`. |

Note: `LateSlots` (`u64` monotonic handles) forms a cycle-free DAG, and `RandomContext::worker_for` safely uses `StateId` from PR `#121`.

### PR `#100` (`APPROVE_WITH_NOTES`)

| ID | Severity | Location | Finding | Action |
| :--- | :--- | :--- | :--- | :--- |
| `100-F1` | `LOW` | `tla-eval/src/tool/strict_analysis.rs:30`, `op_purity.rs:19-31` | `detect_strict_params` re-walks `def.body` instead of checking `purity.is_pure(op_def)`. Overridden stubs keep `strict_params = Some(...)`; runtime stays sound via `info.tail` precedence. | Optional cleanup: return `None` when `!purity.is_pure(op_def)`. |
| `100-F2` | `LOW` | `OP-PURITY-SCC.md:58`, `strict_analysis.rs:165,533` | Step `2` has `21` procedural words (limit `20`); `strict_analysis.rs` reaches `533/540` LOC with dead `Scope.params`. | Trim line `58` and remove dead field in follow-up. |
| `100-F3` | `LOW` | `tla-eval/src/flat/purity.rs:142-149` | Pre-existing `walk_expr` omits `USER_DEFINED_OP_KIND` guard on `let_in.op_defs`; safe because `!let_in.insts.is_empty()` exits earlier. | Optional defensive guard. |

## 6. Owner Sign-Off Checklist

1. **PR `#100`**: Approve and squash-merge into `next` (no blocking findings; verified compatible with PR `#116` and PR `#125`).
2. **PR `#106`**: Request changes from `@p88h` (or land fixes on a stabilization branch) for `106-H1`, `106-H2`, `106-M2`, and `106-M3`.
3. **Wave 1 impact**: Wave 1 extensions (`--tlcrs-ext`) live in new submodules and do not conflict with PR `#100`.
