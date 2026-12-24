//! O que a busca escreve na saída (as chamadas a `MP` no `ModelChecker` e no `TLCTrace`), na ordem em que o jar escreve. O texto vai para o buffer de saída de `tla-msg`, que o `tla-eval` já usa; a linha de comando (card 007) o lê dali.
//!
//! Derivado de `tlc2/tool/ModelChecker.java`, `TLCTrace.java`, `tlc2/output/MP.java` e `StatePrinter.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::{clock, ec, sink};
use tla_value::error::{ErrorClass, ValueError};

use crate::probability;
use crate::store::{FingerprintSet, OutDegree};

/// A mensagem da parada por um limite de execução (card 019), fora da conta do limite de saída.
pub fn limit_reached(hit: &tla_msg::limits::Hit) {
    tla_msg::limits::unmetered(|| {
        sink::println(&hit.message());
        if let Some(place) = tla_msg::slow::stuck() {
            sink::println(&format!("Stopped inside: {place}."));
        }
    });
}

/// `TLC_COMPUTING_INIT`: o aviso de que os estados iniciais começam a ser calculados.
pub fn computing_initial_states() {
    sink::print_message(ec::TLC_COMPUTING_INIT, &[]);
}

/// `TLC_COMPUTING_INIT_PROGRESS`: "Computed N initial states...", a cada potência de dois.
pub fn computing_initial_states_progress(count: u64) {
    sink::print_message(ec::TLC_COMPUTING_INIT_PROGRESS, &[count.to_string()]);
}

/// `TLC_INIT_GENERATED1` e `TLC_INIT_GENERATED2`: "Finished computing initial states", com a hora
/// em que terminou.
pub fn initial_states_generated(generated: u64, distinct: usize) {
    let plural = if generated == 1 { "" } else { "s" };
    let now = clock::now();
    if generated as usize == distinct {
        sink::print_message_text_with(
            ec::TLC_INIT_GENERATED1,
            &format!(
                "Finished computing initial states: {generated} distinct state{plural} generated at {now}."
            ),
            &[generated.to_string(), plural.to_string()],
        );
    } else {
        sink::print_message_text_with(
            ec::TLC_INIT_GENERATED2,
            &format!(
                "Finished computing initial states: {generated} state{plural} generated, with {distinct} of them distinct at {now}."
            ),
            &[
                generated.to_string(),
                plural.to_string(),
                distinct.to_string(),
            ],
        );
    }
}

/// `TLC_INIT_GENERATED4`, a linha do DFID: `N states generated, with M of them distinct.`, sem a
/// hora (o jar não a imprime neste caminho) e sempre com as duas contagens.
pub fn initial_states_generated_dfid(generated: u64, distinct: usize) {
    sink::print_message(
        ec::TLC_INIT_GENERATED4,
        &[generated.to_string(), distinct.to_string()],
    );
}

/// `TLC_PROGRESS_START_STATS_DFID`: o começo de um nível, antes de explorá-lo.
pub fn starting_level(level: i32, generated: u64, distinct: usize) {
    sink::print_message(
        ec::TLC_PROGRESS_START_STATS_DFID,
        &[
            level.to_string(),
            generated.to_string(),
            distinct.to_string(),
        ],
    );
}

/// `TLC_STATS_DFID`: os totais do DFID, sem a fila.
pub fn totals_dfid(generated: u64, distinct: usize) {
    sink::print_message(
        ec::TLC_STATS_DFID,
        &[generated.to_string(), distinct.to_string()],
    );
}

/// `TLC_PROGRESS_STATS_DFID`: no modo `-tool` o jar antecipa a linha de progresso, no formato da
/// busca em largura, com `-1` no nível e na fila (o DFID não tem nenhum dos dois).
pub fn progress_dfid(generated: u64, distinct: usize) {
    sink::print_message_text_with(
        ec::TLC_PROGRESS_STATS_DFID,
        &format!(
            "Progress(-1) at {}: {generated} states generated, {distinct} distinct states found, -1 states left on queue.",
            clock::now()
        ),
        &[generated.to_string(), distinct.to_string()],
    );
}

/// `reportSuccess(distinct, distance, generated)` do `AbstractChecker`: a frase de sucesso com as
/// duas estimativas **sempre** (a otimista e a da distância mínima entre impressões).
pub fn success_dfid(distinct: usize, generated: u64, distance: i64) {
    const HEAD: &str = "Model checking completed. No error has been found.\n  Estimates of the probability that TLC did not check all reachable states\n  because two distinct states had the same fingerprint:\n";
    let (optimistic, observed) = if distinct as u64 == generated && generated == 0 {
        ("val = 0.0".to_string(), "val = 0.0".to_string())
    } else {
        let optimistic = format!(
            "val = {}",
            probability::probability_to_string(
                probability::optimistic(distinct as u64, generated),
                2
            )
        );
        let observed = format!(
            "val = {}",
            probability::probability_to_string(probability::observed(distance), 2)
        );
        (optimistic, observed)
    };
    sink::print_message_text_with(
        ec::TLC_SUCCESS,
        &format!(
            "{HEAD}  calculated (optimistic):  {optimistic}\n  based on the actual fingerprints:  {observed}"
        ),
        &[optimistic, observed],
    );
}

