#!/usr/bin/env sh
set -eu

REPO="${TLCRS_GITHUB_REPO:-samuraisatoshi/tlc-rs}"
VERSION="${TLCRS_VERSION:-latest}"
PREFIX="${TLCRS_PREFIX:-$HOME/.local}"
HOSTS=""
WITH_JIT="${TLCRS_WITH_JIT:-}"

usage() {
  cat <<'EOF'
Usage: install.sh [--version <tag>] [--prefix <dir>] [--with-jit] [--host <name[,name...]|all>]

Options:
  --version <tag>   Release tag (for example v0.1.0; default: latest)
  --prefix <dir>    Install prefix (default: ~/.local)
  --with-jit        Also install optional tlc-rs-jit binary (or set TLCRS_WITH_JIT=1)
  --host <list>     Optional plugins to install: antigravity,claude,opencode,codex,grok,hermes,cursor,all
  -h, --help        Print this help message
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      [ $# -ge 2 ] || { echo "Error: missing value for --version" >&2; exit 1; }
      VERSION="$2"
      shift 2
      ;;
    --prefix)
      [ $# -ge 2 ] || { echo "Error: missing value for --prefix" >&2; exit 1; }
      PREFIX="$2"
      shift 2
      ;;
    --host)
      [ $# -ge 2 ] || { echo "Error: missing value for --host" >&2; exit 1; }
      HOSTS="$2"
      shift 2
      ;;
    --with-jit)
      WITH_JIT="1"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: unrecognized option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

validate_inputs() {
  python3 - "$REPO" "$PREFIX" "${TLCRS_RELEASE_BASE_URL:-}" "$WITH_JIT" <<'PY'
import pathlib
import re
import sys

repo, prefix, base_override, with_jit = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
if with_jit not in ("", "0", "1"):
    raise SystemExit(f"Error: invalid TLCRS_WITH_JIT '{with_jit}' (expected 0, 1, or empty)")
if not re.match(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", repo):
    raise SystemExit(f"Error: invalid GitHub repository '{repo}'")
if not prefix or prefix.startswith("-") or "\x00" in prefix:
    raise SystemExit(f"Error: invalid --prefix '{prefix}'")
p = pathlib.Path(prefix)
if ".." in p.parts:
    raise SystemExit(f"Error: parent traversal is not allowed in --prefix '{prefix}'")
for check in (p, p / "bin", p / "share", p / "share" / "tlc-rs-addons"):
    if check.is_symlink():
        raise SystemExit(f"Error: symlinked prefix component is not allowed: {check}")
if base_override:
    if base_override.startswith("-") or "\x00" in base_override:
        raise SystemExit("Error: invalid TLCRS_RELEASE_BASE_URL")
    if not (base_override.startswith("https://") or base_override.startswith("file:///")):
        raise SystemExit("Error: TLCRS_RELEASE_BASE_URL must start with https:// or file:///")
PY
}

validate_tag() {
  python3 - "$1" <<'PY'
import re
import sys

tag = sys.argv[1]
if not re.match(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.]+)?$", tag):
    raise SystemExit(f"Error: invalid release tag '{tag}'")
PY
}

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os" in
    Darwin) os_part="apple-darwin" ;;
    Linux)  os_part="unknown-linux-gnu" ;;
    *)
      echo "Error: unsupported OS '$os' (use prebuilt Windows .zip on Windows)" >&2
      exit 1
      ;;
  esac
  case "$arch" in
    arm64|aarch64) arch_part="aarch64" ;;
    x86_64|amd64)  arch_part="x86_64" ;;
    *)
      echo "Error: unsupported CPU architecture '$arch'" >&2
      exit 1
      ;;
  esac
  echo "${arch_part}-${os_part}"
}

verify_sha256() {
  sums_file="$1"
  asset_name="$2"
  asset_path="$3"
  python3 - "$sums_file" "$asset_name" "$asset_path" <<'PY'
import hashlib
import pathlib
import sys

sums_path = pathlib.Path(sys.argv[1])
asset_name = sys.argv[2]
asset_file = pathlib.Path(sys.argv[3])

expected = None
for line in sums_path.read_text(encoding="utf-8").splitlines():
    parts = line.strip().split()
    if len(parts) >= 2 and parts[1].lstrip("*") == asset_name:
        expected = parts[0].lower()
        break

if not expected:
    sys.stderr.write(f"Error: {asset_name} not found in SHA256SUMS.txt\n")
    raise SystemExit(1)

actual = hashlib.sha256(asset_file.read_bytes()).hexdigest().lower()
if actual != expected:
    sys.stderr.write(f"Error: SHA-256 mismatch for {asset_name}: expected {expected}, got {actual}\n")
    raise SystemExit(1)
PY
}

