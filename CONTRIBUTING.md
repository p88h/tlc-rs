# Contributing to `tlc-rs`

**Júlio Fábio Chagas ([`samuraisatoshi`](https://github.com/samuraisatoshi))** maintains `tlc-rs` under strict architectural and behavioral-oracle contracts.
Contributors submit changes through a Linux-inspired release train (`feat/*` and `fix/*` -> `next` -> `rc/vX.Y.Z` -> `main`).

---

## 1. Linux-Inspired Branch Topology and Merge Governance

| Tier | Branch Pattern | Role | Permitted Pull Requests |
| :--- | :--- | :--- | :--- |
| **Subsystem Topic** | `feat/<subsys>-<topic>`, `fix/<subsys>-<defect>` | Short-lived contributor worktree. | Targets `next` (Merge Window) or `rc/vX.Y.Z` (Stabilization). |
| **Integration Tree** | `next` | Linux-next integration branch. | Validated features, refactors, performance work, and tooling updates. |
| **Release Candidate** | `rc/vX.Y.Z` | Stabilization freeze branch. | Defect fixes with `Fixes: <sha>`, security hardening, parity fixes, and docs. |
| **Sovereign Mainline** | `main` | Immutable production release line. | Single Release Promotion PR (`rc/vX.Y.Z -> main`) after full validation. |

1. **Protected Branches (`main`, `next`, `rc/*`)**: Repository rulesets block direct pushes, force-pushes, and deletions on `main`, `next`, and `rc/*`.
2. **No Routine Pull Requests to `main`**: Submit everyday feature and fix Pull Requests to `next` or `rc/vX.Y.Z`, not `main`.
3. **Mandatory Code Owner Approval**: [`.github/CODEOWNERS`](.github/CODEOWNERS) requires explicit approval from `@samuraisatoshi` (or delegated code owners) on every Pull Request.
4. **Mandatory CI Gates**: Every Pull Request must pass the `fmt + clippy + test + PlusCal rulers` check in [`.github/workflows/ci.yml`](.github/workflows/ci.yml).
5. **Linear Squash History**: Pull Requests merge via **Squash Merge** only and delete short-lived topic branches automatically.
6. **Release Tags Only on `main`**: Cut official `vX.Y.Z` tags only on `main` after explicit owner sign-off and `Cargo.toml` alignment.

---

## 2. Mandatory Architectural Rules

Every pull request must satisfy these `6` non-negotiable engineering invariants:

1. **Hexagonal Architecture**: Preserve strict dependency direction across the `11` workspace crates (`obsidian-vault/01-Architecture/ARCHITECTURE.md`).
2. **SOLID and Domain-Driven Design**: Keep domain aggregates cohesive and isolate CLI, filesystem, and subprocess adapters behind explicit ports.
3. **File Size Ceiling (`LOC <= 550`)**: No Rust source file (`.rs`) may exceed `550` lines.
4. **Zero Code Comments in New Rust Diffs**: Write self-explanatory Rust types and functions without inline comments in submitted diffs.
5. **Zero External Crates in the Core**: Do not add third-party crates to the core workspace. Only the separate `jit/` workspace may use crates from `jit/deny.toml`, with owner approval (`obsidian-vault/04-Operations/SECURITY-POSTURE.md`).
6. **ASD-STE100 Documentation**: Write all documentation in EN-US following ASD-STE100 active-voice rules (`<= 20` words per sentence).

---

## 3. Behavioral Oracle Requirement (`tla2tools.jar v1.7.4`)

The pinned `.refs/tla2tools.jar` (`v1.7.4`, commit `5a47802`) defines behavioral truth (`obsidian-vault/02-Verification/PARITY-AND-EQUIVALENCE.md`).
Every bug report or semantic change must include an executable command and compare `tlc-rs` output against `tla2tools.jar`.

---

## 4. Contribution Procedure

1. Fork `samuraisatoshi/tlc-rs` and create a topic branch (`feat/<subsys>-<topic>` or `fix/<subsys>-<defect>`) from `next` (or `rc/vX.Y.Z` for RC fixes).
2. Implement your change while keeping every `.rs` file at or below `550` lines.
3. Run all mandatory local gates before opening a pull request:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
cargo run --release -q -p xtask -- pcal-port --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-labels --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-ast-raw --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-gen --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-crc --corpus corpus/pcal-examples
```

4. When touching evaluator, checker, or CLI behavior, run the differential oracle rulers (`cargo xtask fetch-oracle && cargo xtask doctor`):

```sh
./target/release/xtask eval-check
./target/release/xtask check-check
./target/release/xtask cli-check --binary target/release/tlc-rs --work /tmp/tlc-cli-check
```

   To also fetch the pinned TLC `v1.8.0` jar (`.refs/tla2tools-1.8.0.jar`), run `cargo xtask fetch-oracle --with-tlc18`.
   The `v1.7.4` rulers use only the `v1.7.4` jar. `doctor` reports the `v1.8.0` jar as an advisory line only.

   Also run the additive TLC `v1.8.0` fixture ruler. It needs no jar:

```sh
./target/release/xtask tlc18-check --binary target/release/tlc-rs --work /tmp/tlcrs-tlc18-check
```

   The ruler reads `xtask/tlc18-fixtures/known.tsv`, the known-differences ledger (`id`, short reason, SHA-256 of the masked `tlc-rs` text). Obey these rules:

   1. Do not add a row for a new difference without a reason that names the TLC `1.8` behavior.
   2. When a TLC `1.8` feature makes a case equal, remove its row in the same pull request. A `stale` row fails the check.
   3. When a change alters the `tlc-rs` text of a known case, the case is `changed` and the check fails. Read the text with `--outputs <folder>`. Then write its SHA-256 in the row.
   4. After a fixture change, regenerate `expected/` with `./target/release/xtask tlc18-oracle --jar .refs/tla2tools-1.8.0.jar [--java <java>] --work /tmp/tlcrs-tlc18-oracle`.
   5. Do not add a `1.8` mask to the `v1.7.4` normalizer (`xtask/src/domain/normalizer.rs`). Put `1.8` masks in `xtask/src/domain/tlc18.rs`.

5. Open a pull request against `next` (or `rc/vX.Y.Z` with a `Fixes: <sha>` trailer) and complete [`.github/PULL_REQUEST_TEMPLATE.md`](.github/PULL_REQUEST_TEMPLATE.md).

---

## 5. Applying Repository Rulesets (`main`, `next`, `rc/*`)

Run the ruleset provisioning script whenever repository branch governance changes:

```sh
./.github/scripts/enable-main-protection.sh
```

The script configures Squash-only merges, enables Private Vulnerability Reporting, and enforces pull-request and CI gates across `main`, `next`, and `rc/*`.
All non-admin pull requests also require explicit Code Owner review approval.
