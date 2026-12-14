use std::path::PathBuf;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};

const SPEC: &str = r#"---- MODULE Flat ----
VARIABLES flag, f, r, s
Procs == {"p", "q"}
Level == {"lo", "mid", "hi"}
TypeOK == /\ flag \in BOOLEAN
          /\ f \in [Procs -> Level]
          /\ r \in [kind : Level, on : BOOLEAN]
          /\ s \in SUBSET Procs
Init == /\ flag = FALSE /\ f = [p \in Procs |-> "lo"]
        /\ r = [kind |-> "lo", on |-> FALSE] /\ s = {}
Flip == /\ flag' = ~flag
        /\ UNCHANGED <<f, r, s>>
Raise == \E p \in Procs : /\ f[p] = "lo"
                          /\ f' = [f EXCEPT ![p] = "mid"]
                          /\ UNCHANGED <<flag, r, s>>
Top == \E p \in Procs : /\ f[p] = "mid"
                        /\ f' = [f EXCEPT ![p] = "hi"]
                        /\ s' = s \cup {p}
                        /\ UNCHANGED <<flag, r>>
Mark == /\ r' = [r EXCEPT !.on = ~r.on, !.kind = IF r.on THEN "lo" ELSE "hi"]
        /\ UNCHANGED <<flag, f, s>>
Next == Flip \/ Raise \/ Top \/ Mark
Spec == Init /\ [][Next]_<<flag, f, r, s>>
Safe == \A p \in s : f[p] = "hi"
====
"#;

const ARITH: &str = r#"---- MODULE Arith ----
EXTENDS Integers
VARIABLES n, m
Floor == 0..4
Dist[a, b \in Floor] == IF a >= b THEN a - b ELSE b - a
TypeOK == n \in 0..8 /\ m \in 0..8
Init == n = 0 /\ m = 0
Inc == /\ n < 8
       /\ n' = n + 1
       /\ UNCHANGED m
Dbl == /\ n * 2 <= 8
       /\ n' = n * 2
       /\ UNCHANGED m
Mod3 == /\ m' = (n % 3) + (n \div 3)
        /\ UNCHANGED n
Grow == \E f \in Floor : /\ f > n
                         /\ n' = f
                         /\ UNCHANGED m
Pick == LET big == {y \in Floor : y > m}
        IN /\ \E y \in big : TRUE
           /\ LET c == CHOOSE y \in big : TRUE
              IN /\ m' = c + Dist[c, 1]
                 /\ UNCHANGED n
Stuck == /\ ~ENABLED Inc
         /\ UNCHANGED <<n, m>>
Lazy == LET z == 1 \div (n - n)
        IN /\ n > 100
           /\ n' = z
           /\ UNCHANGED m
Next == Inc \/ Dbl \/ Mod3 \/ Grow \/ Pick \/ Stuck \/ Lazy
Spec == Init /\ [][Next]_<<n, m>>
Small == m <= 8
====
"#;

fn write_spec(name: &str, learn: usize, spec: &str, cfg_text: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tla-flat-{name}-{learn}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create dir");
    let tla = dir.join(format!("{name}.tla"));
    let cfg = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla, spec).expect("write tla");
    std::fs::write(&cfg, cfg_text).expect("write cfg");
    (tla, cfg)
}

fn run(learn: usize) -> LayoutProbe {
    probe(
        "Flat",
        SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n",
        learn,
    )
}

fn probe(name: &str, spec: &str, cfg_text: &str, learn: usize) -> LayoutProbe {
    let (tla, cfg) = write_spec(name, learn, spec, cfg_text);
    layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 5000,
        learn,
        flat: true,
    })
}

fn assert_equal(probe: LayoutProbe) {
    assert_checked(probe, 2);
}

fn assert_checked(probe: LayoutProbe, invariants: usize) {
    let LayoutProbe::Checked { states, flat, .. } = probe else {
        panic!("probe did not check: {probe:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert_eq!(report.compared, states);
    assert!(report.successors > states);
    assert_eq!(report.holds, invariants * states);
}

#[test]
fn the_flat_engine_matches_the_interpreter_with_a_declared_layout() {
    assert_equal(run(0));
}

#[test]
fn the_flat_engine_matches_the_interpreter_with_a_learned_layout() {
    assert_equal(run(5000));
}

#[test]
fn the_flat_engine_matches_the_interpreter_on_arithmetic_choose_and_enabled() {
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK Small\n";
    assert_checked(probe("Arith", ARITH, cfg, 0), 2);
}

#[test]
fn the_flat_engine_matches_the_interpreter_on_arithmetic_with_a_learned_layout() {
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK Small\n";
    assert_checked(probe("Arith", ARITH, cfg, 5000), 2);
}
