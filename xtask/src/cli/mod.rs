//! Interface de linha de comando e raiz de composição: liga as portas às implementações.

mod bench_check;
mod binary_check;
mod check;
mod command_line;
mod doctor;
mod fetch_oracle;
mod help_check;
mod limits_check;
mod liveness_check;
mod options;
mod oracle;
mod oracle_verify;
mod pcal;
mod pcal_crc;
mod pcal_gen;
mod robust_check;
mod syntax;
mod tlc18;

use crate::domain::dump::DumpKind;
use crate::domain::errors::Result;
use crate::domain::ports::DumpProducer;
use options::{usage, Options};

const DEFAULT_CORPUS: &str = ".refs/tlaplus-v1.7.4/tlatools/org.lamport.tlatools/test-model";
const DEFAULT_OUT: &str = ".oracle-out";
const DEFAULT_LIMITS: &str = "xtask/limit-fixtures";

const USAGE: &str = "Uso: cargo xtask <comando> [opções]

Comandos:
  oracle-run     roda o jar pinado sobre o corpus e grava as saídas bruta e normalizada
  oracle-report  gera report.txt, report.tsv e manifest.tsv de uma rodada gravada (regrava normalized.txt);
                 numa rodada do SANY grava também sany-accepted.txt
  oracle-verify  confere o manifesto compacto de uma rodada ou de uma nova execução do jar
  token-oracle   grava, para cada .tla do corpus, os tokens que o analisador léxico do jar
                 pinado produz (o gabarito do léxico novo)
  lexer-check    compara os tokens do léxico novo (crate tla-syntax) com os do token-oracle
  config-oracle  grava, para cada .cfg do corpus, o que o leitor de configuração do TLC no jar
                 pinado lê, ou o erro que lança (o gabarito do leitor novo)
  config-check   compara o leitor de .cfg novo (crate tla-syntax) com os do config-oracle
  tree-oracle    grava, para cada .tla do corpus, a árvore sintática que o parser do jar pinado
                 faz (ou os erros que ele imprime): o gabarito do parser novo
  parser-check   compara a árvore do parser novo (crate tla-syntax) com a do tree-oracle
  sema-oracle    grava, para cada .tla do corpus, o que o front-end do SANY pinado escreve, o
                 veredito e o grafo semântico canônico (o gabarito da análise semântica nova)
  sema-check     compara a análise semântica nova (crate tla-sema) com a do sema-oracle
  eval-oracle    grava, para cada par spec e cfg do corpus, o que o avaliador do TLC pinado
                 produz numa busca em largura limitada: ações, ASSUME, estados iniciais,
                 sucessores na ordem do jar, impressões digitais, restrições, invariantes e o
                 primeiro erro (o gabarito do avaliador novo)
  eval-check     compara o avaliador novo (crate tla-eval) com o do eval-oracle
  intern-oracle  grava, para cada .tla do corpus, a tabela de nomes internados que o front-end do
                 SANY pinado deixa, na ordem do número de cada nome (o gabarito da ordem de
                 internação do parser e da análise semântica novos)
  intern-check   compara a tabela de nomes que o front-end novo deixa com a do intern-oracle
  value-oracle   grava, para cada script .vscript de uma pasta, o que as classes de valor do jar
                 pinado devolvem a cada comando (o gabarito do tla-value)
  value-check    compara o tla-value com o do value-oracle
  check-oracle   de uma rodada do oracle-run do TLC (com --repeat 2 ou mais), grava o manifesto e
                 o censo da régua da busca: o resumo canônico de cada par (término, contagens,
                 profundidade, mensagem e traço) e a classe de cada um (compara ou fica fora, com
                 o motivo); veja as opções abaixo
  check-check    compara o verificador novo (crate tla-check) com o resumo da busca que o jar deu
                 (golden/check-corpus.tsv ou, com --dumps, os resumos de check-oracle --summaries)
  cli-oracle     de rodadas do oracle-run do TLC (com --repeat 2 ou mais), grava a régua da linha de
                 comando: o manifesto da saída normalizada inteira e do término de cada par, o
                 censo (compara ou fica fora, com o motivo) e, de uma rodada
                 com --call asb, a decisão de \"válido\" do ASB de cada par
  cli-check      roda o binário tlc-rs como processo sobre o corpus, na chamada da régua e na do ASB,
                 e sobre as linhas de comando dirigidas, e o compara com o que o jar deu
  liveness-check roda o jar pinado e o binário novo sobre as specs de liveness do censo, cada um
                 no seu sandbox, com -lncheck final, e compara a saída normalizada inteira e o
                 término; execução incompleta nunca conta como paridade
  pcal-oracle    roda o pcal.trans do jar pinado sobre cada spec com algoritmo e grava o AST
                 (-writeAST) e a saída de rótulos (-reportLabels) de cada uma
  pcal-check     compara o manifesto de uma implementação do front-end PlusCal com o golden
  pcal-port      mede o parser do port contra o golden de 93 ASTs, lista as classes de falha e
                 recusa regressão contra golden/pcal/port-baseline.tsv
  pcal-labels    mede o relatório de rótulos do port (-reportLabels) contra o labels_sha256 do
                 golden, lista as classes de falha e recusa regressão contra
                 golden/pcal/labels-baseline.tsv
  pcal-ast-raw   compara o AST.tla do port com o do jar byte a byte (sem normalizar espaço),
                 lista a primeira linha diferente de cada spec e recusa regressão contra
                 golden/pcal/ast-raw-baseline.tsv
  pcal-crc       compara a janela de avisos do validador PlusCal (Labels added, symbols were
                 renamed, !! WARNING) com a do jar byte a byte, nas specs com chksum; com
                 --jar regrava golden/pcal-crc e o README.md com o hash do jar
  pcal-gen       compara o módulo TLA+ gerado pelo port com o que o pcal.trans deixou no golden,
                 byte a byte, lista as classes de falha e recusa regressão contra
                 golden/pcal/gen-baseline.tsv; com --jar regrava golden/pcal-gen
  cli-usage-oracle  roda no jar as linhas de comando dirigidas de xtask/cli-fixtures/cases.tsv e
                 grava o manifesto e o texto esperado de cada caso
  help-seal      gera golden/help-seals.tsv: o hash de cada tópico da ajuda para agents do tlc-rs e o
                 do conjunto de textos (tla-cli/src/help/agent-help.txt); rode depois de editar o texto
  help-check     confere o manifesto contra os textos e roda o binário tlc-rs em cada tópico e
                 apelido da ajuda, comparando a saída com o texto selado
  eval-run       roda o avaliador novo sobre um par spec e cfg e escreve o dump (para depurar):
                 cargo xtask eval-run <spec.tla> <spec.cfg>
  value-run      roda um script de valores no tla-value e escreve o dump (para depurar):
                 cargo xtask value-run <script.vscript>
  bench-check    roda o jar pinado e o binário novo sobre cada spec com .cfg de
                 benchmark/tlaplus-examples, cada um no seu sandbox, e compara a saída normalizada
                 inteira e o término; spec que o jar não carrega ou estoura o prazo fica fora da
                 paridade com o motivo, e o piso é golden/bench-baseline.tsv
  limits-check   roda os cenarios de limite do ambiente (memoria, prazo, saida, sinal, opcao
                 invalida e disco cheio) no jar pinado e no binario novo, e compara o codigo de
                 saida e a primeira linha de erro/util de cada um
  robust-check   muta as specs do corpus de forma determinística (truncar em 25/50/75%, apagar uma
                 linha ou um token, duplicar linha ou definição, trocar caracteres, .cfg corrompido
                 ou vazio, .tla vazio, constante gigante, inteiro de 2^64, aninhamento profundo,
                 identificador unicode no corpo e no .cfg, INSTANCE própria e de módulo ausente,
                 CONSTANT faltando, INIT ausente, SPECIFICATION duplicada, CONSTANT com tipo
                 errado, aridade errada, bytes que não são UTF-8, unicode), roda o jar pinado e o
                 binário novo sobre cada mutação, cada um no seu sandbox, e compara o texto
                 normalizado inteiro quando o jar vive e a primeira linha de erro/util quando ele
                 falha de forma estruturada; o pânico do port e a falha interna da JVM no jar
                 (StackOverflowError, OutOfMemoryError, erro de ligação) são classes próprias, e o
                 piso golden/robust-baseline.tsv recusa regressão dos casos iguais; roda também as
                 primeiras specs com -workers 4, comparando veredito e totais
  doctor         diz o que falta para as réguas rodarem (java, jar pinado com o SHA-256, os dois
                 corpus e o binário), com o comando exato que resolve cada falta; só diagnostica,
                 não baixa nada; o jar do TLC 1.8.0 é só um aviso e não muda o código de saída
  fetch-oracle   obtém o jar pinado da release oficial e os dois corpus nos commits fixados: o
                 do tlaplus no 5a47802 (clone raso, só tlatools/org.lamport.tlatools) em .refs e o
                 de tlaplus/Examples no 334c398 em benchmark/tlaplus-examples; confere o SHA-256 e
                 o HEAD antes de renomear e não baixa de novo o que já está no lugar; com
                 --with-tlc18 obtém também o jar do TLC 1.8.0 (tla2tools-1.8.0.jar) com o mesmo
                 rito
  tlc18-oracle   roda o jar do TLC 1.8.0 duas vezes em cada caso de xtask/tlc18-fixtures/cases.tsv
                 e grava expected/<id>.out; recusa um caso cujas duas saídas diferem
  tlc18-check    roda o tlc-rs nos mesmos casos e compara com expected/; cada caso fica equal,
                 known (em known.tsv, com o sha256 do texto do tlc-rs), changed (em known.tsv, com
                 outro texto), new (diferença fora de known.tsv) ou stale (em known.tsv e igual
                 agora); changed, new, stale, um tempo esgotado ou um sinal reprovam a régua
  help           mostra esta ajuda

