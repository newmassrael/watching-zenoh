#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The stages of one operation of scripts/pico-compare.sh opprofile, read from the callgrind files its
two counts left: what one operation costs in each stage, on each arm, beside the whole-process line the
opprofile report gives (docs/win-budget/ir-send-query.md section 1, decision D5: the line is the
verdict, a stage is a reading aid).

THE READ. Every instruction callgrind counted is the exclusive cost of one function, so the exclusive
costs of a run add up to its total exactly, and a stage is a set of functions: a rule of op_stages.tsv
names each function's stage, the first rule that matches winning. A shared body (memcpy, malloc, a
lock, a generic helper) is given the stage @caller: its cost goes to its callers in proportion to what
each call of it cost (the call arcs of the same file), and on up while a caller is @caller too. A
stage's figure is that sum in the larger run less the smaller one, over the operations the larger did
past the smaller, as the line itself is; so the stages of an arm add up to its line, and a function no
rule names is counted in the stage "unclassified", named, and not lost.

Why exclusive costs and not callgrind's toggles or inclusive costs of a stage's entry function: the
shipped wz library is built with fat LTO, and callgrind keeps the code of one symbol that came from
several source files as several function nodes of one name, with a call between them; a toggle on that
name turns collection off and on again inside the stage, and the inclusive costs of the nodes overlap
(read on the get of tree b950b95bef: four nodes of issue_get with inclusive costs adding to 6,544
instructions per get under a z_get of 3,860). Exclusive costs are additive whatever the nodes are.

    op_stages.py --selftest
        the reader, the attribution and the rules over synthetic callgrind files, and the committed
        rules table read whole
    op_stages.py read --run DIR --op OP --base N --count N [--arms P,W] [--rules FILE] [--tsv FILE]
                      [--detail N] [--unclassified-at-most SHARE]
        DIR/<OP>-<ARM>-<N>.callgrind and DIR/<OP>-<ARM>-<N>.op (its done= count) of both counts; prints
        the stages of each arm with W over P, each stage's largest functions (--detail, 6), and the
        unclassified functions of each arm; with --tsv, writes the rows stage, arm, instructions per
        operation to FILE.

Exit 0 every arm read, its unclassified share at most --unclassified-at-most of its line (0.02);
1 an arm read with more unclassified than that (the rules miss functions the report names); 2 an input
refused (a file missing or malformed, no rule for OP).
"""

from __future__ import annotations

import argparse
import fnmatch
import pathlib
import re
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
RULES = HERE / "op_stages.tsv"
CALLER = "@caller"
UNCLASSIFIED = "unclassified"
STAGE_WORD = re.compile(r"^(@caller|[a-z][a-z0-9-]*)$")
ARMS = ("P", "W", "*")
# How far a cost is handed up a chain of @caller bodies before it is called unclassified: a chain of
# shared bodies longer than this is a cycle among them.
CALLER_DEPTH = 32


class Refused(Exception):
    """An input this reader does not take; exit 2."""


class Profile:
    """One callgrind file: the exclusive Ir of each function (by name, every node of the name merged),
    the Ir of each call arc (caller name to callee name, inclusive), and the file's total."""

    def __init__(self) -> None:
        self.exclusive: dict[str, int] = {}
        self.arcs: dict[str, dict[str, int]] = {}
        self.total = 0
        self.summary: int | None = None


