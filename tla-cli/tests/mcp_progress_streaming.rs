use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tlc-rs"))
}

fn temp_dir(label: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tlcrs-prog-test-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn write_case(dir: &Path, name: &str, tla: &str, cfg: &str) {
    fs::write(dir.join(format!("{name}.tla")), tla).expect("write tla");
    fs::write(dir.join(format!("{name}.cfg")), cfg).expect("write cfg");
}

fn extract_u64(line: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\":");
    let rest = line.split_once(&needle)?.1.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[test]
fn progress_json_file_streams_ndjson_and_keeps_stdout_classic() {
    let dir = temp_dir("file-ndjson");
    let tla = "---- MODULE ProgOk ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 5 /\\ x' = x + 1\nInv == x <= 5\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "ProgOk", tla, cfg);
    let prog = dir.join("progress.ndjson");

    let out = Command::new(bin())
        .current_dir(&dir)
        .env_remove("TLCRS_PROGRESS_JSON")
        .args([
            format!("--tlcrs-progress-json={}", prog.display()),
            "-fp".to_string(),
            "0".to_string(),
            "-seed".to_string(),
            "1".to_string(),
            "-config".to_string(),
            "ProgOk.cfg".to_string(),
            "ProgOk.tla".to_string(),
        ])
        .output()
        .expect("run tlc-rs");

    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Model checking completed. No error has been found."));
    assert!(!stdout.contains("tlcrs.progress.v1"));

    let raw = fs::read_to_string(&prog).expect("read progress file");
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(!lines.is_empty(), "expected at least one progress event");

    let mut prev_seq = 0u64;
    for line in &lines {
        assert!(line.contains("\"schema\":\"tlcrs.progress.v1\""), "{line}");
        assert!(line.contains("\"stage\":"), "{line}");
        assert!(line.contains("\"signal\":"), "{line}");
        assert!(line.contains("\"decision\":"), "{line}");
        let seq = extract_u64(line, "seq").expect("seq field");
        assert!(seq > prev_seq, "non-monotonic seq: {prev_seq} -> {seq}");
        prev_seq = seq;
    }
    assert!(
        lines.last().unwrap().contains("\"final\":true"),
        "expected final:true on last line: {}",
        lines.last().unwrap()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn progress_json_stderr_refuses_stdout_and_respects_env_override() {
    let dir = temp_dir("env-stderr");
    let tla = "---- MODULE ProgEnv ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x' = 1 - x\nInv == x \\in {0, 1}\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "ProgEnv", tla, cfg);

    let refused = Command::new(bin())
        .current_dir(&dir)
        .args(["--tlcrs-progress-json=stdout", "ProgEnv.tla"])
        .output()
        .expect("run stdout refused");
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stdout).contains("cannot write to stdout"));

    let stderr_out = Command::new(bin())
        .current_dir(&dir)
        .args(["--tlcrs-progress-json=stderr", "ProgEnv.tla"])
        .output()
        .expect("run stderr");
    assert_eq!(stderr_out.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&stderr_out.stderr).contains("\"schema\":\"tlcrs.progress.v1\"")
    );

    let env_on = Command::new(bin())
        .current_dir(&dir)
        .env("TLCRS_PROGRESS_JSON", "stderr")
        .args(["ProgEnv.tla"])
        .output()
        .expect("run env on");
    assert_eq!(env_on.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&env_on.stderr).contains("\"schema\":\"tlcrs.progress.v1\""));

    let cli_off = Command::new(bin())
        .current_dir(&dir)
        .env("TLCRS_PROGRESS_JSON", "stderr")
        .args(["--tlcrs-progress-json=off", "ProgEnv.tla"])
        .output()
        .expect("run cli off");
    assert_eq!(cli_off.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&cli_off.stderr).contains("tlcrs.progress.v1"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_streams_progress_notifications_for_string_and_numeric_tokens() {
    let dir = temp_dir("mcp-prog");
    let tla = "---- MODULE McpProg ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 3 /\\ x' = x + 1\nInv == x <= 3\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "McpProg", tla, cfg);

    let mut child = Command::new(bin())
        .args([
            "--tlcrs-mcp",
            "--tlcrs-mcp-root",
            &dir.display().to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");

    let mut stdin = child.stdin.take().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let spec_path = dir
        .join("McpProg.tla")
        .display()
        .to_string()
        .replace('\\', "\\\\");

    let calls = [(1, "\"tok-str\""), (2, "42")];
    for (id, tok_json) in calls {
        let req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"tools/call\",\"params\":{{\"name\":\"tlcrs_check_run\",\"arguments\":{{\"spec\":\"{spec_path}\",\"workers\":1}},\"_meta\":{{\"progressToken\":{tok_json}}}}}}}\n"
        );
        stdin.write_all(req.as_bytes()).expect("write call");
        stdin.flush().expect("flush call");

        let mut progress_lines = Vec::new();
        let reply_line = loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line).expect("read line");
            assert!(n > 0, "unexpected EOF waiting for reply {id}");
            if line.contains("\"method\":\"notifications/progress\"") {
                progress_lines.push(line);
            } else {
                break line;
            }
        };
        assert!(
            !progress_lines.is_empty(),
            "expected progress notifications for id {id}"
        );
        let mut prev = 0u64;
        for note in &progress_lines {
            assert!(
                note.contains(&format!("\"progressToken\":{tok_json}")),
                "missing token {tok_json} in {note}"
            );
            let p = extract_u64(note, "progress").expect("progress seq");
            assert!(p > prev, "non-monotonic progress: {prev} -> {p}");
            prev = p;
        }
        assert!(reply_line.contains(&format!("\"id\":{id}")), "{reply_line}");
        assert!(reply_line.contains("\\\"proof\\\":true"), "{reply_line}");
    }

    drop(stdin);
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_cancels_long_run_suppresses_reply_and_serves_ping() {
    let dir = temp_dir("mcp-cancel");
    let tla = "---- MODULE McpInf ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x' = x + 1\nInv == x >= 0\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "McpInf", tla, cfg);

    let mut child = Command::new(bin())
        .args([
            "--tlcrs-mcp",
            "--tlcrs-mcp-root",
            &dir.display().to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");

    let mut stdin = child.stdin.take().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let spec_path = dir
        .join("McpInf.tla")
        .display()
        .to_string()
        .replace('\\', "\\\\");

    let call = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/call\",\"params\":{{\"name\":\"tlcrs_check_run\",\"arguments\":{{\"spec\":\"{spec_path}\",\"workers\":1,\"max_time\":\"60s\"}},\"_meta\":{{\"progressToken\":\"c1\"}}}}}}\n"
    );
    stdin.write_all(call.as_bytes()).expect("write inf call");
    stdin.flush().expect("flush inf call");

    let mut first = String::new();
    let n = reader
        .read_line(&mut first)
        .expect("read first notification");
    assert!(n > 0);

    let cancel_started = Instant::now();
    let cancel = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":10,\"reason\":\"agent abort\"}}\n";
    let ping = "{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"ping\"}\n";
    stdin.write_all(cancel.as_bytes()).expect("write cancel");
    stdin.write_all(ping.as_bytes()).expect("write ping");
    stdin.flush().expect("flush cancel+ping");

    let mut saw_ping = false;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read after cancel");
        if n == 0 {
            break;
        }
        assert!(
            !line.contains("\"id\":10"),
            "cancelled request 10 must not emit a reply: {line}"
        );
        if line.contains("\"id\":11") {
            saw_ping = true;
            break;
        }
    }
    assert!(saw_ping, "expected ping reply 11");
    assert!(
        cancel_started.elapsed() < Duration::from_secs(3),
        "cancellation took too long: {:?}",
        cancel_started.elapsed()
    );

    drop(stdin);
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_check_run_exposes_ext_and_machine_closure_flags() {
    let dir = temp_dir("mcp-ext");
    let tla_ext = "---- MODULE McpExt ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nInc == x < 2 /\\ x' > x /\\ x' = x + 1\nLoop == x = 2 /\\ x' = 2\nNext == Inc \\/ Loop\nSpec == Init /\\ [][Next]_x /\\ WF_x(Inc)\nProp == <><<Inc>>_x\n====\n";
    let cfg_ext = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "McpExt", tla_ext, cfg_ext);

    let tla_mc = "---- MODULE McpMc ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 99)\n====\n";
    let cfg_mc = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "McpMc", tla_mc, cfg_mc);

    let mut child = Command::new(bin())
        .args([
            "--tlcrs-mcp",
            "--tlcrs-mcp-root",
            &dir.display().to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");

    let mut stdin = child.stdin.take().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let ext_path = dir
        .join("McpExt.tla")
        .display()
        .to_string()
        .replace('\\', "\\\\");
    let mc_path = dir
        .join("McpMc.tla")
        .display()
        .to_string()
        .replace('\\', "\\\\");

    let req_ext = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"tlcrs_check_run\",\"arguments\":{{\"spec\":\"{ext_path}\",\"workers\":1,\"ext\":true}}}}}}\n"
    );
    let req_mc = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"tlcrs_check_run\",\"arguments\":{{\"spec\":\"{mc_path}\",\"workers\":1,\"check_machine_closure\":true}}}}}}\n"
    );
    stdin.write_all(req_ext.as_bytes()).expect("write ext");
    stdin.write_all(req_mc.as_bytes()).expect("write mc");
    stdin.flush().expect("flush");

    let mut replies = Vec::new();
    for _ in 0..2 {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read reply");
        assert!(n > 0);
        replies.push(line);
    }
    let ext_reply = replies
        .iter()
        .find(|r| r.contains("\"id\":1"))
        .expect("id 1");
    let mc_reply = replies
        .iter()
        .find(|r| r.contains("\"id\":2"))
        .expect("id 2");
    assert!(ext_reply.contains("\\\"exit\\\":0"), "{ext_reply}");
    assert!(mc_reply.contains("\\\"exit\\\":13"), "{mc_reply}");
    assert!(mc_reply.contains("Machine closure violated"), "{mc_reply}");

    drop(stdin);
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);
}