Opções de oracle-run:
  --tool <tlc|sany>     programa do jar que serve de oráculo (padrão: tlc); o sany roda sobre
                        cada .tla do corpus, sem .cfg
  --jar <caminho>       tla2tools.jar pinado (obrigatório; o SHA-256 é conferido)
  --corpus <pasta>      corpus de specs (padrão: .refs/tlaplus-v1.7.4/.../test-model)
  --out <pasta>         raiz das rodadas (padrão: .oracle-out)
  --run-id <nome>       nome da rodada (padrão: run-<segundos desde 1970>)
  --java <comando>      executável do Java (padrão: java)
  --timeout-secs <n>    prazo por execução (padrão: 30)
  --workers <n>         só tlc: workers do TLC (padrão: 1)
  --fp <n>              só tlc: índice do polinômio de fingerprint (padrão: 0)
  --seed <n>            só tlc: semente do TLC (padrão: 1)
  --lncheck <modo>      só tlc: passa -lncheck ao TLC (ex.: final); padrão: não passar, como o ASB
  --call <oracle|asb>   só tlc: com asb o jar roda como o ASB o chama (só -config e a spec, fp e
                        semente sorteados); recusa --workers, --fp, --seed e --lncheck (padrão: oracle)
  --repeat <n>          execuções por spec, para checar determinismo (padrão: 1)
  --filter <texto>      só as specs cujo id contém o texto (vários: separe por vírgula)
  --limit <n>           só as n primeiras specs
  --min-free-gib <n>    aborta se o espaço livre cair abaixo disso (padrão: 8)

