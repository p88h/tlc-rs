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

const NONDET: &str = r#"---- MODULE NonDet ----
EXTENDS Integers
VARIABLES n, g, s
Procs == {"p", "q"}
Level == {"lo", "hi"}
TypeOK == /\ n \in 0..5
          /\ g \in [Procs -> Level]
          /\ s \in SUBSET Procs
Init == /\ n = 0
        /\ g = [p \in Procs |-> "lo"]
        /\ s = {}
Pick == /\ n' \in {1, 3, 5}
        /\ g' \in [Procs -> Level]
        /\ s' \in SUBSET Procs
Climb == /\ n' \in {m \in 0..5 : m > n}
         /\ UNCHANGED <<g, s>>
Dead == /\ n' \in {m \in 0..5 : m > 5}
        /\ UNCHANGED <<g, s>>
Next == Pick \/ Climb \/ Dead
Spec == Init /\ [][Next]_<<n, g, s>>
====
"#;

const SEQS: &str = r#"---- MODULE Seqs ----
EXTENDS Integers, Sequences
VARIABLES q, out
TypeOK == out \in 0..3
Bounded == Len(q) <= 3
Init == q = <<>> /\ out = 0
Enq == /\ Len(q) < 3
       /\ \E v \in 0..3 : q' = Append(q, v)
       /\ UNCHANGED out
Deq == /\ q # <<>>
       /\ out' = Head(q)
       /\ q' = Tail(q)
Cat == /\ Len(q) = 1
       /\ q' = q \o <<out>>
       /\ UNCHANGED out
Lit == /\ q = <<>>
       /\ q' = <<out, out>>
       /\ UNCHANGED out
Idx == /\ Len(q) >= 2
       /\ out' = q[2]
       /\ UNCHANGED q
Next == Enq \/ Deq \/ Cat \/ Lit \/ Idx
Spec == Init /\ [][Next]_<<q, out>>
====
"#;

const UNIONS: &str = r#"---- MODULE Unions ----
EXTENDS Integers, Sequences
Procs == {"a", "b", "c"}
VARIABLES kind, t, stack, out, b
TypeOK == /\ kind \in {"none", "proc", "set"}
          /\ out \in 0..3
Linked == kind = "proc" => b[t] \in BOOLEAN
Pending == kind = "set" => t # {}
Init == /\ kind = "none" /\ t = "none" /\ stack = <<>> /\ out = 0
        /\ b = [p \in Procs |-> FALSE]
Share == /\ kind = "none" /\ kind' = "set" /\ t' = Procs \ {"a"}
         /\ UNCHANGED <<stack, out, b>>
Choose == /\ kind = "none"
          /\ \E p \in Procs : kind' = "proc" /\ t' = p
          /\ UNCHANGED <<stack, out, b>>
Mark == /\ kind = "proc"
        /\ b' = [b EXCEPT ![t] = TRUE]
        /\ kind' = "none" /\ t' = "none"
        /\ UNCHANGED <<stack, out>>
Drain == /\ kind = "set"
         /\ \E j \in t : /\ t' = t \ {j}
                         /\ kind' = IF t \ {j} = {} THEN "none" ELSE "set"
         /\ UNCHANGED <<stack, out, b>>
PushX == /\ Len(stack) < 2
         /\ stack' = Append(stack, [pc |-> "x", n |-> out])
         /\ UNCHANGED <<kind, t, out, b>>
PushY == /\ Len(stack) < 2
         /\ stack' = Append(stack, [pc |-> "y"])
         /\ UNCHANGED <<kind, t, out, b>>
Pop == /\ stack # <<>>
       /\ out' = IF Head(stack).pc = "x" THEN Head(stack).n ELSE 3
       /\ stack' = Tail(stack)
       /\ UNCHANGED <<kind, t, b>>
Next == Share \/ Choose \/ Mark \/ Drain \/ PushX \/ PushY \/ Pop
Spec == Init /\ [][Next]_<<kind, t, stack, out, b>>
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
        engine: None,
        bench: 0,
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
fn the_bench_pass_times_the_engine_on_the_states_it_compared() {
    let (tla, cfg) = write_spec(
        "Flat",
        77,
        SPEC,
        "SPECIFICATION Spec\nINVARIANT TypeOK Safe\n",
    );
    let probe = layout_probe(LayoutProbeRequest {
        tla,
        cfg,
        max_states: 5000,
        learn: 0,
        flat: true,
        engine: None,
        bench: 20,
    });
    let LayoutProbe::Checked { flat, .. } = probe else {
        panic!("probe did not check: {probe:?}");
    };
    let bench = flat.expect("flat report").bench.expect("bench report");
    assert_eq!(bench.states, 20);
    assert_eq!(bench.dropped, 0);
    assert!(bench.successors >= bench.states);
    assert_eq!(bench.invariants, 2);
    assert!(bench.summary().contains("next_ratio="));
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

#[test]
fn the_flat_engine_matches_the_interpreter_on_nondeterministic_assignment() {
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    assert_checked(probe("NonDet", NONDET, cfg, 0), 1);
}

#[test]
fn the_flat_engine_matches_the_interpreter_on_nondeterministic_assignment_when_learned() {
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\n";
    assert_checked(probe("NonDet", NONDET, cfg, 5000), 1);
}

#[test]
fn the_flat_engine_matches_the_interpreter_on_sequences() {
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK Bounded\n";
    assert_checked(probe("Seqs", SEQS, cfg, 5000), 2);
}

#[test]
fn the_flat_engine_matches_the_interpreter_on_union_values() {
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK Linked Pending\n";
    assert_checked(probe("Unions", UNIONS, cfg, 5000), 3);
}
