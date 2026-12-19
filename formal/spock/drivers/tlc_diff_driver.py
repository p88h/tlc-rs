#!/usr/bin/env python3
import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
TLC_RS = str(ROOT / "target" / "debug" / "tlc-rs")
JAR_174 = str(ROOT / ".refs" / "tla2tools-v1.7.4.jar")
JAR_180 = str(ROOT / ".refs" / "tla2tools-master-20261211.jar")
SYM_DIR = ROOT / ".refs" / "tlaplus-v1.7.4" / "tlatools" / "org.lamport.tlatools" / "test-model" / "symmetry"

HEADER = """---- MODULE DiffSpec ----
EXTENDS Integers, Sequences, TLC
VARIABLE f
Init == f = [k \\in 1..3 |-> k]
Next == UNCHANGED f
"""

CASES = {
    0: {
        "name": "neg_div_mod",
        "jar": JAR_174,
        "defs": "Inv == ((-7) \\div 3 = -3) /\\ ((-7) % 3 = 2) /\\ (7 \\div (-3) = -3) /\\ (7 % 3 = 1)\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    1: {
        "name": "dead_branch_div_zero",
        "jar": JAR_174,
        "defs": "Inv == (IF TRUE THEN 1 ELSE 1 \\div 0) = 1\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    2: {
        "name": "short_circuit_ops",
        "jar": JAR_174,
        "defs": "Inv == (~(FALSE /\\ f[99] = 0)) /\\ (TRUE \\/ f[99] = 0) /\\ (FALSE => f[99] = 0)\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    3: {
        "name": "let_rec_except",
        "jar": JAR_174,
        "defs": "Inv == LET r[i \\in 0..5] == IF i = 0 THEN 0 ELSE r[i - 1] + i IN [r EXCEPT ![3] = 100][5] = 15 /\\ [r EXCEPT ![3] = 100][3] = 100\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    4: {
        "name": "choose_filter_map",
        "jar": JAR_174,
        "defs": "Inv == (CHOOSE x \\in 1..5 : x * x > 10) = 4 /\\ {y * 2 : y \\in {z \\in 1..4 : z % 2 = 0}} = {4, 8}\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    5: {
        "name": "symmetry_liveness_fp0_fp80",
        "kind": "symmetry",
    },
    6: {
        "name": "postcondition_stats_180",
        "jar": JAR_180,
        "defs": "Inv == TRUE\nPost == TLCGet(\"stats\").distinct = 1 /\\ TLCGet(\"stats\").generated = 1\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nPOSTCONDITION Post\n",
    },
    7: {
        "name": "strict_unused_ood",
        "jar": JAR_174,
        "defs": "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[99], 0) = 0\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    8: {
        "name": "strict_unused_print",
        "jar": JAR_174,
        "defs": "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[Print(7, 99)], 0) = 0\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    9: {
        "name": "strict_tuple_err_order",
        "jar": JAR_174,
        "defs": "P(x, y, z) == <<z, y, x>> = <<>>\nInv == P(f[99], f[50], f[70])\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
}


def clean_env() -> dict[str, str]:
    return {k: v for k, v in os.environ.items() if not k.startswith("TLCRS_")}


def parse_summary(returncode: int, stdout: str, stderr: str) -> dict:
    ok = returncode == 0 and "No error has been found." in stdout
    prints = [ln.strip() for ln in stdout.splitlines() if ln.strip().startswith("7  99")]
    arg_match = re.search(r"to argument (\d+), which is not in the domain", stdout)
    first_arg = int(arg_match.group(1)) if arg_match else -1
    return {
        "exit": returncode,
        "ok": ok,
        "prints": prints,
        "first_arg": first_arg,
    }


def run_pair(case_id: int) -> tuple[bool, str]:
    spec = CASES[case_id]
    if spec.get("kind") == "symmetry":
        for fp in ("0", "80"):
            rs = subprocess.run(
                [TLC_RS, "-workers", "1", "-fp", fp, "-config", str(SYM_DIR / "MC.cfg"), str(SYM_DIR / "MC.tla")],
                env=clean_env(), capture_output=True, text=True,
            )
            jv = subprocess.run(
                ["java", "-cp", JAR_174, "tlc2.TLC", "-workers", "1", "-fp", fp, "-cleanup",
                 "-config", str(SYM_DIR / "MC.cfg"), str(SYM_DIR / "MC.tla")],
                capture_output=True, text=True,
            )
            if rs.returncode != jv.returncode:
                return False, f"symmetry_fp{fp}_exit_{rs.returncode}_vs_{jv.returncode}"
        return True, ""

    with tempfile.TemporaryDirectory(prefix="spock-tlc-diff-") as d:
        p = pathlib.Path(d)
        (p / "DiffSpec.tla").write_text(HEADER + spec["defs"] + "====\n")
        (p / "DiffSpec.cfg").write_text(spec["cfg"])
        rs = subprocess.run(
            [TLC_RS, "-workers", "1", "-fp", "0", "-seed", "1", "-config", "DiffSpec.cfg", "DiffSpec.tla"],
            cwd=d, env=clean_env(), capture_output=True, text=True,
        )
        jv = subprocess.run(
            ["java", "-cp", spec["jar"], "tlc2.TLC", "-workers", "1", "-fp", "0", "-seed", "1", "-cleanup",
             "-config", "DiffSpec.cfg", "DiffSpec.tla"],
            cwd=d, capture_output=True, text=True,
        )
    s_rs = parse_summary(rs.returncode, rs.stdout, rs.stderr)
    s_jv = parse_summary(jv.returncode, jv.stdout, jv.stderr)
    if s_rs["ok"] != s_jv["ok"]:
        return False, f"verdict_{spec['name']}_rs={s_rs['ok']}_jv={s_jv['ok']}"
    if s_rs["prints"] != s_jv["prints"]:
        return False, f"prints_{spec['name']}"
    if s_rs["first_arg"] != s_jv["first_arg"]:
        return False, f"arg_{spec['name']}_rs={s_rs['first_arg']}_jv={s_jv['first_arg']}"
    return True, ""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--include-strict-probe", action="store_true")
    args = parser.parse_args()
    max_case = 9 if args.include_strict_probe else 6

    state = {"last_case": -1, "checked": 0, "diverged": False, "mismatch_case": -1}
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        msg = json.loads(raw)
        op = msg.get("op")
        if op == "reset":
            state = {"last_case": -1, "checked": 0, "diverged": False, "mismatch_case": -1}
            sys.stdout.write(json.dumps({"state": state}) + "\n")
            sys.stdout.flush()
        elif op == "step":
            action = msg.get("action", "")
            step_args = msg.get("args", [])
            if action.endswith("check_case") and step_args:
                cid = int(step_args[0])
                if cid > max_case:
                    sys.stdout.write(json.dumps({"outcome": "unsupported", "state": state}) + "\n")
                    sys.stdout.flush()
                    continue
                ok, reason = run_pair(cid)
                state["last_case"] = cid
                state["checked"] = state["checked"] + 1
                if not ok:
                    state["diverged"] = True
                    state["mismatch_case"] = cid
                sys.stdout.write(json.dumps({"outcome": "took", "state": state, "saw": []}) + "\n")
                sys.stdout.flush()
            else:
                sys.stdout.write(json.dumps({"outcome": "refused", "state": state}) + "\n")
                sys.stdout.flush()
        elif op == "quit":
            break


if __name__ == "__main__":
    main()
