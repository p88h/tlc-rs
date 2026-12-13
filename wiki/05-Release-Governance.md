# Chapter 5 — Linux-Inspired Release Governance

> **LLM Edition**: Read [`05-Release-Governance-LLM`](./05-Release-Governance-LLM) for deterministic branch and release routing rules.

`tlc-rs` enforces a four-tier release train inspired by Linux kernel development.  
Incremental commits accumulate on `next` and stabilize on `rc/vX.Y.Z` before one promotion reaches `main`.

---

## 1. Four-Tier Branch Topology

| Tier | Branch Name | Lifecycle | Allowed Changes |
| :--- | :--- | :--- | :--- |
| **1. Topic** | `feat/<subsys>-<topic>`, `fix/<subsys>-<defect>` | Ephemeral per task | Scoped subsystem feature or defect fix. |
| **2. Integration** | `next` | Continuous Merge Window | Validated features, refactors, performance work, and harness add-ons. |
| **3. Stabilization** | `rc/vX.Y.Z` | Release Candidate Freeze | Regressions (`Fixes: <sha>`), security hardening, Java TLC parity, and docs. |
| **4. Mainline** | `main` | Sovereign Production Line | Single Release Promotion PR (`rc/vX.Y.Z -> main`) after full sign-off. |

---

## 2. Merge Window Procedure (`feat/*` -> `next`)

1. Synchronize local `next` with `origin/next`.
2. Create a subsystem branch named `feat/<subsys>-<topic>` or `fix/<subsys>-<defect>` from `next`.
3. Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.
4. Open a Pull Request targeting `next`.
5. Merge via Squash Merge after `CI (Tier 1)` and Code Owner review pass.

---

## 3. Stabilization Freeze Procedure (`next` -> `rc/vX.Y.Z`)

1. Bump workspace `Cargo.toml` and plugin manifests on `next` to target version `X.Y.Z` when cutting a candidate.
2. Push `origin/next` to `refs/heads/rc/vX.Y.Z` to open the stabilization freeze.
3. Submit only regression fixes (`Fixes: <sha>`), security fixes, and documentation updates to `rc/vX.Y.Z`.
4. Do not merge new features into `rc/vX.Y.Z`.
5. Optional pre-release tags (`vX.Y.Z-rc1`) skip Homebrew Tap updates automatically.

---

## 4. Mainline Release Promotion (`rc/vX.Y.Z` -> `main`)

1. Verify `Tier 1 CI` and all `12/12` `tla2tools.jar` differential parity rulers on `rc/vX.Y.Z`.
2. Validate standalone and add-on installation on target hardware (`macOS` and `Linux aarch64/x86_64`).
3. Create branch `release/vX.Y.Z-promotion` with `git commit-tree <rc tree> -p origin/main`.
4. Open one Release Promotion Pull Request from `release/vX.Y.Z-promotion` into `main`.
5. Merge with `gh pr merge --squash --admin` only after explicit repository owner approval.
6. Cut tag `vX.Y.Z` on `main` only when the owner explicitly commands the release.

The repository allows squash merge only. `main` holds squash commits, so a direct `rc/vX.Y.Z -> main` Pull Request conflicts.
The promotion branch keeps the tree of `rc/vX.Y.Z` and puts it on the linear history of `main`.
The rulesets have no bypass actors, so the owner uses `--admin`.

---

## 5. Patch Release Procedure (`vX.Y.Z` -> `vX.Y.Z+1`)

1. Create `fix/<subsys>-<defect>` from `next`.
2. Merge the fix into `next` first.
3. Create `rc/vX.Y.(Z+1)` from tag `vX.Y.Z`. Do not cut it from `next`.
4. Cherry-pick the fix. Add `Fixes: <sha>` to the commit message.
5. Bump `Cargo.toml`, `Cargo.lock`, plugin manifests, and README `TAG=` lines in one Pull Request.
6. Run `Tier 1 CI` and `Oracle Tier 2` on `rc/vX.Y.(Z+1)`.
7. Promote with the procedure in section 4.

`next` can hold unreleased features. A patch cut from `next` ships those features early.

---

## 6. Feature Release Procedure (next MINOR version)

1. Merge `feat/<subsys>-<topic>` branches into `next` during the Merge Window.
2. Record each feature on a GitHub issue with milestone `vX.Y.0`.
3. Open `rc/vX.Y.0` from `next` at feature freeze.
4. Run the stabilization procedure in section 3.
5. Promote with the procedure in section 4.

---

## 7. Pull Request Checklist For The LLM-Facing Surface

Apply this checklist when a Pull Request changes a flag, an environment variable, or an output message.

1. Edit `tla-cli/src/help/agent-help.txt`. Add or extend the `@topic`, `@alias`, and `@synonym` entries.
2. Run `cargo xtask help-seal`.
3. Rebuild `tla-cli`. The seal is part of the binary.
4. Run `cargo xtask help-check --binary target/release/tlc-rs`.
5. Run the tests `help_integrity` and `wiki_asd_ste100`.
6. Update the wiki chapters (human and `-LLM` editions), `wiki/04-Quick-Guide-LLM.md`, the skill references, and the four `README` files.
7. Use `WHAT=LIMIT_STOPPED` for a limit stop. Do not use `STOPPED_BY_LIMIT`.
