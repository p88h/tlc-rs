# Chapter 6 — Java TLC 2.19 Reference Parity and TLA+ Model-Checking Benchmarks (`06-Java-TLC-Parity-And-Model-Checking-Benchmarks-LLM`)

> **Human Edition**: [`06-Java-TLC-Parity-And-Model-Checking-Benchmarks`](./06-Java-TLC-Parity-And-Model-Checking-Benchmarks)

## 1. `5W2H` Context Header

```text
WHO=llm-agent
WHAT=JAVA_TLC_REFERENCE_PARITY_AND_TLA_MODEL_CHECKING_BENCHMARKS
WHEN=auditing-tla2tools-parity-or-benchmarking-tlc-rs-vs-java-tlc
WHERE=examples/07-sap-pricing-br-2027,xtask,golden
WHY=guarantee-100pct-java-tlc-v2.19-equivalence-and-measure-model-checker-speed
HOW=compare-tlc-rs-against-tla2tools-jar-across-12-xtask-rulers
HOW_MUCH=tla_case_states=10800,tla_case_vars=37,tla_case_invariants=12,tla_case_cfgs=7,diffs=0
```

## 2. Differential Parity Rulers Against Java TLC 2.19 (`tla2tools.jar v1.7.4` SHA-256 `936a2620...`)

| Ruler Command | TLA+ Corpus Scope | Java TLC 2.19 Pass Criterion |
| :--- | :--- | :--- |
| `xtask lexer-check` / `parser-check` / `config-check` | `382` `.tla` + `.cfg` manifests | `0` diffs |
| `xtask sema-check` / `intern-check` / `value-check` | SANY semantic graph + intern + values | `0` diffs |
| `xtask eval-check` | `297` evaluator & `ENABLED` pairs | `297/297` identical |
| `xtask check-check` | `267` BFS/DFID search summaries | `267/267` identical |
| `xtask cli-check --binary target/release/tlc-rs` | `295` corpus + `87` directed + `10` help | `392/392` identical |
| `xtask liveness-check --jar .refs/tla2tools.jar` | `27` temporal `WF`/`SF` tableau specs at `-fp 0,3,12,46` | `104/104` runs identical (`4` spec/fp pairs excluded) |
| `xtask pcal-port` / `pcal-labels` / `pcal-ast-raw` / `pcal-gen` / `pcal-crc` | `93` PlusCal specs | `0` regressions |
| `xtask bench-check --jar .refs/tla2tools.jar --classes same` | `139` `tlaplus-examples` industrial specs | `139/139` identical |
| `./examples/verify-oracle.sh` | `22` showcase TLA+ specs (`tlc-rs` vs `tla2tools.jar`) | `22/22` `BYTE-EXACT` |

### Pinned Reference Jars

| Jar | File in `.refs/` | SHA-256 | Size | Fetch command |
|---|---|---|---|---|
| TLC `v1.7.4` (rev `5a47802`) | `tla2tools.jar` | `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88` | `2,274,532 B` | `cargo xtask fetch-oracle` |
| TLC `v1.8.0` (rev `7c00e6c`) | `tla2tools-1.8.0.jar` | `b6cd3c359d6b9f5ee8af6699fb8e0e87606cbbff644954fbe79fd8f4b68da6f7` | `4,515,105 B` | `cargo xtask fetch-oracle --with-tlc18` |

1. Run `cargo xtask fetch-oracle --with-tlc18` to fetch the `v1.8.0` jar. Without the flag, `fetch-oracle` fetches only the `v1.7.4` jar.
2. Read the `doctor` line `jar 1.8`: `ok` (pinned), `aviso` (absent or wrong hash). It does not change the `doctor` exit status. `doctor` checks only `.refs/tla2tools-1.8.0.jar`.
3. Do not pass `tla2tools-1.8.0.jar` to the `v1.7.4` parity rulers. Only `tlc18-oracle` uses the `v1.8.0` jar.

### Additive TLC `v1.8.0` Fixture Ruler