def parse_callgrind(text: str, where: str) -> Profile:
    """The format of callgrind 3.x (valgrind's docs, "Callgrind Format Specification"): name
    compression "(id) name" then "(id)", functions shared by fn= and cfn=; a cost line after calls= is
    that call's inclusive cost, every other cost line the current function's own."""
    prof = Profile()
    names: dict[str, str] = {}
    positions = 1
    ir_index: int | None = None
    current: str | None = None
    callee: str | None = None
    call_cost_next = False
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        head = line[0]
        if head.isdigit() or head in "+-*":
            if ir_index is None:
                raise Refused(f"{where}:{number}: a cost line before the events: line")
            fields = line.split()
            values = fields[positions:]
            ir = int(values[ir_index]) if ir_index < len(values) else 0
            if call_cost_next:
                if current is None or callee is None:
                    raise Refused(f"{where}:{number}: a call's cost outside a function")
                callees = prof.arcs.setdefault(current, {})
                callees[callee] = callees.get(callee, 0) + ir
                call_cost_next = False
            else:
                if current is None:
                    raise Refused(f"{where}:{number}: a cost line outside a function")
                prof.exclusive[current] = prof.exclusive.get(current, 0) + ir
                prof.total += ir
            continue
        spec = re.match(r"^([A-Za-z_]+)\s*([=:])\s*(.*)$", line)
        if spec is None:
            continue
        key, sep, value = spec.group(1), spec.group(2), spec.group(3).strip()
        if sep == ":":
            if key == "positions":
                positions = len(value.split())
            elif key == "events":
                events = value.split()
                if "Ir" not in events:
                    raise Refused(f"{where}:{number}: the events {value} do not count Ir")
                ir_index = events.index("Ir")
            elif key in ("summary", "totals") and value and ir_index is not None:
                prof.summary = int(value.split()[ir_index])
            continue
        if key in ("fn", "cfn"):
            match = re.match(r"^\((\d+)\)(?:\s+(.*))?$", value)
            if match:
                if match.group(2) is not None:
                    names[match.group(1)] = match.group(2)
                elif match.group(1) not in names:
                    raise Refused(f"{where}:{number}: function ({match.group(1)}) named before it is defined")
                name = names[match.group(1)]
            else:
                name = value
            if key == "fn":
                current = name
            else:
                callee = name
        elif key == "calls":
            call_cost_next = True
    if prof.summary is not None and prof.summary != prof.total:
        raise Refused(f"{where}: its functions' own costs add up to {prof.total}, its summary says {prof.summary}")
    return prof


class Rule:
    def __init__(self, op: str, arm: str, stage: str, pattern: str) -> None:
        self.op, self.arm, self.stage, self.pattern = op, arm, stage, pattern

    def matches(self, op: str, arm: str, name: str) -> bool:
        return (self.op in ("*", op) and self.arm in ("*", arm)
                and fnmatch.fnmatchcase(name, self.pattern))


def parse_rules(text: str, where: str) -> list[Rule]:
    """op, arm, stage, pattern, tab-separated; # starts a comment line. The pattern is a shell pattern
    over callgrind's function name (no file)."""
    rules = []
    for number, raw in enumerate(text.splitlines(), 1):
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        fields = raw.split("\t")
        if len(fields) != 4 or not all(fields):
            raise Refused(f"{where}:{number}: a rule is four tab-separated fields: op, arm, stage, pattern")
        op, arm, stage, pattern = fields
        if arm not in ARMS:
            raise Refused(f"{where}:{number}: arm {arm} is not one of {', '.join(ARMS)}")
        if not STAGE_WORD.match(stage) or stage == UNCLASSIFIED:
            raise Refused(f"{where}:{number}: {stage} is not a stage name (a lower-case word, or {CALLER})")
        rules.append(Rule(op, arm, stage, pattern))
    return rules


def stage_order(rules: list[Rule], op: str) -> list[str]:
    order: list[str] = []
    for rule in rules:
        if rule.op == op and rule.stage != CALLER and rule.stage not in order:
            order.append(rule.stage)
    for rule in rules:
        if rule.op == "*" and rule.stage != CALLER and rule.stage not in order:
            order.append(rule.stage)
    return order + [UNCLASSIFIED]


class Classifier:
    def __init__(self, rules: list[Rule], op: str, arm: str) -> None:
        self.rules, self.op, self.arm = rules, op, arm
        self.memo: dict[str, str | None] = {}

    def stage(self, name: str) -> str | None:
        if name not in self.memo:
            self.memo[name] = next((r.stage for r in self.rules if r.matches(self.op, self.arm, name)), None)
        return self.memo[name]


