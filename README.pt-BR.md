# tlc-rs (`tla-rs`)

Idiomas: [EN-US](README.md) | **PT-BR** | [ES](README.es.md) | [FR](README.fr.md)

O `tlc-rs` é um verificador formal autônomo de máquinas de estados, sem JVM, para **TLA+** e **PlusCal** escrito em Rust (`0` crates externos).
Equipes de engenharia e agentes de codificação com IA usam o `tlc-rs` para encontrar condições de corrida, deadlocks, livelocks, protocolos com split-brain e bugs combinatórios de regras de negócio **antes de escrever ou integrar código de produção**.
O `tlc-rs` mantém **paridade byte a byte** com o [**Java TLC 2.19** (`tla2tools.jar v1.7.4`, commit `5a47802`)](https://github.com/tlaplus/tlaplus) oficial, executando de **`2.2x` a `23.2x` mais rápido** e consumindo de **`4.4x` a `29x` menos RAM**.

---

## 1. Por Que Equipes de Engenharia Usam o `tlc-rs`

Testes unitários e de integração executam um caminho por vez.
Serviços distribuídos, protocolos de lock, fluxos de pagamento e motores tributários falham em intercalações raras de múltiplos passos que testes unitários não detectam.
O `tlc-rs` atua como um simulador de voo pré-código que explora **milhões de estados alcançáveis e casos de borda em segundos** no laptop do desenvolvedor, dentro de um harness de IA ou em CI.

| Perfil | Problema Diário de Engenharia | Como o `tlc-rs` Resolve | Benefício Prático |
|---|---|---|---|
| **Engenheiros de Sistemas e Backend** | Bugs de concorrência, tempestades de retries, eventos fora de ordem e cascatas sutis de arredondamento escapam do code review e dos testes unitários. | Verifica exaustivamente cada transição de estado, invariante, deadlock e regra de justiça a partir de um modelo conciso de `40–150` linhas em `.tla` ou PlusCal. | Captura bugs de múltiplos passos em milissegundos ou segundos localmente, com **zero instalação de Java/OpenJDK** e zero ajuste de heap `-Xmx`. |
| **Tech Leads e Arquitetos** | Diagramas de arquitetura divergem do código, e agentes de IA geram código concorrente plausível com condições de corrida ocultas ou ramos mortos. | Condiciona a implementação a uma prova verificada por máquina (`VALID_EXHAUSTIVE`, `dead_count=0`) e exporta diagramas visuais Mermaid `stateDiagram-v2` (`--tlcrs-mermaid`). | Revisa e aprova protocolos distribuídos e máquinas de estados complexas respaldados por prova matemática determinística (`proof=yes`). |
| **Gerentes de Projeto e Engenharia** | Defeitos tardios de concorrência ou faturamento geram salas de crise de semanas, rollbacks de hotfix e faturas infladas de memória em CI e nuvem. | Antecipa a descoberta de defeitos arquiteturais para antes da implementação (*shift-left*) com um único binário nativo que reduz a RAM em `4.4x–29x`. | Previne regressões Sev-1 em produção, protege cronogramas de entrega e reduz o porte dos runners de verificação em CI/nuvem em **`4x` a `8x`**. |

---

## 2. Como o `tlc-rs` se Encaixa no Fluxo de Entrega de Engenharia

Insira o `tlc-rs` como um ciclo rápido de verificação entre o design e o merge do pull request:

```mermaid
flowchart LR
    S1["1. Design e Pré-Código<br/>Modelar transições (.tla / PlusCal)<br/>tlc-rs --tlcrs-sany (< 5 ms)"] --> S2["2. Prova Pré-Implementação<br/>BFS multi-core exaustiva + cobertura<br/>tlc-rs -workers auto -coverage 1"]
    S2 -->|"exit=0, proof=yes, dead_count=0"| S4["4. Código, Revisão de PR e Gate de CI<br/>Exportar diagrama Mermaid (--tlcrs-mermaid)<br/>Executar binário sem JVM em CI/CD"]
    S2 -->|"exit=11/12/13 (Bug Encontrado)"| S3["3. Contraexemplo para Teste<br/>Inspecionar STEP_DELTA / HTML / trace.json<br/>Corrigir design e criar teste de regressão"]
    S3 --> S2
```

1. **Etapa 1 — Modele as Regras Antes de Escrever Código de Aplicação (`Design`)**: Escreva variáveis de estado, transições permitidas e invariantes de negócio em TLA+ ou PlusCal. Valide a sintaxe e as dependências de leitura/escrita de ações em `< 5 ms` com `tlc-rs --tlcrs-sany`.
2. **Etapa 2 — Prove a Máquina de Estados Exaustivamente (`Gate Pré-Código`)**: Execute `tlc-rs -workers auto -coverage 1 --tlcrs-llm <Spec>.tla` para explorar todas as intercalações e confirmar `WHAT=VALID_EXHAUSTIVE`, `exit=0`, `proof=yes` e `dead_count=0` (zero ações inalcançáveis).
3. **Etapa 3 — Converta Contraexemplos Diretamente em Testes de Regressão (`Depuração`)**: Quando o `tlc-rs` encontrar deadlock (`exit=11`), violação de invariante (`exit=12`) ou livelock (`exit=13`), inspecione `--tlcrs-explain=human`, `--tlcrs-report-html` ou `--tlcrs-trace-json` (`tlcrs.trace.v1`) para corrigir a falha e gerar um teste determinístico.
4. **Etapa 4 — Anexe Statecharts Visuais aos PRs e Proteja o CI/CD (`Entrega`)**: Gere diagramas Mermaid nativos (`--tlcrs-mermaid` ou `--tlcrs-dump-mermaid`) para revisões de design e execute o binário único `tlc-rs` no GitHub Actions ou GitLab CI sem instalar o OpenJDK (`150+ MiB`).

---

## 3. Como Cada Harness de IA Usa o `tlc-rs` (Fluxo e Benefícios)

O `tlc-rs` embute um servidor MCP STDIO nativo (`--tlcrs-mcp`), telemetria compacta em tokens `ASD-STE100 5W2H` (`--tlcrs-llm`) e uma skill de divulgação progressiva em 3 níveis (`SKILL.md <= 45` linhas).
Os agentes validam máquinas de estados de concorrência e de negócio **antes** de gerar ou refatorar código de produção:

| Harness de IA | Configuração em Um Comando | Como o Harness Usa o `tlc-rs` na Prática | Benefício Concreto para a Equipe |
|---|---|---|---|
| **Claude Code** | `/plugin marketplace add samuraisatoshi/tlc-rs` e depois `/plugin install tlc-rs` *(ou `tlc-rs-plugin install claude`)* | Carrega o roteador sob demanda `SKILL.md` e invoca ferramentas MCP (`tlcrs_sany_check` após cada edição, `tlcrs_pcal_translate` e `tlcrs_check_run`), recebendo diffs `5W2H` `STEP_DELTA` e traces Mermaid. | Bloqueia condições de corrida alucinadas e transições inválidas antes que o Claude edite arquivos da aplicação, cortando tokens de contexto em **`~90%`**. |
| **Google Antigravity** | `tlc-rs-plugin install antigravity` *(ou `install.sh --host antigravity`)* | Instala regras em `~/.gemini/config/plugins/tlc-rs/`, `SKILL.md` progressivo e ferramentas MCP nativas, exigindo verificação formal pré-código antes de acionar subagentes paralelos. | Prova máquinas de estados compartilhadas, protocolos de lock e invariantes (`VALID_EXHAUSTIVE`, `dead_count=0`) antes do início da implementação paralela multiagente. |
| **OpenCode** | `tlc-rs-plugin install opencode` + `tlc-rs --tlcrs-mcp-config opencode` | Executa `~/.config/opencode/skills/tlc-rs/` e ferramentas MCP STDIO em sessões de terminal para preflight SANY em `< 5 ms`, verificações BFS multi-core e contraexemplos JSON `tlcrs.trace.v1`. | Entrega ciclos de editar-verificar abaixo de `10 ms` no terminal e transforma traces JSON de contraexemplos diretamente em testes unitários. |
| **Hermes** | `tlc-rs-plugin install hermes` | Instala `~/.hermes/plugins/tlc-rs/plugin.yaml` com MCP confinado ao workspace (`--tlcrs-mcp-root`), iniciando execuções assíncronas (`async_run: true`) e consultando telemetria ao vivo a cada `250 ms` via `tlcrs_runs_query` (`KEEP\|PAUSE\|STOP`) e `tlcrs_runs_control`. | Viabiliza verificação autônoma segura em segundo plano de especificações com milhões de estados, tetos rígidos de tempo/RAM (`--tlcrs-max-*`) e pausa/retomada sem perdas. |
| **Cursor** | `tlc-rs-plugin install cursor` *(ou importe `.cursor-plugin/plugin.json`)* | Conecta `~/.cursor/mcp.json` e `.cursor/skills/tlc-rs/` ao chat da IDE e renderiza statecharts nativos `stateDiagram-v2` (`--tlcrs-mermaid`) ao lado dos diffs de código. | Oferece a engenheiros e Tech Leads diagramas visuais de transição de estados e traces mínimos de bugs diretamente na revisão de código na IDE. |
| **OpenAI Codex & Grok** | `tlc-rs-plugin install codex` / `tlc-rs-plugin install grok` | Anexa pacotes portáteis de skills (`~/.codex/plugins/tlc-rs/`, `~/.grok/plugins/tlc-rs/`) e definições MCP STDIO confinadas (`readonly` ou `full`). | Impõe gates determinísticos de verificação (`exit=0` + `proof=yes`) em fluxos de CLI em sandbox e agentes autônomos. |
| **CI/CD e Bots Customizados** | `curl -fsSL .../install.sh \| sh` *(binário único, `0` plugins necessários)* | Executa `tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-trace-json=trace.json <Spec>.tla` ou `--tlcrs-mcp-mode readonly`. | Bloqueia regressões de protocolo e regras de negócio em cada pull request em segundos, sem sobrecarga de containers com JVM. |

### Ciclo Típico de Verificação Agêntica (`Claude Code` / `Antigravity` / `OpenCode` / `Hermes`)

1. **Criar ou Atualizar a Especificação**: O agente traduz requisitos (por exemplo, liquidação de pedidos, lease distribuído ou máquina de estados tributária) em `<Spec>.tla` e `<Spec>.cfg`.
2. **Preflight Estático Abaixo de `5 ms` (`tlcrs_sany_check`)**: O agente valida sintaxe, tipos/níveis, vínculos `.cfg` e `ACTION_READS` / `ACTION_WRITES` / `INDEPENDENT_PAIRS` antes de gastar CPU na busca de estados.
3. **Verificação Exaustiva Multi-Core (`tlcrs_check_run`)**: O agente executa BFS multi-core (`workers: "auto"`, `coverage: true`, `max_time: "60s"`). Em verificações longas, o **Hermes** ou o **Antigravity** usa `async_run: true` e monitora o progresso ao vivo via `tlcrs_runs_query`.
4. **Gate de Prova ou Reparo Automatizado**: Se `exit=12`, o agente lê o trace mínimo `STEP_DELTA` (`~15` linhas em vez de megabytes de saída bruta do TLC), corrige a guarda de transição, reverifica até obter `WHAT=VALID_EXHAUSTIVE` e `dead_count=0`, e só então escreve o código de produção.

---

## 4. Instalação Rápida (`CLI Autônoma` + `Plugins Opcionais para Harnesses`)

```sh
# 1. Homebrew Tap (macOS e Linux — CLI autônoma e add-ons opcionais para harnesses de IA)
brew tap samuraisatoshi/tap
brew install tlc-rs                                                            # somente CLI clássica autônoma
brew install tlc-rs-addons && tlc-rs-plugin install claude antigravity hermes  # ou: opencode, codex, grok, cursor, all

# 2. Instalador remoto em uma linha com verificação SHA-256 (Linux / macOS)
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh
curl -fsSL https://github.com/samuraisatoshi/tlc-rs/releases/latest/download/install.sh | sh -s -- --host claude,antigravity,opencode,hermes

# 3. Marketplace Nativo do Claude Code (dentro do Claude Code, 0 scripts shell)
#    /plugin marketplace add samuraisatoshi/tlc-rs
#    /plugin install tlc-rs
```

Ou baixe um pacote de release e verifique `SHA256SUMS.txt` manualmente em [**GitHub Releases**](https://github.com/samuraisatoshi/tlc-rs/releases/latest) (consulte [`wiki/01-Install-tlc-rs.md`](wiki/01-Install-tlc-rs.md)):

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

## 5. Benchmarks de Produção e Impacto em Infraestrutura (`tlc-rs` vs Java `TLC 2.19`)

Todos os benchmarks comparam o `tlc-rs` diretamente contra a referência fixada do Java TLC 2.19 (`tla2tools.jar v1.7.4`, commit `5a47802`) nas mesmas entradas `.tla` e `.cfg`, com `100%` de paridade `BYTE-EXACT` de estados e vereditos:

| Carga de Trabalho e Domínio de Engenharia | Estados Alcançáveis (`gen` / `dist`) | `tlc-rs` (Rust) | Java `tla2tools.jar` (`TLC 2.19`) | Ganho Medido de Engenharia |
|---|---:|---:|---:|---|
| **`DieHard`** (Ciclo interativo editar-verificar do desenvolvedor) | `613 / 252` | **`0.065 s`** | `0.702 s` | **`10.8x` mais rápido** (`0` partida fria da JVM; `< 5 ms` `--tlcrs-sany`) |
| **`SapPricingBr2027_Liveness`** (Prova temporal de liquidação com `5` `WF_vars`) | `15,840 / 10,800` | **`0.385 s`** | `8.936 s` | **`23.20x` mais rápido** em tableau temporal + busca SCC de Tarjan |
| **`MCFlashWithMutexLive`** (Protocolo de coerência de cache, `12` ramos temporais) | `30,196 / 8,096` | **`0.470 s`** (`228 MiB`) | `6.020 s` (`2,221 MiB`) | **`12.81x` mais rápido** · **`9.76x` menos RAM** |
| **`MCLamportMutex`** (BFS de exclusão mútua distribuída com `8` workers) | `2,729,079 / 724,274` | **`2.05 s`** (`129 MiB`) | `3.84 s` (`167 MiB`) | **`1.87x` mais rápido** (`98.8%` de eficiência de ciclos em `8` núcleos) |
| **`K2_MultiQuant3Vars_7`** (`\A` de `3` variáveis + `EXCEPT` de `2` níveis, `4`W) | `4,751,276 / 726,206` | **`3.94 s`** (`264 MiB`) | `14.36 s` (`2,949 MiB`) | **`3.64x` mais rápido** · **`11.17x` menos RAM** |
| **`K4_LetAndParamOps`** (DAG `LET` + operadores de `3` parâmetros + prop. de ação, `4`W) | `14,799,937 / 1,946,784` | **`4.22 s`** (`273 MiB`) | `11.87 s` (`3,095 MiB`) | **`2.81x` mais rápido** · **`11.34x` menos RAM** |
| **`SapPricingBr27UfStCnae`** (`27x27` UFs brasileiras, `3` CNAEs, `ICMS-ST`, `14` inv, `4`W) | `8,964,432 / 6,186,240` | **`22.00 s`** (`848 MiB`) | `48.79 s` (`3,721 MiB`) | **`2.22x` mais rápido** · **`4.39x` menos RAM** |
| **`WideFrontierProf`** (`10` invariantes + `2` props de ação + `SYMMETRY`, `4`W) | `62,180,033 / 8,476,800` | **`30.22 s`** (`503 MiB`) | `90.97 s` (`3,234 MiB`) | **`3.01x` mais rápido** · **`6.43x` menos RAM** |

### Modelos decisivos Slow-17 (`v0.3.0`, Apple M5, `4` workers, uma execução por modelo)

Os `17` modelos Slow-17 de `tlaplus/Examples` coincidem com `jar v1.7.4` em `gen`, `dist` e código de saída. A tabela lista os três modelos decisivos.

| Modelo | Estados (`gen` / `dist`) | `tlc-rs v0.3.0` | `jar v1.7.4` | `jar v1.8.0` | RSS de pico (`tlc-rs` / `jar v1.7.4`) |
|---|---:|---:|---:|---:|---:|
| `ElevatorSafetyMedium` | `120,792,180 / 17,997,111` | **`98.64 s`** | `105.00 s` | `104.19 s` | `998 / 4,239 MiB` |
| `MCKVSSafetyMedium` | `365,609,473 / 17,220,672` | **`99.05 s`** | `141.12 s` | `156.63 s` | `1,045 / 4,028 MiB` |
| `ElevatorSafetyLarge` | `545,537,067 / 59,007,145` | **`298.00 s`** | `332.24 s` | `332.84 s` | `3,894 / 5,682 MiB` |

### Impacto em Infraestrutura de Nuvem e CI (Auditoria Xeon `x86_64` de `2` vCPUs)

| Métrica de Infraestrutura | `tlc-rs` vs `tla2tools.jar` (`v1.7.4`) | Impacto Operacional e de Custos |
|---|---|---|
| **Densidade de Pico de RSS** | **`134.8 – 168.1 B / estado`** vs `622.3 – 1,408.4 B / estado` | Reduz o consumo de memória de containers e VMs em **`4.61x` a `28.96x`** |
| **Memória de Fronteira Limitada (`SlabQueue`)** | **Teto de `256 MiB` de RAM** com spill binário reciclado em disco + `PagedTraceLog` de `14 B` | Verifica espaços de `10M–60M+` estados em **`< 1 GiB` de RAM** sem `OutOfMemoryError` |
| **Tarifação Memória-Tempo (`GiB·s`)** | **`1.08 GiB·s`** vs `12.57 GiB·s` (`UploadPipeline`, `3.01M` transições) | Corta custos de CI/containers tarifados por RAM (`Fargate` / `K8s`) em **`4.66x` a `75.80x`** |
| **Dimensionamento de Instâncias (`10M–50M` estados)** | VMs de computação de **`2 – 16 GiB`** (`c7i`) vs VMs de memória de **`16 – 128 GiB`** (`r7i`) | Reduz categorias de infraestrutura em nuvem em **`4x` a `8x`** com `100%` de precisão `TLC 2.19` |

---

## 6. Compatibilidade Direta com `TLC 2.19` e Destaques da Arquitetura

O `tlc-rs` aceita as flags padrão de `tlc2.TLC` (`-config`, `-workers`, `-dfid`, `-simulate`, `-deadlock`, `-continue`, `-coverage`, `-checkpoint`, `-recover`, `-dump`, `-fp`, `-seed`) e todas as diretivas `.cfg` (`INIT`/`NEXT`, `SPECIFICATION`, `CONSTANT =`, `CONSTANT <-`, Model Values, `SYMMETRY`, `VIEW`, `CONSTRAINT`, `ACTION_CONSTRAINT`, `INVARIANT`, `PROPERTY`, `CHECK_DEADLOCK`, `ASSUME`).

| Subsistema | Java `tla2tools.jar` (`v1.7.4`) | Arquitetura Nativa do `tlc-rs` | Referência |
|---|---|---|---|
| **Runtime e Cadeia de Suprimentos** | Exige OpenJDK (`150+ MiB` de JRE) | Binário nativo AOT único (`0` crates Rust de terceiros, `0` JVM) | [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md) |
| **Representação de Valores** | Objetos Java `Value` polimórficos alocados na heap | **`enum Value` de `16 B`** (niche `Option<Value>` de `16 B`); `Bool`, `Int`, `Str(Tok)`, `Interval` e `ModelValue` (`8 B`) usam `0 B` de heap | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **Avaliador de Caminho Quente e IR** | Nós `ActionItemList`, `ContextEnumerator` e `ValueExcept` na heap | Bitmask posicional `u64` `assigned_mask`, cache DAG `LET` com dupla bitmask `u64`, `BitSet64`, inlining de operadores `StateIr` e `compiled::Ir`, `NextActs<'a>` na stack (`40 B`), `EXCEPT` de 1/2 níveis | [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) |
| **BFS Multi-Core e Armazenamento** | `FPSet` e filas compartilhadas sob locks da JVM e GC | **`1,024` shards lock-free `AtomicFpShard`** (`fp >> 54`), `SlabQueue` binária de `256 MiB` com spill em disco, `PagedTraceLog` (`14 B`/registro), cópias isoladas de `Tool`/`Action` por worker | [`CPU-SCALING-CAMPAIGN.md`](obsidian-vault/03-Performance/CPU-SCALING-CAMPAIGN.md) |
| **UX Agêntica e para Desenvolvedores** | Logs textuais não estruturados no console | Flags opt-in `--tlcrs-llm` (`5W2H` + `STEP_DELTA`), `--tlcrs-trace-json` (`tlcrs.trace.v1`), `--tlcrs-mermaid`, `--tlcrs-action-params`, `--tlcrs-explain`, `--tlcrs-report-html`, `--tlcrs-runs` e `--tlcrs-mcp` | [`04-Quick-Guide.md`](wiki/04-Quick-Guide.md) |

### Paridade Diferencial Contra o Java TLC 2.19 (`12 / 12` Réguas + `22 / 22` Perfis de Showcase Verdes)

| Régua / Suíte | Resultado Medido | Escopo de Verificação |
|---|---|---|
| `check-check` | **`267 / 267`** | Totais de estados BFS de segurança, profundidades e contraexemplos |
| `eval-check` | **`297 / 297`** (`1` excluído) | Avaliador em BFS limitada (`1,000` estados) e ordem de sucessores |
| `cli-check` | **`295 / 295`**, decisões **`294 / 294`**, direcionados **`87 / 0`** | Flags de CLI de processo, stdout/stderr e códigos de saída |
| `liveness-check` | **`104 / 104`** execuções em `-fp 0,3,12,46` (`1` spec e `4` pares spec/fp excluídos) | Propriedades temporais, justiça `WF`/`SF` e traces em laço (lasso) |
| `pcal-*` (`5` réguas) | **`89/89`**, **`93/93`**, **`89/89`**, **`88/88`**, **`10/10`** | AST do parser PlusCal, `-reportLabels`, TLA+ gerado e CRC-32 do SANY |
| `help-check` / `limits-check` | **`285 / 285`** · **`18 / 18`** (`0` diffs) | Tópicos `--help-llm` selados com SHA-256 e limites de memória/tempo/saída/disco/sinais |
| `robust-check` | **`699`** casos (**`671`** iguais, **`0`** diffs, `0` panics) | `29` receitas de entradas malformadas mais `18` execuções concorrentes |
| `bench-check` & `examples/verify-oracle.sh` | **`139 / 139`** `Examples` · **`22 / 22`** `BYTE-EXACT` | Repositório comunitário `tlaplus/Examples` (`Paxos`, `Raft`, `EWD998`) e `9` histórias práticas para desenvolvedores |

Consulte [`DECLARED-LIMITS.md`](obsidian-vault/02-Verification/DECLARED-LIMITS.md) para todas as exclusões declaradas e recusas de opções com código de saída `2`.

---

## 7. Mapa da Documentação (`wiki/`, `examples/` e `obsidian-vault/`)

Toda a documentação técnica segue o padrão **ASD-STE100**:

- **Wiki Oficial (Edições Humana e LLM por capítulo)**: [`wiki/Home.md`](wiki/Home.md) · [`wiki/Home-LLM.md`](wiki/Home-LLM.md)
- **Instalação de Add-ons e Plugins por Harness de IA (`Claude`, `Antigravity`, `OpenCode`, `Hermes`, `Cursor`, `Codex`, `Grok`)**: [`wiki/02-Install-Addons-By-Harness.md`](wiki/02-Install-Addons-By-Harness.md)
- **Guia Rápido, Telemetria `5W2H`, Mermaid Nativo e Ferramentas MCP**: [`wiki/04-Quick-Guide.md`](wiki/04-Quick-Guide.md)
- **Paridade com Java TLC 2.19 e Benchmarks de Model Checking TLA+**: [`wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md`](wiki/06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md)
- **Exemplos Guiados para Desenvolvedores (`9` histórias reais, sem exigir doutorado em métodos formais)**: [`wiki/07-Guided-Samples-For-Developers.md`](wiki/07-Guided-Samples-For-Developers.md) · [`examples/README.pt-BR.md`](examples/README.pt-BR.md) ([EN-US](examples/README.md) · [ES](examples/README.es.md) · [FR](examples/README.fr.md))
- **Arquitetura Detalhada, Referência de CLI, Postura de Segurança e Registros de Escala**: [`obsidian-vault/README.md`](obsidian-vault/README.md) · [`ARCHITECTURE.md`](obsidian-vault/01-Architecture/ARCHITECTURE.md) · [`CLI-REFERENCE.md`](obsidian-vault/01-Architecture/CLI-REFERENCE.md) · [`INFRASTRUCTURE-IMPACT.md`](obsidian-vault/03-Performance/INFRASTRUCTURE-IMPACT.md) · [`SECURITY-POSTURE.md`](obsidian-vault/04-Operations/SECURITY-POSTURE.md)

---

## 8. Compilar, Testar e Verificar a Partir do Código-Fonte

Execute estes `4` comandos antes de qualquer push:

```sh
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Execute o `tlc-rs` a partir de `target/release/tlc-rs`:

```sh
target/release/tlc-rs -config MySpec.cfg MySpec.tla
target/release/tlc-rs -workers auto -coverage 1 --tlcrs-llm --tlcrs-mermaid=statechart.mmd -config MySpec.cfg MySpec.tla
```

Execute as réguas de CI Tier 1 sem Java nem `.refs/` (usa os diretórios versionados `corpus/` e `golden/`):

```sh
cargo run --release -q -p xtask -- pcal-port --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-labels --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-ast-raw --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-gen --corpus corpus/pcal-test-model
cargo run --release -q -p xtask -- pcal-crc --corpus corpus/pcal-examples
cargo run --release -q -p xtask -- help-check --binary target/release/tlc-rs --work /tmp/tlcrs-help
```

Baixe `.refs/` e execute o corpus completo e as réguas ao vivo contra a referência Java TLC:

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

### Crates do Workspace (`11` Crates, `0` Dependências Externas)

| Crate | Papel |
|---|---|
| `tla-intern` | Atribui IDs sequenciais de internação `Tok` em todo o processo |
| `tla-msg` | Armazena códigos `EC`, templates de mensagens `MP` e configurações de limites |
| `tla-syntax` | Tokeniza e analisa módulos TLA+ e arquivos `.cfg` |
| `tla-pcal` | Analisa, valida, renomeia, traduz e calcula checksums de PlusCal |
| `tla-sema` | Constrói grafos semânticos, resolve `INSTANCE` e verifica níveis |
| `tla-value` | Implementa `Value` de `16 B`, `SharedList<T>`, `Fp64` e formatação de saída |
| `tla-eval` | Compila `StateIr` / `compiled::Ir` com bitmasks `u64` e avalia estados, ações e `ENABLED` |
| `tla-check` | Executa BFS sequencial, BFS multi-worker com `SlabQueue` e `FpSet` de `1,024` shards, DFID e liveness temporal |
| `tla-seal` | Verifica selos de integridade SHA-256 no texto embutido de ajuda para LLMs |
| `tla-cli` | Expõe a CLI `tlc-rs`, preflight/Mermaid/telemetria `--tlcrs-*` e servidor MCP STDIO |
| `xtask` | Executa capturas da referência Java TLC, verificações de corpus e as `12` réguas de paridade |

---

## 9. Governança do Repositório, Licença e Atribuição

**Júlio Fábio Chagas (`samuraisatoshi`)** governa o `tlc-rs` sob governança open-source de branches ([`wiki/05-Release-Governance.md`](wiki/05-Release-Governance.md) · [`CONTRIBUTING.md`](CONTRIBUTING.md)):

- **Branches `main` Protegida e Trem `next`**: Pull Requests rotineiros de funcionalidades e correções apontam para `next` (ou `rc/vX.Y.Z` durante a estabilização), exigem aprovação de [`CODEOWNERS`](.github/CODEOWNERS) (`@samuraisatoshi`), passam em todos os gates de CI e de paridade com o Java TLC, e promovem para a `main` protegida sem force-pushes.
- **Divulgação Responsável de Segurança**: Relate defeitos de segurança de memória ou de corretude de verificação de forma privada conforme [`SECURITY.md`](SECURITY.md).
- **Contribuidores**: Consulte [`CONTRIBUTORS.md`](CONTRIBUTORS.md). Agradecemos a **Staszek Paśko ([`@p88h`](https://github.com/p88h))** e **`@BeLazy167`** pelas contribuições e relatos da `v0.5.0`.
- **Notas da Release e Benchmarks (`v0.5.0`)**: Consulte [`obsidian-vault/04-Operations/RELEASE-NOTES-v0.5.0.md`](obsidian-vault/04-Operations/RELEASE-NOTES-v0.5.0.md) e [`obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md`](obsidian-vault/03-Performance/V050-OFFICIAL-EXAMPLES-BENCHMARK.md). As releases incluem `tlc-rs` (zero dependências externas) e `tlc-rs-jit` (Cranelift `flat-jit`).

O `tlc-rs` utiliza a **Licença MIT** — consulte [`LICENSE`](LICENSE) e [`NOTICE`](NOTICE):

- **Implementação em Rust e Redesenho (`tlc-rs`)**: Copyright (c) 2026 **Júlio Fábio Chagas ([`samuraisatoshi`](https://github.com/samuraisatoshi))**.
- **Upstream TLA+ Tools (`v1.7.4`, `5a47802`)**: Copyright (c) 2003 **Compaq**; 2003, 2017 **Microsoft**; 2019 **Microsoft Research** (**Leslie Lamport**, **Yuan Yu**, **Markus Alexander Kuppe** e os contribuidores do [**TLA+ Tools**](https://github.com/tlaplus/tlaplus)).

Trabalhos derivados devem manter os avisos de copyright e atribuição tanto de **Júlio Fábio Chagas (`samuraisatoshi`)** quanto do **TLA+ Tools**.
O comando `xtask fetch-oracle` baixa o `tla2tools.jar` apenas como binário externo de referência do Java TLC; este repositório não o redistribui.
