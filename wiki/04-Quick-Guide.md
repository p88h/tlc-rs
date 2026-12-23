# Chapter 4 — Quick Guide & Complete Parameter Reference

> **LLM Edition**: Read [`04-Quick-Guide-LLM`](./04-Quick-Guide-LLM) for token-dense output schemas, parameter tables, and exact `WHAT` verdict codes.

Verify TLA+ and PlusCal specifications end-to-end and inspect every `tlc-rs` output format, CLI flag, environment variable, and MCP parameter.

---

## 1. Minimal Specification (`Counter.tla` and `Counter.cfg`)

1. Save `Counter.tla` in an empty working directory:
   ```tla
   ---- MODULE Counter ----
   EXTENDS Naturals
   VARIABLE x
   Init == x = 0
   Next == x < 3 /\ x' = x + 1
   Inv  == x <= 3
   ====
   ```
2. Save `Counter.cfg` next to `Counter.tla`:
   ```cfg
   INIT Init
   NEXT Next
   INVARIANT Inv
   ```

---

## 2. Six-Step Verification Workflow

1. Run SANY static analysis to validate syntax, imports, levels, and `.cfg` bindings in milliseconds:
   ```sh
   tlc-rs --tlcrs-sany Counter.tla
   ```
2. Translate PlusCal algorithms in-place (or pass `--check` to verify CRC-32 synchronization without writing):
   ```sh
   tlc-rs --tlcrs-pcal SpecWithPlusCal.tla
   tlc-rs --tlcrs-pcal --check SpecWithPlusCal.tla
   ```
3. Run classic exhaustive model checking with `100%` `tlc2.TLC` output parity:
   ```sh
   tlc-rs -deadlock -coverage 1 -workers auto Counter.tla
   ```
4. Emit deterministic `ASD-STE100 5W2H` telemetry, `tlcrs.trace.v1` JSON, and a native Mermaid statechart:
   ```sh
   tlc-rs --tlcrs-llm=stdout --tlcrs-trace-json=trace.json --tlcrs-mermaid=trace.mmd Counter.tla
   ```
5. Generate a human Developer Coach diagnosis or a standalone HTML delta-timeline report:
   ```sh
   tlc-rs --tlcrs-explain=human --tlcrs-report-html=report.html Counter.tla
   ```
6. Query sealed built-in documentation for any option, topic, or exit code:
   ```sh
   tlc-rs --help-llm general
   tlc-rs --help-llm exit-codes
   tlc-rs --help-llm --tlcrs-runs
   ```

---

## 3. Output Types, Destinations, and Schemas

Every structured output flag accepts `on`, `off`, `stdout`, or `<file>` (except `--tlcrs-report-html`, which takes `<file>`).

| Output Type | CLI Flag | Env Variable | Accepted Values | Format & Primary Use |
| :--- | :--- | :--- | :--- | :--- |
| **1. Classic TLC** | *(default)* | — | Standard `stdout` / `stderr` | Byte-for-byte `TLC 2.19` banner, progress, states, and totals. |
| **2. `5W2H` Machine TSV** | `--tlcrs-llm` | `TLCRS_LLM` | `on`, `off`, `stdout`, `<file>` | Tab-separated `WHAT`, `WHY`, `WHERE`, `WHEN`, `WHO`, `HOW_MUCH`, `HOW`, `STEP_DELTA`, `SPEC_DATA`. |
| **3. Trace JSON (`v1`)** | `--tlcrs-trace-json` | `TLCRS_TRACE_JSON` | `on`, `off`, `stdout`, `<file>` | RFC 8259 `tlcrs.trace.v1` object for test scaffolding and programmatic parsing. |
| **4. Native Mermaid** | `--tlcrs-mermaid` | `TLCRS_MERMAID` | `on`, `off`, `stdout`, `<file>` | Sanitized `stateDiagram-v2` counterexample or exhaustive summary (`0` Python). |
| **5. Full Graph Mermaid** | `--tlcrs-dump-mermaid` | `TLCRS_DUMP_MERMAID` | `on`, `off`, `stdout`, `<file>` | Full reachable BFS `stateDiagram-v2` graph capped by `--tlcrs-dump-mermaid-max` (`200` default). |
| **6. Developer Coach** | `--tlcrs-explain` | `TLCRS_EXPLAIN` | `human`, `llm`, `auto`, `off`, `<file>` | Actionable root-cause diagnosis with source-line excerpt and next command. |
| **7. HTML Report** | `--tlcrs-report-html` | `TLCRS_REPORT_HTML` | `<file>` | Self-contained visual HTML timeline with variable deltas and source spotlight. |

