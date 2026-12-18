//! Testes do leitor de `.cfg`. Cada expectativa vem da leitura de `ModelConfig.java`; o que o
//! jar de fato faz fica por conta do dump de configurações (card CD-TLARS-002).

use super::*;

fn failure_of(text: &str) -> ConfigFailure {
    parse_config(text).expect_err("o .cfg deveria ser recusado")
}

fn int(value: i32) -> ConfigValue {
    ConfigValue::Int(value)
}

#[test]
fn an_empty_file_is_an_empty_configuration_with_deadlock_checking_on() {
    let config = parse_config("").expect("vazio");
    assert_eq!(
        config,
        ModelConfig {
            check_deadlock: true,
            ..ModelConfig::default()
        }
    );
}

#[test]
fn single_valued_keywords_and_name_lists_are_read() {
    let config = parse_config(
        "\\* comentario\nSPECIFICATION Spec\nINIT Init NEXT Next\n(* outro *)\nVIEW V SYMMETRY Sym\n\
         TYPE T TYPE_CONSTRAINT TC\nINVARIANT A B\nINVARIANTS C\nPROPERTY P PROPERTIES Q\n\
         CONSTRAINT K1 CONSTRAINTS K2\nACTION_CONSTRAINT AC ACTION_CONSTRAINTS AD\n",
    )
    .expect("válido");
    assert_eq!(config.spec, "Spec");
    assert_eq!(
        (config.init.as_str(), config.next.as_str()),
        ("Init", "Next")
    );
    assert_eq!(
        (config.view.as_str(), config.symmetry.as_str()),
        ("V", "Sym")
    );
    assert_eq!(
        (config.type_name.as_str(), config.type_constraint.as_str()),
        ("T", "TC")
    );
    assert_eq!(config.invariants, ["A", "B", "C"]);
    assert_eq!(config.properties, ["P", "Q"]);
    assert_eq!(config.constraints, ["K1", "K2"]);
    assert_eq!(config.action_constraints, ["AC", "AD"]);
}

#[test]
fn constants_cover_values_arguments_overrides_and_module_forms() {
    let config = parse_config(
        "CONSTANT N = 3 M = \"s t\" B = TRUE C <- D F(1, 2) = 007\n  S = {1, a, {2}, {}} E = [Mod] 5\n  \
         G <-[Mod] H A!B = FALSE",
    )
    .expect("válido");
    let line = |name: &str, values: Vec<ConfigValue>| ConstantLine {
        name: name.to_string(),
        values,
    };
    assert_eq!(
        config.constants,
        [
            line("N", vec![int(3)]),
            line("M", vec![ConfigValue::Str("s t".to_string())]),
            line("B", vec![ConfigValue::Bool(true)]),
            line("F", vec![int(1), int(2), int(7)]),
            line(
                "S",
                vec![ConfigValue::Set(vec![
                    int(1),
                    ConfigValue::Model("a".to_string()),
                    ConfigValue::Set(vec![int(2)]),
                    ConfigValue::Set(vec![]),
                ])]
            ),
            line("A!B", vec![ConfigValue::Bool(false)]),
        ]
    );
    assert_eq!(config.overrides.get("C").map(String::as_str), Some("D"));
    assert_eq!(config.mod_constants["Mod"], [line("E", vec![int(5)])]);
    assert_eq!(config.mod_overrides["Mod"]["G"], "H");
}

#[test]
fn a_keyword_ends_the_section_and_the_next_one_starts() {
    let config = parse_config("CONSTANT N = 1\nINVARIANT Inv\nCONSTANT M = 2").expect("válido");
    assert_eq!(config.constants.len(), 2);
    assert_eq!(config.invariants, ["Inv"]);
}

