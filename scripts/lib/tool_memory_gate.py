#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every python tool of scripts/lib has a memory budget, holds itself
to it, and keeps within it on its representative input.

The budgets are the tables of `TABLE` (scripts/lib/tool_budgets.toml), and what holds a tool to its
own is `tool_memory.py`, which every tool imports; this module measures. docs/design/tool-memory-budgets.md
is the design.

`measure` runs a tool in a child that writes its own `ru_maxrss` when it ends, and reads the group
from /proc while it runs; a cap stops the group, so a measurement cannot take a machine down.
`--check` is red where a tool of scripts/lib (a file with a `__main__` block) has no table, or does
not call `hold`; where a table names no script, a flag its script does not name, or a value out of
its form; and, for each `--selftest` table of a tool the change touches (with `--all`, of every tool whose
selftest is no leg of `LANE`), where that run held more than its budget, or failed and no other lane runs
it to say so. A selftest is the tool's representative input and takes seconds, so the check is a gate a push
can run. A leg of the lane
that runs a selftest is its measurement: the tool holds itself to its budget there (`tool_memory.hold`)
and ends `OVER_BUDGET` past it, so `--all`, the lane's own form, does not run it a second time. `--range A..B` runs no selftest and
says only what the table and the `__main__` blocks say of the tools that range changes: what a
landing is asked (`land_preflight.py`), since a tool added with no row or no hold is refused
otherwise by a lane after it. `--staged REV` says the same of the tools the index changes from REV,
their text and the table read of the index: what the commit hook asks, before a tip is built on it.

    python3 scripts/lib/tool_memory_gate.py --check [--all] [--base REV]
    python3 scripts/lib/tool_memory_gate.py --range A..B
    python3 scripts/lib/tool_memory_gate.py --staged REV
    python3 scripts/lib/tool_memory_gate.py --measure [--cap-mb N] [--timeout S] -- SCRIPT [ARGS...]
    python3 scripts/lib/tool_memory_gate.py --census [--cap-mb N] [--timeout S] [--out FILE] [--also 'SCRIPT ARGS']...
    python3 scripts/lib/tool_memory_gate.py --selftest

Exit codes: 0 pass (or the measurement made); 1 a finding, or a measured run that failed;
2 usage.
"""

from __future__ import annotations

import ast
import contextlib
import importlib
import os
import pathlib
import re
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import tool_memory  # noqa: E402  (a sibling: the budgets, and what holds a tool to one)
from tool_memory import (  # noqa: E402
    _HELD, _descendants, _group_kb, _group_parts, _named, _read, _started, _status_kb, GRANT_ENV, HELD_ENV,
    KILLED, LEDGER_ENV, LOOKED, OVER_BUDGET, SHARE_ENV, SITES_ENV, Budget, Malformed, budget_of, ceiling_mb, death_signal,
    die_with_parent, held_room_mb, limit_mb, parse, pool_size, read_table, render, room_for,
)

ROOT = pathlib.Path(__file__).resolve().parents[2]
LIB = "scripts/lib"
TABLE = f"{LIB}/{tool_memory.TABLE}"
#: The lane that runs `--check --all`, and the script its legs are written in.
LANE = "C0"
RUNCI = "scripts/run-ci.sh"
_OWN_SELFTEST = re.compile(r"^python3(?: -[IB])* " + LIB + r"/([a-z0-9_]+\.py) --selftest(?: (?:2?>).*)?$")
_RUN_SELFTEST = re.compile(r"\b([a-z0-9_]+\.py)[\"']? --selftest\b")
#: How often a measured child is read, and every how many reads its whole group.
POLL_SECONDS = 0.1
GROUP_POLLS = 5
DEFAULT_CAP_MB = 4096
DEFAULT_TIMEOUT = 600.0
#: The directories --census walks.
CENSUS_DIRS = ("scripts/lib", "scripts/host-bench")
_FLAG = re.compile(r"""["'](--[a-z][a-z0-9-]*)["']""")
#: A string that names a file of the tree by its top directory.
_TREE_PATH = re.compile(r"(?<![\w./-])(?:scripts|docs|deploy|crates|tools)/\w")
#: How long a run stopped past its cap has to write its sites (`SITES_ENV`) before it is killed.
SITES_SECONDS = 120.0

# The child: run the script as __main__ and, at exit, write to the pipe its own resident peak, which
# ru_maxrss is not (the kernel starts it at what the process that started this one held), and the
# anonymous memory and swap it holds then, which the machine's pressure does not move. In KB.
_BOOT = (
    "import atexit, os, re, runpy, sys\n"
    "fd = int(sys.argv[1]); script = sys.argv[2]\n"
    "sys.argv = [script] + sys.argv[3:]\n"
    "sys.path.insert(0, os.path.dirname(os.path.abspath(script)))\n"
    "def peak():\n"
    "    try:\n"
    "        with open('/proc/self/status', encoding='ascii', errors='replace') as status:\n"
    "            text = status.read()\n"
    "        kb = [int(re.search(name + r':\\s+(\\d+)', text).group(1)) for name in ('VmHWM', 'RssAnon', 'VmSwap')]\n"
    "        return kb[0], kb[1] + kb[2]\n"
    "    except (OSError, AttributeError):\n"
    "        import resource\n"
    "        return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss, 0\n"
    "atexit.register(lambda: os.write(fd, b'%d %d\\n' % peak()))\n"
    "runpy.run_path(script, run_name='__main__')\n"
)


@dataclass(frozen=True)
class Measured:
    """One run: `peak_kb` the child's own resident peak, `held_kb` the most anonymous memory and
    swap it held, `forks_kb` the most it and its forks held (proportionally: what its budget
    holds), `group_kb` the most its whole group held (the programs it runs too), `biggest` its
    largest processes when the group held most, `rc` its status (None when stopped), `stopped` why
    ("" when it ended by itself). `peak_mb` is what the budget is judged against, as `hold` counts
    it: the tool and its forks."""
    peak_kb: int
    held_kb: int
    forks_kb: int
    group_kb: int
    rc: int | None
    stopped: str
    seconds: float
    biggest: str = ""

    @property
    def peak_mb(self) -> float:
        return max(self.peak_kb, self.held_kb, self.forks_kb) / 1024


def measure(script: str, args: list[str], cap_mb: int = DEFAULT_CAP_MB,
            timeout: float = DEFAULT_TIMEOUT, cwd: pathlib.Path = ROOT,
            out: int | None = subprocess.DEVNULL, sites: int = 0,
            seen: Callable[[int, int], None] | None = None,
            read: Callable[[str], bytes] = _read) -> Measured:
    """Run `python3 SCRIPT ARGS` from `cwd` and measure it (above); with `sites`, the run and
    each held tool it runs write the `sites` source lines that hold most of what they allocated
    (`SITES_ENV`) to `out`. `seen` is told each reading of the group: what it holds, and what the
    tool and its forks do, in KB. `read` reads the child's command line."""
    read_end, write_end = os.pipe()
    start = time.monotonic()
    try:
        # The run is judged against its own table, and reserves its own share of the machine: a
        # grant or a reservation this process was given is its own, not the measured tool's.
        env = {k: v for k, v in os.environ.items() if k not in (GRANT_ENV, HELD_ENV, SITES_ENV)}
        if sites:
            env[SITES_ENV] = str(sites)
        argv = [sys.executable, "-I", "-c", _BOOT, str(write_end), script, *args]
        child = subprocess.Popen(argv, cwd=cwd, stdin=subprocess.DEVNULL, stdout=out, stderr=out, env=env,
                                 pass_fds=(write_end,), start_new_session=True)
    finally:
        os.close(write_end)
    hwm = held = forks = group = polls = 0
    stopped = biggest = ""
    # Popen can return before the kernel has put the program in the child's place, and what /proc says
    # of the child until then is of this process: its peak, and a command line no fork of the tool has.
    line = b"".join(os.fsencode(word) + b"\0" for word in argv)
    started = False
    while child.poll() is None:
        started = started or read(f"/proc/{child.pid}/cmdline") == line
        if started:
            now_hwm, now_held = _status_kb(child.pid)
            hwm, held = max(hwm, now_hwm), max(held, now_held)
        if started and polls % GROUP_POLLS == 0:
            parts = _group_parts(child.pid, False)
            now = sum(kb for kb, _, _ in parts)
            if now > group:
                group, biggest = now, _named(parts, line)
            now_forks = sum(kb for kb, _, argv in parts if argv == line)
            forks = max(forks, now_forks)
            if seen is not None:
                seen(now, now_forks)
        polls += started
        if max(held, group) > cap_mb * 1024:
            stopped = f"held {max(held, group) // 1024} MB, over the cap of {cap_mb} MB"
        elif time.monotonic() - start > timeout:
            stopped = f"ran past {timeout:g} s"
        if stopped:
            if sites:
                asked = [child.pid, *_descendants(child.pid)]
                for pid in asked:
                    with contextlib.suppress(OSError):
                        os.kill(pid, signal.SIGUSR1)
                until = time.monotonic() + SITES_SECONDS
                while time.monotonic() < until and (child.poll() is None or any(_read(f"/proc/{p}/cmdline") for p in asked)):
                    time.sleep(POLL_SECONDS)
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
            break
        time.sleep(POLL_SECONDS)
    seconds = time.monotonic() - start
    with os.fdopen(read_end, "rb") as pipe:
        reported = pipe.read().split()
    peak = hwm
    if len(reported) >= 2:
        peak, held = int(reported[-2]), max(held, int(reported[-1]))
    return Measured(peak, held, forks, group, None if stopped else child.returncode, stopped, seconds, biggest)


def verdict(name: str, mem_mb: int, got: Measured, alone: bool = False) -> str | None:
    """What is wrong with a measured run, None when nothing is. A run that failed on its own is the red
    of the lane that runs it, what it held judged here all the same; `alone`, no lane does, and it is a
    finding here."""
    if got.stopped:
        return f"{name}: stopped, {got.stopped}"
    if got.rc in (OVER_BUDGET, KILLED):
        return f"{name}: ended {got.rc}, stopped by its own budget of {mem_mb} MB ({TABLE})"
    if got.peak_mb > mem_mb:
        return (f"{name}: held {got.peak_mb:.0f} MB, over its budget of {mem_mb} MB ({TABLE}); a tool "
                f"that grows with its input reads it as a stream (docs/design/tool-memory-budgets.md)")
    if alone and got.rc:
        return f"{name}: failed (ended {got.rc}), and no other lane runs it: python3 {LIB}/{name} says why"
    return None


def named_paths(text: str) -> list[str]:
    """The strings of a module, its docstrings apart, that name a file of the tree (`_TREE_PATH`)."""
    tree = ast.parse(text)
    docs = {id(n.value) for n in ast.walk(tree) if isinstance(n, ast.Expr)}
    return [n.value for n in ast.walk(tree) if isinstance(n, ast.Constant) and isinstance(n.value, str)
            and id(n) not in docs and _TREE_PATH.search(n.value)]


def main_block(text: str) -> list[ast.stmt] | None:
    """The statements of a module's own `if __name__ == "__main__":` block, None where it has none: read
    as Python, so a block written inside a string (a fixture) is no block."""
    try:
        tree = ast.parse(text)
    except SyntaxError:
        return None
    blocks = [n.body for n in tree.body if isinstance(n, ast.If) and isinstance(n.test, ast.Compare)
              and isinstance(n.test.left, ast.Name) and n.test.left.id == "__name__"
              and len(n.test.ops) == 1 and isinstance(n.test.ops[0], ast.Eq)
              and isinstance(n.test.comparators[0], ast.Constant) and n.test.comparators[0].value == "__main__"]
    return blocks[-1] if blocks else None


def holds_first(block: list[ast.stmt]) -> bool:
    """True where the block calls `tool_memory.hold(__file__)` before anything but imports and
    statements that put a path on sys.path."""
    for stmt in block:
        if isinstance(stmt, (ast.Import, ast.ImportFrom)):
            continue
        call = stmt.value if isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call) else None
        func = call.func if call is not None else None
        if not isinstance(func, ast.Attribute):
            return False
        owner = func.value
        if (isinstance(owner, ast.Attribute) and owner.attr == "path" and isinstance(owner.value, ast.Name)
                and owner.value.id == "sys"):
            continue
        if isinstance(owner, ast.Name) and owner.id == "tool_memory" and func.attr == "hold":
            return [ast.dump(a) for a in call.args] == [ast.dump(ast.Name("__file__", ast.Load()))]
        return False
    return False


