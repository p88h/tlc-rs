#!/usr/bin/env python3
import collections
import re
import sys

IDLE = ("semaphore_timedwait", "__ulock_wait", "psynch_cvwait", "_pthread_cond", "mach_msg", "swtch_pri", "usleep", "nanosleep", "__semwait")
CATEGORIES = (
    ("succ_gen", r"tla_eval4tool(4next|9next_appl|9next_arms)|get_next_states"),
    ("fingerprint", r"11fingerprint|state_fp|symmetry_fp|fp64"),
    ("store", r"tla_check5store"),
)
LINE = re.compile(r"^([ +!:|]*?)(\d+) (.*)$")


def parse(path):
    nodes, stack, in_graph = [], [], False
    for line in open(path, errors="replace"):
        if line.startswith("Call graph:"):
            in_graph = True
            continue
        if line.startswith("Total number in stack"):
            break
        match = LINE.match(line.rstrip("\n")) if in_graph else None
        if not match:
            continue
        depth, count, name = len(match.group(1)), int(match.group(2)), match.group(3)
        while stack and stack[-1][0] >= depth:
            stack.pop()
        stack.append((depth, name))
        nodes.append((depth, count, [n for _, n in stack]))
    return nodes


def exclusive(nodes):
    result = []
    for i, (depth, count, _) in enumerate(nodes):
        child_depth, child_sum, k = None, 0, i + 1
        while k < len(nodes) and nodes[k][0] > depth:
            if child_depth is None:
                child_depth = nodes[k][0]
            if nodes[k][0] == child_depth:
                child_sum += nodes[k][1]
            k += 1
        result.append(max(count - child_sum, 0))
    return result


def split(path):
    nodes = parse(path)
    totals = collections.Counter()
    for (_, _, stack), own in zip(nodes, exclusive(nodes)):
        if own == 0 or "tla-worker" not in stack[0]:
            continue
        if any(word in stack[-1] for word in IDLE):
            totals["idle"] += own
            continue
        label = "other"
        for frame in reversed(stack):
            hit = next((name for name, rx in CATEGORIES if re.search(rx, frame)), None)
            if hit:
                label = hit
                break
        totals[label] += own
    return totals


def main(paths):
    for path in paths:
        totals = split(path)
        busy = sum(v for k, v in totals.items() if k != "idle")
        print(f"{path} busy={busy} idle={totals.get('idle', 0)}")
        for name, value in totals.most_common():
            if name != "idle":
                print(f"  {name:<12} {value:>7} {100.0 * value / busy:5.1f}%")


if __name__ == "__main__":
    main(sys.argv[1:])
