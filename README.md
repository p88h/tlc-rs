# tlc-rs (`tla-rs`)

Languages: **EN-US** | [PT-BR](README.pt-BR.md) | [ES](README.es.md) | [FR](README.fr.md)

`tlc-rs` is a standalone, zero-JVM formal state-machine verifier for **TLA+** and **PlusCal** written in Rust (`0` external crates).
Engineering teams and AI coding agents use `tlc-rs` to find race conditions, deadlocks, livelocks, split-brain protocols, and combinatorial business-rule bugs **before writing or merging production code**.
`tlc-rs` maintains **byte-for-byte parity** with upstream [**Java TLC 2.19** (`tla2tools.jar v1.7.4`, commit `5a47802`)](https://github.com/tlaplus/tlaplus) while running **`2.2x` to `23.2x` faster** and using **`4.4x` to `29x` less RAM**.

---

## 1. Why Engineering Teams Use `tlc-rs`

Unit and integration tests execute one path at a time.
Distributed services, lock protocols, payment flows, and tax engines fail in rare multi-step interleavings that unit tests miss.
`tlc-rs` acts as a pre-code flight simulator that explores **millions of reachable states and edge cases in seconds** on a developer laptop, inside an AI coding harness, or in CI.

| Stakeholder | Daily Engineering Problem | How `tlc-rs` Solves It | Practical Benefit |
|---|---|---|---|
| **Systems & Backend Engineers** | Concurrency bugs, retry storms, out-of-order events, and subtle rounding cascades slip past code review and unit tests. | Exhaustively verifies every state transition, invariant, deadlock, and fairness rule from a concise `40–150` line `.tla` or PlusCal model. | Catches multi-step bugs in milliseconds to seconds locally with **zero Java/OpenJDK installation** and zero `-Xmx` heap tuning. |
| **Tech Leads & Architects** | Architecture diagrams drift from code, and AI coding agents generate plausible concurrent code with hidden race conditions or dead branches. | Gates implementation on a machine-checked proof (`VALID_EXHAUSTIVE`, `dead_count=0`) and exports visual Mermaid `stateDiagram-v2` charts (`--tlcrs-mermaid`). | Reviews and approves distributed protocols and complex state machines backed by deterministic mathematical proof (`proof=yes`). |
| **Project & Engineering Managers** | Late-stage concurrency or billing defects trigger multi-week incident war rooms, hotfix rollbacks, and oversized CI/cloud memory bills. | Shifts architectural defect discovery before implementation ("shift-left") using a single native binary that cuts RAM `4.4x–29x`. | Prevents Sev-1 production regressions, protects delivery schedules, and downsizes CI/cloud verification runners by **`4x` to `8x`**. |

---

## 2. How `tlc-rs` Fits into the Engineering Delivery Workflow

Insert `tlc-rs` as a fast verification loop between design and pull-request merge:

```mermaid
flowchart LR
    S1["1. Design & Pre-Code<br/>Model state transitions (.tla / PlusCal)<br/>tlc-rs --tlcrs-sany (< 5 ms)"] --> S2["2. Pre-Implementation Proof<br/>Exhaustive multi-core BFS + coverage<br/>tlc-rs -workers auto -coverage 1"]
    S2 -->|"exit=0, proof=yes, dead_count=0"| S4["4. Code, PR Review & CI Gate<br/>Export Mermaid statechart (--tlcrs-mermaid)<br/>Run zero-JVM binary in CI/CD"]
    S2 -->|"exit=11/12/13 (Bug Found)"| S3["3. Counterexample to Test<br/>Inspect STEP_DELTA / HTML / trace.json<br/>Fix design & add regression test"]
    S3 --> S2
```

1. **Stage 1 — Model Rules Before Writing Application Code (`Design`)**: Write state variables, allowed transitions, and business invariants in TLA+ or PlusCal, and validate syntax plus action read/write dependencies in `< 5 ms` with `tlc-rs --tlcrs-sany`.
2. **Stage 2 — Prove the State Machine Exhaustively (`Pre-Code Gate`)**: Run `tlc-rs -workers auto -coverage 1 --tlcrs-llm <Spec>.tla` to explore every interleaving and confirm `WHAT=VALID_EXHAUSTIVE`, `exit=0`, `proof=yes`, and `dead_count=0` (zero unreachable actions).
3. **Stage 3 — Turn Counterexamples Directly into Regression Tests (`Debug`)**: When `tlc-rs` finds a deadlock (`exit=11`), invariant bug (`exit=12`), or livelock (`exit=13`), inspect `--tlcrs-explain=human`, `--tlcrs-report-html`, or `--tlcrs-trace-json` (`tlcrs.trace.v1`) to fix the flaw and generate a deterministic regression test.
4. **Stage 4 — Attach Visual Statecharts to PRs and Gate CI/CD (`Delivery`)**: Render native Mermaid diagrams (`--tlcrs-mermaid` or `--tlcrs-dump-mermaid`) for design reviews and run the single `tlc-rs` binary in GitHub Actions or GitLab CI without installing OpenJDK (`150+ MiB`).

---

## 3. How Each AI Coding Harness Uses `tlc-rs` (Workflow & Benefits)

`tlc-rs` embeds a native STDIO MCP server (`--tlcrs-mcp`), token-compact `ASD-STE100 5W2H` telemetry (`--tlcrs-llm`), and a 3-tier progressive-disclosure skill (`SKILL.md <= 45` lines).
Agents validate concurrency and business state machines **before** generating or refactoring production code:

| AI Harness | One-Command Setup | How the Harness Uses `tlc-rs` in Practice | Concrete Benefit for the Team |
|---|---|---|---|
| **Claude Code** | `/plugin marketplace add samuraisatoshi/tlc-rs` then `/plugin install tlc-rs` *(or `tlc-rs-plugin install claude`)* | Loads the lazy `SKILL.md` router and invokes MCP tools (`tlcrs_sany_check` after each edit, `tlcrs_pcal_translate`, and `tlcrs_check_run`) receiving `5W2H` `STEP_DELTA` diffs and Mermaid traces. | Stops hallucinated race conditions and invalid transitions before Claude edits application files while cutting verification context tokens by **`~90%`**. |
| **Google Antigravity** | `tlc-rs-plugin install antigravity` *(or `install.sh --host antigravity`)* | Installs `~/.gemini/config/plugins/tlc-rs/` rules, progressive `SKILL.md`, and native MCP tools, enforcing pre-code model checking before spawning parallel coding subagents. | Proves shared state machines, lock protocols, and invariants (`VALID_EXHAUSTIVE`, `dead_count=0`) before multi-agent parallel implementation starts. |
| **OpenCode** | `tlc-rs-plugin install opencode` + `tlc-rs --tlcrs-mcp-config opencode` | Runs `~/.config/opencode/skills/tlc-rs/` and STDIO MCP tools inside terminal sessions for `< 5 ms` SANY preflight, multi-core BFS checks, and `tlcrs.trace.v1` JSON counterexamples. | Delivers sub-`10 ms` terminal edit-verify cycles and turns counterexample JSON traces directly into unit tests without leaving the terminal. |
| **Hermes** | `tlc-rs-plugin install hermes` | Installs `~/.hermes/plugins/tlc-rs/plugin.yaml` with workspace-confined MCP (`--tlcrs-mcp-root`), launching async runs (`async_run: true`) and polling `250 ms` live telemetry via `tlcrs_runs_query` (`KEEP\|PAUSE\|STOP`) and `tlcrs_runs_control`. | Enables safe autonomous background verification of multi-million-state specs with hard time/RAM ceilings (`--tlcrs-max-*`) and lossless checkpoint pause/resume. |
| **Cursor** | `tlc-rs-plugin install cursor` *(or import `.cursor-plugin/plugin.json`)* | Wires `~/.cursor/mcp.json` and `.cursor/skills/tlc-rs/` into IDE chat and renders native `stateDiagram-v2` statecharts (`--tlcrs-mermaid`) alongside code diffs. | Gives engineers and Tech Leads visual state-transition diagrams and shortest-path bug traces directly inside IDE code reviews. |
| **OpenAI Codex & Grok** | `tlc-rs-plugin install codex` / `tlc-rs-plugin install grok` | Attaches portable skill bundles (`~/.codex/plugins/tlc-rs/`, `~/.grok/plugins/tlc-rs/`) and confined STDIO MCP definitions (`readonly` or `full`). | Enforces deterministic `exit=0` + `proof=yes` verification gates inside sandboxed CLI and autonomous agent workflows. |
| **CI/CD & Custom Bots** | `curl -fsSL .../install.sh \| sh` *(single binary, `0` plugins needed)* | Runs `tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-trace-json=trace.json <Spec>.tla` or `--tlcrs-mcp-mode readonly`. | Blocks protocol and business-rule regressions on every pull request in seconds with zero JVM container bloat. |

### Typical Agentic Verification Loop (`Claude Code` / `Antigravity` / `OpenCode` / `Hermes`)

1. **Author or Update Spec**: The agent translates requirements (for example, an order-settlement workflow, distributed lease, or tax state machine) into `<Spec>.tla` and `<Spec>.cfg`.
2. **Sub-`5 ms` Static Preflight (`tlcrs_sany_check`)**: The agent validates syntax, types/levels, `.cfg` bindings, and `ACTION_READS` / `ACTION_WRITES` / `INDEPENDENT_PAIRS` before spending CPU on state search.
3. **Multi-Core Exhaustive Check (`tlcrs_check_run`)**: The agent runs multi-core BFS (`workers: "auto"`, `coverage: true`, `max_time: "60s"`). For long runs, **Hermes** or **Antigravity** runs `async_run: true` and monitors live progress via `tlcrs_runs_query`.
4. **Proof Gate or Automated Repair**: If `exit=12`, the agent reads the minimal `STEP_DELTA` trace (`~15` lines instead of megabytes of raw TLC output), fixes the transition guard, re-verifies until `WHAT=VALID_EXHAUSTIVE` and `dead_count=0`, and only then writes production code.

---

## 4. Quick Install (`Standalone CLI` + `Optional Harness Plugins`)

```sh
# 1. Homebrew Tap (macOS and Linux — standalone CLI and optional AI harness add-ons)
brew tap samuraisatoshi/tap
brew install tlc-rs                                                            # standalone classic CLI only
brew install tlc-rs-addons && tlc-rs-plugin install claude antigravity hermes  # or: opencode, codex, grok, cursor, all

# 2. One-line SHA-256 verified remote installer (Linux / macOS)
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh -s -- --host claude,antigravity,opencode,hermes

# 3. Native Claude Code Marketplace (inside Claude Code, 0 shell scripts)
#    /plugin marketplace add samuraisatoshi/tlc-rs
#    /plugin install tlc-rs
```

Or download a release archive and verify `SHA256SUMS.txt` manually from [**GitHub Releases**](https://github.com/samuraisatoshi/tlc-rs/releases/latest) (see [`wiki/01-Install-tlc-rs.md`](wiki/01-Install-tlc-rs.md)):

```sh
TAG="v0.6.0"
TARGET="x86_64-unknown-linux-gnu"   # or aarch64-apple-darwin, x86_64-apple-darwin, aarch64-unknown-linux-gnu
curl -fsSLO "https://github.com/samuraisatoshi/tlc-rs/releases/download/${TAG}/tlc-rs-${TAG}-${TARGET}.tar.gz"
curl -fsSLO "https://github.com/samuraisatoshi/tlc-rs/releases/download/${TAG}/SHA256SUMS.txt"
grep "tlc-rs-${TAG}-${TARGET}.tar.gz" SHA256SUMS.txt | shasum -a 256 -c -
tar -xzf "tlc-rs-${TAG}-${TARGET}.tar.gz"
install -m 0755 "tlc-rs-${TAG}-${TARGET}/tlc-rs" ~/.local/bin/tlc-rs
```

---

## 5. Production Benchmarks & Infrastructure Impact (`tlc-rs` vs Java `TLC 2.19`)

All benchmarks compare `tlc-rs` directly against the pinned upstream Java TLC 2.19 reference (`tla2tools.jar v1.7.4`, commit `5a47802`) on identical `.tla` and `.cfg` inputs with `100%` `BYTE-EXACT` state and verdict parity:

| Workload & Engineering Domain | Reachable States (`gen` / `dist`) | `tlc-rs` (Rust) | Java `tla2tools.jar` (`TLC 2.19`) | Measured Engineering Gain |
|---|---:|---:|---:|---|
| **`DieHard`** (Interactive developer edit-verify loop) | `613 / 252` | **`0.065 s`** | `0.702 s` | **`10.8x` faster** (`0` JVM cold start; `< 5 ms` `--tlcrs-sany`) |
| **`SapPricingBr2027_Liveness`** (`5` `WF_vars` temporal settlement proof) | `15,840 / 10,800` | **`0.385 s`** | `8.936 s` | **`23.20x` faster** temporal tableau + Tarjan SCC search |
| **`MCFlashWithMutexLive`** (Cache-coherence protocol, `12` temporal branches) | `30,196 / 8,096` | **`0.470 s`** (`228 MiB`) | `6.020 s` (`2,221 MiB`) | **`12.81x` faster** · **`9.76x` less RAM** |
| **`MCLamportMutex`** (`8`-worker distributed mutual exclusion BFS) | `2,729,079 / 724,274` | **`2.05 s`** (`129 MiB`) | `3.84 s` (`167 MiB`) | **`1.87x` faster** (`98.8%` `8`-core cycle efficiency) |
| **`K2_MultiQuant3Vars_7`** (`3`-var `\A` + `2`-level `EXCEPT`, `4`W) | `4,751,276 / 726,206` | **`3.94 s`** (`264 MiB`) | `14.36 s` (`2,949 MiB`) | **`3.64x` faster** · **`11.17x` less RAM** |
| **`K4_LetAndParamOps`** (`LET` DAG + `3`-param operators + action prop, `4`W) | `14,799,937 / 1,946,784` | **`4.22 s`** (`273 MiB`) | `11.87 s` (`3,095 MiB`) | **`2.81x` faster** · **`11.34x` less RAM** |
| **`SapPricingBr27UfStCnae`** (`27x27` Brazilian states, `3` CNAEs, `ICMS-ST`, `14` inv, `4`W) | `8,964,432 / 6,186,240` | **`22.00 s`** (`848 MiB`) | `48.79 s` (`3,721 MiB`) | **`2.22x` faster** · **`4.39x` less RAM** |
| **`WideFrontierProf`** (`10` invariants + `2` action props + `SYMMETRY`, `4`W) | `62,180,033 / 8,476,800` | **`30.22 s`** (`503 MiB`) | `90.97 s` (`3,234 MiB`) | **`3.01x` faster** · **`6.43x` less RAM** |

### Slow-17 Decisive Models (`v0.3.0`, Apple M5, `4` workers, one run per model)

All `17` Slow-17 models from `tlaplus/Examples` match `jar v1.7.4` on `gen`, `dist`, and exit code. The table lists the three decisive models.

| Model | States (`gen` / `dist`) | `tlc-rs v0.3.0` | `jar v1.7.4` | `jar v1.8.0` | Peak RSS (`tlc-rs` / `jar v1.7.4`) |
|---|---:|---:|---:|---:|---:|
| `ElevatorSafetyMedium` | `120,792,180 / 17,997,111` | **`98.64 s`** | `105.00 s` | `104.19 s` | `998 / 4,239 MiB` |
| `MCKVSSafetyMedium` | `365,609,473 / 17,220,672` | **`99.05 s`** | `141.12 s` | `156.63 s` | `1,045 / 4,028 MiB` |
| `ElevatorSafetyLarge` | `545,537,067 / 59,007,145` | **`298.00 s`** | `332.24 s` | `332.84 s` | `3,894 / 5,682 MiB` |

### Cloud & CI Infrastructure Impact (`2`-vCPU `x86_64` Xeon Audit)

| Infrastructure Metric | `tlc-rs` vs `tla2tools.jar` (`v1.7.4`) | Operational & Cost Impact |
|---|---|---|
| **Peak RSS Density** | **`134.8 – 168.1 B / state`** vs `622.3 – 1,408.4 B / state` | Cuts container and VM memory footprint by **`4.61x` to `28.96x`** |
| **Bounded Frontier Memory (`SlabQueue`)** | **`256 MiB` RAM cap** with recycled binary disk spill + `14 B` `PagedTraceLog` | Checks `10M–60M+` state spaces in **`< 1 GiB` RAM** without `OutOfMemoryError` |
| **Memory-Time Billing (`GiB·s`)** | **`1.08 GiB·s`** vs `12.57 GiB·s` (`UploadPipeline`, `3.01M` transitions) | Cuts RAM-billed CI/container cost (`Fargate` / `K8s`) by **`4.66x` to `75.80x`** |
| **Cloud Instance Sizing (`10M–50M` states)** | **`2 – 16 GiB`** compute VMs (`c7i`) vs **`16 – 128 GiB`** memory VMs (`r7i`) | Downsizes cloud infrastructure tiers by **`4x` to `8x`** with `100%` `TLC 2.19` precision |

---

## 6. Drop-In `TLC 2.19` Compatibility & Architecture Highlights

`tlc-rs` accepts standard `tlc2.TLC` flags (`-config`, `-workers`, `-dfid`, `-simulate`, `-deadlock`, `-continue`, `-coverage`, `-checkpoint`, `-recover`, `-dump`, `-fp`, `-seed`) and full `.cfg` directives (`INIT`/`NEXT`, `SPECIFICATION`, `CONSTANT =`, `CONSTANT <-`, Model Values, `SYMMETRY`, `VIEW`, `CONSTRAINT`, `ACTION_CONSTRAINT`, `INVARIANT`, `PROPERTY`, `CHECK_DEADLOCK`, `ASSUME`).

| Subsystem | Java `tla2tools.jar` (`v1.7.4`) | `tlc-rs` Native Architecture | Reference |
|---|---|---|---|
| **Runtime & Supply Chain** | Requires OpenJDK (`150+ MiB` JRE) | Single native AOT binary (`0` third-party Rust crates, `0` JVM) | [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md) |
| **Value Representation** | Heap-allocated polymorphic Java `Value` objects | **`16 B` `enum Value`** (`16 B` `Option<Value>` niche); `Bool`, `Int`, `Str(Tok)`, `Interval`, `ModelValue` (`8 B`) use `0 B` heap | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **Hot-Path Evaluator & IR** | Heap `ActionItemList`, `ContextEnumerator`, and `ValueExcept` nodes | Positional `u64` `assigned_mask`, `u64` two-mask `LET` DAG cache, `BitSet64`, `StateIr` & `compiled::Ir` operator inlining, stack `NextActs<'a>` (`40 B`), 1/2-level `EXCEPT` | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **Multi-Core BFS & Storage** | Shared `FPSet` and queues under JVM locks and GC | **`1,024` lock-free `AtomicFpShard` shards** (`fp >> 54`), `256 MiB` binary `SlabQueue` with disk spill, `PagedTraceLog` (`14 B`/record), per-worker `Tool`/`Action` unsharing | [`CPU-SCALING-CAMPAIGN.md`](obsidian-vault/03-Performance/CPU-SCALING-CAMPAIGN.md) |
| **Agentic & Developer UX** | Unstructured console text logs | Opt-in `--tlcrs-llm` (`5W2H` + `STEP_DELTA`), `--tlcrs-trace-json` (`tlcrs.trace.v1`), `--tlcrs-mermaid`, `--tlcrs-action-params`, `--tlcrs-explain`, `--tlcrs-report-html`, `--tlcrs-runs`, and `--tlcrs-mcp` | [`04-Quick-Guide.md`](wiki/04-Quick-Guide.md) |

### Differential Parity Against Java TLC 2.19 (`12 / 12` Rulers + `22 / 22` Showcase Profiles Green)

| Ruler / Suite | Measured Result | Verification Scope |
|---|---|---|
| `check-check` | **`267 / 267`** | Safety BFS state totals, depths, and counterexamples |
| `eval-check` | **`297 / 297`** (`1` excluded) | Bounded BFS (`1,000` states) evaluator and successor order |
| `cli-check` | **`295 / 295`**, decisions **`294 / 294`**, directed **`98 / 0`** | Process CLI flags, stdout/stderr, and exit codes |
| `liveness-check` | **`108 / 108`** runs at `-fp 0,3,12,46` (`1` spec excluded) | Temporal properties, `WF`/`SF` fairness, and lasso traces |
| `pcal-*` (`5` rulers) | **`89/89`**, **`93/93`**, **`89/89`**, **`88/88`**, **`10/10`** | PlusCal parser AST, `-reportLabels`, generated TLA+, and SANY CRC-32 |
| `help-check` / `limits-check` | **`285 / 285`** · **`18 / 18`** (`0` diffs) | SHA-256 sealed `--help-llm` topics and memory/time/output/disk/signal limits |
| `robust-check` | **`699`** cases (**`671`** equal, **`0`** diffs, `0` panics) | `29` malformed-input recipes plus `18` concurrent runs |
| `bench-check` & `examples/verify-oracle.sh` | **`139 / 139`** `Examples` · **`22 / 22`** `BYTE-EXACT` | Community `tlaplus/Examples` (`Paxos`, `Raft`, `EWD998`) and `9` developer showcase stories |

See [`DECLARED-LIMITS.md`](obsidian-vault/02-Verification/DECLARED-LIMITS.md) for all declared exclusions and exit-`2` option refusals.

---

## 7. Documentation Map (`wiki/`, `examples/`, and `obsidian-vault/`)

All technical documentation follows the **ASD-STE100** standard:

- **Official Wiki (Human + LLM Editions per chapter)**: [`wiki/Home.md`](wiki/Home.md) · [`wiki/Home-LLM.md`](wiki/Home-LLM.md)
- **Install Add-ons & Plugins by AI Harness (`Claude`, `Antigravity`, `OpenCode`, `Hermes`, `Cursor`, `Codex`, `Grok`)**: [`wiki/02-Install-Addons-By-Harness.md`](wiki/02-Install-Addons-By-Harness.md)
- **Quick Guide, `5W2H` Telemetry, Native Mermaid, and MCP Tools**: [`wiki/04-Quick-Guide.md`](wiki/04-Quick-Guide.md)
- **Java TLC 2.19 Parity & TLA+ Model-Checking Benchmarks**: [`wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md`](wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md)
- **Guided Developer Samples (`9` real-world stories, zero formal-methods PhD required)**: [`wiki/07-Guided-Samples-For-Developers.md`](wiki/07-Guided-Samples-For-Developers.md) · [`examples/README.md`](examples/README.md) ([PT-BR](examples/README.pt-BR.md) · [ES](examples/README.es.md) · [FR](examples/README.fr.md))
- **Deep Architecture, CLI Reference, Security Posture, and Scaling Ledgers**: [`obsidian-vault/README.md`](obsidian-vault/README.md) · [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) · [`CLI-REFERENCE.md`](obsidian-vault/01-Architecture/CLI-REFERENCE.md) · [`INFRASTRUCTURE-IMPACT.md`](obsidian-vault/03-Performance/INFRASTRUCTURE-IMPACT.md) · [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md)
- **Hardened Auto-Triage, Bella Webhook, and Local Antigravity Bridge**: [`.github/AUTO_TRIAGE.md`](.github/AUTO_TRIAGE.md)

---

## 8. Build, Test, and Verify from Source

Run these `4` commands before any push:

```sh
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Run `tlc-rs` from `target/release/tlc-rs`:

```sh
target/release/tlc-rs -config MySpec.cfg MySpec.tla
target/release/tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-mermaid=statechart.mmd -config MySpec.cfg MySpec.tla
```

Run Tier 1 CI rulers without Java or `.refs/` (uses versioned `corpus/` and `golden/`):

```sh
cargo run --release -q -p xtask -- pcal-port --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-labels --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-ast-raw --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-gen --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-crc --corpus corpus/pcal-examples
cargo run --release -q -p xtask -- help-check --binary target/release/tlc-rs --work /tmp/tlcrs-help
```

Fetch `.refs/` and run full corpus and live Java TLC reference rulers:

```sh
cargo xtask fetch-oracle
cargo xtask doctor
./examples/verify-oracle.sh
cargo run --release -q -p xtask -- check-check
cargo run --release -q -p xtask -- eval-check
cargo run --release -q -p xtask -- cli-check --binary target/release/tlc-rs --work /tmp/tlcrs-cli
cargo run --release -q -p xtask -- liveness-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --work /tmp/tlcrs-live
cargo run --release -q -p xtask -- limits-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs
cargo run --release -q -p xtask -- robust-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --specs 27 --concurrent-specs 18 --work /tmp/tlcrs-robust
```

Fetch the pinned TLC `v1.8.0` jar beside the `v1.7.4` jar (opt-in):

```sh
cargo xtask fetch-oracle --with-tlc18
cargo xtask doctor
```

| Jar | File in `.refs/` | SHA-256 | Size | Fetch command |
|---|---|---|---|---|
| TLC `v1.7.4` (rev `5a47802`) | `tla2tools.jar` | `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88` | `2,274,532 B` | `cargo xtask fetch-oracle` |
| TLC `v1.8.0` (rev `7c00e6c`) | `tla2tools-1.8.0.jar` | `b6cd3c359d6b9f5ee8af6699fb8e0e87606cbbff644954fbe79fd8f4b68da6f7` | `4,515,105 B` | `cargo xtask fetch-oracle --with-tlc18` |

1. The `v1.7.4` rulers use only the `v1.7.4` jar. Do not pass `tla2tools-1.8.0.jar` to them. Only `tlc18-oracle` takes the `v1.8.0` jar.
2. `fetch-oracle --with-tlc18` checks the SHA-256 before the rename. A wrong download is deleted.
3. `doctor` shows the `v1.8.0` jar as the last item (`jar 1.8`). This item does not change the exit status.
4. `doctor` always checks `.refs/tla2tools-1.8.0.jar`. `--jar` does not change this path. Do not use `--into` for the `v1.8.0` jar if you want `doctor` to find it.

#### TLC `v1.8.0` Fixture Ruler (`tlc18-check`, Additive)

The `tlc18-check` ruler compares `tlc-rs` with TLC `v1.8.0` on the small cases in `xtask/tlc18-fixtures/`. It does not change any `v1.7.4` ruler or golden file.

| File | Content |
|---|---|
| `cases.tsv` | One case per row: `id`, `spec`, `cfg`, `args`. Each case uses `-workers 1 -fp 0 -seed 1 -noTE`, unless it tests these options. |
| `expected/<id>.out` | The normalized TLC `v1.8.0` stdout, stderr, and `status exit:N` line. |
| `known.tsv` | The known-differences ledger: `id`, a short reason, and the SHA-256 of the masked `tlc-rs` text. |

```sh
cargo run --release -q -p xtask -- tlc18-check --binary target/release/tlc-rs --work /tmp/tlcrs-tlc18-check
```

1. `tlc18-check` needs no jar. It runs `tlc-rs` on each case and compares the text with `expected/<id>.out`.
2. Each case gets one status. The table gives the statuses.
3. When a TLC `1.8` feature lands, remove its rows from `known.tsv` in the same pull request.
4. A signal or a timeout of `tlc-rs` fails the check, also for a case in `known.tsv`.

| Status | Condition | Result |
|---|---|---|
| `equal` | Same text, not in `known.tsv` | Pass |
| `known` | Different text, in `known.tsv`, same SHA-256 | Pass |
| `changed` | Different text, in `known.tsv`, other SHA-256 | Fail. Read the text with `--outputs`, then update the row. |
| `new` | Different text, not in `known.tsv` | Fail |
| `stale` | Same text, in `known.tsv` | Fail. Remove the row. |

`tlc-rs` accepts `-noTE`, `-noGenerateSpecTEBin`, and `-noTEBin` as TLC `1.8` reads them. No case stops at a refused `-noTE` now. 18 cases measure startup or model checking. The `unknown-option` and `workers-zero` cases measure the usage error on purpose. No case is `equal` yet. Each `known.tsv` row names the remaining differences of its case.

The `1.8` masks apply only on this path. The `v1.7.4` normalizer does not change.

| `1.8` mask | Result |
|---|---|
| Version banner | `TLC2 Version <VERSION>` |
| Temporary folder and jar path of standard-module lines | `<STDLIB>` and `<JAR>` |
| Program name of the usage line | `<TLC>` |
| Epoch of the trace-exploration spec path | `<EPOCH>` |

After a fixture change, regenerate `expected/` by hand. `tlc18-oracle` runs each case two times and refuses an unstable case:

```sh
cargo xtask fetch-oracle --with-tlc18
cargo run --release -q -p xtask -- tlc18-oracle --jar .refs/tla2tools-1.8.0.jar [--java <java>] --work /tmp/tlcrs-tlc18-oracle
```

### Workspace Crates (`11` Crates, `0` External Dependencies)

| Crate | Role |
|---|---|
| `tla-intern` | Assigns process-wide sequential `Tok` intern IDs |
| `tla-msg` | Stores `EC` codes, `MP` message templates, and limit settings |
| `tla-syntax` | Tokenizes and parses TLA+ modules and `.cfg` files |
| `tla-pcal` | Parses, validates, renames, translates, and checksums PlusCal |
| `tla-sema` | Builds semantic graphs, resolves `INSTANCE`, and checks levels |
| `tla-value` | Implements `16 B` `Value`, `SharedList<T>`, `Fp64`, and pretty-printing |
| `tla-eval` | Compiles `StateIr` / `compiled::Ir` with `u64` bitmasks and evaluates states, actions, and `ENABLED` |
| `tla-check` | Runs sequential BFS, multi-worker `SlabQueue` / `1,024`-shard `FpSet` BFS, DFID, and temporal liveness |
| `tla-seal` | Verifies SHA-256 integrity seals on embedded LLM help text |
| `tla-cli` | Exposes the `tlc-rs` CLI, `--tlcrs-*` preflight/Mermaid/telemetry, and STDIO MCP server |
| `xtask` | Runs Java TLC reference dumps, corpus checks, and `12` parity rulers |

---

## 9. Repository Governance, License, and Attribution

**Júlio Fábio Chagas (`samuraisatoshi`)** governs `tlc-rs` under open-source branch governance ([`wiki/05-Release-Governance.md`](wiki/05-Release-Governance.md) · [`CONTRIBUTING.md`](CONTRIBUTING.md)):

- **Protected `main` & `next` Train**: Routine feature and defect Pull Requests target `next` (or `rc/vX.Y.Z` during stabilization), require [`CODEOWNERS`](.github/CODEOWNERS) approval (`@samuraisatoshi`), pass all CI and Java TLC parity gates, and promote to protected `main` without force-pushes.
- **Responsible Security Disclosure**: Report memory-safety or verification-soundness defects privately per [`SECURITY.md`](SECURITY.md).
- **Hardened Auto-Triage**: The workflow labels new issues and pull requests without checkout or untrusted code execution. See [`.github/AUTO_TRIAGE.md`](.github/AUTO_TRIAGE.md).
- **Contributors**: See [`CONTRIBUTORS.md`](CONTRIBUTORS.md) for the maintainer and community contributors. Thank you to **Staszek Paśko ([`@p88h`](https://github.com/p88h))** and **`@BeLazy167`** for their `v0.6.0` contributions and reports.
- **Release Notes & Benchmarks (`v0.6.0`)**: See [`obsidian-vault/04-Operations/RELEASE-NOTES-v0.6.0.md`](obsidian-vault/04-Operations/RELEASE-NOTES-v0.6.0.md) and [`obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md`](obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md). Releases ship both `tlc-rs` (zero external crates) and `tlc-rs-jit` (Cranelift `flat-jit`).

`tlc-rs` uses the **MIT License** — see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE):

- **Rust Implementation & Redesign (`tlc-rs`)**: Copyright (c) 2026 **Júlio Fábio Chagas ([`samuraisatoshi`](https://github.com/samuraisatoshi))**.
- **Upstream TLA+ Tools (`v1.7.4`, `5a47802`)**: Copyright (c) 2003 **Compaq**; 2003, 2017 **Microsoft**; 2019 **Microsoft Research** (**Leslie Lamport**, **Yuan Yu**, **Markus Alexander Kuppe**, and the [**TLA+ Tools**](https://github.com/tlaplus/tlaplus) contributors).

Derivative works must retain copyright and attribution notices for both **Júlio Fábio Chagas (`samuraisatoshi`)** and **TLA+ Tools**.
`xtask fetch-oracle` downloads `tla2tools.jar` (and, with `--with-tlc18`, `tla2tools-1.8.0.jar`) only as an external Java TLC reference binary; this repository does not redistribute it.

---

## 10. Built With

`tlc-rs` is also a testbed for the tools that build it.

| Tool | Role | Application in this repository |
| :--- | :--- | :--- |
| **AGENT-C** | Private harness by `samuraisatoshi` | `tlc-rs` evaluates AGENT-C as a replacement for a traditional software factory. |
| [**ACVC**](https://github.com/samuraisatoshi/acvc) | Agent Code Variant Control | Candidate trees and measurements stay outside Git. Only an approved tree enters the repository. |
| [**TLA+ / TLC**](https://lamport.azurewebsites.net/tla/tla.html) | Official specification language and model checker | Official Java TLC supplies the behavioral reference for differential parity. |
| **`tlc-rs`** | This model checker | The project verifies its own models and counterexample workflows. |
| **Models** | AWS ERGO via Amazon Bedrock; Google Hydrogen | Agent-assisted design, implementation, and documentation. |

### AGENT-C

AGENT-C is a private harness authored by `samuraisatoshi`. No public link is available. The `tlc-rs` project was selected to test it as a replacement for a traditional software factory.

### ACVC

ACVC records candidate implementations and their measurements outside Git. We used ACVC to compare candidate implementations before promotion. `promote --git` materializes the approved tree in a worktree. The other attempts stay in `.acvc`.

### TLA+ and `tlc-rs`

Official TLA+ tools define the behavioral oracle used by the parity rulers. `tlc-rs` also checks its own specifications. See [`examples/08-tlcrs-self-verification/`](examples/08-tlcrs-self-verification/README.md). This is our dogfooding loop.

### Models

The project uses AWS ERGO through Amazon Bedrock and Google Hydrogen.
