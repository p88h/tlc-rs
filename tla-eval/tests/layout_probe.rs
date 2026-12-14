use std::path::PathBuf;

use tla_eval::dump::{layout_probe, LayoutProbe, LayoutProbeRequest};

const SPEC: &str = r#"---- MODULE Typed ----
EXTENDS Naturals
VARIABLES n, flag, f, r, s, t
Procs == {"p", "q"}
TypeOK == /\ n \in 0..3
          /\ flag \in BOOLEAN
          /\ f \in [Procs -> 0..2]
          /\ r \in [lo : 0..1, hi : {"a", "b"}]
          /\ s \in SUBSET {1, 2, 3}
          /\ t \in (0..1) \X BOOLEAN
Init == /\ n = 0 /\ flag = FALSE /\ f = [p \in Procs |-> 0]
        /\ r = [lo |-> 0, hi |-> "a"] /\ s = {} /\ t = <<0, FALSE>>
Bump == /\ n < 3 /\ n' = n + 1
        /\ UNCHANGED <<flag, f, r, s, t>>
Flip == /\ flag' = ~flag /\ t' = <<t[1], ~t[2]>>
        /\ UNCHANGED <<n, f, r, s>>
Set1 == \E p \in Procs : f[p] < 2 /\ f' = [f EXCEPT ![p] = f[p] + 1]
        /\ UNCHANGED <<n, flag, r, s, t>>
Grow == \E e \in 1..3 : e \notin s /\ s' = s \cup {e}
        /\ UNCHANGED <<n, flag, f, r, t>>
Swap == r' = [r EXCEPT !.hi = IF r.hi = "a" THEN "b" ELSE "a"]
        /\ UNCHANGED <<n, flag, f, s, t>>
Next == Bump \/ Flip \/ Set1 \/ Grow \/ Swap
Spec == Init /\ [][Next]_<<n, flag, f, r, s, t>>
====
"#;

fn write_spec(name: &str, cfg: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("tla-layout-probe-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create dir");
    let tla = dir.join("Typed.tla");
    let cfg_path = dir.join("Typed.cfg");
    std::fs::write(&tla, SPEC).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    (tla, cfg_path)
}

#[test]
fn every_state_round_trips_with_the_value_fingerprint() {
    let (tla, cfg) = write_spec("ok", "SPECIFICATION Spec\nINVARIANT TypeOK\n");
    match layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 5000,
        learn: 0,
        flat: false,
        engine: None,
        bench: 0,
    }) {
        LayoutProbe::Checked {
            states,
            outside,
            mismatches,
            slots,
            ..
        } => {
            assert!(states > 100, "states: {states}");
            assert_eq!((outside, mismatches.len()), (0, 0), "{mismatches:?}");
            assert!(slots > 8, "slots: {slots}");
        }
        other => panic!("unexpected probe result: {other:?}"),
    }
}

#[test]
fn a_variable_without_a_type_invariant_is_refused_by_name() {
    let (tla, cfg) = write_spec("none", "SPECIFICATION Spec\n");
    match layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 100,
        learn: 0,
        flat: false,
        engine: None,
        bench: 0,
    }) {
        LayoutProbe::Refused(refusals) => {
            assert_eq!(refusals.len(), 6, "{refusals:?}");
            assert!(refusals[0].reason.contains("no invariant"), "{refusals:?}");
        }
        other => panic!("unexpected probe result: {other:?}"),
    }
}

#[test]
fn a_learned_layout_round_trips_every_state_without_a_type_invariant() {
    let (tla, cfg) = write_spec("learn", "SPECIFICATION Spec\n");
    match layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 5000,
        learn: 5000,
        flat: false,
        engine: None,
        bench: 0,
    }) {
        LayoutProbe::Checked {
            states,
            outside,
            mismatches,
            learned,
            ..
        } => {
            assert!(learned && states > 100, "states: {states}");
            assert_eq!((outside, mismatches.len()), (0, 0), "{mismatches:?}");
        }
        other => panic!("unexpected probe result: {other:?}"),
    }
}

#[test]
fn a_state_outside_the_learned_layout_is_counted_not_hidden() {
    let (tla, cfg) = write_spec("guard", "SPECIFICATION Spec\n");
    match layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 5000,
        learn: 3,
        flat: false,
        engine: None,
        bench: 0,
    }) {
        LayoutProbe::Checked {
            outside,
            mismatches,
            learned,
            ..
        } => {
            assert!(learned && outside > 0, "outside: {outside}");
            assert!(
                mismatches.iter().all(|m| m.starts_with("outside:")),
                "{mismatches:?}"
            );
        }
        other => panic!("unexpected probe result: {other:?}"),
    }
}