fetch_asset() {
  src_base="$1"
  name="$2"
  dest="$3"
  case "$src_base" in
    file:///*)
      local_dir="${src_base#file://}"
      cp -- "$local_dir/$name" "$dest"
      ;;
    *)
      curl -fsSL --proto '=https' --tlsv1.2 -o "$dest" -- "$src_base/$name"
      ;;
  esac
}

resolve_tag() {
  if [ -n "${TLCRS_RELEASE_BASE_URL:-}" ]; then
    if [ "$VERSION" = "latest" ]; then
      echo "Error: set --version <tag> when using TLCRS_RELEASE_BASE_URL" >&2
      exit 1
    fi
    printf '%s\n' "$VERSION"
    return
  fi
  if [ "$VERSION" = "latest" ]; then
    python3 - "$REPO" <<'PY'
import json
import re
import sys
import urllib.request

repo = sys.argv[1]
url = f"https://api.github.com/repos/{repo}/releases/latest"
req = urllib.request.Request(
    url,
    headers={"Accept": "application/vnd.github+json", "User-Agent": "tlc-rs-installer"},
)
with urllib.request.urlopen(req, timeout=15) as resp:
    data = json.loads(resp.read().decode("utf-8"))
tag = data.get("tag_name", "").strip()
if not re.match(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.]+)?$", tag):
    raise SystemExit("Error: invalid latest release tag returned by GitHub API")
print(tag)
PY
  else
    printf '%s\n' "$VERSION"
  fi
}

safe_untar() {
  archive="$1"
  dest="$2"
  strip_first="${3:-0}"
  python3 - "$archive" "$dest" "$strip_first" <<'PY'
import os
import pathlib
import sys
import tarfile

archive = pathlib.Path(sys.argv[1])
dest = pathlib.Path(sys.argv[2]).resolve()
strip = int(sys.argv[3])
dest.mkdir(parents=True, exist_ok=True)

with tarfile.open(archive, "r:gz") as tf:
    for member in tf.getmembers():
        if member.issym() or member.islnk() or member.isdev() or member.isfifo():
            raise SystemExit(f"Error: refusing special tar entry: {member.name}")
        parts = pathlib.PurePosixPath(member.name).parts
        if not parts or parts[0].startswith("/") or ".." in parts:
            raise SystemExit(f"Error: unsafe tar path: {member.name}")
        rel_parts = parts[strip:]
        if not rel_parts:
            continue
        out_path = (dest / pathlib.Path(*rel_parts)).resolve()
        try:
            out_path.relative_to(dest)
        except ValueError:
            raise SystemExit(f"Error: tar entry escapes destination: {member.name}")
        if member.isdir():
            out_path.mkdir(parents=True, exist_ok=True)
        elif member.isfile():
            out_path.parent.mkdir(parents=True, exist_ok=True)
            src = tf.extractfile(member)
            if src is not None:
                out_path.write_bytes(src.read())
                os.chmod(out_path, 0o755 if (member.mode & 0o111) else 0o644)
PY
}

validate_inputs
TARGET="$(detect_target)"
TAG="$(resolve_tag)"
validate_tag "$TAG"

if [ -n "${TLCRS_RELEASE_BASE_URL:-}" ]; then
  BASE_URL="${TLCRS_RELEASE_BASE_URL%/}"
else
  BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tlcrs-install.XXXXXX")"
trap 'rm -rf -- "$WORK_DIR"' EXIT INT TERM

BIN_ARCHIVE="tlc-rs-${TAG}-${TARGET}.tar.gz"
fetch_asset "$BASE_URL" "SHA256SUMS.txt" "$WORK_DIR/SHA256SUMS.txt"
fetch_asset "$BASE_URL" "$BIN_ARCHIVE" "$WORK_DIR/$BIN_ARCHIVE"
verify_sha256 "$WORK_DIR/SHA256SUMS.txt" "$BIN_ARCHIVE" "$WORK_DIR/$BIN_ARCHIVE"

