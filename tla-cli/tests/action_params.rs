use std::fs;

mod common;
use common::*;

const SPEC: &str = "---- MODULE TraceParams ----\nEXTENDS Naturals\nCONSTANTS Procs\nVARIABLES c\nInit == c = [p \\in Procs |-> 0]\nStep(p) == c' = [c EXCEPT ![p] = c[p] + 1]\nNext == \\E p \\in Procs : Step(p)\nSpec == Init /\\ [][Next]_c\nInv == \\A p \\in Procs : c[p] < 2\n====\n";
const CFG: &str = "CONSTANTS\n  Procs = {p1, p2}\nSPECIFICATION Spec\nINVARIANT Inv\n";
const MULTI: &str = "---- MODULE MultiParams ----\nEXTENDS Naturals, FiniteSets\nCONSTANTS Procs\nVARIABLES box\nInit == box = {}\nSend(p, m, k) == box' = box \\cup {<<p, m, k>>}\nNext == \\E p \\in Procs, m \\in {\"a line 3, col 4\"}, k \\in 1..2 : Send(p, m, k)\nSpec == Init /\\ [][Next]_box /\\ WF_box(Next)\nLive == <>(Cardinality(box) > 100)\n====\n";
const MULTI_CFG: &str = "CONSTANTS\n  Procs = {p1}\nSPECIFICATION Spec\nPROPERTY Live\n";
const PLAIN: &str = "State 2: <Step line 6, col 12 to line 6, col 42 of module TraceParams>";
const WITH: &str = "State 2: <Step(p1) line 6, col 12 to line 6, col 42 of module TraceParams>";

fn world(label: &str) -> World {
    let world = World::new(label);
    fs::write(world.work.join("TraceParams.tla"), SPEC).unwrap();
    fs::write(world.work.join("TraceParams.cfg"), CFG).unwrap();
    fs::write(world.work.join("MultiParams.tla"), MULTI).unwrap();
    fs::write(world.work.join("MultiParams.cfg"), MULTI_CFG).unwrap();
    world
}

fn check(world: &World, extra: &[&str]) -> std::process::Output {
    let mut args = extra.to_vec();
    args.extend(["-workers", "1", "-fp", "0", "-seed", "1", "TraceParams.tla"]);
    world.run(&args)
}

#[test]
fn default_trace_headers_keep_byte_parity_without_parameters() {
    let world = world("params-off");
    let output = check(&world, &[]);
    assert_eq!(code(&output), 12, "{}", text(&output));
    assert!(text(&output).contains(PLAIN), "{}", text(&output));
    assert!(!text(&output).contains("Step(p1)"));
    let off = check(&world, &["--tlcrs-action-params=off"]);
    assert_eq!(masked(&text(&output)), masked(&text(&off)));
}

#[test]
fn the_option_and_the_variable_show_the_bound_parameters() {
    let world = world("params-on");
    let on = check(&world, &["--tlcrs-action-params"]);
    assert_eq!(code(&on), 12);
    assert!(text(&on).contains(WITH), "{}", text(&on));
    let mut command = world.command(&["-fp", "0", "-seed", "1", "TraceParams.tla"]);
    command.env("TLCRS_ACTION_PARAMS", "1");
    let env = command.output().unwrap();
    assert_eq!(masked(&text(&on)), masked(&text(&env)));
    let mut command = world.command(&["--tlcrs-action-params=off", "TraceParams.tla"]);
    command.env("TLCRS_ACTION_PARAMS", "1");
    assert!(text(&command.output().unwrap()).contains(PLAIN));
}

#[test]
fn several_parameters_join_with_a_comma_in_liveness_traces_and_reports() {
    let world = world("params-multi");
    let args = [
        "--tlcrs-action-params",
        "-fp",
        "0",
        "-seed",
        "1",
        "MultiParams.tla",
    ];
    let output = world.run(&args);
    assert_eq!(code(&output), 13, "{}", text(&output));
    assert!(
        text(&output).contains("<Send(p1,\"a line 3, col 4\",1) line 6, col 18 to line 6, col 46 of module MultiParams>"),
        "{}",
        text(&output)
    );
    let llm = world.run(&[
        "--tlcrs-action-params",
        "--tlcrs-llm",
        "-fp",
        "0",
        "-seed",
        "1",
        "TraceParams.tla",
    ]);
    assert!(
        text(&llm).contains("STEP_DELTA\t2\tStep(p1)\tTraceParams.tla:6:12"),
        "{}",
        text(&llm)
    );
    let json = world.run(&[
        "--tlcrs-action-params",
        "--tlcrs-trace-json",
        "-fp",
        "0",
        "-seed",
        "1",
        "MultiParams.tla",
    ]);
    assert!(
        text(&json).contains("\"action\": \"Send(p1,\\\"a line 3, col 4\\\",1)\", \"span\": \"MultiParams.tla:6:18\""),
        "{}",
        text(&json)
    );
}

#[test]
fn an_invalid_value_is_a_usage_error() {
    let world = world("params-bad");
    let output = check(&world, &["--tlcrs-action-params=maybe"]);
    assert_eq!(code(&output), 1);
    assert!(text(&output).contains("--tlcrs-action-params requires 'on', 'off', '1' or '0'."));
}
