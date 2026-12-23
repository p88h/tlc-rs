# tlc-rs (`tla-rs`)

Langues : [EN-US](README.md) | [PT-BR](README.pt-BR.md) | [ES](README.es.md) | **FR**

`tlc-rs` est un vérificateur formel de machines à états autonome et sans JVM pour **TLA+** et **PlusCal**, écrit en Rust (`0` crate externe).
Les équipes d'ingénierie et les agents IA utilisent `tlc-rs` pour détecter accès concurrents, interblocages, livelocks, protocoles split-brain et bogues métier combinatoires **avant d'écrire ou de fusionner le code de production**.
`tlc-rs` garantit une **parité octet par octet** avec [**Java TLC 2.19** (`tla2tools.jar v1.7.4`, commit `5a47802`)](https://github.com/tlaplus/tlaplus) en s'exécutant **`2.2x` à `23.2x` plus vite** avec **`4.4x` à `29x` moins de RAM**.

---

## 1. Pourquoi les équipes d'ingénierie utilisent `tlc-rs`

Les tests unitaires et d'intégration n'exécutent qu'un seul chemin à la fois.
Les services distribués, protocoles de verrouillage, flux de paiement et moteurs fiscaux échouent lors d'entrelacements multi-étapes rares ignorés par les tests unitaires.
`tlc-rs` agit comme un simulateur de vol pré-code qui explore **des millions d'états atteignables et de cas limites en quelques secondes** sur un poste local, dans un harnais d'agent IA ou en CI.

| Partie prenante | Problème d'ingénierie quotidien | Comment `tlc-rs` le résout | Bénéfice pratique |
|---|---|---|---|
| **Ingénieurs Systèmes & Backend** | Les bogues de concurrence, tempêtes de réessais, événements désordonnés et cascades d'arrondis passent la revue de code et les tests unitaires. | Vérifie exhaustivement chaque transition d'état, invariant, interblocage et règle d'équité à partir d'un modèle `.tla` ou PlusCal concis de `40–150` lignes. | Détecte les bogues multi-étapes en millisecondes ou secondes en local avec **zéro installation Java/OpenJDK** et zéro réglage de tas `-Xmx`. |
| **Tech Leads & Architectes** | Les schémas d'architecture divergent du code, et les agents IA génèrent du code concurrent plausible contenant des conditions de concurrence cachées ou des branches mortes. | Conditionne l'implémentation à une preuve vérifiée par machine (`VALID_EXHAUSTIVE`, `dead_count=0`) et exporte des graphes visuels Mermaid `stateDiagram-v2` (`--tlcrs-mermaid`). | Valide et approuve les protocoles distribués et machines à états complexes appuyés par une preuve mathématique déterministe (`proof=yes`). |
| **Managers Projet & Ingénierie** | Les défauts tardifs de concurrence ou de facturation provoquent des cellules de crise de plusieurs semaines, des retours arrière d'urgence et des factures mémoire CI/cloud surdimensionnées. | Avance la détection des défauts d'architecture avant l'implémentation (*shift-left*) grâce à un binaire natif unique réduisant la RAM de `4.4x–29x`. | Prévient les régressions Sev-1 en production, sécurise les délais de livraison et réduit la taille des exécuteurs CI/cloud d'un facteur **`4x` à `8x`**. |

---

## 2. Intégration de `tlc-rs` dans le flux de livraison logiciel

Insérez `tlc-rs` comme boucle de vérification rapide entre la conception et la fusion d'une Pull Request :

```mermaid
flowchart LR
    S1["1. Conception & Pré-Code<br/>Modéliser les transitions (.tla / PlusCal)<br/>tlc-rs --tlcrs-sany (< 5 ms)"] --> S2["2. Preuve Pré-Implémentation<br/>BFS multicœur exhaustif + couverture<br/>tlc-rs -workers auto -coverage 1"]
    S2 -->|"exit=0, proof=yes, dead_count=0"| S4["4. Code, Revue PR & Porte CI<br/>Exporter le graphe Mermaid (--tlcrs-mermaid)<br/>Exécuter le binaire sans JVM en CI/CD"]
    S2 -->|"exit=11/12/13 (Bogue trouvé)"| S3["3. Contre-exemple vers Test<br/>Inspecter STEP_DELTA / HTML / trace.json<br/>Corriger la conception & ajouter un test"]
    S3 --> S2
```

1. **Étape 1 — Modéliser les règles avant d'écrire le code applicatif (`Conception`)** : Écrivez les variables d'état, transitions autorisées et invariants métier en TLA+ ou PlusCal, puis validez la syntaxe et les dépendances lecture/écriture en `< 5 ms` avec `tlc-rs --tlcrs-sany`.
2. **Étape 2 — Prouver exhaustivement la machine à états (`Porte Pré-Code`)** : Exécutez `tlc-rs -workers auto -coverage 1 --tlcrs-llm <Spec>.tla` pour explorer chaque entrelacement et confirmer `WHAT=VALID_EXHAUSTIVE`, `exit=0`, `proof=yes` et `dead_count=0` (zéro action inatteignable).
3. **Étape 3 — Convertir directement les contre-exemples en tests de non-régression (`Débogage`)** : Lorsque `tlc-rs` détecte un interblocage (`exit=11`), une violation d'invariant (`exit=12`) ou un livelock (`exit=13`), inspectez `--tlcrs-explain=human`, `--tlcrs-report-html` ou `--tlcrs-trace-json` (`tlcrs.trace.v1`) pour corriger le défaut et générer un test déterministe.
4. **Étape 4 — Joindre les diagrammes d'états aux PR et protéger la CI/CD (`Livraison`)** : Générez des diagrammes Mermaid natifs (`--tlcrs-mermaid` ou `--tlcrs-dump-mermaid`) pour les revues de conception et exécutez le binaire unique `tlc-rs` dans GitHub Actions ou GitLab CI sans installer OpenJDK (`150+ MiB`).

---

## 3. Utilisation de `tlc-rs` par chaque harnais de codage IA (Flux et Bénéfices)

`tlc-rs` intègre un serveur MCP STDIO natif (`--tlcrs-mcp`), une télémétrie compacte `ASD-STE100 5W2H` (`--tlcrs-llm`) et une skill à divulgation progressive sur 3 niveaux (`SKILL.md <= 45` lignes).
Les agents valident la concurrence et les machines à états métier **avant** de générer ou de refactoriser le code de production :

| Harnais IA | Installation en une commande | Utilisation pratique par le harnais | Bénéfice concret pour l'équipe |
|---|---|---|---|
| **Claude Code** | `/plugin marketplace add samuraisatoshi/tlc-rs` puis `/plugin install tlc-rs` *(ou `tlc-rs-plugin install claude`)* | Charge le routeur `SKILL.md` à la demande et appelle les outils MCP (`tlcrs_sany_check` après chaque édition, `tlcrs_pcal_translate` et `tlcrs_check_run`) en recevant des deltas `5W2H` `STEP_DELTA` et des traces Mermaid. | Bloque les conditions de concurrence hallucinées et les transitions invalides avant l'édition des fichiers applicatifs tout en réduisant les tokens de contexte d'environ **`~90%`**. |
| **Google Antigravity** | `tlc-rs-plugin install antigravity` *(ou `install.sh --host antigravity`)* | Installe les règles `~/.gemini/config/plugins/tlc-rs/`, la skill progressive `SKILL.md` et les outils MCP natifs, imposant la vérification de modèle avant de lancer des sous-agents parallèles. | Prouve les machines à états partagées, protocoles de verrous et invariants (`VALID_EXHAUSTIVE`, `dead_count=0`) avant de démarrer l'implémentation parallèle multi-agents. |
| **OpenCode** | `tlc-rs-plugin install opencode` + `tlc-rs --tlcrs-mcp-config opencode` | Exécute `~/.config/opencode/skills/tlc-rs/` et les outils MCP STDIO dans le terminal pour une pré-validation SANY en `< 5 ms`, des vérifications BFS multicœurs et des contre-exemples JSON `tlcrs.trace.v1`. | Offre des cycles éditer-vérifier sous les `10 ms` dans le terminal et transforme directement les traces JSON en tests unitaires sans quitter la session. |
| **Hermes** | `tlc-rs-plugin install hermes` | Installe `~/.hermes/plugins/tlc-rs/plugin.yaml` avec MCP confiné à l'espace de travail (`--tlcrs-mcp-root`), lance des vérifications asynchrones (`async_run: true`) et interroge la télémétrie en direct à `250 ms` via `tlcrs_runs_query` (`KEEP\|PAUSE\|STOP`) et `tlcrs_runs_control`. | Permet la vérification autonome en arrière-plan de modèles à plusieurs millions d'états avec plafonds stricts temps/RAM (`--tlcrs-max-*`) et pause/reprise par point de sauvegarde sans perte. |
| **Cursor** | `tlc-rs-plugin install cursor` *(ou importer `.cursor-plugin/plugin.json`)* | Connecte `~/.cursor/mcp.json` et `.cursor/skills/tlc-rs/` au chat de l'IDE et affiche des diagrammes d'états natifs `stateDiagram-v2` (`--tlcrs-mermaid`) à côté des différences de code. | Fournit aux ingénieurs et Tech Leads des diagrammes visuels de transitions et des traces minimales de bogues directement dans les revues de code de l'IDE. |
| **OpenAI Codex & Grok** | `tlc-rs-plugin install codex` / `tlc-rs-plugin install grok` | Attache des paquets de skills portables (`~/.codex/plugins/tlc-rs/`, `~/.grok/plugins/tlc-rs/`) et des définitions MCP STDIO confinées (`readonly` ou `full`). | Applique des portes déterministes `exit=0` + `proof=yes` dans les flux CLI isolés (*sandbox*) et les agents autonomes. |
| **CI/CD & Bots sur mesure** | `curl -fsSL .../install.sh \| sh` *(binaire unique, `0` plugin requis)* | Exécute `tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-trace-json=trace.json <Spec>.tla` ou `--tlcrs-mcp-mode readonly`. | Bloque les régressions de protocoles et de règles métier sur chaque Pull Request en quelques secondes sans alourdir les conteneurs avec une JVM. |

### Boucle typique de vérification agentique (`Claude Code` / `Antigravity` / `OpenCode` / `Hermes`)

1. **Rédiger ou mettre à jour la spécification** : L'agent traduit les exigences (par exemple un règlement de commande, un bail distribué ou une machine fiscale) en `<Spec>.tla` et `<Spec>.cfg`.
2. **Pré-validation statique sous `5 ms` (`tlcrs_sany_check`)** : L'agent valide la syntaxe, les types/niveaux, les liaisons `.cfg` ainsi que `ACTION_READS` / `ACTION_WRITES` / `INDEPENDENT_PAIRS` avant de consommer du CPU pour l'exploration d'états.
3. **Vérification exhaustive multicœur (`tlcrs_check_run`)** : L'agent lance un parcours BFS multicœur (`workers: "auto"`, `coverage: true`, `max_time: "60s"`). Sur les longs modèles, **Hermes** ou **Antigravity** active `async_run: true` et suit la progression en direct via `tlcrs_runs_query`.
4. **Porte de preuve ou réparation automatisée** : Si `exit=12`, l'agent lit la trace minimale `STEP_DELTA` (`~15` lignes au lieu de mégaoctets de journaux TLC bruts), corrige la garde de transition, revérifie jusqu'à `WHAT=VALID_EXHAUSTIVE` et `dead_count=0`, puis écrit le code de production.

---

## 4. Installation rapide (`CLI autonome` + `Plugins optionnels pour harnais IA`)

```sh
# 1. Homebrew Tap (macOS et Linux — CLI autonome et modules complémentaires IA optionnels)
brew tap samuraisatoshi/tap
brew install tlc-rs                                                            # CLI classique autonome seul
brew install tlc-rs-addons && tlc-rs-plugin install claude antigravity hermes  # ou : opencode, codex, grok, cursor, all

# 2. Installateur distant en une ligne vérifié par SHA-256 (Linux / macOS)
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh -s -- --host claude,antigravity,opencode,hermes

# 3. Marketplace natif Claude Code (dans Claude Code, 0 script shell)
#    /plugin marketplace add samuraisatoshi/tlc-rs
#    /plugin install tlc-rs
```

Téléchargez sinon une archive de version et vérifiez manuellement `SHA256SUMS.txt` depuis [**GitHub Releases**](https://github.com/samuraisatoshi/tlc-rs/releases/latest) (voir [`wiki/01-Install-tlc-rs.md`](wiki/01-Install-tlc-rs.md)) :

```sh
TAG="v0.5.0"
TARGET="x86_64-unknown-linux-gnu"   # ou aarch64-apple-darwin, x86_64-apple-darwin, aarch64-unknown-linux-gnu
curl -fsSLO "https://github.com/samuraisatoshi/tlc-rs/releases/download/${TAG}/tlc-rs-${TAG}-${TARGET}.tar.gz"
curl -fsSLO "https://github.com/samuraisatoshi/tlc-rs/releases/download/${TAG}/SHA256SUMS.txt"
grep "tlc-rs-${TAG}-${TARGET}.tar.gz" SHA256SUMS.txt | shasum -a 256 -c -
tar -xzf "tlc-rs-${TAG}-${TARGET}.tar.gz"
install -m 0755 "tlc-rs-${TAG}-${TARGET}/tlc-rs" ~/.local/bin/tlc-rs
```

---

## 5. Benchmarks de production et impact infrastructure (`tlc-rs` face à Java `TLC 2.19`)

Tous les benchmarks comparent directement `tlc-rs` à la référence amont épinglée Java TLC 2.19 (`tla2tools.jar v1.7.4`, commit `5a47802`) sur des fichiers `.tla` et `.cfg` identiques avec une parité d'états et de verdicts `100%` `BYTE-EXACT` :

| Charge et domaine d'ingénierie | États atteignables (`gén.` / `dist.`) | `tlc-rs` (Rust) | Java `tla2tools.jar` (`TLC 2.19`) | Gain d'ingénierie mesuré |
|---|---:|---:|---:|---|
| **`DieHard`** (Boucle interactive éditer-vérifier du développeur) | `613 / 252` | **`0.065 s`** | `0.702 s` | **`10.8x` plus rapide** (`0` démarrage à froid JVM ; `< 5 ms` `--tlcrs-sany`) |
| **`SapPricingBr2027_Liveness`** (Preuve temporelle de règlement à `5` `WF_vars`) | `15,840 / 10,800` | **`0.385 s`** | `8.936 s` | **`23.20x` plus rapide** sur le tableau temporel + recherche SCC de Tarjan |
| **`MCFlashWithMutexLive`** (Protocole de cohérence de cache, `12` branches temporelles) | `30,196 / 8,096` | **`0.470 s`** (`228 MiB`) | `6.020 s` (`2,221 MiB`) | **`12.81x` plus rapide** · **`9.76x` moins de RAM** |
| **`MCLamportMutex`** (BFS d'exclusion mutuelle distribuée sur `8` workers) | `2,729,079 / 724,274` | **`2.05 s`** (`129 MiB`) | `3.84 s` (`167 MiB`) | **`1.87x` plus rapide** (`98.8%` d'efficacité de cycles sur `8` cœurs) |
| **`K2_MultiQuant3Vars_7`** (`\A` à `3` variables + `EXCEPT` à `2` niveaux, `4`W) | `4,751,276 / 726,206` | **`3.94 s`** (`264 MiB`) | `14.36 s` (`2,949 MiB`) | **`3.64x` plus rapide** · **`11.17x` moins de RAM** |
| **`K4_LetAndParamOps`** (DAG `LET` + opérateurs à `3` param. + prop. d'action, `4`W) | `14,799,937 / 1,946,784` | **`4.22 s`** (`273 MiB`) | `11.87 s` (`3,095 MiB`) | **`2.81x` plus rapide** · **`11.34x` moins de RAM** |
| **`SapPricingBr27UfStCnae`** (`27x27` États brésiliens, `3` CNAE, `ICMS-ST`, `14` inv, `4`W) | `8,964,432 / 6,186,240` | **`22.00 s`** (`848 MiB`) | `48.79 s` (`3,721 MiB`) | **`2.22x` plus rapide** · **`4.39x` moins de RAM** |
| **`WideFrontierProf`** (`10` invariants + `2` prop. d'action + `SYMMETRY`, `4`W) | `62,180,033 / 8,476,800` | **`30.22 s`** (`503 MiB`) | `90.97 s` (`3,234 MiB`) | **`3.01x` plus rapide** · **`6.43x` moins de RAM** |

### Modèles décisifs Slow-17 (`v0.3.0`, Apple M5, `4` workers, une exécution par modèle)

Les `17` modèles Slow-17 de `tlaplus/Examples` correspondent à `jar v1.7.4` sur `gen`, `dist` et le code de sortie. Le tableau liste les trois modèles décisifs.

| Modèle | États (`gen` / `dist`) | `tlc-rs v0.3.0` | `jar v1.7.4` | `jar v1.8.0` | RSS maximal (`tlc-rs` / `jar v1.7.4`) |
|---|---:|---:|---:|---:|---:|
| `ElevatorSafetyMedium` | `120,792,180 / 17,997,111` | **`98.64 s`** | `105.00 s` | `104.19 s` | `998 / 4,239 MiB` |
| `MCKVSSafetyMedium` | `365,609,473 / 17,220,672` | **`99.05 s`** | `141.12 s` | `156.63 s` | `1,045 / 4,028 MiB` |
| `ElevatorSafetyLarge` | `545,537,067 / 59,007,145` | **`298.00 s`** | `332.24 s` | `332.84 s` | `3,894 / 5,682 MiB` |

### Impact sur l'infrastructure Cloud et CI (Audit Xeon `x86_64` à `2` vCPU)

| Métrique d'infrastructure | `tlc-rs` face à `tla2tools.jar` (`v1.7.4`) | Impact opérationnel et financier |
|---|---|---|
| **Densité RSS crête** | **`134.8 – 168.1 B / état`** contre `622.3 – 1,408.4 B / état` | Réduit l'empreinte mémoire des conteneurs et VM de **`4.61x` à `28.96x`** |
| **Mémoire de frontière bornée (`SlabQueue`)** | **Plafond RAM de `256 MiB`** avec débordement disque binaire recyclé + `PagedTraceLog` de `14 B` | Vérifie des espaces de `10M–60M+` états dans **`< 1 GiB` de RAM** sans `OutOfMemoryError` |
| **Facturation mémoire-temps (`GiB·s`)** | **`1.08 GiB·s`** contre `12.57 GiB·s` (`UploadPipeline`, `3.01M` transitions) | Réduit le coût CI/conteneurs facturé à la RAM (`Fargate` / `K8s`) de **`4.66x` à `75.80x`** |
| **Dimensionnement Cloud (`10M–50M` états)** | VM de calcul **`2 – 16 GiB`** (`c7i`) contre VM mémoire **`16 – 128 GiB`** (`r7i`) | Réduit la gamme d'instances cloud de **`4x` à `8x`** avec `100%` de la précision `TLC 2.19` |

---

## 6. Compatibilité directe avec `TLC 2.19` et points clés d'architecture

`tlc-rs` accepte les options standard de `tlc2.TLC` (`-config`, `-workers`, `-dfid`, `-simulate`, `-deadlock`, `-continue`, `-coverage`, `-checkpoint`, `-recover`, `-dump`, `-fp`, `-seed`) et toutes les directives `.cfg` (`INIT`/`NEXT`, `SPECIFICATION`, `CONSTANT =`, `CONSTANT <-`, Model Values, `SYMMETRY`, `VIEW`, `CONSTRAINT`, `ACTION_CONSTRAINT`, `INVARIANT`, `PROPERTY`, `CHECK_DEADLOCK`, `ASSUME`).

| Sous-système | Java `tla2tools.jar` (`v1.7.4`) | Architecture native de `tlc-rs` | Référence |
|---|---|---|---|
| **Runtime et chaîne logicielle** | Requiert OpenJDK (`150+ MiB` de JRE) | Binaire natif AOT unique (`0` crate Rust tiers, `0` JVM) | [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md) |
| **Représentation des valeurs** | Objets Java polymorphes `Value` alloués sur le tas | **`enum Value` de `16 B`** (niche `Option<Value>` de `16 B`) ; `Bool`, `Int`, `Str(Tok)`, `Interval`, `ModelValue` (`8 B`) utilisent `0 B` sur le tas | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **Évaluateur critique et IR** | Nœuds `ActionItemList`, `ContextEnumerator` et `ValueExcept` sur le tas | Masque binaire (`u64` bitmask) positionnel `assigned_mask`, cache DAG `LET` à double masque `u64`, `BitSet64`, inlining `StateIr` & `compiled::Ir`, `NextActs<'a>` sur la pile (`40 B`), `EXCEPT` à 1/2 niveaux | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **BFS multicœur et stockage** | `FPSet` et files partagés sous verrous JVM et GC | **`1,024` shards sans verrou `AtomicFpShard`** (`fp >> 54`), `SlabQueue` binaire de `256 MiB` avec débordement disque, `PagedTraceLog` (`14 B`/entrée), `Tool`/`Action` dédiés par worker | [`CPU-SCALING-CAMPAIGN.md`](obsidian-vault/03-Performance/CPU-SCALING-CAMPAIGN.md) |
| **Expérience développeur et agents** | Journaux texte non structurés en console | Options `--tlcrs-llm` (`5W2H` + `STEP_DELTA`), `--tlcrs-trace-json` (`tlcrs.trace.v1`), `--tlcrs-mermaid`, `--tlcrs-action-params`, `--tlcrs-explain`, `--tlcrs-report-html`, `--tlcrs-runs` et `--tlcrs-mcp` | [`04-Quick-Guide.md`](wiki/04-Quick-Guide.md) |

### Parité différentielle face à Java TLC 2.19 (`12 / 12` règles + `22 / 22` profils vitrines au vert)

| Règle / Suite | Résultat mesuré | Périmètre de vérification |
|---|---|---|
| `check-check` | **`267 / 267`** | Totaux d'états BFS de sûreté, profondeurs et contre-exemples |
| `eval-check` | **`297 / 297`** (`1` exclu) | Évaluateur BFS borné (`1,000` états) et ordre des successeurs |
| `cli-check` | **`295 / 295`**, décisions **`294 / 294`**, dirigés **`87 / 0`** | Options CLI du processus, stdout/stderr et codes de sortie |
| `liveness-check` | **`104 / 104`** exécutions à `-fp 0,3,12,46` (`1` spec et `4` paires spec/fp exclues) | Propriétés temporelles, équité `WF`/`SF` et traces en lasso |
| `pcal-*` (`5` règles) | **`89/89`**, **`93/93`**, **`89/89`**, **`88/88`**, **`10/10`** | AST de l'analyseur PlusCal, `-reportLabels`, TLA+ généré et CRC-32 SANY |
| `help-check` / `limits-check` | **`285 / 285`** · **`18 / 18`** (`0` diff) | Rubriques `--help-llm` scellées par SHA-256 et limites mémoire/temps/sortie/disque/signaux |
| `robust-check` | **`699`** cas (**`671`** égaux, **`0`** diff, `0` panique) | `29` recettes d'entrées malformées plus `18` exécutions concurrentes |
| `bench-check` & `examples/verify-oracle.sh` | **`139 / 139`** `Examples` · **`22 / 22`** `BYTE-EXACT` | Spécifications communautaires `tlaplus/Examples` (`Paxos`, `Raft`, `EWD998`) et `9` scénarios développeurs |

Consultez [`DECLARED-LIMITS.md`](obsidian-vault/02-Verification/DECLARED-LIMITS.md) pour la liste complète des exclusions déclarées et des options refusées avec le code `2`.

---

## 7. Carte de la documentation (`wiki/`, `examples/` et `obsidian-vault/`)

Toute la documentation technique respecte la norme **ASD-STE100** :

- **Wiki officiel (Éditions Humaine + LLM par chapitre)** : [`wiki/Home.md`](wiki/Home.md) · [`wiki/Home-LLM.md`](wiki/Home-LLM.md)
- **Installer les modules et plugins par harnais IA (`Claude`, `Antigravity`, `OpenCode`, `Hermes`, `Cursor`, `Codex`, `Grok`)** : [`wiki/02-Install-Addons-By-Harness.md`](wiki/02-Install-Addons-By-Harness.md)
- **Guide rapide, télémétrie `5W2H`, Mermaid natif et outils MCP** : [`wiki/04-Quick-Guide.md`](wiki/04-Quick-Guide.md)
- **Parité Java TLC 2.19 et benchmarks de vérification de modèles TLA+** : [`wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md`](wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md)
- **Exemples guidés pour développeurs (`9` cas réels, aucun doctorat en méthodes formelles requis)** : [`wiki/07-Guided-Samples-For-Developers.md`](wiki/07-Guided-Samples-For-Developers.md) · [`examples/README.md`](examples/README.md) ([PT-BR](examples/README.pt-BR.md) · [ES](examples/README.es.md) · [FR](examples/README.fr.md))
- **Architecture approfondie, référence CLI, posture de sécurité et registres de passage à l'échelle** : [`obsidian-vault/README.md`](obsidian-vault/README.md) · [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) · [`CLI-REFERENCE.md`](obsidian-vault/01-Architecture/CLI-REFERENCE.md) · [`INFRASTRUCTURE-IMPACT.md`](obsidian-vault/03-Performance/INFRASTRUCTURE-IMPACT.md) · [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md)

---

## 8. Compiler, tester et vérifier depuis les sources

Exécutez ces `4` commandes avant tout envoi (`push`) :

```sh
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Exécutez `tlc-rs` depuis `target/release/tlc-rs` :

```sh
target/release/tlc-rs -config MySpec.cfg MySpec.tla
target/release/tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-mermaid=statechart.mmd -config MySpec.cfg MySpec.tla
```

Exécutez les règles CI de niveau 1 sans Java ni `.refs/` (à partir des dossiers versionnés `corpus/` et `golden/`) :

```sh
cargo run --release -q -p xtask -- pcal-port --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-labels --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-ast-raw --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-gen --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-crc --corpus corpus/pcal-examples
cargo run --release -q -p xtask -- help-check --binary target/release/tlc-rs --work /tmp/tlcrs-help
```

Récupérez `.refs/` et lancez l'ensemble du corpus ainsi que les règles face à la référence Java TLC en direct :

```sh
cargo xtask fetch-oracle
cargo xtask doctor
./examples/verify-oracle.sh
cargo run --release -q -p xtask -- check-check
cargo run --release -q -p xtask -- eval-check
cargo run --release -q -p xtask -- cli-check --binary target/release/tlc-rs --work /tmp/tlcrs-cli
cargo run --release -q -p xtask -- liveness-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --work /tmp/tlcrs-live
cargo run --release -q -p xtask -- limits-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs
cargo run --release -q -p xtask -- robust-check --jar .refs/tla2tools.jar --binary target/release/tlc-rs --specs 27 --concurrent-specs 18 --work /tmp/tlcrs-robust
```

### Crates de l'espace de travail (`11` crates, `0` dépendance externe)

| Crate | Rôle |
|---|---|
| `tla-intern` | Attribue des identifiants séquentiels d'internement `Tok` à l'échelle du processus |
| `tla-msg` | Stocke les codes `EC`, les modèles de messages `MP` et les paramètres de limites |
| `tla-syntax` | Découpe en lexèmes et analyse syntaxiquement les modules TLA+ et les fichiers `.cfg` |
| `tla-pcal` | Analyse, valide, renomme, traduit et calcule les sommes de contrôle PlusCal |
| `tla-sema` | Construit les graphes sémantiques, résout `INSTANCE` et vérifie les niveaux |
| `tla-value` | Implémente `Value` sur `16 B`, `SharedList<T>`, `Fp64` et le formatage d'affichage |
| `tla-eval` | Compile `StateIr` / `compiled::Ir` avec masques binaires `u64` (`u64` bitmasks) et évalue états, actions et `ENABLED` |
| `tla-check` | Exécute le BFS séquentiel, le BFS multi-workers `SlabQueue` / `FpSet` à `1,024` shards, le DFID et la vivacité temporelle |
| `tla-seal` | Vérifie les sceaux d'intégrité SHA-256 du texte d'aide LLM embarqué |
| `tla-cli` | Expose l'interface CLI `tlc-rs`, les outils `--tlcrs-*` (pré-validation, Mermaid, télémétrie) et le serveur MCP STDIO |
| `xtask` | Exécute les extractions de référence Java TLC, les vérifications de corpus et les `12` règles de parité |

---

## 9. Gouvernance du dépôt, licence et attributions

**Júlio Fábio Chagas (`samuraisatoshi`)** gouverne `tlc-rs` selon une gouvernance de branches open source ([`wiki/05-Release-Governance.md`](wiki/05-Release-Governance.md) · [`CONTRIBUTING.md`](CONTRIBUTING.md)) :

- **Train protégé `main` & `next`** : Les Pull Requests courantes de fonctionnalités et de correctifs ciblent `next` (ou `rc/vX.Y.Z` en stabilisation), requièrent l'approbation [`CODEOWNERS`](.github/CODEOWNERS) (`@samuraisatoshi`), passent toutes les portes CI et de parité Java TLC, et sont promues vers `main` protégé (ne faites pas de `force-push`).
- **Divulgation responsable des vulnérabilités** : Signalez en privé tout défaut de sûreté mémoire ou de justesse de vérification conformément à [`SECURITY.md`](SECURITY.md).
- **Contributeurs** : Consultez [`CONTRIBUTORS.md`](CONTRIBUTORS.md). Merci à **Staszek Paśko ([`@p88h`](https://github.com/p88h))** et **`@BeLazy167`** pour leurs contributions et signalements sur `v0.5.0`.
- **Notes de version et Benchmarks (`v0.5.0`)** : Voir [`obsidian-vault/04-Operations/RELEASE-NOTES-v0.5.0.md`](obsidian-vault/04-Operations/RELEASE-NOTES-v0.5.0.md) et [`obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md`](obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md). Les versions incluent `tlc-rs` et `tlc-rs-jit`.

`tlc-rs` utilise la **licence MIT** — voir [`LICENSE`](LICENSE) et [`NOTICE`](NOTICE) :

- **Implémentation et refonte en Rust (`tlc-rs`)** : Copyright (c) 2026 **Júlio Fábio Chagas ([`samuraisatoshi`](https://github.com/samuraisatoshi))**.
- **TLA+ Tools en amont (`v1.7.4`, `5a47802`)** : Copyright (c) 2003 **Compaq** ; 2003, 2017 **Microsoft** ; 2019 **Microsoft Research** (**Leslie Lamport**, **Yuan Yu**, **Markus Alexander Kuppe** et les contributeurs de [**TLA+ Tools**](https://github.com/tlaplus/tlaplus)).

Les travaux dérivés doivent conserver les avis de droit d'auteur et d'attribution tant pour **Júlio Fábio Chagas (`samuraisatoshi`)** que pour **TLA+ Tools**.
`xtask fetch-oracle` télécharge `tla2tools.jar` uniquement comme binaire externe de référence Java TLC ; ce dépôt ne le redistribue pas.
