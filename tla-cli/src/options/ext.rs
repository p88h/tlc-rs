use tla_check::ExtOptions;

pub const OPTION_EXT: &str = "--tlcrs-ext";
pub const VARIABLE_EXT: &str = "TLCRS_EXT";
pub const OPTION_MACHINE_CLOSURE: &str = "--tlcrs-check-machine-closure";
pub const VARIABLE_MACHINE_CLOSURE: &str = "TLCRS_CHECK_MACHINE_CLOSURE";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Requested {
    pub ext: Option<bool>,
    pub check_machine_closure: Option<bool>,
}

impl Requested {
    pub fn apply_ext(&mut self, value: Option<&str>, name: &str) -> Result<(), String> {
        self.ext = Some(match value {
            Some(text) => parse_bool(text, name)?,
            None => true,
        });
        Ok(())
    }

    pub fn apply_machine_closure(&mut self, value: Option<&str>, name: &str) -> Result<(), String> {
        self.check_machine_closure = Some(match value {
            Some(text) => parse_bool(text, name)?,
            None => true,
        });
        Ok(())
    }

    pub fn fill_env(
        &mut self,
        lookup: &dyn Fn(&str) -> Option<String>,
        hashed: &mut Vec<(String, String)>,
    ) -> Result<(), String> {
        if self.ext.is_none() {
            if let Some(text) = lookup(VARIABLE_EXT).filter(|t| !t.trim().is_empty()) {
                self.ext = Some(parse_bool(&text, VARIABLE_EXT)?);
            }
        }
        if self.check_machine_closure.is_none() {
            if let Some(text) = lookup(VARIABLE_MACHINE_CLOSURE).filter(|t| !t.trim().is_empty()) {
                self.check_machine_closure = Some(parse_bool(&text, VARIABLE_MACHINE_CLOSURE)?);
            }
        }
        if self.ext == Some(true) {
            hashed.push((OPTION_EXT.to_string(), "1".to_string()));
        }
        if self.check_machine_closure == Some(true) {
            hashed.push((OPTION_MACHINE_CLOSURE.to_string(), "1".to_string()));
        }
        Ok(())
    }

    pub fn resolve(self) -> ExtOptions {
        ExtOptions {
            ext: self.ext.unwrap_or(false),
            check_machine_closure: self.check_machine_closure.unwrap_or(false),
        }
    }
}

pub fn parse_bool(text: &str, name: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" => Ok(true),
        "0" | "off" | "false" => Ok(false),
        other => Err(format!(
            "Error: invalid value '{other}' for {name} (expected on, off, 1, 0, true, or false)."
        )),
    }
}
