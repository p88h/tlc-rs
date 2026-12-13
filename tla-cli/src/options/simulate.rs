//! Derivado de `tlc2/TLC.java` (`handleParameters`) do TLA+ Tools, tag v1.7.4 (commit 5a47802b).
//! Licença MIT do original: veja NOTICE.

use super::numbers::parse_int;
use super::{usage, Stop};

impl super::Reader<'_> {
    /// `num=N[,file=F]` depois do `-simulate`.
    pub(super) fn simulate_arguments(&mut self, arguments: &str) -> Result<(), Stop> {
        for argument in arguments.split(',') {
            if let Some(text) = argument.strip_prefix("num=") {
                match parse_int(text) {
                    Some(num) => {
                        self.trace_num = Some(i64::from(num));
                        self.hashed
                            .push(("-simulate-num".to_string(), text.to_string()));
                    }
                    None => {
                        return usage(format!(
                            "Error: An integer for the number of traces is required. But encountered {text}"
                        ))
                    }
                }
            } else if let Some(text) = argument.strip_prefix("file=") {
                self.trace_file = Some(text.replace("file=", ""));
            }
        }
        Ok(())
    }
}
