use std::sync::atomic::{AtomicU64, Ordering};

use tla_check::{process, Outcome, ProcessOptions, ProcessRequest};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn distinct_states_from_output() -> u64 {
    let output: Vec<String> = tla_msg::sink::take()
        .iter()
        .flat_map(|text| text.lines().map(str::to_string))
        .collect();
    let line = output
        .iter()
        .find(|line| line.contains(" distinct states found"))
        .expect("summary line with distinct states");
    let after_comma = line.split(',').nth(1).expect("distinct clause");
    after_comma
        .split_whitespace()
        .next()
        .expect("distinct count")
        .parse()
        .expect("numeric distinct count")
}

fn run_repro(pool: usize) -> (Outcome, u64) {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tlcrs-barrier-141-{}-{id}-{pool}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let tla = dir.join("Repro141L2.tla");
    let cfg = dir.join("Repro141L2.cfg");
    std::fs::write(
        &tla,
        "\
---- MODULE Repro141L2 ----
EXTENDS Naturals, TLC
VARIABLE pc, x

Init == pc \\in {\"slow\", \"fast\"} /\\ x = 0

Slow ==
  /\\ pc = \"slow\"
  /\\ ~(\\E a \\in 1..250 : \\E b \\in 1..250 : a + b < 0)
  /\\ pc' = \"target\"
  /\\ x' = 0

Fast ==
  /\\ pc = \"fast\"
  /\\ pc' = \"mid\"
  /\\ x' = 0

Mid ==
  /\\ pc = \"mid\"
  /\\ pc' = \"target\"
  /\\ x' = 0

Fan ==
  /\\ pc = \"target\"
  /\\ x = 0
  /\\ x' \\in 1..50
  /\\ pc' = \"tail\"

Next == Slow \\/ Fast \\/ Mid \\/ Fan
LevelConstraint == TLCGet(\"level\") <= 2
====
",
    )
    .expect("write tla");
    std::fs::write(
        &cfg,
        "INIT Init\nNEXT Next\nCONSTRAINT LevelConstraint\nCHECK_DEADLOCK FALSE\n",
    )
    .expect("write cfg");
    let outcome = process(&ProcessRequest {
        tla,
        cfg,
        cfg_display: "Repro141L2.cfg".to_string(),
        standard_modules: None,
        options: ProcessOptions {
            pool,
            workers: pool,
            ..ProcessOptions::default()
        },
    });
    let distinct = distinct_states_from_output();
    let _ = std::fs::remove_dir_all(&dir);
    (outcome, distinct)
}

#[test]
fn parallel_level_barrier_preserves_exact_states_for_tlc_get_level() {
    let (seq_outcome, seq_distinct) = run_repro(1);
    assert_eq!(seq_outcome, Outcome::Finished(0));
    assert_eq!(seq_distinct, 54);
    for iter in 0..5 {
        let (par_outcome, par_distinct) = run_repro(4);
        assert_eq!(par_outcome, Outcome::Finished(0), "iter {iter}");
        assert_eq!(par_distinct, 54, "iter {iter}");
    }
}