### 3.1 `5W2H` TSV Row Structure (`--tlcrs-llm`)

```text
WHAT	INVARIANT_VIOLATED	exit=12	proof=no	Model checking found a safety violation.
WHY	Invariant Inv is violated.
WHERE	spec=Counter.tla:5:9	cfg=Counter.cfg	stage=bfs
WHEN	run=-	elapsed_ms=2	depth=4
WHO	action=Next	changed_vars=x	dead_actions=-	workers=1
HOW_MUCH	gen=4	dist=4	queue=0	ram_mib=1	dead_count=0	fp_coll=-	trace_steps=4
HOW	Replay deterministically: tlc-rs -workers 1 -fp 0 -seed 1 -config Counter.cfg Counter.
# STEP_DELTA	step	action	span	changes
STEP_DELTA	1	<Initial predicate>	-	x=0
STEP_DELTA	2	Next	Counter.tla:5:9	x=1
SPEC_DATA	<any untrusted Print/PrintT/Assert text emitted by the specification>
```

### 3.2 `tlcrs.trace.v1` JSON Schema (`--tlcrs-trace-json`)

```json
{
  "schema": "tlcrs.trace.v1",
  "verdict": "INVARIANT_VIOLATED",
  "exit": 12,
  "proof": false,
  "summary": "Model checking found a safety violation.",
  "why": "Invariant Inv is violated.",
  "spec": "Counter.tla",
  "span": "Counter.tla:5:9",
  "cfg": "Counter.cfg",
  "stage": "bfs",
  "run_id": null,
  "violated_property": "Inv",
  "lasso_start_step": null,
  "changed_vars": ["x"],
  "dead_actions": [],
  "metrics": {
    "generated": 4, "distinct": 4, "queue": 0, "depth": 4,
    "elapsed_ms": 2, "ram_mib": 1, "workers": 1, "fp_collision": "-"
  },
  "how": "Replay deterministically: ...",
  "replay_command": "tlc-rs -workers 1 -fp 0 -seed 1 -config Counter.cfg Counter",
  "total_steps": 2,
  "steps": [
    {"step": 1, "action": "<Initial predicate>", "span": "-", "before": {}, "changes": {"x": "0"}},
    {"step": 2, "action": "Next", "span": "Counter.tla:5:9", "before": {"x": "0"}, "changes": {"x": "1"}}
  ],
  "spec_data": []
}
```

---

## 4. Complete CLI Parameter Reference

### 4.1 Static Preflight, PlusCal, Resource Limits, and Run Control

