//! A tabela de `-coverage`: a árvore de nós `OpAppl` por raiz, com a contagem que o jar faz
//! (medida com as classes de `tlc2/tool/coverage` instrumentadas por cima do jar pinado).
//!
//! O que a instrumentação mostrou: o contador de um nó é o número de `evalAppl` daquele nó (a
//! resolução vai do `cm` corrente ao filho, `Tool.evalImpl:1418` + `evalApplImpl:1515`); no `Init`
//! o jar **não** avalia o predicado inteiro e conta uma transição por estado produzido em
//! `Tool.getInitStates:414-415`; no `Next` conta uma por sucessor em `Tool.getNextStates:846`
//! (no `cm` do predicado) e outra por sucessor aceito em `Worker.addElement:332` (na raiz), mais
//! uma por estado novo em `Worker.isSeenState:391` (`secondary`).
//!
//! Derivado de `tlc2/tool/coverage/{CostModelCreator,CostModelNode,OpApplNodeWrapper,ActionWrapper}.java`
//! e de `tlc2/tool/impl/Tool.java`, `tlc2/tool/Worker.java` do TLA+ Tools, tag v1.7.4 (commit
//! 5a47802b). Licença MIT do original: veja NOTICE.

use crate::lock::lock;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_sema::location::Location;
use tla_sema::sema::Sema;

use crate::action::Action;
use crate::opcode::{op_code, OPCODE_EQ, OPCODE_IN, OPCODE_PRIME};
use crate::tool::ToolInner;

mod report;

pub use report::{fork_zeroed, install_fork, merge_counts, take_counts, Counts, Fork};

/// A relação da raiz, como o `ActionWrapper.Relation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Init,
    Next,
    Prop,
}

#[derive(Clone)]
pub struct RootSpec {
    pub label: String,
    pub pred: Nid,
    pub relation: Relation,
}

#[derive(Clone)]
struct Node {
    location: Location,
    children: Vec<usize>,
    index: BTreeMap<Nid, usize>,
    eval: u64,
    secondary: u64,
    snapshot: u64,
    child_counts: BTreeSet<u64>,
    primed: bool,
}

impl Node {
    fn new(location: Location, primed: bool) -> Node {
        Node {
            location,
            children: Vec::new(),
            index: BTreeMap::new(),
            eval: 0,
            secondary: 0,
            snapshot: 0,
            child_counts: BTreeSet::new(),
            primed,
        }
    }
}

#[derive(Clone)]
struct Root {
    spec: RootSpec,
    nodes: Vec<Node>,
}

#[derive(Clone)]
struct Opened {
    root: usize,
    stack: Vec<usize>,
}

#[derive(Clone)]
struct Table {
    roots: Vec<Root>,
    opened: Vec<Opened>,
}

thread_local! {
    static TABLE: RefCell<Option<Table>> = const { RefCell::new(None) };
}

static ENABLED: AtomicBool = AtomicBool::new(false);

/// `TLCGlobals.isCoverageEnabled()`.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

struct Restore(Option<Table>);

impl Drop for Restore {
    fn drop(&mut self) {
        let saved = self.0.take();
        TABLE.with(|cell| *cell.borrow_mut() = saved);
    }
}

pub fn paused<R>(run: impl FnOnce() -> R) -> R {
    if !enabled() {
        return run();
    }
    let _restore = Restore(TABLE.with(|cell| cell.borrow_mut().take()));
    run()
}

impl ToolInner {
    /// `CostModelCreator.create(tool)`: as raízes e as árvores das ações e invariantes.
    pub fn install_coverage(&self) {
        let (init, actions, invariants) = {
            let spec = lock(&self.spec);
            (
                spec.init_preds.clone(),
                spec.actions.clone(),
                spec.invariants.clone(),
            )
        };
        let mut roots: Vec<RootSpec> = Vec::new();
        for action in &init {
            roots.push(root_spec(self, action, Relation::Init));
        }
        let mut seen: HashSet<Nid> = HashSet::new();
        for action in &actions {
            // `create`: ações com o mesmo `pred` compartilham o `cm` e saem uma vez.
            if seen.insert(action.pred) {
                roots.push(root_spec(self, action, Relation::Next));
            }
        }
        for (action, _) in &invariants {
            roots.push(root_spec(self, action, Relation::Prop));
        }
        install(&self.sema, roots);
    }
}

fn root_spec(tool: &ToolInner, action: &Action, relation: Relation) -> RootSpec {
    let name = tla_intern::text_of(action.name)
        .unwrap_or_default()
        .to_string();
    let declaration = match action.op_def {
        Some(def) => name_location(tool, def, &name),
        None => tool.sema.location(action.display_node()),
    };
    RootSpec {
        label: label(tool, action, &name, &declaration),
        pred: action.pred,
        relation,
    }
}

