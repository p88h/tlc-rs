//! Camada de aplicação: casos de uso que orquestram o domínio por meio das portas.

pub mod bench_check;
pub mod build_report;
pub mod check_oracle;
pub mod cli_check;
pub mod cli_oracle;
pub mod cli_usage;
pub mod doctor;
mod dump_cases;
pub mod dump_check;
pub mod dump_oracle;
pub mod fetch_oracle;
pub mod help_seal;
pub mod jar;
pub mod limits_check;
pub mod limits_scenarios;
pub mod liveness_check;
pub mod oracle_manifest;
pub mod pcal_gen;
pub mod pcal_oracle;
mod report_determinism;
pub mod report_render;
pub mod robust_check;
pub mod run_oracle;
pub mod selection;
#[cfg(test)]
mod test_support;
pub mod tlc18;
