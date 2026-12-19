//! Grafo de comportamento em memória, com nós e transições identificados por `(fp, tidx)`.
//!
//! Derivado de `BEGraph.java`, `BEGraphNode.java`, `AbstractGraphNode.java` e `GraphNode.java`, tag v1.7.4.

use std::collections::{HashMap, VecDeque};

use super::bt_graph::CheckBits;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub fp: u64,
    pub tidx: i32,
    pub checks: Vec<bool>,
}

impl Link {
    pub fn new(fp: u64, tidx: i32, checks: Vec<bool>) -> Link {
        Link { fp, tidx, checks }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Successor {
    pub fp: u64,
    pub tidx: i32,
    pub target: u32,
    checks: CheckBits,
    consistent: CheckBits,
}

impl Successor {
    #[inline]
    pub fn new_resolved(
        fp: u64,
        tidx: i32,
        target: u32,
        checks: CheckBits,
        consistent: CheckBits,
    ) -> Successor {
        Successor {
            fp,
            tidx,
            target,
            checks,
            consistent,
        }
    }

    #[inline]
    pub fn checks_bits(&self) -> &CheckBits {
        &self.checks
    }

    #[inline]
    pub fn consistent(&self, tableau: usize) -> bool {
        self.consistent.at(tableau)
    }
}

#[derive(Debug, Clone)]
pub struct BEGraphNode {
    pub fp: u64,
    pub tidx: i32,
    links: Vec<Link>,
    successors: Vec<Successor>,
    generation: Box<[u32]>,
    checks: CheckBits,
    number: i64,
    done: bool,
}

impl BEGraphNode {
    pub fn new(fp: u64, tidx: i32) -> BEGraphNode {
        BEGraphNode {
            fp,
            tidx,
            links: Vec::new(),
            successors: Vec::new(),
            generation: Box::new([]),
            checks: CheckBits::empty(),
            number: 0,
            done: false,
        }
    }

    pub fn set_done(&mut self) {
        self.done = true;
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    pub fn add_link(&mut self, link: Link) -> bool {
        if let Some(current) = self
            .links
            .iter_mut()
            .find(|current| current.fp == link.fp && current.tidx == link.tidx)
        {
            if current.checks.len() < link.checks.len() {
                current.checks.resize(link.checks.len(), false);
            }
            return false;
        }
        self.links.push(link);
        true
    }

    pub fn add_instance(
        &mut self,
        fp: u64,
        tidx: i32,
        checks: Vec<bool>,
        consistent: Vec<bool>,
    ) -> bool {
        let already = self
            .successors
            .iter()
            .any(|cur| cur.fp == fp && cur.tidx == tidx);
        self.successors.push(Successor {
            fp,
            tidx,
            target: u32::MAX,
            checks: CheckBits::from_bools(&checks),
            consistent: CheckBits::from_bools(&consistent),
        });
        !already
    }

    #[inline]
    pub fn set_resolved_successors(&mut self, successors: Vec<Successor>, generation: Box<[u32]>) {
        if self.successors.is_empty() {
            self.successors = successors;
        } else {
            self.successors.extend(successors);
        }
        self.generation = generation;
        self.done = true;
    }

    pub fn successors(&self) -> &[Successor] {
        &self.successors
    }

    pub fn generation_order(&self) -> &[u32] {
        &self.generation
    }

    pub fn set_generation_order(&mut self, generation: Vec<usize>) {
        self.generation = generation
            .into_iter()
            .map(|idx| idx as u32)
            .collect::<Vec<_>>()
            .into_boxed_slice();
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    pub fn next_size(&self) -> usize {
        self.links.len()
    }

    pub fn next_at(&self, index: usize) -> &Link {
        &self.links[index]
    }

    #[inline]
    pub fn checks_bits(&self) -> &CheckBits {
        &self.checks
    }

    #[inline]
    pub fn set_checks_bits(&mut self, bits: &CheckBits) {
        self.checks.or_assign(bits);
    }

    pub fn set_checks(&mut self, values: &[bool]) {
        self.checks.or_assign(&CheckBits::from_bools(values));
    }

    pub fn reset_number_field(&mut self) -> i64 {
        let old = self.number;
        self.number = 0;
        old
    }

    pub fn get_number(&self) -> i64 {
        self.number & 0x7fff_ffff_ffff_ffff
    }

    pub fn inc_number(&mut self) {
        self.number = self.number.wrapping_add(1);
    }

    /// O bit alto guarda `visited`; `setNumber` não o altera.
    pub fn set_number(&mut self, number: i64) {
        self.number = if self.number < 0 {
            number | i64::MIN
        } else {
            number
        };
    }

    pub fn get_visited(&self) -> bool {
        self.number < 0
    }

    pub fn flip_visited(&mut self) {
        self.number ^= i64::MIN;
    }
}

#[derive(Debug, Clone, Default)]
pub struct BEGraph {
    init_nodes: Vec<usize>,
    nodes: Vec<BEGraphNode>,
    /// `(fp, tidx)` para o índice do nó. O `DiskGraph` do jar guarda o mesmo mapa
    /// (`LongToIntMapping`); sem ele, `find_or_add` era uma busca linear e a construção do grafo
    /// ficava quadrática no número de estados iniciais (EWD840/MC: 2^20 inícios).
    index: HashMap<(u64, i32), usize>,
    expand_seq: Vec<u32>,
    expanded: u32,
}

impl BEGraph {
    pub fn new() -> BEGraph {
        BEGraph::default()
    }

    pub fn add_init_node(&mut self, node: usize) {
        self.init_nodes.push(node);
    }

    pub fn init_size(&self) -> usize {
        self.init_nodes.len()
    }

    pub fn init_node(&self, index: usize) -> usize {
        self.init_nodes[index]
    }

    pub fn node(&self, index: usize) -> &BEGraphNode {
        &self.nodes[index]
    }

    pub fn node_mut(&mut self, index: usize) -> &mut BEGraphNode {
        &mut self.nodes[index]
    }

    pub fn nodes(&self) -> &[BEGraphNode] {
        &self.nodes
    }

    /// A ordem de criação é a do `NodeTable` em memória: o mapa só devolve o índice do primeiro
    /// nó com a chave, e um nó nunca muda de `(fp, tidx)` depois de criado.
    pub fn find_or_add(&mut self, fp: u64, tidx: i32) -> usize {
        if let Some(index) = self.index.get(&(fp, tidx)) {
            return *index;
        }
        let index = self.nodes.len();
        self.nodes.push(BEGraphNode::new(fp, tidx));
        self.expand_seq.push(u32::MAX);
        self.index.insert((fp, tidx), index);
        index
    }

    pub fn set_done(&mut self, node: usize) {
        self.nodes[node].set_done();
        if self.expand_seq[node] == u32::MAX {
            self.expand_seq[node] = self.expanded;
            self.expanded += 1;
        }
    }

    pub fn expand_rank(&self, node: usize) -> u64 {
        match self.expand_seq[node] {
            u32::MAX => (1u64 << 32) | node as u64,
            seq => seq as u64,
        }
    }

    pub fn expansion_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        order.sort_by_key(|&node| self.expand_rank(node));
        order
    }

    pub fn reset_number_field(&mut self) {
        for node in &mut self.nodes {
            node.reset_number_field();
        }
    }

    /// Busca em largura na ordem dos links; o caminho inclui as duas extremidades.
    pub fn get_path(&self, start: usize, end: usize) -> Option<Vec<usize>> {
        assert!(start < self.nodes.len(), "nó inicial fora do grafo");
        assert!(end < self.nodes.len(), "nó final fora do grafo");
        if start == end {
            return Some(vec![start]);
        }

        let mut visited = vec![false; self.nodes.len()];
        let mut parents = vec![None; self.nodes.len()];
        let mut queue = VecDeque::new();
        visited[start] = true;
        queue.push_back(start);

        while let Some(current) = queue.pop_front() {
            for link in self.nodes[current].links() {
                let next = self
                    .index_of(link.fp, link.tidx)
                    .expect("link aponta para um nó inexistente");
                if visited[next] {
                    continue;
                }
                visited[next] = true;
                parents[next] = Some(current);
                if next == end {
                    return Some(Self::path_from_parents(start, end, &parents));
                }
                queue.push_back(next);
            }
        }
        None
    }

    #[inline]
    pub fn target_of(&self, successor: &Successor) -> usize {
        if successor.target != u32::MAX {
            successor.target as usize
        } else {
            self.index_of(successor.fp, successor.tidx)
                .expect("link do comportamento aponta para um nó inexistente")
        }
    }

    pub fn record_transitions(
        &mut self,
        current_fp: u64,
        state_bits: &CheckBits,
        edges: Vec<(u64, CheckBits, CheckBits)>,
        generation: Box<[u32]>,
    ) {
        let from = self.find_or_add(current_fp, -1);
        let mut resolved = Vec::with_capacity(edges.len());
        for (fp, checks, consistent) in edges {
            let target = self.find_or_add(fp, -1) as u32;
            resolved.push(Successor::new_resolved(fp, -1, target, checks, consistent));
        }
        let node = self.node_mut(from);
        node.set_checks_bits(state_bits);
        node.set_resolved_successors(resolved, generation);
        self.set_done(from);
    }

    fn index_of(&self, fp: u64, tidx: i32) -> Option<usize> {
        self.index.get(&(fp, tidx)).copied()
    }

    fn path_from_parents(start: usize, end: usize, parents: &[Option<usize>]) -> Vec<usize> {
        let mut path = vec![end];
        let mut current = end;
        while current != start {
            current = parents[current].expect("nó visitado sem pai na busca");
            path.push(current);
        }
        path.reverse();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph_with_four_nodes() -> BEGraph {
        let mut graph = BEGraph::new();
        assert_eq!(graph.find_or_add(10, -1), 0);
        assert_eq!(graph.find_or_add(20, 0), 1);
        assert_eq!(graph.find_or_add(30, 1), 2);
        assert_eq!(graph.find_or_add(40, 2), 3);
        graph
    }

    #[test]
    fn nodes_initial_nodes_links_and_checks_are_stable() {
        let mut graph = BEGraph::new();
        let first = graph.find_or_add(10, -1);
        let second = graph.find_or_add(20, 0);
        graph.add_init_node(first);
        graph.add_init_node(second);
        assert_eq!(graph.init_size(), 2);
        assert_eq!(graph.init_node(0), first);
        assert_eq!(graph.init_node(1), second);

        let inserted = graph
            .node_mut(first)
            .add_link(Link::new(20, 0, vec![true, false]));
        assert!(inserted);
        graph.node_mut(first).set_checks(&[false, true]);
        assert_eq!(graph.node(first).fp, 10);
        assert_eq!(graph.node(first).tidx, -1);
        assert_eq!(graph.node(first).next_size(), 1);
        assert_eq!(graph.node(first).next_at(0).fp, 20);
        assert_eq!(graph.node(first).links()[0].checks, vec![true, false]);
        assert!(!graph.node(first).checks_bits().at(0));
        assert!(graph.node(first).checks_bits().at(1));
    }

    /// O índice é o mapa do `DiskGraph`: uma construção quadrática não termina em 100 mil nós.
    /// Antes da correção esta inserção levava segundos (busca linear por nó).
    #[test]
    fn building_many_nodes_is_not_quadratic() {
        let mut graph = BEGraph::new();
        let started = std::time::Instant::now();
        for fp in 0..100_000u64 {
            assert_eq!(graph.find_or_add(fp, -1), fp as usize);
        }
        assert_eq!(graph.nodes().len(), 100_000);
        assert_eq!(graph.find_or_add(42, -1), 42);
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "100 mil nós levaram {elapsed:?}: o índice voltou a ser linear"
        );
    }

    #[test]
    fn find_or_add_and_add_link_deduplicate_only_complete_keys() {
        let mut graph = BEGraph::new();
        assert_eq!(graph.find_or_add(10, 0), 0);
        assert_eq!(graph.find_or_add(10, 0), 0);
        assert_eq!(graph.find_or_add(10, 1), 1);
        assert_eq!(graph.find_or_add(11, 0), 2);

        let node = graph.node_mut(0);
        assert!(node.add_link(Link::new(10, 1, vec![true])));
        assert!(!node.add_link(Link::new(10, 1, vec![false])));
        assert!(node.add_link(Link::new(11, 1, vec![false])));
        assert_eq!(node.next_size(), 2);
        assert_eq!(node.next_at(0).checks, vec![true]);
    }

    #[test]
    fn get_path_returns_the_shortest_chain_in_link_order() {
        let mut graph = graph_with_four_nodes();
        graph.node_mut(0).add_link(Link::new(20, 0, vec![]));
        graph.node_mut(0).add_link(Link::new(30, 1, vec![]));
        graph.node_mut(1).add_link(Link::new(30, 1, vec![]));
        graph.node_mut(2).add_link(Link::new(40, 2, vec![]));
        assert_eq!(graph.get_path(0, 3), Some(vec![0, 2, 3]));
        assert_eq!(graph.get_path(0, 1), Some(vec![0, 1]));
    }

    #[test]
    fn get_path_handles_cycles_start_equals_end_and_unreachable_nodes() {
        let mut graph = graph_with_four_nodes();
        graph.node_mut(0).add_link(Link::new(20, 0, vec![]));
        graph.node_mut(1).add_link(Link::new(30, 1, vec![]));
        graph.node_mut(2).add_link(Link::new(10, -1, vec![]));
        assert_eq!(graph.get_path(0, 2), Some(vec![0, 1, 2]));
        assert_eq!(graph.get_path(0, 0), Some(vec![0]));
        assert_eq!(graph.get_path(3, 0), None);
    }

    #[test]
    fn reset_number_field_clears_numbers_and_visited_marks() {
        let mut graph = graph_with_four_nodes();
        graph.node_mut(0).set_number(7);
        graph.node_mut(0).flip_visited();
        graph.node_mut(1).set_number(9);
        graph.node_mut(1).flip_visited();
        graph.node_mut(1).set_number(11);
        graph.node_mut(2).inc_number();
        assert!(graph.node(0).get_visited());
        assert_eq!(graph.node(1).get_number(), 11);

        graph.reset_number_field();
        for index in 0..4 {
            assert_eq!(graph.node(index).get_number(), 0);
            assert!(!graph.node(index).get_visited());
        }
    }
}