Opções de oracle-report:
  --run <pasta>         rodada a relatar (padrão: a mais recente em --out)
  --corpus <pasta>      corpus de specs; --out <pasta>: raiz das rodadas

Opções de oracle-verify:
  --manifest <arquivo>  manifesto esperado (obrigatório)
  --run <pasta>         rodada gravada (usa manifest.tsv ou deriva dos registros); alternativa: --jar <jar>
  --corpus, --java, --timeout-secs, --filter, --limit, --min-free-gib   como em oracle-run

Opções de token-oracle, config-oracle, tree-oracle e sema-oracle:
  --jar <caminho>       tla2tools.jar pinado (obrigatório; o SHA-256 é conferido)
  --corpus <pasta>      corpus de specs (o mesmo padrão de oracle-run)
  --out <pasta>         onde gravar os dumps e o manifest.tsv (padrão: .oracle-out/tokens,
                        .oracle-out/configs, .oracle-out/trees ou .oracle-out/sema)
  --java <comando>      executável do Java (padrão: java)
  --timeout-secs <n>    prazo da JVM única que processa todos os arquivos (padrão: 300)
  --filter <texto>, --limit <n>   como em oracle-run

Opções de eval-oracle e intern-oracle (as de token-oracle, menos --timeout-secs, mais estas):
  --max-states <n>      só eval-oracle: a busca para ao descobrir n estados (padrão: 1000; fica
                        gravado no dump)
  --spec-timeout-secs <n>  prazo de cada spec, que roda numa JVM própria (padrão: 60)
  --jobs <n>            JVMs ao mesmo tempo (padrão: 4)
  --out <pasta>         precisa ser uma pasta nova (padrão: .oracle-out/eval)