def tools(root: pathlib.Path, only: set[str] | None = None) -> dict[str, tuple[str, bool]]:
    """Each tool of scripts/lib (a module with a `__main__` block of its own), its text, and whether
    the block holds it first; of those `only` names, where it is given."""
    out = {}
    for path in sorted((root / LIB).glob("*.py")):
        if only is not None and path.name not in only:
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        block = main_block(text)
        if block is not None:
            out[path.name] = (text, holds_first(block))
    return out


def table_findings(root: pathlib.Path, budgets: dict[str, Budget], only: set[str] | None = None,
                   texts: dict[str, tuple[str, bool]] | None = None) -> list[str]:
    """What the table and the tools say against each other; of the tools `only` names, where it is given.
    The tools are those of the tree, or `texts`."""
    found = []
    texts = tools(root, only) if texts is None else texts
    for name, (text, held) in texts.items():
        if name not in budgets:
            found.append(f'{name}: a tool with no [tool."{name}"] in {TABLE}')
        if name != pathlib.Path(__file__).name and not held:
            found.append(f"{name}: a tool whose __main__ does not call tool_memory.hold(__file__) first")
        if "--selftest" in _FLAG.findall(text) and f"{name} --selftest" not in budgets:
            found.append(f'{name}: has a --selftest and no [tool."{name} --selftest"] in {TABLE}')
    for b in budgets.values():
        if only is not None and b.script not in only:
            continue
        if b.script not in texts:
            found.append(f"{b.name}: names no tool of {LIB}")
        elif b.flag is not None and b.flag not in _FLAG.findall(texts[b.script][0]):
            found.append(f"{b.name}: {b.script} names no {b.flag}")
    return found


def changed_tools(root: pathlib.Path, base: str) -> set[str] | None:
    """The files of scripts/lib a change from `base` touches (committed or not); None when git
    cannot say, so every tool is measured. A change to the table measures every tool."""
    done = subprocess.run(["git", "-C", str(root), "diff", "--name-only", base, "--", LIB],
                          capture_output=True, text=True)
    if done.returncode != 0:
        return None
    return {pathlib.PurePosixPath(p).name for p in done.stdout.split()}


def range_findings(root: pathlib.Path, range_: str) -> list[str]:
    """What the table says of the tools the commits of `range_` change, no selftest run."""
    touched = changed_tools(root, range_)
    if touched is None:
        return [f"git says nothing of what {range_} changes"]
    try:
        return table_findings(root, read_table(root / TABLE), touched)
    except (OSError, Malformed) as e:
        return [f"{TABLE}: {e}"]


def staged_findings(root: pathlib.Path, rev: str) -> list[str]:
    """`range_findings` of what the index changes from `rev`, read of the index. A row of the table that
    comes or goes asks of its tool, whether or not the tool changes."""
    def git(*words: str) -> str | None:
        done = subprocess.run(["git", "-C", str(root), *words], capture_output=True, text=True, errors="replace")
        return done.stdout if done.returncode == 0 else None

    # A renamed file is its old name gone and its new one come: the old one's rows are its own.
    names = git("diff", "--cached", "--name-only", "--no-renames", rev, "--", LIB)
    if names is None:
        return [f"git says nothing of what the index changes from {rev}"]
    touched = {pathlib.PurePosixPath(p).name for p in names.split()
               if str(pathlib.PurePosixPath(p).parent) == LIB}
    try:
        budgets = {b.name: b for b in parse(git("show", f":{TABLE}") or "")[1]}
        if pathlib.Path(TABLE).name in touched:
            before = {b.name for b in parse(git("show", f"{rev}:{TABLE}") or "")[1]}
            touched |= {name.split(" ")[0] for name in before ^ budgets.keys()}
    except Malformed as e:
        return [f"{TABLE}: {e}"]
    texts = {}
    for name in sorted(n for n in touched if n.endswith(".py")):
        text = git("show", f":{LIB}/{name}")
        block = main_block(text) if text is not None else None
        if block is not None:
            texts[name] = (text, holds_first(block))
    return table_findings(root, budgets, touched, texts)


def lane_selftests(root: pathlib.Path) -> set[str]:
    """The tools whose `--selftest` is the whole command of a leg of `LANE`; none in a tree with no `RUNCI`."""
    import runci_plan  # noqa: PLC0415 -- a held tool does not read the lanes

    try:
        body = runci_plan.lane_bodies((root / RUNCI).read_text(encoding="utf-8")).get(LANE, "")
    except OSError:
        return set()
    lines = body.split("\n")
    out = set()
    for first, last, _, _ in runci_plan.leg_statements(body):
        words = " ".join(line.rstrip().rstrip("\\") for line in lines[first:last + 1]).split()
        ran = _OWN_SELFTEST.match(" ".join(words[words.index("--") + 1:])) if "--" in words else None
        if ran:
            out.add(ran.group(1))
    return out


def run_elsewhere(root: pathlib.Path) -> set[str]:
    """The tools whose `--selftest` a line of `RUNCI` or of a workflow runs: that run tells its failure. The
    port of a gate to another program is no run of the script it is named by."""
    out: set[str] = set()
    for path in (root / RUNCI, *sorted((root / ".github/workflows").glob("*.yml"))):
        if path.is_file():
            for line in path.read_text(encoding="utf-8").splitlines():
                if not line.lstrip().startswith("#"):
                    out.update(_RUN_SELFTEST.findall(line))
    return out


