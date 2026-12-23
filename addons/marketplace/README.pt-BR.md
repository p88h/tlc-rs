# Guia Oficial de Diretórios de Plugins e Marketplaces (ASD-STE100)

*[English](./README.md) | [Español](./README.es.md) | [Français](./README.fr.md)*

## 1. Manifestos Prontos no Repositório

O `tlc-rs` inclui manifestos validados na raiz e em `addons/plugins/` para quatro vitrines de agentes:

| Vitrine / Marketplace | Manifesto no Repositório | Instalação pelo Usuário |
| :--- | :--- | :--- |
| **Claude Code Marketplace** | [`.claude-plugin/marketplace.json`](../../.claude-plugin/marketplace.json) · [`.claude-plugin/plugin.json`](../../.claude-plugin/plugin.json) | `/plugin marketplace add samuraisatoshi/tlc-rs` e `/plugin install tlc-rs` |
| **Google Antigravity Marketplace** | [`addons/plugins/antigravity/plugin.json`](../plugins/antigravity/plugin.json) | `tlc-rs-plugin install antigravity` (ou cartão visual após listagem) |
| **Cursor Plugin Directory** | [`.cursor-plugin/plugin.json`](../../.cursor-plugin/plugin.json) · [`addons/plugins/cursor/`](../plugins/cursor/.cursor-plugin/plugin.json) | `tlc-rs-plugin install cursor` (ou importar `samuraisatoshi/tlc-rs` no Cursor) |
| **OpenAI Codex Extensions** | [`addons/plugins/codex/plugin.json`](../plugins/codex/plugin.json) | `tlc-rs-plugin install codex` |

---

## 2. Procedimento de Submissão às Vitrines Oficiais

1. Confirme a disponibilidade pública da Release `v0.5.0` e do Tap `samuraisatoshi/tap`.
2. Submeta a URL `https://github.com/samuraisatoshi/tlc-rs` nos catálogos comunitários desejados:
   - **Claude Code**: Funciona imediatamente via `/plugin marketplace add samuraisatoshi/tlc-rs` sem fila externa.
   - **Google Antigravity**: Empacote com `./addons/pack-plugins.sh dist-plugins` e submeta a pasta `dist-plugins/antigravity/tlc-rs/`.
   - **Cursor Directory**: Submeta a URL do repositório (lida automaticamente via `.cursor-plugin/plugin.json`).
3. Mantenha o campo `version` sincronizado com o `Cargo.toml` em futuras versões `v0.1.x`.
