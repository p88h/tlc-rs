use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_value::error::VResult;

pub(super) const INITIAL_CAPACITY: usize = 16;

pub(super) fn successor_order(
    successors: &[(Arc<StateMut>, u64)],
    multiplier: &mut usize,
    need_generation: bool,
    stutter: Option<usize>,
) -> VResult<(Vec<usize>, Box<[u32]>, bool)> {
    let mut unique: Vec<usize> = Vec::with_capacity(successors.len());
    let mut buckets: Vec<(u64, Vec<usize>)> = Vec::new();
    let mut representative = vec![usize::MAX; successors.len()];
    let mut has_dup_fp = false;
    for index in 0..successors.len() {
        let fingerprint = successors[index].1;
        let mut duplicate = false;
        if let Some((_, bucket)) = buckets.iter().find(|(fp, _)| *fp == fingerprint) {
            for &previous in bucket {
                if same_state(&successors[index].0, &successors[previous].0)? {
                    representative[index] = previous;
                    duplicate = true;
                    break;
                }
            }
        }
        if !duplicate {
            match buckets.iter_mut().find(|(fp, _)| *fp == fingerprint) {
                Some((_, bucket)) => {
                    bucket.push(index);
                    has_dup_fp = true;
                }
                None => buckets.push((fingerprint, vec![index])),
            }
            unique.push(index);
        }
    }
    let fingerprints: Vec<u64> = unique.iter().map(|&index| successors[index].1).collect();
    let (order, length) = open_addressing_order(&fingerprints, *multiplier);
    if length > *multiplier * INITIAL_CAPACITY {
        *multiplier += 1;
    }
    let ordered: Vec<usize> = order.iter().map(|&slot| unique[slot]).collect();
    if !need_generation {
        return Ok((ordered, Box::new([]), has_dup_fp));
    }
    let mut position_in_bucket = vec![0usize; unique.len()];
    for (position, &slot) in order.iter().enumerate() {
        position_in_bucket[slot] = position;
    }
    let mut slot_of_raw = vec![usize::MAX; successors.len()];
    for (slot, &raw) in unique.iter().enumerate() {
        slot_of_raw[raw] = slot;
    }
    let position = |index: usize| {
        let raw = if representative[index] == usize::MAX {
            index
        } else {
            representative[index]
        };
        position_in_bucket[slot_of_raw[raw]] as u32
    };
    let mut generation: Vec<u32> = (0..successors.len())
        .filter(|&index| Some(index) != stutter)
        .map(position)
        .collect();
    if let Some(index) = stutter {
        generation.push(position(index));
    }
    Ok((ordered, generation.into_boxed_slice(), has_dup_fp))
}

pub(super) fn stutter_index(
    current: &StateMut,
    current_fp: u64,
    successors: &[(Arc<StateMut>, u64)],
) -> VResult<Option<usize>> {
    for (index, (state, fp)) in successors.iter().enumerate().rev() {
        if *fp == current_fp
            && (std::ptr::eq(state.as_ref(), current) || same_state(state, current)?)
        {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

pub(super) fn same_state(left: &StateMut, right: &StateMut) -> VResult<bool> {
    left.with_values(|left| {
        right.with_values(|right| {
            for (a, b) in left.iter().zip(right.iter()) {
                match (a, b) {
                    (None, None) => {}
                    (Some(a), Some(b)) if a.equals(b)? => {}
                    _ => return Ok(false),
                }
            }
            Ok(true)
        })
    })
}

pub(super) fn graph_grew(
    nodes: usize,
    nodes_at_last_check: usize,
    spent: std::time::Duration,
    total: std::time::Duration,
) -> bool {
    const THRESHOLD: f64 = 0.1;
    const RATIO: f64 = 0.2;
    if !total.is_zero() && spent.as_secs_f64() / total.as_secs_f64() > RATIO {
        return false;
    }
    if nodes_at_last_check == 0 {
        return nodes > 0;
    }
    (nodes as f64 - nodes_at_last_check as f64) / nodes_at_last_check as f64 > THRESHOLD
}

pub(super) fn open_addressing_order(
    fingerprints: &[u64],
    multiplier: usize,
) -> (Vec<usize>, usize) {
    let mut length = multiplier * INITIAL_CAPACITY;
    let mut slots: Vec<Option<usize>> = vec![None; length];
    let mut count = 0;
    let mut thresh = length / 2;
    for index in 0..fingerprints.len() {
        if count >= thresh {
            let old = std::mem::take(&mut slots);
            length = 2 * length + 1;
            thresh = length / 2;
            slots = vec![None; length];
            count = 0;
            for previous in old.into_iter().flatten() {
                place(&mut slots, length, &mut count, previous, fingerprints);
            }
        }
        place(&mut slots, length, &mut count, index, fingerprints);
    }
    (slots.into_iter().flatten().collect(), length)
}

fn place(
    slots: &mut [Option<usize>],
    length: usize,
    count: &mut usize,
    index: usize,
    fingerprints: &[u64],
) {
    let mut location = (fingerprints[index] as u32 & 0x7fff_ffff) as usize % length;
    while slots[location].is_some() {
        location = (location + 1) % length;
    }
    slots[location] = Some(index);
    *count += 1;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{graph_grew, open_addressing_order, INITIAL_CAPACITY};

    #[test]
    fn the_periodic_gate_follows_the_jar() {
        let total = Duration::from_secs(10);
        assert!(graph_grew(15, 10, Duration::ZERO, total));
        assert!(!graph_grew(11, 10, Duration::ZERO, total));
        assert!(!graph_grew(50, 10, Duration::from_secs(3), total));
        assert!(graph_grew(1, 0, Duration::ZERO, total));
        assert!(!graph_grew(0, 0, Duration::ZERO, total));
    }

    #[test]
    fn the_successor_order_is_the_set_of_states_bucket_order() {
        let done_ready = 3_704_831_839_190_128_416u64;
        let busy_busy = 2_912_705_100_357_590_717u64;
        let busy_ready = 15_112_313_704_758_804_327u64;
        let (order, length) = open_addressing_order(&[done_ready, busy_busy, busy_ready], 1);
        assert_eq!(length, INITIAL_CAPACITY);
        assert_eq!(order, vec![0, 2, 1], "baldes 0, 7 e 13");
        let (order, length) = open_addressing_order(
            &[
                done_ready,
                busy_busy,
                busy_ready,
                14_609_549_682_458_638_074u64,
                4_266_685_718_578_507_636u64,
                14_852_122_320_159_694_403u64,
                12_345_678_901_234_567_890u64,
                9_876_543_210_987_654_321u64,
                1_111_222_333_444_555_666u64,
            ],
            1,
        );
        assert_eq!(length, 2 * INITIAL_CAPACITY + 1, "dobra para 33 baldes");
        assert_eq!(order.len(), 9);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            (0..9).collect::<Vec<_>>(),
            "todos os índices, uma vez"
        );
        assert_ne!(
            order,
            (0..9).collect::<Vec<_>>(),
            "não é a ordem de geração"
        );
    }
}
