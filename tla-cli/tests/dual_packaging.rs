use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static DUAL_SEQ: AtomicU64 = AtomicU64::new(0);

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tlc-rs"))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn temp_dir(label: &str) -> PathBuf {
    let n = DUAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("tlcrs-dual-pkg-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn stage_dual_release(rel_dir: &Path, tag: &str, include_jit: bool, drop_jit_target: &str) {
    let root = repo_root();
    let build_addons = Command::new("bash")
        .arg(root.join("addons/build-release-addons.sh"))
        .arg(tag)
        .arg(rel_dir)
        .output()
        .expect("build-release-addons");
    assert_eq!(
        build_addons.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&build_addons.stderr)
    );

    let script = r#"
import hashlib, pathlib, shutil, sys, tarfile
rel = pathlib.Path(sys.argv[1])
bin_src = pathlib.Path(sys.argv[2])
tag = sys.argv[3]
include_jit = sys.argv[4] == "1"
drop_target = sys.argv[5]
targets = [
    'aarch64-apple-darwin',
    'x86_64-apple-darwin',
    'aarch64-unknown-linux-gnu',
    'x86_64-unknown-linux-gnu',
]
names = ['tlc-rs']
if include_jit:
    names.append('tlc-rs-jit')
for name in names:
    for t in targets:
        if name == 'tlc-rs-jit' and t == drop_target:
            continue
        pkg = f'{name}-{tag}-{t}'
        st = rel / pkg
        st.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(bin_src, st / name)
        (st / 'LICENSE').write_text('MIT\n', encoding='utf-8')
        (st / 'NOTICE').write_text('NOTICE\n', encoding='utf-8')
        (st / 'README.md').write_text('README\n', encoding='utf-8')
        with tarfile.open(rel / f'{pkg}.tar.gz', 'w:gz') as tf:
            tf.add(st, arcname=pkg)
        shutil.rmtree(st)
lines = []
for f in sorted(rel.iterdir()):
    if f.is_file() and f.name != 'SHA256SUMS.txt':
        h = hashlib.sha256(f.read_bytes()).hexdigest()
        lines.append(f'{h}  {f.name}')
(rel / 'SHA256SUMS.txt').write_text('\n'.join(lines) + '\n', encoding='utf-8')
"#;

    let status = Command::new("python3")
        .args(["-c", script])
        .arg(rel_dir)
        .arg(bin())
        .arg(tag)
        .arg(if include_jit { "1" } else { "0" })
        .arg(drop_jit_target)
        .output()
        .expect("stage dual release");
    assert_eq!(
        status.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
}

