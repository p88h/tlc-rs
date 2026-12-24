//! O que `TLCGet` e `TLCSet` enxergam do verificador de modelos: os totais da busca, os valores locais do worker e o pedido de parada. O verificador (crate `tla-check`) instala este estado ao começar e o atualiza a cada mudança nos totais; sem ele, o avaliador se comporta como o jar sem verificador (`TLCGlobals.mainChecker` nulo).
//!
//! Derivado de `tlc2/module/TLC.java (TLCGet, TLCSet)`, `tlc2/util/IdThread.java (getLocalValue, setLocalValue)` e `tlc2/tool/ModelChecker.java (getProgress, getDistinctStatesGenerated, getStateQueueSize, stop)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::cell::RefCell;
use std::sync::Arc;

use tla_value::Value;

/// Os totais que `TLCGet("diameter")`, `TLCGet("distinct")` e `TLCGet("queue")` devolvem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub diameter: i64,
    pub distinct: i64,
    pub queue: i64,
    pub initial: i64,
    pub generated: i64,
}

struct View {
    counts: Counts,
    counts_fn: Option<Arc<dyn Fn() -> Counts + Send + Sync>>,
    /// `IdThread.localValues`: um valor por índice de `TLCGet(i)` e `TLCSet(i, v)`. Com um worker
    /// o do worker 0 e o que a thread principal lê e escreve (`setAllValues`) são o mesmo vetor.
    locals: Vec<Option<Value>>,
    /// `TLCSet("exit", TRUE)`: `ModelChecker.stop()`.
    stop: bool,
    stop_fn: Option<Arc<dyn Fn() + Send + Sync>>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

/// O verificador de modelos passa a existir (`TLCGlobals.mainChecker` deixa de ser nulo).
pub fn install_checker() {
    VIEW.with(|view| {
        *view.borrow_mut() = Some(View {
            counts: Counts::default(),
            counts_fn: None,
            locals: Vec::new(),
            stop: false,
            stop_fn: None,
        })
    });
}

pub fn install_counts_provider(provider: Arc<dyn Fn() -> Counts + Send + Sync>) {
    VIEW.with(|view| {
        if let Some(view) = view.borrow_mut().as_mut() {
            view.counts_fn = Some(provider);
        }
    });
}

pub fn install_stop_provider(provider: Arc<dyn Fn() + Send + Sync>) {
    VIEW.with(|view| {
        if let Some(view) = view.borrow_mut().as_mut() {
            view.stop_fn = Some(provider);
        }
    });
}

/// O verificador deixa de existir.
pub fn remove_checker() {
    VIEW.with(|view| *view.borrow_mut() = None);
}

/// O verificador existe.
pub fn checker_installed() -> bool {
    VIEW.with(|view| view.borrow().is_some())
}

struct ViewGuard(Option<View>);

impl Drop for ViewGuard {
    fn drop(&mut self) {
        VIEW.with(|view| *view.borrow_mut() = self.0.take());
    }
}

pub fn with_isolated_checker_view<R>(run: impl FnOnce() -> R) -> R {
    let previous = VIEW.with(|view| {
        view.borrow_mut().replace(View {
            counts: Counts::default(),
            counts_fn: None,
            locals: Vec::new(),
            stop: false,
            stop_fn: None,
        })
    });
    let _guard = ViewGuard(previous);
    run()
}

type StopFn = Arc<dyn Fn() + Send + Sync>;

struct SavedView(Option<(Vec<Option<Value>>, bool, Option<StopFn>)>);

impl Drop for SavedView {
    fn drop(&mut self) {
        let Some((locals, stop, stop_fn)) = self.0.take() else {
            return;
        };
        VIEW.with(|view| {
            if let Some(view) = view.borrow_mut().as_mut() {
                view.locals = locals;
                view.stop = stop;
                view.stop_fn = stop_fn;
            }
        });
    }
}

pub fn with_saved_checker_view<R>(run: impl FnOnce() -> R) -> R {
    let saved = VIEW.with(|view| {
        view.borrow_mut()
            .as_mut()
            .map(|view| (view.locals.clone(), view.stop, view.stop_fn.take()))
    });
    let _guard = SavedView(saved);
    run()
}

/// Os totais da busca neste instante.
pub fn publish_counts(counts: Counts) {
    VIEW.with(|view| {
        if let Some(view) = view.borrow_mut().as_mut() {
            view.counts = counts;
        }
    });
}

/// Os totais, se o verificador existe.
pub fn counts() -> Option<Counts> {
    VIEW.with(|view| {
        view.borrow().as_ref().map(|view| match &view.counts_fn {
            Some(provider) => provider(),
            None => view.counts,
        })
    })
}

pub fn snapshot_local_values() -> Vec<Option<Value>> {
    VIEW.with(|view| {
        view.borrow()
            .as_ref()
            .map(|v| v.locals.clone())
            .unwrap_or_default()
    })
}

pub fn install_local_values(locals: Vec<Option<Value>>) {
    VIEW.with(|view| {
        if let Some(view) = view.borrow_mut().as_mut() {
            view.locals = locals;
        }
    });
}

pub fn local_value(index: usize) -> Option<Value> {
    VIEW.with(|view| {
        view.borrow()
            .as_ref()
            .and_then(|view| view.locals.get(index).cloned().flatten())
    })
}

/// `setLocalValue(idx, val)`: o vetor cresce até o índice.
pub fn set_local_value(index: usize, value: Value) {
    VIEW.with(|view| {
        if let Some(view) = view.borrow_mut().as_mut() {
            if view.locals.len() <= index {
                view.locals.resize(index + 1, None);
            }
            view.locals[index] = Some(value);
        }
    });
}

/// `ModelChecker.stop()`: o pedido de parada de `TLCSet("exit", TRUE)`.
pub fn request_stop() {
    VIEW.with(|view| {
        if let Some(view) = view.borrow_mut().as_mut() {
            let already_stopped = view.stop;
            view.stop = true;
            if !already_stopped {
                if let Some(provider) = &view.stop_fn {
                    provider();
                }
            }
        }
    });
}

/// Alguém pediu a parada.
pub fn stop_requested() -> bool {
    VIEW.with(|view| view.borrow().as_ref().is_some_and(|view| view.stop))
}