Opções de check-oracle:
  --run <pasta>         rodada do oracle-run (tool tlc, ao menos 2 execuções por spec)
  --out <pasta>         onde gravar check-corpus.tsv e check-census.tsv (padrão: golden)
  --summaries <pasta>   também grava o resumo canônico de cada par, um arquivo .check por spec

Opções de cli-oracle:
  --run <pasta>         rodada do oracle-run (tool tlc, chamada oracle, ao menos 2 execuções por spec)
  --asb-run <pasta>     rodada do oracle-run com --call asb (ao menos 2 execuções); grava as decisões
  --verdict-run <pasta> rodada do oracle-run em modo default (sem --lncheck) de onde saem as
                        execuções dos pares compare:verdict, que rodam como o usuário vê
  --out <pasta>         onde gravar cli-corpus.tsv, cli-census.tsv e cli-decision.tsv (padrão: golden)
  --outputs <pasta>     também grava o texto canônico de cada par, um arquivo .cli por spec

Opções de cli-check:
  --binary <caminho>    o tlc-rs a medir (obrigatório; compile em release para o corpus inteiro)
  --only <parte>        corpus, decisions, usage ou all (padrão: all)
  --corpus <pasta>      corpus de specs (o mesmo padrão de oracle-run)
  --manifest, --census, --decisions <arquivo>   a régua (padrão: golden/cli-corpus.tsv,
                        golden/cli-census.tsv e golden/cli-decision.tsv)
  --fixtures <pasta>    fixtures e cases.tsv (padrão: xtask/cli-fixtures)
  --work <pasta>        pasta de trabalho, que precisa ser nova (padrão: .oracle-out/cli-check)
  --timeout-secs <n>    prazo por execução (padrão: 300)
  --texts, --seals <arquivo>   os textos da ajuda para agents e o manifesto de hashes que os casos
                        agent-help conferem (padrão: tla-cli/src/help/agent-help.txt e golden/help-seals.tsv)
  --expected <pasta>    textos canônicos do jar (cli-oracle --outputs), para mostrar a primeira diferença
  --outputs <pasta>     grava o texto canônico do binário nos pares que diferem
  --filter <texto>, --limit <n>   como em oracle-run