/// `TLC_STATS`: os totais da busca.
pub fn totals(generated: u64, distinct: usize, queue: usize) {
    sink::print_message(
        ec::TLC_STATS,
        &[
            generated.to_string(),
            distinct.to_string(),
            queue.to_string(),
        ],
    );
}

/// `TLC_SEARCH_DEPTH`: a profundidade, só quando a busca terminou "com sucesso" para o jar.
pub fn depth(level: u32) {
    sink::print_message(ec::TLC_SEARCH_DEPTH, &[level.to_string()]);
}

/// `reportSuccess(FPSet, numOfGenStates)`: a frase de sucesso e as estimativas de colisão de
/// impressão digital. Com a probabilidade otimista abaixo de 1E-10 o jar não calcula a observada.
pub fn success(distinct: usize, generated: u64, fingerprints: &FingerprintSet) {
    let distinct = distinct as u64;
    let optimistic_probability = probability::optimistic(distinct, generated);
    let optimistic_text = format!(
        "val = {}",
        probability::probability_to_string(optimistic_probability, 2)
    );
    let mut text = String::from(
        "Model checking completed. No error has been found.\n  Estimates of the probability that TLC did not check all reachable states\n  because two distinct states had the same fingerprint:\n",
    );
    text.push_str(&format!("  calculated (optimistic):  {optimistic_text}"));
    let mut parameters = vec![optimistic_text];
    if optimistic_probability >= 1e-10 {
        let observed = format!(
            "val = {}",
            probability::probability_to_string(
                probability::observed(fingerprints.min_distance()),
                2
            )
        );
        text.push_str(&format!(
            "\n  based on the actual fingerprints:  {observed}"
        ));
        parameters.push(observed);
    }
    sink::print_message_text_with(ec::TLC_SUCCESS, &text, &parameters);
}

/// `TLC_STATE_GRAPH_OUTDEGREE`, só quando houve amostras (o grau de saída dos estados expandidos).
pub fn outdegree(statistics: &OutDegree) {
    if statistics.observations() > 0 {
        sink::print_message(
            ec::TLC_STATE_GRAPH_OUTDEGREE,
            &statistics.message_parameters(),
        );
    }
}

/// `StatePrinter.printState(info, lastState, num)`: `State N: <info>` e o texto do estado, pelo
/// `MP.printState` (`TLC_STATE_PRINT2`), que no modo `-tool` embrulha a mensagem na classe do
/// estado. A impressão digital é o quarto parâmetro do jar; ela só aparece no texto com a
/// propriedade `MP.noDebug`, e vai assim mesmo para o rastro do `-debug` e para o protocolo.
pub fn state(number: u64, info: &str, text: &str, fingerprint: u64) {
    sink::print_state(
        ec::TLC_STATE_PRINT2,
        &[
            number.to_string(),
            info.to_string(),
            text.to_string(),
            (fingerprint as i64).to_string(),
        ],
    );
}
/// O texto do estado da busca em profundidade (`StatePrinter.printState(state, num)`).
pub fn dfid_state(number: u64, text: &str) {
    sink::print_state(
        ec::TLC_STATE_PRINT1,
        &[number.to_string(), text.to_string()],
    );
}

/// `TLC_LIVE_IMPLIED`: quantos ramos a negação das propriedades virou.
pub fn implied_branches(branches: usize) {
    sink::println(&format!(
        "Implied-temporal checking--satisfiability problem has {branches} branches."
    ));
}

/// `TLC_CHECKING_TEMPORAL_PROPS`: `%3%` é o prefixo de ramos, `%1%` o espaço (completo ou não)
/// e `%2%` a soma dos nós dos grafos de comportamento (`LiveCheck.java:200`).
pub fn checking_temporal_props(complete: bool, nodes: usize, solutions: usize) {
    let space = if complete { "complete" } else { "current" };
    let branches = if solutions == 1 {
        String::new()
    } else {
        format!("{solutions} branches of ")
    };
    sink::println(&format!(
        "Checking {branches}temporal properties for the {space} state space with {nodes} total distinct states at ({})",
        clock::now()
    ));
}

