---
title: RFC — v0.7.0 Beyond-TLC Wave 2, Compaction, and Static Audit
project: tlc-rs
version: v0.7.0-draft
updated: 2026-12-24
---

# RFC: `v0.7.0` Beyond-TLC Wave 2 (`--tlcrs-ext`, `--tlcrs-audit`)

This RFC defines the CLI contract, hexagonal submodule layout, Spock models, and verification oracles for `v0.7.0`.
All Wave 2 features keep zero external crates inside the core `tlc-rs` artifact.

## 1. Scope and Objectives

Wave 1 (`v0.6.0`) moved the Hillel Wayne challenge score from `0 / 10` to `4 / 10`.
Wave 2 (`v0.7.0`) raises that score to `7 / 10`, adds exact discrete compaction, and delivers static pre-proof auditing.

| ID | Feature | Flag / Activation | Goal |
| :--- | :--- | :--- | :--- |
| `2A` | While-plus operator (`F -+-> G`) | `--tlcrs-ext` | Compile `F -+-> G` (including nesting) to a latched Büchi automaton |
| `2B` | Action composition (`\cdot`, `ENABLED Next^+ /\ P`) | `--tlcrs-ext` | Evaluate intermediate states and bounded transitive closure `Next^+` |
| `2C` | Sound `SYMMETRY` liveness + ordinal symmetry | `--tlcrs-ext` | Track canonical edge permutations (Emerson–Sistla) and ordinal reductions |
| `2D` | Exact discrete domain compaction | Transparent in `tla-layout` | Bijectively remap sparse integer domains with bit-identical fingerprints |
| `2E` | Static pre-proof spec audit | `--tlcrs-audit` / `TLCRS_AUDIT` | Report four defect classes in `5W2H`, `tlcrs.trace.v1`, and MCP |

## 2. Opt-In CLI Contract

Default runs without opt-in flags preserve `100%` classic `tlc2.TLC` behavior, exit codes, and oracle parity.

| Flag | Environment Variable | Accepted Values | Scope |
| :--- | :--- | :--- | :--- |
| `--tlcrs-ext` | `TLCRS_EXT` | `on`, `off`, `1`, `0` (bare flag = `on`) | Enables Wave 1 and Wave 2 semantic extensions (`2A`, `2B`, `2C`). |
| `--tlcrs-audit` | `TLCRS_AUDIT` | `on`, `off`, `1`, `0` (bare flag = `on`) | Runs static pre-proof audit before BFS (`2E`). |

1. Preserve `arrow_keeps_the_java_level_error` for `-+->` when `--tlcrs-ext` is off.
2. Preserve the classic `OPCODE_CDOT` error when `--tlcrs-ext` is off.
3. Preserve warning `2279` and `liveness-check 108 / 108` under `SYMMETRY` when `--tlcrs-ext` is off.
4. Update `tla-cli/src/help/agent-help.txt` and regenerate `golden/help-seals.tsv` via `xtask help-seal` for `--tlcrs-audit`.
5. Emit deterministic `ASD-STE100 5W2H` (`--tlcrs-llm`) and `tlcrs.trace.v1` (`--tlcrs-trace-json`) diagnostics on audit findings.

## 3. Hexagonal Submodule Layout and `LOC <= 540` Guardrails

Existing modules sit close to the `540` LOC limit (`live_expr.rs` `521`, `compact_product.rs` `502`, `observe.rs` `533`, `tla-cli/src/lib.rs` `540`).
Place every Wave 2 feature in new cohesive submodules with minimal wiring.

