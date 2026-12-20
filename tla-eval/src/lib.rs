//! O avaliador do TLC: processa a especificação e a configuração, avalia expressões do grafo semântico e gera os estados iniciais e os sucessores, como `tlc2.tool.impl.Tool` e `SpecProcessor` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja NOTICE.

// As assinaturas portam as do original (`getNextStates`, `getFcnContext`, ...), que passam o
// predicado, o contexto, os dois estados e quem recebe o resultado; e os construtores dos valores
// do avaliador devolvem `Value`, que é o tipo que o resto do código manipula.
#![allow(clippy::too_many_arguments, clippy::new_ret_no_self)]

pub mod action;
pub mod callstack;
pub mod context;
pub mod coverage;
pub mod dump;
pub mod fast_map;
pub mod flat;
pub mod lock;
pub mod modules;
pub mod obj;
pub mod opcode;
pub mod spec;
pub mod state;
pub mod state_copy;
pub mod tool;
pub mod values;
pub mod vars;
