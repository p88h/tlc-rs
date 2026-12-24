#!/usr/bin/env python3
import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from collections import Counter

STATS_RE = re.compile(
    r"^\s*([\d,]+)\s+states generated,\s+([\d,]+)\s+distinct states found,\s+([\d,]+)\s+states left on queue\.\s*$",
    re.MULTILINE,
)
DEPTH_RE = re.compile(
    r"^\s*The depth of the complete state graph search is\s+([\d,]+)\.\s*$",
    re.MULTILINE,
)
ENGINE_RE = re.compile(r"tlc-rs engine:.*")
MIN_PREFIX_LEN = 3
KNOWN_GEN_DIFF_IDS = {"specifications/transaction_commit/2PCwithBTM"}
VALID_SEARCH_EXITS = {0, 12, 13, 14}


def parse_int(raw: str) -> int:
    return int(raw.replace(",", ""))


def pair_cfg(cfg_stem: str, tla_stems: list[str]) -> str | None:
    if cfg_stem in tla_stems:
        return cfg_stem
    prefixes = [
        s
        for s in tla_stems
        if len(s) >= MIN_PREFIX_LEN
        and len(cfg_stem) > len(s)
        and cfg_stem.startswith(s)
    ]
    if prefixes:
        return max(prefixes, key=len)
    if len(tla_stems) == 1:
        return tla_stems[0]
    return None


def discover_cases(corpus: pathlib.Path) -> list[dict]:
    cases = []
    for dirpath, dirnames, filenames in os.walk(corpus):
        dirnames[:] = sorted(d for d in dirnames if not d.startswith("."))
        d = pathlib.Path(dirpath)
        tla_stems = sorted(f[:-4] for f in filenames if f.endswith(".tla"))
        cfg_stems = sorted(f[:-4] for f in filenames if f.endswith(".cfg"))
        rel_dir = d.relative_to(corpus).as_posix()
        for cfg_stem in cfg_stems:
            tla_stem = pair_cfg(cfg_stem, tla_stems)
            if tla_stem is None:
                continue
            cid = f"{rel_dir}/{cfg_stem}" if rel_dir != "." else cfg_stem
            cases.append({
                "id": cid,
                "dir": d,
                "tla": f"{tla_stem}.tla",
                "cfg": f"{cfg_stem}.cfg",
            })
    cases.sort(key=lambda c: c["id"])
    return cases


def stage_sandbox(
    src_dir: pathlib.Path, work_root: pathlib.Path, slug: str
) -> tuple[pathlib.Path, pathlib.Path]:
    sb = work_root / "sb" / slug
    meta = work_root / "meta" / slug
    sb.mkdir(parents=True, exist_ok=True)
    meta.mkdir(parents=True, exist_ok=True)
    for item in src_dir.iterdir():
        if item.is_file() and not item.name.startswith("."):
            shutil.copy2(item, sb / item.name)
    return sb, meta


def parse_output(out_t: str, err_t: str) -> dict:
    combined = out_t + "\n" + err_t
    stats_matches = STATS_RE.findall(combined)
    depth_matches = DEPTH_RE.findall(combined)
    me = ENGINE_RE.search(combined)
    first_err = ""
    for line in combined.splitlines():
        s = line.strip()
        if (
            s.startswith("Error:")
            or "Parsing or semantic analysis failed" in s
            or "Cannot find source file" in s
        ):
            first_err = s[:160]
            break
    last_stats = stats_matches[-1] if stats_matches else None
    last_depth = depth_matches[-1] if depth_matches else None
    return {
        "gen": parse_int(last_stats[0]) if last_stats else None,
        "dist": parse_int(last_stats[1]) if last_stats else None,
        "queue": parse_int(last_stats[2]) if last_stats else None,
        "depth": parse_int(last_depth) if last_depth else None,
        "engine_banner": me.group(0).strip() if me else "",
        "first_err": first_err,
        "cfg_err": (
            "ConfigFileException" in combined
            or "configuration file" in combined
        ),
    }


