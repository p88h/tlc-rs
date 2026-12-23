---
title: RFC — v0.6.0 Beyond-TLC Extensions and Opt-In Contract
project: tlc-rs
version: v0.6.0-draft
updated: 2026-12-23
---

# RFC: `v0.6.0` Beyond-TLC Extensions (`--tlcrs-ext`)

This RFC defines the opt-in CLI contract, architecture, and independent verification oracles for Wave 1 extensions.
It also proposes an owner-approved update to `AGENTS.md` §3 for isolated external-crate workspaces.

## 1. Motivation

Differential parity against `Java TLC 1.8.0` guarantees soundness but caps verification at TLC's `1997` feature boundary.
Hillel Wayne's challenge (*"My challenge to everyone making TLA+ model checkers"*, Dec 2026) identifies practical capabilities beyond TLC.
Wave 1 delivers three high-value, low-risk capabilities without altering default TLC behavior.

## 2. Opt-In CLI Contract

Default runs (without new flags) preserve `100%` classic `tlc2.TLC` behavior, exit codes, and error diagnostics.

| Flag | Environment Variable | Accepted Values | Scope |
| :--- | :--- | :--- | :--- |
| `--tlcrs-ext` | `TLCRS_EXT` | `on`, `off`, `1`, `0` (bare flag = `on`) | Enables all Wave 1 beyond-TLC semantic extensions. |
| `--tlcrs-check-machine-closure` | `TLCRS_CHECK_MACHINE_CLOSURE` | `on`, `off`, `1`, `0` (bare flag = `on`) | Runs the fairness machine-closure linter after state/SCC analysis. |

1. Update `tla-cli/src/help/agent-help.txt` and regenerate `golden/help-seals.tsv` via `cargo xtask help-seal`.
2. Preserve `TLC_LIVE_WRONG_FORMULA_FORMAT` and left-to-right conjunct order whenever `--tlcrs-ext` is off.
3. Emit deterministic `ASD-STE100 5W2H` (`--tlcrs-llm`) and `tlcrs.trace.v1` (`--tlcrs-trace-json`) diagnostics on linter failures.
4. Return exit code `13` when `--tlcrs-check-machine-closure` detects an unreachable-fairness state.

## 3. Wave 1 Architecture (Hexagonal, `LOC <= 540`, `0` Core Crates)

Existing files `tla-check/src/liveness/compact_graph.rs` (`540` LOC) and `live_expr.rs` (`521` LOC) sit near the file limit.
Place every Wave 1 feature in new cohesive submodules.

| Wave | Feature | Spock Model | New Submodules | Default (Flag Off) |
| :--- | :--- | :--- | :--- | :--- |
| `1A` | Def-use conjunct reordering (`x' > x /\ x' = x + 1`) | `formal/spock/ext_conjunct_reorder.spock` | `tla-eval/src/tool/conjunct_reorder.rs` | Left-to-right `next_conjunction` |
| `1B` | Fairness machine-closure linter | `formal/spock/ext_machine_closure.spock` | `tla-check/src/liveness/machine_closure.rs` | Disabled |
| `1C` | Temporal action formulas (`<><<A>>_v`, `P => [][A]_v`) | `formal/spock/ext_temporal_actions.spock` | `tla-eval/src/spec/config_ext.rs`, `tla-check/src/liveness/ext_temporal.rs` | Classic TLC rejection |

### 1A: Static Def-Use Conjunct Reordering

1. Inspect top-level conjuncts inside `next_conjunction` when `--tlcrs-ext` is enabled.
2. Classify each conjunct into pure guards, primed definitions (`x' = e`, `x' \in S`, `UNCHANGED x`), and primed reads.
3. Emit a deterministic topological order that evaluates definitions before dependent reads and guards.
4. Preserve original order for cycles, side-effecting calls (`Print`, `TLCSet`), or already-ordered conjuncts.
5. Keep `tlc-rs-jit` sound by matching flat lowering or cleanly falling back to `interp` when reordering is active.

