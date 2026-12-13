use super::parse::StepDelta;

type RawState = (usize, String, String, Vec<(String, String)>);

pub fn parse_trace(lines: &[String]) -> (Vec<StepDelta>, Option<usize>, Vec<String>) {
    let mut raw_states: Vec<RawState> = Vec::new();
    let mut lasso_step = None;
    let mut current: Option<RawState> = None;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("@!@!@STARTMSG") || trimmed.starts_with("@!@!@ENDMSG") {
            if trimmed.starts_with("@!@!@ENDMSG") {
                if let Some(done) = current.take() {
                    raw_states.push(done);
                }
            }
            continue;
        }
        if let Some(num) = parse_back_to_state(trimmed) {
            lasso_step = Some(num);
            if let Some(done) = current.take() {
                raw_states.push(done);
            }
            continue;
        }
        if let Some((num, action, span)) = parse_state_header(trimmed) {
            if let Some(done) = current.take() {
                raw_states.push(done);
            }
            current = Some((num, action, span, Vec::new()));
            continue;
        }
        if let Some((_, _, _, vars)) = current.as_mut() {
            if is_trace_terminator(trimmed) {
                if let Some(done) = current.take() {
                    raw_states.push(done);
                }
            } else if let Some(assign) = trimmed.strip_prefix("/\\ ") {
                if let Some((k, v)) = assign.split_once(" = ") {
                    vars.push((clean_field(k.trim()), clean_field(v.trim())));
                }
            } else if vars.is_empty() && is_bare_var_assignment(trimmed) {
                if let Some((k, v)) = trimmed.split_once(" = ") {
                    vars.push((clean_field(k.trim()), clean_field(v.trim())));
                }
            } else if let Some((_, last_val)) = vars.last_mut() {
                if !trimmed.starts_with("Error:") {
                    last_val.push(' ');
                    last_val.push_str(&clean_field(trimmed));
                }
            }
        }
    }
    if let Some(done) = current.take() {
        raw_states.push(done);
    }

    let mut prev: Vec<(String, String)> = Vec::new();
    let mut steps = Vec::new();
    let mut changed_union: Vec<String> = Vec::new();
    for (number, action, span, vars) in raw_states {
        let mut before = Vec::new();
        let mut changes = Vec::new();
        for (k, v) in &vars {
            let prev_val = prev.iter().find(|(pk, _)| pk == k).map(|(_, pv)| pv);
            if prev_val != Some(v) {
                if let Some(pv) = prev_val {
                    before.push((k.clone(), truncate(pv, 160)));
                }
                changes.push((k.clone(), truncate(v, 160)));
                if number > 1 && !changed_union.contains(k) {
                    changed_union.push(k.clone());
                }
            }
        }
        for (k, v) in vars {
            if let Some((_, existing)) = prev.iter_mut().find(|(pk, _)| pk == &k) {
                *existing = v;
            } else {
                prev.push((k, v));
            }
        }
        steps.push(StepDelta {
            number,
            action,
            span,
            before,
            changes,
        });
    }
    (steps, lasso_step, changed_union)
}

pub fn is_trace_terminator(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.ends_with(" states left on queue.")
        || trimmed.starts_with("Finished ")
        || trimmed.starts_with("The coverage statistics ")
        || trimmed.starts_with("Model checking completed")
}

pub fn is_bare_var_assignment(trimmed: &str) -> bool {
    !trimmed.starts_with("Error:")
        && !trimmed.starts_with("@!@!@")
        && trimmed.split_once(" = ").is_some_and(|(k, _)| {
            !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

pub fn parse_back_to_state(line: &str) -> Option<usize> {
    for prefix in ["Back to state ", "Stuttering at state "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            return digits.parse().ok();
        }
    }
    None
}

pub fn parse_state_header(line: &str) -> Option<(usize, String, String)> {
    let (num_str, label) = if let Some(rest) = line.strip_prefix("State ") {
        rest.split_once(": ")?
    } else {
        let (n, l) = line.split_once(": ")?;
        if !l.starts_with('<') || n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        (n, l)
    };
    let num: usize = num_str.parse().ok()?;
    let inner = label
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(label);
    if inner == "Initial predicate" {
        return Some((num, "<Init>".to_string(), "-".to_string()));
    }
    if let Some((name, loc)) = split_location(inner) {
        let line_num = loc.split(',').next().unwrap_or("0").trim();
        let col_num = loc
            .split("col ")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .unwrap_or("1");
        let module = loc.rsplit(" of module ").next().unwrap_or("Spec").trim();
        return Some((
            num,
            clean_field(name.trim()),
            format!("{module}.tla:{line_num}:{col_num}"),
        ));
    }
    Some((num, clean_field(inner), "-".to_string()))
}

pub fn split_location(inner: &str) -> Option<(&str, &str)> {
    inner
        .rmatch_indices(" line ")
        .map(|(at, marker)| (&inner[..at], &inner[at + marker.len()..]))
        .find(|(_, loc)| is_location(loc))
}

fn is_location(loc: &str) -> bool {
    let number = |text: &str| -> Option<usize> {
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        (digits > 0).then_some(digits)
    };
    let mut rest = loc;
    for marker in [", col ", " to line ", ", col ", " of module "] {
        let Some(digits) = number(rest) else {
            return false;
        };
        let Some(next) = rest[digits..].strip_prefix(marker) else {
            return false;
        };
        rest = next;
    }
    !rest.is_empty() && !rest.contains(' ')
}

pub fn clean_field(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for esc_c in chars.by_ref() {
                    if ('@'..='~').contains(&esc_c) {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\t' || c == '\n' || c == '\r' {
            out.push(' ');
            continue;
        }
        if c.is_control()
            || ('\u{202A}'..='\u{202E}').contains(&c)
            || ('\u{2066}'..='\u{2069}').contains(&c)
        {
            continue;
        }
        out.push(c);
    }
    out
}

pub fn shell_arg(raw: &str) -> String {
    if !raw.is_empty()
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '@' | '-'))
    {
        return raw.to_string();
    }
    let escaped = raw.replace('\'', "'\\''");
    format!("'{escaped}'")
}

pub fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let head: String = value.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{head}...")
}