/// `TLC_CHECKING_TEMPORAL_PROPS_END`: o tempo da checagem, no formato
/// `convertRuntimeToHumanReadable` (`TLC.java:1209`).
pub fn checking_temporal_props_end(elapsed_ms: u64) {
    sink::println(&format!(
        "Finished checking temporal properties in {} at {}",
        human_runtime(elapsed_ms),
        clock::now()
    ));
}

/// `TLC.convertRuntimeToHumanReadable`: `ss's'`, `mm'min' ss's'`, `HH'h' mm'min'` ou `D'd' HH'h'`.
fn human_runtime(runtime_ms: u64) -> String {
    let seconds = runtime_ms / 1000;
    if runtime_ms > 86_400_000 {
        format!(
            "{}d {:02}h",
            runtime_ms / 86_400_000,
            (runtime_ms % 86_400_000) / 3_600_000
        )
    } else if runtime_ms > 3_600_000 {
        format!("{:02}h {:02}min", seconds / 3600, (seconds % 3600) / 60)
    } else if runtime_ms > 60_000 {
        format!("{:02}min {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{:02}s", seconds)
    }
}
/// `StatePrinter.printStutteringState`: `MP.printState(TLC_STATE_PRINT3, [num + 1])`, cujo texto é
/// `"%1%: Stuttering"` (`MP.java:1265-1267` + `TLAConstants.STUTTERING`).
pub fn stuttering(number: u64) {
    sink::println(&format!("State {number}: Stuttering"));
}

/// `StatePrinter.printBackToState` no modo sem `-tool`: `MP.printMessage(TLC_BACK_TO_STATE)`, cujo
/// texto é `"Back to state %1%: %2%"` (`MP.java:564-582`).
pub fn back_to_state(number: u64, info: &str) {
    // O texto do jar termina com `\n` (`MP.java:579`); o `println` acrescenta outro, então sai a
    // linha em branco que o jar mostra antes do fim da checagem.
    sink::println(&format!("Back to state {number}: {info}\n"));
}

/// `MP.printError(EC.GENERAL, throwable)`: o aviso de exceção inesperada (`ECGeneralMsg` com a
/// causa vazia). A classe é a da exceção de Java; uma exceção sem mensagem leva a pilha de
/// chamadas no jar, e isso não se reproduz.
pub fn unexpected_exception(java_class: &str, message: Option<&str>) -> i32 {
    let mut text = String::from("TLC threw an unexpected exception.");
    text.push_str("\nThis was probably caused by an error in the spec or model.");
    text.push_str("\nSee the User Output or TLC Console for clues to what happened.");
    text.push_str(&format!("\nThe exception was a {java_class}\n"));
    if let Some(message) = message {
        text.push_str(&format!(": {message}"));
    }
    sink::print_error(ec::GENERAL, &[text])
}

/// O que `TLC.process` faz com uma exceção de valor que escapou do que ele chamou (a construção
/// do avaliador, ou o texto de um estado que falha dentro de um tratamento de erro): um
/// `TLCRuntimeException` com parâmetros imprime a mensagem e devolve o código dele; qualquer outra
/// exceção é o aviso geral e o código geral.
pub fn escaped(error: &ValueError) -> i32 {
    match error.class {
        ErrorClass::TlcRuntime if error.code != ec::GENERAL => {
            sink::println(&format!("Error: {}", error.message));
            error.code
        }
        ErrorClass::TlcRuntime => {
            unexpected_exception("java.lang.RuntimeException", Some(&error.message))
        }
        class => unexpected_exception(class.java_name(), Some(&error.message)),
    }
}

