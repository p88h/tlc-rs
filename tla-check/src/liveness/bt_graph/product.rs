use crate::liveness::be_graph::BEGraph;
use crate::liveness::tb_graph::{TBGraph, TBGraphNode};
use crate::liveness::LiveExpr;

use super::bits::{CheckBits, CheckMask};
use super::index::ProductIndex;
use super::{BTGraph, BtLink, BtNode};

#[derive(Clone, Default)]
struct StateProducts {
    inline: [u32; 4],
    len: u8,
    extra: Vec<u32>,
}

impl StateProducts {
    #[inline]
    fn len(&self) -> usize {
        self.len as usize + self.extra.len()
    }

    #[inline]
    fn get(&self, pos: usize) -> usize {
        if pos < 4 {
            self.inline[pos] as usize
        } else {
            self.extra[pos - 4] as usize
        }
    }

    #[inline]
    fn push(&mut self, idx: usize) {
        if (self.len as usize) < 4 {
            self.inline[self.len as usize] = idx as u32;
            self.len += 1;
        } else {
            self.extra.push(idx as u32);
        }
    }
}

struct TableauMasks {
    positive: CheckMask,
    negative: CheckMask,
}

impl TableauMasks {
    fn compile(tableau: &TBGraph, state_bin: &[LiveExpr]) -> Vec<TableauMasks> {
        let mut out = Vec::with_capacity(tableau.len());
        for index in 0..tableau.len() {
            let mut pos = Vec::new();
            let mut neg = Vec::new();
            for predicate in tableau.get_node(index).state_preds() {
                match predicate {
                    LiveExpr::State(..) | LiveExpr::StateEnabled(..) => {
                        pos.push(bin_index(state_bin, predicate));
                    }
                    LiveExpr::Neg(body) => {
                        neg.push(bin_index(state_bin, body));
                    }
                    _ => unreachable!(),
                }
            }
            out.push(TableauMasks {
                positive: CheckMask::from_indices(&pos),
                negative: CheckMask::from_indices(&neg),
            });
        }
        out
    }

    #[inline]
    fn matches(&self, bits: &CheckBits) -> bool {
        self.positive.passes(bits) && self.negative.passes_none(bits)
    }
}

fn bin_index(state_bin: &[LiveExpr], leaf: &LiveExpr) -> usize {
    state_bin
        .iter()
        .position(|candidate| candidate == leaf)
        .expect("predicado fora do bin de estado da solução")
}

struct ProductBuilder<'a> {
    behavior: &'a BEGraph,
    tableau: &'a TBGraph,
    tableau_masks: Vec<TableauMasks>,
    nodes: Vec<BtNode>,
    index: ProductIndex,
    private: Vec<bool>,
    epoch: Vec<usize>,
    by_state: Vec<StateProducts>,
    pending: Vec<usize>,
    init: Vec<usize>,
}

impl<'a> ProductBuilder<'a> {
    fn new(behavior: &'a BEGraph, tableau: &'a TBGraph, state_bin: &'a [LiveExpr]) -> Self {
        let state_count = behavior.nodes().len();
        let tableau_masks = TableauMasks::compile(tableau, state_bin);
        ProductBuilder {
            behavior,
            tableau,
            tableau_masks,
            nodes: Vec::with_capacity(state_count),
            index: ProductIndex::new(state_count, tableau.len()),
            private: Vec::with_capacity(state_count),
            epoch: Vec::with_capacity(state_count),
            by_state: vec![StateProducts::default(); state_count],
            pending: Vec::new(),
            init: Vec::new(),
        }
    }

    fn record(&mut self, state: usize, tableau_index: usize, epoch: usize, init: bool) -> usize {
        if let Some(existing) = self.index.get(state, tableau_index) {
            return existing;
        }
        let index = self.nodes.len();
        self.nodes.push(BtNode {
            state,
            tableau: tableau_index,
            checks: self.behavior.node(state).checks_bits().clone(),
            links: Vec::new(),
        });
        self.index.insert(state, tableau_index, index);
        self.by_state[state].push(index);
        let is_private = !init && self.behavior.expand_rank(state) <= epoch as u64;
        self.private.push(is_private);
        self.epoch.push(epoch);
        if init {
            self.init.push(index);
        }
        if is_private {
            self.pending.push(index);
        }
        index
    }

    fn fill_private(&mut self, index: usize) {
        let behavior = self.behavior;
        let tableau = self.tableau;
        let state = self.nodes[index].state;
        let tableau_index = self.nodes[index].tableau;
        let epoch = self.epoch[index];
        let tableau_node = tableau.get_node(tableau_index);
        let next_count = tableau_node.next_size();
        let state_node = behavior.node(state);
        let state_fp = state_node.fp;
        let state_checks = state_node.checks_bits();
        let successors = state_node.successors();
        let stutter = state_node
            .generation_order()
            .last()
            .map(|&position| &successors[position as usize])
            .filter(|successor| successor.fp == state_fp);
        let self_checks = stutter
            .or_else(|| {
                successors
                    .iter()
                    .rev()
                    .find(|successor| successor.fp == state_fp)
            })
            .map(|successor| successor.checks_bits().clone())
            .unwrap_or_default();
        let mut links: Vec<BtLink> = Vec::new();
        for next_pos in 0..next_count {
            let next = tableau_node.next_at(next_pos);
            if !self.tableau_masks[next].matches(state_checks) {
                continue;
            }
            let target = self.record(state, next, epoch, false);
            if !links.iter().any(|link| link.target == target) {
                links.push(BtLink {
                    target,
                    checks: self_checks.clone(),
                });
            }
        }
        for &position in state_node.generation_order() {
            let successor = &successors[position as usize];
            let next_state = behavior.target_of(successor);
            for next_pos in 0..next_count {
                let next = tableau_node.next_at(next_pos);
                if !successor.consistent(next) {
                    continue;
                }
                let target = self.record(next_state, next, epoch, false);
                if !links.iter().any(|link| link.target == target) {
                    links.push(BtLink {
                        target,
                        checks: successor.checks_bits().clone(),
                    });
                }
            }
        }
        self.nodes[index].links = links;
    }

