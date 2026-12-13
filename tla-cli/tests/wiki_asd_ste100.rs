use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn strip_inline_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '`' {
            i += 1;
            while i < chars.len() && chars[i] != '`' {
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            out.push_str("CODE");
        } else if chars[i] == '[' {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            let label: String = chars[start..i].iter().collect();
            if i + 1 < chars.len() && chars[i] == ']' && chars[i + 1] == '(' {
                i += 2;
                while i < chars.len() && chars[i] != ')' {
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
                out.push_str(&label);
            } else {
                out.push('[');
                out.push_str(&label);
            }
        } else if chars[i] == '*' {
            i += 1;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn count_words(s: &str) -> usize {
    s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '/')
        .filter(|w| !w.is_empty())
        .count()
}

#[test]
fn official_wiki_enforces_human_llm_pairs_sidebar_and_asd_ste100() {
    let root = repo_root();
    let wiki = root.join("wiki");
    assert!(wiki.is_dir(), "wiki directory must exist");

    let pairs = [
        ("Home.md", "Home-LLM.md"),
        ("01-Install-tlc-rs.md", "01-Install-tlc-rs-LLM.md"),
        (
            "02-Install-Addons-By-Harness.md",
            "02-Install-Addons-By-Harness-LLM.md",
        ),
        (
            "03-Configuration-Global-And-Project.md",
            "03-Configuration-Global-And-Project-LLM.md",
        ),
        ("04-Quick-Guide.md", "04-Quick-Guide-LLM.md"),
        ("05-Release-Governance.md", "05-Release-Governance-LLM.md"),
        (
            "06-Java-TLC-Parity-And-Model-Checking-Benchmarks.md",
            "06-Java-TLC-Parity-And-Model-Checking-Benchmarks-LLM.md",
        ),
        (
            "07-Guided-Samples-For-Developers.md",
            "07-Guided-Samples-For-Developers-LLM.md",
        ),
        (
            "Sample-01-Two-Phase-Commit.md",
            "Sample-01-Two-Phase-Commit-LLM.md",
        ),
        (
            "Sample-02-Payment-Escrow-Dead-Code.md",
            "Sample-02-Payment-Escrow-Dead-Code-LLM.md",
        ),
        (
            "Sample-03-Broken-Mutex-Race-Condition.md",
            "Sample-03-Broken-Mutex-Race-Condition-LLM.md",
        ),
        (
            "Sample-04-Dining-Philosophers-Deadlock.md",
            "Sample-04-Dining-Philosophers-Deadlock-LLM.md",
        ),
        (
            "Sample-05-Unfair-Channel-Livelock.md",
            "Sample-05-Unfair-Channel-Livelock-LLM.md",
        ),
        (
            "Sample-06-Unbounded-Queue-Resource-Limits.md",
            "Sample-06-Unbounded-Queue-Resource-Limits-LLM.md",
        ),
        (
            "Sample-07-Tax-Reform-Pricing-Engine.md",
            "Sample-07-Tax-Reform-Pricing-Engine-LLM.md",
        ),
        (
            "Sample-08-Engine-Self-Verification.md",
            "Sample-08-Engine-Self-Verification-LLM.md",
        ),
        (
            "Sample-09-PlusCal-Token-Bucket.md",
            "Sample-09-PlusCal-Token-Bucket-LLM.md",
        ),
    ];

    let sidebar = fs::read_to_string(wiki.join("_Sidebar.md")).expect("_Sidebar.md");
    let footer = fs::read_to_string(wiki.join("_Footer.md")).expect("_Footer.md");
    let llms_txt = fs::read_to_string(wiki.join("llms.txt")).expect("llms.txt");
    let qg_llm =
        fs::read_to_string(wiki.join("04-Quick-Guide-LLM.md")).expect("04-Quick-Guide-LLM.md");
    assert!(footer.contains("ASD-STE100"));
    for required_token in [
        "VALID_EXHAUSTIVE",
        "DFID_BOUNDED_VALID",
        "SIMULATION_COMPLETED",
        "LIMIT_STOPPED",
        "PAUSED_CHECKPOINT",
        "DEADLOCK_REACHED",
        "INVARIANT_VIOLATED",
        "TEMPORAL_VIOLATED",
        "ASSUME_VIOLATED",
        "ASSERT_FAILED",
        "EVALUATION_ERROR",
        "SYNTAX_OR_SEMA_ERROR",
        "CONFIG_ERROR",
        "PCAL_TRANSLATED",
        "PCAL_SYNCED",
        "PCAL_DRIFT",
        "SANY_VALID",
        "tlcrs.trace.v1",
        "STEP_DELTA",
        "SPEC_DATA",
        "--tlcrs-max-time",
        "--tlcrs-max-memory",
        "--tlcrs-report-html",
        "tlcrs_check_run",
        "translate_pcal",
        "recover_from",
    ] {
        assert!(
            qg_llm.contains(required_token),
            "04-Quick-Guide-LLM.md missing contract token {required_token}"
        );
    }
    for stale_token in [
        "INVARIANT_VIOLATION|",
        "TEMPORAL_VIOLATION|",
        "SANY_ERROR",
        "CFG_ERROR",
        "BOUNDED_PARTIAL",
        "VALID_WITH_DEAD_ACTIONS",
    ] {
        assert!(
            !qg_llm.contains(stale_token),
            "04-Quick-Guide-LLM.md contains stale verdict token {stale_token}"
        );
    }

    for (human, llm) in pairs {
        let h_path = wiki.join(human);
        let l_path = wiki.join(llm);
        let h_txt = fs::read_to_string(&h_path).unwrap_or_else(|_| panic!("missing {human}"));
        let l_txt = fs::read_to_string(&l_path).unwrap_or_else(|_| panic!("missing {llm}"));
        let h_slug = human.trim_end_matches(".md");
        let l_slug = llm.trim_end_matches(".md");

        assert!(
            h_txt.contains(&format!("(./{l_slug})")),
            "{human} must link to {l_slug}"
        );
        assert!(
            l_txt.contains(&format!("(./{h_slug})")),
            "{llm} must link to {h_slug}"
        );
        assert!(
            sidebar.contains(&format!("(./{h_slug})")),
            "_Sidebar.md missing {h_slug}"
        );
        assert!(
            sidebar.contains(&format!("(./{l_slug})")),
            "_Sidebar.md missing {l_slug}"
        );
        assert!(llms_txt.contains(llm), "llms.txt missing {llm}");
        for token in [
            "WHO=llm-agent",
            "WHAT=",
            "WHEN=",
            "WHERE=",
            "WHY=",
            "HOW=",
            "HOW_MUCH=",
        ] {
            assert!(l_txt.contains(token), "{llm} missing 5W2H field {token}");
        }
    }

    let mut entries: Vec<_> = fs::read_dir(&wiki)
        .expect("read wiki")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
        .collect();
    entries.sort();

    for md in entries {
        let content = fs::read_to_string(&md).expect("read md");
        let mut in_fence = false;
        for (idx, raw) in content.lines().enumerate() {
            let trimmed = raw.trim();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if !in_fence {
                let prose_only = strip_inline_markup(trimmed).to_ascii_lowercase();
                assert!(
                    !prose_only
                        .split(|c: char| !c.is_ascii_alphabetic())
                        .any(|w| w == "oracle"),
                    "{}:{} uses ambiguous word 'oracle' outside code span: {trimmed}",
                    md.display(),
                    idx + 1
                );
            }
            if in_fence
                || trimmed.is_empty()
                || trimmed.starts_with('#')
                || trimmed.starts_with('|')
                || trimmed.starts_with("---")
                || trimmed.starts_with("* [")
            {
                continue;
            }
            let stripped = strip_inline_markup(trimmed);
            let lower = stripped.to_ascii_lowercase();
            for banned in ["never", "avoid"] {
                assert!(
                    !lower
                        .split(|c: char| !c.is_ascii_alphabetic())
                        .any(|w| w == banned),
                    "{}:{} contains banned non-STE word '{banned}': {trimmed}",
                    md.display(),
                    idx + 1
                );
            }
            let is_numbered = trimmed
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
                && trimmed.contains(". ");
            if is_numbered {
                assert!(
                    !stripped.contains(';'),
                    "{}:{} numbered procedural step must not join instructions with ';'",
                    md.display(),
                    idx + 1
                );
            }
            let limit = if is_numbered { 20 } else { 25 };
            let body = stripped
                .trim_start_matches(|c: char| {
                    c.is_ascii_digit() || c == '.' || c == '>' || c == '-' || c == ' '
                })
                .to_string();
            for sentence in body.split(". ") {
                let wc = count_words(sentence);
                assert!(
                    wc <= limit,
                    "{}:{} sentence has {wc} words (max {limit}): {sentence}",
                    md.display(),
                    idx + 1
                );
            }
        }
    }
}

fn collect_markdown_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read dir");
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_markdown_recursive(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

#[test]
fn repository_docs_stay_decoupled_from_external_projects() {
    let root = repo_root();
    assert!(
        !root.join(".acvcignore").exists(),
        ".acvcignore must not exist in tlc-rs repository root"
    );
    let readme = root.join("README.md");
    let mut docs = vec![
        root.join("README.pt-BR.md"),
        root.join("README.es.md"),
        root.join("README.fr.md"),
        root.join("NOTICE"),
        root.join("CONTRIBUTING.md"),
        root.join("SECURITY.md"),
        root.join(".gitignore"),
    ];
    collect_markdown_recursive(&root.join("wiki"), &mut docs);
    collect_markdown_recursive(&root.join("obsidian-vault"), &mut docs);
    collect_markdown_recursive(&root.join("examples"), &mut docs);
    collect_markdown_recursive(&root.join("addons"), &mut docs);
    for doc in docs {
        let lower = fs::read_to_string(&doc)
            .expect("read doc")
            .to_ascii_lowercase();
        for external in ["agent-c", "acvc"] {
            assert!(
                !lower.contains(external),
                "{} must not mention external project '{external}'",
                doc.display()
            );
        }
    }
    let readme_text = fs::read_to_string(&readme).expect("read README.md");
    let lower = readme_text.to_ascii_lowercase();
    let marker = "## 10. built with";
    assert!(
        lower.contains(marker),
        "README.md must contain the Built With section"
    );
    let prefix = lower.split(marker).next().unwrap_or_default();
    for external in ["agent-c", "acvc"] {
        assert!(
            !prefix.contains(external),
            "README.md must not mention external project '{external}' before Built With"
        );
    }
}
