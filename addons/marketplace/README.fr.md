# Guide Officiel des Annuaires de Plugins et Marketplaces (ASD-STE100)

*[English](./README.md) | [Português (BR)](./README.pt-BR.md) | [Español](./README.es.md)*

## 1. Manifestes Validés

| Annuaire / Marketplace | Manifeste dans le Dépôt | Installation Utilisateur |
| :--- | :--- | :--- |
| **Claude Code Marketplace** | [`.claude-plugin/marketplace.json`](../../.claude-plugin/marketplace.json) | `/plugin marketplace add samuraisatoshi/tlc-rs` puis `/plugin install tlc-rs` |
| **Google Antigravity** | [`addons/plugins/antigravity/plugin.json`](../plugins/antigravity/plugin.json) | `tlc-rs-plugin install antigravity` |
| **Cursor Plugin Directory** | [`.cursor-plugin/plugin.json`](../../.cursor-plugin/plugin.json) | `tlc-rs-plugin install cursor` |
| **OpenAI Codex Extensions** | [`addons/plugins/codex/plugin.json`](../plugins/codex/plugin.json) | `tlc-rs-plugin install codex` |

## 2. Procédure de Soumission

1. Générez les bundles complets avec `./addons/pack-plugins.sh dist-plugins`.
2. Soumettez `https://github.com/samuraisatoshi/tlc-rs` (`v0.3.0`) au catalogue communautaire cible.
3. Gardez le champ `version` synchronisé avec `Cargo.toml` lors des futures versions `v0.1.x`.
