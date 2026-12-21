# Guia de Homebrew Tap e Instalação Remota do `tlc-rs` (ASD-STE100)

*[English](./README.md) | [Español](./README.es.md) | [Français](./README.fr.md)*

## 1. Visão Geral

O repositório `samuraisatoshi/homebrew-tap` fornece três fórmulas independentes para macOS e Linux.  
A fórmula `tlc-rs` instala somente o binário clássico sem dependências externas.  
A fórmula `tlc-rs-jit` instala o binário opcional com JIT Cranelift (e GPU Metal opt-in em Apple Silicon).  
A fórmula `tlc-rs-addons` instala `tlc-rs-plugin`, `tlc-rs-mermaid` e os pacotes opcionais de plugins.

## 2. Instalação via Homebrew (`macOS` e `Linux`)

1. Registre o tap oficial na máquina:
   ```sh
   brew tap samuraisatoshi/tap
   brew trust samuraisatoshi/tap
   ```
2. Instale apenas o binário clássico para uso exclusivo no terminal:
   ```sh
   brew install tlc-rs
   ```
3. Instale `tlc-rs-jit` quando quiser o motor compilado com JIT Cranelift:
   ```sh
   brew install tlc-rs-jit
   ```
4. Instale `tlc-rs-addons` quando precisar de plugins de agentes ou diagramas Mermaid:
   ```sh
   brew install tlc-rs-addons
   ```
5. Ative somente os plugins dos *harnesses* escolhidos por você:
   ```sh
   tlc-rs-plugin install antigravity grok codex
   ```
6. Consulte o status de instalação de todos os *harnesses* suportados:
   ```sh
   tlc-rs-plugin status
   ```
7. Remova qualquer plugin instalado quando não precisar mais dele:
   ```sh
   tlc-rs-plugin uninstall grok
   ```

## 3. Instalação Remota sem Homebrew (`1 Linha`)

| Objetivo | Comando |
| :--- | :--- |
| **Somente binário clássico** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh` |
| **Core + binário JIT opcional** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --with-jit` |
| **Binário + plugins escolhidos** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host antigravity,grok` |
| **Binário + todos os plugins** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host all` |

## 4. Governança com `main` Protegida e Publicação Automática

1. Crie o repositório público `samuraisatoshi/homebrew-tap` no GitHub.
2. Ative a proteção da `main` e os controles de segurança com `./addons/homebrew/enable-tap-protection.sh samuraisatoshi/homebrew-tap`.
3. Abra o Pull Request inicial de governança (`ci.yml`, `CODEOWNERS`, `SECURITY.md`) com `./addons/homebrew/open-governance-pr.sh samuraisatoshi/homebrew-tap`.
4. Cadastre o segredo `HOMEBREW_TAP_TOKEN` (`Contents: Read/Write` e `Pull requests: Read/Write`) em `samuraisatoshi/tlc-rs`.
5. Publique uma Release em `samuraisatoshi/tlc-rs` para abrir e integrar via Auto-Merge o Pull Request das fórmulas.
