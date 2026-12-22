use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct CaseDir {
    dir: PathBuf,
}

impl CaseDir {
    fn new(label: &str, tla_name: &str, tla: &str, cfg_name: &str, cfg: &str) -> CaseDir {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("random-state-id-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test folder");
        fs::write(dir.join(tla_name), tla).expect("write tla");
        fs::write(dir.join(cfg_name), cfg).expect("write cfg");
        CaseDir { dir }
    }

    fn run(&self, extra_args: &[&str]) -> (Option<i32>, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        cmd.current_dir(&self.dir).args(extra_args);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                cmd.env_remove(name);
            }
        }
        let out = cmd.output().expect("run tlc-rs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

impl Drop for CaseDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const REPLAY_DRAW_SPEC: &str = r#"---- MODULE ReplayDraw ----
EXTENDS Integers, TLC
VARIABLE x, y
Init == /\ x = 0 /\ y = 0
Next == /\ PrintT(<<"DRAW", RandomElement(1..1000000)>>)
        /\ x' = 1
        /\ y' = 2
Spec == Init /\ [][Next]_<<x, y>>
Inv == x = y
====
"#;

const STATE_RANDOM_ABA: &str = r#"---- MODULE StateRandomAba ----
EXTENDS Naturals, TLC
VARIABLES x, step, draw
Init == x \in 1..128 /\ step = 0 /\ draw = 0
Next ==
    /\ step = 0
    /\ step' = 1
    /\ x' = x
    /\ draw' = IF x % 2 = 1 THEN RandomElement(1..1000000) ELSE 0
Inv == TRUE
====
"#;

fn parse_draw_lines(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("<<\"DRAW\","))
        .map(str::to_owned)
        .collect()
}

fn parse_step_one_draws(path: &Path) -> BTreeMap<i64, i64> {
    let text = fs::read_to_string(path).expect("read dump file");
    let mut pairs = BTreeMap::new();
    let mut cur_x = None;
    let mut cur_step = None;
    let mut cur_draw = None;
    let flush = |x: &mut Option<i64>,
                 step: &mut Option<i64>,
                 draw: &mut Option<i64>,
                 out: &mut BTreeMap<i64, i64>| {
        if *step == Some(1) {
            if let (Some(xv), Some(dv)) = (*x, *draw) {
                out.insert(xv, dv);
            }
        }
        *x = None;
        *step = None;
        *draw = None;
    };
    for line in text.lines() {
        let s = line.trim();
        if s.starts_with("State ") {
            flush(&mut cur_x, &mut cur_step, &mut cur_draw, &mut pairs);
        } else if let Some(v) = s.strip_prefix("/\\ x = ") {
            cur_x = v.trim().parse().ok();
        } else if let Some(v) = s.strip_prefix("/\\ step = ") {
            cur_step = v.trim().parse().ok();
        } else if let Some(v) = s.strip_prefix("/\\ draw = ") {
            cur_draw = v.trim().parse().ok();
        }
    }
    flush(&mut cur_x, &mut cur_step, &mut cur_draw, &mut pairs);
    pairs
}

#[test]
fn random_element_level_one_replay_keeps_state_identity() {
    let cfg = "SPECIFICATION Spec\nINVARIANT Inv\n";
    let case = CaseDir::new(
        "replay-draw",
        "ReplayDraw.tla",
        REPLAY_DRAW_SPEC,
        "ReplayDraw.cfg",
        cfg,
    );
    let (code, stdout, stderr) = case.run(&[
        "-workers",
        "1",
        "-fp",
        "0",
        "-seed",
        "1",
        "-noGenerateSpecTE",
        "-config",
        "ReplayDraw.cfg",
        "ReplayDraw.tla",
    ]);
    assert_eq!(code, Some(12), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("Error: Invariant Inv is violated."),
        "{stdout}\n{stderr}"
    );
    let draws = parse_draw_lines(&stdout);
    assert_eq!(draws.len(), 2, "expected search + replay draws: {stdout}");
    assert_ne!(
        draws[0], draws[1],
        "replay must keep TLCStateRandom stream without re-seeding: {draws:?}"
    );
}

#[test]
fn slab_queue_conditional_random_element_avoids_pointer_aba() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let case = CaseDir::new(
        "aba-seq",
        "StateRandomAba.tla",
        STATE_RANDOM_ABA,
        "StateRandomAba.cfg",
        cfg,
    );
    let (code, stdout, stderr) = case.run(&[
        "-workers",
        "1",
        "-fp",
        "0",
        "-seed",
        "1",
        "-noGenerateSpecTE",
        "-dump",
        "seq.dump",
        "-config",
        "StateRandomAba.cfg",
        "StateRandomAba.tla",
    ]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("256 states generated, 256 distinct states found"),
        "{stdout}\n{stderr}"
    );
    let seq_draws = parse_step_one_draws(&case.dir.join("seq.dump"));
    assert_eq!(seq_draws.len(), 128);
    let odd_unique: BTreeSet<i64> = seq_draws
        .iter()
        .filter(|(&x, _)| x % 2 == 1)
        .map(|(_, &d)| d)
        .collect();
    assert!(odd_unique.len() > 60, "expected distinct random draws");

    let solo_tla = STATE_RANDOM_ABA.replace("x \\in 1..128", "x = 65");
    let solo = CaseDir::new(
        "aba-solo-65",
        "StateRandomAba.tla",
        &solo_tla,
        "StateRandomAba.cfg",
        cfg,
    );
    let (code, stdout, stderr) = solo.run(&[
        "-workers",
        "1",
        "-fp",
        "0",
        "-seed",
        "1",
        "-noGenerateSpecTE",
        "-dump",
        "solo.dump",
        "-config",
        "StateRandomAba.cfg",
        "StateRandomAba.tla",
    ]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let solo_draws = parse_step_one_draws(&solo.dir.join("solo.dump"));
    assert_eq!(solo_draws.get(&65), seq_draws.get(&65));

    let expected_seq: Vec<String> = (1..=128).map(|x| seq_draws[&x].to_string()).collect();
    let par_tla = format!(
        "---- MODULE StateRandomAbaPar ----\n\
         EXTENDS Naturals, Sequences, TLC\n\
         VARIABLES x, step, draw\n\
         Expected == <<{}>>\n\
         Init == x \\in 1..128 /\\ step = 0 /\\ draw = 0\n\
         Next ==\n\
             /\\ step = 0\n\
             /\\ step' = 1\n\
             /\\ x' = x\n\
             /\\ draw' = IF x % 2 = 1 THEN RandomElement(1..1000000) ELSE 0\n\
         Inv == step = 1 => draw = Expected[x]\n\
         ====\n",
        expected_seq.join(", ")
    );
    let par = CaseDir::new(
        "aba-par",
        "StateRandomAbaPar.tla",
        &par_tla,
        "StateRandomAbaPar.cfg",
        cfg,
    );
    let (code, stdout, stderr) = par.run(&[
        "-workers",
        "4",
        "-fp",
        "0",
        "-seed",
        "1",
        "-noGenerateSpecTE",
        "-config",
        "StateRandomAbaPar.cfg",
        "StateRandomAbaPar.tla",
    ]);
    assert_eq!(code, Some(0), "parallel w=4\n{stdout}\n{stderr}");
    assert!(
        stdout.contains("256 states generated, 256 distinct states found"),
        "parallel w=4\n{stdout}\n{stderr}"
    );
}