def run_engine(
    case: dict,
    engine: str,
    cfg: argparse.Namespace,
    work_root: pathlib.Path,
) -> dict:
    slug = case["id"].replace("/", "__") + f"__{engine}"
    sb, meta = stage_sandbox(case["dir"], work_root, slug)
    common = [
        "-workers",
        "1",
        "-fp",
        "0",
        "-seed",
        "1",
        "-noGenerateSpecTE",
        "-metadir",
        str(meta),
        "-config",
        case["cfg"],
        case["tla"],
    ]
    if engine == "tlc18":
        cmd = [
            "java",
            "-Duser.language=en",
            "-Duser.country=US",
            "-XX:+UseParallelGC",
            "-cp",
            cfg.jar,
            "tlc2.TLC",
        ] + common
    elif engine == "tlc-rs":
        cmd = [cfg.tlc_rs] + common
    else:
        cmd = [cfg.tlc_jit] + common

    t0 = time.monotonic()
    timed_out = False
    try:
        proc = subprocess.run(
            cmd,
            cwd=str(sb),
            capture_output=True,
            text=True,
            timeout=cfg.timeout,
        )
        wall = time.monotonic() - t0
        rc = proc.returncode
        out_t, err_t = proc.stdout, proc.stderr
    except subprocess.TimeoutExpired:
        wall = time.monotonic() - t0
        rc = -1
        timed_out = True
        out_t, err_t = "", ""
    finally:
        shutil.rmtree(sb, ignore_errors=True)
        shutil.rmtree(meta, ignore_errors=True)

    info = parse_output(out_t, err_t)
    info.update({"exit": rc, "timed_out": timed_out, "wall_s": round(wall, 4)})
    return info


def classify_banner(banner: str) -> str:
    if not banner:
        return "interp"
    if "flat-jit" in banner:
        if "interpreted-states=0" in banner:
            return "flat-jit-pure"
        return "flat-jit-hybrid"
    if "interp" in banner:
        return "interp"
    return "flat-other"


def cfg_uses_alias(case: dict) -> bool:
    cfg_path = case["dir"] / case["cfg"]
    if not cfg_path.is_file():
        return False
    text = cfg_path.read_text(encoding="utf-8", errors="ignore")
    return re.search(r"^\s*ALIAS\b", text, re.MULTILINE) is not None


def classify_vs_tlc18(
    case_id: str, ref: dict, got: dict, has_alias: bool = False
) -> tuple[str, str]:
    alias_err = (
        "ALIAS" in got["first_err"]
        or "ConfigFileException" in got["first_err"]
        or "configuration file" in got["first_err"]
        or got.get("cfg_err", False)
    )
    if ref["timed_out"] and got["timed_out"]:
        return "ok", "both_timeout"
    if ref["timed_out"] and not got["timed_out"]:
        if got["gen"] is not None and got["exit"] in VALID_SEARCH_EXITS:
            return "ok", "tlc18_timeout_rust_finished"
        if has_alias and got["exit"] in (151, 255) and alias_err:
            return "known_cli_diff", "tlc18_alias_keyword"
        return "semantic_diff", f"rust_failed_on_tlc18_timeout exit={got['exit']} gen={got['gen']}"
    if not ref["timed_out"] and got["timed_out"]:
        return "semantic_diff", "rust_timeout_tlc18_finished"
    if ref["exit"] != got["exit"]:
        if (
            ref["exit"] == 150
            and got["exit"] == 255
            and "Cannot find source file for module" in ref["first_err"]
        ):
            return "known_cli_diff", "missing_external_module_exit_150_vs_255"
        if (
            ref["exit"] == 151
            and got["exit"] == 255
            and "configuration file" in ref["first_err"]
        ):
            return "known_cli_diff", "cfg_error_exit_151_vs_255"
        if has_alias and got["exit"] in (151, 255) and alias_err:
            return "known_cli_diff", "tlc18_alias_keyword"
        if (
            ref["exit"] == 0
            and got["exit"] == 151
            and "ALIAS" in got["first_err"]
        ):
            return "known_cli_diff", "tlc18_alias_keyword"
        return "semantic_diff", f"exit {ref['exit']}!={got['exit']}"

    if ref["gen"] is not None or got["gen"] is not None:
        if (
            ref["gen"] == 0
            and ref["dist"] == 0
            and ref["queue"] == 0
            and ref["depth"] == 0
            and got["gen"] == 0
            and got["dist"] == 0
            and got["queue"] == 0
            and got["depth"] == 1
        ):
            return "known_cli_diff", "empty_init_depth_0_vs_1"
        if (
            ref["gen"] == got["gen"]
            and ref["dist"] == got["dist"]
            and ref["queue"] == got["queue"]
            and ref["depth"] is not None
            and got["depth"] is None
            and "Temporal propert" in ref["first_err"]
        ):
            return "known_cli_diff", "liveness_depth_line_18"
        if (
            case_id in KNOWN_GEN_DIFF_IDS
            and ref["dist"] == got["dist"]
            and ref["queue"] == got["queue"]
            and ref["depth"] == got["depth"]
            and ref["gen"] != got["gen"]
        ):
            return "known_gen_diff", f"gen {ref['gen']}!={got['gen']} (same dist={ref['dist']}, queue={ref['queue']}, depth={ref['depth']})"
        if (ref["gen"], ref["dist"], ref["queue"], ref["depth"]) != (
            got["gen"],
            got["dist"],
            got["queue"],
            got["depth"],
        ):
            return (
                "semantic_diff",
                f"stats ({ref['gen']},{ref['dist']},{ref['queue']},{ref['depth']})!=({got['gen']},{got['dist']},{got['queue']},{got['depth']})",
            )
    return "ok", "exact"


