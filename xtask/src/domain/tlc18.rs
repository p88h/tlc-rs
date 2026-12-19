use super::cli_census::canonical_text;
use super::run::RunStatus;

pub const VERSION_MASK: &str = "TLC2 Version <VERSION>";
const VERSION_HEAD: &str = "TLC2 Version ";
const TLC174_BANNER: &str = "TLC2 Version 2.19 of 08 August 2024 (rev: 5a47802)";
const PARSE_HEAD: &str = "Parsing file /";
const STDLIB_URL: &str = " (jar:file:";
const STDLIB_DIR: &str = "!/tla2sany/StandardModules/";
const TE_HEAD: &str = "Trace exploration spec path: ";
const TE_MARK: &str = "_TTrace_";
const JAR_USAGE: &str = "Usage: java tlc2.TLC [-help] [-option] inputfile";
const USAGE_MASK: &str = "Usage: <TLC> [-help] [-option] inputfile";

pub fn canonical_text_tlc18(
    status: &RunStatus,
    stdout: &str,
    stderr: &str,
    sandbox_dir: &str,
) -> String {
    canonical_text(
        status,
        &mask_tlc18(stdout),
        &mask_tlc18(stderr),
        sandbox_dir,
    )
}

pub fn mask_tlc18(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for piece in raw.split_inclusive('\n') {
        let line = piece.trim_end_matches(['\n', '\r']);
        out.push_str(&mask_line(line));
        out.push_str(&piece[line.len()..]);
    }
    out
}

fn mask_line(line: &str) -> String {
    if is_banner(line) {
        return VERSION_MASK.to_string();
    }
    if line == JAR_USAGE {
        return USAGE_MASK.to_string();
    }
    mask_stdlib_parse(line)
        .or_else(|| mask_te_path(line))
        .unwrap_or_else(|| line.to_string())
}

fn mask_te_path(line: &str) -> Option<String> {
    let path = line.strip_prefix(TE_HEAD)?;
    let (head, tail) = path.rsplit_once(TE_MARK)?;
    let epoch = tail.strip_suffix(".tla")?;
    let digits = !epoch.is_empty() && epoch.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| format!("{TE_HEAD}{head}{TE_MARK}<EPOCH>.tla"))
}

fn is_banner(line: &str) -> bool {
    if line == TLC174_BANNER {
        return true;
    }
    let Some((version, rev)) = line
        .strip_prefix(VERSION_HEAD)
        .and_then(|rest| rest.split_once(" (rev: "))
    else {
        return false;
    };
    is_calver(version) && rev.strip_suffix(')').is_some_and(is_rev)
}

