#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/release-macos-local.sh <tag> [options]

Build, smoke-check, and package macOS release archives locally.

Options:
  --out-dir <dir>           Write outputs under <dir> (default: $TMPDIR/tlc-rs-macos-dist-<tag>).
  --toolchain <version>     Use Rust toolchain <version> (default: 1.97.1).
  --publish-run-id <id>     Merge Linux and Windows artifacts from CI run <id>.
  --repo <owner/repo>       Target GitHub repository (default: samuraisatoshi/tlc-rs).
  --upload                  Upload verified assets to the GitHub Release (requires --publish-run-id).
  --help                    Show this help message.
EOF
}

if [ $# -eq 0 ]; then
  usage >&2
  exit 1
fi

TAG=""
OUT_DIR=""
TOOLCHAIN="1.97.1"
PUBLISH_RUN_ID=""
REPO="samuraisatoshi/tlc-rs"
UPLOAD="0"

while [ $# -gt 0 ]; do
  case "$1" in
    --help|-h)
      usage
      exit 0
      ;;
    --out-dir)
      [ $# -ge 2 ] || { echo "Error: --out-dir requires a value." >&2; exit 1; }
      OUT_DIR="$2"
      shift 2
      ;;
    --toolchain)
      [ $# -ge 2 ] || { echo "Error: --toolchain requires a value." >&2; exit 1; }
      TOOLCHAIN="$2"
      shift 2
      ;;
    --publish-run-id)
      [ $# -ge 2 ] || { echo "Error: --publish-run-id requires a value." >&2; exit 1; }
      PUBLISH_RUN_ID="$2"
      shift 2
      ;;
    --repo)
      [ $# -ge 2 ] || { echo "Error: --repo requires a value." >&2; exit 1; }
      REPO="$2"
      shift 2
      ;;
    --upload)
      UPLOAD="1"
      shift
      ;;
    --*)
      echo "Error: unknown option '$1'." >&2
      usage >&2
      exit 1
      ;;
    *)
      if [ -n "${TAG}" ]; then
        echo "Error: specify only one release tag." >&2
        exit 1
      fi
      TAG="$1"
      shift
      ;;
  esac
done

if [ -z "${TAG}" ]; then
  echo "Error: release tag is required." >&2
  usage >&2
  exit 1
fi

if [[ ! "${TAG}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.]+)?$ ]]; then
  echo "Error: tag '${TAG}' must match vX.Y.Z or vX.Y.Z-rcN." >&2
  exit 1
fi

if [ "${UPLOAD}" = "1" ] && [ -z "${PUBLISH_RUN_ID}" ]; then
  echo "Error: --upload requires --publish-run-id." >&2
  exit 1
fi

if [ -n "${PUBLISH_RUN_ID}" ] && [[ ! "${PUBLISH_RUN_ID}" =~ ^[0-9]+$ ]]; then
  echo "Error: --publish-run-id must be numeric." >&2
  exit 1
fi

if [ -z "${OUT_DIR}" ]; then
  OUT_DIR="${TMPDIR:-/tmp}/tlc-rs-macos-dist-${TAG}"
fi

DIST_DIR="${OUT_DIR}/dist"
STAGE_DIR="${OUT_DIR}/stage"
mkdir -p "${DIST_DIR}" "${STAGE_DIR}"
trap 'rm -rf -- "${STAGE_DIR}"' EXIT

if [ "$(uname -s)" != "Darwin" ]; then
  echo "Error: run this script on macOS." >&2
  exit 1
fi

HOST_ARCH="$(uname -m)"
case "${HOST_ARCH}" in
  arm64) NATIVE_TARGET="aarch64-apple-darwin" ;;
  x86_64) NATIVE_TARGET="x86_64-apple-darwin" ;;
  *)
    echo "Error: unsupported macOS host architecture '${HOST_ARCH}'." >&2
    exit 1
    ;;
esac

TARGETS=("aarch64-apple-darwin" "x86_64-apple-darwin")
rustup target add --toolchain "${TOOLCHAIN}" "${TARGETS[@]}"

for TARGET in "${TARGETS[@]}"; do
  echo "[macos-local] Building ${TARGET} with Rust ${TOOLCHAIN}..."
  cargo "+${TOOLCHAIN}" build --release --locked -p tla-cli --target "${TARGET}"
  cargo "+${TOOLCHAIN}" build --manifest-path jit/Cargo.toml --release --locked -p tlc-rs-jit --target "${TARGET}"
done

echo "[macos-local] Running native smoke check on ${NATIVE_TARGET}..."
"target/${NATIVE_TARGET}/release/tlc-rs" --help-llm general >/dev/null
JIT_BIN="jit/target/${NATIVE_TARGET}/release/tlc-rs-jit"
"${JIT_BIN}" --help-llm general >/dev/null