def attribute(prof: Profile, classify: Classifier) -> dict[str, float]:
    """Each function's own cost, with the @caller bodies' costs handed to their callers, keyed by the
    function that holds it in the end (a function no rule names keeps its own; an @caller body nobody
    called keeps its own too and is reported under its name)."""
    held: dict[str, float] = {}
    callers: dict[str, list[tuple[str, int]]] = {}
    for caller, callees in prof.arcs.items():
        for callee, cost in callees.items():
            if caller != callee and cost > 0:
                callers.setdefault(callee, []).append((caller, cost))
    pending: dict[str, float] = {}
    for name, cost in prof.exclusive.items():
        target = pending if classify.stage(name) == CALLER else held
        target[name] = target.get(name, 0.0) + cost
    for _ in range(CALLER_DEPTH):
        if not pending:
            break
        handed, pending = pending, {}
        for name, cost in handed.items():
            arcs = callers.get(name, [])
            whole = sum(c for _, c in arcs)
            if whole == 0:
                held[name] = held.get(name, 0.0) + cost
                continue
            for caller, part in arcs:
                share = cost * part / whole
                target = pending if classify.stage(caller) == CALLER else held
                target[caller] = target.get(caller, 0.0) + share
    for name, cost in pending.items():
        held[name] = held.get(name, 0.0) + cost
    return held


def stage_of(classify: Classifier, name: str) -> str:
    stage = classify.stage(name)
    return stage if stage not in (None, CALLER) else UNCLASSIFIED


def per_operation(lo: dict[str, float], hi: dict[str, float], ops: int) -> dict[str, float]:
    return {name: (hi.get(name, 0.0) - lo.get(name, 0.0)) / ops for name in set(lo) | set(hi)}


def done_count(path: pathlib.Path) -> int:
    if not path.exists():
        raise Refused(f"{path} is missing")
    found = re.findall(r"\bdone=(\d+)", path.read_text(encoding="utf-8", errors="replace"))
    if not found:
        raise Refused(f"{path} says no done= count")
    return int(found[-1])


def read_arm(run: pathlib.Path, op: str, arm: str, base: int, count: int,
             rules: list[Rule]) -> tuple[dict[str, float], dict[str, float], float, Classifier]:
    """The stages of one arm and the functions behind them, per operation, and the arm's line."""
    files = [run / f"{op}-{arm}-{n}.callgrind" for n in (base, count)]
    for path in files:
        if not path.exists():
            raise Refused(f"{path} is missing")
    ops = done_count(run / f"{op}-{arm}-{count}.op") - done_count(run / f"{op}-{arm}-{base}.op")
    if ops <= 0:
        raise Refused(f"the run of {count} {op} operations on arm {arm} did not do more than the run of {base}")
    classify = Classifier(rules, op, arm)
    lo_prof, hi_prof = (parse_callgrind(p.read_text(encoding="utf-8", errors="replace"), str(p)) for p in files)
    functions = per_operation(attribute(lo_prof, classify), attribute(hi_prof, classify), ops)
    stages: dict[str, float] = {}
    for name, cost in functions.items():
        stage = stage_of(classify, name)
        stages[stage] = stages.get(stage, 0.0) + cost
    line = (hi_prof.total - lo_prof.total) / ops
    return stages, functions, line, classify


def ratio(w: float, p: float) -> str:
    return f"{w / p:.2f}" if p > 0 and w >= 0 else "-"


