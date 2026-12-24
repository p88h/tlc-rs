use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tlc-rs"))
}

fn temp_dir(label: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("tlcrs-tel-cap-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn write_case(dir: &Path, name: &str, tla: &str, cfg: &str) {
    fs::write(dir.join(format!("{name}.tla")), tla).expect("write tla");
    fs::write(dir.join(format!("{name}.cfg")), cfg).expect("write cfg");
}

#[test]
fn continue_mode_reports_exact_entity_counters_in_snapshot_json() {
    let dir = temp_dir("continue-counters");
    let tla = "---- MODULE MultiInv ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 3 /\\ x' = x + 1\nTypeOK == x \\in 0..3\nSafety == x < 2\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nINVARIANT Safety\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "MultiInv", tla, cfg);
    let snap = dir.join("progress.json");

    let out = Command::new(bin())
        .current_dir(&dir)
        .env_remove("TLCRS_PROGRESS_JSON")
        .args([
            format!("--tlcrs-progress-json=snapshot:{}", snap.display()),
            "-continue".to_string(),
            "-fp".to_string(),
            "0".to_string(),
            "-seed".to_string(),
            "1".to_string(),
            "-config".to_string(),
            "MultiInv.cfg".to_string(),
            "MultiInv.tla".to_string(),
        ])
        .output()
        .expect("run tlc-rs");

    assert_eq!(out.status.code(), Some(0));
    let content = fs::read_to_string(&snap).expect("read snapshot");
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "snapshot must stay O(1) single JSON line");
    let line = lines[0];
    assert!(line.contains("\"schema\":\"tlcrs.progress.v1\""), "{line}");
    assert!(line.contains("\"final\":true"), "{line}");
    assert!(
        line.contains("\"total_failures\":2"),
        "expected 2 violations for x=2 and x=3: {line}"
    );
    assert!(
        line.contains(
            "\"TypeOK\":{\"status\":\"ok\",\"failures\":0,\"eval_errors\":0,\"first_level\":null,\"last_level\":null}"
        ),
        "{line}"
    );
    assert!(
        line.contains(
            "\"Safety\":{\"status\":\"violated\",\"failures\":2,\"eval_errors\":0,\"first_level\":3,\"last_level\":4}"
        ),
        "{line}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_progress_reports_failed_entity_summary_over_o1_snapshot() {
    let dir = temp_dir("mcp-failed-entity");
    let tla = "---- MODULE McpFail ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 2 /\\ x' = x + 1\nTypeOK == x \\in 0..2\nSafety == x < 2\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nINVARIANT Safety\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "McpFail", tla, cfg);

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
        .join("McpFail.tla")
        .display()
        .to_string()
        .replace('\\', "\\\\");

    let req = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{{\"name\":\"tlcrs_check_run\",\"arguments\":{{\"spec\":\"{spec_path}\",\"workers\":1}},\"_meta\":{{\"progressToken\":\"e7\"}}}}}}\n"
    );
    stdin.write_all(req.as_bytes()).expect("write call");
    stdin.flush().expect("flush call");

    let mut progress_lines = Vec::new();
    let reply_line = loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read line");
        assert!(n > 0, "unexpected EOF waiting for reply");
        if line.contains("\"method\":\"notifications/progress\"") {
            progress_lines.push(line);
        } else {
            break line;
        }
    };
    assert!(!progress_lines.is_empty(), "expected progress events");
    let last = progress_lines.last().unwrap();
    assert!(last.contains("failures=1"), "last={last}");
    assert!(last.contains("failed=[Safety:1]"), "last={last}");
    assert!(reply_line.contains("\"id\":7"), "{reply_line}");
    assert!(reply_line.contains("\\\"exit\\\":12"), "{reply_line}");

    drop(stdin);
    let _ = child.wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn progress_json_refuses_empty_snapshot_prefix() {
    let out = Command::new(bin())
        .args(["--tlcrs-progress-json=snapshot:", "Missing.tla"])
        .output()
        .expect("run tlc-rs");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("snapshot: requires a file path"));
}

#[test]
fn dfid_continue_and_temporal_property_name_are_attributed_accurately() {
    let dir_dfid = temp_dir("dfid-continue");
    let tla_dfid = "---- MODULE DfidInv ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 3 /\\ x' = x + 1\nSafety == x < 2\n====\n";
    let cfg_dfid = "INIT Init\nNEXT Next\nINVARIANT Safety\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_dfid, "DfidInv", tla_dfid, cfg_dfid);
    let snap_dfid = dir_dfid.join("progress.json");
    let out_dfid = Command::new(bin())
        .current_dir(&dir_dfid)
        .args([
            format!("--tlcrs-progress-json=snapshot:{}", snap_dfid.display()),
            "-dfid".to_string(),
            "4".to_string(),
            "-continue".to_string(),
            "-config".to_string(),
            "DfidInv.cfg".to_string(),
            "DfidInv.tla".to_string(),
        ])
        .output()
        .expect("run dfid");
    assert_eq!(out_dfid.status.code(), Some(0));
    let raw_dfid = fs::read_to_string(&snap_dfid).expect("read dfid snapshot");
    assert!(raw_dfid.contains("\"total_failures\":2"), "{raw_dfid}");
    assert!(
        raw_dfid.contains("\"Safety\":{\"status\":\"violated\",\"failures\":2"),
        "{raw_dfid}"
    );
    let _ = fs::remove_dir_all(&dir_dfid);

    let dir_temp = temp_dir("temp-prop");
    let tla_temp = "---- MODULE TempProp ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x\nEventuallyTwo == <>(x = 2)\n====\n";
    let cfg_temp = "SPECIFICATION Spec\nPROPERTY EventuallyTwo\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_temp, "TempProp", tla_temp, cfg_temp);
    let snap_temp = dir_temp.join("progress.json");
    let out_temp = Command::new(bin())
        .current_dir(&dir_temp)
        .args([
            format!("--tlcrs-progress-json=snapshot:{}", snap_temp.display()),
            "-config".to_string(),
            "TempProp.cfg".to_string(),
            "TempProp.tla".to_string(),
        ])
        .output()
        .expect("run temporal");
    assert_eq!(out_temp.status.code(), Some(13));
    let raw_temp = fs::read_to_string(&snap_temp).expect("read temporal snapshot");
    assert!(raw_temp.contains("\"total_entities\":1"), "{raw_temp}");
    assert!(
        raw_temp.contains("\"EventuallyTwo\":{\"status\":\"violated\",\"failures\":1"),
        "{raw_temp}"
    );
    let _ = fs::remove_dir_all(&dir_temp);
}

#[test]
fn simulate_mode_publishes_progress_and_entity_counters_in_snapshot_json() {
    let dir_inv = temp_dir("sim-inv");
    let tla_inv = "---- MODULE SimInv ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 3 /\\ x' = x + 1\nTypeOK == x \\in 0..3\nSafety == x < 2\n====\n";
    let cfg_inv =
        "INIT Init\nNEXT Next\nINVARIANT TypeOK\nINVARIANT Safety\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_inv, "SimInv", tla_inv, cfg_inv);
    let snap_inv = dir_inv.join("progress.json");
    let out_inv = Command::new(bin())
        .current_dir(&dir_inv)
        .env_remove("TLCRS_PROGRESS_JSON")
        .args([
            format!("--tlcrs-progress-json=snapshot:{}", snap_inv.display()),
            "-simulate".to_string(),
            "num=4".to_string(),
            "-depth".to_string(),
            "5".to_string(),
            "-continue".to_string(),
            "-seed".to_string(),
            "1".to_string(),
            "-aril".to_string(),
            "0".to_string(),
            "-config".to_string(),
            "SimInv.cfg".to_string(),
            "SimInv.tla".to_string(),
        ])
        .output()
        .expect("run simulate continue");
    assert_eq!(out_inv.status.code(), Some(255));
    let content_inv = fs::read_to_string(&snap_inv).expect("read simulate snapshot");
    let lines_inv: Vec<&str> = content_inv
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(
        lines_inv.len(),
        1,
        "snapshot must stay O(1) single JSON line"
    );
    let line_inv = lines_inv[0];
    assert!(line_inv.contains("\"final\":true"), "{line_inv}");
    assert!(line_inv.contains("\"total_failures\":4"), "{line_inv}");
    assert!(!line_inv.contains("\"generated\":0"), "{line_inv}");
    assert!(
        line_inv.contains(
            "\"TypeOK\":{\"status\":\"ok\",\"failures\":0,\"eval_errors\":0,\"first_level\":null,\"last_level\":null}"
        ),
        "{line_inv}"
    );
    assert!(
        line_inv.contains(
            "\"Safety\":{\"status\":\"violated\",\"failures\":4,\"eval_errors\":0,\"first_level\":3,\"last_level\":3}"
        ),
        "{line_inv}"
    );
    let _ = fs::remove_dir_all(&dir_inv);

    let dir_dl = temp_dir("sim-deadlock");
    let tla_dl = "---- MODULE SimDeadlock ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x < 1 /\\ x' = x + 1\n====\n";
    let cfg_dl = "INIT Init\nNEXT Next\nCHECK_DEADLOCK TRUE\n";
    write_case(&dir_dl, "SimDeadlock", tla_dl, cfg_dl);
    let snap_dl = dir_dl.join("progress.json");
    let out_dl = Command::new(bin())
        .current_dir(&dir_dl)
        .env_remove("TLCRS_PROGRESS_JSON")
        .args([
            format!("--tlcrs-progress-json=snapshot:{}", snap_dl.display()),
            "-simulate".to_string(),
            "num=2".to_string(),
            "-depth".to_string(),
            "3".to_string(),
            "-seed".to_string(),
            "1".to_string(),
            "-aril".to_string(),
            "0".to_string(),
            "-config".to_string(),
            "SimDeadlock.cfg".to_string(),
            "SimDeadlock.tla".to_string(),
        ])
        .output()
        .expect("run simulate deadlock");
    assert_eq!(out_dl.status.code(), Some(11));
    let raw_dl = fs::read_to_string(&snap_dl).expect("read simulate deadlock snapshot");
    assert!(raw_dl.contains("\"total_failures\":1"), "{raw_dl}");
    assert!(
        raw_dl.contains(
            "\"deadlock\":{\"status\":\"violated\",\"failures\":1,\"eval_errors\":0,\"first_level\":2,\"last_level\":2}"
        ),
        "{raw_dl}"
    );
    let _ = fs::remove_dir_all(&dir_dl);

    let dir_lim = temp_dir("sim-limit-implied");
    let tla_lim = "---- MODULE SimLim ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x' = x + 1\nInitProp == x = 0\n====\n";
    let cfg_lim = "INIT Init\nNEXT Next\nPROPERTY InitProp\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_lim, "SimLim", tla_lim, cfg_lim);
    let snap_lim = dir_lim.join("progress.json");
    let out_lim = Command::new(bin())
        .current_dir(&dir_lim)
        .env_remove("TLCRS_PROGRESS_JSON")
        .args([
            format!("--tlcrs-progress-json=snapshot:{}", snap_lim.display()),
            "--tlcrs-max-time".to_string(),
            "1".to_string(),
            "-simulate".to_string(),
            "-depth".to_string(),
            "50".to_string(),
            "-seed".to_string(),
            "1".to_string(),
            "-aril".to_string(),
            "0".to_string(),
            "-config".to_string(),
            "SimLim.cfg".to_string(),
            "SimLim.tla".to_string(),
        ])
        .output()
        .expect("run simulate max time");
    let raw_lim = fs::read_to_string(&snap_lim).expect("read simulate limit snapshot");
    assert_eq!(out_lim.status.code(), Some(4), "{raw_lim}");
    assert!(raw_lim.contains("\"final\":true"), "{raw_lim}");
    assert!(raw_lim.contains("\"total_eval_errors\":0"), "{raw_lim}");
    assert!(raw_lim.contains("\"total_entities\":0"), "{raw_lim}");
    assert!(!raw_lim.contains("InitProp"), "{raw_lim}");
    let _ = fs::remove_dir_all(&dir_lim);
}
