use super::*;

#[test]
fn the_status_bits_and_the_alternating_level_follow_the_jar() {
    let mut levels = Levels::new();
    levels.insert_initial(10);
    assert_eq!(levels.get(10), 4);
    levels.inc_level();
    assert_eq!(levels.level, 2);
    assert_eq!(levels.leveled, 2);
    let new = levels.set_status(11, NEW);
    assert_eq!(new, NEW);
    assert_eq!(levels.get(11), (2 << 2) | 2);
    assert!(levels.is_completed(levels.get(11)));
    assert!(!levels.is_completed(levels.get(10)));
    assert!(levels.is_leaf(NEW));
    levels.set_leveled(10);
    assert!(levels.is_completed(levels.get(10)));
    levels.set_status(10, DONE);
    assert!(levels.is_completed(levels.get(10)));
}

#[test]
fn check_fps_is_the_minimum_distance_between_the_stored_fingerprints() {
    let mut levels = Levels::new();
    for fp in [1u64, 3, 100] {
        levels.insert_initial(fp);
    }
    assert_eq!(levels.check_fps(), 2);
    let mut one = Levels::new();
    one.insert_initial(7);
    assert_eq!(one.check_fps(), i64::MAX);
}
