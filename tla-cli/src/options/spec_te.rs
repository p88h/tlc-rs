pub(super) fn turns_off_spec(option: &str) -> bool {
    option == "-noGenerateSpecTE" || java_equals_ignore_case(option, "-noTE")
}

pub(super) fn turns_off_binary_trace(option: &str) -> bool {
    option == "-noGenerateSpecTEBin" || java_equals_ignore_case(option, "-noTEBin")
}

fn java_equals_ignore_case(argument: &str, ascii: &str) -> bool {
    argument.chars().count() == ascii.len()
        && argument
            .chars()
            .zip(ascii.chars())
            .all(|(left, right)| fold(left) == right.to_ascii_lowercase())
}

fn fold(c: char) -> char {
    match c {
        '\u{130}' | '\u{131}' => 'i',
        '\u{17f}' => 's',
        '\u{212a}' => 'k',
        _ => c.to_ascii_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{run, usage_text};

    #[test]
    fn no_te_is_matched_without_case_like_the_jar() {
        for option in ["-noTE", "-note", "-NOTE", "-NoTe", "-noGenerateSpecTE"] {
            let options = run(&format!("-generateSpecTE {option} Ok.tla"));
            assert!(!options.generate_spec_te && !options.tool, "{option}");
        }
        assert_eq!(
            usage_text("-nogeneratespecte Ok.tla"),
            "Error: unrecognized option: -nogeneratespecte"
        );
        assert_eq!(
            usage_text("-noT Ok.tla"),
            "Error: unrecognized option: -noT"
        );
    }

    #[test]
    fn the_last_spec_te_option_on_the_line_decides() {
        let off = run("-generateSpecTE -noTE Ok.tla");
        assert!(!off.generate_spec_te);
        assert!(!off.hashed.iter().any(|(name, _)| name == "-generateSpecTE"));
        let on = run("-noTE -generateSpecTE Ok.tla");
        assert!(on.generate_spec_te && on.tool);
        assert_eq!(run("-noTE Ok.tla"), run("-noGenerateSpecTE Ok.tla"));
    }

    #[test]
    fn the_binary_trace_options_are_accepted_and_change_nothing() {
        let plain = run("Ok.tla");
        for option in ["-noGenerateSpecTEBin", "-noTEBin", "-notebin", "-NOTEBIN"] {
            assert_eq!(run(&format!("{option} Ok.tla")), plain, "{option}");
            assert!(run(&format!("-generateSpecTE {option} Ok.tla")).generate_spec_te);
        }
        assert_eq!(
            usage_text("-nogeneratespectebin Ok.tla"),
            "Error: unrecognized option: -nogeneratespectebin"
        );
    }

    #[test]
    fn the_case_folding_follows_java_beyond_ascii() {
        assert_eq!(run("-noTEB\u{131}n Ok.tla"), run("Ok.tla"));
        assert_eq!(run("-noTEB\u{130}n Ok.tla"), run("Ok.tla"));
        assert_eq!(
            usage_text("-n\u{43e}TE Ok.tla"),
            "Error: unrecognized option: -n\u{43e}TE"
        );
    }
}
