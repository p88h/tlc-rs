use tla_sema::ast::USER_DEFINED_OP_KIND;
use tla_sema::graph::Nid;

use super::ToolInner;

const UNSEEN: u32 = u32::MAX;

pub(crate) struct CallScc {
    pure: Vec<bool>,
}

struct CallGraph {
    local: Vec<bool>,
    starts: Vec<u32>,
    targets: Vec<u32>,
}

impl CallScc {
    pub(crate) fn build(
        tool: &ToolInner,
        mut scan: impl FnMut(Nid, &mut Vec<Nid>) -> bool,
    ) -> CallScc {
        let count = tool.sema.node_count();
        let ops: Vec<Nid> = (0..count as u32)
            .map(Nid)
            .filter(|&node| tool.sema.kind(node) == USER_DEFINED_OP_KIND)
            .collect();
        let mut slot = vec![UNSEEN; count];
        for (index, op) in ops.iter().enumerate() {
            slot[op.0 as usize] = index as u32;
        }
        let graph = CallGraph::collect(&ops, &slot, &mut scan);
        let verdicts = graph.scc_verdicts();
        let mut pure = vec![false; count];
        for (op, verdict) in ops.iter().zip(verdicts) {
            pure[op.0 as usize] = verdict;
        }
        CallScc { pure }
    }

    pub(crate) fn is_pure(&self, op: Nid) -> bool {
        self.pure.get(op.0 as usize).copied().unwrap_or(false)
    }
}

impl CallGraph {
    fn collect(
        ops: &[Nid],
        slot: &[u32],
        scan: &mut dyn FnMut(Nid, &mut Vec<Nid>) -> bool,
    ) -> CallGraph {
        let mut local = Vec::with_capacity(ops.len());
        let mut starts = Vec::with_capacity(ops.len() + 1);
        let mut targets = Vec::new();
        let mut callees = Vec::new();
        for &op in ops {
            starts.push(targets.len() as u32);
            callees.clear();
            let mut ok = scan(op, &mut callees);
            for &callee in &callees {
                match slot.get(callee.0 as usize) {
                    Some(&index) if index != UNSEEN => targets.push(index),
                    _ => ok = false,
                }
            }
            local.push(ok);
        }
        starts.push(targets.len() as u32);
        CallGraph {
            local,
            starts,
            targets,
        }
    }

    fn successors(&self, op: u32) -> &[u32] {
        let index = op as usize;
        &self.targets[self.starts[index] as usize..self.starts[index + 1] as usize]
    }

    fn scc_verdicts(&self) -> Vec<bool> {
        let count = self.local.len();
        let mut order = vec![UNSEEN; count];
        let mut low = vec![0u32; count];
        let mut on_stack = vec![false; count];
        let mut pure = vec![false; count];
        let mut stack: Vec<u32> = Vec::new();
        let mut frames: Vec<(u32, u32)> = Vec::new();
        let mut next = 0u32;
        for root in 0..count as u32 {
            if order[root as usize] != UNSEEN {
                continue;
            }
            order[root as usize] = next;
            low[root as usize] = next;
            next += 1;
            stack.push(root);
            on_stack[root as usize] = true;
            frames.push((root, self.starts[root as usize]));
            while let Some(frame) = frames.last_mut() {
                let op = frame.0;
                if frame.1 < self.starts[op as usize + 1] {
                    let callee = self.targets[frame.1 as usize];
                    frame.1 += 1;
                    if order[callee as usize] == UNSEEN {
                        order[callee as usize] = next;
                        low[callee as usize] = next;
                        next += 1;
                        stack.push(callee);
                        on_stack[callee as usize] = true;
                        frames.push((callee, self.starts[callee as usize]));
                    } else if on_stack[callee as usize] {
                        low[op as usize] = low[op as usize].min(order[callee as usize]);
                    }
                    continue;
                }
                frames.pop();
                if let Some(parent) = frames.last() {
                    let parent = parent.0 as usize;
                    low[parent] = low[parent].min(low[op as usize]);
                }
                if low[op as usize] == order[op as usize] {
                    let split = stack.iter().rposition(|&m| m == op).unwrap_or(0);
                    let verdict = stack[split..].iter().all(|&member| {
                        self.local[member as usize]
                            && self
                                .successors(member)
                                .iter()
                                .all(|&callee| on_stack[callee as usize] || pure[callee as usize])
                    });
                    for &member in &stack[split..] {
                        pure[member as usize] = verdict;
                        on_stack[member as usize] = false;
                    }
                    stack.truncate(split);
                }
            }
        }
        pure
    }
}
