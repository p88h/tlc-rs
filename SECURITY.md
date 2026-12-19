# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| `v0.2.x` (`main`) | Yes |
| `< v0.2.0` | No |

---

## Security Scope

`tlc-rs` treats the following classes of defects in the shipped binary as security or soundness vulnerabilities:

1. **Verification Soundness Defects**: Cases where `tlc-rs` emits a false `No error` (`exit 0`) instead of matching `tla2tools.jar` or exiting `2`/`3`/`4` ([`refusal.rs`](tla-cli/src/refusal.rs)).
2. **Memory Safety Defects**: Undefined behavior or data races in the isolated `unsafe` modules ([`tla-value/src/spin.rs`](tla-value/src/spin.rs), [`tla-cli/src/allocator.rs`](tla-cli/src/allocator.rs), [`tla-msg/src/clock.rs`](tla-msg/src/clock.rs), [`tla-cli/src/diskspace.rs`](tla-cli/src/diskspace.rs), [`tla-cli/src/priority.rs`](tla-cli/src/priority.rs), and [`tla-cli/src/perfcores.rs`](tla-cli/src/perfcores.rs)).
3. **Resource-Limit Enforcement Defects**: Logic defects where `--tlcrs-max-memory`, `--tlcrs-max-time`, `--tlcrs-max-output`, or `--tlcrs-max-disk` fail to stop execution (`EXIT_LIMIT = 4`) when a model exceeds the configured threshold ([`tla-cli/src/limits.rs`](tla-cli/src/limits.rs)).
4. **Integrity Seal Verification Defects**: Logic defects in [`tla-seal/src/verify.rs`](tla-seal/src/verify.rs) where single-target tampering of an embedded `--help-llm` topic or corpus passes verification against the compiled-in SHA-256 manifest.
5. **MCP Confinement and `SPEC_DATA` Isolation Defects**: Escapes outside `--tlcrs-mcp-root`, writes under `--tlcrs-mcp-mode readonly`, or `Print`/`Assert` text escaping `SPEC_DATA` / `"spec_data"` records.

---

## Out of Scope

The following behaviors lie outside the `tlc-rs` threat model and do not qualify as vulnerabilities:

1. **OS-Level Sandbox Isolation**: `--tlcrs-max-*` and `TLCRS_MAX_*` enforce cooperative user-space caps for automated CI and LLM verification loops. They do not replace kernel-level isolation (`cgroups`, `ulimit`, `seccomp`, or containers) when running untrusted inputs.
2. **Local Binary Patching or Co-Modification**: `tla-seal` detects mismatches between embedded `--help-llm` texts and the compiled-in SHA-256 manifest ([`tla-seal/src/lib.rs`](tla-seal/src/lib.rs)). Attackers with write access to patch the executable or replace both the text and manifest together require external SHA-256 verification of the `tlc-rs` binary.
3. **Offline Development Scripts**: Local corpus generators and oracle probes under `xtask/` ([`obsidian-vault/04-Operations/SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md)) run offline during development and do not ship in `tlc-rs`.

---

## Reporting a Vulnerability

Do **not** open a public GitHub issue for security or soundness vulnerabilities.

1. Open the repository **Security** tab on GitHub and click **Report a vulnerability** (GitHub Private Vulnerability Reporting).
2. Provide the exact CLI command, minimal `.tla` and `.cfg` inputs, `tlc-rs --version` / commit SHA, and observed output.
3. `@samuraisatoshi` reviews private reports, reproduces the defect against `tla2tools.jar`, and publishes a fix via pull request.
