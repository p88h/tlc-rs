//! As mensagens do TLC: os códigos (`EC`), o texto de cada código com os seus parâmetros (`MP.getMessage`) e a saída do processo, com o histórico de avisos que evita repeti-los.
//!
//! Derivado de `tlc2/output/EC.java e MP.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

//! O catálogo cresce com o que cada camada precisa; um código sem texto portado vira o texto
//! que o próprio `MP` dá a um código desconhecido ("Wrong invocation of TLC error printer. Error
//! code not found."), e a lista dos que faltam é conhecida e registrada no vault (card 005, T08).

pub mod catalog;
pub mod clock;
pub mod format;
mod generated;
pub mod limits;
pub mod reads;
pub mod sink;
pub mod slow;
pub mod telemetry;
pub mod telemetry_entities;
pub mod tlc18;

pub use format::{get_message, MessageClass};
pub use generated::ec;
