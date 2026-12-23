# Guía Oficial de Directorios de Plugins y Marketplaces (ASD-STE100)

*[English](./README.md) | [Português (BR)](./README.pt-BR.md) | [Français](./README.fr.md)*

## 1. Manifiestos Validados

| Directorio / Marketplace | Manifiesto en el Repositorio | Instalación del Usuario |
| :--- | :--- | :--- |
| **Claude Code Marketplace** | [`.claude-plugin/marketplace.json`](../../.claude-plugin/marketplace.json) | `/plugin marketplace add samuraisatoshi/tlc-rs` y `/plugin install tlc-rs` |
| **Google Antigravity** | [`addons/plugins/antigravity/plugin.json`](../plugins/antigravity/plugin.json) | `tlc-rs-plugin install antigravity` |
| **Cursor Plugin Directory** | [`.cursor-plugin/plugin.json`](../../.cursor-plugin/plugin.json) | `tlc-rs-plugin install cursor` |
| **OpenAI Codex Extensions** | [`addons/plugins/codex/plugin.json`](../plugins/codex/plugin.json) | `tlc-rs-plugin install codex` |

## 2. Procedimiento de Publicación

1. Genere los paquetes listos con `./addons/pack-plugins.sh dist-plugins`.
2. Envíe `https://github.com/samuraisatoshi/tlc-rs` (`v0.5.0`) al catálogo comunitario correspondiente.
3. Mantenga `version` sincronizado con `Cargo.toml` en futuras versiones `v0.1.x`.
