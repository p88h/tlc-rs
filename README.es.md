# tlc-rs (`tla-rs`)

Idiomas: [EN-US](README.md) | [PT-BR](README.pt-BR.md) | **ES** | [FR](README.fr.md)

`tlc-rs` es un verificador formal autónomo de máquinas de estados sin JVM para **TLA+** y **PlusCal**, escrito en Rust (`0` crates externos).
Los equipos de ingeniería y los agentes de IA usan `tlc-rs` para detectar condiciones de carrera, interbloqueos (*deadlocks*), *livelocks*, protocolos con *split-brain* y fallos combinatorios en reglas de negocio **antes de escribir o fusionar código de producción**.
`tlc-rs` mantiene **paridad byte por byte** con [**Java TLC 2.19** (`tla2tools.jar v1.7.4`, commit `5a47802`)](https://github.com/tlaplus/tlaplus), ejecutándose **`2.2x` a `23.2x` más rápido** y consumiendo **`4.4x` a `29x` menos RAM**.

---

## 1. Por qué los equipos de ingeniería usan `tlc-rs`

Las pruebas unitarias y de integración ejecutan una sola ruta a la vez.
Los servicios distribuidos, protocolos de bloqueo, flujos de pago y motores tributarios fallan en intercalaciones raras de múltiples pasos que las pruebas unitarias no cubren.
`tlc-rs` actúa como un simulador de vuelo previo al código que explora **millones de estados alcanzables y casos borde en segundos** en el portátil del desarrollador, dentro de un arnés de IA o en CI.

| Rol | Problema diario de ingeniería | Cómo lo resuelve `tlc-rs` | Beneficio práctico |
|---|---|---|---|
| **Ingenieros de Sistemas y Backend** | Fallos de concurrencia, tormentas de reintentos, eventos fuera de orden y cascadas de redondeo pasan la revisión de código y las pruebas unitarias. | Verifica exhaustivamente cada transición de estado, invariante, interbloqueo y regla de justicia a partir de un modelo `.tla` o PlusCal de `40–150` líneas. | Detecta errores multipaso en milisegundos o segundos localmente **sin instalar Java/OpenJDK** y sin ajustar heap `-Xmx`. |
| **Tech Leads y Arquitectos** | Los diagramas de arquitectura divergen del código y los agentes de IA generan código concurrente plausible con condiciones de carrera o ramas muertas. | Condiciona la implementación a una prueba verificada por máquina (`VALID_EXHAUSTIVE`, `dead_count=0`) y exporta diagramas visuales Mermaid `stateDiagram-v2` (`--tlcrs-mermaid`). | Revisa y aprueba protocolos distribuidos y máquinas de estados complejas respaldados por prueba matemática determinista (`proof=yes`). |
| **Gerentes de Proyecto e Ingeniería** | Los defectos tardíos de concurrencia o facturación provocan salas de crisis de varias semanas, reversiones de emergencia y costos elevados de RAM en CI/nube. | Adelanta el descubrimiento de defectos arquitectónicos antes de implementar (*shift-left*) con un único binario nativo que reduce la RAM `4.4x–29x`. | Previene regresiones Sev-1 en producción, protege los plazos de entrega y reduce el tamaño de los ejecutores en CI/nube entre **`4x` y `8x`**. |

---

## 2. Cómo se integra `tlc-rs` en el flujo de entrega de ingeniería

Inserte `tlc-rs` como un ciclo rápido de verificación entre el diseño y la fusión del *pull request*:

```mermaid
flowchart LR
    S1["1. Diseño y Pre-Código<br/>Modelar transiciones (.tla / PlusCal)<br/>tlc-rs --tlcrs-sany (< 5 ms)"] --> S2["2. Prueba Pre-Implementación<br/>BFS exhaustivo multinúcleo + cobertura<br/>tlc-rs -workers auto -coverage 1"]
    S2 -->|"exit=0, proof=yes, dead_count=0"| S4["4. Código, Revisión PR y Gate CI<br/>Exportar diagrama Mermaid (--tlcrs-mermaid)<br/>Ejecutar binario sin JVM en CI/CD"]
    S2 -->|"exit=11/12/13 (Fallo detectado)"| S3["3. Contraejemplo a Prueba<br/>Inspeccionar STEP_DELTA / HTML / trace.json<br/>Corregir diseño y añadir test de regresión"]
    S3 --> S2
```

1. **Etapa 1 — Modele las reglas antes de escribir código de aplicación (`Diseño`)**: Escriba variables de estado, transiciones permitidas e invariantes de negocio en TLA+ o PlusCal, y valide la sintaxis y dependencias de lectura/escritura en `< 5 ms` con `tlc-rs --tlcrs-sany`.
2. **Etapa 2 — Pruebe la máquina de estados de forma exhaustiva (`Compuerta Pre-Código`)**: Ejecute `tlc-rs -workers auto -coverage 1 --tlcrs-llm <Spec>.tla` para explorar cada intercalación y confirmar `WHAT=VALID_EXHAUSTIVE`, `exit=0`, `proof=yes` y `dead_count=0` (cero acciones inalcanzables).
3. **Etapa 3 — Convierta los contraejemplos directamente en pruebas de regresión (`Depuración`)**: Cuando `tlc-rs` detecte un interbloqueo (`exit=11`), fallo de invariante (`exit=12`) o *livelock* (`exit=13`), inspeccione `--tlcrs-explain=human`, `--tlcrs-report-html` o `--tlcrs-trace-json` (`tlcrs.trace.v1`) para corregir el fallo y generar una prueba determinista.
4. **Etapa 4 — Adjunte diagramas de estados a los PR y proteja CI/CD (`Entrega`)**: Genere diagramas nativos Mermaid (`--tlcrs-mermaid` o `--tlcrs-dump-mermaid`) para revisiones de diseño y ejecute el binario único `tlc-rs` en GitHub Actions o GitLab CI sin instalar OpenJDK (`150+ MiB`).

---

## 3. Cómo usa `tlc-rs` cada arnés de programación con IA (Flujo y beneficios)

`tlc-rs` incorpora un servidor MCP STDIO nativo (`--tlcrs-mcp`), telemetría compacta en tokens `ASD-STE100 5W2H` (`--tlcrs-llm`) y una *skill* de divulgación progresiva en 3 niveles (`SKILL.md <= 45` líneas).
Los agentes validan la concurrencia y las máquinas de estados de negocio **antes** de generar o refactorizar código de producción:

| Arnés de IA | Configuración en un comando | Cómo usa `tlc-rs` en la práctica | Beneficio concreto para el equipo |
|---|---|---|---|
| **Claude Code** | `/plugin marketplace add samuraisatoshi/tlc-rs` y luego `/plugin install tlc-rs` *(o `tlc-rs-plugin install claude`)* | Carga el enrutador diferido `SKILL.md` e invoca herramientas MCP (`tlcrs_sany_check` tras cada edición, `tlcrs_pcal_translate` y `tlcrs_check_run`), recibiendo diferencias `5W2H` `STEP_DELTA` y trazas Mermaid. | Detiene condiciones de carrera alucinadas y transiciones inválidas antes de editar archivos de aplicación, reduciendo los tokens de verificación en **`~90%`**. |
| **Google Antigravity** | `tlc-rs-plugin install antigravity` *(o `install.sh --host antigravity`)* | Instala las reglas en `~/.gemini/config/plugins/tlc-rs/`, el `SKILL.md` progresivo y las herramientas MCP nativas, exigiendo verificación previa al código antes de lanzar subagentes paralelos. | Demuestra máquinas de estados compartidas, protocolos de bloqueo e invariantes (`VALID_EXHAUSTIVE`, `dead_count=0`) antes de iniciar la implementación paralela multiagente. |
| **OpenCode** | `tlc-rs-plugin install opencode` + `tlc-rs --tlcrs-mcp-config opencode` | Ejecuta `~/.config/opencode/skills/tlc-rs/` y herramientas MCP STDIO en sesiones de terminal para validación previa SANY en `< 5 ms`, búsquedas BFS multinúcleo y contraejemplos JSON `tlcrs.trace.v1`. | Ofrece ciclos editar-verificar en terminal inferiores a `10 ms` y convierte trazas JSON de contraejemplos en pruebas unitarias sin salir de la terminal. |
| **Hermes** | `tlc-rs-plugin install hermes` | Instala `~/.hermes/plugins/tlc-rs/plugin.yaml` con MCP confinado al workspace (`--tlcrs-mcp-root`), lanzando ejecuciones asíncronas (`async_run: true`) y consultando telemetría cada `250 ms` vía `tlcrs_runs_query` (`KEEP\|PAUSE\|STOP`) y `tlcrs_runs_control`. | Permite verificación autónoma segura en segundo plano sobre especificaciones de millones de estados con topes estrictos de tiempo/RAM (`--tlcrs-max-*`) y pausa/reanudación sin pérdida. |
| **Cursor** | `tlc-rs-plugin install cursor` *(o importe `.cursor-plugin/plugin.json`)* | Conecta `~/.cursor/mcp.json` y `.cursor/skills/tlc-rs/` al chat del IDE y renderiza diagramas nativos `stateDiagram-v2` (`--tlcrs-mermaid`) junto a los *diffs* de código. | Entrega a ingenieros y Tech Leads diagramas visuales de transición de estados y trazas mínimas de fallos directamente en la revisión dentro del IDE. |
| **OpenAI Codex & Grok** | `tlc-rs-plugin install codex` / `tlc-rs-plugin install grok` | Conecta paquetes portables de *skills* (`~/.codex/plugins/tlc-rs/`, `~/.grok/plugins/tlc-rs/`) y definiciones MCP STDIO confinadas (`readonly` o `full`). | Impone compuertas deterministas de verificación `exit=0` + `proof=yes` en flujos de CLI aislados y agentes autónomos. |
| **CI/CD y Bots Propios** | `curl -fsSL .../install.sh \| sh` *(binario único, `0` plugins requeridos)* | Ejecuta `tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-trace-json=trace.json <Spec>.tla` o `--tlcrs-mcp-mode readonly`. | Bloquea regresiones de protocolos y reglas de negocio en cada *pull request* en segundos, sin sobrecarga de contenedores JVM. |

### Ciclo típico de verificación con agentes (`Claude Code` / `Antigravity` / `OpenCode` / `Hermes`)

1. **Crear o actualizar la especificación**: El agente traduce los requisitos (por ejemplo, liquidación de pedidos, *lease* distribuido o máquina de estados tributaria) a `<Spec>.tla` y `<Spec>.cfg`.
2. **Validación estática en menos de `5 ms` (`tlcrs_sany_check`)**: El agente valida sintaxis, tipos/niveles, enlaces `.cfg` y `ACTION_READS` / `ACTION_WRITES` / `INDEPENDENT_PAIRS` antes de consumir CPU en la búsqueda de estados.
3. **Verificación exhaustiva multinúcleo (`tlcrs_check_run`)**: El agente ejecuta BFS multinúcleo (`workers: "auto"`, `coverage: true`, `max_time: "60s"`). En ejecuciones largas, **Hermes** o **Antigravity** activa `async_run: true` y supervisa el progreso en vivo mediante `tlcrs_runs_query`.
4. **Compuerta de prueba o reparación automatizada**: Si ocurre `exit=12`, el agente lee la traza mínima `STEP_DELTA` (`~15` líneas en lugar de megabytes de salida cruda de TLC), corrige la guarda de transición, vuelve a verificar hasta lograr `WHAT=VALID_EXHAUSTIVE` y `dead_count=0`, y solo entonces escribe código de producción.

---

## 4. Instalación rápida (`CLI autónoma` + `Plugins opcionales para arneses`)

```sh
# 1. Homebrew Tap (macOS y Linux — CLI autónoma y complementos opcionales para arneses de IA)
brew tap samuraisatoshi/tap
brew install tlc-rs                                                            # solo CLI clásica autónoma
brew install tlc-rs-addons && tlc-rs-plugin install claude antigravity hermes  # o: opencode, codex, grok, cursor, all

# 2. Instalador remoto en una línea con verificación SHA-256 (Linux / macOS)
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh -s -- --host claude,antigravity,opencode,hermes

# 3. Marketplace nativo de Claude Code (dentro de Claude Code, 0 scripts de shell)
#    /plugin marketplace add samuraisatoshi/tlc-rs
#    /plugin install tlc-rs
```

O descargue un paquete de lanzamiento y verifique `SHA256SUMS.txt` manualmente desde [**GitHub Releases**](https://github.com/samuraisatoshi/tlc-rs/releases/latest) (consulte [`wiki/01-Install-tlc-rs.md`](wiki/01-Install-tlc-rs.md)):

```sh
TAG="v0.5.0"
TARGET="x86_64-unknown-linux-gnu"   # o aarch64-apple-darwin, x86_64-apple-darwin, aarch64-unknown-linux-gnu
curl -fsSLO "https://github.com/samuraisatoshi/tlc-rs/releases/download/${TAG}/tlc-rs-${TAG}-${TARGET}.tar.gz"
curl -fsSLO "https://github.com/samuraisatoshi/tlc-rs/releases/download/${TAG}/SHA256SUMS.txt"
grep "tlc-rs-${TAG}-${TARGET}.tar.gz" SHA256SUMS.txt | shasum -a 256 -c -
tar -xzf "tlc-rs-${TAG}-${TARGET}.tar.gz"
install -m 0755 "tlc-rs-${TAG}-${TARGET}/tlc-rs" ~/.local/bin/tlc-rs
```

---

## 5. Benchmarks de producción e impacto en infraestructura (`tlc-rs` vs Java `TLC 2.19`)

Todos los benchmarks comparan `tlc-rs` directamente frente a la referencia fijada Java TLC 2.19 (`tla2tools.jar v1.7.4`, commit `5a47802`) con entradas `.tla` y `.cfg` idénticas y paridad `100%` `BYTE-EXACT` de estados y veredictos:

| Carga de trabajo y dominio de ingeniería | Estados alcanzables (`gen` / `dist`) | `tlc-rs` (Rust) | Java `tla2tools.jar` (`TLC 2.19`) | Ganancia medida en ingeniería |
|---|---:|---:|---:|---|
| **`DieHard`** (Ciclo interactivo editar-verificar del desarrollador) | `613 / 252` | **`0.065 s`** | `0.702 s` | **`10.8x` más rápido** (`0` arranque en frío de JVM; `< 5 ms` `--tlcrs-sany`) |
| **`SapPricingBr2027_Liveness`** (Prueba temporal de liquidación con `5` `WF_vars`) | `15,840 / 10,800` | **`0.385 s`** | `8.936 s` | **`23.20x` más rápido** en tableau temporal + búsqueda SCC de Tarjan |
| **`MCFlashWithMutexLive`** (Protocolo de coherencia de caché, `12` ramas temporales) | `30,196 / 8,096` | **`0.470 s`** (`228 MiB`) | `6.020 s` (`2,221 MiB`) | **`12.81x` más rápido** · **`9.76x` menos RAM** |
| **`MCLamportMutex`** (BFS de exclusión mutua distribuida con `8` workers) | `2,729,079 / 724,274` | **`2.05 s`** (`129 MiB`) | `3.84 s` (`167 MiB`) | **`1.87x` más rápido** (`98.8%` de eficiencia de ciclos en `8` núcleos) |
| **`K2_MultiQuant3Vars_7`** (`\A` de `3` variables + `EXCEPT` de `2` niveles, `4`W) | `4,751,276 / 726,206` | **`3.94 s`** (`264 MiB`) | `14.36 s` (`2,949 MiB`) | **`3.64x` más rápido** · **`11.17x` menos RAM** |
| **`K4_LetAndParamOps`** (DAG `LET` + operadores de `3` parámetros + prop. de acción, `4`W) | `14,799,937 / 1,946,784` | **`4.22 s`** (`273 MiB`) | `11.87 s` (`3,095 MiB`) | **`2.81x` más rápido** · **`11.34x` menos RAM** |
| **`SapPricingBr27UfStCnae`** (`27x27` estados de Brasil, `3` CNAEs, `ICMS-ST`, `14` inv, `4`W) | `8,964,432 / 6,186,240` | **`22.00 s`** (`848 MiB`) | `48.79 s` (`3,721 MiB`) | **`2.22x` más rápido** · **`4.39x` menos RAM** |
| **`WideFrontierProf`** (`10` invariantes + `2` props. de acción + `SYMMETRY`, `4`W) | `62,180,033 / 8,476,800` | **`30.22 s`** (`503 MiB`) | `90.97 s` (`3,234 MiB`) | **`3.01x` más rápido** · **`6.43x` menos RAM** |

### Modelos decisivos Slow-17 (`v0.3.0`, Apple M5, `4` workers, una ejecución por modelo)

Los `17` modelos Slow-17 de `tlaplus/Examples` coinciden con `jar v1.7.4` en `gen`, `dist` y código de salida. La tabla lista los tres modelos decisivos.

| Modelo | Estados (`gen` / `dist`) | `tlc-rs v0.3.0` | `jar v1.7.4` | `jar v1.8.0` | RSS máximo (`tlc-rs` / `jar v1.7.4`) |
|---|---:|---:|---:|---:|---:|
| `ElevatorSafetyMedium` | `120,792,180 / 17,997,111` | **`98.64 s`** | `105.00 s` | `104.19 s` | `998 / 4,239 MiB` |
| `MCKVSSafetyMedium` | `365,609,473 / 17,220,672` | **`99.05 s`** | `141.12 s` | `156.63 s` | `1,045 / 4,028 MiB` |
| `ElevatorSafetyLarge` | `545,537,067 / 59,007,145` | **`298.00 s`** | `332.24 s` | `332.84 s` | `3,894 / 5,682 MiB` |

### Impacto en infraestructura Cloud y CI (Auditoría Xeon `x86_64` de `2` vCPU)

| Métrica de infraestructura | `tlc-rs` vs `tla2tools.jar` (`v1.7.4`) | Impacto operativo y de costos |
|---|---|---|
| **Densidad de RSS pico** | **`134.8 – 168.1 B / estado`** vs `622.3 – 1,408.4 B / estado` | Reduce la huella de memoria en contenedores y VMs entre **`4.61x` y `28.96x`** |
| **Memoria de frontera acotada (`SlabQueue`)** | **Tope de `256 MiB` de RAM** con volcado binario reciclado a disco + `PagedTraceLog` de `14 B` | Verifica espacios de `10M–60M+` estados en **`< 1 GiB` de RAM** sin `OutOfMemoryError` |
| **Facturación memoria-tiempo (`GiB·s`)** | **`1.08 GiB·s`** vs `12.57 GiB·s` (`UploadPipeline`, `3.01M` transiciones) | Reduce el costo de CI/contenedores facturados por RAM (`Fargate` / `K8s`) entre **`4.66x` y `75.80x`** |
| **Dimensionamiento de instancias Cloud (`10M–50M` estados)** | VMs de cómputo de **`2 – 16 GiB`** (`c7i`) vs VMs de memoria de **`16 – 128 GiB`** (`r7i`) | Reduce el nivel de infraestructura en la nube entre **`4x` y `8x`** con precisión `100%` `TLC 2.19` |

---

## 6. Compatibilidad directa con `TLC 2.19` y aspectos destacados de arquitectura

`tlc-rs` acepta los *flags* estándar de `tlc2.TLC` (`-config`, `-workers`, `-dfid`, `-simulate`, `-deadlock`, `-continue`, `-coverage`, `-checkpoint`, `-recover`, `-dump`, `-fp`, `-seed`) y todas las directivas `.cfg` (`INIT`/`NEXT`, `SPECIFICATION`, `CONSTANT =`, `CONSTANT <-`, Model Values, `SYMMETRY`, `VIEW`, `CONSTRAINT`, `ACTION_CONSTRAINT`, `INVARIANT`, `PROPERTY`, `CHECK_DEADLOCK`, `ASSUME`).

| Subsistema | Java `tla2tools.jar` (`v1.7.4`) | Arquitectura nativa de `tlc-rs` | Referencia |
|---|---|---|---|
| **Runtime y cadena de suministro** | Requiere OpenJDK (`150+ MiB` de JRE) | Binario único nativo AOT (`0` crates de terceros en Rust, `0` JVM) | [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md) |
| **Representación de valores** | Objetos polimórficos `Value` de Java alojados en el heap | **`enum Value` de `16 B`** (nicho `Option<Value>` de `16 B`); `Bool`, `Int`, `Str(Tok)`, `Interval` y `ModelValue` (`8 B`) usan `0 B` de heap | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **Evaluador de ruta crítica e IR** | Nodos `ActionItemList`, `ContextEnumerator` y `ValueExcept` en el heap | Bitmask `u64` posicional `assigned_mask`, caché DAG `LET` con doble máscara `u64`, `BitSet64`, *inlining* de operadores `StateIr` y `compiled::Ir`, `NextActs<'a>` en pila (`40 B`), `EXCEPT` de 1/2 niveles | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **BFS multinúcleo y almacenamiento** | `FPSet` y colas compartidas bajo bloqueos de JVM y GC | **`1,024` shards sin bloqueos `AtomicFpShard`** (`fp >> 54`), `SlabQueue` binaria de `256 MiB` con volcado a disco, `PagedTraceLog` (`14 B`/registro), copias `Tool`/`Action` descompartidas por worker | [`CPU-SCALING-CAMPAIGN.md`](obsidian-vault/03-Performance/CPU-SCALING-CAMPAIGN.md) |
| **Experiencia para agentes y desarrolladores** | Registros de texto no estructurados en consola | Opciones `--tlcrs-llm` (`5W2H` + `STEP_DELTA`), `--tlcrs-trace-json` (`tlcrs.trace.v1`), `--tlcrs-mermaid`, `--tlcrs-action-params`, `--tlcrs-explain`, `--tlcrs-report-html`, `--tlcrs-runs` y `--tlcrs-mcp` | [`04-Quick-Guide.md`](wiki/04-Quick-Guide.md) |

### Paridad diferencial frente a Java TLC 2.19 (`12 / 12` Rulers + `22 / 22` perfiles demostrativos en verde)

| Ruler / Suite | Resultado medido | Alcance de verificación |
|---|---|---|
| `check-check` | **`267 / 267`** | Totales de estados BFS de seguridad, profundidades y contraejemplos |
| `eval-check` | **`297 / 297`** (`1` excluido) | Evaluador BFS acotado (`1,000` estados) y orden de sucesores |
| `cli-check` | **`295 / 295`**, decisiones **`294 / 294`**, dirigidas **`87 / 0`** | Flags de CLI del proceso, stdout/stderr y códigos de salida |
| `liveness-check` | **`104 / 104`** ejecuciones en `-fp 0,3,12,46` (`1` spec y `4` pares spec/fp excluidos) | Propiedades temporales, justicia `WF`/`SF` y trazas en lazo (*lasso*) |
| `pcal-*` (`5` rulers) | **`89/89`**, **`93/93`**, **`89/89`**, **`88/88`**, **`10/10`** | AST del parser PlusCal, `-reportLabels`, TLA+ generado y CRC-32 de SANY |
| `help-check` / `limits-check` | **`285 / 285`** · **`18 / 18`** (`0` diffs) | Temas `--help-llm` sellados con SHA-256 y límites de memoria/tiempo/salida/disco/señales |
| `robust-check` | **`699`** casos (**`671`** iguales, **`0`** diffs, `0` panics) | `29` recetas de entradas malformadas más `18` ejecuciones concurrentes |
| `bench-check` y `examples/verify-oracle.sh` | **`139 / 139`** `Examples` · **`22 / 22`** `BYTE-EXACT` | `tlaplus/Examples` de la comunidad (`Paxos`, `Raft`, `EWD998`) y `9` casos prácticos para desarrolladores |

Consulte [`DECLARED-LIMITS.md`](obsidian-vault/02-Verification/DECLARED-LIMITS.md) para ver todas las exclusiones declaradas y los rechazos de opciones con código de salida `2`.

---

## 7. Mapa de documentación (`wiki/`, `examples/` y `obsidian-vault/`)

Toda la documentación técnica cumple el estándar **ASD-STE100**:

- **Wiki Oficial (Edición Humana + Edición LLM por capítulo)**: [`wiki/Home.md`](wiki/Home.md) · [`wiki/Home-LLM.md`](wiki/Home-LLM.md)
- **Instalación de complementos y plugins por arnés de IA (`Claude`, `Antigravity`, `OpenCode`, `Hermes`, `Cursor`, `Codex`, `Grok`)**: [`wiki/02-Install-Addons-By-Harness.md`](wiki/02-Install-Addons-By-Harness.md)
- **Guía rápida, telemetría `5W2H`, Mermaid nativo y herramientas MCP**: [`wiki/04-Quick-Guide.md`](wiki/04-Quick-Guide.md)
- **Paridad con Java TLC 2.19 y benchmarks de verificación de modelos TLA+**: [`wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md`](wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md)
- **Ejemplos guiados para desarrolladores (`9` casos reales, sin requerir doctorado en métodos formales)**: [`wiki/07-Guided-Samples-For-Developers.md`](wiki/07-Guided-Samples-For-Developers.md) · [`examples/README.md`](examples/README.md) ([PT-BR](examples/README.pt-BR.md) · [ES](examples/README.es.md) · [FR](examples/README.fr.md))
- **Arquitectura profunda, referencia CLI, postura de seguridad y registros de escalabilidad**: [`obsidian-vault/README.md`](obsidian-vault/README.md) · [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) · [`CLI-REFERENCE.md`](obsidian-vault/01-Architecture/CLI-REFERENCE.md) · [`INFRASTRUCTURE-IMPACT.md`](obsidian-vault/03-Performance/INFRASTRUCTURE-IMPACT.md) · [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md)

---

## 8. Compilación, pruebas y verificación desde el código fuente

Ejecute estos `4` comandos antes de cualquier *push*:

```sh
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Ejecute `tlc-rs` desde `target/release/tlc-rs`:

```sh
target/release/tlc-rs -config MySpec.cfg MySpec.tla
target/release/tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-mermaid=statechart.mmd -config MySpec.cfg MySpec.tla
```

Ejecute los *rulers* de CI de Nivel 1 sin Java ni `.refs/` (usa `corpus/` y `golden/` versionados):

```sh
cargo run --release -q -p xtask -- pcal-port --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-labels --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-ast-raw --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-gen --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-crc --corpus corpus/pcal-examples
cargo run --release -q -p xtask -- help-check --binary target/release/tlc-rs --work /tmp/tlcrs-help
```

Descargue `.refs/` y ejecute el corpus completo junto con los *rulers* en vivo frente a la referencia Java TLC:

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

### Crates del workspace (`11` Crates, `0` dependencias externas)

| Crate | Función |
|---|---|
| `tla-intern` | Asigna identificadores secuenciales `Tok` de internado para todo el proceso |
| `tla-msg` | Almacena códigos `EC`, plantillas de mensajes `MP` y configuraciones de límites |
| `tla-syntax` | Tokeniza y analiza sintácticamente módulos TLA+ y archivos `.cfg` |
| `tla-pcal` | Analiza, valida, renombra, traduce y calcula sumas de verificación de PlusCal |
| `tla-sema` | Construye grafos semánticos, resuelve `INSTANCE` y comprueba niveles |
| `tla-value` | Implementa `Value` de `16 B`, `SharedList<T>`, `Fp64` y el formateo legible |
| `tla-eval` | Compila `StateIr` / `compiled::Ir` con bitmasks `u64` y evalúa estados, acciones y `ENABLED` |
| `tla-check` | Ejecuta BFS secuencial, BFS multi-worker con `SlabQueue` / `FpSet` de `1,024` shards, DFID y vivacidad temporal |
| `tla-seal` | Verifica sellos de integridad SHA-256 sobre los textos embebidos de ayuda para LLM |
| `tla-cli` | Expone la CLI `tlc-rs`, validación previa/Mermaid/telemetría `--tlcrs-*` y el servidor MCP STDIO |
| `xtask` | Ejecuta volcados de referencia Java TLC, verificaciones de corpus y `12` *rulers* de paridad |

---

## 9. Gobernanza del repositorio, licencia y atribución

**Júlio Fábio Chagas (`samuraisatoshi`)** gobierna `tlc-rs` bajo gobernanza abierta de ramas ([`wiki/05-Release-Governance.md`](wiki/05-Release-Governance.md) · [`CONTRIBUTING.md`](CONTRIBUTING.md)):

- **Tren protegido `main` y `next`**: Los *Pull Requests* rutinarios de funcionalidades y correcciones apuntan a `next` (o `rc/vX.Y.Z` durante la estabilización), requieren aprobación de [`CODEOWNERS`](.github/CODEOWNERS) (`@samuraisatoshi`), superan todas las compuertas de CI y paridad con Java TLC, y se promueven a `main` protegida sin *force-pushes*.
- **Divulgación responsable de seguridad**: Reporte en privado cualquier defecto de seguridad de memoria o de solidez de verificación según [`SECURITY.md`](SECURITY.md).
- **Colaboradores**: Consulte [`CONTRIBUTORS.md`](CONTRIBUTORS.md). Gracias a **Staszek Paśko ([`@p88h`](https://github.com/p88h))** y **`@BeLazy167`** por sus aportes y reportes en `v0.5.0`.
- **Notas de la Release y Benchmarks (`v0.5.0`)**: Consulte [`obsidian-vault/04-Operations/RELEASE-NOTES-v0.5.0.md`](obsidian-vault/04-Operations/RELEASE-NOTES-v0.5.0.md) y [`obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md`](obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md). Cada release incluye `tlc-rs` y `tlc-rs-jit`.

`tlc-rs` utiliza la **Licencia MIT** — consulte [`LICENSE`](LICENSE) y [`NOTICE`](NOTICE):

- **Implementación y rediseño en Rust (`tlc-rs`)**: Copyright (c) 2026 **Júlio Fábio Chagas ([`samuraisatoshi`](https://github.com/samuraisatoshi))**.
- **TLA+ Tools original (`v1.7.4`, `5a47802`)**: Copyright (c) 2003 **Compaq**; 2003, 2017 **Microsoft**; 2019 **Microsoft Research** (**Leslie Lamport**, **Yuan Yu**, **Markus Alexander Kuppe** y los colaboradores de [**TLA+ Tools**](https://github.com/tlaplus/tlaplus)).

Las obras derivadas deben conservar los avisos de copyright y atribución tanto de **Júlio Fábio Chagas (`samuraisatoshi`)** como de **TLA+ Tools**.
`xtask fetch-oracle` descarga `tla2tools.jar` únicamente como binario externo de referencia de Java TLC; este repositorio no lo redistribuye.
