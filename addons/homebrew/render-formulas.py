#!/usr/bin/env python3
import argparse
import pathlib
import re
import sys

TAG_RE = re.compile(r"^v([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.]+)?)$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
SHA_RE = re.compile(r"^[0-9a-f]{64}$")


def parse_sums(sums_path: pathlib.Path) -> dict[str, str]:
    mapping: dict[str, str] = {}
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        parts = line.strip().split()
        if len(parts) >= 2:
            digest = parts[0].lower()
            name = parts[1].lstrip("*")
            if not SHA_RE.match(digest):
                raise ValueError(f"Invalid SHA-256 digest for {name}: {digest}")
            mapping[name] = digest
    return mapping


def req_sha(sums: dict[str, str], asset: str) -> str:
    if asset not in sums:
        raise ValueError(f"Missing required release asset in SHA256SUMS.txt: {asset}")
    return sums[asset]


def render_tlc_rs_rb(repo: str, tag: str, version: str, sums: dict[str, str]) -> str:
    base = f"https://github.com/{repo}/releases/download/{tag}"
    mac_arm = f"tlc-rs-{tag}-aarch64-apple-darwin.tar.gz"
    mac_x64 = f"tlc-rs-{tag}-x86_64-apple-darwin.tar.gz"
    lin_arm = f"tlc-rs-{tag}-aarch64-unknown-linux-gnu.tar.gz"
    lin_x64 = f"tlc-rs-{tag}-x86_64-unknown-linux-gnu.tar.gz"

    s_mac_arm = req_sha(sums, mac_arm)
    s_mac_x64 = req_sha(sums, mac_x64)
    s_lin_arm = req_sha(sums, lin_arm)
    s_lin_x64 = req_sha(sums, lin_x64)

    return f'''class TlcRs < Formula
  desc "Native Rust port of the TLA+ TLC model checker and PlusCal translator (zero JVM)"
  homepage "https://github.com/{repo}"
  version "{version}"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "{base}/{mac_arm}"
      sha256 "{s_mac_arm}"
    else
      url "{base}/{mac_x64}"
      sha256 "{s_mac_x64}"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "{base}/{lin_arm}"
      sha256 "{s_lin_arm}"
    else
      url "{base}/{lin_x64}"
      sha256 "{s_lin_x64}"
    end
  end

  def install
    bin.install "tlc-rs"
    prefix.install "LICENSE", "NOTICE" if File.exist?("LICENSE")
  end

  test do
    output = shell_output("#{{bin}}/tlc-rs --help-llm general")
    assert_match "tlc-rs", output
  end
end
'''


def render_tlc_rs_jit_rb(repo: str, tag: str, version: str, sums: dict[str, str]) -> str:
    base = f"https://github.com/{repo}/releases/download/{tag}"
    mac_arm = f"tlc-rs-jit-{tag}-aarch64-apple-darwin.tar.gz"
    mac_x64 = f"tlc-rs-jit-{tag}-x86_64-apple-darwin.tar.gz"
    lin_arm = f"tlc-rs-jit-{tag}-aarch64-unknown-linux-gnu.tar.gz"
    lin_x64 = f"tlc-rs-jit-{tag}-x86_64-unknown-linux-gnu.tar.gz"

    s_mac_arm = req_sha(sums, mac_arm)
    s_mac_x64 = req_sha(sums, mac_x64)
    s_lin_arm = req_sha(sums, lin_arm)
    s_lin_x64 = req_sha(sums, lin_x64)

    return f'''class TlcRsJit < Formula
  desc "Optional tlc-rs binary with Cranelift CPU JIT and opt-in Apple Silicon Metal"
  homepage "https://github.com/{repo}"
  version "{version}"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "{base}/{mac_arm}"
      sha256 "{s_mac_arm}"
    else
      url "{base}/{mac_x64}"
      sha256 "{s_mac_x64}"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "{base}/{lin_arm}"
      sha256 "{s_lin_arm}"
    else
      url "{base}/{lin_x64}"
      sha256 "{s_lin_x64}"
    end
  end

  def install
    bin.install "tlc-rs-jit"
    prefix.install "LICENSE", "NOTICE" if File.exist?("LICENSE")
  end

  test do
    output = shell_output("#{{bin}}/tlc-rs-jit --help-llm general")
    assert_match "tlc-rs", output
  end
end
'''


def render_addons_rb(repo: str, tag: str, version: str, sums: dict[str, str]) -> str:
    tap_owner = repo.split("/")[0]
    base = f"https://github.com/{repo}/releases/download/{tag}"
    addons_tar = f"tlc-rs-addons-{tag}.tar.gz"
    s_addons = req_sha(sums, addons_tar)

    return f'''class TlcRsAddons < Formula
  desc "Optional multi-host AI agent plugins and Mermaid statechart tools for tlc-rs"
  homepage "https://github.com/{repo}"
  url "{base}/{addons_tar}"
  version "{version}"
  sha256 "{s_addons}"
  license "MIT"

  depends_on "{tap_owner}/tap/tlc-rs"

  def install
    pkgshare.install "plugins", "skill", "mcp-proxy"
    bin.install "bin/tlc-rs-plugin"
    bin.install "bin/tlc-rs-mermaid"
  end

  def caveats
    <<~EOS
      Install or remove host plugins for your chosen AI harnesses:
        tlc-rs-plugin install antigravity
        tlc-rs-plugin install claude opencode codex grok hermes cursor
        tlc-rs-plugin install all
        tlc-rs-plugin status
    EOS
  end

  test do
    output = shell_output("#{{bin}}/tlc-rs-plugin list")
    assert_match "antigravity", output
    assert_match "grok", output
  end
end
'''


def main() -> int:
    parser = argparse.ArgumentParser(description="Render Homebrew Tap formulas from SHA256SUMS.txt.")
    parser.add_argument("--repo", default="samuraisatoshi/tlc-rs")
    parser.add_argument("--tag", required=True)
    parser.add_argument("--sums", required=True)
    parser.add_argument("--out-dir", required=True)
    parser.add_argument("--require-jit", action="store_true")
    args = parser.parse_args()

    m_tag = TAG_RE.match(args.tag.strip())
    if not m_tag:
        sys.stderr.write(f"Error: invalid release tag '{args.tag}'\n")
        return 1
    if not REPO_RE.match(args.repo.strip()):
        sys.stderr.write(f"Error: invalid GitHub repository '{args.repo}'\n")
        return 1

    version = m_tag.group(1)
    sums_path = pathlib.Path(args.sums)
    out_dir = pathlib.Path(args.out_dir)
    if out_dir.is_symlink():
        sys.stderr.write(f"Error: output directory must not be a symlink: {out_dir}\n")
        return 1

    tag = args.tag.strip()
    repo = args.repo.strip()
    jit_rb = None
    try:
        sums = parse_sums(sums_path)
        core_rb = render_tlc_rs_rb(repo, tag, version, sums)
        addons_rb = render_addons_rb(repo, tag, version, sums)
        has_jit = args.require_jit or any(
            name.startswith(f"tlc-rs-jit-{tag}-") for name in sums
        )
        if has_jit:
            jit_rb = render_tlc_rs_jit_rb(repo, tag, version, sums)
    except ValueError as exc:
        sys.stderr.write(f"Error: {exc}\n")
        return 1

    out_dir.mkdir(parents=True, exist_ok=True)
    targets = [
        (out_dir / "tlc-rs.rb", core_rb),
        (out_dir / "tlc-rs-addons.rb", addons_rb),
    ]
    if jit_rb is not None:
        targets.append((out_dir / "tlc-rs-jit.rb", jit_rb))
    for path, _ in targets:
        if path.is_symlink():
            sys.stderr.write(f"Error: output file must not be a symlink: {path}\n")
            return 1
    for path, content in targets:
        path.write_text(content, encoding="utf-8")
    written = [str(path) for path, _ in targets]
    print(f"[render-formulas] wrote {', '.join(written)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
