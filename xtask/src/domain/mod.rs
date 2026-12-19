//! Camada de domínio: tipos e regras puras, sem E/S e sem dependências externas.

pub mod cli_census;
pub mod cli_decision;
pub mod doctor;
pub mod dump;
pub mod errors;
pub mod features;
pub mod fetch_oracle;
pub mod limits;
pub mod normalizer;
pub mod pairing;
pub mod ports;
pub mod robust;
pub mod run;
pub mod search_census;
pub mod search_summary;
pub mod spec_case;
pub mod tlc18;
pub mod verdict;