Opções de bench-check:
  --jar <caminho>       tla2tools.jar pinado (obrigatório; o SHA-256 é conferido)
  --binary <caminho>    o tlc-rs a medir (obrigatório; compile em release)
  --java <comando>      executável do Java (padrão: java)
  --corpus <pasta>      corpus de specs (padrão: benchmark/tlaplus-examples)
  --baseline <arquivo>  piso de cada spec (padrão: golden/bench-baseline.tsv)
  --baseline-out <arquivo>   grava o piso com a medição de agora e sai
  --work <pasta>        pasta de trabalho, que precisa ser nova (padrão: .oracle-out/bench-check)
  --timeout-secs <n>    prazo por execução (padrão: 300; o timeout fica fora da paridade)
  --filter <texto>, --limit <n>   como em oracle-run
  --classes <lista>     só as specs com essas classes no piso (same, difere, incompleto, timeout;
                        vírgula; padrão: todas)
  --shard N/M           fatia N (1-based) de M da seleção, na ordem do piso; M fatias cobrem as
                        specs escolhidas uma vez cada e não conferem as outras como faltantes

Opções de robust-check:
  --jar <caminho>       tla2tools.jar pinado (obrigatório; o SHA-256 é conferido)
  --binary <caminho>    o tlc-rs a medir (obrigatório; compile em release)
  --java <comando>      executável do Java (padrão: java)
  --corpus <pasta>      corpus de specs (o mesmo padrão de oracle-run)
  --specs <n>           specs de origem por rodada; cada uma gera as 25 mutações (padrão: 12,
                        ou seja, 300 casos)
  --concurrent-specs <n>  specs que também rodam com -workers 4, comparando veredito e totais
                        (padrão: 3; 0 desliga)
  --baseline <arquivo>  piso dos casos medidos (padrão: golden/robust-baseline.tsv)
  --baseline-out <arquivo>   grava o piso com a medição de agora e sai
  --work <pasta>        pasta de trabalho, que precisa ser nova (padrão: .oracle-out/robust-check)
  --timeout-secs <n>    prazo por execução (padrão: 20)
  --filter <texto>      só as specs de origem cujo id contém o texto

Opções de limits-check:
  --jar <caminho>       tla2tools.jar pinado (obrigatório; o SHA-256 é conferido)
  --binary <caminho>    o tlc-rs a medir (obrigatório; compile em release)
  --java <comando>      executável do Java (padrão: java)
  --fixtures <pasta>    specs e .cfg dos cenários (padrão: xtask/limit-fixtures)
  --work <pasta>        pasta de trabalho, que precisa ser nova (padrão: .oracle-out/limits-check)
  --deadline-secs <n>   prazo de cada via que não fixa o seu (padrão: 20)
  --volume <pasta>      volume pequeno do cenário de disco cheio; sem ele, cria e monta uma imagem
                        de 8 MiB com hdiutil (sem hdiutil, o cenário é pulado com o motivo)
  --filter <texto>      só os cenários cujo id contém o texto

Opções de doctor:
  --jar <caminho>       o jar a conferir (padrão: .refs/tla2tools.jar, onde `fetch-oracle` grava)
  --java <comando>      executável do Java (padrão: java)
  --corpus <pasta>      corpus de specs (o mesmo padrão de oracle-run)
  --bench-corpus <pasta>   segundo corpus (padrão: benchmark/tlaplus-examples)
  --binary <caminho>    o binário novo (padrão: target/release/tlc-rs); ausente só avisa
  o jar do TLC 1.8.0 é sempre conferido em .refs/tla2tools-1.8.0.jar (só aviso; --jar não o muda)

Opções de fetch-oracle:
  --into <pasta>        onde gravar o jar e o primeiro corpus (padrão: .refs)
  --bench-into <pasta>  onde gravar o segundo corpus (padrão: benchmark/tlaplus-examples)
  --with-tlc18          obtém também o jar pinado do TLC 1.8.0 em <into>/tla2tools-1.8.0.jar
                        (sem valor; sem ela, só o jar 1.7.4)