| Phase | ID | New Submodules | Spock Model | Wiring Constraint |
| :--- | :--- | :--- | :--- | :--- |
| `1` (parallel) | `2A` | `tla-check/src/liveness/while_plus.rs` | `formal/spock/ext_while_plus.spock` | Do not push `live_expr.rs` past `540` LOC. |
| `1` (parallel) | `2B` | `tla-eval/src/tool/action_comp.rs` | `formal/spock/ext_action_comp.spock` | Fallback cleanly to `interp` in `flat/precheck.rs`. |
| `1` (parallel) | `2E` | `tla-sema/src/audit.rs`, `tla-cli/src/audit_cmd.rs`, `tla-cli/src/mcp/audit_tool.rs` | `formal/spock/ext_static_audit.spock` | Extract helpers before editing `lib.rs`, `options.rs`, `tools.rs`. |
| `2` (after `2A`) | `2C` | `tla-check/src/liveness/sym_emerson_sistla.rs`, `tla-value/src/ordinal_sym.rs` | `formal/spock/ext_symmetry_liveness.spock` | Serialized after `2A` to avoid conflicts in `3` shared liveness files. |
| `3` (isolated) | `2D` | `tla-layout/src/compact_domain.rs` | `formal/spock/flat_discrete_compaction.spock` | Keep `observe.rs` and `fp_plan.rs` at `LOC <= 540`. |

### 3.1 Static Audit Finding Codes (`2E`)

| Code | Meaning |
| :--- | :--- |
| `TRIVIAL_INVARIANT` | Invariant checks a tautology or weak condition disconnected from state transitions. |
| `UNDER_SAMPLED_CONCURRENCY` | Constant bounds prevent concurrent interleavings across processes. |
| `MISSING_FAILURE_MODES` | Next-state actions omit retries, timeouts, duplicates, or partial failures. |
| `DISCONNECTED_STATE` | Declared variable does not appear in any invariant or temporal property. |

## 4. Phase Order from Blast-Radius Measurement

Empirical cross-file impact analysis across `9,593` entities drives the execution order:

1. **Phase 0**: Merge `AGENTS.md` §3 isolated-workspace rules, publish this RFC, close or merge PR `#102`, and split `tla-eval/src/tool/init.rs` (`582` -> `<= 540` LOC).
2. **Phase 1 (parallel)**: Implement `2A`, `2B`, and `2E` concurrently (`0` shared source files between them).
3. **Phase 2 (sequential)**: Implement `2C` after `2A` merges (`3` shared files: `live_check.rs`, `compact_check.rs`, `checker/liveness/mod.rs`).
4. **Phase 3 (isolated)**: Implement `2D` after `2B` and `2C` merge (`53` referencing files across `tla-layout`, `tla-eval`, `tla-check`, `jit`).
5. **Phase 4 (Pre-RC stop)**: Update status docs, run `scripts/pre-rc-gate.sh` (`6 / 6`), refresh `ukar` DomainMap and Ontology (`0` drift), and stop before cutting `rc/v0.7.0`.

## 5. Independent Verification Oracles (No Java TLC Dependency)

| ID | Oracle Strategy | Acceptance Criterion |
| :--- | :--- | :--- |
| `2A` | Exhaustive finite-lasso oracle | Rust brute-force checker matches every verdict and counterexample for flat and nested `F -+-> G`. |
| `2B` | Relation-matrix oracle | Matrix product $R_A \cdot R_B$ and transitive closure $R^+$ match evaluator successor sets and `ENABLED`. |
| `2C` | Unsymmetrized differential oracle | Verdicts and lifted counterexample replays match the same model run without `SYMMETRY`. |
| `2D` | Metamorphic + A/B benchmark | `0` verdict/count/fingerprint changes across sparse and dense domains; RAM/wall A/B saved in `03-Performance/`. |
| `2E` | Synthetic defect corpus | All `4` defect codes detected accurately with `0` false positives on clean reference specs. |

## 6. Post-`v0.7.0` Boundary

This RFC keeps core crates at `0` external dependencies.
External workspaces (`ontology/`, `ext/`) approved under `AGENTS.md` §3 remain reserved for `v0.8.0` (`\EE`, exact `Reals`, Teko Lean 4 bridge).