/// `ActionWrapper.printLocation()`: 1:1 quando o corpo da definição é o próprio predicado; senão
/// o jar imprime também a posição do disjunto que roda.
fn label(tool: &ToolInner, action: &Action, name: &str, declaration: &Location) -> String {
    let definition = action
        .op_def
        .map(|def| tool.sema.location(tool.sema.op_def(def).body));
    let actual = tool.sema.location(action.pred);
    match definition {
        Some(definition) if definition != actual => format!(
            "<{name} {declaration} ({} {} {} {})>",
            actual.begin_line, actual.begin_column, actual.end_line, actual.end_column
        ),
        _ => format!("<{name} {declaration}>"),
    }
}

/// `Action.getDeclaration()` (o `IdentLHS`): o nome da definição, não a definição toda.
fn name_location(tool: &ToolInner, def: Nid, name: &str) -> Location {
    let location = tool.sema.location(def);
    Location::new(
        location.name.clone(),
        location.begin_line,
        location.begin_column,
        location.begin_line,
        location.begin_column + name.chars().count() as i32 - 1,
    )
}

/// Monta as raízes e as árvores e liga a contagem.
pub fn install(sema: &Sema, roots: Vec<RootSpec>) {
    let mut table = Table {
        roots: Vec::new(),
        opened: Vec::new(),
    };
    for spec in roots {
        let pred = spec.pred;
        let location = sema.location(pred);
        let mut root = Root {
            spec,
            nodes: vec![Node::new(location, false)],
        };
        let mut visited: HashSet<Nid> = HashSet::new();
        walk(sema, &mut root, pred, 0, &mut visited);
        table.roots.push(root);
    }
    TABLE.with(|cell| *cell.borrow_mut() = Some(table));
    ENABLED.store(true, Ordering::Relaxed);
}

/// A árvore de um nó: os filhos `OpAppl` (o pai é o `OpAppl` mais próximo, como o `walkGraph` do
/// SANY com a pilha do `CostModelCreator.preVisit`).
fn walk(sema: &Sema, root: &mut Root, nid: Nid, parent: usize, visited: &mut HashSet<Nid>) {
    if nid.is_null() || !visited.insert(nid) {
        return;
    }
    let mut parent = parent;
    if sema.kind(nid) == OP_APPL_KIND && !is_standard(sema, nid) {
        let location = sema.location(nid);
        let primed = is_primed_assignment(sema, nid);
        let child = match root.nodes[parent].index.get(&nid) {
            Some(index) => *index,
            None => {
                let index = root.nodes.len();
                root.nodes.push(Node::new(location, primed));
                root.nodes[parent].children.push(index);
                root.nodes[parent].index.insert(nid, index);
                index
            }
        };
        parent = child;
    }
    for child in children(sema, nid) {
        if !child.is_null() {
            walk(sema, root, child, parent, visited);
        }
    }
}

/// Os filhos de um nó na ordem do `walkGraph` do SANY.
fn children(sema: &Sema, nid: Nid) -> Vec<Nid> {
    match &sema.node(nid).data {
        Data::OpAppl(appl) => {
            let mut out = vec![appl.operator];
            if let Some(symbols) = &appl.unbounded_bound_symbols {
                out.extend(symbols.iter().copied());
            }
            out.extend(appl.operands.iter().copied());
            out.extend(appl.ranges.iter().copied());
            if let Some(symbols) = &appl.bounded_bound_symbols {
                for group in symbols {
                    out.extend(group.iter().copied());
                }
            }
            out
        }
        Data::OpDef(def) => {
            let mut out = Vec::new();
            if let Some(params) = &def.params {
                out.extend(params.iter().copied());
            }
            out.push(def.body);
            out.push(def.step_node);
            out
        }
        Data::LetIn(let_in) => {
            let mut out = let_in.op_defs.clone();
            out.extend(let_in.insts.iter().copied());
            out.push(let_in.body);
            out
        }
        Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
            let mut out: Vec<Nid> = subst.substs.iter().map(|s| s.expr).collect();
            out.push(subst.body);
            out
        }
        Data::Label(label) => vec![label.body],
        _ => Vec::new(),
    }
}

/// `OpApplNode.isStandardModule()`: os nós dos módulos padrão não entram na árvore.
fn is_standard(sema: &Sema, nid: Nid) -> bool {
    const STANDARD: [&str; 10] = [
        "TLC",
        "Naturals",
        "Integers",
        "Sequences",
        "FiniteSets",
        "Bags",
        "Reals",
        "RealTime",
        "Toolbox",
        "Randomization",
    ];
    let location = sema.location(nid);
    let module = location.source();
    tla_sema::location::BUILTINS_MODULE == module || STANDARD.contains(&module)
}

/// `Spec.getPrimedLocs()`: o nó é uma atribuição a variável com linha (`x' = e` / `x' \in e`).
fn is_primed_assignment(sema: &Sema, nid: Nid) -> bool {
    let Data::OpAppl(appl) = &sema.node(nid).data else {
        return false;
    };
    let code = op_code_of(sema, appl.operator);
    if code != OPCODE_EQ && code != OPCODE_IN {
        return false;
    }
    let Some(first) = appl.operands.first() else {
        return false;
    };
    let Data::OpAppl(inner) = &sema.node(*first).data else {
        return false;
    };
    op_code_of(sema, inner.operator) == OPCODE_PRIME
}