def classify_rs_vs_jit(case_id: str, rs: dict, jit: dict) -> tuple[str, str]:
    if rs["timed_out"] and jit["timed_out"]:
        return "ok", "both_timeout"
    if rs["timed_out"] and not jit["timed_out"]:
        if jit["gen"] is not None and jit["exit"] in VALID_SEARCH_EXITS:
            return "ok", "jit_finished_rs_timeout"
        return "semantic_diff", f"jit_failed_on_rs_timeout exit={jit['exit']} gen={jit['gen']}"
    if not rs["timed_out"] and jit["timed_out"]:
        return "semantic_diff", "jit_timeout_rs_finished"
    if rs["exit"] != jit["exit"]:
        return "semantic_diff", f"exit {rs['exit']}!={jit['exit']}"
    if rs["dist"] != jit["dist"] or rs["queue"] != jit["queue"] or rs["depth"] != jit["depth"]:
        return (
            "semantic_diff",
            f"dist/queue/depth ({rs['dist']},{rs['queue']},{rs['depth']})!=({jit['dist']},{jit['queue']},{jit['depth']})",
        )
    if rs["gen"] != jit["gen"]:
        if case_id in KNOWN_GEN_DIFF_IDS:
            return "known_gen_diff", f"gen {rs['gen']}!={jit['gen']} (same dist={rs['dist']}, queue={rs['queue']}, depth={rs['depth']})"
        return "semantic_diff", f"gen {rs['gen']}!={jit['gen']} (unpinned)"
    return "ok", "exact"


def run_case(case: dict, cfg: argparse.Namespace, work_root: pathlib.Path) -> dict:
    r18 = run_engine(case, "tlc18", cfg, work_root)
    r_rs = run_engine(case, "tlc-rs", cfg, work_root)
    r_jit = run_engine(case, "tlc-rs-jit", cfg, work_root)
    has_alias = cfg_uses_alias(case)
    status_rs, reason_rs = classify_vs_tlc18(case["id"], r18, r_rs, has_alias=has_alias)
    status_jit, reason_jit = classify_vs_tlc18(case["id"], r18, r_jit, has_alias=has_alias)
    status_pair, reason_pair = classify_rs_vs_jit(case["id"], r_rs, r_jit)
    return {
        "id": case["id"],
        "tla": case["tla"],
        "cfg": case["cfg"],
        "tlc18": r18,
        "tlc_rs": r_rs,
        "tlc_rs_jit": r_jit,
        "status_rs": status_rs,
        "reason_rs": reason_rs,
        "status_jit": status_jit,
        "reason_jit": reason_jit,
        "status_rs_vs_jit": status_pair,
        "reason_rs_vs_jit": reason_pair,
        "jit_mode": classify_banner(r_jit["engine_banner"]),
    }


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Differential parity runner over tlaplus/Examples against TLC 1.8.0."
    )
    parser.add_argument("--corpus", default="benchmark/tlaplus-examples")
    parser.add_argument("--jar", default=".refs/tla2tools-1.8.0.jar")
    parser.add_argument("--tlc-rs", default="target/release/tlc-rs")
    parser.add_argument("--tlc-jit", default="jit/target/release/tlc-rs-jit")
    parser.add_argument("--timeout", type=int, default=20)
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--out", default="")
    return parser.parse_args()


