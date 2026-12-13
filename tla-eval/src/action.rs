//! Uma ação: um predicado, o contexto em que se avalia e o nome (`Action`); e a lista de ações por fazer (`ActionItemList`).
//!
//! Derivado de `tlc2/tool/Action.java e tlc2/tool/impl/ActionItemList.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tla_intern::Tok;
use tla_sema::graph::Nid;

use crate::context::Context;

static SHOW_PARAMS: AtomicBool = AtomicBool::new(false);

pub fn set_show_params(on: bool) {
    SHOW_PARAMS.store(on, Ordering::Relaxed);
}

pub fn show_params() -> bool {
    SHOW_PARAMS.load(Ordering::Relaxed)
}

/// `Action`: `pred` e `con` são o predicado e o contexto; `name` é o nome da definição de onde a
/// ação veio (ou `UnnamedAction`); `op_def` a própria definição, se há.
#[derive(Debug, Clone)]
pub struct Action {
    pub pred: Nid,
    pub con: Context,
    pub name: Tok,
    pub op_def: Option<Nid>,
    /// Os `SubstInNode` que `Specs.addSubsts` pôs em volta do predicado, do mais externo ao mais
    /// interno. Cada ponto de entrada refaz o contexto com valores preguiçosos novos
    /// (`ToolInner::action_context`), como o `SubstInKind` do original faz a cada avaliação.
    pub substs: Vec<Nid>,
    /// A posição da ação na lista em que o `Next` se divide (a identidade da ação no original).
    pub id: usize,
}

impl Action {
    /// `new Action(pred, con)`: uma ação sem nome.
    pub fn unnamed(pred: Nid, con: Context) -> Action {
        Action {
            pred,
            con,
            name: unnamed_action(),
            op_def: None,
            substs: Vec::new(),
            id: 0,
        }
    }

    /// `new Action(pred, con, opDef)`: o nome é o da definição.
    pub fn named(pred: Nid, con: Context, op_def: Nid, name: Tok) -> Action {
        tla_intern::once("tlc2.tool.Action", || {
            tla_intern::intern(UNNAMED_ACTION);
        });
        Action {
            pred,
            con,
            name,
            op_def: Some(op_def),
            substs: Vec::new(),
            id: 0,
        }
    }

    /// A mesma ação com as substituições dos `INSTANCE` em volta do predicado.
    pub fn with_substs(mut self, substs: Vec<Nid>) -> Action {
        self.substs = substs;
        self
    }

    /// O nó que as mensagens mostram: o `SubstInNode` mais externo, se há, senão o predicado.
    pub fn display_node(&self) -> Nid {
        self.substs.first().copied().unwrap_or(self.pred)
    }

    /// Uma cópia da ação com cadeia de `Context` independente para uma thread de busca.
    pub fn unshared_copy(&self) -> Action {
        Action {
            pred: self.pred,
            con: self.con.unshared_copy(),
            name: self.name,
            op_def: self.op_def,
            substs: self.substs.clone(),
            id: self.id,
        }
    }
}

const UNNAMED_ACTION: &str = "UnnamedAction";

/// `Action.UNNAMED_ACTION`: interna o nome na primeira vez que a classe é usada.
pub fn unnamed_action() -> Tok {
    tla_intern::once("tlc2.tool.Action", || {
        tla_intern::intern(UNNAMED_ACTION);
    });
    tla_intern::intern(UNNAMED_ACTION)
}

/// `ActionItemList.kind`: `> 0` é um conjunto do `ConjList` (o índice dele), e os valores
/// abaixo são os do `IActionItemList`.
pub mod item_kind {
    pub const PRED: i32 = -1;
    pub const UNCHANGED: i32 = -2;
    pub const CHANGED: i32 = -3;
    /// `IActionItemList.CONJUNCT`.
    pub const CONJUNCT: i32 = 0;
}

#[derive(Debug)]
struct Item {
    pred: Nid,
    con: Context,
    kind: i32,
    next: ActionItemList,
}

/// `ActionItemList`: uma lista persistente de itens por avaliar; a lista vazia é `empty()`.
#[derive(Debug, Clone, Default)]
pub struct ActionItemList(Option<Arc<Item>>);

impl ActionItemList {
    /// `ActionItemList.Empty`.
    pub fn empty() -> ActionItemList {
        ActionItemList(None)
    }

    /// `cons(pred, con, cm, kind)`.
    pub fn cons(&self, pred: Nid, con: Context, kind: i32) -> ActionItemList {
        ActionItemList(Some(Arc::new(Item {
            pred,
            con,
            kind,
            next: self.clone(),
        })))
    }

    /// `isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    fn head(&self) -> &Item {
        match &self.0 {
            Some(item) => item,
            None => panic!("NullPointerException: lista de ações vazia"),
        }
    }

    pub fn car_pred(&self) -> Nid {
        self.head().pred
    }

    pub fn car_context(&self) -> Context {
        self.head().con.clone()
    }

    pub fn car_kind(&self) -> i32 {
        self.head().kind
    }

    pub fn cdr(&self) -> ActionItemList {
        self.head().next.clone()
    }

    /// `car_context` sem copiar: o contexto fica na lista, que quem chama já segura.
    pub fn car_context_ref(&self) -> &Context {
        &self.head().con
    }

    /// `cdr` sem copiar o ponteiro: a travessia da lista a cada nível da fórmula contava e
    /// descontava referências sem precisar.
    pub fn cdr_ref(&self) -> &ActionItemList {
        &self.head().next
    }
}