| Parameter | Env Variable | Arguments / Syntax | Behavior |
| :--- | :--- | :--- | :--- |
| `--tlcrs-sany` | — | `[-config <Cfg>] [-nowarning] <Spec>` | Validate TLA+ syntax, `.cfg`, and `ACTION_READS` / `ACTION_WRITES` / `INDEPENDENT_PAIRS` (`proof=no`). |
| `--tlcrs-dump-mermaid-max` | `TLCRS_DUMP_MERMAID_MAX` | `<1..100000>` (`200` default) | Cap distinct node count in `--tlcrs-dump-mermaid` while full BFS completes. |
| `--tlcrs-pcal` | — | `[--check \| --stdout \| --report-labels] <Spec>` | Translate PlusCal in-place, print to stdout, or verify CRC-32 sync (`--check`). |
| `--tlcrs-translate` | `TLCRS_TRANSLATE` | `on`, `off`, `1`, `0` | Translate PlusCal automatically before SANY and TLC model checking start. |
| `--tlcrs-action-params` | `TLCRS_ACTION_PARAMS` | `on`, `off`, `1`, `0` | Show action parameter values in trace headers (`<Step(p1) line ...>`). Default output keeps byte parity. |
| `--tlcrs-max-time` | `TLCRS_MAX_TIME` | `90`, `60s`, `10m`, `2h`, `1d` (`<= 365d`) | Stop search cleanly at wall-clock deadline with partial totals (`exit 4`). |
| — | `TLCRS_EVAL_NOTICE` | `30` default, seconds, `0`, `off` | Print a `stderr` notice when one set filter, set map, or quantifier runs long. The notice shows place, progress, speed, and estimate. It does not stop the run. A limit stop adds `Stopped inside: ...`. |
| — | `TLCRS_ENGINE` | `interp`, `auto`, `flat`, `metal` (`interp` default; `auto` in `tlc-rs-jit`) | Pick the flat engine for breadth-first searches. `auto` falls back to `interp` for symmetry, `VIEW`, action constraints, and liveness. `metal` is opt-in in `tlc-rs-jit` on macOS aarch64. One `tlc-rs engine:` line goes to `stderr`. Verdict, counts, and traces stay the same. |
| `--tlcrs-max-memory` | `TLCRS_MAX_MEMORY` | `512MiB`, `2GiB` (`1B..1TiB`) | Cap live allocated heap bytes in the slab allocator (`exit 4`). |
| `--tlcrs-max-output` | `TLCRS_MAX_OUTPUT` | `10MiB` (`1B..1TiB`) | Cap combined `stdout` + `stderr` bytes (`exit 4`). |
| `--tlcrs-max-disk` | `TLCRS_MAX_DISK` | `1GiB` or `1%..100%` | Cap run-history disk usage by bytes or free disk percentage (`exit 4`). |
| `--tlcrs-priority` | `TLCRS_PRIORITY` | `normal`, `low`, `background` | Lower OS scheduling priority (`utility`/background QoS on macOS, `nice` on Linux). |
| `--tlcrs-history` | `TLCRS_HISTORY` | `on`, `off`, `1`, `0` | Save run logs, `meta.tsv`, and `250 ms` live telemetry under `--tlcrs-home`. |
| `--tlcrs-home` | `TLCRS_HOME` | `<abs_dir>` | Override managed run-history directory (`0700` owner permissions). |
| `--tlcrs-runs` | — | `list \| show \| summary \| query \| pause \| stop \| watch \| clean` | Inspect saved runs, query live `DECISION`, or send cooperative `pause`/`stop`. |
| `--help-llm` | — | `[topic_or_synonym ...]` | Print SHA-256 sealed ASCII documentation (`exit 1` on unknown topic, `exit 3` if tampered). |

### 4.2 Essential Classic `tlc2.TLC` Parameters

| Parameter | Syntax | Behavior |
| :--- | :--- | :--- |
| `-config` | `-config <File.cfg>` | Override default `<Spec>.cfg` configuration file. |
| `-workers` | `-workers <N\|auto>` | Set BFS worker threads (`TLARS_WORKERS`, `-workers-min`, `-workers-max`). The search runs at most the machine thread cap: non-efficiency cores on macOS, available CPUs elsewhere. |
| `-deadlock` | `-deadlock` | Disable deadlock checking when terminal states are expected. |
| `-coverage` | `-coverage <minutes>` | Print action state-generation counts (detects dead vacuous actions). |
| `-dfid` | `-dfid <max_depth>` | Run depth-first iterative deepening (`1` worker, safety properties only). |
| `-simulate` | `-simulate [num=N,file=F]` | Run random trace simulation (pair with `-depth <N>`, `-seed <S>`, `-aril <A>`). `file=F` writes `F_<worker>_<trace>`. Temporal properties are checked per trace. |
| `-checkpoint` / `-recover` | `-checkpoint <min>` / `-recover <dir>` | Save periodic text checkpoints and resume search losslessly. |
| `-dump` | `-dump [dot,colorize,actionlabels] <file>` | Export reachable state graph (`tlc-rs-mermaid <file>.dot > graph.mmd`). |
| `-difftrace` / `-terse` / `-view` | Flags | Show only changed variables in traces, keep lazy sets unexpanded, or print `VIEW`. |
| `-noGenerateSpecTE` | Flag | Disable `-generateSpecTE` (TLC `1.8` compatibility; `tlc-rs` writes no `SpecTE` pair by default). |
| `-noTE` | Flag | Disable `-generateSpecTE`, as `-noGenerateSpecTE` does. TLC `1.8` reads it in any letter case. |
| `-noGenerateSpecTEBin` / `-noTEBin` | Flags | Accept and ignore (TLC `1.8` compatibility). `tlc-rs` writes no binary trace file. |
| `POSTCONDITION` | `.cfg` directive | Evaluate boolean operator (with `TLCGet("stats")`) once after full search (`exit 10` on failure). |

---

## 5. MCP Server Tools, Input Parameters, and JSON Responses

Start the confined STDIO MCP server with `tlc-rs --tlcrs-mcp [--tlcrs-mcp-root <ABS_DIR>] [--tlcrs-mcp-mode full|stateless|readonly]`:

