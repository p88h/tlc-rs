# Contributors

This file lists the maintainer and community contributors to `tlc-rs`.

## Maintainer

| Name | GitHub | Role |
| :--- | :--- | :--- |
| **Júlio Fábio Chagas** | [`@samuraisatoshi`](https://github.com/samuraisatoshi) | Creator and maintainer |

## Contributors

Thank you to our community contributors for code, benchmarks, oracle tooling, and soundness reports.

| Name | GitHub | Contributions |
| :--- | :--- | :--- |
| **Staszek Paśko** | [`@p88h`](https://github.com/p88h) | `#68` (`POSTCONDITION`, `TLCGet("stats")`, `-noGenerateSpecTE`), `#70` (`TLC 1.8.0` oracle jar), `#72` (lazy strict-path binding), `#73` (machine-derived thread cap), `#74` (`LET`-recursive leak fix), `#75` (liveness expansion order), `#82` (`tlc18-check` ruler), `#84` (`-noTE`/`-noTEBin`), `#95` (`OnceLock` `LazyValue`), `#96` (`Context::push`), `#100` (SCC operator purity), `#101` (`Ext` kind tags), `#103`/`#106`/`#146` (concrete late tableau nodes), `#104` (four-`-fp` liveness gate), `#115` (`TLCStateRandom` state-identity report), `#116` (strict-argument lazy equivalence), `#124` (`LET`-under-prime soundness report and `B1` guard), `#134`/`#142`/`#144` (IR register limit check on every push), `#141`/`#143`/`#145` (parallel BFS level barrier) |
| **BeLazy167** | [`@BeLazy167`](https://github.com/BeLazy167) | `#119` (nested function domain `RefCell` re-entrancy panic report, fixed in `#121`) |

## Upstream Reference

`tlc-rs` verifies behavioral parity against **TLA+ Tools** (`v1.7.4`, `5a47802`, and `v1.8.0`, `7c00e6c`).
See [`NOTICE`](NOTICE) for upstream copyright notices.
