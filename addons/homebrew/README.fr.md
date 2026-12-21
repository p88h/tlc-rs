# Guide Homebrew Tap et Installation Distante de `tlc-rs` (ASD-STE100)

*[English](./README.md) | [Português (BR)](./README.pt-BR.md) | [Español](./README.es.md)*

## 1. Vue d'Ensemble

Le dépôt `samuraisatoshi/homebrew-tap` propose trois formules indépendantes sur macOS et Linux.  
`tlc-rs` installe uniquement le binaire CLI classique sans dépendances externes.  
`tlc-rs-jit` installe le binaire optionnel avec JIT Cranelift (et GPU Metal opt-in sur Apple Silicon).  
`tlc-rs-addons` installe `tlc-rs-plugin`, `tlc-rs-mermaid` et les bundles de plugins optionnels.

## 2. Installation via Homebrew (`macOS` et `Linux`)

1. Ajoutez le tap officiel une seule fois :
   ```sh
   brew tap samuraisatoshi/tap
   brew trust samuraisatoshi/tap
   ```
2. Installez uniquement le binaire classique pour l'usage en terminal :
   ```sh
   brew install tlc-rs
   ```
3. Installez `tlc-rs-jit` pour activer le moteur compilé JIT Cranelift :
   ```sh
   brew install tlc-rs-jit
   ```
4. Installez `tlc-rs-addons` pour disposer des plugins agents et des diagrammes Mermaid :
   ```sh
   brew install tlc-rs-addons
   ```
5. Activez uniquement les plugins des *harnesses* choisis :
   ```sh
   tlc-rs-plugin install antigravity grok codex
   ```
6. Vérifiez l'état actif de tous les *harnesses* pris en charge :
   ```sh
   tlc-rs-plugin status
   ```
7. Désinstallez tout plugin lorsque vous n'en avez plus besoin :
   ```sh
   tlc-rs-plugin uninstall grok
   ```

## 3. Installation Distante sans Homebrew (`1 Ligne`)

| Objectif | Commande |
| :--- | :--- |
| **Binaire classique seul** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh` |
| **Core + binaire JIT optionnel** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --with-jit` |
| **Binaire + plugins choisis** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host antigravity,grok` |
| **Binaire + tous les plugins** | `curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh \| sh -s -- --host all` |

## 4. Gouvernance avec `main` Protégée et Publication Automatique

1. Créez le dépôt public `samuraisatoshi/homebrew-tap` sur GitHub.
2. Activez la protection de `main` avec `./addons/homebrew/enable-tap-protection.sh samuraisatoshi/homebrew-tap`.
3. Ouvrez la Pull Request initiale de gouvernance avec `./addons/homebrew/open-governance-pr.sh samuraisatoshi/homebrew-tap`.
4. Ajoutez le secret `HOMEBREW_TAP_TOKEN` (`Contents: Read/Write` et `Pull requests: Read/Write`) dans `samuraisatoshi/tlc-rs`.
