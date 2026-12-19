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
        "layout-check",
        "flat-check",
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
