#!/usr/bin/env python3
import argparse
import json
import os
import pathlib
import random
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
TLC_RS_RELEASE = ROOT / "target" / "release" / "tlc-rs"
TLC_RS_DEBUG = ROOT / "target" / "debug" / "tlc-rs"


def select_tlc_rs() -> str:
    env_bin = os.environ.get("TLCRS_BIN")
    if env_bin:
        return env_bin
    candidates = [p for p in (TLC_RS_RELEASE, TLC_RS_DEBUG) if p.exists()]
    if not candidates:
        return str(TLC_RS_RELEASE)
    return str(max(candidates, key=lambda p: p.stat().st_mtime))


TLC_RS = select_tlc_rs()
JAR_180 = str(ROOT / ".refs" / "tla2tools-1.8.0.jar")
SYM_DIR = ROOT / ".refs" / "tlaplus-v1.8.0" / "tlatools" / "org.lamport.tlatools" / "test-model" / "symmetry"

HEADER = """---- MODULE DiffSpec ----
EXTENDS Integers, Sequences, TLC
VARIABLE f
Init == f = [k \\in 1..3 |-> k]
Next == UNCHANGED f
"""

CASES = {
    0: {
        "name": "neg_div_mod",
        "jar": JAR_180,
        "defs": "Inv == ((-7) \\div 3 = -3) /\\ ((-7) % 3 = 2) /\\ (7 \\div (-3) = -3) /\\ (7 % 3 = 1)\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    1: {
        "name": "dead_branch_div_zero",
        "jar": JAR_180,
        "defs": "Inv == (IF TRUE THEN 1 ELSE 1 \\div 0) = 1\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    2: {
        "name": "short_circuit_ops",
        "jar": JAR_180,
        "defs": "Inv == (~(FALSE /\\ f[99] = 0)) /\\ (TRUE \\/ f[99] = 0) /\\ (FALSE => f[99] = 0)\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    3: {
        "name": "let_rec_except",
        "jar": JAR_180,
        "defs": "Inv == LET r[i \\in 0..5] == IF i = 0 THEN 0 ELSE r[i - 1] + i IN [r EXCEPT ![3] = 100][5] = 15 /\\ [r EXCEPT ![3] = 100][3] = 100\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    4: {
        "name": "choose_filter_map",
        "jar": JAR_180,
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
        "jar": JAR_180,
        "defs": "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[99], 0) = 0\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    8: {
        "name": "strict_unused_print",
        "jar": JAR_180,
        "defs": "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[Print(7, 99)], 0) = 0\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
    9: {
        "name": "strict_tuple_err_order",
        "jar": JAR_180,
        "defs": "P(x, y, z) == <<z, y, x>> = <<>>\nInv == P(f[99], f[50], f[70])\n",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\n",
    },
}

FLAT_CASES = {
    0: {
        "name": "flat_choose_noval",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals
VARIABLE x
NoVal == CHOOSE v : v \\notin {1, 2}
Init == x = 0
Next == x < 2 /\\ x' = x + 1
Inv == x \\in {0, 1, 2} /\\ x # NoVal
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    1: {
        "name": "flat_recursive_and_map",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals, TLC
VARIABLE x
RECURSIVE SumTo(_)
SumTo(n) == IF n = 0 THEN 0 ELSE n + SumTo(n - 1)
PureMap == (1 :> 2) @@ (3 :> 4)
Init == x = 0
Next == x < 3 /\\ x' = x + 1
Inv == SumTo(3) = 6 /\\ PureMap[3] = 4 /\\ x <= 3
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    2: {
        "name": "flat_soundness_bug1",
        "engine": "auto",
        "expect_flat_refusal": "takes operator arguments",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals
VARIABLES x, y
RECURSIVE Zero(_)
Zero(n) == IF n = 0 THEN 0 ELSE Zero(n - 1)
PrimeArg(z) == z'
HO(F(_)) == LET Inner(v) == F(v) + Zero(1) IN Inner(x)
Init == x = 0 /\\ y = 0
Next == x = 0 /\\ x' = 1 /\\ y' = HO(PrimeArg)
Inv == y = 0
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    3: {
        "name": "flat_selectseq_impure_op_arg",
        "engine": "auto",
        "expect_flat_refusal": "Sequences!SelectSeq",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals, Sequences, TLC
VARIABLE x
Init == x = 0
Next == x < 1 /\\ x' = x + 1
Inv == (x = 0) \\/ (SelectSeq(<<1, 2>>, PrintT) = <<1, 2>>)
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    4: {
        "name": "flat_action_except_div_mod",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Integers
VARIABLE f
Init == f = [k \\in 1..3 |-> k]
Next == \\E i \\in 1..3 : f[i] < 4 /\\ f' = [f EXCEPT ![i] = @ + 1]
Inv == (\\A k \\in 1..3 : f[k] \\in 1..4) /\\ (((-7) \\div 3) = -3) /\\ (((-7) % 3) = 2)
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    5: {
        "name": "flat_r2_01_op_arg_stale_binding",
        "engine": "auto",
        "expect_flat_refusal": "Sequences!SelectSeq",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals, Sequences
VARIABLE x
RECURSIVE Act(_, _)
Act(p, step) ==
    (\\E z \\in 1..(1 - step) : Act(x + 1, 1))
    \\/ (step = 1 /\\ x' = Head(SelectSeq(<<1, 2>>, LAMBDA v : v = p)))
Init == x = 1
Next == (FALSE /\\ x' = 2) \\/ Act(1, 0)
Inv == x = 1
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    6: {
        "name": "flat_r2_02_cfg_override_state_fcn",
        "engine": "auto",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals
VARIABLE x
PureConstOp == [y \\in {1} |-> 0]
ReadXFcn == [y \\in {1} |-> x]
Wrap == <<PureConstOp>>
Init == x = 0
Next == x' = 1 - x
Inv == Wrap[1][1] = 0
====
""",
        "cfg": "CONSTANT PureConstOp <- ReadXFcn\nINIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    7: {
        "name": "flat_r3_01_con_ext_impure_closure",
        "engine": "auto",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals, TLC
VARIABLE x
Act(f) == x' \\in {0, 1, 2} /\\ (IF x = 0 THEN x' = 1 ELSE x' = f[1])
Init == x = 0
Next == Act([y \\in {1} |-> TLCGet("distinct")])
Inv == x # 2
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    8: {
        "name": "flat_r3_02_pure_const_except_at",
        "engine": "flat",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals
VARIABLE x
Base == [a |-> 1]
Tweaked == [Base EXCEPT !.a = @ + 1]
Init == x = 0
Next == x < 2 /\\ x' = Tweaked.a
Inv == x \\in {0, 2}
====
""",
        "cfg": "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    },
    9: {
        "name": "flat_symmetry_3cycle_kvs",
        "engine": "flat",
        "spec": """---- MODULE FlatSpec ----
EXTENDS TLC
CONSTANTS Key, Val, TxId, NoVal
VARIABLES store, tx, snapshotStore, written, missed
Sym == Permutations(TxId)
Store == [Key -> Val \\cup {NoVal}]
Init ==
    /\\ store = [k \\in Key |-> NoVal]
    /\\ tx = {}
    /\\ snapshotStore = [t \\in TxId |-> [k \\in Key |-> NoVal]]
    /\\ written = [t \\in TxId |-> {}]
    /\\ missed = [t \\in TxId |-> {}]
TypeOK ==
    /\\ store \\in Store
    /\\ tx \\subseteq TxId
    /\\ snapshotStore \\in [TxId -> Store]
    /\\ written \\in [TxId -> SUBSET Key]
    /\\ missed \\in [TxId -> SUBSET Key]
OpenTx(t) ==
    /\\ t \\notin tx
    /\\ tx' = tx \\cup {t}
    /\\ snapshotStore' = [snapshotStore EXCEPT ![t] = store]
    /\\ UNCHANGED <<written, missed, store>>
Add(t, k, v) ==
    /\\ t \\in tx
    /\\ snapshotStore[t][k] = NoVal
    /\\ snapshotStore' = [snapshotStore EXCEPT ![t][k] = v]
    /\\ written' = [written EXCEPT ![t] = @ \\cup {k}]
    /\\ UNCHANGED <<tx, missed, store>>
CloseTx(t) ==
    /\\ t \\in tx
    /\\ missed[t] \\cap written[t] = {}
    /\\ store' = [k \\in Key |-> IF k \\in written[t] THEN snapshotStore[t][k] ELSE store[k]]
    /\\ tx' = tx \\ {t}
    /\\ missed' = [o \\in TxId |-> IF o \\in tx' THEN missed[o] \\cup written[t] ELSE {}]
    /\\ snapshotStore' = [snapshotStore EXCEPT ![t] = [k \\in Key |-> NoVal]]
    /\\ written' = [written EXCEPT ![t] = {}]
Next == \\E t \\in TxId : OpenTx(t) \\/ CloseTx(t) \\/ (\\E k \\in Key, v \\in Val : Add(t, k, v))
====
""",
        "cfg": """CONSTANTS
    Key = {k1}
    Val = {v1}
    TxId = {t1, t2, t3}
    NoVal = NoVal
SYMMETRY Sym
INIT Init
NEXT Next
INVARIANT TypeOK
CHECK_DEADLOCK FALSE
""",
    },
    10: {
        "name": "flat_symmetry_interval_violation",
        "engine": "flat",
        "spec": """---- MODULE FlatSpec ----
EXTENDS Naturals, TLC
CONSTANT Nodes
VARIABLE f
Sym == Permutations(Nodes)
TypeOK == f \\in [1..2 -> Nodes]
Init == f = [i \\in 1..2 |-> CHOOSE n \\in Nodes : TRUE]
Next == \\E i \\in 1..2, n \\in Nodes : f' = [f EXCEPT ![i] = n]
Inv == f[1] = f[2]
====
""",
        "cfg": """CONSTANT Nodes = {n1, n2}
SYMMETRY Sym
INIT Init
NEXT Next
INVARIANT TypeOK
INVARIANT Inv
CHECK_DEADLOCK FALSE
""",
    },
}


def clean_env() -> dict[str, str]:
    return {k: v for k, v in os.environ.items() if not k.startswith("TLCRS_")}


def parse_summary(returncode: int, stdout: str, stderr: str) -> dict:
    if returncode == 0 and "No error has been found." in stdout:
        verdict = "ok"
    elif returncode == 12 or re.search(r"Invariant .+ is violated", stdout):
        verdict = "invariant"
    else:
        verdict = "error"
    distinct_match = re.search(r"(\d+) distinct states found", stdout)
    distinct = int(distinct_match.group(1)) if distinct_match else -1
    prints = [ln.strip() for ln in stdout.splitlines() if ln.strip().startswith("7  99")]
    arg_match = re.search(r"to argument (\d+), which is not in the domain", stdout)
    first_arg = int(arg_match.group(1)) if arg_match else -1
    return {
        "exit": returncode,
        "ok": verdict == "ok",
        "verdict": verdict,
        "distinct": distinct,
        "prints": prints,
        "first_arg": first_arg,
    }


def gen_int_expr(rng: random.Random, depth: int = 0) -> str:
    if depth >= 2:
        return rng.choice(["(-7)", "(-5)", "(-1)", "0", "1", "2", "3", "4", "7", "f[1]", "f[2]", "f[3]"])
    kind = rng.choice(["lit", "div_mod", "ite", "let_rec", "choose", "add_sub"])
    if kind == "lit":
        return rng.choice(["(-9)", "(-7)", "(-3)", "0", "1", "2", "5", "f[1]", "f[2]"])
    if kind == "div_mod":
        a = rng.choice(["(-9)", "(-7)", "(-4)", "(-1)", "0", "5", "7", "9"])
        b = rng.choice(["1", "2", "3"])
        op = rng.choice(["\\div", "%"])
        return f"(({a}) {op} {b})"
    if kind == "add_sub":
        op = rng.choice(["+", "-", "*"])
        return f"({gen_int_expr(rng, depth + 1)} {op} {gen_int_expr(rng, depth + 1)})"
    if kind == "ite":
        cond = gen_bool_expr(rng, depth + 1)
        safe = gen_int_expr(rng, depth + 1)
        if rng.random() < 0.5:
            bad = rng.choice(["(1 \\div 0)", "f[99]"])
            return f"(IF {cond} THEN {safe} ELSE {bad})"
        return f"(IF {cond} THEN {safe} ELSE {gen_int_expr(rng, depth + 1)})"
    if kind == "let_rec":
        n = rng.choice([2, 3, 4])
        idx = rng.choice([1, 2, n])
        val = rng.choice([10, 20, 50])
        base = rng.choice(["0", "1"])
        return (
            f"(LET rf[i \\in 0..{n}] == IF i = 0 THEN {base} ELSE rf[i - 1] + i "
            f"IN [rf EXCEPT ![{idx}] = {val}][{rng.choice([0, idx, n])}])"
        )
    bound = rng.choice(["1..3", "1..4", "(-2)..2"])
    thresh = rng.choice(["0", "1", "2"])
    return f"(CHOOSE x \\in {bound} : x >= {thresh})"


def gen_bool_expr(rng: random.Random, depth: int = 0) -> str:
    if depth >= 2:
        lhs = gen_int_expr(rng, 2)
        rhs = gen_int_expr(rng, 2)
        op = rng.choice(["=", "#", "<", "<=", ">", ">="])
        return f"({lhs} {op} {rhs})"
    kind = rng.choice(["cmp", "sc_and", "sc_or", "sc_imp", "quant", "set_pred"])
    if kind == "cmp":
        return f"({gen_int_expr(rng, depth + 1)} {rng.choice(['=', '#', '<', '<='])} {gen_int_expr(rng, depth + 1)})"
    if kind == "sc_and":
        tail = rng.choice(["f[99] = 0", "(1 \\div 0) = 0", gen_bool_expr(rng, depth + 1)])
        return f"(~(FALSE /\\ ({tail})))"
    if kind == "sc_or":
        tail = rng.choice(["f[99] = 0", "(1 \\div 0) = 0", gen_bool_expr(rng, depth + 1)])
        return f"(TRUE \\/ ({tail}))"
    if kind == "sc_imp":
        tail = rng.choice(["f[99] = 0", "(1 \\div 0) = 0", gen_bool_expr(rng, depth + 1)])
        return f"(FALSE => ({tail}))"
    if kind == "quant":
        q = rng.choice(["\\E", "\\A"])
        d = rng.choice(["1..3", "(-2)..2", "{1, 2, 3}"])
        op = rng.choice(["=", ">", "<=", "% 2 ="])
        rhs = rng.choice(["0", "1", "2"])
        if op == "% 2 =":
            return f"({q} z \\in {d} : z % 2 = {rng.choice(['0', '1'])})"
        return f"({q} z \\in {d} : z {op} {rhs})"
    k = rng.choice([1, 2])
    m = rng.choice([2, 3])
    return f"({{y * {m} : y \\in {{z \\in 1..4 : z % 2 = {k % 2}}}}} # {{}})"


def build_random_spec(seed: int, case_id: int) -> tuple[str, str]:
    rng = random.Random(seed)
    template = case_id % 6
    defs = []
    if template == 0:
        a = rng.choice(["(-9)", "(-7)", "(-5)", "(-3)", "(-1)", "3", "7"])
        b = rng.choice(["1", "2", "3"])
        c = rng.choice(["(-8)", "(-4)", "(-2)", "2", "5"])
        d = rng.choice(["1", "2", "3"])
        defs.append(
            f"Inv == (({a}) \\div {b} = (({a}) - (({a}) % {b})) \\div {b}) "
            f"/\\ (({c}) % {d} \\in 0..({d} - 1))"
        )
    elif template == 1:
        branch = rng.choice(["TRUE", "FALSE"])
        bad = rng.choice(["(1 \\div 0)", "f[99]", "f[0]"])
        safe = gen_int_expr(rng, 1)
        if branch == "TRUE":
            expr = f"IF TRUE THEN ({safe}) ELSE {bad}"
        else:
            expr = f"IF FALSE THEN {bad} ELSE ({safe})"
        defs.append(f"Inv == ({expr}) = ({expr})")
    elif template == 2:
        fail_a = rng.choice(["f[99]", "f[0]", "(1 \\div 0)"])
        fail_b = rng.choice(["f[50]", "f[88]", "(2 \\div 0)"])
        order = rng.sample(["x", "y", "z"], k=3)
        use_all = rng.random() < 0.4
        if use_all:
            body = f"<<{order[0]}, {order[1]}, {order[2]}>> = <<>>"
            defs.append(f"P(x, y, z) == {body}")
            defs.append(f"Inv == P({fail_a}, {fail_b}, f[70])")
        else:
            keep = rng.choice(["x", "y", "z"])
            args = [fail_a, fail_b, "f[1]"]
            rng.shuffle(args)
            if keep == "x":
                args[0] = "f[1]"
            elif keep == "y":
                args[1] = "f[2]"
            else:
                args[2] = "f[3]"
            defs.append(f"P(x, y, z) == IF {keep} > 0 THEN {keep} ELSE 0")
            defs.append(f"Inv == P({args[0]}, {args[1]}, {args[2]}) >= 0")
    elif template == 3:
        n = rng.choice([2, 3, 4, 5])
        idx = rng.randint(0, n)
        probe = rng.randint(0, n)
        new_val = rng.choice([10, 42, 99])
        op = rng.choice(["+", "*"])
        base = "0" if op == "+" else "1"
        defs.append(
            f"Inv == LET r[i \\in 0..{n}] == IF i = 0 THEN {base} ELSE r[i - 1] {op} i "
            f"IN LET r2 == [r EXCEPT ![{idx}] = {new_val}] "
            f"IN r2[{probe}] = (IF {probe} = {idx} THEN {new_val} ELSE r[{probe}])"
        )
    elif template == 4:
        b1 = gen_bool_expr(rng, 0)
        b2 = gen_bool_expr(rng, 1)
        defs.append(f"Inv == (({b1}) /\\ ({b2})) \\/ (~({b1})) \\/ ({b2})")
    else:
        lo = rng.choice(["-3", "-1", "0", "1"])
        hi = rng.choice(["2", "3", "4"])
        div = rng.choice(["2", "3"])
        rem = rng.randint(0, int(div) - 1)
        defs.append(
            f"S == {{x \\in ({lo})..({hi}) : x % {div} = {rem}}}\n"
            f"Inv == (S = {{}} \\/ (CHOOSE y \\in S : TRUE) \\in S) "
            f"/\\ (\\A z \\in {{w * 2 : w \\in S}} : z % 2 = 0) "
            f"/\\ (\\E q \\in ({lo})..({hi}) : q >= 0)"
        )
    cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\n"
    return HEADER + "\n".join(defs) + "\n====\n", cfg


def run_random_pair(seed: int, case_id: int) -> tuple[bool, str, str]:
    tla_src, cfg_src = build_random_spec(seed, case_id)
    with tempfile.TemporaryDirectory(prefix="spock-tlc-fuzz-") as d:
        p = pathlib.Path(d)
        (p / "DiffSpec.tla").write_text(tla_src)
        (p / "DiffSpec.cfg").write_text(cfg_src)
        rs = subprocess.run(
            [TLC_RS, "-workers", "1", "-fp", "0", "-seed", "1", "-config", "DiffSpec.cfg", "DiffSpec.tla"],
            cwd=d, env=clean_env(), capture_output=True, text=True,
        )
        jv = subprocess.run(
            ["java", "-cp", JAR_180, "tlc2.TLC", "-noTE", "-workers", "1", "-fp", "0", "-seed", "1", "-cleanup",
             "-config", "DiffSpec.cfg", "DiffSpec.tla"],
            cwd=d, capture_output=True, text=True,
        )
    s_rs = parse_summary(rs.returncode, rs.stdout, rs.stderr)
    s_jv = parse_summary(jv.returncode, jv.stdout, jv.stderr)
    if s_rs["verdict"] != s_jv["verdict"]:
        return False, f"verdict_seed={seed}_cid={case_id}_rs={s_rs['verdict']}_jv={s_jv['verdict']}", tla_src
    if s_rs["distinct"] != s_jv["distinct"] and s_rs["verdict"] != "error":
        return False, f"distinct_seed={seed}_cid={case_id}_rs={s_rs['distinct']}_jv={s_jv['distinct']}", tla_src
    if s_rs["first_arg"] != s_jv["first_arg"]:
        return False, f"arg_seed={seed}_cid={case_id}_rs={s_rs['first_arg']}_jv={s_jv['first_arg']}", tla_src
    return True, "", tla_src


def run_pair(case_id: int) -> tuple[bool, str]:
    spec = CASES[case_id]
    if spec.get("kind") == "symmetry":
        for fp in ("0", "80"):
            rs = subprocess.run(
                [TLC_RS, "-workers", "1", "-fp", fp, "-config", str(SYM_DIR / "MC.cfg"), str(SYM_DIR / "MC.tla")],
                env=clean_env(), capture_output=True, text=True,
            )
            jv = subprocess.run(
                ["java", "-cp", JAR_180, "tlc2.TLC", "-noTE", "-workers", "1", "-fp", fp, "-cleanup",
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
            ["java", "-cp", spec["jar"], "tlc2.TLC", "-noTE", "-workers", "1", "-fp", "0", "-seed", "1", "-cleanup",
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


def extract_user_prints(stdout: str) -> list[str]:
    prints: list[str] = []
    started = False
    for raw in stdout.splitlines():
        line = raw.strip()
        if line.startswith("Starting..."):
            started = True
            continue
        if not started:
            continue
        if line.startswith((
            "Model checking completed.",
            "Error:",
            "Finished in",
            "Computing initial states",
            "Finished computing initial states",
            "Implied-temporal",
            "Checking temporal",
            "Progress(",
            "tlc-rs engine:",
        )):
            if line.startswith(("Model checking completed.", "Error:", "Finished in")):
                break
            continue
        if line:
            prints.append(line)
    return prints


def run_flat_pair(case_id: int) -> tuple[bool, str]:
    spec = FLAT_CASES[case_id % len(FLAT_CASES)]
    env = clean_env()
    engine = spec.get("engine", "flat")
    with tempfile.TemporaryDirectory(prefix="spock-tlc-flat-") as d:
        p = pathlib.Path(d)
        (p / "FlatSpec.tla").write_text(spec["spec"])
        (p / "FlatSpec.cfg").write_text(spec["cfg"])
        if "expect_flat_refusal" in spec:
            flat_env = dict(env, TLCRS_ENGINE="flat")
            ref = subprocess.run(
                [TLC_RS, "-workers", "1", "-fp", "0", "-seed", "1", "-config", "FlatSpec.cfg", "FlatSpec.tla"],
                cwd=d, env=flat_env, capture_output=True, text=True,
            )
            if ref.returncode != 2 or spec["expect_flat_refusal"] not in (ref.stdout + ref.stderr):
                return False, f"flat_expected_refusal_{spec['name']}_rc={ref.returncode}"
        run_env = dict(env, TLCRS_ENGINE=engine)
        rs = subprocess.run(
            [TLC_RS, "-workers", "1", "-fp", "0", "-seed", "1", "-config", "FlatSpec.cfg", "FlatSpec.tla"],
            cwd=d, env=run_env, capture_output=True, text=True,
        )
        jv = subprocess.run(
            ["java", "-cp", JAR_180, "tlc2.TLC", "-noTE", "-workers", "1", "-fp", "0", "-seed", "1", "-cleanup",
             "-config", "FlatSpec.cfg", "FlatSpec.tla"],
            cwd=d, capture_output=True, text=True,
        )
    s_rs = parse_summary(rs.returncode, rs.stdout, rs.stderr)
    s_jv = parse_summary(jv.returncode, jv.stdout, jv.stderr)
    if s_rs["verdict"] != s_jv["verdict"]:
        return False, f"flat_verdict_{spec['name']}_rs={s_rs['verdict']}_jv={s_jv['verdict']}"
    if s_rs["distinct"] != s_jv["distinct"] and s_rs["verdict"] != "error":
        return False, f"flat_distinct_{spec['name']}_rs={s_rs['distinct']}_jv={s_jv['distinct']}"
    p_rs = extract_user_prints(rs.stdout)
    p_jv = extract_user_prints(jv.stdout)
    if p_rs != p_jv:
        return False, f"flat_prints_{spec['name']}_rs={p_rs}_jv={p_jv}"
    return True, ""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--include-strict-probe", action="store_true")
    parser.add_argument("--random-ast", action="store_true")
    parser.add_argument("--compiled-flat", action="store_true")
    args = parser.parse_args()
    max_case = len(FLAT_CASES) - 1 if args.compiled_flat else (9 if (args.include_strict_probe or args.random_ast) else 6)

    state = {"last_case": -1, "checked": 0, "diverged": False, "mismatch_case": -1}
    reset_count = 0
    current_seed = 0
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        msg = json.loads(raw)
        op = msg.get("op")
        if op == "reset":
            reset_count += 1
            raw_seed = msg.get("seed")
            current_seed = int(raw_seed) if raw_seed is not None else reset_count * 1009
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
                if args.compiled_flat:
                    ok, reason = run_flat_pair(cid)
                    if not ok:
                        sys.stderr.write(f"[flat-mismatch] {reason}\n")
                        sys.stderr.flush()
                elif args.random_ast:
                    step_seed = current_seed * 10007 + state["checked"] * 97 + cid
                    ok, reason, tla_src = run_random_pair(step_seed, cid)
                    if not ok:
                        sys.stderr.write(f"[fuzz-mismatch] {reason}\n{tla_src}\n")
                        sys.stderr.flush()
                else:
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