    fn expand(&mut self, state: usize, epoch: usize) {
        let behavior = self.behavior;
        let tableau = self.tableau;
        let existing_len = self.by_state[state].len();
        let successors = behavior.node(state).successors();
        for pos in 0..existing_len {
            let index = self.by_state[state].get(pos);
            let tableau_index = self.nodes[index].tableau;
            let tableau_node = tableau.get_node(tableau_index);
            let next_count = tableau_node.next_size();
            for successor in successors {
                let next_state = behavior.target_of(successor);
                for next in 0..next_count {
                    let next_tableau = tableau_node.next_at(next);
                    if successor.consistent(next_tableau) {
                        self.record(next_state, next_tableau, epoch, false);
                    }
                }
            }
        }
        while let Some(index) = self.pending.pop() {
            self.fill_private(index);
        }
    }

    fn finish(mut self) -> BTGraph {
        for index in 0..self.nodes.len() {
            let state = self.nodes[index].state;
            self.nodes[index].checks = self.behavior.node(state).checks_bits().clone();
            if self.private[index] {
                continue;
            }
            self.nodes[index].links = self.public_links(index);
        }
        BTGraph {
            nodes: self.nodes,
            index: self.index,
            init: self.init,
        }
    }

    fn public_links(&self, index: usize) -> Vec<BtLink> {
        let state = self.nodes[index].state;
        let tableau_index = self.nodes[index].tableau;
        let tableau_node = self.tableau.get_node(tableau_index);
        let next_count = tableau_node.next_size();
        let mut links: Vec<BtLink> = Vec::new();
        for successor in self.behavior.node(state).successors() {
            let next_state = self.behavior.target_of(successor);
            for next in 0..next_count {
                let next_tableau = tableau_node.next_at(next);
                if !successor.consistent(next_tableau) {
                    continue;
                }
                let Some(target) = self.index.get(next_state, next_tableau) else {
                    continue;
                };
                if links.iter().any(|link| link.target == target) {
                    continue;
                }
                links.push(BtLink {
                    target,
                    checks: successor.checks_bits().clone(),
                });
            }
        }
        links
    }
}

pub fn product(behavior: &BEGraph, tableau: &TBGraph, state_bin: &[LiveExpr]) -> BTGraph {
    let mut builder = ProductBuilder::new(behavior, tableau, state_bin);
    for initial in 0..behavior.init_size() {
        let state = behavior.init_node(initial);
        let state_checks = behavior.node(state).checks_bits();
        for tableau_index in 0..tableau.get_init_cnt() {
            if builder.tableau_masks[tableau_index].matches(state_checks) {
                builder.record(state, tableau_index, 0, true);
            }
        }
    }
    for state in behavior.expansion_order() {
        builder.expand(state, behavior.expand_rank(state) as usize);
    }
    builder.finish()
}

pub fn from_behavior(behavior: &BEGraph) -> BTGraph {
    let state_count = behavior.nodes().len();
    let mut nodes: Vec<BtNode> = behavior
        .nodes()
        .iter()
        .enumerate()
        .map(|(state, node)| BtNode {
            state,
            tableau: 0,
            checks: node.checks_bits().clone(),
            links: Vec::new(),
        })
        .collect();
    for (state, node) in nodes.iter_mut().enumerate() {
        let rank = behavior.expand_rank(state);
        for successor in behavior.node(state).successors() {
            let target = behavior.target_of(successor);
            if behavior.expand_rank(target) < rank
                && node.links.iter().any(|link| link.target == target)
            {
                continue;
            }
            node.links.push(BtLink {
                target,
                checks: successor.checks_bits().clone(),
            });
        }
    }
    BTGraph {
        nodes,
        index: ProductIndex::identity(state_count),
        init: (0..behavior.init_size())
            .map(|initial| behavior.init_node(initial))
            .collect(),
    }
}

pub fn is_consistent_with(checks: &[bool], node: &TBGraphNode, state_bin: &[LiveExpr]) -> bool {
    node.state_preds().iter().all(|predicate| match predicate {
        LiveExpr::State(..) | LiveExpr::StateEnabled(..) => {
            let idx = bin_index(state_bin, predicate);
            checks.get(idx).copied().unwrap_or(false)
        }
        LiveExpr::Neg(body) => {
            let idx = bin_index(state_bin, body);
            !checks.get(idx).copied().unwrap_or(false)
        }
        _ => unreachable!("predicado de estado com forma inesperada"),
    })
}