def cmd_read(args: argparse.Namespace) -> int:
    rules = parse_rules(pathlib.Path(args.rules).read_text(encoding="utf-8"), args.rules)
    if not any(r.op == args.op for r in rules):
        raise Refused(f"{args.rules} has no rule for the operation {args.op}")
    arms = [a for a in args.arms.split(",") if a]
    if not arms or any(a not in ("P", "W") for a in arms):
        raise Refused(f"--arms {args.arms} is not a list of P and W")
    run = pathlib.Path(args.run)
    read = {arm: read_arm(run, args.op, arm, args.base, args.count, rules) for arm in arms}
    order = stage_order(rules, args.op)
    for arm in arms:
        order += [s for s in read[arm][0] if s not in order]
    print(f"  op={args.op} stages, instructions per operation (n={args.count} past n={args.base}; "
          f"rules {pathlib.Path(args.rules).name}):")
    print("    " + f"{'stage':<14}" + "".join(f"{a:>12}" for a in arms) + ("     W/P" if arms == ["P", "W"] else ""))
    for stage in order:
        row = [read[a][0].get(stage, 0.0) for a in arms]
        if all(abs(v) < 0.05 for v in row):
            continue
        tail = f"{ratio(row[1], row[0]):>8}" if arms == ["P", "W"] else ""
        print("    " + f"{stage:<14}" + "".join(f"{v:>12.1f}" for v in row) + tail)
    sums = [sum(read[a][0].values()) for a in arms]
    lines = [read[a][2] for a in arms]
    print("    " + f"{'sum':<14}" + "".join(f"{v:>12.1f}" for v in sums)
          + (f"{ratio(sums[1], sums[0]):>8}" if arms == ["P", "W"] else ""))
    print("    " + f"{'line':<14}" + "".join(f"{v:>12.1f}" for v in lines))
    status = 0
    for arm in arms:
        stages, functions, line, classify = read[arm]
        if args.detail > 0:
            for stage in order:
                top = sorted(((c, n) for n, c in functions.items() if stage_of(classify, n) == stage and c >= 0.5),
                             reverse=True)[:args.detail]
                if top and stage != UNCLASSIFIED:
                    print(f"  op={args.op} arm={arm} stage={stage}: "
                          + "; ".join(f"{n} {c:.1f}" for c, n in top))
        unclassified = stages.get(UNCLASSIFIED, 0.0)
        named = sorted(((c, n) for n, c in functions.items() if stage_of(classify, n) == UNCLASSIFIED and abs(c) >= 0.5),
                       reverse=True)[:12]
        if named:
            print(f"  op={args.op} arm={arm}: unclassified {unclassified:.1f}: "
                  + "; ".join(f"{n} {c:.1f}" for c, n in named))
        if line > 0 and unclassified > args.unclassified_at_most * line:
            print(f"  op={args.op} arm={arm}: NOT-READ, unclassified {unclassified:.1f} is over "
                  f"{args.unclassified_at_most:g} of the line {line:.1f}; a rule of {args.rules} names each function above")
            status = 1
    if args.tsv:
        with open(args.tsv, "w", encoding="utf-8") as out:
            for arm in arms:
                for stage in order:
                    out.write(f"{stage}\t{arm}\t{read[arm][0].get(stage, 0.0):.1f}\n")
    return status


# -- the selftest -----------------------------------------------------------------------------------

SELFTEST_RULES = (
    "# a comment\n"
    "*\t*\t@caller\tmemcpy\n"
    "*\t*\t@caller\tmalloc\n"
    "*\t*\t@caller\t_int_malloc\n"
    "get\t*\tprobe\tmain\n"
    "get\tW\tentry\tz_get\n"
    "get\tP\tentry\tz_get*\n"
    "get\t*\tsend\tsend_*\n"
    "get\t*\tsend\tz_get_send\n"
)


def callgrind_text(main_self: int, get_self: int, send_self: int, memcpy_from_get: int, memcpy_from_send: int,
                   malloc_self: int, int_malloc_self: int, stray: int) -> str:
    """A run: main calls z_get, z_get calls send_request and memcpy, send_request calls memcpy and
    malloc, malloc calls _int_malloc; a function no rule names costs stray."""
    memcpy = memcpy_from_get + memcpy_from_send
    lines = [
        "# callgrind format", "version: 1", "positions: line", "events: Ir",
        f"summary: {main_self + get_self + send_self + memcpy + malloc_self + int_malloc_self + stray}",
        "", "ob=(1) /lib/x.so", "fl=(1) ???",
        "fn=(1) main", f"0 {main_self}",
        "cfn=(2) z_get", "calls=1 0", f"0 {get_self + memcpy_from_get + send_self + memcpy_from_send + malloc_self + int_malloc_self}",
        "fn=(2)", f"+3 {get_self}",
        "cfn=(3) memcpy", "calls=1 0", f"0 {memcpy_from_get}",
        "cfn=(4) send_request", "calls=1 0", f"0 {send_self + memcpy_from_send + malloc_self + int_malloc_self}",
        "fl=(2) /src/other.rs", "fn=(4)", f"* {send_self}",
        "cfn=(3)", "calls=2 0", f"0 {memcpy_from_send}",
        "cfn=(5) malloc", "calls=1 0", f"0 {malloc_self + int_malloc_self}",
        "fn=(3)", f"0 {memcpy}",
        "fn=(5)", f"-1 {malloc_self}",
        "cfn=(6) _int_malloc", "calls=1 0", f"0 {int_malloc_self}",
        "fn=(6)", f"0 {int_malloc_self}",
        "fn=(7) stray_function", f"0 {stray}",
        "fn=(2)", "0 0",
    ]
    return "\n".join(lines) + "\n"


