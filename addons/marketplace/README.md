# Official Plugin Directory & Marketplace Guide (ASD-STE100)

*[Português (BR)](./README.pt-BR.md) | [Español](./README.es.md) | [Français](./README.fr.md)*

## 1. Ready-to-Publish Manifests

`tlc-rs` ships validated root and host manifests for four AI agent directories:

| Directory / Marketplace | Manifest Path in Repository | Native User Install Command |
| :--- | :--- | :--- |
| **Claude Code Marketplace** | [`.claude-plugin/marketplace.json`](../../.claude-plugin/marketplace.json) · [`.claude-plugin/plugin.json`](../../.claude-plugin/plugin.json) | `/plugin marketplace add samuraisatoshi/tlc-rs` then `/plugin install tlc-rs` |
| **Google Antigravity Marketplace** | [`addons/plugins/antigravity/plugin.json`](../plugins/antigravity/plugin.json) | `tlc-rs-plugin install antigravity` (or Marketplace card once listed) |
| **Cursor Plugin Directory** | [`.cursor-plugin/plugin.json`](../../.cursor-plugin/plugin.json) · [`addons/plugins/cursor/`](../plugins/cursor/.cursor-plugin/plugin.json) | `tlc-rs-plugin install cursor` (or import `samuraisatoshi/tlc-rs` in Cursor) |
| **OpenAI Codex Extensions** | [`addons/plugins/codex/plugin.json`](../plugins/codex/plugin.json) | `tlc-rs-plugin install codex` |

---

## 2. Directory Submission Procedure

1. Install `tlc-rs` on the target host (`brew install samuraisatoshi/tap/tlc-rs`).
2. Submit `https://github.com/samuraisatoshi/tlc-rs` (`v0.6.0`) to the target community plugin catalog:
   - **Claude Code**: Run `/plugin marketplace add samuraisatoshi/tlc-rs` directly, or list `.claude-plugin/marketplace.json` in community showcases.
   - **Google Antigravity**: Package with `./addons/pack-plugins.sh dist-plugins` and submit `dist-plugins/antigravity/tlc-rs/`.
   - **Cursor Directory**: Submit `https://github.com/samuraisatoshi/tlc-rs` (resolved via `.cursor-plugin/plugin.json`).
3. Keep `version` synchronized across `Cargo.toml` and all `plugin.json` files when publishing `v0.1.x` releases.