pub fn general_failure(error: &ValueError) -> i32 {
    match error.class {
        ErrorClass::TlcRuntime => {
            unexpected_exception("java.lang.RuntimeException", Some(&error.message))
        }
        ErrorClass::JavaPanic => {
            let (class, message) = error
                .message
                .split_once(": ")
                .unwrap_or((&error.message, ""));
            unexpected_exception(&format!("java.lang.{class}"), Some(message))
        }
        class => unexpected_exception(class.java_name(), Some(&error.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Vec<String> {
        sink::take()
    }

    /// Troca a hora do fim das linhas de estados iniciais por `<NOW>`.
    fn without_time(lines: Vec<String>) -> Vec<String> {
        lines
            .into_iter()
            .map(|line| match line.rsplit_once(" at ") {
                Some((head, tail)) if tail.len() == 20 => format!("{head} at <NOW>."),
                _ => line,
            })
            .collect()
    }

    #[test]
    fn the_two_forms_of_the_initial_states_line() {
        sink::reset();
        initial_states_generated(1, 1);
        initial_states_generated(5, 5);
        initial_states_generated(6, 4);
        assert_eq!(
            without_time(lines()),
            [
                "Finished computing initial states: 1 distinct state generated at <NOW>.",
                "Finished computing initial states: 5 distinct states generated at <NOW>.",
                "Finished computing initial states: 6 states generated, with 4 of them distinct at <NOW>."
            ]
        );
    }

    #[test]
    fn the_success_block_has_the_optimistic_estimate_and_the_observed_one_only_for_large_runs() {
        sink::reset();
        let mut fingerprints = FingerprintSet::new();
        for fp in [10, 25, 30, 90] {
            let _ = fingerprints.put(fp);
        }
        success(4, 6, &fingerprints);
        // 4 estados distintos e 6 gerados: o jar escreveu 4.3E-19 e só a linha otimista.
        success(100_000, 200_000, &fingerprints);
        success(0, 0, &fingerprints);
        let texts = lines();
        assert_eq!(
            texts[0],
            "Model checking completed. No error has been found.\n  Estimates of the probability that TLC did not check all reachable states\n  because two distinct states had the same fingerprint:\n  calculated (optimistic):  val = 4.3E-19"
        );
        assert!(
            texts[1].ends_with("  calculated (optimistic):  val = 5.4E-10\n  based on the actual fingerprints:  val = .2"),
            "{}",
            texts[1]
        );
        assert!(
            texts[2].ends_with("calculated (optimistic):  val = 0.0"),
            "{}",
            texts[2]
        );
    }

    #[test]
    fn the_outdegree_line_needs_samples() {
        sink::reset();
        let mut statistics = OutDegree::new();
        outdegree(&statistics);
        assert!(lines().is_empty());
        for sample in [2, 1, 1, 0] {
            statistics.add_sample(sample);
        }
        outdegree(&statistics);
        assert_eq!(
            lines(),
            ["The average outdegree of the complete state graph is 1 (minimum is 0, the maximum 2 and the 95th percentile is 2)."]
        );
    }

    #[test]
    fn totals_depth_and_state_use_the_catalog_texts_of_the_jar() {
        sink::reset();
        totals(3, 2, 1);
        depth(2);
        state(1, "<Initial predicate>", "x = 0\n", 7);
        assert_eq!(
            lines(),
            [
                "3 states generated, 2 distinct states found, 1 states left on queue.",
                "The depth of the complete state graph search is 2.",
                "State 1: <Initial predicate>\nx = 0\n",
            ]
        );
    }

    /// O texto sem `-tool`: o `TLC_STATE_PRINT2` da busca em largura e o `TLC_STATE_PRINT1` da busca
    /// em profundidade, que é só o número e o texto do estado. O embrulho do protocolo do Toolbox
    /// (classe `STATE`) é conferido em `tla-msg`, onde a bandeira `-tool` é da thread do teste.
    #[test]
    fn the_two_trace_state_forms_are_the_jar_texts() {
        sink::reset();
        state(
            2,
            "<Next line 5, col 9 to line 5, col 18 of module Violation>",
            "x = 1\n",
            11,
        );
        dfid_state(1, "x = 0\n");
        assert_eq!(
            lines(),
            [
                "State 2: <Next line 5, col 9 to line 5, col 18 of module Violation>\nx = 1\n",
                "State 1:\nx = 0\n",
            ]
        );
    }

    #[test]
    fn the_unexpected_exception_message_names_the_java_class_and_the_message() {
        sink::reset();
        let code = unexpected_exception(
            "java.lang.RuntimeException",
            Some("tlc2.tool.EvalException: x"),
        );
        assert_eq!(code, ec::GENERAL);
        assert_eq!(
            lines(),
            ["Error: TLC threw an unexpected exception.\nThis was probably caused by an error in the spec or model.\nSee the User Output or TLC Console for clues to what happened.\nThe exception was a java.lang.RuntimeException\n: tlc2.tool.EvalException: x"]
        );
    }

    #[test]
    fn an_escaped_runtime_exception_with_a_code_prints_its_message_and_returns_its_code() {
        sink::reset();
        let error = ValueError::fail_code(2178, "SUBSET 1..36");
        let expected = format!("Error: {}", error.message);
        assert_eq!(escaped(&error), 2178);
        assert_eq!(lines(), [expected]);
    }

    #[test]
    fn an_escaped_exception_without_a_code_or_of_another_class_is_the_unexpected_exception() {
        sink::reset();
        assert_eq!(escaped(&ValueError::fail("boom")), ec::GENERAL);
        let general = lines();
        assert_eq!(general.len(), 1);
        assert!(general[0].starts_with("Error: TLC threw an unexpected exception."));
        assert!(general[0].ends_with("The exception was a java.lang.RuntimeException\n: boom"));
        let other = ValueError::eval(2109, &["x".to_string()]);
        let class = other.class.java_name();
        assert_eq!(escaped(&other), ec::GENERAL);
        let printed = lines();
        assert!(
            printed[0].contains(&format!("The exception was a {class}\n")),
            "{printed:?}"
        );
    }
}
