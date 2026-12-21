# Guía de Homebrew Tap e Instalación Remota de `tlc-rs` (ASD-STE100)

*[English](./README.md) | [Português (BR)](./README.pt-BR.md) | [Français](./README.fr.md)*

## 1. Descripción General

El repositorio `samuraisatoshi/homebrew-tap` ofrece tres fórmulas independientes en macOS y Linux.  
`tlc-rs` instala únicamente el binario clásico sin dependencias externas.  
`tlc-rs-jit` instala el binario opcional con JIT Cranelift (y GPU Metal opt-in en Apple Silicon).  
`tlc-rs-addons` instala `tlc-rs-plugin`, `tlc-rs-mermaid` y los paquetes opcionales de plugins.

## 2. Instalación con Homebrew (`macOS` y `Linux`)

1. Registre el tap oficial una sola vez:
   ```sh
   brew tap samuraisatoshi/tap
   brew trust samuraisatoshi/tap
   ```
2. Instale solo el binario clásico para uso en terminal:
   ```sh
   brew install tlc-rs
   ```
3. Instale `tlc-rs-jit` cuando desee el motor compilado con JIT Cranelift:
   ```sh
   brew install tlc-rs-jit
   ```
4. Instale `tlc-rs-addons` cuando requiera plugins de agentes o diagramas Mermaid:
   ```sh
   brew install tlc-rs-addons
   ```
5. Active únicamente los plugins de los *harnesses* elegidos:
   ```sh
   tlc-rs-plugin install antigravity grok codex
   ```
6. Verifique el estado activo de todos los *harnesses* compatibles:
   ```sh
   tlc-rs-plugin status
   ```
7. Desinstale cualquier plugin cuando ya no lo necesite:
   ```sh
   tlc-rs-plugin uninstall grok
   ```

## 3. Instalación Remota sin Homebrew (`1 Línea`)

| Objetivo | Comando |
| :--- | :--- |
| **Solo binario clásico** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh` |
| **Core + binario JIT opcional** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --with-jit` |
| **Binario + plugins elegidos** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host antigravity,grok` |
| **Binario + todos los plugins** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host all` |

## 4. Gobernanza con `main` Protegida y Publicación Automática

1. Cree el repositorio público `samuraisatoshi/homebrew-tap` en GitHub.
2. Active la protección de `main` con `./addons/homebrew/enable-tap-protection.sh samuraisatoshi/homebrew-tap`.
3. Abra el Pull Request inicial de gobernanza con `./addons/homebrew/open-governance-pr.sh samuraisatoshi/homebrew-tap`.
4. Registre el secreto `HOMEBREW_TAP_TOKEN` (`Contents: Read/Write` y `Pull requests: Read/Write`) en `samuraisatoshi/tlc-rs`.
