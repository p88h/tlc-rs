//! O que o leitor de `.cfg` do TLC guarda: o equivalente de `ModelConfig` (tlc2/tool/impl).
//!
//! Derivado de `tlc2/tool/impl/ModelConfig.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b),
//! campos e acessores (linhas 77-135 e 519-611). Licença MIT do original: veja NOTICE.

use std::collections::BTreeMap;

/// Um valor de constante, como `ModelConfig.parseValue` o lê.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigValue {
    Int(i32),
    /// O texto entre as aspas, sem interpretar escapes.
    Str(String),
    Bool(bool),
    /// Qualquer outro símbolo vira um valor de modelo, inclusive pontuação.
    Model(String),
    /// Um conjunto, com os elementos na ordem em que foram lidos.
    Set(Vec<ConfigValue>),
}

/// Uma linha de `CONSTANT`: o nome à esquerda e, depois, os argumentos entre parênteses (se
/// houver) seguidos do valor à direita de `=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstantLine {
    pub name: String,
    pub values: Vec<ConfigValue>,
}

/// A configuração lida. Os campos de valor único ficam vazios quando o `.cfg` não os define.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelConfig {
    pub constants: Vec<ConstantLine>,
    /// `CONSTANT n = [Modulo] valor`: as constantes de módulos, por nome do módulo.
    pub mod_constants: BTreeMap<String, Vec<ConstantLine>>,
    /// A ordem do arquivo entre as linhas de `constants` e de `mod_constants`: o módulo (nenhum
    /// para o módulo principal) e a posição da linha na lista dele.
    pub constant_order: Vec<(Option<String>, usize)>,
    /// As cadeias e os valores de modelo na ordem em que o TLC os cria ao ler o arquivo: criá-los
    /// interna o nome, e a ordem de criação decide o número de cada valor de modelo e de cada nome.
    pub created: Vec<ConfigValue>,
    /// `CONSTANT a <- b`: o nome redefinido e o que o substitui.
    pub overrides: BTreeMap<String, String>,
    /// `CONSTANT a <-[Modulo] b`: por nome do módulo e, dentro dele, por nome redefinido.
    pub mod_overrides: BTreeMap<String, BTreeMap<String, String>>,
    pub constraints: Vec<String>,
    pub action_constraints: Vec<String>,
    pub invariants: Vec<String>,
    pub properties: Vec<String>,
    pub postconditions: Vec<String>,
    pub init: String,
    pub next: String,
    pub view: String,
    pub symmetry: String,
    pub spec: String,
    pub type_name: String,
    pub type_constraint: String,
    /// `getCheckDeadlock()`: verdadeiro quando o `.cfg` não diz nada.
    pub check_deadlock: bool,
}
