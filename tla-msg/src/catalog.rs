//! O texto de cada código de mensagem, com os marcadores `%1%`, `%2%`... dos parâmetros.
//!
//! Derivado de `tlc2/output/MP.java (`getMessage0`)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::ec;
use crate::generated::mp_catalog::simple_template;
use crate::tlc18;

/// O texto do código (`MP.getMessage0`), com os marcadores dos parâmetros ainda no lugar. Os
/// códigos de um texto só vêm do catálogo gerado; os que dependem do número de parâmetros estão
/// aqui. Um código que o catálogo não tem devolve o texto de "código não achado" do próprio `MP`.
pub fn template(code: i32, parameters: &[String]) -> String {
    let n = parameters.len();
    match code {
        ec::GENERAL => {
            // o erro geral se adapta ao número de parâmetros
            (1..=n).map(|i| format!("%{i}%")).collect()
        }
        // `MP.java:1258-1264`: com a propriedade `MP.noDebug` o texto ganha a impressão digital no
        // fim; sem ela (o normal) o quarto parâmetro é ignorado. É o modelo do traço da busca em
        // largura (o da busca em profundidade é o `TLC_STATE_PRINT1`).
        ec::TLC_STATE_PRINT2 => "%1%: %2%\n%3%".to_string(),
        ec::TLC_STATE_NOT_COMPLETELY_SPECIFIED_NEXT => match n {
            3 => "Successor state is not completely specified by action %1% of the next-state relation. The following variable%2% not assigned: %3%.\n".to_string(),
            2 => "Successor state is not completely specified by the next-state action. The following variable%1% not assigned: %2%.\n".to_string(),
            _ => "Successor state is not completely specified by the next-state action.\n".to_string(),
        },
        ec::TLC_INVARIANT_VIOLATED_LEVEL => {
            let mut text = "The invariant %1% is not a state predicate (one with no primes or temporal operators).".to_string();
            if n > 1 {
                text.push_str(
                    "\nNote that a bug can cause TLC to incorrectly report this error.\n\
                     If you believe your TLA+ or PlusCal specification to be correct,\n\
                     please check if this bug described in LevelNode.java starting at line 590ff affects you.",
                );
            }
            text
        }
        ec::TLC_INVARIANT_EVALUATION_FAILED => match n {
            1 => "Evaluating invariant %1% failed.".to_string(),
            2 => "Evaluating invariant %1% failed.\n%2%".to_string(),
            _ => String::new(),
        },
        ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED => match n {
            1 => "Evaluating action property %1% failed.".to_string(),
            2 => "Evaluating action property %1% failed.\n%2%".to_string(),
            _ => String::new(),
        },
        ec::TLC_LIVE_CANNOT_HANDLE_FORMULA => {
            if n > 1 {
                "TLC cannot handle the temporal formula %1%:\n%2%".to_string()
            } else {
                "TLC cannot handle the temporal formula %1%".to_string()
            }
        }
        ec::TLC_CONFIG_ID_REQUIRES_NO_ARG => match n {
            1 => "TLC requires %1% not to take any argument.".to_string(),
            2 => "TLC requires %1% not to take any argument, but one was given: %2%".to_string(),
            _ => String::new(),
        },
        tlc18::TLC_POSTCONDITION_FALSE => "Postcondition %1% at %2% is false.".to_string(),
        tlc18::TLC_POSTCONDITION_EVALUATION_ERROR => "Evaluating postcondition %1% at %2% failed.\n%3%".to_string(),
        ec::TLC_FEATURE_LIVENESS_CONSTRAINTS => "Declaring state or action constraints during liveness checking is dangerous: Please read section 14.3.5 on page 247 of Specifying Systems (https://lamport.azurewebsites.net/tla/book.html) and optionally the discussion at https://discuss.tlapl.us/msg00994.html for more details.".to_string(),
        other => match simple_template(other) {
            Some(text) => text.to_string(),
            None => "Wrong invocation of TLC error printer. Error code not found.".to_string(),
        },
    }
}
