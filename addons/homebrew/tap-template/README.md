# `samuraisatoshi/homebrew-tap`

Official Homebrew tap for [`@samuraisatoshi`](https://github.com/samuraisatoshi) CLI tools, formal verifiers, and AI engineering systems.

---

## 1. Register the Tap Once

```sh
brew tap samuraisatoshi/tap
brew trust samuraisatoshi/tap
```

---

## 2. Available Packages

| Formula | Description | Install Command |
| :--- | :--- | :--- |
| `tlc-rs` | Zero-dependency Rust port of TLC, SANY, and PlusCal (`100%` `tla2tools.jar` parity). | `brew install tlc-rs` |
| `tlc-rs-jit` | Optional `tlc-rs` binary with Cranelift CPU JIT and opt-in Apple Silicon Metal. | `brew install tlc-rs-jit` |
| `tlc-rs-addons` | Multi-harness plugin manager (`tlc-rs-plugin`) and Mermaid trace renderer (`tlc-rs-mermaid`). | `brew install tlc-rs-addons` |

---

## 3. Repository Governance

1. Protected `main` branch blocks direct pushes, force-pushes, and deletions for all users.
2. Automated release pipelines open Pull Requests verified by `audit-formulas` and merge via Squash Merge.
3. Report supply-chain or checksum defects privately via [`SECURITY.md`](SECURITY.md).