/// `BuiltInOPs.getOpCode(operator)`: o código do operador pelo nome (0 quando não é embutido).
fn op_code_of(sema: &Sema, operator: Nid) -> i32 {
    match &sema.node(operator).data {
        Data::OpDef(def) => op_code(def.sym.name.as_ref()),
        _ => 0,
    }
}

/// Entra na raiz cujo predicado é `pred` (se houver). As avaliações empilham: um `Init` que
/// checa um invariante abre o `cm` do invariante no meio da sua própria avaliação.
pub fn enter(pred: Nid) -> bool {
    if !enabled() {
        return false;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return false;
        };
        match table.roots.iter().position(|root| root.spec.pred == pred) {
            Some(root) => {
                table.opened.push(Opened {
                    root,
                    stack: vec![0],
                });
                true
            }
            None => false,
        }
    })
}

/// `cm.get(pred)` dos pontos de entrada (`Tool.getInitStatesAppl:457`,
/// `Tool.getNextStatesImpl:786`): desce ao nó do predicado **sem** contar.
pub fn descend(pred: Nid) -> bool {
    if !enabled() {
        return false;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return false;
        };
        let Some(opened) = table.opened.last_mut() else {
            return false;
        };
        let child = table.roots[opened.root].nodes[0].index.get(&pred).copied();
        match child {
            Some(child) => {
                opened.stack.push(child);
                true
            }
            None => false,
        }
    })
}

/// Sai da avaliação corrente.
pub fn exit(entered: bool) {
    if !entered {
        return;
    }
    TABLE.with(|cell| {
        if let Some(table) = cell.borrow_mut().as_mut() {
            table.opened.pop();
        }
    });
}

/// `cm.getAndIncrement(expr)`: conta a avaliação do `OpAppl` e empilha o nó resolvido.
/// Devolve `true` quando empilhou (quem chamou precisa desempilhar).
pub fn count(nid: Nid) -> bool {
    if !enabled() {
        return false;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return false;
        };
        let Some(opened) = table.opened.last_mut() else {
            return false;
        };
        let parent = *opened.stack.last().unwrap_or(&0);
        let root = &mut table.roots[opened.root];
        // `OpApplNodeWrapper.get`: o filho, ou o próprio `cm` quando não acha (MISMATCH).
        let node = root.nodes[parent]
            .index
            .get(&nid)
            .copied()
            .unwrap_or(parent);
        root.nodes[node].eval += 1;
        opened.stack.push(node);
        true
    })
}

/// Desfaz o `count`.
pub fn leave(pushed: bool) {
    if !pushed {
        return;
    }
    TABLE.with(|cell| {
        if let Some(table) = cell.borrow_mut().as_mut() {
            if let Some(opened) = table.opened.last_mut() {
                opened.stack.pop();
            }
        }
    });
}

/// `Tool.getInitStates:414-415`: uma transição por estado inicial, no `cm` do predicado e na raiz.
pub fn init_invocation() {
    if !enabled() {
        return;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return;
        };
        let Some(opened) = table.opened.last() else {
            return;
        };
        let cm = *opened.stack.last().unwrap_or(&0);
        let root = &mut table.roots[opened.root];
        root.nodes[cm].eval += 1;
        root.nodes[0].eval += 1;
    });
}

/// `Tool.getNextStates:846` (no `cm` do predicado) e `Worker.addElement:332` (na raiz):
/// uma por sucessor produzido pela ação.
pub fn next_invocations(n: u64) {
    if !enabled() || n == 0 {
        return;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return;
        };
        let Some(opened) = table.opened.last() else {
            return;
        };
        let cm = *opened.stack.last().unwrap_or(&0);
        let root = &mut table.roots[opened.root];
        root.nodes[cm].eval += n;
        root.nodes[0].eval += n;
    });
}

/// `Tool.getNextStates(action, state)` (o caminho de refazer um estado, `Tool.java:763`): a raiz
/// conta os sucessores; o `cm` do predicado não.
pub fn root_invocations(n: u64) {
    if !enabled() || n == 0 {
        return;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return;
        };
        let Some(opened) = table.opened.last() else {
            return;
        };
        table.roots[opened.root].nodes[0].eval += n;
    });
}

/// `action.cm.incSecondary()` (`Worker.isSeenState:391`): um estado novo, na raiz da ação.
pub fn secondary(pred: Nid) {
    if !enabled() {
        return;
    }
    TABLE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(table) = cell.as_mut() else {
            return;
        };
        if let Some(root) = table.roots.iter_mut().find(|root| root.spec.pred == pred) {
            root.nodes[0].secondary += 1;
        }
    });
}

pub fn report() {
    report::emit();
}
