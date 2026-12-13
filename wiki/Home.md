# `tlc-rs` Official Wiki

> **LLM Edition**: Read [`Home-LLM`](./Home-LLM) for the token-dense machine routing index.

Welcome to the official **`tlc-rs`** documentation wiki.  
Every page in this wiki follows the **ASD-STE100** controlled technical writing standard.  
Every chapter provides a **Human Edition** and a deterministic **LLM Edition** (`*-LLM`).

---

## 1. Engineering Value and Delivery Workflow

`tlc-rs` verifies **TLA+** and **PlusCal** state machines in seconds as a single zero-JVM binary.  
Teams find race conditions, deadlocks, livelocks, and business-rule bugs before writing production code.

| Role | Problem Solved Before Code Merge | Primary `tlc-rs` Capability | Measured Team Benefit |
| :--- | :--- | :--- | :--- |
| **Systems Engineers** | Unit tests miss rare multi-step interleavings and retry cascades. | `--tlcrs-sany` (`< 5 ms`), `-workers auto -coverage 1`, `--tlcrs-trace-json`. | Finds concurrency and rounding bugs locally without OpenJDK or `-Xmx` tuning. |
| **Tech Leads** | Architecture docs drift and AI agents generate unsafe state transitions. | Mandatory `VALID_EXHAUSTIVE` + `dead_count=0` gate and `--tlcrs-mermaid` diagrams. | Reviews distributed designs backed by mathematical proof (`proof=yes`). |
| **Project Managers** | Late concurrency or tax defects cause incident war rooms and schedule slips. | Shift-left design verification at `2.2x–23.2x` higher speed and `4.4x–29x` less RAM. | Protects delivery milestones and downsizes CI/cloud runners by `4x–8x`. |

### Four-Stage Engineering Workflow

1. Model state transitions and invariants in TLA+ or PlusCal during design, and run `tlc-rs --tlcrs-sany`.
2. Prove exhaustive safety and action coverage (`-workers auto -coverage 1 --tlcrs-llm`) before writing application code.
3. Convert any counterexample (`--tlcrs-explain`, `--tlcrs-report-html`, `--tlcrs-trace-json`) directly into a deterministic regression test.
4. Attach native Mermaid diagrams (`--tlcrs-mermaid`) to Pull Requests and run `tlc-rs` in zero-JVM CI pipelines.

---

## 2. System Architecture Separation

`tlc-rs` separates the standalone verification engine from optional AI harness integrations:

| Layer | Package / Artifact | Scope | Interference with Classic CLI |
| :--- | :--- | :--- | :--- |
| **Core Engine** | `tlc-rs` | Standalone TLC model checker, SANY analyzer, and PlusCal translator (`0` external crates). | Baseline (`100%` `tla2tools.jar` parity). |
| **Add-ons & Plugins** | `tlc-rs-addons` | `tlc-rs-plugin` manager, `tlc-rs-mermaid` renderer, MCP Security Proxy templates, and host plugin bundles. | `0%` (completely optional). |

---

## 3. Wiki Chapters