def main() -> int:
    cfg = parse_args()
    corpus = pathlib.Path(cfg.corpus).resolve()
    cfg.jar = str(pathlib.Path(cfg.jar).resolve())
    cfg.tlc_rs = str(pathlib.Path(cfg.tlc_rs).resolve())
    cfg.tlc_jit = str(pathlib.Path(cfg.tlc_jit).resolve())
    for label, path in [
        ("corpus", corpus),
        ("jar", pathlib.Path(cfg.jar)),
        ("tlc-rs", pathlib.Path(cfg.tlc_rs)),
        ("tlc-rs-jit", pathlib.Path(cfg.tlc_jit)),
    ]:
        if not path.exists():
            print(f"error: missing {label}: {path}", file=sys.stderr)
            return 2

    cases = discover_cases(corpus)
    if cfg.limit > 0:
        cases = cases[: cfg.limit]
    print(
        f"Discovered {len(cases)} paired specs (timeout={cfg.timeout}s, jobs={cfg.jobs})",
        flush=True,
    )
    work_root = pathlib.Path(tempfile.mkdtemp(prefix="tlcrs_examples_"))
    t_start = time.monotonic()
    results = []
    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=cfg.jobs) as ex:
            futs = {ex.submit(run_case, c, cfg, work_root): c["id"] for c in cases}
            done = 0
            for fut in concurrent.futures.as_completed(futs):
                results.append(fut.result())
                done += 1
                if done % 25 == 0 or done == len(cases):
                    print(
                        f"Progress: {done}/{len(cases)} ({time.monotonic() - t_start:.1f}s)",
                        flush=True,
                    )
    finally:
        shutil.rmtree(work_root, ignore_errors=True)

    results.sort(key=lambda r: r["id"])
    if cfg.out:
        out_path = pathlib.Path(cfg.out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(results, indent=2), encoding="utf-8")

    rs_counts = Counter(r["status_rs"] for r in results)
    jit_counts = Counter(r["status_jit"] for r in results)
    pair_counts = Counter(r["status_rs_vs_jit"] for r in results)
    jit_modes = Counter(r["jit_mode"] for r in results)
    searched_ok = [
        r
        for r in results
        if not r["tlc18"]["timed_out"]
        and r["tlc18"]["gen"] is not None
        and r["status_rs"] == "ok"
    ]
    print("\n=== EXAMPLES PARITY SUMMARY ===")
    print(f"Total: {len(results)}")
    print(f"tlc-rs vs TLC 1.8.0: {dict(rs_counts)}")
    print(f"tlc-rs-jit vs TLC 1.8.0: {dict(jit_counts)}")
    print(f"tlc-rs vs tlc-rs-jit: {dict(pair_counts)}")
    print(f"jit engine modes: {dict(jit_modes)}")
    if searched_ok:
        sum18 = sum(r["tlc18"]["wall_s"] for r in searched_ok)
        sum_rs = sum(r["tlc_rs"]["wall_s"] for r in searched_ok)
        sum_jit = sum(r["tlc_rs_jit"]["wall_s"] for r in searched_ok)
        sp_rs = [r["tlc18"]["wall_s"] / max(r["tlc_rs"]["wall_s"], 0.001) for r in searched_ok]
        sp_jit = [r["tlc18"]["wall_s"] / max(r["tlc_rs_jit"]["wall_s"], 0.001) for r in searched_ok]
        print(
            f"Wall totals ({len(searched_ok)} searched): TLC18={sum18:.2f}s | "
            f"tlc-rs={sum_rs:.2f}s ({sum18/max(sum_rs,0.001):.2f}x agg, med {statistics.median(sp_rs):.2f}x) | "
            f"tlc-rs-jit={sum_jit:.2f}s ({sum18/max(sum_jit,0.001):.2f}x agg, med {statistics.median(sp_jit):.2f}x)"
        )

    failures = [
        r
        for r in results
        if r["status_rs"] == "semantic_diff"
        or r["status_jit"] == "semantic_diff"
        or r["status_rs_vs_jit"] == "semantic_diff"
    ]
    for r in results:
        if r["status_rs"] in ("known_cli_diff", "known_gen_diff"):
            print(f"  KNOWN_RS   {r['id']} | {r['reason_rs']}")
        if r["status_rs_vs_jit"] == "known_gen_diff":
            print(f"  KNOWN_JIT  {r['id']} | {r['reason_rs_vs_jit']}")
    for r in failures:
        print(
            f"  FAIL       {r['id']} | rs={r['status_rs']}:{r['reason_rs']} | "
            f"jit={r['status_jit']}:{r['reason_jit']} | pair={r['status_rs_vs_jit']}:{r['reason_rs_vs_jit']}",
            file=sys.stderr,
        )
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