fn is_calver(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 4
        && parts[0].len() == 4
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn is_rev(rev: &str) -> bool {
    (7..=40).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

fn mask_stdlib_parse(line: &str) -> Option<String> {
    let rest = line.strip_prefix(PARSE_HEAD)?;
    let (path, url) = rest.split_once(STDLIB_URL)?;
    let (_, name) = path.rsplit_once('/')?;
    let (_, inner) = url.strip_suffix(')')?.split_once(STDLIB_DIR)?;
    (inner == name && !name.is_empty())
        .then(|| format!("Parsing file <STDLIB>/{name}{STDLIB_URL}{url}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::normalizer::normalize_run_fixed_fp;

    const BANNER_18: &str = "TLC2 Version 2026.12.16.022133 (rev: 7c00e6c)";
    const STDLIB_18: &str = "Parsing file /private/var/folders/T/tlc-130/Naturals.tla (jar:file:/x/tla2tools-1.8.0.jar!/tla2sany/StandardModules/Naturals.tla)";

    #[test]
    fn the_18_banner_and_the_174_banner_mask_to_the_same_line() {
        assert_eq!(
            mask_tlc18(&format!("{BANNER_18}\n")),
            "TLC2 Version <VERSION>\n"
        );
        assert_eq!(
            mask_tlc18(&format!("{TLC174_BANNER}\n")),
            "TLC2 Version <VERSION>\n"
        );
    }

    #[test]
    fn other_version_lines_stay_as_they_are() {
        for line in [
            "TLC2 Version 2.20 of 08 August 2024 (rev: 5a47802)",
            "TLC2 Version 2026.12.16 (rev: 7c00e6c)",
            "TLC2 Version 2026.12.16.022133 (rev: xyz1234)",
            "TLC2 Version 2026.12.16.022133 (rev: 7c00e6c) extra",
            "  TLC2 Version 2026.12.16.022133 (rev: 7c00e6c)",
            "Print: TLC2 Version 2.19 of 08 August 2024 (rev: 5a47802)",
        ] {
            assert_eq!(mask_tlc18(line), line);
        }
    }

    #[test]
    fn the_18_standard_module_line_keeps_its_jar_url_and_loses_the_temporary_folder() {
        let text = canonical_text_tlc18(&RunStatus::Exited(0), STDLIB_18, "", "/sandbox");
        assert_eq!(
            text,
            "Parsing file <STDLIB>/Naturals.tla (jar:file:<JAR>!/tla2sany/StandardModules/Naturals.tla)\nstatus exit:0\n"
        );
    }

    #[test]
    fn parse_lines_that_are_not_the_18_standard_module_form_stay_as_they_are() {
        for line in [
            "Parsing file /sandbox/Ok.tla",
            "Parsing file /tmp/Naturals.tla (jar:file:/x.jar!/tla2sany/StandardModules/TLC.tla)",
            "Parsing file /tmp/Naturals.tla (jar:file:/x.jar!/elsewhere/Naturals.tla)",
            "Parsing file jar:file:/bin/tlc-rs!/tla2sany/StandardModules/Naturals.tla",
        ] {
            assert_eq!(mask_tlc18(line), line);
        }
    }

    #[test]
    fn only_the_epoch_of_the_trace_exploration_spec_path_is_masked() {
        assert_eq!(
            mask_tlc18("Trace exploration spec path: ./Counter_TTrace_1797651067.tla"),
            "Trace exploration spec path: ./Counter_TTrace_<EPOCH>.tla"
        );
        for line in [
            "Trace exploration spec path: ./Counter_TTrace_.tla",
            "Trace exploration spec path: ./Counter_TTrace_17x.tla",
            "Trace exploration spec path: ./Counter_TTrace_1797651067.bin",
            "Print: ./Counter_TTrace_1797651067.tla",
        ] {
            assert_eq!(mask_tlc18(line), line);
        }
    }

    #[test]
    fn the_18_usage_line_loses_the_program_name_and_keeps_its_help_option() {
        assert_eq!(mask_tlc18(JAR_USAGE), USAGE_MASK);
        let tlc_rs = "Usage: tlc-rs [options] <Spec>[.tla]   (run 'tlc-rs -h' for help)";
        assert_eq!(mask_tlc18(tlc_rs), tlc_rs);
        let text = canonical_text_tlc18(&RunStatus::Exited(1), tlc_rs, "", "");
        assert_eq!(text, "Usage: <TLC> [-option] inputfile\nstatus exit:1\n");
        assert_ne!(
            canonical_text_tlc18(&RunStatus::Exited(1), JAR_USAGE, "", ""),
            text,
            "the [-help] difference stays visible"
        );
    }

    #[test]
    fn line_ends_and_an_empty_stderr_are_kept() {
        assert_eq!(mask_tlc18(""), "");
        assert_eq!(mask_tlc18("a\r\nb"), "a\r\nb");
        assert_eq!(
            mask_tlc18(&format!("{BANNER_18}\r\nx\n")),
            "TLC2 Version <VERSION>\r\nx\n"
        );
        let text = canonical_text_tlc18(&RunStatus::Exited(1), "x\n", "", "");
        assert_eq!(text, "x\nstatus exit:1\n");
    }

    #[test]
    fn the_174_normalizer_does_not_mask_the_banner_or_the_18_module_line() {
        let raw = format!("{TLC174_BANNER}\n{BANNER_18}\n");
        assert_eq!(normalize_run_fixed_fp(&raw, "", ""), raw);
        let line = normalize_run_fixed_fp(STDLIB_18, "", "");
        assert!(line.ends_with("Naturals.tla)\n"), "{line}");
        assert!(!line.contains("(jar:file:"), "{line}");
    }
}
