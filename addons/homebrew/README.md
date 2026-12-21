# `tlc-rs` Homebrew Tap & Remote Installation Guide (ASD-STE100)

*[Português (BR)](./README.pt-BR.md) | [Español](./README.es.md) | [Français](./README.fr.md)*

## 1. Architecture Overview

`samuraisatoshi/homebrew-tap` provides three independent formulas on macOS and Linux.  
`tlc-rs` installs only the zero-dependency classic CLI binary.  
`tlc-rs-jit` installs the optional binary with the Cranelift CPU JIT (and opt-in Metal GPU on Apple Silicon).  
`tlc-rs-addons` installs `tlc-rs-plugin`, `tlc-rs-mermaid`, and optional plugin bundles.

## 2. Install with Homebrew (`macOS` and `Linux`)

1. Register the official tap once:
   ```sh
   brew tap samuraisatoshi/tap
   brew trust samuraisatoshi/tap
   ```
2. Install only the standalone `tlc-rs` binary for classic terminal usage:
   ```sh
   brew install tlc-rs
   ```
3. Install `tlc-rs-jit` when you want the compiled Cranelift CPU JIT engine:
   ```sh
   brew install tlc-rs-jit
   ```
4. Install `tlc-rs-addons` when you need AI agent plugins or Mermaid statecharts:
   ```sh
   brew install tlc-rs-addons
   ```
5. Install only the plugins for the harnesses that you use:
   ```sh
   tlc-rs-plugin install antigravity grok codex
   ```
6. Check the active installation status of all supported harnesses:
   ```sh
   tlc-rs-plugin status
   ```
7. Remove any installed harness plugin when you no longer need it:
   ```sh
   tlc-rs-plugin uninstall grok
   ```

## 3. Install without Homebrew (`1-Line Remote Installer`)

| Goal | Command |
| :--- | :--- |
| **Standalone binary only** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh` |
| **Core + optional JIT binary** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --with-jit` |
| **Binary + selected plugins** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host antigravity,grok` |
| **Binary + all plugins** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host all` |

## 4. Protected-`main` Governance and Automated Tap Publishing

1. Create a public repository named `samuraisatoshi/homebrew-tap` on GitHub.
2. Activate `main` branch protection and security settings with `./addons/homebrew/enable-tap-protection.sh samuraisatoshi/homebrew-tap`.
3. Open the initial governance Pull Request (`ci.yml`, `CODEOWNERS`, `SECURITY.md`) with `./addons/homebrew/open-governance-pr.sh samuraisatoshi/homebrew-tap`.
4. Add a fine-grained secret `HOMEBREW_TAP_TOKEN` (`Contents: Read/Write` and `Pull requests: Read/Write`) in `samuraisatoshi/tlc-rs`.
5. Publish a GitHub Release in `samuraisatoshi/tlc-rs` to open and auto-merge the verified formula Pull Request.