| Command | Input | Pass Criterion |
| :--- | :--- | :--- |
| `xtask tlc18-check --binary target/release/tlc-rs` | `20` cases in `xtask/tlc18-fixtures/cases.tsv`, `expected/<id>.out`, `known.tsv` | `changed=0`, `new=0`, and `stale=0` |
| `xtask tlc18-oracle --jar .refs/tla2tools-1.8.0.jar [--java <java>]` | The same cases, two runs each | Every case stable. Manual regeneration only. |

```text
WHAT=TLC18_FIXTURE_RULER
REPORT=equal|known|changed|new|stale
PASS=changed=0,new=0,stale=0,no_signal,no_timeout
LEDGER=xtask/tlc18-fixtures/known.tsv(id,reason,sha256_of_masked_tlcrs_text)
STATE=equal=0,known=20 (tlc-rs accepts -noTE; unknown-option and workers-zero test the usage error on purpose; each known.tsv row names the remaining differences)
MASKS_1_8_ONLY=banner,stdlib_folder_and_jar_path,usage_program_name,te_spec_epoch
DEFAULT_ARGS=-workers 1 -fp 0 -seed 1 -noTE
```

1. Treat `known` as a different text that `known.tsv` lists with the same SHA-256. It passes.
2. Treat `changed` as a different text that `known.tsv` lists with another SHA-256. It fails. Update the row.
3. Treat `stale` as an equal text that `known.tsv` lists. It fails. Remove the row.
4. Treat `new` as a different text that `known.tsv` does not list. It fails.
5. Do not add a `1.8` mask to the `v1.7.4` normalizer.

## 3. Verified `.cfg` Directives (`ModelConfig v1.7.4`)

| Directive | Syntax Pattern | Verified TLA+ Profile |
| :--- | :--- | :--- |
| Transition & Temporal | `INIT`, `NEXT`, `SPECIFICATION` | `SapPricingBr2027.cfg`, `SapPricingBr2027_Liveness.cfg` |
| Constants & Model Values | `CONSTANT K = {2026, 2027}`, `SapWorkers = {w1, w2}` | `SapPricingBr2027_Symmetry.cfg` |
| Operator Overrides | `CONSTANT RoundOp <- HalfUpRoundBps` | `SapPricingBr2027.cfg` |
| State Reduction | `SYMMETRY WorkerSymmetry`, `VIEW FiscalAuditView` | `SapPricingBr2027_Symmetry.cfg`, `SapPricingBr2027_View.cfg` |
| Search Pruning | `CONSTRAINT FiscalLedgerBound`, `ACTION_CONSTRAINT MonotonicLifecycleTransition` | `SapPricingBr2027.cfg` |
| Safety & Liveness | `INVARIANT` (`12` rules), `PROPERTY` (`WF_vars`), `CHECK_DEADLOCK TRUE` | `SapPricingBr2027_Liveness.cfg` |

## 4. TLA+ Case Study Invariant Map (`SapPricingBr2027.tla` — TLA+ Model-Checking Workload)