SMOKE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tlcrs-jit-smoke.XXXXXX")"
cat > "${SMOKE_DIR}/Smoke.tla" <<'EOF'
---- MODULE Smoke ----
EXTENDS Integers
VARIABLE x
Init == x = 0
Next == x' = 1 - x
Inv == x \in {0, 1}
====
EOF
printf 'INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n' > "${SMOKE_DIR}/Smoke.cfg"
TLCRS_ENGINE=flat "${JIT_BIN}" -config "${SMOKE_DIR}/Smoke.cfg" "${SMOKE_DIR}/Smoke.tla" \
  > "${SMOKE_DIR}/out.txt" 2> "${SMOKE_DIR}/err.txt"
grep -F "Model checking completed. No error has been found." "${SMOKE_DIR}/out.txt"
grep -F "tlc-rs engine: flat-jit" "${SMOKE_DIR}/err.txt"
rm -rf -- "${SMOKE_DIR}"

for TARGET in "${TARGETS[@]}"; do
  for PKG_NAME in tlc-rs tlc-rs-jit; do
    PKG="${PKG_NAME}-${TAG}-${TARGET}"
    if [ "${PKG_NAME}" = "tlc-rs" ]; then
      SRC="target/${TARGET}/release/tlc-rs"
    else
      SRC="jit/target/${TARGET}/release/tlc-rs-jit"
    fi
    rm -rf -- "${STAGE_DIR}/${PKG}"
    mkdir -p "${STAGE_DIR}/${PKG}"
    cp "${SRC}" "${STAGE_DIR}/${PKG}/"
    cp LICENSE NOTICE README.md "${STAGE_DIR}/${PKG}/"
    tar -C "${STAGE_DIR}" -czf "${DIST_DIR}/${PKG}.tar.gz" "${PKG}"
  done
done

echo "[macos-local] Packaged macOS archives:"
shasum -a 256 "${DIST_DIR}"/tlc-rs-*-apple-darwin.tar.gz

if [ -n "${PUBLISH_RUN_ID}" ]; then
  DL_DIR="${OUT_DIR}/dl"
  FORMULA_DIR="${OUT_DIR}/homebrew-Formula"
  rm -rf -- "${DL_DIR}" "${FORMULA_DIR}"
  mkdir -p "${DL_DIR}" "${FORMULA_DIR}"

  echo "[macos-local] Downloading Linux and Windows artifacts from run ${PUBLISH_RUN_ID}..."
  gh run download "${PUBLISH_RUN_ID}" \
    -R "${REPO}" \
    -n release-x86_64-unknown-linux-gnu \
    -n release-aarch64-unknown-linux-gnu \
    -n release-x86_64-pc-windows-msvc \
    -D "${DL_DIR}"

  find "${DL_DIR}" -type f \( -name '*.tar.gz' -o -name '*.zip' \) -exec cp {} "${DIST_DIR}/" \;

  echo "[macos-local] Building add-ons archive and SHA256SUMS.txt..."
  bash addons/build-release-addons.sh "${TAG}" "${DIST_DIR}"
  (
    cd "${DIST_DIR}"
    shasum -a 256 tlc-rs-* install.sh > SHA256SUMS.txt
    shasum -a 256 -c SHA256SUMS.txt
  )

  echo "[macos-local] Rendering and checking Homebrew formulas..."
  python3 addons/homebrew/render-formulas.py \
    --repo "${REPO}" \
    --tag "${TAG}" \
    --sums "${DIST_DIR}/SHA256SUMS.txt" \
    --out-dir "${FORMULA_DIR}" \
    --require-jit
  ruby -c "${FORMULA_DIR}/tlc-rs.rb"
  ruby -c "${FORMULA_DIR}/tlc-rs-jit.rb"
  ruby -c "${FORMULA_DIR}/tlc-rs-addons.rb"

  if [ "${UPLOAD}" = "1" ]; then
    echo "[macos-local] Uploading verified assets to ${REPO}@${TAG}..."
    gh release upload "${TAG}" \
      "${DIST_DIR}"/tlc-rs-* \
      "${DIST_DIR}/install.sh" \
      "${DIST_DIR}/SHA256SUMS.txt" \
      --clobber -R "${REPO}"
    echo "[macos-local] Upload complete. Update ${REPO%/*}/homebrew-tap using ${FORMULA_DIR}."
  else
    echo "[macos-local] Dry run complete. Pass --upload to publish assets from ${DIST_DIR}."
  fi
fi
