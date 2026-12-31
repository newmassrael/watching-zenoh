#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The stages of one operation of scripts/pico-compare.sh opprofile, read from the callgrind files its
two counts left: what one operation costs in each stage, on each arm, beside the whole-process line the
opprofile report gives (docs/size/win-budget/ir-send-query.md section 1, decision D5: the line is the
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
packaged wz library is built with fat LTO, and callgrind keeps the code of one symbol that came from
several source files as several function nodes of one name, with a call between them; a toggle on that
name turns collection off and on again inside the stage, and the inclusive costs of the nodes overlap
(read on the get of tree b950b95bef: four nodes of issue_get with inclusive costs adding to 6,544
instructions per get under a z_get of 3,860). Exclusive costs are additive whatever the nodes are.

    op_stages.py --selftest
        the reader, the attribution and the rules over synthetic callgrind files, and the committed
        rules table read whole
    op_stages.py read --run DIR --op OP --base N --count N [--arms P,W] [--rules FILE] [--tsv FILE]
                      [--detail N] [--unclassified-at-most SHARE] [--thread T|all] [--role op|peer]
        DIR/<OP>-<ARM>-<N>.callgrind and DIR/<OP>-<ARM>-<N>.op (its done= count) of both counts; prints
        the stages of each arm with the second over the first, each stage's largest functions (--detail, 6), and the
        unclassified functions of each arm; with --tsv, writes the rows stage, arm, instructions per
        operation to FILE. With --thread, the files a run under callgrind's --separate-threads=yes
        left, DIR/<OP>-<ARM>-<N>.callgrind-<T>: thread T's alone, or every thread's as one (all). With
        --role peer, the other end of the operation, the queryable a get asks: the window its run left,
        DIR/<OP>-<ARM>-<N>.peer.callgrind.<part> (one part), over the queries it answered inside the
        window, in_window= of DIR/<OP>-<ARM>-<N>.peer, by the rules of the operation <OP>-peer.
    op_stages.py received --lo STEM --hi STEM --messages N --callback PATTERN --arm P|W [--top N] [--tsv FILE]
        the window of one arm of pico-compare.sh subprofile by thread, from the window dump each of its
        two runs left under --separate-threads=yes, STEM.callgrind.<part>-<T> (one part a run): the
        receiving threads of each run, those that called the subscriber's callback (PATTERN) in the
        window, and their instructions per received message, the larger run past the smaller over N
        messages; every thread's total beside them, and the receiving threads' largest functions
        (--top, 25) by exclusive Ir per message. With --tsv, appends the row arm, receiving Ir per
        message, every thread's Ir per message to FILE.
    op_stages.py declares --run DIR --op OP --arm P|W --base N --count N --per-op K [--fixed F]
                          --add PATTERN [--add PATTERN ...] [--less PATTERN ...] [--thread all] [--tsv FILE]
        the declarations each of the two runs of one arm received: the calls of the functions the --add
        patterns match less those of the functions the --less patterns match (shell patterns over
        callgrind's names), judged against the ones the cell made: K for each operation the larger run did
        past the smaller and, with --fixed, K for each operation of a run plus F in each run. Exit 0 when
        they are the cell's, 1 when they are not (the run read what the cell did not make, or missed what
        it made, and its line is not the cell's); with --tsv, appends the row operation, arm, the two
        counts, per operation, valid or invalid to FILE.
    op_stages.py threads --run DIR --op OP --arm P|W --base N --count N --turn PATTERN [--tsv FILE]
        the line of one arm by thread, from the files of its two runs under --separate-threads=yes:
        each thread's instructions per operation, the calls of the functions PATTERN matches (a shell
        pattern over callgrind's names: a turn of the arm's read task) per operation, and what the
        thread started in; with --tsv, writes the rows thread, arm, instructions and turns per
        operation to FILE.

THE THREADS. callgrind numbers a thread by valgrind's slot for it, which a thread started after
another ended may take again, and keeps one count a slot: a file of a slot holds every thread that had
it (the read task of each open of a run, one after another). A thread's file names what it started in
by the functions glibc's start_thread called in it; the program's own thread runs main.

Exit 0 every arm read, its unclassified share at most --unclassified-at-most of its line (0.02);
1 an arm read with more unclassified than that (the rules miss functions the report names); 2 an input
refused (a file missing or malformed, no rule for OP, no file of a thread). declares exits 1 for a cell
whose runs did not receive the declarations it made.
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
#: What the selftest reads the counter of the declarations from, and the sources of the functions it names.
PICO_COMPARE = HERE.parent / "pico-compare.sh"
REMOTE_ROWS = HERE.parents[1] / "crates/wz-session-core/src/declare/remote.rs"
CALLER = "@caller"
UNCLASSIFIED = "unclassified"
STAGE_WORD = re.compile(r"^(@caller|[a-z][a-z0-9-]*)$")
ARMS = ("P", "W", "*")
# The arms a run has: zenoh-pico, wz, and B, the wz library of an earlier commit in a pair of counts
# (pico-compare.sh opcount-pair), which arm W's rules read.
RUN_ARMS = ("P", "W", "B")
# The ends of an operation a run counts: the process that does it, and its peer, the queryable a get asks,
# whose rules are the operation's under <OP>-peer so that the two ends name their stages apart.
ROLES = ("op", "peer")
# How far a cost is handed up a chain of @caller bodies before it is called unclassified: a chain of
# shared bodies longer than this is a cycle among them.
CALLER_DEPTH = 32


class Refused(Exception):
    """An input this reader does not take; exit 2."""


class Profile:
    """One callgrind file: the exclusive Ir of each function (by name, every node of the name merged),
    the Ir of each call arc (caller name to callee name, inclusive) and its calls, how many times each
    function was called (every caller's calls= summed), and the file's total. `lines` is the exclusive Ir
    again by function, source file and line, a line of an inlined body under the file it was written in."""

    def __init__(self) -> None:
        self.exclusive: dict[str, int] = {}
        self.lines: dict[tuple[str, str, int], int] = {}
        self.arcs: dict[str, dict[str, int]] = {}
        self.arc_calls: dict[str, dict[str, int]] = {}
        self.calls: dict[str, int] = {}
        self.total = 0
        self.summary: int | None = None


def parse_callgrind(text: str, where: str) -> Profile:
    """The format of callgrind 3.x (valgrind's docs, "Callgrind Format Specification"): name
    compression "(id) name" then "(id)", functions shared by fn= and cfn=, files by fl=, fi=, fe= and
    cfi= (or cfl=); a cost line after calls= is that call's inclusive cost, every other cost line the current
    function's own, at a line written whole or by its distance from the last cost line's."""
    prof = Profile()
    names: dict[str, str] = {}
    files: dict[str, str] = {}
    file = "???"
    at_line = 0
    line_index: int | None = 0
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
            said = "*" if line_index is None else fields[line_index]
            if said != "*":
                at_line = at_line + int(said) if said[0] in "+-" else int(said)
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
                place = (current, file, at_line)
                prof.lines[place] = prof.lines.get(place, 0) + ir
                prof.total += ir
            continue
        spec = re.match(r"^([A-Za-z_]+)\s*([=:])\s*(.*)$", line)
        if spec is None:
            continue
        key, sep, value = spec.group(1), spec.group(2), spec.group(3).strip()
        if sep == ":":
            if key == "positions":
                kinds = value.split()
                positions = len(kinds)
                line_index = kinds.index("line") if "line" in kinds else None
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
        elif key in ("fl", "fi", "fe", "cfi", "cfl"):
            match = re.match(r"^\((\d+)\)(?:\s+(.*))?$", value)
            if match and match.group(2) is not None:
                files[match.group(1)] = match.group(2)
            if key in ("fl", "fi", "fe"):
                file = files.get(match.group(1), "???") if match else value
        elif key == "calls":
            if callee is not None:
                times = int(value.split()[0])
                prof.calls[callee] = prof.calls.get(callee, 0) + times
                if current is not None:
                    of_caller = prof.arc_calls.setdefault(current, {})
                    of_caller[callee] = of_caller.get(callee, 0) + times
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


def merged(profiles: list[Profile]) -> Profile:
    """The files of one run's threads as one file: a cost is apart by thread only, so each adds."""
    whole = Profile()
    for prof in profiles:
        for name, cost in prof.exclusive.items():
            whole.exclusive[name] = whole.exclusive.get(name, 0) + cost
        for place, cost in prof.lines.items():
            whole.lines[place] = whole.lines.get(place, 0) + cost
        for caller, callees in prof.arcs.items():
            into = whole.arcs.setdefault(caller, {})
            for callee, cost in callees.items():
                into[callee] = into.get(callee, 0) + cost
        for caller, called in prof.arc_calls.items():
            times = whole.arc_calls.setdefault(caller, {})
            for callee, count in called.items():
                times[callee] = times.get(callee, 0) + count
        for callee, count in prof.calls.items():
            whole.calls[callee] = whole.calls.get(callee, 0) + count
        whole.total += prof.total
    return whole


def profile_of(path: pathlib.Path) -> Profile:
    return parse_callgrind(path.read_text(encoding="utf-8", errors="replace"), str(path))


def thread_files(run: pathlib.Path, op: str, arm: str, n: int) -> dict[str, pathlib.Path]:
    """The files a run under --separate-threads=yes left, by thread: <OP>-<ARM>-<N>.callgrind-<T>,
    each keyed by its thread's number written in two digits at least, as callgrind writes it."""
    prefix = f"{op}-{arm}-{n}.callgrind-"
    found: dict[str, pathlib.Path] = {}
    if run.is_dir():
        for path in run.iterdir():
            tail = path.name[len(prefix):]
            if path.name.startswith(prefix) and tail.isdigit():
                found[f"{int(tail):02d}"] = path
    return found


def run_profile(run: pathlib.Path, op: str, arm: str, n: int, thread: str) -> Profile:
    """One run of an arm: its one file, or, with thread, the file of that thread or (all) of every
    thread as one."""
    if not thread:
        path = run / f"{op}-{arm}-{n}.callgrind"
        if not path.exists():
            raise Refused(f"{path} is missing")
        return profile_of(path)
    files = thread_files(run, op, arm, n)
    if thread == "all":
        if not files:
            raise Refused(f"no {op}-{arm}-{n}.callgrind-<thread> under {run}: a run without --separate-threads=yes")
        return merged([profile_of(files[t]) for t in sorted(files)])
    if not thread.isdigit():
        raise Refused(f"--thread {thread} is not a thread's number or all")
    key = f"{int(thread):02d}"
    if key not in files:
        raise Refused(f"{run / (op + '-' + arm + '-' + str(n) + '.callgrind-' + key)} is missing")
    return profile_of(files[key])


def calls_of(prof: Profile, pattern: str) -> int:
    """The calls of every function whose name the shell pattern matches."""
    return sum(count for name, count in prof.calls.items() if fnmatch.fnmatchcase(name, pattern))


def started_in(prof: Profile) -> str:
    """What a thread's file says its threads started in: the functions glibc's start_thread called,
    the costliest first; main for the program's own thread; - where neither is in the file."""
    called = prof.arcs.get("start_thread", {})
    if called:
        return ", ".join(name for name, _ in sorted(called.items(), key=lambda kv: (-kv[1], kv[0]))[:3])
    if "main" in prof.exclusive:
        return "main"
    return "-"


def done_count(path: pathlib.Path) -> int:
    if not path.exists():
        raise Refused(f"{path} is missing")
    found = re.findall(r"\bdone=(\d+)", path.read_text(encoding="utf-8", errors="replace"))
    if not found:
        raise Refused(f"{path} says no done= count")
    return int(found[-1])


def operations(run: pathlib.Path, op: str, arm: str, base: int, count: int) -> int:
    """The operations the larger run of an arm did past the smaller one."""
    ops = done_count(run / f"{op}-{arm}-{count}.op") - done_count(run / f"{op}-{arm}-{base}.op")
    if ops <= 0:
        raise Refused(f"the run of {count} {op} operations on arm {arm} did not do more than the run of {base}")
    return ops


def rules_op(op: str, role: str) -> str:
    """The operation the rules of one end of op are written under."""
    if role not in ROLES:
        raise Refused(f"--role {role} is not one of {', '.join(ROLES)}")
    return op if role == "op" else f"{op}-{role}"


def window_file(stem: pathlib.Path) -> pathlib.Path:
    """The one window dump a run whose threads were not kept apart left, STEM.callgrind.<part>."""
    prefix = stem.name + ".callgrind."
    found = []
    if stem.parent.is_dir():
        found = [path for path in stem.parent.iterdir()
                 if path.name.startswith(prefix) and path.name[len(prefix):].isdigit()]
    if len(found) != 1:
        raise Refused(f"{stem}.callgrind.<part>: {len(found)} window dumps, not one")
    return found[0]


def in_window_count(path: pathlib.Path) -> int:
    if not path.exists():
        raise Refused(f"{path} is missing")
    found = re.findall(r"\bin_window=(\d+)", path.read_text(encoding="utf-8", errors="replace"))
    if not found:
        raise Refused(f"{path} says no in_window= count")
    return int(found[-1])


def answered(run: pathlib.Path, op: str, arm: str, base: int, count: int) -> int:
    """The queries the peer of the larger run of an arm answered in its window past the smaller one's."""
    ops = (in_window_count(run / f"{op}-{arm}-{count}.peer")
           - in_window_count(run / f"{op}-{arm}-{base}.peer"))
    if ops <= 0:
        raise Refused(f"the peer of the run of {count} {op} operations on arm {arm} did not answer more "
                      f"in its window than that of the run of {base}")
    return ops


def read_arm(run: pathlib.Path, op: str, arm: str, base: int, count: int, rules: list[Rule], thread: str = "",
             role: str = "op") -> tuple[dict[str, float], dict[str, float], float, Classifier]:
    """The stages of one arm and the functions behind them, per operation, and the arm's line; of one
    thread's files, or of every thread's as one, where thread names it (run_profile); of the peer's
    window over the queries it answered there, where role is peer."""
    if role == "peer":
        if thread:
            raise Refused("--thread reads the files of the op role; the peer's window is one file")
        lo_prof, hi_prof = (profile_of(window_file(run / f"{op}-{arm}-{n}.peer")) for n in (base, count))
        ops = answered(run, op, arm, base, count)
    else:
        lo_prof, hi_prof = (run_profile(run, op, arm, n, thread) for n in (base, count))
        ops = operations(run, op, arm, base, count)
    classify = Classifier(rules, rules_op(op, role), "W" if arm == "B" else arm)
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
    key = rules_op(args.op, args.role)
    if not any(r.op == key for r in rules):
        raise Refused(f"{args.rules} has no rule for the operation {key}")
    arms = [a for a in args.arms.split(",") if a]
    if not arms or any(a not in RUN_ARMS for a in arms):
        raise Refused(f"--arms {args.arms} is not a list of {', '.join(RUN_ARMS)}")
    run = pathlib.Path(args.run)
    read = {arm: read_arm(run, args.op, arm, args.base, args.count, rules, args.thread, args.role) for arm in arms}
    order = stage_order(rules, key)
    for arm in arms:
        order += [s for s in read[arm][0] if s not in order]
    of_thread = {"": "", "all": "; every thread"}.get(args.thread, f"; thread {args.thread}")
    print(f"  op={key} stages, instructions per operation (n={args.count} past n={args.base}; "
          f"rules {pathlib.Path(args.rules).name}{of_thread}):")
    print("    " + f"{'stage':<14}" + "".join(f"{a:>12}" for a in arms) + (f"{arms[1] + '/' + arms[0]:>8}" if len(arms) == 2 else ""))
    for stage in order:
        row = [read[a][0].get(stage, 0.0) for a in arms]
        if all(abs(v) < 0.05 for v in row):
            continue
        tail = f"{ratio(row[1], row[0]):>8}" if len(arms) == 2 else ""
        print("    " + f"{stage:<14}" + "".join(f"{v:>12.1f}" for v in row) + tail)
    sums = [sum(read[a][0].values()) for a in arms]
    lines = [read[a][2] for a in arms]
    print("    " + f"{'sum':<14}" + "".join(f"{v:>12.1f}" for v in sums)
          + (f"{ratio(sums[1], sums[0]):>8}" if len(arms) == 2 else ""))
    print("    " + f"{'line':<14}" + "".join(f"{v:>12.1f}" for v in lines))
    status = 0
    for arm in arms:
        stages, functions, line, classify = read[arm]
        if args.detail > 0:
            for stage in order:
                top = sorted(((c, n) for n, c in functions.items() if stage_of(classify, n) == stage and c >= 0.5),
                             reverse=True)[:args.detail]
                if top and stage != UNCLASSIFIED:
                    print(f"  op={key} arm={arm} stage={stage}: "
                          + "; ".join(f"{n} {c:.1f}" for c, n in top))
        unclassified = stages.get(UNCLASSIFIED, 0.0)
        named = sorted(((c, n) for n, c in functions.items() if stage_of(classify, n) == UNCLASSIFIED and abs(c) >= 0.5),
                       reverse=True)[:12]
        if named:
            print(f"  op={key} arm={arm}: unclassified {unclassified:.1f}: "
                  + "; ".join(f"{n} {c:.1f}" for c, n in named))
        if line > 0 and unclassified > args.unclassified_at_most * line:
            print(f"  op={key} arm={arm}: NOT-READ, unclassified {unclassified:.1f} is over "
                  f"{args.unclassified_at_most:g} of the line {line:.1f}; a rule of {args.rules} names each function above")
            status = 1
    if args.tsv:
        with open(args.tsv, "w", encoding="utf-8") as out:
            for arm in arms:
                for stage in order:
                    out.write(f"{stage}\t{arm}\t{read[arm][0].get(stage, 0.0):.1f}\n")
    return status


def read_threads(run: pathlib.Path, op: str, arm: str, base: int, count: int,
                 turn: str) -> tuple[int, list[tuple[str, int, int, int, int, str]]]:
    """The operations the larger run of an arm did past the smaller one, and each thread of the two
    runs: its total in the smaller and the larger, the calls of the turn's functions in each, and what
    it started in. A thread one run did not have counts nothing there."""
    lo, hi = (thread_files(run, op, arm, n) for n in (base, count))
    if not lo or not hi:
        raise Refused(f"no {op}-{arm}-<n>.callgrind-<thread> of n={base} and n={count} under {run}: "
                      "a run without --separate-threads=yes")
    ops = operations(run, op, arm, base, count)
    rows = []
    for thread in sorted(set(lo) | set(hi)):
        lo_prof = profile_of(lo[thread]) if thread in lo else Profile()
        hi_prof = profile_of(hi[thread]) if thread in hi else Profile()
        rows.append((thread, lo_prof.total, hi_prof.total, calls_of(lo_prof, turn), calls_of(hi_prof, turn),
                     started_in(hi_prof if thread in hi else lo_prof)))
    return ops, rows


def window_thread_files(stem: pathlib.Path) -> dict[str, pathlib.Path]:
    """The window dump a run under --separate-threads=yes left, by thread: STEM.callgrind.<part>-<T>
    of the one part its window's close dumped, each keyed by its thread's number in two digits."""
    prefix = stem.name + ".callgrind."
    parts: dict[str, dict[str, pathlib.Path]] = {}
    if stem.parent.is_dir():
        for path in stem.parent.iterdir():
            if not path.name.startswith(prefix):
                continue
            part, sep, thread = path.name[len(prefix):].partition("-")
            if sep and part.isdigit() and thread.isdigit():
                parts.setdefault(part, {})[f"{int(thread):02d}"] = path
    if len(parts) != 1:
        raise Refused(f"{stem}.callgrind.<part>-<thread>: {len(parts)} window dumps, not one (a run without "
                      "--separate-threads=yes, or one whose window closed more than once)")
    return next(iter(parts.values()))


def read_received(stem: pathlib.Path, callback: str) -> tuple[list[tuple[str, int, int, str]], Profile]:
    """Each thread of one run's window: its total, its calls of the callback and what it started in;
    and the receiving threads, those with a call of the callback, as one profile."""
    files = window_thread_files(stem)
    rows, receiving = [], []
    for thread in sorted(files):
        prof = profile_of(files[thread])
        calls = calls_of(prof, callback)
        rows.append((thread, prof.total, calls, started_in(prof)))
        if calls > 0:
            receiving.append(prof)
    if not receiving:
        raise Refused(f"no thread of {stem}'s window called {callback}")
    return rows, merged(receiving)


def cmd_received(args: argparse.Namespace) -> int:
    if args.arm not in RUN_ARMS:
        raise Refused(f"--arm {args.arm} is not {', '.join(RUN_ARMS)}")
    if args.messages <= 0:
        raise Refused(f"--messages {args.messages}: the larger run received no more than the smaller one")
    (lo_rows, lo_recv), (hi_rows, hi_recv) = (read_received(pathlib.Path(stem), args.callback)
                                              for stem in (args.lo, args.hi))
    per = (hi_recv.total - lo_recv.total) / args.messages
    whole = (sum(r[1] for r in hi_rows) - sum(r[1] for r in lo_rows)) / args.messages
    print(f"  callgrind sub={args.arm} by thread (--separate-threads=yes; over {args.messages} messages; "
          f"receiving: the threads that called {args.callback} in the window):")
    for label, rows in (("smaller", lo_rows), ("larger", hi_rows)):
        for thread, total, calls, started in rows:
            print(f"    {label} run, thread {thread}: Ir {total}, calls of the callback {calls}{'' if calls else ' (not receiving)'}; "
                  f"started in {started}")
    print(f"    receiving threads: Ir per received message {per:.1f} (smaller run {lo_recv.total}, larger {hi_recv.total})")
    print(f"    every thread: Ir per received message {whole:.1f}")
    print(f"    receiving threads, top {args.top} functions by exclusive Ir per received message:")
    extra = {name: (hi_recv.exclusive.get(name, 0) - lo_recv.exclusive.get(name, 0)) / args.messages
             for name in set(hi_recv.exclusive) | set(lo_recv.exclusive)}
    for name, cost in sorted(extra.items(), key=lambda kv: (-kv[1], kv[0]))[:args.top]:
        print(f"      {cost:14.1f}  {name}")
    if args.tsv:
        with open(args.tsv, "a", encoding="utf-8") as out:
            out.write(f"{args.arm}\t{per:.1f}\t{whole:.1f}\n")
    return 0


def cmd_threads(args: argparse.Namespace) -> int:
    if args.arm not in RUN_ARMS:
        raise Refused(f"--arm {args.arm} is not {', '.join(RUN_ARMS)}")
    ops, rows = read_threads(pathlib.Path(args.run), args.op, args.arm, args.base, args.count, args.turn)
    print(f"  op={args.op} arm={args.arm} role=op by thread (callgrind --separate-threads=yes; n={args.count} "
          f"past n={args.base}, over {ops} operations; turns: calls of {args.turn}):")
    for thread, ir_lo, ir_hi, turns_lo, turns_hi, started in rows:
        print(f"    thread {thread}: Ir per operation {(ir_hi - ir_lo) / ops:.1f} (n={args.base} {ir_lo}, "
              f"n={args.count} {ir_hi}); turns per operation {(turns_hi - turns_lo) / ops:.2f} "
              f"(n={args.base} {turns_lo}, n={args.count} {turns_hi}); started in {started}")
    whole = sum(ir_hi - ir_lo for _, ir_lo, ir_hi, _, _, _ in rows) / ops
    print(f"    every thread: Ir per operation {whole:.1f}")
    if args.tsv:
        with open(args.tsv, "w", encoding="utf-8") as out:
            for thread, ir_lo, ir_hi, turns_lo, turns_hi, _ in rows:
                out.write(f"{thread}\t{args.arm}\t{(ir_hi - ir_lo) / ops:.1f}\t{(turns_hi - turns_lo) / ops:.2f}\n")
    return 0


# -- the declarations a cell received ------------------------------------------------------------

def received(prof: Profile, add: list[str], less: list[str]) -> int:
    """What a run's counter says it received: the calls of the functions the --add patterns match, less
    the calls of those the --less patterns match (calls_of)."""
    return sum(calls_of(prof, pattern) for pattern in add) - sum(calls_of(prof, pattern) for pattern in less)


def judge_declarations(lo: int, hi: int, done_lo: int, done_hi: int, per_op: int,
                       fixed: int | None) -> tuple[bool, str]:
    """Whether the declarations two runs of a cell received are the ones the cell made: per_op for each
    operation the larger run did past the smaller, and, with fixed, per_op for each operation of a run
    plus fixed in each run. A run that read more or fewer than that read something the cell did not
    make, or missed what it did, and what it cost is not the cell's."""
    want = per_op * (done_hi - done_lo)
    if hi - lo != want:
        return False, f"the larger run received {hi - lo} past the smaller, not {want} ({per_op} an operation)"
    if fixed is not None:
        for which, got, done in (("smaller", lo, done_lo), ("larger", hi, done_hi)):
            if got != per_op * done + fixed:
                return False, f"the {which} run received {got}, not {per_op * done + fixed}"
    return True, "as the cell made them"


def cmd_declares(args: argparse.Namespace) -> int:
    if args.arm not in RUN_ARMS:
        raise Refused(f"--arm {args.arm} is not {', '.join(RUN_ARMS)}")
    if not args.add:
        raise Refused("no --add pattern: the counter names no function")
    run = pathlib.Path(args.run)
    lo_prof, hi_prof = (run_profile(run, args.op, args.arm, n, args.thread) for n in (args.base, args.count))
    done_lo = done_count(run / f"{args.op}-{args.arm}-{args.base}.op")
    done_hi = done_count(run / f"{args.op}-{args.arm}-{args.count}.op")
    if done_hi <= done_lo:
        raise Refused(f"the run of {args.count} {args.op} operations on arm {args.arm} did not do more than "
                      f"the run of {args.base}")
    lo, hi = (received(prof, args.add, args.less) for prof in (lo_prof, hi_prof))
    valid, why = judge_declarations(lo, hi, done_lo, done_hi, args.per_op, args.fixed)
    counter = " ".join([f"+{p}" for p in args.add] + [f"-{p}" for p in args.less])
    expected = f"{args.per_op} an operation" + ("" if args.fixed is None else f", {args.fixed} besides in each run")
    print(f"  op={args.op} arm={args.arm} role=op: declarations received (calls of {counter}) n={args.base} {lo}, "
          f"n={args.count} {hi}; per operation {(hi - lo) / (done_hi - done_lo):.2f}, expected {expected}: "
          + ("valid" if valid else f"INVALID, {why}"))
    named = any(fnmatch.fnmatchcase(name, pattern) for pattern in args.add
                for prof in (lo_prof, hi_prof) for name in prof.exclusive)
    if not named:
        print(f"  op={args.op} arm={args.arm} role=op: no function of either run matches the counter's --add "
              "patterns, so it counted nothing; a cell that expects declarations shows whether it names one")
    if args.tsv:
        with open(args.tsv, "a", encoding="utf-8") as out:
            out.write(f"{args.op}\t{args.arm}\t{lo}\t{hi}\t{(hi - lo) / (done_hi - done_lo):.2f}\t"
                      f"{'valid' if valid else 'invalid'}\n")
    return 0 if valid else 1


# -- the selftest -----------------------------------------------------------------------------------


def wz_declare_patterns(script: str) -> list[str]:
    """The functions whose calls count the declarations a session of wz received, as pico-compare.sh names them."""
    found = re.search(r'PICO_CMP_OPPROF_DECLARES_ADD_W:-([^}"]+)\}', script)
    if found is None:
        raise Refused(f"{PICO_COMPARE.name} names no function of wz's declarations")
    return found[1].split("|")


def out_of_line(source: str, function: str) -> bool:
    """Whether each `fn` of that name in a Rust source stands under `#[inline(never)]`, and there is one."""
    lines = source.splitlines()
    at = [n for n, line in enumerate(lines) if re.match(rf"\s*(pub(\([^)]*\))? )?fn {re.escape(function)}\b", line)]

    def held(n: int) -> bool:
        while n and re.match(r"\s*(#\[|//)", lines[n - 1]):
            n -= 1
            if lines[n].strip() == "#[inline(never)]":
                return True
        return False

    return bool(at) and all(held(n) for n in at)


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
    expect("a function's calls: every caller's calls= summed", prof.calls.get("memcpy"), 3)
    expect("an arc's calls are its caller's alone", prof.arc_calls["send_request"]["memcpy"], 2)
    refused("a summary its functions do not add up to",
            lambda: parse_callgrind(callgrind_text(10, 100, 50, 30, 20, 40, 60, 5).replace("summary: 315", "summary: 316"), "s"))
    refused("a function named by a number never defined", lambda: parse_callgrind(
        "events: Ir\nfn=(9)\n0 1\n", "s"))
    refused("no Ir among the events", lambda: parse_callgrind("events: Dr\nfn=(1) a\n0 1\n", "s"))
    two = parse_callgrind("positions: instr line\nevents: Dr Ir\nfn=(1) a\n0x10 3 1 7\n+2 4 1 9\n+1 5 3\n", "s")
    expect("two positions, Ir the second event, an event left off a line is 0", two.exclusive.get("a"), 16)
    # Red when a line is read against the target of the call above it, or in the file of a body inlined before.
    placed = parse_callgrind("events: Ir\nfl=(1) a.rs\nfn=(1) a\n10 5\nfi=(2) b.rs\n+4 3\n* 2\nfe=(1)\n-2 1\n"
                             "cfi=(3) c.rs\ncfn=(2) c\ncalls=1 90\n13 40\n+1 6\nfl=(3)\nfn=(2)\n90 40\n", "s")
    expect("each line's own, in the file it was written in", placed.lines,
           {("a", "a.rs", 10): 5, ("a", "b.rs", 14): 5, ("a", "a.rs", 12): 1, ("a", "a.rs", 14): 6, ("c", "c.rs", 90): 40})
    expect("the threads' lines add up", merged([placed, placed]).lines[("a", "b.rs", 14)], 10)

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
                                  rules=str(run / "rules.tsv"), tsv=str(tsv), detail=2, unclassified_at_most=0.02,
                                  thread="", role="op")
        expect("an unclassified share over the limit exits 1", cmd_read(args), 1)
        rows = tsv.read_text().splitlines()
        expect("the tsv: every stage of both arms", len(rows), 8)
        expect("the tsv's row of W's entry", "entry\tW\t3.0" in rows, True)
        args.unclassified_at_most = 0.5
        expect("under the limit exits 0", cmd_read(args), 0)
        for n in (200, 300):
            for end in ("callgrind", "op"):
                (run / f"get-B-{n}.{end}").write_text((run / f"get-W-{n}.{end}").read_text())
        expect("arm B of a pair is read by arm W's rules", read_arm(run, "get", "B", 200, 300, rules)[0], stages)
        args.arms = "B,W"
        expect("and beside it", cmd_read(args), 0)
        args.arms = "B,X"
        refused("an arm no run has", lambda: cmd_read(args))
        args.arms = "P,W"
        args.op = "put"
        refused("an operation the rules do not name", lambda: cmd_read(args))
        args.op = "get"
        (run / "get-W-300.op").write_text("op_probe op=get done=150\n")
        refused("a larger run that did fewer operations", lambda: cmd_read(args))
        (run / "get-W-300.op").unlink()
        refused("a missing .op file", lambda: cmd_read(args))
        refused("a run of one file read by thread", lambda: read_threads(run, "get", "P", 200, 300, "*"))
        args.thread = "all"
        refused("a run of one file read as its threads", lambda: cmd_read(args))

        # The peer of a get: the queryable's window of each run, one part, over the queries it answered
        # inside it (in_window=, 100 past the smaller run), by the rules of get-peer alone.
        shared = "*\t*\t@caller\tmemcpy\n*\t*\t@caller\tmalloc\n*\t*\t@caller\t_int_malloc\n"
        peer_rules = parse_rules(shared + "get-peer\t*\tdecode\tz_get\nget-peer\t*\tsend\tsend_*\n"
                                 "get-peer\t*\tprobe\tmain\nget\t*\tentry\tstray_function\n", "peer")
        for arm in ("P", "W"):
            (run / f"get-{arm}-200.peer.callgrind.1").write_text(callgrind_text(10, 100, 50, 30, 20, 40, 60, 5))
            (run / f"get-{arm}-300.peer.callgrind.1").write_text(callgrind_text(10, 300, 150, 130, 120, 140, 60, 105))
            (run / f"get-{arm}-200.peer").write_text("op_probe op=queryable answered=205 refused=0 in_window=200\n")
            (run / f"get-{arm}-300.peer").write_text("op_probe op=queryable answered=305 refused=0 in_window=300\n")
        stages, functions, line, _ = read_arm(run, "get", "W", 200, 300, peer_rules, role="peer")
        expect("peer: the line over the queries answered in the window", line, (1015 - 315) / 100)
        expect("peer: a stage by the rules of get-peer", stages.get("decode"), (200 + 100) / 100)
        expect("peer: the op's own rules do not name the peer's functions", stages.get(UNCLASSIFIED), 1.0)
        expect("peer: the stages add up to the line", sum(stages.values()), line)
        (run / "peer.tsv").write_text(
            shared + "get-peer\t*\tdecode\tz_get\nget-peer\t*\tsend\tsend_*\nget-peer\t*\tprobe\tmain\n")
        pargs = argparse.Namespace(**{**vars(args), "thread": "", "role": "peer", "rules": str(run / "peer.tsv"),
                                      "tsv": str(run / "peer-stages.tsv"), "unclassified_at_most": 0.5})
        expect("peer: read exits 0", cmd_read(pargs), 0)
        expect("peer: the tsv's row of W's decode", "decode\tW\t3.0" in (run / "peer-stages.tsv").read_text().splitlines(),
               True)
        refused("peer: a table with no rule of get-peer", lambda: cmd_read(argparse.Namespace(
            **{**vars(pargs), "rules": str(run / "rules.tsv")})))
        refused("peer: a role that is neither op nor peer", lambda: cmd_read(argparse.Namespace(
            **{**vars(pargs), "role": "relay"})))
        refused("peer: its window read by thread", lambda: read_arm(run, "get", "W", 200, 300, peer_rules, "all", "peer"))
        (run / "get-W-300.peer.callgrind.2").write_text(callgrind_text(1, 1, 1, 1, 1, 1, 1, 1))
        refused("peer: a run whose window closed twice", lambda: read_arm(run, "get", "W", 200, 300, peer_rules,
                                                                           role="peer"))
        (run / "get-W-300.peer.callgrind.2").unlink()
        (run / "get-W-300.peer").write_text("op_probe op=queryable answered=305 refused=0\n")
        refused("peer: a run that says no in_window=", lambda: read_arm(run, "get", "W", 200, 300, peer_rules,
                                                                         role="peer"))
        (run / "get-W-300.peer").write_text("op_probe op=queryable answered=305 refused=0 in_window=200\n")
        refused("peer: a larger run that answered no more in its window",
                lambda: read_arm(run, "get", "W", 200, 300, peer_rules, role="peer"))
        (run / "get-W-200.peer.callgrind.1").unlink()
        refused("peer: a run with no window dump", lambda: read_arm(run, "get", "W", 200, 300, peer_rules,
                                                                     role="peer"))

        # A run under --separate-threads=yes: the program's thread (main), the read task's slot, whose
        # threads turn the faces, and a slot the larger run alone had; 100 operations past the smaller.
        def thread_text(root: str, own: int, body: int, turns: int, turn_cost: int) -> str:
            lines = ["events: Ir", f"summary: {own + body + turn_cost}", f"fn=(1) {root}", f"0 {own}"]
            if body or turns:
                lines += ["cfn=(2) reader_run", "calls=1 0", f"0 {body + turn_cost}", "fn=(2)", f"0 {body}",
                          "cfn=(3) <wz_capi_coop::engine::Session<L, C>>::face_turn", f"calls={turns} 0",
                          f"0 {turn_cost}", "fn=(3)", f"0 {turn_cost}"]
            return "\n".join(lines) + "\n"

        (run / "open-W-20.callgrind-01").write_text(thread_text("main", 1000, 0, 0, 0))
        (run / "open-W-120.callgrind-01").write_text(thread_text("main", 6000, 0, 0, 0))
        (run / "open-W-20.callgrind-02").write_text(thread_text("start_thread", 10, 100, 40, 400))
        (run / "open-W-120.callgrind-02").write_text(thread_text("start_thread", 10, 600, 240, 2400))
        (run / "open-W-120.callgrind-03").write_text(thread_text("start_thread", 300, 0, 0, 0))
        (run / "open-W-20.op").write_text("op_probe op=open done=20\n")
        (run / "open-W-120.op").write_text("op_probe op=open done=120\n")
        turn = "*engine::Session<*>::face_turn"
        ops, rows = read_threads(run, "open", "W", 20, 120, turn)
        expect("by thread: the operations the larger run did past the smaller", ops, 100)
        expect("by thread: each thread of either run, by its number", [r[0] for r in rows], ["01", "02", "03"])
        expect("by thread: the program's thread, its totals and no turn", rows[0], ("01", 1000, 6000, 0, 0, "main"))
        expect("by thread: the read task's totals, its turns and what start_thread called",
               rows[1], ("02", 510, 3010, 40, 240, "reader_run"))
        expect("by thread: a slot the smaller run did not have counts nothing there",
               rows[2], ("03", 0, 300, 0, 0, "-"))
        expect("by thread: every thread adds up to the run's line",
               sum(r[2] - r[1] for r in rows) / ops, (9310 - 1510) / 100)
        whole = run_profile(run, "open", "W", 120, "all")
        expect("every thread as one: the totals add", whole.total, 9310)
        expect("every thread as one: the calls add", calls_of(whole, turn), 240)
        expect("one thread by its number as given", run_profile(run, "open", "W", 20, "2").total, 510)
        refused("a thread the run did not have", lambda: run_profile(run, "open", "W", 20, "3"))
        refused("a thread named by no number", lambda: run_profile(run, "open", "W", 20, "two"))
        threads_tsv = run / "threads.tsv"
        targs = argparse.Namespace(run=str(run), op="open", arm="W", base=20, count=120, turn=turn,
                                   tsv=str(threads_tsv))
        expect("threads exits 0 once read", cmd_threads(targs), 0)
        expect("the threads' tsv: the read task's row", "02\tW\t25.0\t2.00" in threads_tsv.read_text().splitlines(),
               True)
        targs.arm = "X"
        refused("an arm that is not P or W", lambda: cmd_threads(targs))

        # A subprofile window under --separate-threads=yes, one part a run: the program's thread, a
        # thread that hands samples to the callback (here face_turn stands for it), one that does not,
        # and in the larger run a second thread the callback was called on.
        callback = turn
        (run / "sub-W-2000.callgrind.1-01").write_text(thread_text("main", 1000, 0, 0, 0))
        (run / "sub-W-2000.callgrind.1-02").write_text(thread_text("start_thread", 10, 100, 40, 400))
        (run / "sub-W-2000.callgrind.1-03").write_text(thread_text("start_thread", 50, 0, 0, 0))
        (run / "sub-W-12000.callgrind.1-01").write_text(thread_text("main", 1200, 0, 0, 0))
        (run / "sub-W-12000.callgrind.1-02").write_text(thread_text("start_thread", 10, 600, 240, 2400))
        (run / "sub-W-12000.callgrind.1-04").write_text(thread_text("start_thread", 5, 20, 10, 100))
        rows, receiving = read_received(run / "sub-W-2000", callback)
        expect("received: each thread of the window, its total and its calls of the callback",
               [(r[0], r[1], r[2]) for r in rows], [("01", 1000, 0), ("02", 510, 40), ("03", 50, 0)])
        expect("received: the receiving threads are those that called the callback", receiving.total, 510)
        expect("received: two threads that called it are both receiving",
               read_received(run / "sub-W-12000", callback)[1].total, 3135)
        received_tsv = run / "received.tsv"
        rargs = argparse.Namespace(lo=str(run / "sub-W-2000"), hi=str(run / "sub-W-12000"), messages=200,
                                   callback=callback, arm="W", top=3, tsv=str(received_tsv))
        expect("received exits 0 once read", cmd_received(rargs), 0)
        expect("received: the receiving threads' and every thread's Ir per message, in the tsv",
               received_tsv.read_text().splitlines(), ["W\t13.1\t13.9"])
        refused("received: a stem with no window dump", lambda: read_received(run / "sub-P-2000", callback))
        (run / "sub-W-2000.callgrind.2-01").write_text(thread_text("main", 1, 0, 0, 0))
        refused("received: a run whose window closed twice", lambda: read_received(run / "sub-W-2000", callback))
        refused("received: a window no thread of which called the callback",
                lambda: read_received(run / "sub-W-12000", "no_such_callback"))
        rargs.messages = 0
        refused("received: no message past the smaller run", lambda: cmd_received(rargs))

        # The declarations a cell received: a run that binds a row for each declaration and ends one for
        # each undeclaration, and reads each Final besides; 64 operations past the smaller run, each one
        # declaration and its undeclaration.
        final = "<wz_codecs::decl_final::DeclFinalView>::read_with::<X>"

        def declare_text(declares: int, finals: int) -> str:
            read = {"<wz_session_core::declare::remote::RemoteDeclPeer<S>>::bind": declares - declares // 2,
                    "<wz_session_core::declare::remote::RemoteDeclTable<A, B, S, W>>::apply_undeclared::<S>": declares // 2,
                    final: finals}
            lines = ["events: Ir", f"summary: {1 + declares + finals}", "fn=(1) main", "0 1"]
            for at, (name, calls) in enumerate(read.items(), 2):
                if calls:
                    lines += ["fn=(1)", f"cfn=({at}) {name}", f"calls={calls} 0", f"0 {calls}", f"fn=({at})", f"0 {calls}"]
            return "\n".join(lines) + "\n"

        def declare_run(op: str, lo: tuple[int, int, int], hi: tuple[int, int, int]) -> None:
            for (n, declares, finals), done in ((lo, lo[0]), (hi, hi[0])):
                (run / f"{op}-W-{n}.callgrind").write_text(declare_text(declares, finals))
                (run / f"{op}-W-{n}.op").write_text(f"op_probe op={op} done={done} failed=0 late=0 replies=0\n")

        decl_tsv = run / "declares.tsv"
        dargs = argparse.Namespace(run=str(run), op="declare-recv", arm="W", base=16, count=80, per_op=2,
                                   fixed=None, add=wz_declare_patterns(PICO_COMPARE.read_text(encoding="utf-8")),
                                   less=[], thread="", tsv=str(decl_tsv))
        declare_run("declare-recv", (16, 2 * 16 + 2, 1), (80, 2 * 80 + 2, 3))
        expect("declares: two an operation past the smaller run, by the functions the script names, is valid",
               cmd_declares(dargs), 0)
        expect("declares: the tsv row of a valid cell", decl_tsv.read_text().splitlines(),
               ["declare-recv\tW\t34\t162\t2.00\tvalid"])
        declare_run("declare-recv", (16, 2 * 16 + 2, 1), (80, 2 * 80 + 1, 1))
        expect("declares: a larger run that received one declaration fewer is invalid", cmd_declares(dargs), 1)
        expect("declares: its row says invalid", decl_tsv.read_text().splitlines()[-1].endswith("\tinvalid"), True)
        declare_run("declare-recv", (16, 2 * 16 + 2, 1), (80, 2 * 80 + 3, 1))
        expect("declares: one received past what the cell made is invalid", cmd_declares(dargs), 1)
        oargs = argparse.Namespace(**{**vars(dargs), "op": "open", "base": 20, "count": 120, "per_op": 0, "fixed": 0})
        declare_run("open", (20, 0, 20), (120, 0, 117))
        expect("declares: an open whose peer declared nothing, only Finals read, is valid", cmd_declares(oargs), 0)
        declare_run("open", (20, 0, 20), (120, 3, 120))
        expect("declares: an open that read three declarations is invalid", cmd_declares(oargs), 1)
        declare_run("open", (20, 2, 20), (120, 2, 120))
        expect("declares: the same declarations in both runs of an open, none expected, is invalid",
               cmd_declares(oargs), 1)
        expect("declares: the judge alone, a fixed count off in the smaller run",
               judge_declarations(3, 3, 20, 120, 0, 0)[0], False)
        declare_run("open", (20, 0, 20), (120, 0, 117))
        oargs.add, oargs.less = [*dargs.add, "*DeclFinalView>::read_with*"], ["*DeclFinalView>::read_with*"]
        expect("declares: what --less names is taken off", cmd_declares(oargs), 0)
        oargs.less = []
        expect("declares: and counted where it does not", cmd_declares(oargs), 1)
        oargs.add = []
        refused("declares: a counter with no --add pattern", lambda: cmd_declares(oargs))
        oargs.add, oargs.arm = ["*"], "X"
        refused("declares: an arm that is not P or W", lambda: cmd_declares(oargs))

    # Red if a function the counter names is written into its caller, renamed or gone: the cells that hold
    # a declaration then count none and are measured by no run.
    remote = REMOTE_ROWS.read_text(encoding="utf-8")
    named = wz_declare_patterns(PICO_COMPARE.read_text(encoding="utf-8"))
    for pattern in named:
        expect(f"the sources keep out of line what {pattern} counts", out_of_line(remote, pattern.rpartition("::")[2].rstrip("*")), True)
    expect("a function written into its caller is not", out_of_line("    #[inline(always)]\n    fn bind(&self) {}\n", "bind"), False)
    expect("nor one inline in some builds",
           out_of_line('    #[cfg_attr(not(feature = "a"), inline(never))]\n    fn bind(&self) {}\n', "bind"), False)
    expect("nor one whose neighbour is out of line",
           out_of_line("    #[inline(never)]\n    fn other() {}\n\n    // One.\n    fn bind(&self) {}\n", "bind"), False)
    expect("nor one the sources have not", out_of_line("    #[inline(never)]\n    fn binds() {}\n", "bind"), False)

    committed = parse_rules(RULES.read_text(encoding="utf-8"), str(RULES))
    expect("the committed rules read whole and name the get's stages",
           "unclassified" in stage_order(committed, "get") and len(stage_order(committed, "get")) > 2, True)
    on_wz = Classifier(committed, "get", "W")
    expect("the committed rules: a face's turn on the read is the get's executor stage",
           on_wz.stage("<wz_capi_coop::engine::Session<L, C>>::face_turn"), "executor")
    expect("the committed rules: the Request handed to its link is request, ahead of the reply's rows",
           on_wz.stage("<wz_session_core::session_actions::SessionLinkActions<R, T>>"
                       "::dispatch_network_message_in::<false>"), "request")
    on_peer = Classifier(committed, "get-peer", "W")
    expect("the committed rules name the peer's stages of a get apart from the op's",
           {"read", "decode", "trigger", "reply-encode", "send"} <= set(stage_order(committed, "get-peer")), True)
    expect("the committed rules: the peer's own Request read is decode",
           on_peer.stage("wz_session_core::network_message::read_request"), "decode")
    expect("the committed rules: the block a reply's payload is copied into is the peer's trigger",
           on_peer.stage("<wz_capi_port::payload::Block<wz_capi_pico::bytes::Pools>>::with_room"), "trigger")
    expect("the committed rules: a reply's parts handed to the link are the peer's send",
           on_peer.stage("<wz_session_core::session_actions::SessionLinkActions<R, T>>::dispatch_reply_parts"),
           "send")
    expect("the committed rules: a queryable's key judged against the query's is the peer's trigger",
           on_peer.stage("<wz_keyexpr_match::KeyFacts>::of"), "trigger")
    expect("the committed rules: the query's Final the link is handed is the peer's reply-encode",
           on_peer.stage("<wz_session_core::session_actions::SessionLinkActions<R, T>>::send_response_final"),
           "reply-encode")
    expect("the committed rules: a bounded row's removal is handed to its caller on the peer",
           on_peer.stage("wz_session_core::bounded::remove_erased"), CALLER)
    expect("the committed rules: a queryable's call ended is the peer's trigger",
           on_peer.stage("<wz_capi_coop::engine::Session<L, C, A>>::entity_call_ended"), "trigger")
    on_pico_peer = Classifier(committed, "get-peer", "P")
    expect("the committed rules: zenoh-pico's counts are handed to their callers on the peer",
           on_pico_peer.stage("_z_rc_decrease_weak"), CALLER)
    expect("the committed rules: zenoh-pico's reply Final is the peer's reply-encode",
           on_pico_peer.stage("_z_session_send_reply_final.part.0"), "reply-encode")
    expect("the committed rules: the engine's hold let go of at a get's end is its final",
           on_wz.stage("<wz_capi_coop::engine::hold::EngineHold<_>>::into_let_go::give_back"), "final")
    print(f"  op-stages selftest: {ok}/{ok + bad} pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if len(argv) < 2 or argv[1] not in ("read", "threads", "received", "declares"):
        print(__doc__, file=sys.stderr)
        return 2
    parser = argparse.ArgumentParser(prog=f"op_stages.py {argv[1]}")
    if argv[1] == "received":
        parser.add_argument("--lo", required=True)
        parser.add_argument("--hi", required=True)
        parser.add_argument("--messages", type=int, required=True)
        parser.add_argument("--callback", required=True)
        parser.add_argument("--arm", required=True)
        parser.add_argument("--top", type=int, default=25)
        parser.add_argument("--tsv", default="")
        args = parser.parse_args(argv[2:])
        try:
            return cmd_received(args)
        except (Refused, OSError, ValueError, IndexError) as err:
            print(f"op_stages: REFUSED, {err}", file=sys.stderr)
            return 2
    parser.add_argument("--run", required=True)
    parser.add_argument("--op", required=True)
    parser.add_argument("--base", type=int, required=True)
    parser.add_argument("--count", type=int, required=True)
    parser.add_argument("--tsv", default="")
    if argv[1] == "read":
        parser.add_argument("--arms", default="P,W")
        parser.add_argument("--rules", default=str(RULES))
        parser.add_argument("--detail", type=int, default=6)
        parser.add_argument("--unclassified-at-most", type=float, default=0.02)
        parser.add_argument("--thread", default="")
        parser.add_argument("--role", default="op")
    elif argv[1] == "declares":
        parser.add_argument("--arm", required=True)
        parser.add_argument("--per-op", type=int, required=True)
        parser.add_argument("--fixed", type=int, default=None)
        parser.add_argument("--add", action="append", default=[])
        parser.add_argument("--less", action="append", default=[])
        parser.add_argument("--thread", default="")
    else:
        parser.add_argument("--arm", required=True)
        parser.add_argument("--turn", required=True)
    args = parser.parse_args(argv[2:])
    try:
        if argv[1] == "declares":
            return cmd_declares(args)
        return cmd_read(args) if argv[1] == "read" else cmd_threads(args)
    except (Refused, OSError, ValueError, IndexError) as err:
        print(f"op_stages: REFUSED, {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
