use std::path::Path;
use std::process::{Command, Output};

fn run(engine: Option<&str>, extra: &[&str]) -> Output {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../xtask/check-fixtures");
    let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
    command
        .current_dir(dir)
        .args(["-workers", "1", "-config", "Diamond.cfg"])
        .args(extra)
        .arg("Diamond");
    for (name, _) in std::env::vars() {
        if name.starts_with("TLCRS_") {
            command.env_remove(name);
        }
    }
    if let Some(value) = engine {
        command.env("TLCRS_ENGINE", value);
    }
    command.output().expect("run tlc-rs")
}

fn text(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn the_default_engine_is_the_interpreter_and_writes_no_engine_line() {
    let (_, err) = text(&run(None, &[]));
    assert!(!err.contains("tlc-rs engine:"), "{err}");
    let (_, err) = text(&run(Some("interp"), &[]));
    assert!(!err.contains("tlc-rs engine:"), "{err}");
}

#[test]
fn the_flat_engine_reports_itself_and_keeps_the_verdict() {
    let reference = run(Some("interp"), &[]);
    let flat = run(Some("flat"), &[]);
    assert_eq!(reference.status.code(), flat.status.code());
    let (_, err) = text(&flat);
    assert!(err.contains("tlc-rs engine: flat"), "{err}");
    assert!(err.contains("interpreted-states=0"), "{err}");
}

#[test]
fn the_engine_facts_reach_the_llm_report() {
    let output = run(Some("flat"), &["--tlcrs-llm=-"]);
    let (out, _) = text(&output);
    assert!(out.contains("\tengine=flat-interp\t"), "{out}");
    assert!(out.contains("\tengine_refused=-"), "{out}");
}

#[test]
fn a_bad_engine_value_is_a_usage_error() {
    let output = run(Some("turbo"), &[]);
    assert_eq!(output.status.code(), Some(1));
    let (out, err) = text(&output);
    assert!(
        format!("{out}{err}")
            .contains("TLCRS_ENGINE requires 'interp', 'auto', 'flat' or 'metal', not 'turbo'."),
        "{out}{err}"
    );
}
