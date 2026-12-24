---
title: tlc-rs v0.6.0 Release Notes
project: tlc-rs
version: v0.6.0
updated: 2026-12-24
---

# `tlc-rs v0.6.0` — Beyond-TLC Wave 1, MCP Streaming Telemetry, and Liveness Parity

`tlc-rs v0.6.0` delivers opt-in Beyond-TLC Wave 1 extensions, bounded MCP progress streaming with unbounded entity counters, and major soundness fixes.
The core `tlc-rs` artifact stays at zero external crates.
Default CLI runs without opt-in flags preserve `100%` classic `tlc2.TLC` behavior.

## 1. Beyond-TLC Wave 1 Extensions (`--tlcrs-ext`, `#133`, `#135`, `#136`, `#137`)

1. **Def-use conjunct reordering (`#135`)**: Reorders pure conjuncts under `--tlcrs-ext` so definitions bind before dependent reads and guards.
2. **Fairness machine-closure linter (`#136`)**: Checks whether every reachable state can reach a fair-accepting SCC under `--tlcrs-check-machine-closure`.
3. **Extended temporal action formulas (`#137`)**: Supports `<><<A>>_v` and `P => [][A]_v` in `PROPERTY` checks under `--tlcrs-ext`.
4. **Independent verification**: Each Wave 1 feature ships with a `formal/spock/` model and an independent oracle independent of Java TLC.

## 2. MCP Streaming Telemetry and Entity Counters (`#139`, `#140`)

1. **Progress streaming (`#139`)**: Adds `--tlcrs-progress-json` (`tlcrs.progress.v1` NDJSON), MCP `notifications/progress`, `notifications/cancelled`, and Wave 1 MCP flags.
2. **Unbounded entity counters (`#140`)**: Tracks violations and eval errors per declared spec entity without an arbitrary `256` entity cap.
3. **Bounded multi-agent storage (`#140`)**: Uses adaptive emission cadence (`1s` -> `5s` -> `15s` -> `60s`), `O(1)` atomic MCP snapshots without `fsync`, and `4 MiB` rotated CLI logs.
4. **Fair worker budgeting and `-simulate` telemetry (`#140`)**: Splits `auto_workers` across concurrent MCP runs and publishes live entity counters in `-simulate` mode.

## 3. Soundness, Parity, and Performance Fixes (`#100`, `#144`, `#145`, `#146`, `#147`)

1. **SCC operator purity (`#100`)**: Determines operator purity by call-graph strongly connected components.
2. **IR register limit safety (`#144`, fixes `#134`, supersedes `#142`)**: Routes every register push through `push_reg`, fixes `compile_sso_node` scope pop, and adds boundary tests.
3. **Gated parallel BFS level barrier (`#145`, fixes `#141`, supersedes `#143`)**: Keeps `-workers N` level-exact when `TLCGet("level")`, `"diameter"`, `"stats"`, or a dynamic key is reachable.
4. **Concrete late tableau nodes (`#146`, fixes `#103`, supersedes `#106`)**: Builds late tableau nodes from concrete successors under `SYMMETRY` and `VIEW`, closing all four `LIVE-SYM-LATE` exclusions.
5. **Canary and gate alignment (`#138`, `#147`)**: Aligns `scripts/pre-rc-gate.sh` with `rustc 1.97.1` and passes Rust `1.101.0` canary clippy.

## 4. Contributors and Acknowledgments

Thank you to **Staszek Paśko ([`@p88h`](https://github.com/p88h))** for core contributions, soundness reports, and cluster re-validations in `v0.6.0`.
His work in this release includes `#100`, `#103`/`#106`/`#146`, `#134`/`#142`/`#144`, `#141`/`#143`/`#145`, and `#112` triage.
See [`../../CONTRIBUTORS.md`](../../CONTRIBUTORS.md) for the full contributor ledger.

## 5. Verification Gates (`PRE_RC_GATE_OK`)

| Gate | Result |
| :--- | :--- |
| `scripts/pre-rc-gate.sh` (`6` gates) | `PRE_RC_GATE_OK` (`6 / 6` pass) |
| `RefCell` thread-local audit | `14` thread-local cells audited, `0` re-entrancy violations |
| `spock check --no-cache formal/spock/` | `122 / 122` passed (`0.15 s`) |
| `xtask eval-check` | `297 / 297` equal (`1` excluded: `UserModuleOverride`) |
| `xtask check-check` | `267 / 267` equal (`0` diff) |
| `xtask cli-check` | `295 / 295` equal (`98 / 98` directed, `10` agent help) |
| `xtask liveness-check` (`-fp 0,3,12,46`) | **`108 / 108` equal** (`0` diff, `1` excluded: `EWD840/MC`, `0` stale) |
| `xtask tlc18-check` | `known 26`, `changed 0`, `new 0`, `stale 0` |
| `xtask help-check` | `336 / 336` checked (`0` problems) |
| `scripts/examples-parity.py` (`245` specs, `35s`) | `tlc-rs` `229` ok + `16` known; `tlc-rs-jit` `228` ok + `16` known + `1` `2PCwithBTM`; `TLC18=272.98s`, `tlc-rs=124.73s` (`2.19x` agg, `20.80x` med), `tlc-rs-jit=128.03s` (`2.13x` agg, `6.73x` med) |
| Core supply chain | `0` external crates in `Cargo.lock` |

## 6. Known Deferred Delta

Issue `#112` remains open for Case `D` (`W2` and `lazy-arg-cache*`), where `tlc-rs` matches `TLC 1.7.4`.
Cases `A`, `B`, `C`, `E`, and `F` match both `TLC 1.7.4` and `TLC 1.8.0` on `v0.6.0`.

## 7. Install `v0.6.0`

### Homebrew (macOS and Linux)

```sh
brew upgrade tlc-rs
```

### Shell Installer (macOS and Linux)

```sh
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/download/v0.6.0/install.sh \
  | sh -s -- --version v0.6.0
```

### Windows PowerShell

```powershell
$Tag = "v0.6.0"
$Zip = "tlc-rs-$Tag-x86_64-pc-windows-msvc.zip"
$Base = "https://github.com/samuraisatoshi/tlc-rs/releases/download/$Tag"
curl.exe -fsSLO "$Base/$Zip"
curl.exe -fsSLO "$Base/SHA256SUMS.txt"
$Expected = (Select-String -Path .\SHA256SUMS.txt -Pattern ([regex]::Escape($Zip))).Line.Split()[0].ToLower()
$Actual = (Get-FileHash -Algorithm SHA256 .\$Zip).Hash.ToLower()
if ($Actual -ne $Expected) { throw "SHA-256 mismatch" }
Expand-Archive -Force .\$Zip -DestinationPath .
.\tlc-rs-v0.6.0-x86_64-pc-windows-msvc\tlc-rs.exe --version
```
