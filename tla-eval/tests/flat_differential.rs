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

fn write_spec() -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tla-flat-differential-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create dir");
    let tla = dir.join("Flat.tla");
    let cfg = dir.join("Flat.cfg");
    std::fs::write(&tla, SPEC).expect("write tla");
    std::fs::write(&cfg, "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n").expect("write cfg");
    (tla, cfg)
}

fn run(learn: usize) -> LayoutProbe {
    let (tla, cfg) = write_spec();
    layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 5000,
        learn,
        flat: true,
    })
}

fn assert_equal(probe: LayoutProbe) {
    let LayoutProbe::Checked { states, flat, .. } = probe else {
        panic!("probe did not check: {probe:?}");
    };
    let report = flat.expect("flat report");
    assert!(report.compiled, "{:?}", report.refusals);
    assert!(report.diffs.is_empty(), "{:?}", report.diffs);
    assert_eq!(report.compared, states);
    assert!(report.successors > states);
    assert_eq!(report.holds, 2 * states);
}

#[test]
fn the_flat_engine_matches_the_interpreter_with_a_declared_layout() {
    assert_equal(run(0));
}

#[test]
fn the_flat_engine_matches_the_interpreter_with_a_learned_layout() {
    assert_equal(run(5000));
}
