use tla_check::{process, Outcome, ProcessOptions, ProcessRequest};

const TLC_TEMPORAL_PROPERTY_VIOLATED: i32 = 2116;

fn verdict(name: &str, fp_index: usize, workers: usize) -> Outcome {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let outcome = process(&ProcessRequest {
        tla: dir.join(format!("{name}.tla")),
        cfg: dir.join(format!("{name}.cfg")),
        cfg_display: format!("{name}.cfg"),
        standard_modules: None,
        options: ProcessOptions {
            fp_index,
            workers,
            ..ProcessOptions::default()
        },
    });
    tla_msg::sink::take();
    outcome
}

#[test]
fn parallel_edges_to_an_unexpanded_state_keep_their_own_action_checks() {
    for fp_index in [0, 3, 5, 7, 10, 12] {
        for workers in [1, 2, 4] {
            assert_eq!(
                verdict("LivenessSymmetryOrder", fp_index, workers),
                Outcome::Finished(TLC_TEMPORAL_PROPERTY_VIOLATED),
                "fp {fp_index}, {workers} workers"
            );
        }
    }
}

#[test]
fn the_symmetry_model_verdict_follows_the_fingerprint_like_tlc() {
    for workers in [1, 2, 4] {
        for (fp_index, code) in [
            (0, 0),
            (80, TLC_TEMPORAL_PROPERTY_VIOLATED),
            (86, TLC_TEMPORAL_PROPERTY_VIOLATED),
            (1, 0),
        ] {
            assert_eq!(
                verdict("LivenessSymmetryMC", fp_index, workers),
                Outcome::Finished(code),
                "fp {fp_index}, {workers} workers"
            );
        }
    }
}

#[test]
fn a_view_successor_inconsistent_with_the_tableau_does_not_hide_its_twin() {
    for fp_index in [0, 1, 14, 30, 37, 78] {
        for workers in [1, 2, 4] {
            assert_eq!(
                verdict("LivenessViewOrder", fp_index, workers),
                Outcome::Finished(TLC_TEMPORAL_PROPERTY_VIOLATED),
                "fp {fp_index}, {workers} workers"
            );
        }
    }
}
