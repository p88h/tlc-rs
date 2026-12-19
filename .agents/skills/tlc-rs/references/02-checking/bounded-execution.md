# Bounded Model Checking Execution (ASD-STE100)

## Rules

1. Set `--tlcrs-max-time` and `--tlcrs-max-memory` on every unattended agent execution.
2. Pass `-coverage 1` on exhaustive runs so `tlc-rs` detects dead actions (`dead_count > 0`).
3. Use `--tlcrs-llm` for compact agent diagnostics instead of reading raw TLC output.
4. Claim validity ONLY when `WHAT=VALID_EXHAUSTIVE`, `exit=0`, `proof=yes`, and `queue=0`.
5. Use `-lncheck final` when checking temporal liveness properties (`<>`, `[]<>`, `~>`).
6. Use `--tlcrs-priority low` when sharing CPU cores with interactive developer tools.
7. Read `tlc-rs notice:` lines on `stderr`. They report a long set filter, set map, or quantifier.
8. Do not treat a notice as an error. A notice does not change the exit code.
9. Set `TLCRS_EVAL_NOTICE=off` to hide notices. The default delay is `30` seconds.
10. Set `TLCRS_ENGINE=interp` to force the tree interpreter. Read the `engine=` field of the `WHO` line to see the engine used.
11. Read `Stopped inside: <place>.` after an `exit=4` stop. Reduce the constants or the set at that place.

## Recommended Command Pattern

```sh
tlc-rs --tlcrs-history \
  --tlcrs-max-time 60s \
  --tlcrs-max-memory 2GiB \
  --tlcrs-llm=report.tsv \
  --tlcrs-trace-json=trace.json \
  -coverage 1 \
  -config <Spec>.cfg <Spec>.tla
```

## Key Exit Codes

| Exit | Meaning | Proof Valid? |
| :--- | :--- | :--- |
| `0` | `VALID_EXHAUSTIVE` (`queue=0`) | Yes (`proof=yes`), verify `dead_count=0`. |
| `4` | `LIMIT_STOPPED` or `pause`/`stop` | No (`proof=no`), state space incomplete. |
| `11` | `DEADLOCK_REACHED` | No, terminal state has no enabled action. |
| `12` | `INVARIANT_VIOLATED` | No, safety invariant evaluated to `FALSE`. |
| `13` | `TEMPORAL_VIOLATED` | No, liveness cycle (`LASSO_START_STEP`) found. |
| `75..77` | Runtime evaluation error (`i32` overflow, domain fault) | No, fix operator domain. |