#[test]
fn render_formulas_generates_all_three_formulas_and_fails_closed_when_jit_asset_missing() {
    let dir = temp_dir("formulas");
    let root = repo_root();
    let tag = "v0.4.0";
    let rel_ok = dir.join("rel-ok");
    let out_ok = dir.join("out-ok");
    stage_dual_release(&rel_ok, tag, true, "");

    let ok = Command::new("python3")
        .arg(root.join("addons/homebrew/render-formulas.py"))
        .args(["--repo", "samuraisatoshi/tlc-rs", "--tag", tag, "--sums"])
        .arg(rel_ok.join("SHA256SUMS.txt"))
        .arg("--out-dir")
        .arg(&out_ok)
        .arg("--require-jit")
        .output()
        .expect("render ok");
    assert_eq!(
        ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    for rb in ["tlc-rs.rb", "tlc-rs-jit.rb", "tlc-rs-addons.rb"] {
        assert!(out_ok.join(rb).is_file(), "missing {rb}");
    }
    let jit_rb = fs::read_to_string(out_ok.join("tlc-rs-jit.rb")).expect("read jit rb");
    assert!(jit_rb.contains("class TlcRsJit < Formula"));
    assert!(jit_rb.contains("bin.install \"tlc-rs-jit\""));
    assert!(jit_rb.contains("tlc-rs-jit --help-llm general"));

    if Command::new("ruby").arg("--version").output().is_ok() {
        for rb in ["tlc-rs.rb", "tlc-rs-jit.rb", "tlc-rs-addons.rb"] {
            let chk = Command::new("ruby")
                .arg("-c")
                .arg(out_ok.join(rb))
                .output()
                .expect("ruby -c");
            assert_eq!(
                chk.status.code(),
                Some(0),
                "{rb}: {}",
                String::from_utf8_lossy(&chk.stderr)
            );
        }
    }

    let out_auto = dir.join("out-auto");
    let auto_ok = Command::new("python3")
        .arg(root.join("addons/homebrew/render-formulas.py"))
        .args(["--repo", "samuraisatoshi/tlc-rs", "--tag", tag, "--sums"])
        .arg(rel_ok.join("SHA256SUMS.txt"))
        .arg("--out-dir")
        .arg(&out_auto)
        .output()
        .expect("render auto");
    assert_eq!(
        auto_ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&auto_ok.stderr)
    );
    assert!(out_auto.join("tlc-rs-jit.rb").is_file());

    let rel_missing = dir.join("rel-missing");
    let out_missing = dir.join("out-missing");
    stage_dual_release(&rel_missing, tag, true, "x86_64-apple-darwin");
    let auto_missing = Command::new("python3")
        .arg(root.join("addons/homebrew/render-formulas.py"))
        .args(["--repo", "samuraisatoshi/tlc-rs", "--tag", tag, "--sums"])
        .arg(rel_missing.join("SHA256SUMS.txt"))
        .arg("--out-dir")
        .arg(&out_missing)
        .output()
        .expect("render auto missing");
    assert_ne!(auto_missing.status.code(), Some(0));
    assert!(!out_missing.join("tlc-rs-jit.rb").exists());

    let missing = Command::new("python3")
        .arg(root.join("addons/homebrew/render-formulas.py"))
        .args(["--repo", "samuraisatoshi/tlc-rs", "--tag", tag, "--sums"])
        .arg(rel_missing.join("SHA256SUMS.txt"))
        .arg("--out-dir")
        .arg(&out_missing)
        .arg("--require-jit")
        .output()
        .expect("render missing");
    assert_ne!(missing.status.code(), Some(0));
    assert!(!out_missing.join("tlc-rs-jit.rb").exists());

    let rel_no_jit = dir.join("rel-no-jit");
    let out_req = dir.join("out-req");
    stage_dual_release(&rel_no_jit, tag, false, "");
    let req_fail = Command::new("python3")
        .arg(root.join("addons/homebrew/render-formulas.py"))
        .args(["--repo", "samuraisatoshi/tlc-rs", "--tag", tag, "--sums"])
        .arg(rel_no_jit.join("SHA256SUMS.txt"))
        .arg("--out-dir")
        .arg(&out_req)
        .arg("--require-jit")
        .output()
        .expect("render req fail");
    assert_ne!(req_fail.status.code(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn installer_keeps_jit_opt_in_installs_both_binaries_and_rejects_symlinks_and_bad_sums() {
    let dir = temp_dir("install");
    let tag = "v0.4.0";
    let rel = dir.join("rel");
    let home = dir.join("home");
    fs::create_dir_all(&home).expect("home");
    stage_dual_release(&rel, tag, true, "");
    let base_url = format!("file://{}", rel.display());

    let default_prefix = dir.join("prefix-default");
    let default_run = Command::new("sh")
        .arg(rel.join("install.sh"))
        .args(["--version", tag, "--prefix"])
        .arg(&default_prefix)
        .env("TLCRS_RELEASE_BASE_URL", &base_url)
        .env("HOME", &home)
        .env_remove("TLCRS_WITH_JIT")
        .output()
        .expect("default install");
    assert_eq!(
        default_run.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&default_run.stderr)
    );
    assert!(default_prefix.join("bin/tlc-rs").is_file());
    assert!(!default_prefix.join("bin/tlc-rs-jit").exists());

    let bad_env = Command::new("sh")
        .arg(rel.join("install.sh"))
        .args(["--version", tag, "--prefix"])
        .arg(dir.join("prefix-env-bad"))
        .env("TLCRS_RELEASE_BASE_URL", &base_url)
        .env("TLCRS_WITH_JIT", "yes")
        .env("HOME", &home)
        .output()
        .expect("bad env install");
    assert_ne!(bad_env.status.code(), Some(0));

    let env_zero_prefix = dir.join("prefix-env-zero");
    let env_zero = Command::new("sh")
        .arg(rel.join("install.sh"))
        .args(["--version", tag, "--prefix"])
        .arg(&env_zero_prefix)
        .env("TLCRS_RELEASE_BASE_URL", &base_url)
        .env("TLCRS_WITH_JIT", "0")
        .env("HOME", &home)
        .output()
        .expect("env zero install");
    assert_eq!(env_zero.status.code(), Some(0));
    assert!(env_zero_prefix.join("bin/tlc-rs").is_file());
    assert!(!env_zero_prefix.join("bin/tlc-rs-jit").exists());

    let env_one_prefix = dir.join("prefix-env-one");
    let env_one = Command::new("sh")
        .arg(rel.join("install.sh"))
        .args(["--version", tag, "--prefix"])
        .arg(&env_one_prefix)
        .env("TLCRS_RELEASE_BASE_URL", &base_url)
        .env("TLCRS_WITH_JIT", "1")
        .env("HOME", &home)
        .output()
        .expect("env one install");
    assert_eq!(env_one.status.code(), Some(0));
    assert!(env_one_prefix.join("bin/tlc-rs").is_file());
    assert!(env_one_prefix.join("bin/tlc-rs-jit").is_file());

    let jit_prefix = dir.join("prefix-jit");
    let jit_run = Command::new("sh")
        .arg(rel.join("install.sh"))
        .args(["--version", tag, "--with-jit", "--prefix"])
        .arg(&jit_prefix)
        .env("TLCRS_RELEASE_BASE_URL", &base_url)
        .env("HOME", &home)
        .env_remove("TLCRS_WITH_JIT")
        .output()
        .expect("jit install");
    assert_eq!(
        jit_run.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&jit_run.stderr)
    );
    assert!(jit_prefix.join("bin/tlc-rs").is_file());
    assert!(jit_prefix.join("bin/tlc-rs-jit").is_file());
    assert!(String::from_utf8_lossy(&jit_run.stdout).contains("tlc-rs-jit"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_prefix = dir.join("prefix-sym");
        let sym_bin = sym_prefix.join("bin");
        fs::create_dir_all(&sym_bin).expect("sym bin");
        let decoy = dir.join("decoy");
        fs::write(&decoy, "decoy").expect("decoy");
        symlink(&decoy, sym_bin.join("tlc-rs-jit")).expect("symlink jit");

        let sym_run = Command::new("sh")
            .arg(rel.join("install.sh"))
            .args(["--version", tag, "--with-jit", "--prefix"])
            .arg(&sym_prefix)
            .env("TLCRS_RELEASE_BASE_URL", &base_url)
            .env("HOME", &home)
            .output()
            .expect("symlink jit install");
        assert_ne!(sym_run.status.code(), Some(0));
        assert_eq!(fs::read_to_string(&decoy).expect("read decoy"), "decoy");
    }

    let sums_path = rel.join("SHA256SUMS.txt");
    let orig_sums = fs::read_to_string(&sums_path).expect("read sums");
    let tampered_sums = orig_sums
        .lines()
        .map(|line| {
            if line.contains("tlc-rs-jit-") {
                let name = line.split_whitespace().nth(1).expect("asset");
                format!("0000000000000000000000000000000000000000000000000000000000000000  {name}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&sums_path, tampered_sums).expect("write tampered sums");
    let bad_prefix = dir.join("prefix-bad-jit");
    let bad_run = Command::new("sh")
        .arg(rel.join("install.sh"))
        .args(["--version", tag, "--with-jit", "--prefix"])
        .arg(&bad_prefix)
        .env("TLCRS_RELEASE_BASE_URL", &base_url)
        .env("HOME", &home)
        .output()
        .expect("bad jit sum install");
    assert_ne!(bad_run.status.code(), Some(0));
    assert!(!bad_prefix.join("bin/tlc-rs").exists());
    assert!(!bad_prefix.join("bin/tlc-rs-jit").exists());

    let _ = fs::remove_dir_all(&dir);
}
