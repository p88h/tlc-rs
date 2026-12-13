# Chapter 5 — Linux-Inspired Release Governance (`05-Release-Governance-LLM`)

> **Human Edition**: [`05-Release-Governance`](./05-Release-Governance)

## 1. `5W2H` Context Header

```text
WHO=llm-agent
WHAT=LINUX_RELEASE_TRAIN_GOVERNANCE
WHEN=branch-creation-or-pr-routing
WHERE=samuraisatoshi/tlc-rs(next,rc/vX.Y.Z,main)
WHY=prevent-premature-releases-and-protect-mainline
HOW=route-topic-prs-to-next-or-rc-then-promote-to-main
HOW_MUCH=tiers=4,direct_main_prs=0,auto_tags=0
```

## 2. Deterministic Branch Routing Matrix

| Task Type | Base Branch | Topic Branch Prefix | PR Target | Allowed Tagging |
| :--- | :--- | :--- | :--- | :--- |
| New feature or refactor | `next` | `feat/<subsys>-<topic>` | `next` | None |
| Defect fix during Merge Window | `next` | `fix/<subsys>-<defect>` | `next` | None |
| Regression fix during RC Freeze | `rc/vX.Y.Z` | `fix/<subsys>-<defect>` | `rc/vX.Y.Z` (`Fixes: <sha>`) | Optional `vX.Y.Z-rcN` (owner command only) |
| Patch fix after release | `next` (merge first) | `fix/<subsys>-<defect>` | `next`, then cherry-pick to `rc/vX.Y.(Z+1)` cut from tag `vX.Y.Z` | None |
| Final Release Promotion | `main` (linear branch from the `rc/vX.Y.Z` tree) | `release/vX.Y.Z-promotion` | `main` | `vX.Y.Z` on `main` (owner command only) |

## 3. Mechanical CI Release Guards (`.github/workflows/release.yml`)

| Guard | Condition Enforced | Failure Action |
| :--- | :--- | :--- |
| **Tag Format** | Matches `^v([0-9]+\.[0-9]+\.[0-9]+)(-rc[0-9]+)?$` | Abort `preflight` before matrix build. |
| **SemVer Lock** | `BASE_VER` equals `tla-cli/Cargo.toml` and all `plugin.json` manifests | Abort `preflight` before matrix build. |
| **Mainline Ancestry** | Stable `vX.Y.Z` commit is an ancestor of `origin/main` | Abort `preflight` before matrix build. |
| **Tap Isolation** | `sync-tap` skips `-rc*` tags and GitHub pre-releases | Keep `samuraisatoshi/homebrew-tap` on stable releases only. |

## 4. Mandatory Agent Rules

1. Branch routine feature and defect tasks from `next`.
2. Open routine Pull Requests against `next` or `rc/vX.Y.Z`.
3. Do not open routine feature or defect Pull Requests directly against `main`.
4. Include a `Fixes: <sha>` trailer on every Pull Request targeting `rc/vX.Y.Z`.
5. Do not create any Git tag or GitHub Release without an explicit owner instruction.
6. Do not open a direct `rc/vX.Y.Z -> main` Pull Request. It conflicts with squash history.
7. Create the promotion branch with `git commit-tree <rc tree> -p origin/main`.
8. Merge with `gh pr merge --squash --admin` only after owner approval.
9. Do not cut a patch `rc` branch from `next`. Cut it from tag `vX.Y.Z`.
10. Record each feature of the next MINOR version on an issue with milestone `vX.Y.0`.

## 5. LLM-Facing Surface Checklist

Run this checklist when a Pull Request changes a flag, an environment variable, or an output message.

| Step | Command or File |
| :--- | :--- |
| 1 | Edit `tla-cli/src/help/agent-help.txt` |
| 2 | `cargo xtask help-seal` |
| 3 | Rebuild `tla-cli` (the seal is in the binary) |
| 4 | `cargo xtask help-check --binary target/release/tlc-rs` |
| 5 | Run tests `help_integrity` and `wiki_asd_ste100` |
| 6 | Update wiki (human and `-LLM`), skill references, `README*.md` |

Use `WHAT=LIMIT_STOPPED` for a limit stop.