mkdir -p -- "$WORK_DIR/unpack" "$PREFIX/bin"
for chk in "$PREFIX/bin/tlc-rs" "$PREFIX/bin/tlc-rs.new"; do
  if [ -L "$chk" ]; then
    echo "Error: refusing symlinked path: $chk" >&2
    exit 1
  fi
done
safe_untar "$WORK_DIR/$BIN_ARCHIVE" "$WORK_DIR/unpack" 0
BIN_SRC="$WORK_DIR/unpack/tlc-rs-${TAG}-${TARGET}/tlc-rs"
[ -f "$BIN_SRC" ] || { echo "Error: binary missing in archive" >&2; exit 1; }

if [ "$WITH_JIT" = "1" ]; then
  JIT_ARCHIVE="tlc-rs-jit-${TAG}-${TARGET}.tar.gz"
  fetch_asset "$BASE_URL" "$JIT_ARCHIVE" "$WORK_DIR/$JIT_ARCHIVE"
  verify_sha256 "$WORK_DIR/SHA256SUMS.txt" "$JIT_ARCHIVE" "$WORK_DIR/$JIT_ARCHIVE"

  for chk in "$PREFIX/bin/tlc-rs-jit" "$PREFIX/bin/tlc-rs-jit.new"; do
    if [ -L "$chk" ]; then
      echo "Error: refusing symlinked path: $chk" >&2
      exit 1
    fi
  done
  safe_untar "$WORK_DIR/$JIT_ARCHIVE" "$WORK_DIR/unpack-jit" 0
  JIT_SRC="$WORK_DIR/unpack-jit/tlc-rs-jit-${TAG}-${TARGET}/tlc-rs-jit"
  [ -f "$JIT_SRC" ] || { echo "Error: tlc-rs-jit binary missing in archive" >&2; exit 1; }
fi

rm -f -- "$PREFIX/bin/tlc-rs.new"
cp -- "$BIN_SRC" "$PREFIX/bin/tlc-rs.new"
chmod 0755 "$PREFIX/bin/tlc-rs.new"
mv -f -- "$PREFIX/bin/tlc-rs.new" "$PREFIX/bin/tlc-rs"
echo "[tlc-rs] installed $PREFIX/bin/tlc-rs ($TAG, $TARGET)"

if [ "$WITH_JIT" = "1" ]; then
  rm -f -- "$PREFIX/bin/tlc-rs-jit.new"
  cp -- "$JIT_SRC" "$PREFIX/bin/tlc-rs-jit.new"
  chmod 0755 "$PREFIX/bin/tlc-rs-jit.new"
  mv -f -- "$PREFIX/bin/tlc-rs-jit.new" "$PREFIX/bin/tlc-rs-jit"
  echo "[tlc-rs] installed $PREFIX/bin/tlc-rs-jit ($TAG, $TARGET)"
fi

if [ -n "$HOSTS" ]; then
  ADDONS_ARCHIVE="tlc-rs-addons-${TAG}.tar.gz"
  fetch_asset "$BASE_URL" "$ADDONS_ARCHIVE" "$WORK_DIR/$ADDONS_ARCHIVE"
  verify_sha256 "$WORK_DIR/SHA256SUMS.txt" "$ADDONS_ARCHIVE" "$WORK_DIR/$ADDONS_ARCHIVE"

  SHARE_DIR="$PREFIX/share/tlc-rs-addons"
  for chk in "$PREFIX" "$PREFIX/share" "$SHARE_DIR" "$PREFIX/bin/tlc-rs-plugin"; do
    if [ -L "$chk" ]; then
      echo "Error: refusing symlinked path: $chk" >&2
      exit 1
    fi
  done
  rm -rf -- "$SHARE_DIR"
  mkdir -p -- "$SHARE_DIR"
  safe_untar "$WORK_DIR/$ADDONS_ARCHIVE" "$SHARE_DIR" 1

  rm -f -- "$PREFIX/bin/tlc-rs-plugin.new"
  cp -- "$SHARE_DIR/bin/tlc-rs-plugin" "$PREFIX/bin/tlc-rs-plugin.new"
  chmod 0755 "$PREFIX/bin/tlc-rs-plugin.new"
  mv -f -- "$PREFIX/bin/tlc-rs-plugin.new" "$PREFIX/bin/tlc-rs-plugin"

  TLCRS_ADDONS_SHARE="$SHARE_DIR" TLCRS_BIN="$PREFIX/bin/tlc-rs" \
    python3 "$PREFIX/bin/tlc-rs-plugin" install "$HOSTS"
fi