| MCP Tool | Input Arguments (`*` = required) | JSON Response Keys | `readonly` Mode |
| :--- | :--- | :--- | :---: |
| `tlcrs_sany_check` | `spec*`, `config` | `tool`, `exit`, `ok`, `action_reads`, `action_writes`, `independent_pairs`, `report_5w2h`, `stderr` | Allowed |
| `tlcrs_pcal_translate` | `spec*`, `check_only` (`bool`) | `tool`, `exit`, `ok`, `report_5w2h`, `stderr` | Requires `check_only: true` |
| `tlcrs_check_run` | `spec*`, `config`, `translate_pcal` (`bool`), `action_params` (`bool`), `workers` (`1..64`, `auto` default), `max_time` (`60s` default), `max_memory`, `coverage` (`true` default), `recover_from`, `async_run` (`bool`), `home` | Sync: `tool`, `exit`, `ok`, `proof`, `report_5w2h`, `trace` (`tlcrs.trace.v1`), `mermaid`, `stderr`<br/>Async: `tool`, `async`, `run_id`, `home` | Sync only (`translate_pcal=false`) |
| `tlcrs_runs_query` | `run_id`, `home` | `tool`, `exit`, `ok`, `report_5w2h` (includes `DECISION=KEEP\|PAUSE\|STOP\|STOP_OR_PAUSE`) | Disabled (`full` only) |
| `tlcrs_runs_control` | `action*` (`pause\|stop\|list`), `run_id`, `home` | `tool`, `action`, `exit`, `ok`, `stdout`, `stderr` | Disabled (`full` only) |

---

## 6. Complete Exit Codes and `WHAT` Verdict Codes

| Exit Code | `WHAT` Code (`--tlcrs-llm` / `trace.verdict`) | Meaning & Required Action |
| :---: | :--- | :--- |
| **`0`** | `VALID_EXHAUSTIVE` | Exhaustive check passed. Claim formal proof ONLY if `proof=yes`, `queue=0`, and `dead_count=0`. |
| **`0`** | `DFID_BOUNDED_VALID` / `SIMULATION_COMPLETED` | Bounded `-dfid` or random `-simulate` passed (`proof=no`: non-exhaustive). |
| **`0`** | `SANY_VALID` / `PCAL_TRANSLATED` / `PCAL_SYNCED` | Static preflight or PlusCal subcommand succeeded (`proof=no`). |
| **`1`** | `USAGE_OR_IO_ERROR` / `PCAL_DRIFT` | Invalid CLI flag, missing file, or PlusCal `--check` checksum drift. |
| **`1`** | `TRACE_REPLAY_FAILED` | A liveness counterexample state did not replay (`TLC_FAILED_TO_RECOVER_NEXT` or `_INIT`). |
| **`2`** | `REFUSED_UNSUPPORTED` | Unsupported flag combination refused explicitly on `stderr` (nothing checked). |
| **`3`** | `INTERNAL_DEFECT` | Internal invariant fault or failed `tla-seal` integrity check. |
| **`4`** | `LIMIT_STOPPED` / `PAUSED_CHECKPOINT` / `CLIENT_STOPPED` | Stopped by `--tlcrs-max-*`, `pause` (checkpoint written), or `stop` (`proof=no`). |
| **`10`** | `ASSUME_VIOLATED` | `ASSUME` statement evaluated to `FALSE`. |
| **`11`** | `DEADLOCK_REACHED` | Reachable state has zero enabled next actions. |
| **`12`** | `INVARIANT_VIOLATED` | Safety `INVARIANT` or implied-action `PROPERTY` failed (minimal BFS trace emitted). |
| **`13`** | `TEMPORAL_VIOLATED` | Liveness `PROPERTY` failed (`lasso_start_step` marks cycle stem). |
| **`14`** | `ASSERT_FAILED` | `TLC!Assert` evaluated to `FALSE`. |
| **`75..77`** | `EVALUATION_ERROR` | Runtime evaluation fault in `NEXT` (`75`), `INVARIANT` (`76`), or `PROPERTY` (`77`). |
| **`150`** | `SYNTAX_OR_SEMA_ERROR` / `PCAL_ERROR` | TLA+ or PlusCal parse, import, or level-checking error at `file:line:col`. |
| **`151`** | `CONFIG_ERROR` | `.cfg` parse or constant/operator binding error. |
| **`255`** | `CHECK_FAILED` | Unclassified runtime failure matching upstream `tlc2.TLC`. |
