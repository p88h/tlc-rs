//! O gêmeo vazio dos contadores do IR: o build padrão. Todo ponto de entrada é um valor `const`
//! ou um corpo vazio, então os sítios de chamada compilam para nada e o caminho quente não paga
//! nada (CD-TLARS-089).

use tla_sema::graph::Nid;

pub(crate) const MISS_NO_INFO: usize = 0;
pub(crate) const MISS_NULLARY: usize = 1;
pub(crate) const MISS_BODY: usize = 2;
pub(crate) const MISS_ARITY: usize = 3;
pub(crate) const MISS_IMPURE_ARG: usize = 4;
pub(crate) const MISS_NON_SCALAR_ARG: usize = 5;
pub(crate) const MISS_BAIL: usize = 6;
pub(crate) const MISS_LEVEL: usize = 7;

/// Nunca: os contadores não existem sem a feature `ir-stats`.
#[inline(always)]
pub(crate) const fn requested() -> bool {
    false
}

#[inline(always)]
pub(crate) fn init(_node_count: usize, _ops: Vec<(u32, String, bool)>) {}

/// Nunca: o compilador dobra este `false` e remove todo bloco guardado por ele.
#[inline(always)]
pub(crate) const fn enabled() -> bool {
    false
}

#[inline(always)]
pub(crate) fn count_eval() {}

#[inline(always)]
pub(crate) fn count_op_appl() {}

#[inline(always)]
pub(crate) fn count_predicate() {}

#[inline(always)]
pub(crate) fn hit() {}

#[inline(always)]
pub(crate) fn miss(_node: Nid, _reason: usize) {}

#[inline(always)]
pub(crate) fn attempt() {}

#[inline(always)]
pub(crate) fn act_compiled(_total: usize, _compiled: usize) {}

#[inline(always)]
pub(crate) fn act_hit() {}

#[inline(always)]
pub(crate) fn act_bail() {}

/// Nada a relatar.
#[inline(always)]
pub fn report() {}