#[test]
fn keywords_given_twice_missing_their_identifier_or_unknown_are_config_errors() {
    let message = |text: &str| {
        let failure = failure_of(text);
        assert_eq!(failure.kind, FailureKind::ConfigFile, "{failure}");
        failure.message
    };
    assert_eq!(
        message("INIT A\nINIT B"),
        "TLC found an error in the configuration file at line 2\nThe keyword INIT appeared twice."
    );
    assert_eq!(
        message("NEXT"),
        "TLC found an error in the configuration file at line 1\nThe keyword NEXT was not followed by an identifier."
    );
    assert_eq!(
        message("\n\nFOO"),
        "TLC found an error in the configuration file at line 3\nIt was expecting a keyword, but did not find it."
    );
    assert_eq!(
        message("CONSTANT N 3"),
        "TLC found an error in the configuration file at line 1\nIt was expecting = or <-, but did not find it."
    );
    assert_eq!(
        message("CONSTANT N <-"),
        "TLC found an error in the configuration file at line 1\nExpected an identifier after <-."
    );
    assert_eq!(
        message("CONSTANT N = {1 2}"),
        "TLC found an error in the configuration file at line 1\nIt was expecting }, but did not find it."
    );
    assert_eq!(
        message("CONSTANT\nF(1 = 2"),
        "TLC found an error in the configuration file at line 1\n",
        "CFG_GENERAL usa a linha da palavra-chave CONSTANT"
    );
}

#[test]
fn check_deadlock_takes_true_or_false_once() {
    assert!(
        !parse_config("CHECK_DEADLOCK FALSE")
            .expect("válido")
            .check_deadlock
    );
    assert!(
        parse_config("CHECK_DEADLOCK TRUE")
            .expect("válido")
            .check_deadlock
    );
    assert!(failure_of("CHECK_DEADLOCK TRUE CHECK_DEADLOCK FALSE")
        .message
        .ends_with("The keyword CHECK_DEADLOCK appeared twice."));
    assert!(failure_of("CHECK_DEADLOCK maybe")
        .message
        .ends_with("It was expecting TRUE or FALSE, but did not find it."));
}

#[test]
fn the_lexer_refusing_text_silently_ends_the_file() {
    // `;` não é token de TLA+: `getNextToken` o transforma em fim de arquivo e a leitura para ali.
    let config = parse_config("INIT Init\n; NEXT Next").expect("truncado, não recusado");
    assert_eq!((config.init.as_str(), config.next.as_str()), ("Init", ""));
}

#[test]
fn a_refused_token_where_text_is_compared_throws_a_null_pointer() {
    assert_eq!(failure_of("CONSTANT N ;").kind, FailureKind::NullPointer);
    // A mensagem que o JDK 27 põe no NPE útil do `tt.image.equals` (medida no jar pinado com a
    // mutação `unicode-cfg`): o port a imprime depois de `java.lang.NullPointerException`.
    assert_eq!(
        failure_of("CONSTANT N ;").message,
        "Cannot invoke \"String.equals(Object)\" because \"tt.image\" is null"
    );
    assert_eq!(
        failure_of("CONSTANT N = {1 ;").kind,
        FailureKind::NullPointer
    );
    assert_eq!(failure_of("CONSTANT N = ;").kind, FailureKind::NullPointer);
    assert_eq!(
        failure_of("CONSTANT N = [Mod ;").kind,
        FailureKind::NullPointer
    );
}

#[test]
fn numbers_go_through_integer_parse_int() {
    let failure = failure_of("CONSTANT N = \\b101");
    assert_eq!(failure.kind, FailureKind::NumberFormat);
    assert_eq!(failure.message, "For input string: \"\\b101\"");
    assert_eq!(
        failure_of("CONSTANT N = 99999999999").kind,
        FailureKind::NumberFormat
    );
    assert_eq!(
        parse_config("CONSTANT N = 2147483647")
            .expect("o maior int")
            .constants[0]
            .values,
        [int(i32::MAX)]
    );
}

#[test]
fn any_other_symbol_is_a_model_value_even_punctuation() {
    let config = parse_config("CONSTANT N = )").expect("válido");
    assert_eq!(
        config.constants[0].values,
        [ConfigValue::Model(")".to_string())]
    );
}

#[test]
fn postconditions_are_a_name_list_as_in_tlc_1_8() {
    let config =
        parse_config("SPECIFICATION Spec\nPOSTCONDITION A B\nPOSTCONDITIONS C\nINVARIANT I\n")
            .expect("a configuration with postconditions");
    assert_eq!(config.postconditions, vec!["A", "B", "C"]);
    assert_eq!(config.invariants, vec!["I"]);
}