def check(root: pathlib.Path = ROOT, every: bool = True, base: str = "origin/main",
          say: Callable[[str], None] = lambda line: print(line, flush=True)) -> list[str]:
    """What is wrong with the table and with the runs of its selftests, each run's memory said: of the
    tools changed from `base`, or with `every` of each whose selftest the lane does not run itself."""
    try:
        budgets = read_table(root / TABLE)
    except (OSError, Malformed) as e:
        return [f"{TABLE}: {e}"]
    found = table_findings(root, budgets)
    touched = None if every else changed_tools(root, base)
    held_there = lane_selftests(root) if every else set()
    runs = [b for b in budgets.values()
            if b.flag == "--selftest" and b.where == "local" and (root / LIB / b.script).is_file()
            and b.script not in held_there
            and (touched is None or b.script in touched or pathlib.Path(TABLE).name in touched)]
    if held_there:
        say(f"  {len(held_there)} selftest(s) are legs of Layer {LANE}, which hold themselves there; {len(runs)} run here")
    if not runs:
        return found
    told = run_elsewhere(root)
    import concurrent.futures  # noqa: PLC0415 -- a held tool does not measure
    import jobs as wz_jobs  # noqa: PLC0415

    def run(b: Budget) -> Measured:
        return measure(f"{LIB}/{b.script}", ["--selftest"], cap_mb=max(4 * b.mem_mb, 512), cwd=root)

    # Side by side: a run's memory is its own and its forks', whatever runs beside it.
    with concurrent.futures.ThreadPoolExecutor(max_workers=wz_jobs.workers(len(runs))) as pool:
        for b, got in zip(runs, pool.map(run, runs)):
            say(f"  {got.peak_mb:7.0f} MB of {b.mem_mb:5d}  {got.seconds:6.1f} s  {b.name}"
                + (f"  (ended {got.rc})" if got.rc not in (0, None) else ""))
            finding = verdict(b.name, b.mem_mb, got, b.script not in told)
            if finding:
                found.append(finding)
    return found


def census_commands(root: pathlib.Path = ROOT) -> list[tuple[str, list[str]]]:
    """Every `--selftest` and `--check` a script under `CENSUS_DIRS` names, sorted."""
    out = []
    for directory in CENSUS_DIRS:
        for path in sorted((root / directory).glob("*.py")):
            if path.name == pathlib.Path(__file__).name:
                continue
            modes = {f for f in _FLAG.findall(path.read_text(encoding="utf-8", errors="replace"))
                     if f in ("--selftest", "--check")}
            out.extend((f"{directory}/{path.name}", [mode]) for mode in sorted(modes, reverse=True))
    return out


def census(out_path: pathlib.Path | None, cap_mb: int, timeout: float, also: list[str]) -> int:
    """Measure each `also` command line, then every census command, one after another, a line each
    as it ends: own peak, most held, most it and its forks held, most the group held (KB), seconds,
    status, command."""
    sink = open(out_path, "w", encoding="utf-8", buffering=1) if out_path else None
    try:
        extra = [(words[0], words[1:]) for words in (line.split() for line in also) if words]
        for script, args in [*extra, *census_commands()]:
            got = measure(script, args, cap_mb=cap_mb, timeout=timeout)
            line = "\t".join((str(got.peak_kb), str(got.held_kb), str(got.forks_kb), str(got.group_kb),
                              f"{got.seconds:.1f}",
                              "stopped" if got.rc is None else str(got.rc), " ".join([script, *args]),
                              got.stopped))
            print(line.rstrip("\t"), flush=True)
            if sink:
                sink.write(line.rstrip("\t") + "\n")
    finally:
        if sink:
            sink.close()
    return 0


# -- selftest ----------------------------------------------------------------------------------------


