use std::collections::BTreeSet;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use tla_value::{Fp64, Value};

use crate::context::Context;
use crate::lock::lock;
use crate::spec::{construct, SpecSource};
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, Tool};

static NEXT_ID: AtomicU32 = AtomicU32::new(0);

fn build_tool(tla: &str, cfg: &str, ext_mode: bool) -> (Tool, tla_intern::Exclusive) {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    let dir = std::env::temp_dir().join(format!(
        "tlcrs-acomp-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("M.tla"), tla).expect("write tla");
    let source = SpecSource {
        spec_dir: dir,
        root_name: "M".to_string(),
        config_text: cfg.to_string(),
        standard_modules: None,
    };
    let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construct");
    tool.set_ext_mode(ext_mode);
    (tool, gate)
}

fn next_u64(seed: &mut u64) -> u64 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    x
}

fn relation_to_tla(rel: &[Vec<bool>]) -> String {
    let mut pairs = Vec::new();
    for (i, row) in rel.iter().enumerate() {
        for (j, &bit) in row.iter().enumerate() {
            if bit {
                pairs.push(format!("(x = {i} /\\ x' = {j})"));
            }
        }
    }
    if pairs.is_empty() {
        "FALSE".to_string()
    } else {
        pairs.join(" \\/ ")
    }
}

fn mat_mul(a: &[Vec<bool>], b: &[Vec<bool>]) -> Vec<Vec<bool>> {
    let n = a.len();
    let mut out = vec![vec![false; n]; n];
    for i in 0..n {
        for k in 0..n {
            if a[i][k] {
                for j in 0..n {
                    if b[k][j] {
                        out[i][j] = true;
                    }
                }
            }
        }
    }
    out
}

#[allow(clippy::needless_range_loop)]
fn transitive_closure(r: &[Vec<bool>]) -> Vec<Vec<bool>> {
    let n = r.len();
    let mut reach = r.to_vec();
    for k in 0..n {
        for i in 0..n {
            if reach[i][k] {
                for j in 0..n {
                    if reach[k][j] {
                        reach[i][j] = true;
                    }
                }
            }
        }
    }
    reach
}

struct CollectInts(BTreeSet<i32>);

impl NextStateFunctor for CollectInts {
    fn add_next(
        &mut self,
        _current: &State,
        _action: &crate::action::Action,
        successor: Arc<StateMut>,
    ) -> tla_value::error::VResult<()> {
        if let Some(Value::Int(v)) = successor.value_at(0) {
            self.0.insert(*v);
        }
        Ok(())
    }
}

fn expected_row(mat: &[Vec<bool>], i: usize) -> BTreeSet<i32> {
    mat[i]
        .iter()
        .enumerate()
        .filter(|&(_, &bit)| bit)
        .map(|(j, _)| j as i32)
        .collect()
}

#[test]
fn cdot_and_closures_match_boolean_relation_matrix_oracle() {
    let mut rng = 0xAC0D_BEEF_1234_9876u64;
    for case in 0..12 {
        let n = 3 + (next_u64(&mut rng) as usize % 3);
        let mut ra = vec![vec![false; n]; n];
        let mut rb = vec![vec![false; n]; n];
        for i in 0..n {
            for j in 0..n {
                ra[i][j] = next_u64(&mut rng).is_multiple_of(3);
                rb[i][j] = next_u64(&mut rng).is_multiple_of(3);
            }
        }
        let rab = mat_mul(&ra, &rb);
        let ra_plus = transitive_closure(&ra);
        let act_a = relation_to_tla(&ra);
        let act_b = relation_to_tla(&rb);
        let mut invs = Vec::new();
        for t in 0..n {
            invs.push(format!(
                "Reach{t} == ENABLED (PlusL \\/ FALSE /\\ x' = {t})"
            ));
        }
        let tla = format!(
            concat!(
                "---- MODULE M ----\n",
                "EXTENDS Naturals\n",
                "VARIABLE x\n",
                "Init == x \\in 0..{}\n",
                "ActA == {}\n",
                "ActB == {}\n",
                "Comp == ActA \\cdot ActB\n",
                "RECURSIVE PlusL\n",
                "PlusL == ActA \\/ (ActA \\cdot PlusL)\n",
                "RECURSIVE PlusR\n",
                "PlusR == ActA \\/ (PlusR \\cdot ActA)\n",
                "Next == Comp\n",
                "====\n"
            ),
            n - 1,
            act_a,
            act_b
        );
        let _ = invs;
        let cfg = "INIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\n";
        let (tool, _gate) = build_tool(&tla, cfg, true);
        let mut actions = lock(&tool.spec).actions.clone();
        let next_action = actions.pop().expect("next action");
        let _ = next_action;
        for i in 0..n {
            let s0 = State::Mut(Arc::new(StateMut::from_values(vec![Value::Int(i as i32)])));
            let mut got = CollectInts(BTreeSet::new());
            tool.get_next_states(&mut got, &s0).expect("next comp");
            assert_eq!(got.0, expected_row(&rab, i), "case={case} comp i={i}");
        }
        for (i, rab_row) in rab.iter().enumerate() {
            let s0 = State::Mut(Arc::new(StateMut::from_values(vec![Value::Int(i as i32)])));
            for (j, &expected_bit) in rab_row.iter().enumerate() {
                let s1 = State::Mut(Arc::new(StateMut::from_values(vec![Value::Int(j as i32)])));
                let comp_val = tool
                    .eval(
                        lock(&tool.spec).actions[0].pred,
                        &Context::empty(),
                        &s0,
                        Some(&s1),
                        0,
                    )
                    .expect("eval comp");
                assert!(
                    matches!(comp_val, Value::Bool(b) if b == expected_bit),
                    "case={case} eval comp {i}->{j}: got {comp_val:?}"
                );
            }
        }
        drop(_gate);
        for op_name in ["PlusL", "PlusR"] {
            let body = if op_name == "PlusL" {
                "ActA \\/ (ActA \\cdot PlusL)"
            } else {
                "ActA \\/ (PlusR \\cdot ActA)"
            };
            let tla_cl = format!(
                concat!(
                    "---- MODULE M ----\n",
                    "EXTENDS Naturals\n",
                    "VARIABLE x\n",
                    "Init == x \\in 0..{}\n",
                    "ActA == {}\n",
                    "RECURSIVE {}\n",
                    "{} == {}\n",
                    "Next == {}\n",
                    "EnOp == ENABLED {}\n",
                    "====\n"
                ),
                n - 1,
                act_a,
                op_name,
                op_name,
                body,
                op_name,
                op_name,
            );
            let cfg_cl = "INIT Init\nNEXT Next\nINVARIANT EnOp\nCHECK_DEADLOCK FALSE\n";
            let (tool_cl, _gate2) = build_tool(&tla_cl, cfg_cl, true);
            let en_pred = lock(&tool_cl.spec).invariants[0].0.pred;
            for i in 0..n {
                let s0 = State::Mut(Arc::new(StateMut::from_values(vec![Value::Int(i as i32)])));
                let mut got = CollectInts(BTreeSet::new());
                tool_cl
                    .get_next_states(&mut got, &s0)
                    .expect("next closure");
                assert_eq!(
                    got.0,
                    expected_row(&ra_plus, i),
                    "case={case} {op_name} i={i}"
                );
                let en = tool_cl
                    .eval(en_pred, &Context::empty(), &s0, None, 0)
                    .expect("enabled closure");
                let any_out = ra_plus[i].iter().any(|&b| b);
                assert!(
                    matches!(en, Value::Bool(b) if b == any_out),
                    "case={case} enabled {op_name} i={i} got={en:?} expected={any_out}"
                );
            }
        }
    }
}

#[test]
fn cdot_classic_mode_keeps_java_error() {
    let tla = concat!(
        "---- MODULE M ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == (x' = x + 1) \\cdot (x' = x + 1)\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\n";
    let (tool, _gate) = build_tool(tla, cfg, false);
    let s0 = State::Mut(Arc::new(StateMut::from_values(vec![Value::Int(0)])));
    let mut got = CollectInts(BTreeSet::new());
    let err = tool
        .get_next_states(&mut got, &s0)
        .expect_err("classic error");
    assert_eq!(
        err.message,
        "The current version of TLC does not support action composition."
    );
}