| Chapter | Human Edition | LLM Edition | Topics Covered |
| :--- | :--- | :--- | :--- |
| **Home** | [`Home`](./Home) | [`Home-LLM`](./Home-LLM) | Engineering workflow, stakeholder value, architecture separation, and chapter navigation. |
| **Chapter 1** | [`01-Install-tlc-rs`](./01-Install-tlc-rs) | [`01-Install-tlc-rs-LLM`](./01-Install-tlc-rs-LLM) | Install only the standalone `tlc-rs` binary via Homebrew, remote script, release archive, or Cargo. |
| **Chapter 2** | [`02-Install-Addons-By-Harness`](./02-Install-Addons-By-Harness) | [`02-Install-Addons-By-Harness-LLM`](./02-Install-Addons-By-Harness-LLM) | Install add-ons and run workflows per harness (`claude`, `antigravity`, `opencode`, `hermes`, `cursor`, `codex`, `grok`, CI). |
| **Chapter 3** | [`03-Configuration-Global-And-Project`](./03-Configuration-Global-And-Project) | [`03-Configuration-Global-And-Project-LLM`](./03-Configuration-Global-And-Project-LLM) | Configure global user defaults, per-project workspaces, and `--tlcrs-mcp-root` security confinement. |
| **Chapter 4** | [`04-Quick-Guide`](./04-Quick-Guide) | [`04-Quick-Guide-LLM`](./04-Quick-Guide-LLM) | Run SANY, PlusCal, exhaustive TLC, `5W2H` telemetry, counterexample tests, and Mermaid statecharts. |
| **Chapter 5** | [`05-Release-Governance`](./05-Release-Governance) | [`05-Release-Governance-LLM`](./05-Release-Governance-LLM) | Follow the Linux-inspired `next` -> `rc/vX.Y.Z` -> `main` branch and release train. |
| **Chapter 6** | [`06-Java-TLC-Parity-And-Model-Checking-Benchmarks`](./06-Java-TLC-Parity-And-Model-Checking-Benchmarks) | [`06-Java-TLC-Parity-And-Model-Checking-Benchmarks-LLM`](./06-Java-TLC-Parity-And-Model-Checking-Benchmarks-LLM) | Inspect Java TLC 2.19 (`tla2tools.jar`) reference parity, `.cfg` directives, and TLA+ model-checking benchmarks (`tlc-rs` vs Java TLC). |
| **Chapter 7** | [`07-Guided-Samples-For-Developers`](./07-Guided-Samples-For-Developers) | [`07-Guided-Samples-For-Developers-LLM`](./07-Guided-Samples-For-Developers-LLM) | Learn TLA+ and PlusCal without math background across nine dedicated per-sample code decompositions (`Sample-01` to `Sample-09`). |
| **Chapter 8** | [`08-FuzzTLA-Differential-Parity-And-Benchmark-Strategy`](./08-FuzzTLA-Differential-Parity-And-Benchmark-Strategy) | [`08-FuzzTLA-Differential-Parity-And-Benchmark-Strategy-LLM`](./08-FuzzTLA-Differential-Parity-And-Benchmark-Strategy-LLM) | Differential FuzzTLA parity, generic checker integration, and fixed performance measurement contracts. |
| **Chapter 9** | [`09-Domain-Map-And-Blast-Radius`](./09-Domain-Map-And-Blast-Radius) | [`09-Domain-Map-And-Blast-Radius-LLM`](./09-Domain-Map-And-Blast-Radius-LLM) | Interactive `v0.2.1` component map, Cargo dependencies, and blast-radius analysis. |

---

## 4. Navigation Rules

1. Open [`01-Install-tlc-rs`](./01-Install-tlc-rs) if you need only the classic terminal verifier.
2. Open [`02-Install-Addons-By-Harness`](./02-Install-Addons-By-Harness) to see how Claude Code, Antigravity, OpenCode, and Hermes use `tlc-rs`.
3. Open [`03-Configuration-Global-And-Project`](./03-Configuration-Global-And-Project) to isolate project specifications with `--tlcrs-mcp-root`.
4. Open [`04-Quick-Guide`](./04-Quick-Guide) to verify your first TLA+ or PlusCal specification in five minutes.
5. Open [`05-Release-Governance`](./05-Release-Governance) before creating branches, Pull Requests, or release candidates.
6. Open [`06-Java-TLC-Parity-And-Model-Checking-Benchmarks`](./06-Java-TLC-Parity-And-Model-Checking-Benchmarks) to audit Java TLC 2.19 parity and TLA+ model-checking benchmarks.
7. Open [`07-Guided-Samples-For-Developers`](./07-Guided-Samples-For-Developers) if you are a developer learning TLA+ through step-by-step code samples.
8. Open [`08-FuzzTLA-Differential-Parity-And-Benchmark-Strategy`](./08-FuzzTLA-Differential-Parity-And-Benchmark-Strategy) to plan differential hardening and fixed performance measurements.
9. Open [`09-Domain-Map-And-Blast-Radius`](./09-Domain-Map-And-Blast-Radius) to inspect the `v0.2.1` component map and blast radius.