Opções de help-seal e help-check:
  --texts <arquivo>     os textos da ajuda (padrão: tla-cli/src/help/agent-help.txt)
  --manifest <arquivo>  o manifesto de hashes (padrão: golden/help-seals.tsv)
  --binary <caminho>    só help-check: o tlc-rs a conferir (obrigatório)
  --work <pasta>        só help-check: pasta de trabalho, que precisa ser nova (padrão: .oracle-out/help-check)
  --timeout-secs <n>    só help-check: prazo por execução (padrão: 30)

Opções de cli-usage-oracle:
  --jar <caminho>       tla2tools.jar pinado (obrigatório; o SHA-256 é conferido)
  --java <comando>      executável do Java (padrão: java)
  --fixtures <pasta>    fixtures e cases.tsv (padrão: xtask/cli-fixtures)
  --work <pasta>        pasta de trabalho, que precisa ser nova (padrão: .oracle-out/cli-usage)
  --out <pasta>         onde gravar usage-corpus.tsv e expected/ (padrão: xtask/cli-fixtures)
  --timeout-secs <n>    prazo por execução (padrão: 60)

Opções de tlc18-oracle e tlc18-check:
  --jar <caminho>       só tlc18-oracle: tla2tools-1.8.0.jar (obrigatório; confere o SHA-256 do 1.8)
  --java <comando>      só tlc18-oracle: o executável Java (padrão: java)
  --binary <caminho>    só tlc18-check: o tlc-rs medido (obrigatório)
  --fixtures <pasta>    specs, cases.tsv, known.tsv e expected/ (padrão: xtask/tlc18-fixtures)
  --work <pasta>        pasta de trabalho, que precisa ser nova (padrão: .oracle-out/tlc18-oracle
                        ou .oracle-out/tlc18-check)
  --out <pasta>         só tlc18-oracle: onde gravar expected/ (padrão: a pasta de --fixtures)
  --outputs <pasta>     só tlc18-check: grava também o texto mascarado do tlc-rs de cada caso
  --timeout-secs <n>    prazo por execução (padrão: 60)

Opções de lexer-check, config-check, parser-check e sema-check (o gabarito é --dumps ou --manifest, nunca os dois):
  --corpus <pasta>      corpus de specs (o mesmo padrão de oracle-run)
  --manifest <arquivo>  hashes dos dumps do jar (padrão: golden/lexer-corpus.tsv,
                        golden/config-corpus.tsv ou golden/parser-corpus.tsv); dispensa o Java e
                        os dumps
  --dumps <pasta>       dumps do jar (padrão: .oracle-out/tokens, .oracle-out/configs ou
                        .oracle-out/trees); mostra a primeira linha diferente de cada arquivo
                        que diverge
  --filter <texto>, --limit <n>   como em oracle-run";

pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("oracle-run") => oracle::oracle_run(&Options::parse(args, oracle::RUN_FLAGS)?),
        Some("oracle-report") => {
            oracle::oracle_report(&Options::parse(args, oracle::REPORT_FLAGS)?)
        }
        Some("oracle-verify") => {
            oracle_verify::oracle_verify(&Options::parse(args, oracle_verify::VERIFY_FLAGS)?)
        }
        Some("token-oracle") => syntax::dump_oracle(
            DumpKind::Tokens,
            &Options::parse(args, syntax::ORACLE_FLAGS)?,
        ),
        Some("lexer-check") => syntax::dump_check(
            DumpKind::Tokens,
            &Options::parse(args, syntax::CHECK_FLAGS)?,
        ),
        Some("config-oracle") => syntax::dump_oracle(
            DumpKind::Config,
            &Options::parse(args, syntax::ORACLE_FLAGS)?,
        ),
        Some("config-check") => syntax::dump_check(
            DumpKind::Config,
            &Options::parse(args, syntax::CHECK_FLAGS)?,
        ),
        Some("tree-oracle") => {
            syntax::dump_oracle(DumpKind::Tree, &Options::parse(args, syntax::ORACLE_FLAGS)?)
        }
        Some("parser-check") => {
            syntax::dump_check(DumpKind::Tree, &Options::parse(args, syntax::CHECK_FLAGS)?)
        }
        Some("sema-oracle") => syntax::dump_oracle(
            DumpKind::Semantic,
            &Options::parse(args, syntax::ORACLE_FLAGS)?,
        ),
        Some("sema-check") => syntax::dump_check(
            DumpKind::Semantic,
            &Options::parse(args, syntax::CHECK_FLAGS)?,
        ),
        Some("eval-oracle") => syntax::dump_oracle(
            DumpKind::Eval,
            &Options::parse(args, syntax::SPEC_ORACLE_FLAGS)?,
        ),
        Some("eval-check") => {
            syntax::dump_check(DumpKind::Eval, &Options::parse(args, syntax::CHECK_FLAGS)?)
        }
        Some("intern-oracle") => syntax::dump_oracle(
            DumpKind::Intern,
            &Options::parse(args, syntax::SPEC_ORACLE_FLAGS)?,
        ),
        Some("intern-check") => syntax::dump_check(
            DumpKind::Intern,
            &Options::parse(args, syntax::CHECK_FLAGS)?,
        ),
        Some("value-oracle") => syntax::dump_oracle(
            DumpKind::Value,
            &Options::parse(args, syntax::SPEC_ORACLE_FLAGS)?,
        ),
        Some("value-run") => {
            let path = args
                .next()
                .ok_or_else(|| usage("value-run precisa do caminho de um script"))?;
            let text = std::fs::read_to_string(&path)
                .map_err(|e| crate::domain::errors::XtaskError::io(format!("lendo {path}"), e))?;
            print!(
                "{}",
                crate::infra::value_script::TlaValueScript.dump_of(&text)
            );
            Ok(())
        }
        Some("bench-check") => {
            bench_check::bench_check(&Options::parse(args, bench_check::BENCH_CHECK_FLAGS)?)
        }
        Some("robust-check") => {
            robust_check::robust_check(&Options::parse(args, robust_check::ROBUST_CHECK_FLAGS)?)
        }
        Some("limits-check") => {
            limits_check::limits_check(&Options::parse(args, limits_check::LIMITS_CHECK_FLAGS)?)
        }
        Some("check-check") => syntax::dump_check(
            DumpKind::Search,
            &Options::parse(args, syntax::CHECK_FLAGS)?,
        ),
        Some("check-oracle") => {
            check::check_oracle(&Options::parse(args, check::CHECK_ORACLE_FLAGS)?)
        }
        Some("cli-oracle") => {
            command_line::cli_oracle(&Options::parse(args, command_line::CLI_ORACLE_FLAGS)?)
        }
        Some("cli-check") => {
            binary_check::cli_check(&Options::parse(args, binary_check::CLI_CHECK_FLAGS)?)
        }
        Some("liveness-check") => liveness_check::liveness_check(&Options::parse(
            args,
            liveness_check::LIVENESS_CHECK_FLAGS,
        )?),
        Some("pcal-oracle") => pcal::pcal_oracle(&Options::parse(args, pcal::PCAL_ORACLE_FLAGS)?),
        Some("pcal-check") => pcal::pcal_check(&Options::parse(args, pcal::PCAL_CHECK_FLAGS)?),
        Some("pcal-port") => pcal::pcal_port(&Options::parse(args, pcal::PCAL_PORT_FLAGS)?),
        Some("pcal-ast-raw") => {
            pcal::pcal_ast_raw(&Options::parse(args, pcal::PCAL_AST_RAW_FLAGS)?)
        }
        Some("pcal-crc") => pcal_crc::pcal_crc(&Options::parse(args, pcal_crc::PCAL_CRC_FLAGS)?),
        Some("pcal-gen") => pcal_gen::pcal_gen(&Options::parse(args, pcal_gen::PCAL_GEN_FLAGS)?),
        Some("pcal-labels") => pcal::pcal_labels(&Options::parse(args, pcal::PCAL_LABELS_FLAGS)?),
        Some("help-seal") => {
            help_check::help_seal(&Options::parse(args, help_check::HELP_SEAL_FLAGS)?)
        }
        Some("help-check") => {
            help_check::help_check(&Options::parse(args, help_check::HELP_CHECK_FLAGS)?)
        }
        Some("cli-usage-oracle") => {
            command_line::cli_usage_oracle(&Options::parse(args, command_line::USAGE_ORACLE_FLAGS)?)
        }
        Some("tlc18-oracle") => {
            tlc18::tlc18_oracle(&Options::parse(args, tlc18::TLC18_ORACLE_FLAGS)?)
        }
        Some("tlc18-check") => tlc18::tlc18_check(&Options::parse(args, tlc18::TLC18_CHECK_FLAGS)?),
        Some("eval-run") => {
            let tla = args
                .next()
                .ok_or_else(|| usage("eval-run precisa dos caminhos do .tla e do .cfg"))?;
            let cfg = args
                .next()
                .ok_or_else(|| usage("eval-run precisa dos caminhos do .tla e do .cfg"))?;
            print!(
                "{}",
                crate::infra::tla_eval::TlaEvalDumper.dump_of_pair(
                    std::path::Path::new(&tla),
                    std::path::Path::new(&cfg),
                    ""
                )
            );
            Ok(())
        }
        Some("value-check") => {
            syntax::dump_check(DumpKind::Value, &Options::parse(args, syntax::CHECK_FLAGS)?)
        }
        Some("doctor") => doctor::doctor(&Options::parse(args, doctor::DOCTOR_FLAGS)?),
        Some("fetch-oracle") => fetch_oracle::fetch_oracle(args),
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(usage(format!("comando desconhecido: {other}\n\n{USAGE}"))),
        None => Err(usage(format!("falta o comando\n\n{USAGE}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_command_is_a_usage_error_with_exit_code_two() {
        let error = run(vec!["nada".to_string()]).expect_err("deveria falhar");
        assert_eq!(error.exit_code(), 2);
        assert!(run(vec![]).is_err());
    }

    #[test]
    fn the_usage_text_lists_every_command() {
        for command in [
            "oracle-run",
            "oracle-report",
            "oracle-verify",
            "token-oracle",
            "lexer-check",
            "config-oracle",
            "config-check",
            "tree-oracle",
            "parser-check",
            "sema-oracle",
            "sema-check",
            "eval-oracle",
            "eval-check",
            "eval-run",
            "check-oracle",
            "check-check",
            "cli-oracle",
            "cli-check",
            "bench-check",
            "robust-check",
            "limits-check",
            "doctor",
            "fetch-oracle",
            "pcal-check",
            "pcal-port",
            "pcal-labels",
            "pcal-ast-raw",
            "pcal-crc",
            "pcal-gen",
            "pcal-oracle",
            "pcal-oracle",
            "cli-usage-oracle",
            "help-seal",
            "help-check",
            "intern-oracle",
            "intern-check",
            "value-oracle",
            "value-check",
            "tlc18-oracle",
            "tlc18-check",
        ] {
            assert!(USAGE.contains(command), "{command}");
        }
    }

    #[test]
    fn the_usage_text_documents_each_flag_of_the_tlc18_commands() {
        let block = USAGE
            .split("Opções de tlc18-oracle e tlc18-check:\n")
            .nth(1)
            .and_then(|rest| rest.split("\n\n").next())
            .expect("the tlc18 options block");
        for flag in tlc18::TLC18_ORACLE_FLAGS
            .iter()
            .chain(tlc18::TLC18_CHECK_FLAGS)
        {
            assert!(block.contains(&format!("  --{flag} ")), "--{flag}");
        }
    }

    #[test]
    fn the_usage_text_documents_the_tlc18_switch_of_fetch_oracle() {
        assert!(USAGE.contains(fetch_oracle::TLC18_SWITCH));
        assert!(USAGE.contains("tla2tools-1.8.0.jar"));
        assert!(USAGE.contains(".refs/tla2tools-1.8.0.jar (só aviso"));
    }
}
