//! Contadores do caminho compilado (card CD-TLARS-088), atrás de `TLARS_IR_STATS=1`: quantas
//! aplicações de operador batem no IR, quantas voltam ao interpretador, por quê, e quais
//! operadores interpretados mais rodam. Desligado, cada sítio custa uma leitura atômica e um salto.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

use tla_sema::graph::Nid;

/// O IR não tinha linha para o nó (tabela ainda não congelada).
pub(crate) const MISS_NO_INFO: usize = 0;
/// O nó não trouxe lista de parâmetros; hoje todo operador definido traz uma (vazia nos nulários).
pub(crate) const MISS_NULLARY: usize = 1;
/// O operador tem parâmetros, mas o corpo saiu da classe do IR.
pub(crate) const MISS_BODY: usize = 2;
/// O número de argumentos não bate com o de parâmetros formais.
pub(crate) const MISS_ARITY: usize = 3;
/// O argumento não é leitura pura (fecho, valor de operador, aplicação de função).
pub(crate) const MISS_IMPURE_ARG: usize = 4;
/// O argumento avaliou para algo que não é `Int` nem `Bool`.
pub(crate) const MISS_NON_SCALAR_ARG: usize = 5;
/// O IR recusou em tempo de execução (estouro, divisor inválido, comparação fora da classe).
pub(crate) const MISS_BAIL: usize = 6;
/// O predicado do `next` está acima do nível de estado (≤ 1).
pub(crate) const MISS_LEVEL: usize = 7;

const REASONS: usize = 8;
const LABELS: [&str; REASONS] = [
    "info table missing (not frozen)",
    "definition not compiled (nullary operator)",
    "definition not compiled (body outside the IR class)",
    "arity mismatch",
    "impure argument (closure or operator value)",
    "non-scalar argument value",
    "runtime bail (outside the IR class)",
    "predicate body above state level",
];

const EVAL_CALLS: usize = 0;
const OP_APPL: usize = 1;
const ATTEMPT: usize = 2;
const HIT: usize = 3;
const MISS: usize = 4;
const PRED_CALLS: usize = 5;
const ACT_HIT: usize = 6;
const ACT_BAIL: usize = 7;
const ACT_TOTAL: usize = 8;
const ACT_COMPILED: usize = 9;
const COUNTERS: usize = 10;

/// Um operador definido pelo usuário: o nome sai da tabela congelada, o resto é contador.
struct OpSlot {
    node: u32,
    name: String,
    compiled: bool,
    calls: AtomicU64,
}

struct Table {
    counters: [AtomicU64; COUNTERS],
    reasons: [AtomicU64; REASONS],
    /// Nó → posição em `ops`; `u32::MAX` nos nós que não são operadores definidos.
    index: Vec<u32>,
    ops: Vec<OpSlot>,
    /// Operadores definidos na tabela congelada e quantos têm IR.
    ops_total: usize,
    ops_compiled: usize,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static REPORTED: AtomicBool = AtomicBool::new(false);
static TABLE: OnceLock<Table> = OnceLock::new();

/// `TLARS_IR_STATS` pediu os contadores (e não pediu `0`).
pub(crate) fn requested() -> bool {
    match std::env::var_os("TLARS_IR_STATS") {
        Some(value) => !value.is_empty() && value != "0",
        None => false,
    }
}

/// Liga os contadores sobre a tabela congelada: os nós dos operadores definidos e os nomes.
pub(crate) fn init(node_count: usize, ops: Vec<(u32, String, bool)>) {
    let mut index = vec![u32::MAX; node_count];
    let mut slots = Vec::with_capacity(ops.len());
    let mut ops_compiled = 0;
    for (slot, (node, name, compiled)) in ops.into_iter().enumerate() {
        if let Some(cell) = index.get_mut(node as usize) {
            *cell = slot as u32;
        }
        if compiled {
            ops_compiled += 1;
        }
        slots.push(OpSlot {
            node,
            name,
            compiled,
            calls: AtomicU64::new(0),
        });
    }
    let table = Table {
        counters: std::array::from_fn(|_| AtomicU64::new(0)),
        reasons: std::array::from_fn(|_| AtomicU64::new(0)),
        ops_total: slots.len(),
        ops_compiled,
        index,
        ops: slots,
    };
    if TABLE.set(table).is_ok() {
        ENABLED.store(true, Relaxed);
    }
}

/// A leitura do caminho quente: falsa em toda execução normal.
#[inline]
pub(crate) fn enabled() -> bool {
    ENABLED.load(Relaxed)
}

#[inline]
fn bump(index: usize) {
    if let Some(table) = TABLE.get() {
        if let Some(counter) = table.counters.get(index) {
            counter.fetch_add(1, Relaxed);
        }
    }
}

/// Uma passagem por `ToolInner::eval`.
#[inline]
pub(crate) fn count_eval() {
    bump(EVAL_CALLS);
}

/// Uma aplicação de operador avaliada em `eval_appl`.
#[inline]
pub(crate) fn count_op_appl() {
    bump(OP_APPL);
}

/// Uma entrada em `eval_compiled_predicate` (caminho do `next`).
#[inline]
pub(crate) fn count_predicate() {
    bump(PRED_CALLS);
}

#[inline]
fn slot_of(node: Nid) -> Option<&'static OpSlot> {
    let table = TABLE.get()?;
    let slot = *table.index.get(node.0 as usize)?;
    if slot == u32::MAX {
        return None;
    }
    table.ops.get(slot as usize)
}

