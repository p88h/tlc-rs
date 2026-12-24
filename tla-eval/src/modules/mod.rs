//! Os módulos padrão que o TLC implementa em Java (`tlc2.module.*`): as classes que substituem as definições dos módulos `Naturals`, `Integers`, `Sequences`, `FiniteSets`, `Bags`, `TLC`, `Strings`, `Randomization` e `TransitiveClosure`, e a tabela de nomes de operadores infixos (`TLARegistry`).
//!
//! Derivado de `tlc2/module/*.java` e `tlc2/tool/impl/TLARegistry.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

mod bags;
mod checker_view;
mod finite_sets;
mod generated;
mod init;
mod integers;
mod level;
mod naturals;
mod random;
mod sequences;
pub(crate) use sequences::SeqSet;
mod strings;
mod support;
#[cfg(test)]
mod tests;
mod tlc;
mod tlc_fcn;
mod transitive_closure;

use std::cell::RefCell;
use std::collections::HashMap;

use tla_value::error::VResult;
use tla_value::Value;

use crate::opcode::eval_control;
use crate::values::{MethodValue, NativeFn, UserValue};

/// Um método público e estático de uma classe de módulo (`Method`): o nome Java, o número de
/// parâmetros, a função nativa e a assinatura que as mensagens mostram.
pub struct ModuleMethod {
    pub java_name: &'static str,
    pub arity: usize,
    /// `Modifier.isFinal`: um método final sem parâmetros é avaliado uma vez, ao carregar o módulo.
    pub is_final: bool,
    pub native: NativeFn,
    pub signature: &'static str,
    pub min_level: i32,
}

/// Uma entrada da tabela gerada: o nível mínimo é 0 em todos os métodos de `tlc2.module`.
pub const fn method(
    java_name: &'static str,
    arity: usize,
    is_final: bool,
    native: NativeFn,
    signature: &'static str,
) -> ModuleMethod {
    ModuleMethod {
        java_name,
        arity,
        is_final,
        native,
        signature,
        min_level: 0,
    }
}

/// Uma classe de módulo: o inicializador estático (o que ela interna e registra ao ser
/// carregada) e os métodos, na ordem de `getDeclaredMethods()`.
pub struct JavaModule {
    pub name: &'static str,
    pub init: fn(),
    pub methods: &'static [ModuleMethod],
}

thread_local! {
    /// `TLARegistry.javaToTLA`.
    static REGISTRY: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// `TLARegistry.put(jname, tname)`: o valor que a chave tinha antes.
pub fn registry_put(java_name: &str, tla_name: &str) -> Option<String> {
    REGISTRY.with(|table| {
        table
            .borrow_mut()
            .insert(java_name.to_string(), tla_name.to_string())
    })
}

/// `TLARegistry.mapName(name)`.
pub fn map_name(name: &str) -> String {
    REGISTRY.with(|table| {
        table
            .borrow()
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    })
}

/// `MethodValue.get(method, minLevel)`: o operador, ou o valor dele se o método é uma constante
/// (sem parâmetros e final), avaliada na hora.
pub fn method_value(method: &ModuleMethod, min_level: i32) -> VResult<Value> {
    let value = MethodValue::new(method.native, method.signature, min_level);
    if method.arity == 0 && method.is_final {
        return value.apply_args_with(&[], eval_control::CLEAR);
    }
    Ok(value)
}

/// Esquece o registro: o equivalente de uma JVM nova.
pub fn reset() {
    REGISTRY.with(|table| table.borrow_mut().clear());
}

/// `TLAClass.loadClass(name)` para o pacote `tlc2.module`: a classe, depois de rodar o
/// inicializador estático dela na primeira vez, ou `None` se o módulo não tem classe.
pub fn load_class(name: &str) -> Option<&'static JavaModule> {
    let module = catalog()
        .iter()
        .copied()
        .find(|module| module.name == name)?;
    tla_intern::once(module.name, module.init);
    Some(module)
}

fn catalog() -> &'static [&'static JavaModule] {
    generated::CLASSES
}

pub use checker_view::{
    checker_installed, counts, install_checker, install_counts_provider, install_local_values,
    install_stop_provider, local_value, publish_counts, remove_checker, request_stop,
    set_local_value, snapshot_local_values, stop_requested, with_isolated_checker_view,
    with_saved_checker_view, Counts,
};
pub use level::{checked_level, with_checked_level};
pub use random::{
    current_level, random_worker, reset_random, set_current_state, set_random_seed,
    set_random_worker, with_saved_random, JavaRandom, RandomContext, StateId,
};
pub use support::set_fp64;

thread_local! {
    static NAT: Value = UserValue::new(Box::new(naturals::NatSet));
    static INT: Value = UserValue::new(Box::new(integers::IntSet));
    static STRING_SET: Value = UserValue::new(Box::new(strings::StringSet));
    static ANY: Value = UserValue::new(Box::new(strings::AnySet));
    static IMPURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
pub fn clear_impure() {
    IMPURE.with(|flag| flag.set(false));
}

#[inline]
pub fn mark_impure() {
    IMPURE.with(|flag| flag.set(true));
}

#[inline]
pub fn take_impure() -> bool {
    IMPURE.with(|flag| flag.replace(false))
}

/// `Naturals.SetNat`: o conjunto `Nat`, o mesmo objeto cada vez.
pub(crate) fn nat_value() -> Value {
    NAT.with(Value::clone)
}

/// `Integers.SetInt`.
pub(crate) fn int_value() -> Value {
    INT.with(Value::clone)
}

/// `Strings.SetString`.
pub(crate) fn string_set_value() -> Value {
    STRING_SET.with(Value::clone)
}

/// `AnySet.AnySet`.
pub(crate) fn any_value() -> Value {
    ANY.with(Value::clone)
}
