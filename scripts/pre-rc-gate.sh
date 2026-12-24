#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SKIP_GH=0
SKIP_EXAMPLES=0
SKIP_SPOCK=0
EXAMPLES_TIMEOUT=35
EXAMPLES_JOBS=4
EXAMPLES_LIMIT=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-gh)
      SKIP_GH=1
      shift
      ;;
    --skip-examples)
      SKIP_EXAMPLES=1
      shift
      ;;
    --skip-spock)
      SKIP_SPOCK=1
      shift
      ;;
    --examples-timeout)
      EXAMPLES_TIMEOUT="$2"
      shift 2
      ;;
    --examples-jobs)
      EXAMPLES_JOBS="$2"
      shift 2
      ;;
    --examples-limit)
      EXAMPLES_LIMIT="$2"
      shift 2
      ;;
    *)
      echo "usage: $0 [--skip-gh] [--skip-examples] [--skip-spock] [--examples-timeout N] [--examples-jobs N] [--examples-limit N]" >&2
      exit 2
      ;;
  esac
done

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tlcrs-pre-rc.XXXXXX")"
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

echo "=== Gate 1/6: Open Issues Triage ==="
if [[ "$SKIP_GH" -eq 1 ]]; then
  echo "SKIP: --skip-gh"
else
  gh issue list --state open --limit 50 --json number,title,labels > "$WORK_DIR/issues.json"
  python3 - "$WORK_DIR/issues.json" <<'PY'
import json
import sys

issues = json.load(open(sys.argv[1], encoding="utf-8"))
blocked_labels = {"p0", "blocker", "critical-regression"}
print(f"Open issues: {len(issues)}")
blockers = []
for issue in issues:
    labels = [lbl["name"] for lbl in issue.get("labels", [])]
    print(f"  #{issue['number']}: {issue['title']} [{', '.join(labels)}]")
    if any(lbl.lower() in blocked_labels for lbl in labels):
        blockers.append(issue["number"])
if blockers:
    print(f"FAIL: blocking open issues: {blockers}", file=sys.stderr)
    sys.exit(1)
PY
fi

echo "=== Gate 2/6: Thread-Local RefCell Re-entrancy Audit ==="
python3 - <<'PY'
import pathlib
import re
import sys

roots = [pathlib.Path("tla-value/src"), pathlib.Path("tla-eval/src")]
tl_refcell_re = re.compile(r"static\s+([A-Z0-9_]+)\s*:\s*[^;]*RefCell<")
block_comment_re = re.compile(r"/\*.*?\*/", re.DOTALL)
risky_call_re = re.compile(
    r"(?:unshared_copy|deep_copy|\.fingerprint\s*\(|\.compare_to\s*\(|\.equals\s*\(|\.normalize\s*\(|\.permute\s*\(|\.eval\s*\()"
)
let_borrow_re = re.compile(
    r"\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*[^;]*\.borrow(?:_mut)?\s*\("
)
single_borrow_re = re.compile(r"\.borrow(?:_mut)?\s*\([^;]*;")
found = []
violations = []

for root in roots:
    for path in sorted(root.rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        if "thread_local!" not in text or "RefCell" not in text:
            continue
        names = tl_refcell_re.findall(text)
        for name in names:
            found.append(f"{path}:{name}")
        no_block = block_comment_re.sub("", text)
        code = "\n".join(line.split("//", 1)[0] for line in no_block.splitlines())
        for m in single_borrow_re.finditer(code):
            stmt = m.group(0)
            if risky_call_re.search(stmt):
                violations.append(f"{path}: single-statement borrow calls risky fn")
        for m in let_borrow_re.finditer(code):
            var = m.group(1)
            start = m.end()
            depth = 0
            end = len(code)
            for idx in range(start, len(code)):
                ch = code[idx]
                if ch == "{":
                    depth += 1
                elif ch == "}":
                    if depth == 0:
                        end = idx
                        break
                    depth -= 1
            scope = code[start:end]
            drop_m = re.search(rf"\bdrop\s*\(\s*{re.escape(var)}\s*\)", scope)
            if drop_m:
                scope = scope[: drop_m.start()]
            if risky_call_re.search(scope):
                violations.append(f"{path}: guard '{var}' held across risky call")

print(f"Thread-local RefCell inventory: {len(found)}")
for item in found:
    print(f"  {item}")
if violations:
    print(f"FAIL: potential RefCell re-entrancy in {violations}", file=sys.stderr)
    sys.exit(1)
PY

echo "=== Gate 3/6: Tier 1 Core + JIT Gates ==="
if command -v rustup >/dev/null 2>&1 && rustup toolchain list | grep -q '^1\.97\.1'; then
  CARGO_CI=(cargo +1.97.1)
else
  CARGO_CI=(cargo)
fi
echo "Using toolchain: $("${CARGO_CI[@]}" --version)"
"${CARGO_CI[@]}" fmt --all -- --check
"${CARGO_CI[@]}" clippy --workspace --all-targets -- -D warnings
"${CARGO_CI[@]}" test --workspace --locked
(
  cd jit
  "${CARGO_CI[@]}" fmt --all -- --check
  "${CARGO_CI[@]}" clippy --workspace --all-targets -- -D warnings
  "${CARGO_CI[@]}" test --workspace --locked
)
if command -v cargo-deny >/dev/null 2>&1; then
  cargo deny check
  cargo deny --manifest-path jit/Cargo.toml --config jit/deny.toml check
else
  echo "NOTE: cargo-deny not installed; skipping local cargo-deny check"
fi

echo "=== Gate 4/6: Formal Verification (Spock) ==="
if [[ "$SKIP_SPOCK" -eq 1 ]]; then
  echo "SKIP: --skip-spock"
elif command -v spock >/dev/null 2>&1; then
  spock check --no-cache formal/spock/
else
  echo "FAIL: spock binary not found in PATH" >&2
  exit 1
fi

echo "=== Gate 5/6: Oracle (Tier 2) 6 Differential Rulers ==="
cargo build --release --locked -p xtask -p tla-cli
(cd jit && cargo build --release --locked -p tlc-rs-jit)
./target/release/xtask eval-check
./target/release/xtask check-check
./target/release/xtask cli-check --binary ./target/release/tlc-rs --work "$WORK_DIR/cli-check" --timeout-secs 300
./target/release/xtask liveness-check --jar .refs/tla2tools.jar --binary ./target/release/tlc-rs --work "$WORK_DIR/liveness-check"
./target/release/xtask tlc18-check --binary ./target/release/tlc-rs --work "$WORK_DIR/tlc18-check"
./target/release/xtask help-check --binary ./target/release/tlc-rs --work "$WORK_DIR/help-check"

echo "=== Gate 6/6: Official tlaplus/Examples Parity vs TLC 1.8.0 ==="
if [[ "$SKIP_EXAMPLES" -eq 1 ]]; then
  echo "SKIP: --skip-examples"
else
  python3 scripts/examples-parity.py \
    --timeout "$EXAMPLES_TIMEOUT" \
    --jobs "$EXAMPLES_JOBS" \
    --limit "$EXAMPLES_LIMIT" \
    --out "$WORK_DIR/examples-results.json"
fi

echo "PRE_RC_GATE_OK"