### 1B: Fairness Machine-Closure Linter

1. Build the reachable state graph and Tarjan SCC condensation from the explored transition graph.
2. Evaluate every fairness clause (`WF_v(A)`, `SF_v(A)`) on SCCs and internal edges using the existing evaluator.
3. Mark an SCC as fair-accepting when it satisfies every declared fairness constraint.
4. Propagate backward reachability from fair-accepting SCCs (and terminal states when no fairness constrains them).
5. Flag any reachable state that cannot reach a fair-accepting SCC, and extract a shortest witness trace from `Init`.

### 1C: Expanded Temporal Equations (`<><<A>>_v` and `P => [][A]_v`)

1. Recognize level `<= 1` state preconditions implicating `[][A]_v` (`P => [][A]_v`) when `--tlcrs-ext` is active.
2. Evaluate `P` on each initial state; enforce `[][A]_v` along transitions reachable from initial states satisfying `P`.
3. Lower `<><<A>>_v` to a `2`-state reachability automaton tracking whether `<<A>>_v` has fired on each path.
4. Reject with a concrete lasso counterexample when a fair path does not fire `<<A>>_v`.
5. Keep classic `pem.rs` classification unchanged when `--tlcrs-ext` is off.

## 4. Independent Verification Oracles (No TLC Dependency)

| Feature | Oracle Strategy | Proof Requirement |
| :--- | :--- | :--- |
| `1A` Conjunct reorder | Metamorphic oracle | Permuted conjuncts produce identical state sets, counts, and verdicts as canonical order and `Java TLC 1.8.0`. |
| `1B` Machine-closure | Exhaustive finite-graph oracle | Rust brute-force reachability checker agrees on every generated graph (fair, deadlock, impossible `WF`/`SF`). |
| `1C` `<><<A>>_v` & `P => [][A]_v` | Exhaustive lasso oracle | Brute-force checker over all finite lassos matches product-automaton verdicts and counterexamples. |

Each Wave 1 feature also carries a verified `formal/spock/` specification (`spock check --no-cache formal/spock/`).

## 5. Proposed Update to `AGENTS.md` §3 (Awaiting Owner Approval)

This section does not edit `AGENTS.md`.
The owner must approve this text before applying it to `AGENTS.md` §3:

```markdown
## 3. Repository and CLI Boundaries (Proposed Revision)

1. Do not modify files or branches outside the active workspace repository.
2. Preserve `100%` classic CLI behavior (`tlc-rs [options] <Spec>`).
3. Keep the core workspace and the `tlc-rs` artifact at zero external crates (`0` dependencies).
4. Allow mature external crates only in isolated workspaces (`jit/`, `ontology/`, `ext/`).
5. Prefer pure-Rust crates with permissive licenses (`MIT`/`Apache-2.0`) and zero `build.rs` C toolchains.
6. Isolate each external crate behind hexagonal ports and adapters without leaking external types into core crates.
7. List every isolated-workspace crate with an exact version in that workspace's `deny.toml`.
8. Require owner approval in a Pull Request for each new crate or version change in any `deny.toml`.
9. Do not make any core crate depend on an isolated workspace crate.
```

Candidate crates for post-`v0.6.0` evaluation (not imported in Wave 1):

| Domain | Pure-Rust Candidates | Potential Role |
| :--- | :--- | :--- |
| OWL 2 ontology | `horned-owl` | Load and validate *Specifying Systems* and domain ontologies |
| RDF / SPARQL graph | `oxigraph`, `sophia` | Query `Impl` to `Abstract` alignments and blast radius |
| Exact rationals (`Reals`) | `num-bigint`, `num-rational` | Exact arithmetic without IEEE 754 rounding errors |
| Witness / CEGIS (`\EE`) | `varisat`, `splr` | Propose hidden-variable witnesses verified by `tlc-rs` |