| TLA+ Invariant Name | Statutory Rule Modeled in TLA+ | Counterexample `.cfg` Profile |
| :--- | :--- | :--- |
| `Transition2026And2027RegimeCompliance` | `LC 214/2025` Arts. 343, 344, 348; `EC 132/2023` Art. 126; `STF Tema 69` | Dual `2026` `PIS/COFINS` uncompensated burden or `2027` residual `PIS/COFINS`/`IPI` |
| `LegacyTaxesAndStExcludedFromVbc` | `LC 214/2025` Art. 12 §§1–2 | `SapPricingBr2027_Buggy.cfg` (`LegacyStBaseBug = TRUE`, `exit=12`) |
| `ExportAndZfmConstitutionalImmunity` | `CF/88` Arts. 153/155/156-A; `EC 132/2023` Art. 92-B; `LC 214/2025` Arts. 79, 439 | Non-zero tax on `EXTERIOR_EXPORT` or `MANAUS_AM_ZFM` goods |
| `SenateResolutionsAndMvaAjustadaCompliance` | `Res. Senado 22/1989` & `13/2012`; `Convênio ICMS 142/2018` Cl. 11ª | `SapPricingBr2027_BuggyFciSimples.cfg` (`IgnoreFciAndSimplesCapBug = TRUE`, `exit=12`) |
| `DifalAndFcpDestinationExclusivity` | `EC 87/2015`; `LC 190/2022`; `EC 31/2000` | `DIFAL` colliding with `ICMS-ST` or `FCP` charged outside `PE` |
| `DifferentiatedRegimesAndCestaBasicaZero` | `EC 132/2023` Arts. 8–9; `LC 214/2025` Art. 127 & Anexo I | Non-zero `IVA` on `Cesta Básica` or wrong `60%`/`30%` reduction factor |
| `SimplesNacionalCreditTransferCap` | `LC 123/2006`; `LC 214/2025` Arts. 41 & 47 | Over-crediting `SIMPLES_DAS_INSIDE` (`> 35%` factor) or crediting `B2C` |
| `CreditConditionedOnEffectiveTaxPayment` | `LC 214/2025` Arts. 27 & 47 | `SapPricingBr2027_BuggyCredit.cfg` (`PrematureCreditBug = TRUE`, `exit=12`) |
| `FederativeDestinationPrinciple` | `EC 132/2023` Art. 156-A §1º VII | Non-zero `originCityIbs` retained at origin municipality |
| `SplitPaymentAndWithholdingConservation` | `LC 214/2025` Arts. 31–35; `LC 227/2026` (`CGIBS`); `LC 116/2003` Art. 6º | Penny leak across supplier cash, `CBS`/`CGIBS` splits, `excessSplitHeld`, or `ISS-ST` |
| `CancelledDocumentZeroLiability` | `LC 214/2025` & `LC 227/2026` NF-e cancellation rules | Residual tax, cash, or credit after `CancelElectronicInvoice` |
| `EveryIssuedDocumentEventuallyExtinguishesAndReconciles` | `PROPERTY` (`WF_vars` liveness + `LC 227/2026` `CGIBS` refund closure) | Stuck `settled_overheld` escrow or unextinguished `pending_manual_darf` |

## 5. Mandatory Agent Verification Rules

1. Run `tlc-rs --tlcrs-sany --tlcrs-llm -config <Cfg> <Spec.tla>` after every `.tla` or `.cfg` edit.
2. Include `-coverage 1` on safety runs and verify `dead_count=0` before claiming exhaustive coverage.
3. Run `./examples/verify-oracle.sh` whenever modifying `examples/` or core evaluator/checker crates.
4. Do not claim Java TLC 2.19 equivalence unless exit code, state totals, and normalized stdout match `tla2tools.jar`.

## 6. Slow-17 Decisive-Model Benchmark (`v0.3.0`, Apple M5, `-workers 4`, one run)

| Model | `gen` / `dist` | `tlc-rs` | `jar v1.7.4` | `jar v1.8.0` | RSS `tlc-rs` / `jar v1.7.4` |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `ElevatorSafetyMedium` | `120792180 / 17997111` | `98.64 s` | `105.00 s` | `104.19 s` | `998 / 4239 MiB` |
| `MCKVSSafetyMedium` | `365609473 / 17220672` | `99.05 s` | `141.12 s` | `156.63 s` | `1045 / 4028 MiB` |
| `ElevatorSafetyLarge` | `545537067 / 59007145` | `298.00 s` | `332.24 s` | `332.84 s` | `3894 / 5682 MiB` |

1. Parity on all `17` Slow-17 models: `gen`, `dist`, and exit code equal to `jar v1.7.4`.
2. Compare against previous `next` (`2825af0`): `ElevatorSafetyLarge` runs in `297.85 s` instead of `347.64 s`.
3. Scope: one host, one session, one run per model. Do not extrapolate to other hosts.