def selftest() -> int:
    import tempfile  # noqa: PLC0415 -- only the selftest makes a tree; a held tool does not pay for it

    failures = cases = 0

    def expect(what: str, ok: bool, got: object = None) -> None:
        nonlocal failures, cases
        cases += 1
        if not ok:
            failures += 1
            print(f"tool_memory_gate selftest: FAIL {what}: got {got!r}")

    here = pathlib.Path(__file__).resolve().parent

    def tool(body: str, holds: bool = True) -> str:
        """A tool of scripts/lib: `body` is its run, held when `holds`."""
        return (f"import sys\nsys.path.insert(0, {str(here)!r})\nimport tool_memory\n\n\ndef run():\n"
                + "".join(f"    {line}\n" for line in body.splitlines())
                + '\n\nif __name__ == "__main__":\n' + ("    tool_memory.hold(__file__)\n" if holds else "")
                + "    run()\n")

    # A time no run comes near: past it a case is one that would never end, on any machine.
    hang = 300.0
    # 4 MB at a time to 200, which is past every budget here and short of every cap of a measurement:
    # a machine that reads it late finds it where one that reads it at once does, stopped by its budget.
    grow = ("import time\nkept = []\nwhile True:\n    if len(kept) < 50:\n"
            "        kept.append(bytearray(b'1') * (4 << 20))\n    time.sleep(0.005)")

    def table(*rows: tuple[str, int, str]) -> str:
        return render(("# budgets",), [Budget(n, m, w) for n, m, w in rows])

    # The form.
    text = table(("a.py", 10, "local"), ("a.py --check", 20, "bx"), ("b_c.py --selftest", 5, "local"))
    head, budgets = parse(text)
    expect("a table reads back as it was written", head == ("# budgets",)
           and [(b.name, b.mem_mb, b.where) for b in budgets] == [("a.py", 10, "local"), ("a.py --check", 20, "bx"),
                                                                  ("b_c.py --selftest", 5, "local")], budgets)
    try:
        # 3.11 and on, so by name: the floor (3.10) has none and reads with parse.
        tomllib = importlib.import_module("tomllib")
        expect("tomllib reads the same tables", tomllib.loads(text)["tool"] == {
            b.name: {"mem_mb": b.mem_mb, "where": b.where} for b in budgets})
        if (ROOT / TABLE).is_file():
            expect("tomllib reads the tree's table as parse does",
                   tomllib.loads((ROOT / TABLE).read_text(encoding="utf-8"))["tool"] == {
                       b.name: {"mem_mb": b.mem_mb, "where": b.where} for b in read_table(ROOT / TABLE).values()})
    except ModuleNotFoundError:
        pass
    for bad, why in ((text.replace("mem_mb = 10", "mem_mb = 0"), "a zero budget"),
                     (text.replace("mem_mb = 10", "mem_mb = 1.5"), "a fraction"),
                     (text.replace('where = "bx"', 'where = "pc2"'), "an unknown place"),
                     (text.replace('"a.py --check"', '"a.py --check --x"'), "two flags"),
                     (text.replace('"a.py"', '"../a.py"'), "a path"),
                     (text.replace('"b_c.py --selftest"', '"a.py --b"'), "an unsorted table"),
                     (text.replace("\n\n[tool.\"a.py --check\"]", "\n[tool.\"a.py --check\"]"), "a missing blank"),
                     (text + "x = 1\n", "a stray key"), (text[:-1], "no last line end")):
        try:
            parse(bad)
            expect(f"a table with {why} is refused", False, bad)
        except Malformed:
            expect(f"a table with {why} is refused", True)
    # Red if the module every tool imports named a file of the tree: what reads a tool's inputs off
    # its text would read every tool as reading that file.
    named = named_paths((here / "tool_memory.py").read_text(encoding="utf-8"))
    expect("the module every tool imports names no file of the tree", named == [], named)
    expect("a file of the tree a string names is read, one a docstring names is not",
           named_paths('"""docs/a.md"""\nX = f"at {1} scripts/lib/x.py"\nY = "/docs/z", "tool/x"\n')
           == [" scripts/lib/x.py"])
    # Red if it read the environment whole: a tool that holds itself reads what it does, and a lane's
    # run of a program that reads the whole environment has no key, so every plan runs it.
    whole = [line.strip() for line in (here / "tool_memory.py").read_text(encoding="utf-8").splitlines()
             if re.search(r"os\.environ(?! if env is None else env\)\.get\(|\.get\(|\[)", line)]
    expect("the module every tool imports reads the environment by name", whole == [], whole)
    expect("the machine's ledger is the same whatever the session's environment names",
           tool_memory._ledger({}) == tool_memory._ledger({"XDG_RUNTIME_DIR": "/nowhere"})
           and tool_memory._ledger({LEDGER_ENV: "/l"}) == "/l")
    # A process the gate measures may end between a look that finds it and a read of what it holds: its
    # /proc entries go at once. The look is answered as it was while it ran (os.path.isdir), the reads
    # find it gone, and a gone process reads as one that ended, holding nothing and running no child.
    gone = subprocess.Popen([sys.executable, "-I", "-c", "pass"])
    gone.wait()
    looked = os.path.isdir
    try:
        os.path.isdir = lambda _path: True
        read_gone: object = (tool_memory._children(gone.pid), _descendants(gone.pid),
                             _group_parts(gone.pid, False), _status_kb(gone.pid))
    except OSError as why:
        read_gone = why
    finally:
        os.path.isdir = looked
    expect("a process that ends while it is measured reads as ended, its children none and its memory none",
           read_gone == ([], [], [(0, gone.pid, b"")], (0, 0)), read_gone)
    by_name = {b.name: b for b in budgets}
    expect("a run takes the table of its flag", budget_of(by_name, "a.py", ["x", "--check"]).mem_mb == 20)
    expect("a run of no flag of its own takes the tool's", budget_of(by_name, "a.py", ["--lanes"]).mem_mb == 10)
    expect("a tool of no table has none", budget_of(by_name, "z.py", []) is None)

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        # The selftest's tools reserve in a ledger of their own, not the machine's.
        held_env = {k: os.environ.pop(k) for k in (LEDGER_ENV, HELD_ENV, GRANT_ENV, SHARE_ENV) if k in os.environ}
        os.environ[LEDGER_ENV] = str(root / "ledger")
        lib = root / LIB
        lib.mkdir(parents=True)
        (lib / "tool_budgets.toml").write_text(table(
            ("balloons.py", 4000, "local"), ("builds.py", 64, "local"), ("cleans.py", 64, "local"), ("decoy.py", 100, "local"), ("fails.py", 100, "local"), ("fails.py --selftest", 100, "local"),
            ("forks.py", 64, "local"), ("forks.py --wide", 400, "local"), ("grows.py", 48, "local"), ("grows.py --selftest", 48, "local"), ("holds.py", 500, "local"),
            ("holds.py --big", 400, "local"), ("holds.py --selftest", 100, "local"),
            ("late.py", 100, "local"), ("lingers.py", 64, "local"), ("missing.py", 10, "local"), ("mosts.py", 100, "local"), ("nester.py", 100, "local"), ("nohold.py", 100, "local"),
            ("nohold.py --check", 10, "local"), ("orphans.py", 100, "local"), ("pathed.py", 100, "local"), ("quiet.py", 100, "local"), ("shares.py", 100, "local"), ("spawns.py", 400, "local"), ("stampede.py", 150, "local"), ("swallows.py", 48, "local"),
            ("terminated.py", 400, "local"), ("unheard.py", 400, "local"), ("until.py", 100, "local"), ("waits.py", 64, "local")))
        # A tool that holds N MB of its own (--big: 72, else 8) until it ends (sys.kept), for S seconds
        # or until a file is there.
        (lib / "holds.py").write_text(tool(
            "import os, time\nwords = sys.argv[1:]\nn = 72 if '--big' in words else int(words[0]) if words[:1] and "
            "words[0].isdigit() else 8\nblock = bytearray(n << 20)\nfor i in range(0, len(block), 4096):\n"
            "    block[i] = 1\nsys.kept = block\nuntil = words[1] if len(words) > 1 else '0'\n"
            "while os.sep in until and not os.path.exists(until):\n    time.sleep(0.02)\n"
            "time.sleep(0 if os.sep in until else float(until))\nSELFTEST = '--selftest'"))
        (lib / "spawns.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "subprocess.run([sys.executable, str(here / 'holds.py'), '96', str(here / 'read')], check=True)"))
        # A tool of 64 MB, two children in its own memory (what a child is until it runs its program) that it
        # ends once it has been read.
        (lib / "shares.py").write_text(tool(
            "import ctypes, os, pathlib, signal, time\nblock = bytearray(b'1') * (64 << 20)\nlibc = ctypes.CDLL(None)\n"
            "stacks = [ctypes.create_string_buffer(1 << 16) for _ in range(2)]\n"
            "tops = [ctypes.c_void_p((ctypes.addressof(s) + (1 << 16)) & ~15) for s in stacks]\n"
            "CLONE_VM = 0x100\nkids = [libc.clone(libc.pause, top, CLONE_VM | signal.SIGCHLD, None) for top in tops]\n"
            "time.sleep(20 * tool_memory.HOLD_SECONDS)\n"
            "while not (pathlib.Path(__file__).parent / 'read').exists():\n    time.sleep(0.02)\n"
            "for kid in kids:\n    os.kill(kid, signal.SIGKILL)\n    os.waitpid(kid, 0)"))
        # A tool that waits on a fork holding 96 MB until it is ended, its budget 64.
        (lib / "waits.py").write_text(tool(
            "import os, time\npid = os.fork()\nif pid == 0:\n    block = bytearray(b'1') * (96 << 20)\n"
            "    time.sleep(600)\n    os._exit(0)\nos.waitpid(pid, 0)"))
        # A tool of a 64 MB budget that runs a build: a program holding 96 MB until it is read.
        (lib / "builds.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "subprocess.run([sys.executable, str(here / 'sleeps.py'), '96', str(here / 'read')], check=True)"))
        # A tool past its budget that swallows what it is told, its program's pid where the selftest
        # reads it.
        (lib / "lingers.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "child = subprocess.Popen([sys.executable, str(here / 'holds.py'), '8', '900'])\n"
            "(here / 'lingers.pid').write_text(str(child.pid))\nwhile True:\n    try:\n"
            "        block = bytearray(72 << 20)\n        for i in range(0, len(block), 4096):\n            block[i] = 1\n"
            "        child.wait()\n        break\n    except BaseException:\n        pass"))
        # A tool that forks a worker and is killed: the worker's pid where the selftest reads it.
        (lib / "orphans.py").write_text(tool(
            "import os, pathlib, signal, time\npid = os.fork()\nif pid == 0:\n    time.sleep(900)\n    os._exit(0)\n"
            "(pathlib.Path(__file__).parent / 'orphans.pid').write_text(str(pid))\n"
            "os.kill(os.getpid(), signal.SIGKILL)"))
        # A tool whose three forks hold 100 MB each, its budget 150: in its finally block it waits for
        # them, and writes how each ended.
        (lib / "stampede.py").write_text(tool(
            "import os, pathlib, time\nkids = []\nfor _ in range(3):\n    pid = os.fork()\n    if pid == 0:\n"
            "        kept = []\n        for _ in range(50):\n            kept.append(bytearray(2 << 20))\n"
            "            for i in range(0, 2 << 20, 4096):\n                kept[-1][i] = 1\n"
            "            time.sleep(0.01)\n        time.sleep(900)\n        os._exit(0)\n    kids.append(pid)\n"
            "try:\n    time.sleep(900)\nfinally:\n"
            "    ends = [os.waitstatus_to_exitcode(os.waitpid(k, 0)[1]) for k in kids]\n"
            "    (pathlib.Path(__file__).parent / 'stampede.ends').write_text(repr(ends))"))
        # A tool that waits on a program for 900 s; the selftest ends it with SIGTERM.
        (lib / "terminated.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "child = subprocess.Popen([sys.executable, str(here / 'holds.py'), '8', '900'])\n"
            "(here / 'terminated.pid').write_text(str(child.pid))\nchild.wait()"))
        # A tool whose SIGTERM comes between the interpreter's last look at its signals and the wait on a
        # program for 900 s: C code calls both, so no look is between them.
        (lib / "unheard.py").write_text(tool(
            "import ctypes, functools, operator, os, pathlib, signal, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "child = subprocess.Popen([sys.executable, str(here / 'holds.py'), '8', '900'])\n"
            "(here / 'unheard.pid').write_text(str(child.pid))\n"
            "end = functools.partial(getattr(ctypes.CDLL(None), 'raise'), signal.SIGTERM)\n"
            "list(map(operator.methodcaller('__call__'), [end, functools.partial(os.waitpid, child.pid, 0)]))"))
        # A tool whose fork holds 60 MB and has ended when the tool says the most it held.
        (lib / "mosts.py").write_text(tool(
            "import os, time\npid = os.fork()\nif pid == 0:\n    block = bytearray(b'1') * (60 << 20)\n"
            "    time.sleep(20 * tool_memory.HOLD_SECONDS)\n    os._exit(0)\nos.waitpid(pid, 0)\nprint(tool_memory.most_held())"))
        # A tool that says whether it has a timer, a thread of its own or a child it did not start.
        (lib / "quiet.py").write_text(tool(
            "import os, signal, threading\nprint(signal.getitimer(signal.ITIMER_REAL) == (0.0, 0.0),"
            " signal.getitimer(signal.ITIMER_PROF) == (0.0, 0.0), threading.active_count() == 1)\n"
            "try:\n    os.waitpid(-1, os.WNOHANG)\n    print(False)\nexcept ChildProcessError:\n    print(True)"))
        # A tool of 64 MB that holds 103 when it is first read (and is told so in its try), whose
        # finally block works for half a second holding them, unlinking files, and writes 'done' when
        # it is through.
        (lib / "cleans.py").write_text(tool(
            "import os, pathlib, shutil, tempfile, time\ntry:\n    signal.pthread_sigmask(signal.SIG_UNBLOCK, STOP)\n"
            "    time.sleep(900)\nfinally:\n    end = time.monotonic() + 0.5\n    while time.monotonic() < end:\n"
            "        scratch = tempfile.mkdtemp(dir=pathlib.Path(__file__).parent)\n        for n in range(20):\n"
            "            open(os.path.join(scratch, str(n)), 'w').close()\n        shutil.rmtree(scratch)\n"
            "    (pathlib.Path(__file__).parent / 'cleans.done').write_text('done')").replace(
            "def run():", "import signal\nSTOP = {tool_memory.STOP_SIGNAL}\nsignal.pthread_sigmask(signal.SIG_BLOCK, STOP)\n"
            "BLOCK = bytearray(b'1') * (103 << 20)\n\n\ndef run():"))
        # A tool that ends when the file it is given the name of is there.
        (lib / "until.py").write_text(tool(
            "import pathlib, time\nwhile not pathlib.Path(sys.argv[1]).exists():\n    time.sleep(0.02)"))
        (lib / "nester.py").write_text(tool(
            "import pathlib, subprocess\nhere = pathlib.Path(__file__).parent\n"
            "sys.exit(subprocess.run([sys.executable, str(here / 'until.py'), str(here)]).returncode)"))
        (lib / "balloons.py").write_text(tool(grow))
        (lib / "grows.py").write_text(tool(grow + "\nSELFTEST = '--selftest'"))
        # A tool that swallows its stop and grows on, 100 MB a second at most: a machine that reads it
        # late finds it under the measurement's cap all the same.
        (lib / "swallows.py").write_text(tool(
            "import time\nkept = []\nwhile True:\n    try:\n        kept.append(bytearray(b'1') * (1 << 20))\n"
            "        time.sleep(0.01)\n    except BaseException:\n        pass"))
        # A tool of 40 MB that forks a worker; the worker writes its copy and waits until it is read.
        (lib / "forks.py").write_text(tool(
            "import os, pathlib, time\nWIDE = '--wide'\nblock = bytearray(40 << 20)\nfor i in range(0, len(block), 4096):\n"
            "    block[i] = 1\npid = os.fork()\nif pid == 0:\n    for i in range(0, len(block), 4096):\n"
            "        block[i] = 2\n    while not (pathlib.Path(__file__).parent / 'read').exists():\n"
            "        time.sleep(0.02)\n    os._exit(0)\n_, status = os.waitpid(pid, 0)\n"
            "sys.exit(os.waitstatus_to_exitcode(status))"))
        (lib / "fails.py").write_text(tool("SELFTEST = '--selftest'\nsys.exit(3)"))
        (lib / "nohold.py").write_text(tool("CHECK = '--check'", holds=False))
        (lib / "norow.py").write_text(tool("pass"))
        (lib / "helper.py").write_text("VALUE = 1\n")
        # A tool whose fixture string holds a held main block, and whose own block holds nothing.
        (lib / "decoy.py").write_text(tool("pass", holds=False).replace(
            "def run():", "FIXTURE = '''\nif __name__ == \"__main__\":\n    tool_memory.hold(__file__)\n'''\n\n\ndef run():"))
        # A tool that puts its directory on sys.path in its block before it holds itself: no finding.
        (lib / "pathed.py").write_text(tool("pass").replace(
            '    tool_memory.hold(__file__)\n',
            '    sys.path.insert(0, str(__import__("pathlib").Path(__file__).resolve().parent))\n'
            '    tool_memory.hold(__file__)\n'))
        # A tool that works before it holds itself.
        (lib / "late.py").write_text(tool("pass").replace("    tool_memory.hold(__file__)\n",
                                                          "    run()\n    tool_memory.hold(__file__)\n"))
        (lib / "untested.py").write_text(tool("SELFTEST = '--selftest'"))
        # A program that holds N MB, for S seconds or until a file is there.
        (lib / "sleeps.py").write_text(
            "import os, sys, time\nblock = bytearray(int((sys.argv[1:] or [0])[0]) << 20)\nfor i in range(0, len(block), 4096):\n"
            "    block[i] = 1\nuntil = (sys.argv[2:] or ['30'])[0]\n"
            "while os.sep in until and not os.path.exists(until):\n    time.sleep(0.02)\n"
            "time.sleep(0 if os.sep in until else float(until))\n")

        def read_at(mb: int, forks: bool, script: str, args: list[str], cap_mb: int = DEFAULT_CAP_MB,
                    line_of: Callable[[str], bytes] = _read) -> Measured:
            """A run whose process of N MB holds it until a reading of the group (or, `forks`, of the
            tool and its forks) is `mb` or more: however late the machine reads it, it is read."""
            enough = lib / "read"
            enough.unlink(missing_ok=True)

            def seen(group_kb: int, forks_kb: int) -> None:
                if (forks_kb if forks else group_kb) >= mb << 10:
                    enough.touch()

            return measure(f"{LIB}/{script}", args, cap_mb=cap_mb, timeout=hang, cwd=root, seen=seen, read=line_of)

        small = measure(f"{LIB}/holds.py", [], cwd=root)
        large = measure(f"{LIB}/holds.py", ["--big"], cwd=root)
        # Red if what the child says it holds were not read: both would read the same. What is resident of
        # it is the machine's to say, under pressure less than it holds.
        expect("a tool holding 64 MB more is measured 64 MB higher, within 8",
               56 <= large.held_kb / 1024 - small.held_kb / 1024 <= 72, (small, large))
        expect("a tool's own peak is read beside what it holds", 0 < small.peak_kb < large.peak_kb, (small, large))
        expect("a tool that ends by itself has its status and no stop", large.rc == 0 and not large.stopped,
               large)
        spawned = read_at(80, False, "spawns.py", [])
        # Red if the own peak began at what the measuring process held (ru_maxrss does): a check
        # that had grown to 100 MB measured every selftest at 100 MB.
        ballast = bytearray(b"\1") * (160 << 20)
        beside = measure(f"{LIB}/holds.py", [], cwd=root)
        del ballast
        expect("a tool is measured alike by a process that holds much",
               abs(beside.peak_kb - small.peak_kb) < 16 << 10, (small, beside))
        # Red if the own peak counted the tool's children (RUSAGE_BOTH, or a wait4 rusage).
        expect("memory a tool's child holds is not its own peak", spawned.rc == 0
               and spawned.peak_kb < small.peak_kb + (40 << 10), (small, spawned))
        # Red if the group were not read: the child's 96 MB would be seen nowhere.
        expect("memory a tool's child holds is its group's", spawned.group_kb >= 80 << 10, spawned)
        # Red if the group's largest were not named: the 96 MB child is a program, not a fork.
        expect("the group's largest process at its peak is named by its program",
               spawned.biggest.split(", ")[0].endswith("holds.py 96"), spawned)
        # Red if the budget judged what a program the tool runs holds: a build's compilers hold more
        # than any reading of the tool bounds.
        expect("memory a program the tool runs holds is not what its budget judges",
               spawned.peak_mb < small.peak_mb + 40, spawned)
        capped = measure(f"{LIB}/balloons.py", [], cap_mb=64, cwd=root)
        expect("a run past the cap is stopped, its status None", capped.rc is None
               and "over the cap of 64 MB" in capped.stopped, capped)
        # Red if a run stopped past its cap died before naming where it held its memory.
        with tempfile.TemporaryFile() as said:
            sited = measure(f"{LIB}/balloons.py", [], cap_mb=64, cwd=root, out=said.fileno(), sites=3)
            said.seek(0)
            told = said.read().decode(errors="replace")
        expect("a run stopped past its cap names the lines that hold its memory", sited.rc is None
               and "held most by:" in told and "balloons.py:" in told, told[-400:])
        # Red if a tool the measured one runs were not traced: what a run holds is often there.
        with tempfile.TemporaryFile() as said:
            measure(f"{LIB}/nester.py", [], cwd=root, out=said.fileno(), sites=3)
            said.seek(0)
            told = said.read().decode(errors="replace")
        expect("a held tool the measured one runs names the lines that hold its memory too",
               "nester.py: " in told and "until.py: " in told, told[-400:])
        slept = measure(f"{LIB}/sleeps.py", [], timeout=0.5, cwd=root)
        expect("a run past its time is stopped", slept.rc is None and "ran past" in slept.stopped, slept)
        failed = measure(f"{LIB}/fails.py", [], cwd=root)
        expect("a tool's status is kept", failed.rc == 3, failed)
        expect("a run that failed on its own within its budget is no finding", verdict("fails.py", 100, failed) is None)
        expect("a run that failed on its own over its budget is a finding",
               verdict("fails.py", 1, failed) is not None)
        expect("a run within its budget is no finding", verdict("holds.py --big", 200, large) is None)
        # Red if the comparison were the other way or against another field.
        expect("a run over its budget is a finding naming it",
               "over its budget of 40 MB" in (verdict("holds.py --big", 40, large) or ""))

        # In an action of bx. Red if the table were read there: a tool with no row fails for it, and prints that it is held.
        (lib / "acts.py").write_text(tool("print(tool_memory.held_room_mb())"))
        told_of = {name: subprocess.run([sys.executable, "-I", str(lib / "acts.py")], capture_output=True, text=True, check=False,
                                        env={**os.environ, **env}) for name, env in (("out", {}), ("in", {tool_memory.ACTION_ENV: "a"}))}
        expect("a tool with no budget runs in an action of bx, not held, and nowhere else",
               told_of["out"].returncode == 1 and "LookupError" in told_of["out"].stderr
               and (told_of["in"].returncode, told_of["in"].stdout) == (0, "None\n"), told_of)
        (lib / "acts.py").unlink()

        # Held: red if hold did not read, read against another table, or did not raise.
        grown = subprocess.run([sys.executable, "-I", str(lib / "grows.py")], capture_output=True, text=True,
                               timeout=hang)
        expect("a tool past its budget ends OVER_BUDGET, saying why", grown.returncode == OVER_BUDGET
               and "grows.py: holds" in grown.stderr and "over the 48 MB it holds itself to" in grown.stderr,
               (grown.returncode, grown.stderr[-300:]))
        # Red if the hard end were missing: a tool that swallows what it is told grows on.
        swallowed = measure(f"{LIB}/swallows.py", [], cap_mb=2048, cwd=root)
        expect("a tool that swallows its stop and grows on is killed", swallowed.rc == KILLED
               and not swallowed.stopped, swallowed)
        # Red if the forks were not read: the forked child writes its 40 MB copy, and the two then
        # hold 80 MB of the 64 the budget allows.
        (lib / "read").unlink(missing_ok=True)
        forked = measure(f"{LIB}/forks.py", [], cap_mb=1024, timeout=hang, cwd=root)
        expect("a forked worker that takes the group past its budget ends OVER_BUDGET",
               forked.rc == OVER_BUDGET, forked)
        roomy_fork = read_at(60, True, "forks.py", ["--wide"], cap_mb=1024)
        expect("a tool's forks are what its budget judges", roomy_fork.rc == 0 and roomy_fork.forks_kb >= 60 << 10,
               roomy_fork)
        # Red if a child in the tool's own memory were read as a fork that holds a copy: two would make 64 MB
        # read 192, and end a tool of a 100 MB budget that only starts programs from its threads.
        shared = read_at(60, True, "shares.py", [], cap_mb=1024)
        expect("a child that runs in the tool's own memory holds none of its own",
               shared.rc == 0 and 60 << 10 <= shared.forks_kb == shared.group_kb < 100 << 10, shared)
        # A child read before its own program is in its place shows this process's command line. Red if
        # that line were kept for the tool's: its forks would be no forks, and the run never read.
        early: list[str] = []

        def before_the_program(path: str) -> bytes:
            early.append(path)
            return _read("/proc/self/cmdline") if len(early) <= 2 else _read(path)

        late_start = read_at(60, True, "forks.py", ["--wide"], cap_mb=1024, line_of=before_the_program)
        expect("a child read before its own program runs is read again, its forks by its own line",
               late_start.rc == 0 and late_start.forks_kb >= 60 << 10 and len(early) > 2, (late_start, early))
        # Red if what a fork holds were not read while the tool waits on it: the tool would run on
        # until the measurement stops them both.
        waited = measure(f"{LIB}/waits.py", [], cap_mb=1024, timeout=hang, cwd=root)
        expect("a tool that waits on a fork past its budget ends OVER_BUDGET, the fork with it",
               waited.rc == OVER_BUDGET, waited)
        # Red if hold counted what a program holds: a build of 96 MB stopped a tool of 64.
        built = read_at(80, False, "builds.py", [], cap_mb=1024)
        expect("a tool whose build holds more than its budget runs to its end", built.rc == 0 and built.group_kb >= 80 << 10,
               built)
        # Red if a bx grant were read as a line: it is what bx planned the run with, and the line
        # that ends a run is its cgroup's memory.max (bx RFC 0007). The run's table allows 500 MB.
        granted = subprocess.run([sys.executable, "-I", str(lib / "holds.py"), "120", "1"], capture_output=True,
                                 text=True, timeout=hang, env={**os.environ, GRANT_ENV: "64"})
        expect("a run granted less than its budget is not stopped at the grant",
               granted.returncode == 0, (granted.returncode, granted.stderr[-300:]))
        # Red if the cgroup's line were not read, or read without what others in it hold.
        levels = root / "cgroups"
        (levels / "run" / "unit").mkdir(parents=True)
        for level, most, used in (("", "max", "9999999999"), ("run", str(4096 << 20), str(1024 << 20)),
                                  ("run/unit", "max", str(900 << 20))):
            (levels / level / "memory.max").write_text(most + "\n")
            (levels / level / "memory.current").write_text(used + "\n")
        expect("the line of a cgroup is its tightest memory.max less what others in it hold",
               ceiling_mb("0::/run/unit\n", levels, 512 << 10) == 4096 - (1024 - 512)
               and ceiling_mb("0::/\n", levels, 0) is None and ceiling_mb("", levels, 0) is None,
               ceiling_mb("0::/run/unit\n", levels, 512 << 10))
        # Red if the files a build wrote were read as held: a cgroup full of them left a tool 1 MB.
        (levels / "run" / "memory.current").write_text(f"{4096 << 20}\n")
        (levels / "run" / "memory.stat").write_text(f"anon {1024 << 20}\nfile {3072 << 20}\nactive_file {1024 << 20}\n"
                                                    f"inactive_file {1984 << 20}\nslab_reclaimable {64 << 20}\n")
        expect("a cgroup's file cache is not held", ceiling_mb("0::/run/unit\n", levels, 512 << 10) == 4096 - (1024 - 512),
               ceiling_mb("0::/run/unit\n", levels, 512 << 10))
        expect("a tool holds itself to its table under a cgroup line above it, to its share below",
               limit_mb(Budget("x.py", 100, "local"), 4096) == 100 and limit_mb(Budget("x.py", 100, "local"), 64) == 60
               and limit_mb(Budget("x.py", 100, "local"), None) == 100)
        # Red if a held tool had a timer, whose signal interrupts what the tool is in (an unlink is
        # not retried after EINTR, PEP 475), or a child that a wait for any child of it would take.
        quiet = subprocess.run([sys.executable, "-I", str(lib / "quiet.py")], capture_output=True, text=True,
                               timeout=hang)
        expect("a held tool is read by another process: it has no timer, thread or child for it",
               quiet.stdout.split() == ["True"] * 4, (quiet.stdout, quiet.stderr[-300:]))
        # Red if the tool said what it holds as it says it, or what it alone held.
        most = subprocess.run([sys.executable, "-I", str(lib / "mosts.py")], capture_output=True, text=True,
                              timeout=hang)
        read = re.match(r"held (\d+) MB at most of the 100 MB it holds itself to", most.stdout)
        expect("a held tool says the most it and its forks held", read is not None and 60 <= int(read[1]) < 100,
               (most.stdout, most.stderr[-300:]))
        expect("a tool near what it holds itself to is said to be", "NEAR" not in tool_memory.said_most(383, 512)
               and "NEAR" in tool_memory.said_most(384, 512))
        # Red if a stopped tool were told again while its finally block works past its limit, or ended for
        # how far past it the watcher found it (it once was, at 1.25 times the limit).
        cleaned = subprocess.run([sys.executable, "-I", str(lib / "cleans.py")], capture_output=True, text=True,
                                 timeout=hang)
        expect("a stopped tool is told once: its cleanup past the limit runs to its end, and it ends 75",
               cleaned.returncode == OVER_BUDGET and (lib / "cleans.done").exists(),
               (cleaned.returncode, cleaned.stderr[-300:]))
        # Red if a measurement passed its own grant on: the measured run would end at the
        # measuring run's share, not at its own table.
        os.environ[GRANT_ENV] = "64"
        try:
            ungranted = measure(f"{LIB}/holds.py", ["120", "1"], cwd=root)
        finally:
            del os.environ[GRANT_ENV]
        expect("a measured run is held to its table, not to the grant of the run measuring it",
               ungranted.rc == 0, ungranted)
        # Red if the stop left the tool's programs running, or a tool that caught it ended well:
        # it would end and its program stay.
        lingered = subprocess.run([sys.executable, "-I", str(lib / "lingers.py")], capture_output=True, text=True,
                                  timeout=hang)

        def gone(pid_file: str) -> bool:
            """Whether the process of `pid_file` ends by itself: it was told to."""
            pid = (lib / pid_file).read_text() if (lib / pid_file).exists() else ""
            until = time.monotonic() + hang
            while time.monotonic() < until:
                state = _read(f"/proc/{pid}/stat").rpartition(b")")[2].split()[:1] if pid.isdigit() else []
                if state in ([], [b"Z"]):
                    return True
                time.sleep(0.1)
            os.kill(int(pid), signal.SIGKILL)
            return False

        expect("a tool that swallows OverBudget ends, and what it runs is ended with it",
               lingered.returncode in (OVER_BUDGET, KILLED) and gone("lingers.pid"), lingered.returncode)
        # Red if a fork did not end with the process that forked it: killed, the tool would leave
        # its worker running under init.
        subprocess.run([sys.executable, "-I", str(lib / "orphans.py")], timeout=hang)
        expect("a held tool's fork ends when the tool is killed", gone("orphans.pid"))
        # Red if SIGTERM ended the tool without its finally blocks: its program would run on.
        ended = subprocess.Popen([sys.executable, "-I", str(lib / "terminated.py")])
        told_pid = lib / "terminated.pid"
        while ended.poll() is None and not (told_pid.exists() and told_pid.read_text()):
            time.sleep(0.02)
        ended.send_signal(signal.SIGTERM)
        ended_rc = ended.wait(timeout=hang)
        expect("a held tool ended by SIGTERM ends the program it waits on", ended_rc == 128 + signal.SIGTERM
               and gone("terminated.pid"), ended_rc)
        # Red if a tool that has heard were sent more: its finally blocks would be cut at what they are in.
        term, look = bytes([signal.SIGTERM]), bytes([tool_memory.LOOK_SIGNAL])
        heard = [tool_memory._unheard(*was) for was in (
            (False, term), (True, look), (False, look), (True, look + LOOKED), (False, term + LOOKED),
            (True, LOOKED + look), (False, LOOKED + term))]
        expect("a signal is unheard from when it comes until the tool says it has looked",
               heard == [True, True, False, False, False, False, True], heard)
        # Red if a signal that comes as the tool enters a wait were seen only once the wait is over.
        try:
            unheard: object = subprocess.run([sys.executable, "-I", str(lib / "unheard.py")], timeout=hang).returncode
        except subprocess.TimeoutExpired:
            unheard = "waited on"
        expect("a held tool told SIGTERM as it enters a wait hears it", gone("unheard.pid")
               and unheard == 128 + signal.SIGTERM, unheard)
        # Red if a stopped tool's forks ran on while its finally blocks waited for them: they grow
        # past its limit until the hard end, and past a grant before it.
        stampede = subprocess.run([sys.executable, "-I", str(lib / "stampede.py")], timeout=hang, capture_output=True)
        ends = (lib / "stampede.ends").read_text() if (lib / "stampede.ends").exists() else "never written"
        expect("a tool stopped past its limit ends what it runs before its finally blocks",
               stampede.returncode == OVER_BUDGET and ends == repr([KILLED] * 3), (stampede.returncode, ends))
        # The machine's share: two tools of 100 MB where 150 may be held run one after the other.
        # Red if hold did not reserve: the second would end long before the first.
        shared = {**os.environ, SHARE_ENV: "150"}
        ledger, release = root / "ledger" / "ledger", root / "release"
        first = subprocess.Popen([sys.executable, "-I", str(lib / "until.py"), str(release)], env=shared)
        # Neither is waited for ever: past that both are let go, and the second has said nothing.
        give_up = threading.Timer(hang, release.touch)
        give_up.start()
        while first.poll() is None and not (ledger.exists() and " until.py" in ledger.read_text()):
            time.sleep(0.02)
        second = subprocess.Popen([sys.executable, "-I", str(lib / "until.py"), str(release)], env=shared,
                                  stderr=subprocess.PIPE, text=True)
        assert second.stderr is not None
        said_waits = second.stderr.readline()
        both_ran = first.poll() is None
        give_up.cancel()
        release.touch()
        ends = (first.wait(), second.wait())
        second.stderr.close()
        expect("a tool waits while the machine's share holds no room for it, saying so",
               both_ran and ends == (0, 0) and "waits for 100 MB of the 150 MB" in said_waits,
               (both_ran, ends, said_waits))
        # Red if a reservation of an ended process counted: this one would wait for ever.
        ledger.write_text("999999999 1 100000 ended.py\n")

        def ends_alone(tool_path: str, env: dict[str, str]) -> object:
            try:
                return subprocess.run([sys.executable, "-I", str(lib / tool_path), str(root)], env=env,
                                      timeout=hang).returncode
            except subprocess.TimeoutExpired:
                return "waited for ever"

        alone = ends_alone("until.py", shared)
        expect("a reservation of a process that has ended holds nothing", alone == 0, alone)
        # Red if a tool run by a held tool reserved again: it would wait for its parent, which
        # waits for it.
        nested = ends_alone("nester.py", shared)
        expect("a tool another held tool runs is inside that one's reservation", nested == 0, nested)
        # Red if a bx run reserved: bx admitted it, and a full ledger here would hold it back.
        ledger.write_text(f"{os.getpid()} {_started(os.getpid())} 100000 busy.py\n")
        admitted = ends_alone("until.py", {**shared, GRANT_ENV: "4096"})
        expect("a bx run, admitted by its grant, reserves nothing here", admitted == 0, admitted)
        ledger.write_text("")
        norow = subprocess.run([sys.executable, "-I", str(lib / "norow.py")], capture_output=True, text=True)
        expect("a tool that holds itself with no table stops on its first run",
               norow.returncode != 0 and "has no table" in norow.stderr, norow.stderr[-300:])
        with tempfile.TemporaryDirectory() as away:
            copy = pathlib.Path(away) / LIB / "grows.py"
            copy.parent.mkdir(parents=True)
            copy.write_text((lib / "grows.py").read_text().replace("while True:", "for _ in range(30):"))
            loose = subprocess.run([sys.executable, "-I", str(copy)], capture_output=True, text=True)
            # Red if hold read a table that is not there: the copy would end 1 with no table.
            expect("a copy of a tool in a tree with no table runs unheld", loose.returncode == 0,
                   (loose.returncode, loose.stderr[-300:]))
        spawn_ok = subprocess.run([sys.executable, "-I", str(lib / "holds.py"), "8", "0.3"])
        expect("a held tool that ends within its budget ends 0", spawn_ok.returncode == 0, spawn_ok.returncode)

        # Red if pool_size did not read the room: a held tool would start every worker it asked for.
        try:
            _HELD.clear()
            free = pool_size(32, 64)
            _HELD.update(limit_mb=_group_kb(os.getpid()) // 1024 + 10 * 64, owner=os.getpid())
            roomy = pool_size(32, 64)
            tight = pool_size(32, 1 << 20)
        finally:
            _HELD.clear()
        expect("a tool that is not held starts the workers it asks for", free == 32, free)
        expect("a held tool starts the workers its room holds", 7 <= roomy <= 10, roomy)
        expect("a held tool with no room for one starts one", tight == 1, tight)
        try:
            _HELD.update(limit_mb=_group_kb(os.getpid()) // 1024 + 10 * 64, owner=os.getpid())
            more = (room_for(32, 64), room_for(32, 1 << 20))
        finally:
            _HELD.clear()
        expect("a held tool has room for no more workers where its room holds none", 7 <= more[0] <= 10
               and more[1] == 0 and room_for(5, 1 << 20) == 5, more)
        # Red if held_room_mb said a room where no budget holds the tool (jobs.limits would bound its
        # memory by 0), or none where one does.
        try:
            _HELD.clear()
            unheld = held_room_mb()
            _HELD.update(limit_mb=_group_kb(os.getpid()) // 1024 + 10 * 64, owner=os.getpid())
            room = held_room_mb()
        finally:
            _HELD.clear()
        expect("a tool that is not held says no room of a budget, a held one its budget less what it holds",
               unheld is None and room is not None and 7 * 64 <= room <= 11 * 64, (unheld, room))
        if sys.platform.startswith("linux"):
            probe = os.fork()
            if probe == 0:
                die_with_parent(os.getppid())
                os._exit(0 if death_signal() == signal.SIGKILL else 1)
            _, probed = os.waitpid(probe, 0)
            expect("a worker that dies with its parent says SIGKILL is its death signal",
                   os.waitstatus_to_exitcode(probed) == 0, probed)

        # What a run holds is never the same twice, and neither is what the machine leaves a pool:
        # neither is this selftest's to say.
        import jobs as wz_jobs  # noqa: PLC0415 -- as `check` imports it

        said: list[str] = []
        with wz_jobs.fixed(2):
            found = check(root, say=said.append)
        expect("check says each selftest it ran", any("grows.py --selftest  (ended 75)" in line for line in said), said)
        want = ("grows.py --selftest: ended 75, stopped by its own budget",
                "fails.py --selftest: failed (ended 3), and no other lane runs it",
                "nohold.py: a tool whose __main__ does not call",
                # Red if a hold written in a string counted, or one after the tool's work.
                "decoy.py: a tool whose __main__ does not call",
                "late.py: a tool whose __main__ does not call",
                "norow.py: a tool with no",
                "untested.py: a tool with no",
                "untested.py: has a --selftest and no",
                "missing.py: names no tool")
        expect("check names each thing wrong and only those", len(found) == len(want)
               and all(any(f.startswith(w) for f in found) for w in want), found)
        expect("a library with no __main__ needs no table", not any(f.startswith("helper.py") for f in found))
        (lib / "holds.py").write_text((lib / "holds.py").read_text().replace("else 8", "else 200"))
        with wz_jobs.fixed(2):
            over = check(root, say=said.append)
        expect("a selftest over its budget is a finding", any(f.startswith("holds.py --selftest: ") for f in over),
               over)
        # Red if a selftest a leg runs is run again here, or one is passed over that no leg runs whole: one
        # of another lane, one whose leg runs more than it, one a comment names.
        (root / "scripts" / "run-ci.sh").write_text(
            "layer_c0() {\n"
            "    _runci_leg holds.selftest --after x -- python3 -I scripts/lib/holds.py --selftest >/dev/null\n"
            "    _runci_leg grows.selftest -- python3 scripts/lib/grows.py --selftest --quick\n"
            "    # _runci_leg norow.selftest -- python3 scripts/lib/norow.py --selftest\n"
            "}\nlayer_c1() {\n    _runci_leg nohold.selftest -- python3 scripts/lib/nohold.py --selftest\n}\n"
            "run_layer C0 layer_c0 || overall=1\nrun_layer C1 layer_c1 || overall=1\n")
        alone: list[str] = []
        with wz_jobs.fixed(2):
            left = check(root, say=alone.append)
        expect("a selftest a leg of the lane runs is not run again, another is", lane_selftests(root) == {"holds.py"}
               and not any("holds.py --selftest" in line for line in alone + left)
               and any("grows.py --selftest" in line for line in alone), (lane_selftests(root), alone, left))
        (root / "scripts" / "run-ci.sh").unlink()
        # Red if a selftest that fails and no lane runs passes, or one is a finding here beside its lane's red.
        apart = root / "apart"
        (apart / LIB).mkdir(parents=True)
        (apart / LIB / "quiet.py").write_text(tool("if sys.argv[1:] == ['--selftest']:\n    sys.exit(3)"))
        (apart / TABLE).write_text(table(("quiet.py", 100, "local"), ("quiet.py --selftest", 100, "local")))
        (apart / RUNCI).write_text("# python3 scripts/lib/quiet.py --selftest\n"
                                   "bash scripts/wz-verify.sh quiet --selftest\n")
        with wz_jobs.fixed(1):
            unsaid = check(apart, say=alone.append)
            (apart / RUNCI).write_text("python3 scripts/lib/quiet.py --selftest || rc=$?\n")
            said_there = check(apart, say=alone.append)
        expect("a selftest that fails is a finding where no lane runs it", len(unsaid) == 1
               and unsaid[0].startswith("quiet.py --selftest: failed (ended 3), and no other lane"), unsaid)
        expect("and is its lane's red where one does", said_there == [], said_there)
        # Red if a landing is refused for a tool it does not change, or passes one it adds with no row.
        budgets_now = read_table(lib / "tool_budgets.toml")
        of_two = table_findings(root, budgets_now, {"norow.py", "holds.py"})
        expect("the findings of a range are those of the tools it changes", len(of_two) >= 1
               and all(f.startswith("norow.py: ") for f in of_two), of_two)
        expect("a tool a range removes leaves its rows as findings", table_findings(root, budgets_now, {"missing.py"})
               == [f"missing.py: names no tool of {LIB}"], table_findings(root, budgets_now, {"missing.py"}))
        expect("a range of no tool has no finding", table_findings(root, budgets_now, set()) == [])
        expect("a range git cannot read is a finding", len(range_findings(root.parent / "no-such-tree", "a..b")) == 1)
        # The commit hook's question, of a repository whose tools are never run.
        repo = root / "staged"
        (repo / LIB).mkdir(parents=True)
        held = tool("print('--selftest')")
        rows = {"a.py": 128, "a.py --selftest": 128, "b.py": 128}

        def git(*words: str) -> None:
            subprocess.run(["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t", "-c",
                            "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *words],
                           check=True, capture_output=True)

        def staged(what: dict[str, str | None], names: dict[str, int]) -> list[str]:
            """The findings of the commit's tree with these files staged over it (None: gone)."""
            git("reset", "-q", "--hard")
            for name, text in {**what, "tool_budgets.toml": table(*((n, m, "local") for n, m in sorted(names.items())))
                               }.items():
                if text is None:
                    (repo / LIB / name).unlink()
                else:
                    (repo / LIB / name).write_text(text)
            git("add", "-A")
            return staged_findings(repo, "HEAD")

        git("init", "-q")
        (repo / LIB / "a.py").write_text(held)
        (repo / LIB / "b.py").write_text(tool("pass"))
        # main's own debt: a tool this commit does not touch, which refuses none of the cases below.
        (repo / LIB / "owed.py").write_text(held)
        (repo / LIB / "tool_budgets.toml").write_text(table(*((n, m, "local") for n, m in sorted(rows.items()))))
        git("add", "-A")
        git("commit", "-q", "-m", "base")
        for what, files, names, want_staged in (
                ("a tool with its rows passes", {"c.py": held}, {**rows, "c.py": 128, "c.py --selftest": 128}, []),
                ("a tool whose --selftest has no row is refused", {"c.py": held}, {**rows, "c.py": 128},
                 ["c.py: has a --selftest and no"]),
                ("a tool with no row is refused", {"c.py": tool("pass")}, rows, ["c.py: a tool with no"]),
                ("a --selftest an old tool gains is refused with no row", {"b.py": held}, rows,
                 ["b.py: has a --selftest and no"]),
                ("a tool that does not hold itself is refused", {"b.py": tool("pass", holds=False)}, rows,
                 ["b.py: a tool whose __main__ does not call"]),
                ("a row taken from a tool that stays is refused", {}, {"a.py": 128, "b.py": 128},
                 ["a.py: has a --selftest and no"]),
                ("a tool that goes leaves its row as a finding", {"b.py": None}, rows, ["b.py: names no tool"]),
                ("a renamed tool leaves its row and has none", {"b.py": None, "d.py": tool("pass")}, rows,
                 ["d.py: a tool with no", "b.py: names no tool"]),
                ("a library with no __main__ needs no row", {"c.py": "X = 1\n"}, rows, [])):
            got_staged = staged(files, names)
            expect(f"staged: {what}", len(got_staged) == len(want_staged)
                   and all(f.startswith(w) for f, w in zip(got_staged, want_staged)), got_staged)
        # Red if the file on disk were read for the staged one, either way.
        staged({"c.py": held}, {**rows, "c.py": 128})
        (repo / LIB / "c.py").write_text("X = 1\n")
        off_disk = staged_findings(repo, "HEAD")
        expect("staged: a tool is read of the index, not the disk", len(off_disk) == 1
               and off_disk[0].startswith("c.py: has a --selftest and no"), off_disk)
        staged({"c.py": held}, {**rows, "c.py": 128, "c.py --selftest": 128})
        (repo / LIB / "tool_budgets.toml").write_text(table(("a.py", 128, "local")))
        expect("staged: the table is read of the index, not the disk", staged_findings(repo, "HEAD") == [])
        git("rm", "-q", "-f", "--cached", f"{LIB}/tool_budgets.toml")
        expect("staged: a table that is no table is one finding", len(staged_findings(repo, "HEAD")) == 1)
        expect("staged: a commit git cannot read is a finding", len(staged_findings(repo, "no-such-rev")) == 1)
        hook = ROOT / ".githooks/pre-commit"
        if hook.is_file():
            expect("the commit hook asks it", "scripts/lib/tool_memory_gate.py --staged " in hook.read_text(encoding="utf-8"))
        expect("a check of a table that is no table is one finding",
               len(check(root.parent / "no-such-tree")) == 1)
        listed = [c for c in census_commands(root) if c[0].endswith("nohold.py")]
        expect("the census lists a script's --check", listed == [(f"{LIB}/nohold.py", ["--check"])], listed)
        os.environ.pop(LEDGER_ENV, None)
        os.environ.update(held_env)

    if failures:
        print(f"tool_memory_gate selftest: {failures} of {cases} cases FAIL")
        return 1
    print(f"tool_memory_gate selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    import argparse  # noqa: PLC0415 -- a held tool imports this module and does not parse with it

    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--range", dest="range_", metavar="A..B", help="the table's findings of the tools A..B changes")
    mode.add_argument("--staged", metavar="REV", help="the table's findings of the tools the index changes from REV")
    mode.add_argument("--measure", action="store_true")
    mode.add_argument("--census", action="store_true")
    parser.add_argument("--all", action="store_true", help="with --check: measure every selftest no leg of the lane runs")
    parser.add_argument("--base", default="origin/main", help="with --check: what a change is from")
    parser.add_argument("--cap-mb", type=int, default=DEFAULT_CAP_MB)
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    parser.add_argument("--out", type=pathlib.Path)
    parser.add_argument("--also", action="append", default=[], metavar="'SCRIPT ARGS'")
    parser.add_argument("--sites", type=int, default=0, metavar="N",
                        help="with --measure: the N source lines holding most of what the tool allocated")
    parser.add_argument("command", nargs="*")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.census:
        return census(args.out, args.cap_mb, args.timeout, args.also)
    if args.measure:
        if not args.command:
            parser.error("--measure takes -- SCRIPT [ARGS...]")
        got = measure(args.command[0], args.command[1:], args.cap_mb, args.timeout, cwd=pathlib.Path.cwd(),
                      out=None, sites=args.sites)
        print(f"tool_memory_gate: {got.peak_kb // 1024} MB own peak, {got.held_kb // 1024} MB held at most, "
              f"{got.forks_kb // 1024} MB with its forks, {got.group_kb // 1024} MB by its group "
              f"(at most: {got.biggest or '-'}), {got.seconds:.1f} s, "
              f"{got.stopped or f'ended {got.rc}'} :: {' '.join(args.command)}", file=sys.stderr)
        return 0 if got.rc == 0 else 1
    if args.command:
        parser.error("--check takes no command")
    if args.staged:
        found = staged_findings(ROOT, args.staged)
    else:
        found = range_findings(ROOT, args.range_) if args.range_ else check(every=args.all, base=args.base)
    for line in found:
        print(f"tool_memory_gate: FAIL {line}")
    if found:
        return 1
    if args.range_ or args.staged:
        print(f"tool_memory_gate: PASS -- each tool {args.range_ or 'this commit'} changes has its budget and holds itself to it")
        return 0
    print(f"tool_memory_gate: PASS -- every tool of {LIB} has its budget in {TABLE} and holds itself to it")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