/// O IR avaliou o operador.
#[inline]
pub(crate) fn hit() {
    if let Some(table) = TABLE.get() {
        table.counters[HIT].fetch_add(1, Relaxed);
    }
}

/// O operador voltou ao interpretador, com o motivo.
#[inline]
pub(crate) fn miss(node: Nid, reason: usize) {
    if let Some(table) = TABLE.get() {
        table.counters[MISS].fetch_add(1, Relaxed);
        if let Some(counter) = table.reasons.get(reason) {
            counter.fetch_add(1, Relaxed);
        }
        if let Some(slot) = slot_of(node) {
            slot.calls.fetch_add(1, Relaxed);
        }
    }
}

/// Uma tentativa de avaliar pelo IR (o denominador do acerto).
#[inline]
pub(crate) fn attempt() {
    if let Some(table) = TABLE.get() {
        table.counters[ATTEMPT].fetch_add(1, Relaxed);
    }
}

pub(crate) fn act_compiled(total: usize, compiled: usize) {
    if let Some(table) = TABLE.get() {
        table.counters[ACT_TOTAL].store(total as u64, Relaxed);
        table.counters[ACT_COMPILED].store(compiled as u64, Relaxed);
    }
}

#[inline]
pub(crate) fn act_hit() {
    if let Some(table) = TABLE.get() {
        table.counters[ACT_HIT].fetch_add(1, Relaxed);
    }
}

#[inline]
pub(crate) fn act_bail() {
    if let Some(table) = TABLE.get() {
        table.counters[ACT_BAIL].fetch_add(1, Relaxed);
    }
}

fn read(counter: &AtomicU64) -> u64 {
    counter.load(Relaxed)
}

/// Escreve o relatório no erro padrão, uma vez por processo; nada, quando os contadores estão off.
pub fn report() {
    if !enabled() || REPORTED.swap(true, Relaxed) {
        return;
    }
    let Some(table) = TABLE.get() else {
        return;
    };
    let total_eval = read(&table.counters[EVAL_CALLS]);
    let op_appl = read(&table.counters[OP_APPL]);
    let attempts = read(&table.counters[ATTEMPT]);
    let hits = read(&table.counters[HIT]);
    let misses = read(&table.counters[MISS]);
    let predicates = read(&table.counters[PRED_CALLS]);
    eprintln!("IR stats (TLARS_IR_STATS=1)");
    eprintln!("  eval calls: {total_eval}");
    eprintln!("  operator applications: {op_appl}");
    eprintln!(
        "  user-defined operators with an IR at freeze: {} of {}",
        table.ops_compiled, table.ops_total
    );
    if table.ops_compiled > 0 {
        let names: Vec<&str> = table
            .ops
            .iter()
            .filter(|slot| slot.compiled)
            .map(|slot| slot.name.as_str())
            .collect();
        eprintln!("    with an IR: {}", names.join(", "));
    }
    eprintln!("  IR attempts (user-defined operators): {attempts}");
    eprintln!("  IR hits: {hits}");
    eprintln!("  IR fallbacks: {misses}");
    eprintln!("  eval_compiled_predicate calls: {predicates}");
    eprintln!(
        "  action IR: {} of {} actions compiled, {} runs, {} bails",
        read(&table.counters[ACT_COMPILED]),
        read(&table.counters[ACT_TOTAL]),
        read(&table.counters[ACT_HIT]),
        read(&table.counters[ACT_BAIL])
    );
    if attempts > 0 {
        let share = (hits as f64) * 100.0 / (attempts as f64);
        eprintln!("  IR hit share of attempts: {share:.4}%");
    }
    if misses > 0 {
        eprintln!("  miss reasons:");
        for (reason, label) in LABELS.iter().enumerate() {
            let count = read(&table.reasons[reason]);
            if count > 0 {
                eprintln!("    {label}: {count}");
            }
        }
    }
    let mut ranked: Vec<(u32, &str, u64)> = table
        .ops
        .iter()
        .map(|slot| (slot.node, slot.name.as_str(), read(&slot.calls)))
        .filter(|(_, _, calls)| *calls > 0)
        .collect();
    ranked.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(b.1)).then(a.0.cmp(&b.0)));
    if !ranked.is_empty() {
        ranked.truncate(5);
        eprintln!("  top interpreted operators (node ids disambiguate LETs):");
        for (position, (node, name, calls)) in ranked.iter().enumerate() {
            eprintln!("    {}. {name} (node {node}): {calls}", position + 1);
        }
    }
}
