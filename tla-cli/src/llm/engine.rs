use super::trace::clean_field;

const PREFIX: &str = "tlc-rs engine: ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineFacts {
    pub name: String,
    pub flat_states: u64,
    pub interpreted_states: u64,
    pub refusals: Vec<String>,
}

impl EngineFacts {
    pub fn from_stderr(lines: &[String]) -> Option<EngineFacts> {
        let line = lines.iter().rev().find_map(|l| l.strip_prefix(PREFIX))?;
        let (head, refused) = match line.split_once(" refused: ") {
            Some((head, rest)) => (head, rest),
            None => (line, ""),
        };
        let name = head.split_whitespace().next()?.to_string();
        let number = |key: &str| {
            head.split_whitespace()
                .find_map(|word| word.strip_prefix(key))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0)
        };
        Some(EngineFacts {
            name,
            flat_states: number("flat-states="),
            interpreted_states: number("interpreted-states="),
            refusals: refused
                .split("; ")
                .filter(|item| !item.is_empty())
                .map(clean_field)
                .collect(),
        })
    }

    pub fn refusal_text(&self) -> String {
        if self.refusals.is_empty() {
            "-".to_string()
        } else {
            self.refusals.join(" | ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_line_is_parsed_with_its_refusals() {
        let lines = vec![
            "noise".to_string(),
            "tlc-rs engine: interp (requested Auto) flat-states=0 interpreted-states=7 outside-layout=0 trapped=0 refused: symmetry; VIEW".to_string(),
        ];
        let facts = EngineFacts::from_stderr(&lines).expect("facts");
        assert_eq!(facts.name, "interp");
        assert_eq!(facts.interpreted_states, 7);
        assert_eq!(facts.refusals, vec!["symmetry", "VIEW"]);
        assert_eq!(facts.refusal_text(), "symmetry | VIEW");
    }

    #[test]
    fn a_run_without_the_line_has_no_engine_facts() {
        assert!(EngineFacts::from_stderr(&["noise".to_string()]).is_none());
    }
}