def cmd_selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want or (isinstance(got, float) and isinstance(want, (int, float)) and abs(got - want) < 1e-6):
            ok += 1
        else:
            bad += 1
            print(f"  op-stages selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    def refused(name: str, call) -> None:
        nonlocal ok, bad
        try:
            call()
        except Refused:
            ok += 1
            return
        bad += 1
        print(f"  op-stages selftest FAIL: {name}: not refused", file=sys.stderr)

    rules = parse_rules(SELFTEST_RULES, "selftest")
    expect("the rules: eight rows, the comment left out", len(rules), 8)
    prof = parse_callgrind(callgrind_text(10, 100, 50, 30, 20, 40, 60, 5), "selftest")
    expect("own costs: main", prof.exclusive.get("main"), 10)
    expect("own costs: a function's nodes of two files are one name", prof.exclusive.get("z_get"), 100)
    expect("own costs: memcpy, both callers", prof.exclusive.get("memcpy"), 50)
    expect("own costs add up to the summary", prof.total, 315)
    expect("a call's cost is its arc's, not the caller's own", prof.arcs["z_get"]["send_request"], 170)
    expect("an arc named by its number", prof.arcs["send_request"]["memcpy"], 20)
    refused("a summary its functions do not add up to",
            lambda: parse_callgrind(callgrind_text(10, 100, 50, 30, 20, 40, 60, 5).replace("summary: 315", "summary: 316"), "s"))
    refused("a function named by a number never defined", lambda: parse_callgrind(
        "events: Ir\nfn=(9)\n0 1\n", "s"))
    refused("no Ir among the events", lambda: parse_callgrind("events: Dr\nfn=(1) a\n0 1\n", "s"))
    two = parse_callgrind("positions: instr line\nevents: Dr Ir\nfn=(1) a\n0x10 3 1 7\n+2 4 1 9\n+1 5 3\n", "s")
    expect("two positions, Ir the second event, an event left off a line is 0", two.exclusive.get("a"), 16)

    w = Classifier(rules, "get", "W")
    p = Classifier(rules, "get", "P")
    expect("the first rule that matches wins: P's z_get_send is entry by z_get*, not send", p.stage("z_get_send"), "entry")
    expect("another arm's rule does not apply: W's z_get_send is send", w.stage("z_get_send"), "send")
    expect("no rule names a function", w.stage("stray_function"), None)
    expect("another operation's rule does not apply", Classifier(rules, "put", "W").stage("z_get"), None)

    held = attribute(prof, w)
    expect("memcpy split by its callers' calls: z_get's part", held.get("z_get"), 130)
    expect("malloc and _int_malloc handed up to send_request", held.get("send_request"), 50 + 20 + 40 + 60)
    expect("no @caller body is left holding cost", any(n in held for n in ("memcpy", "malloc", "_int_malloc")), False)
    expect("the attribution keeps the total", sum(held.values()), 315)
    orphan = parse_callgrind("events: Ir\nfn=(1) memcpy\n0 7\n", "s")
    expect("an @caller body no one called keeps its cost", attribute(orphan, w).get("memcpy"), 7)
    expect("and it is unclassified", stage_of(w, "memcpy"), UNCLASSIFIED)

    expect("stage order: the op's stages as the rules first name them, then unclassified",
           stage_order(rules, "get"), ["probe", "entry", "send", UNCLASSIFIED])
    refused("a rule of three fields", lambda: parse_rules("get\tW\tentry\n", "s"))
    refused("an arm that is not P, W or *", lambda: parse_rules("get\tX\tentry\tz_get\n", "s"))
    refused("a stage called unclassified", lambda: parse_rules("get\tW\tunclassified\tz_get\n", "s"))
    refused("a stage that is not a word", lambda: parse_rules("get\tW\tEntry Stage\tz_get\n", "s"))

    with tempfile.TemporaryDirectory(prefix="op-stages-selftest-") as tmp:
        run = pathlib.Path(tmp)
        # 100 operations: n=200 and n=300 runs, the larger one doing each stage's work 100 times more.
        for arm in ("P", "W"):
            (run / f"get-{arm}-200.callgrind").write_text(callgrind_text(10, 100, 50, 30, 20, 40, 60, 5))
            (run / f"get-{arm}-300.callgrind").write_text(callgrind_text(10, 300, 150, 130, 120, 140, 60, 105))
            (run / f"get-{arm}-200.op").write_text("op_probe op=get done=200 failed=0 late=0 replies=200\n")
            (run / f"get-{arm}-300.op").write_text("noise\nop_probe op=get done=300 failed=0 late=0 replies=300\n")
        (run / "rules.tsv").write_text(SELFTEST_RULES)
        stages, functions, line, _ = read_arm(run, "get", "W", 200, 300, rules)
        expect("the line: the larger run past the smaller over the operations", line, (1015 - 315) / 100)
        expect("entry per operation: z_get's own and its memcpy's", stages.get("entry"), (200 + 100) / 100)
        expect("send per operation: send_request's own, its memcpy, malloc and _int_malloc",
               stages.get("send"), (100 + 100 + 100 + 0) / 100)
        expect("unclassified per operation: the stray function", stages.get(UNCLASSIFIED), 1.0)
        expect("the stages add up to the line", sum(stages.values()), line)
        expect("a function's figure per operation", functions.get("stray_function"), 1.0)
        tsv = run / "stages.tsv"
        args = argparse.Namespace(run=str(run), op="get", base=200, count=300, arms="P,W",
                                  rules=str(run / "rules.tsv"), tsv=str(tsv), detail=2, unclassified_at_most=0.02)
        expect("an unclassified share over the limit exits 1", cmd_read(args), 1)
        rows = tsv.read_text().splitlines()
        expect("the tsv: every stage of both arms", len(rows), 8)
        expect("the tsv's row of W's entry", "entry\tW\t3.0" in rows, True)
        args.unclassified_at_most = 0.5
        expect("under the limit exits 0", cmd_read(args), 0)
        args.op = "put"
        refused("an operation the rules do not name", lambda: cmd_read(args))
        args.op = "get"
        (run / "get-W-300.op").write_text("op_probe op=get done=150\n")
        refused("a larger run that did fewer operations", lambda: cmd_read(args))
        (run / "get-W-300.op").unlink()
        refused("a missing .op file", lambda: cmd_read(args))

    committed = parse_rules(RULES.read_text(encoding="utf-8"), str(RULES))
    expect("the committed rules read whole and name the get's stages",
           "unclassified" in stage_order(committed, "get") and len(stage_order(committed, "get")) > 2, True)
    on_wz = Classifier(committed, "get", "W")
    expect("the committed rules: a face's turn on the read is the get's executor stage",
           on_wz.stage("<wz_capi_coop::engine::CoopEngine<L, C>>::face_turn"), "executor")
    expect("the committed rules: the Request handed to its link is request, ahead of the reply's rows",
           on_wz.stage("<wz_session_core::session_actions::SessionLinkActions<R, T>>"
                       "::dispatch_network_message_in::<false>"), "request")
    print(f"  op-stages selftest: {ok}/{ok + bad} pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if len(argv) < 2 or argv[1] != "read":
        print(__doc__, file=sys.stderr)
        return 2
    parser = argparse.ArgumentParser(prog="op_stages.py read")
    parser.add_argument("--run", required=True)
    parser.add_argument("--op", required=True)
    parser.add_argument("--base", type=int, required=True)
    parser.add_argument("--count", type=int, required=True)
    parser.add_argument("--arms", default="P,W")
    parser.add_argument("--rules", default=str(RULES))
    parser.add_argument("--tsv", default="")
    parser.add_argument("--detail", type=int, default=6)
    parser.add_argument("--unclassified-at-most", type=float, default=0.02)
    args = parser.parse_args(argv[2:])
    try:
        return cmd_read(args)
    except (Refused, OSError, ValueError, IndexError) as err:
        print(f"op_stages: REFUSED, {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
