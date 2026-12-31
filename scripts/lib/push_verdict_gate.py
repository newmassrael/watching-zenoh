#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the pre-push hook's exit status says its verdict and nothing else.

The landing queue's integrator judges a candidate by that status (bx RFC 0024, 4.5): 0 it passes, 1
it breaks a gate, 2 or more it was not judged. A candidate that breaks a gate is narrowed to the item
that does, and one that was not judged is judged again as it stands. The hook ended in the number of
gates that refused until 2026-12-11, so a candidate two gates refused was "not judged" and held the
queue for an hour. scripts/lib/push-verdict.sh is where the status is made now.

The queue's push waits for the hook's pipe and runs the hook again when it loses a race. So a gate's
program runs by `_prepush_judged`, which hands it no pipe of the hook, those of seconds are started
together and each read where its gate stands (`_prepush_start`), a line the hook passed before is
not judged again in the integrator's clone, and the same tree starts no long check twice.

The compile of what a landing changes is the hook's last gate and its longest, so bx.toml has the integrator
start it beside the hook (`[land.ahead]`, bx RFC 0024, 4.5j): the units the two ask for run once, by their
keys. Two commands that ask for other builds, or for the same with another flag, would each compile
its own, and nothing would say so but the time. With no such table the hook compiles them alone.

  python3 scripts/lib/push_verdict_gate.py --check     the hook ends in 0, in 1, or by
                                    `_prepush_settle` of push-verdict.sh, which it sources; it runs
                                    its programs by `_prepush_judged`, and starts none beside the
                                    others that no gate after it judges; and bash parses both, whose
                                    error ends a script in 2; and the command bx.toml has the
                                    integrator start beside the hook (`[land.ahead]`) is the hook's own
                                    compile of what a landing changes, word for word
  python3 scripts/lib/push_verdict_gate.py --selftest  push-verdict.sh's functions in bash, each
                                    way a gate can end, the rule of --check, and the hook itself in
                                    a repository of its own, whose gates say that they ran

Exit codes: 0 the hook holds; 1 a finding; 2 usage, or the hook cannot be read.
"""

from __future__ import annotations

import json
import os
import re
import select
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from lane_graph import TomlError, read_toml  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
HOOK = ".githooks/pre-push"
BX = "bx.toml"
VERDICT = "scripts/lib/push-verdict.sh"
EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
#: An `exit` in command position and the word it takes.
EXIT = re.compile(r"(?:^\s*|[;&|({]\s*|\b(?:then|else|do)\s+)exit\b[ \t]*(?P<status>[^\s;&|)}]*)")
SOURCES = re.compile(r"^\s*(?:source|\.)\s[^\n;]*" + re.escape(VERDICT) + r"\"?\s*$", re.M)
DEFINES = re.compile(r"^\s*(?:function\s+)?_prepush_(?:judged|start|end|named|kept|times|refuse|settle|passed_before)\s*\(\)", re.M)
#: A program in command position, which then holds the hook's own pipe.
HOLDS = re.compile(r"(?:^\s*|[;&|({]\s*|\b(?:if|elif|while|until|then|else|do)\s+)(?:!\s+)?"
                   r"(?P<program>python3|bash|bx|cargo|mnemosyne-cli)\s")
MESSAGE = re.compile(r"^\s*(?:#|echo\b|printf\b)")


def findings(text: str) -> list[str]:
    """What of the hook's `text` ends it in a status push-verdict.sh does not make, or hands a program
    the pipe the push waits for."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if MESSAGE.match(line):
            continue
        out += [f"{HOOK}:{n}: ends the hook in `{m['status']}`; end it in 0 or 1, or record the gate "
                "(`_prepush_refuse`) and settle (`_prepush_settle`)"
                for m in EXIT.finditer(line) if m["status"] not in ("0", "1")]
        out += [f"{HOOK}:{n}: runs `{m['program']}` with the hook's own pipe, which the push waits for as "
                "long as any process the program leaves holds it; run it by `_prepush_judged`"
                for m in HOLDS.finditer(line)]
    if not SOURCES.search(text):
        out.append(f"{HOOK}: does not source {VERDICT}")
    if DEFINES.search(text):
        out.append(f"{HOOK}: defines a function of {VERDICT} again")
    return out


#: The hook's compile of what a landing changes: the words `_prepush_judged` runs, over lines a backslash joins.
COMPILES = re.compile(r"_prepush_judged[ \t]+((?:[^;\n\\]|\\\n)*land_compiles\.py(?:[^;\n\\]|\\\n)*)")
#: The range the hook judges, and what bx writes in its place.
RANGE = {"${main_base}": "{base}", "${main_sha}": "{tip}"}


def unlike_ahead(hook: str, bx: str) -> list[str]:
    """What `[land.ahead]` of bx.toml's text runs that the hook's text does not, or the other way."""
    ahead = (read_toml(bx).get("land") or {}).get("ahead")
    if ahead is None:
        return []
    calls = [shlex.split(words.replace("\\\n", " ")) for words in COMPILES.findall(hook)]
    if len(calls) != 1:
        return [f"{HOOK}: compiles what a landing changes by {len(calls)} commands, and [land.ahead] of {BX} is one"]
    own = calls[0]
    for ours, theirs in RANGE.items():
        own = [word.replace(ours, theirs) for word in own]
    if ahead.get("command") == own:
        return []
    return [f"{BX}: [land.ahead] runs {ahead.get('command')!r}, and {HOOK} runs {own!r}: the two compile what a "
            "landing changes apart; make them one command"]


#: A call of the two that run a gate's command, and its words over lines a backslash joins.
RUNS = re.compile(r"^(?!\s*#).*?_prepush_(?P<how>start|judged)[ \t]+(?P<words>(?:[^;\n\\]|\\\n)*)", re.M)


def unread_starts(hook: str) -> list[str]:
    """The commands the hook's text starts that no later one it judges is, whatever revisions the two name: each would
    run for nobody, and its text would stand for a gate the hook no longer asks."""
    judged: list[tuple[int, list[str]]] = []
    started: list[tuple[int, list[str]]] = []
    for m in RUNS.finditer(hook):
        words = ["$" if "$" in word else word for word in shlex.split(m["words"].replace("\\\n", " "))]
        (started if m["how"] == "start" else judged).append((m.start(), words))
    return [f"{HOOK}: starts `{' '.join(words)}`, which no gate after it judges by `_prepush_judged`"
            for at, words in started if not any(late > at and other == words for late, other in judged)]


def unparsed(path: Path) -> list[str]:
    """What bash says of the script at `path` where it does not parse."""
    done = subprocess.run(["bash", "-n", str(path)], capture_output=True, text=True, check=False)
    return [f"bash does not parse it: {done.stderr.strip()}"] if done.returncode else []


def check(root: Path) -> int:
    try:
        text = (root / HOOK).read_text(encoding="utf-8")
        found = findings(text) + unread_starts(text) + [f"{rel}: {why}" for rel in (HOOK, VERDICT) for why in unparsed(root / rel)]
        found += unlike_ahead(text, (root / BX).read_text(encoding="utf-8"))
    except (OSError, ValueError, TomlError) as err:
        print(f"push-verdict gate: {HOOK} or {BX} cannot be judged: {err}", file=sys.stderr)
        return EXIT_USAGE
    for line in found:
        print(f"push-verdict gate: {line}", file=sys.stderr)
    print(f"push-verdict gate: {'FAIL' if found else 'ok'} -- {len(found)} finding(s)")
    return EXIT_FAIL if found else EXIT_OK


#: A gate of a hook, whose command ends in the status it is given.
GATE = 'gate() { if ! _prepush_judged bash -c "exit $1"; then _prepush_refuse; fi; }\n'

#: What a hook runs after it sources push-verdict.sh, and the status it must end in.
HOOKS: tuple[tuple[str, int, str], ...] = (
    ("a hook whose gates pass goes on", 0, "gate 0; gate 0; _prepush_settle"),
    ("one refusal is 1", 1, "gate 1; _prepush_settle"),
    # Red when the status counts the refusals.
    ("two refusals are 1", 1, "gate 1; gate 1; _prepush_settle"),
    ("two hundred refusals are 1", 1, "for _ in {1..200}; do _prepush_refuse; done; _prepush_settle"),
    # Red when a gate that could not read its input returns the candidate.
    ("a gate that could not read its input is 2", 2, "gate 2; _prepush_settle"),
    ("a command the machine lacks is 2", 2,
     "if ! _prepush_judged no-such-command-here; then _prepush_refuse; fi; _prepush_settle"),
    ("a command a signal ended is 2", 2, "gate 137; _prepush_settle"),
    ("three gates that could not judge are 2", 2, "gate 2; gate 127; gate 2; _prepush_settle"),
    ("a candidate's own sources that do not build are a refusal", 1, "gate 101; _prepush_settle"),
    # Red when what one gate could not read hides what another refused.
    ("a refusal beside gates that could not judge is 1", 1, "gate 2; gate 1; gate 2; _prepush_settle"),
    ("the status a refusal names outranks the one kept", 2, "gate 0; _prepush_refuse 2; _prepush_settle"),
    # Red when a refusal no command made takes the status of an earlier gate's.
    ("a refusal after a gate that could not judge is its own", 1, "gate 2; _prepush_refuse; _prepush_settle"),
)


#: The form bx gives the lines its hook passed before (bx RFC 0024, 4.6a).
PASSED = "bx-land-pre-push-verdict 1"
PASSED_VAR = "BX_LAND_PRE_PUSH_VERDICT"
#: The hook's gates whose answer a push cannot take back.
PUBLIC = frozenset({"wz_nda_scan", "wz_home_path_scan", "wz_home_path_range", "wz_ident_gate_range"})
QUEUE_IDENT = "wz_queue_log_identity_gate"
#: The gate that takes minutes: the compile of what the landing changes.
BUILDS = "land_compiles.py"
#: What the hook runs as it stands, the long check whose passes are kept and the module it reads git
#: through; every other script it names is one that says it ran.
REAL = ("push-verdict.sh", "bash-floor.sh", "push-refs.sh", "validate_once.py", "git_tree.py", "tool_memory.py")
LONG = "mnemosyne-cli"
NAMED = re.compile(r"scripts/lib/([\w-]+\.(?:sh|py))")
JUDGED = re.compile(r"_prepush_judged (?:python3 -I(?: -B)? scripts/lib/(\w+\.py)|bash scripts/wz-verify\.sh (\w+)"
                    r"|(wz_\w+))")
SAYS_PY = ("import os, sys\nname = os.path.basename(__file__)\n"
           "print(name, file=open(os.environ['WZ_HOOK_LOG'], 'a'))\n"
           "sys.exit(name == os.environ.get('WZ_HOOK_REFUSES'))\n")
SAYS_SH = 'echo "{0}" >>"$WZ_HOOK_LOG"; [[ "{0}" != "${{WZ_HOOK_REFUSES:-}}" ]]'


class HookRepo:
    """The hook in a repository of its own, an integrator's clone with a commit for main on its tip."""

    def __init__(self, home: Path) -> None:
        self.home, self.root, self.log, self.bin = home, home / "r", home / "log", home / "bin"
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("GIT_", "MN_", "MNEMOSYNE")) and k not in (PASSED_VAR, "BASH_ENV", "ENV")}
        self.env.update(HOME=str(home), WZ_HOOK_LOG=str(self.log), WZ_VALIDATE_CACHE=str(home / "kept"),
                        PATH=f"{self.bin}{os.pathsep}{os.environ['PATH']}", GIT_CONFIG_GLOBAL=os.devnull,
                        GIT_CONFIG_NOSYSTEM="1", **{f"GIT_{who}_{what}": f"hook{at}" for who in ("AUTHOR", "COMMITTER")
                                                    for what, at in (("NAME", ""), ("EMAIL", "@example.invalid"))})
        hook = (ROOT / HOOK).read_text(encoding="utf-8")
        found = [next(filter(None, names)) for names in JUDGED.findall(hook)]
        #: Every gate a push to main starts, as it names itself.
        self.every = {LONG if name == "validate_once.py" else name for name in found}
        functions = "".join(f"{f}() {{ {SAYS_SH.format(f)}; }}\n"
                            for f in sorted({f for f in found if f.startswith("wz_")} | {QUEUE_IDENT}))
        lib = self.root / "scripts/lib"
        lib.mkdir(parents=True)
        self.bin.mkdir()
        for name in {*NAMED.findall(hook), *REAL}:
            if name in REAL:
                shutil.copyfile(ROOT / "scripts/lib" / name, lib / name)
            else:
                (lib / name).write_text(SAYS_PY if name.endswith(".py") else functions, encoding="utf-8")
        self.put("scripts/wz-verify.sh", SAYS_SH.format("$1") + "\n")
        self.put(HOOK, hook)
        self.put(".gitignore", "__pycache__/\n")
        self.put("mnemosyne.toml", "[workspace]\n")
        self.put("docs/.atomic/workspace.atomic.json", "{}\n")
        (self.bin / LONG).write_text(f"#!/usr/bin/env bash\n{SAYS_SH.format(LONG)} && echo 'T1 orphan total=0'\n",
                                     encoding="utf-8")
        (self.bin / LONG).chmod(0o755)
        self.git("init", "-q", "-b", "main")
        self.git("config", "wz.land-integrator", "true")
        self.base = self.commit()
        self.git("update-ref", "refs/remotes/origin/main", self.base)
        self.put("change", "1\n")
        self.tip = self.commit()

    def put(self, rel: str, text: str) -> None:
        (self.root / rel).parent.mkdir(parents=True, exist_ok=True)
        (self.root / rel).write_text(text, encoding="utf-8")

    def git(self, *args: str) -> str:
        return subprocess.run(["git", *args], cwd=self.root, env=self.env, capture_output=True, text=True,
                              check=True).stdout.strip()

    def commit(self) -> str:
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "a commit")
        return self.git("rev-parse", "HEAD")

    def line(self, name: str = "HEAD", ref: str = "refs/heads/main") -> str:
        return f"{name} {self.tip} {ref} {self.base}"

    def passed(self, *lines: str, form: str = PASSED) -> str:
        """A file of lines the hook passed before, as the queue writes it."""
        path = self.home / "passed"
        path.write_text("".join(f"{x}\n" for x in (form, *lines)), encoding="utf-8")
        return str(path)

    def push(self, *lines: str, passed: str = "", refuses: str = "") -> tuple[int, set[str], str]:
        """The hook's status over a push of `lines`, the gates it started and what it said."""
        self.log.write_text("", encoding="utf-8")
        env = dict(self.env, WZ_HOOK_REFUSES=refuses, **({PASSED_VAR: passed} if passed else {}))
        done = subprocess.run(["bash", HOOK, "origin", "url"], cwd=self.root, env=env, capture_output=True,
                              input="".join(f"{x}\n" for x in lines), text=True, check=False)
        return done.returncode, set(self.log.read_text(encoding="utf-8").split()), done.stdout + done.stderr


def hook_cases(expect) -> None:
    """The hook run whole: what a line it passed before skips, and what the same tree starts again."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = HookRepo(Path(tmp))
        line, every = repo.line(), repo.every
        expect("the hook's gates are found in its text", PUBLIC < every and LONG in every and len(every) > 12, every)

        def ran(name: str, want: set[str] | frozenset[str], got: tuple[int, set[str], str]) -> None:
            # The long check's pass is kept from the first run on, so it says nothing of which gates ran.
            expect(name, got[0] == 0 and got[1] - {LONG} == want - {LONG}, (got[0], sorted(got[1] ^ want), got[2]))

        # Red when a gate that records its refusal keeps another from saying its own, or a candidate a gate of
        # seconds refuses waits for the compile.
        def refused(gate: str) -> None:
            code, started, said = repo.push(line, refuses=gate)
            expect(f"a push {gate} refuses still runs every other gate of seconds, and compiles nothing", code == 1
                   and started | {LONG} == every - {BUILDS} and "1 gate(s) above refused this push" in said
                   and "[gate 1p] a gate above did not pass this push" in said, (code, sorted(started ^ every), said))

        # First, while no pass of the long check is kept.
        refused(LONG)
        first = repo.push(line)
        expect("a push to main runs every gate", first[0] == 0 and first[1] == every,
               (first[0], sorted(first[1] ^ every), first[2]))
        refused("neutral_basis_gate.py")
        order = repo.push(line) and repo.log.read_text(encoding="utf-8").split()
        # Red when a command is started in other words than its gate asks: it runs again there, after the rest.
        expect("each gate's command runs once", len(order) == len(set(order)), order)
        said = repo.push(line, refuses="neutral_basis_gate.py")[2]
        expect("a push that starts its gates together says how long it took, refused or not",
               [text.count("pre-push: the hook took ") for text in (first[2], said)] == [1, 1], (first[2], said))
        expect("what the landing changes is compiled once, after every other gate", order[-1:] == [BUILDS] and order.count(BUILDS) == 1, order)
        code, _, said = repo.push(line, refuses=BUILDS)
        expect("a build that fails refuses the push", code == 1 and "[gate 1p] a package the landing changes" in said, (code, said))
        expect("and how long the landing waited for it is said", re.search(r"\[gate 1p\] the landing waited \d+ s for its builds", said), said)

        # Red when a tree's own long check is run again for the same tree.
        again = repo.push(line)
        ran("the same push runs every gate again", every, again)
        expect("the same tree starts no long check again", LONG not in again[1], again[2])

        # Red when a line passed before is judged again, or is told by the name the pusher chose.
        ran("a line passed before runs the public gates and no other", PUBLIC,
            repo.push(line, passed=repo.passed(line)))
        ran("a line is told by its last three fields", PUBLIC,
            repo.push(line, passed=repo.passed(repo.line("refs/heads/elsewhere"))))
        ran("a queue ref beside it is graded by its own public gates", PUBLIC | {QUEUE_IDENT},
            repo.push(repo.line("log", "refs/bx-land/main/log"), line, passed=repo.passed(line)))
        # Red when one of the three is not compared, or the file's form is not read.
        local, other = "HEAD", "1" * 40
        for what, said in (("local object", f"{local} {other} refs/heads/main {repo.base}"),
                           ("remote ref", f"{local} {repo.tip} refs/heads/maim {repo.base}"),
                           ("remote object", f"{local} {repo.tip} refs/heads/main {other}")):
            ran(f"another {what} is judged whole", every, repo.push(line, passed=repo.passed(said)))
        ran("a file of another form is not believed", every,
            repo.push(line, passed=repo.passed(line, form=PASSED.replace("1", "2"))))
        ran("a file with no form is not believed", every, repo.push(line, passed=repo.passed(form=line)))
        ran("a file that is not there says nothing", every, repo.push(line, passed=str(repo.home / "none")))
        ran("a branch pushed beside the line is judged", every,
            repo.push(line, repo.line("b", "refs/heads/b"), passed=repo.passed(line)))
        # Red when a line passed before is let past what a push cannot take back.
        for gate in sorted(PUBLIC):
            code, _, said = repo.push(line, passed=repo.passed(line), refuses=gate)
            expect(f"a line passed before is still refused by {gate}", code == 1, (code, said))

        repo.tip = repo.commit()
        got = repo.push(repo.line())
        expect("another commit of the same tree starts no long check", got[0] == 0 and LONG not in got[1], got)
        repo.put("change", "2\n")
        repo.tip = repo.commit()
        got = repo.push(repo.line())
        expect("CONTROL: another tree starts it", got[0] == 0 and LONG in got[1], got)

        # Red when a clone that is not the integrator's has the names read.
        line = repo.line()
        repo.git("config", "wz.land-integrator", "false")
        code, _, said = repo.push(line, passed=repo.passed(line))
        expect("another clone's push to main is refused with the line named",
               code == 1 and "[gate 0p]" in said and "passed main" not in said, (code, said))
        branch = repo.line("b", "refs/heads/b")
        got = repo.push(branch, passed=repo.passed(branch))
        expect("and its push of a branch is judged with the line named",
               got[0] == 0 and "merge_keeps_parents_gate.py" in got[1], got)


def left_running(home: Path) -> str:
    """"" when a hook ends for who reads its pipe while a process its gate left still runs."""
    gate = home / "gate"
    os.mkfifo(gate)
    body = 'source "$1"; _prepush_judged bash -c "cat \'$2\' & echo said"'
    try:
        done = subprocess.run(["bash", "-c", body, "hook", str(ROOT / VERDICT), str(gate)], capture_output=True,
                              text=True, check=False, timeout=30)
        return "" if (done.returncode, done.stderr) == (0, "said\n") else str(done)
    except subprocess.TimeoutExpired:
        return "its pipe was still held after 30 s"
    finally:
        # The process waits for a writer: this ends it.
        gate.open("w").close()


#: Two commands, each of which ends once the other has begun: run one after the other, neither would.
MEET = ('meet() { : >"$at/$1"; until [[ -e "$at/$2" ]]; do sleep 0.02; done; echo "$1 met $2"; return "$3"; }\n'
        '_prepush_start meet one two 0; _prepush_start meet two one "$2"\n'
        '_prepush_judged meet one two 0; _prepush_judged meet two one "$2" || _prepush_refuse\n_prepush_settle\n')


def started_cases(expect, home: Path) -> None:
    """What `_prepush_start` runs: beside the others, read by its words, and ended with a hook that never read it."""

    def hook(body: str, *args: str, **kwargs) -> tuple[int, str]:
        done = subprocess.run(["bash", "-c", f'set -euo pipefail\nsource "$1"\n{body}\nexit 0', "hook", str(ROOT / VERDICT), *args],
                              capture_output=True, text=True, check=False, timeout=60, **kwargs)
        return done.returncode, done.stderr

    def left() -> list[str]:
        return sorted(p.name for p in kept.iterdir())

    kept = home / "tmp"
    kept.mkdir()
    env = {**os.environ, "TMPDIR": str(kept)}
    for status, want in (("0", 0), ("1", 1), ("2", 2)):
        at = home / f"meet{status}"
        at.mkdir()
        try:
            got = hook(f"at={shlex.quote(str(at))}\n{MEET}", status, env=env)
        except subprocess.TimeoutExpired:
            got = (-1, "neither ended in 60 s")
        expect(f"commands started run side by side, and one that ends in {status} is judged by it, in its gate's place",
               got[0] == want and got[1].startswith("one met two\ntwo met one\n"), got)
    expect("and their files are gone", left() == [], left())
    got = hook("_prepush_start bash -c 'echo a'; _prepush_judged bash -c 'echo b'; _prepush_judged bash -c 'echo a'", env=env)
    expect("a command is told by its words, and one not started runs where it is judged", got == (0, "b\na\n"), got)
    got = hook("say() { echo said; }; _prepush_start say; _prepush_judged say; _prepush_judged say", env=env)
    expect("a command judged twice runs twice", got == (0, "said\nsaid\n"), got)
    got = hook("prepush_count=1; prepush_words=(x); prepush_pids=(''); prepush_took=('3 a.py' '0 b.py' '12 c d'); _prepush_times", env=env)
    expect("the gates of a second or more are said, longest first",
           got[0] == 0 and got[1].endswith(" s, its gates side by side: c d 12 s, a.py 3 s\n"), got)
    got = hook("prepush_took=('3 a.py'); _prepush_times", env=env)
    expect("a hook that started none says no times", got == (0, ""), got)
    got = hook("name() { _prepush_kept 1 \"$@\"; }; name python3 -I -B scripts/lib/a.py --check; "
               "name bash scripts/wz-verify.sh b_gate --check; name wz_c x; printf '%s,' \"${prepush_took[@]}\" >&2", env=env)
    expect("a gate is said by its program", got == (0, "1 a.py,1 b_gate,1 wz_c,"), got)
    # Red when a hook that ends at an earlier gate leaves the others running, or what they started. The end of the pipe
    # is each process that holds it gone.
    reads, writes = os.pipe()
    try:
        got = hook("_prepush_start bash -c 'sleep 600 & sleep 600'; _prepush_refuse 1; _prepush_settle", env=env, pass_fds=(writes,))
        os.close(writes)
        writes = -1
        ended = bool(select.select([reads], [], [], 30)[0]) and os.read(reads, 1) == b""
    finally:
        os.close(reads)
        if writes >= 0:
            os.close(writes)
    expect("a hook that ends before it judged a command ends it, and what it started",
           got[0] == 1 and ended and left() == [], (got, ended, left()))


def tree_scan_cases(expect) -> None:
    """`wz_home_path_scan` over a tree of its own, whose home is named by nothing outside it."""
    with tempfile.TemporaryDirectory() as tmp:
        root, home = Path(tmp) / "r", "/fixture-home/someone"
        (root / "docs/.atomic/ledger").mkdir(parents=True)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k not in ("BASH_ENV", "ENV")}
        env.update(HOME=home, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")

        def scan(**files: str) -> tuple[int, str]:
            for name, text in files.items():
                (root / name.replace("__", "/")).write_text(text, encoding="utf-8")
            subprocess.run(["git", "add", "-A"], cwd=root, env=env, check=True)
            done = subprocess.run(["bash", "-c", 'set -euo pipefail\nsource "$1"\nwz_home_path_scan "$2"', "scan",
                                   str(ROOT / "scripts/lib/home-path-scan.sh"), str(root)],
                                  capture_output=True, text=True, env=env, check=False)
            return done.returncode, done.stdout + done.stderr

        subprocess.run(["git", "init", "-q", str(root)], env=env, check=True)
        expect("a tree that tracks no file is not judged", scan()[0] == 2)
        got = scan(a="plain\n", docs__x="/fixture-home/other\n")
        expect("a tree that names no home of this machine passes", got[0] == 0 and "0 outside" in got[1], got)
        store = "docs__.atomic__workspace.atomic.json"
        got = scan(**{store: f"{home}/a {home}/b\n" * 60, "docs__.atomic__ledger__1.json": f"{home}\n" * 9})
        expect("the ledger's lines are counted over its files, each once, up to its ceiling",
               got[0] == 0 and "69 line(s) inside it" in got[1], got)
        got = scan(docs__x=f"one\n\0 {home}/x\n")
        # Red when a file is read as binary and its line not counted, or the line is not said.
        expect("a line of any other file is refused, and named", got[0] == 1 and "docs/x:2" in got[1], got)
        got = scan(**{"docs__x": "", "docs__.atomic__ledger__1.json": f"{home}\n" * 10})
        expect("the ledger past its ceiling is refused", got[0] == 1 and "70 line(s), ceiling 69" in got[1], got)
        (root / ".git/index").write_bytes(b"no index")
        done = subprocess.run(["bash", "-c", 'source "$1"; wz_home_path_scan "$2"', "scan",
                               str(ROOT / "scripts/lib/home-path-scan.sh"), str(root)],
                              capture_output=True, text=True, env=env, check=False)
        expect("a tree git cannot read is not judged", done.returncode == 2, done.stderr)


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    for name, want, body in HOOKS:
        done = subprocess.run(["bash", "-c", f'set -euo pipefail\nsource "$1"\n{GATE}{body}\nexit 0', "hook",
                               str(ROOT / VERDICT)], capture_output=True, text=True, check=False)
        expect(name, done.returncode == want, (done.returncode, done.stderr))
    said = subprocess.run(["bash", "-c", f'source "$1"\n{GATE}gate 1; gate 1; gate 2; _prepush_settle', "hook",
                           str(ROOT / VERDICT)], capture_output=True, text=True, check=False).stderr
    expect("the settle says how many refused and how many could not judge",
           "2 gate(s) above refused" in said and "1 gate(s) above could not judge" in said, said)
    said = subprocess.run(["bash", "-c", 'source "$1"\nn() { return 2; }\nr() { return 1; }\n_prepush_judged n || _prepush_refuse\n'
                           '_prepush_judged true\n_prepush_refuse 2\n_prepush_judged r x || _prepush_refuse\n'
                           '_prepush_judged bash -c "exit 1" || _prepush_refuse\n_prepush_settle', "hook",
                           str(ROOT / VERDICT)], capture_output=True, text=True, check=False).stderr
    expect("the last lines name each gate that could not judge and each that refused",
           said.splitlines()[-2:] == ["pre-push: could not judge: n, the gate at line 6", "pre-push: refused by: r, bash"], said)

    good = f'source "$(dirname "$0")/../{VERDICT}"\nif x; then\n    exit 1\nfi\nexit 0\n'
    expect("a hook that ends in 0 or 1 holds", findings(good) == [], findings(good))
    for name, text, words in (
        ("a count", good + 'exit "$(( refused > 125 ? 125 : refused ))"\n', "ends the hook in"),
        ("a status of its own", good + "x || exit 2\n", "ends the hook in `2`"),
        ("the last command's status", good + "exit\n", "ends the hook in ``"),
        ("no source of the verdict", "exit 0\n", "does not source"),
        ("a settle of its own", good + "_prepush_settle() {\n    :\n}\n", "again"),
        ("a program that holds its pipe", good + "if ! python3 x.py; then\n    :\nfi\n", "hook's own pipe"),
        ("a script that holds its pipe", good + "if x; then\n    :\nelif ! bash x.sh; then\n    :\nfi\n",
         "hook's own pipe"),
    ):
        found = findings(text)
        expect(f"a hook with {name} is refused", len(found) == 1 and words in found[0], found)
    held = good + "if ! _prepush_judged python3 x.py; then\n    :\nfi\n"
    expect("CONTROL: a program run by `_prepush_judged` holds no pipe", findings(held) == [], findings(held))
    quoted = good + "# it ended in exit 3\necho 'the hook would exit 3'\n"
    expect("CONTROL: a status a comment or a message names is not the hook's", findings(quoted) == [],
           findings(quoted))
    # The command beside the hook, against the hook as it stands. Red if a word of either is not compared.
    hook = (ROOT / HOOK).read_text(encoding="utf-8")
    words = ["python3", "-I", "-B", "scripts/lib/land_compiles.py", "--ahead", "{base}", "{tip}"]

    def ahead(command: list[str]) -> str:
        return f"[land]\nremote = 'origin'\n[land.ahead]\ncommand = {json.dumps(command)}\n"

    expect("CONTROL: the hook's own compile runs beside it", unlike_ahead(hook, ahead(words)) == [], unlike_ahead(hook, ahead(words)))
    expect("CONTROL: no command beside the hook is none to compare", unlike_ahead(hook, "[land]\nremote = 'origin'\n") == [])
    for name, other in (("one word less", [w for w in words if w != "-B"]), ("another range", [*words[:-1], "{base}"]),
                        ("a flag of its own", [*words, "--selftest"]), ("no command", [])):
        found = unlike_ahead(hook, ahead(other))
        expect(f"a command beside the hook with {name} is refused", len(found) == 1 and "apart" in found[0], found)
    for name, text in (("moved", hook.replace("land_compiles.py --ahead", "land_compiles.py -x --ahead")),
                       ("gone from the hook", hook.replace("land_compiles.py", "x.py")),
                       ("asked twice by the hook", hook + "_prepush_judged python3 scripts/lib/land_compiles.py --ahead\n")):
        expect(f"a compile {name} is refused", len(unlike_ahead(text, ahead(words))) == 1, unlike_ahead(text, ahead(words)))
    # Red if a gate taken out of the hook leaves its command started, or one is started in words its gate does not judge.
    expect("CONTROL: the hook starts what its gates judge", unread_starts(hook) == [] and hook.count("    _prepush_start ") > 10, unread_starts(hook))
    pair = '_prepush_start x --range "${main_base}..${main_sha}"\nif ! _prepush_judged x --range "${a}..${sha}"; then\n    :\nfi\n'
    expect("CONTROL: a gate may name the same revisions in other words", unread_starts(pair) == [], unread_starts(pair))
    for name, text in (("no gate judges", pair.replace("_prepush_judged x", "_prepush_judged y")),
                       ("its gate judges with another flag", pair.replace("_prepush_judged x", "_prepush_judged x --check")),
                       ("a gate before it judges", "\n".join([*pair.splitlines()[1:], pair.splitlines()[0]]))):
        expect(f"a command started that {name} is refused", len(unread_starts(text)) == 1, unread_starts(text))
    with tempfile.TemporaryDirectory() as tmp:
        started_cases(expect, Path(tmp))
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / "hook"
        script.write_text("if x; then\n", encoding="utf-8")
        broken = unparsed(script)
        script.write_text(good, encoding="utf-8")
        expect("a hook bash does not parse is refused, and one it parses is not",
               len(broken) == 1 and unparsed(script) == [], broken)
        why = left_running(Path(tmp))
        expect("a process a gate leaves running does not hold the hook's pipe", why == "", why)
    hook_cases(expect)
    tree_scan_cases(expect)
    print(f"push-verdict selftest: {f'FAIL ({len(failures)})' if failures else 'OK'}")
    return EXIT_FAIL if failures else EXIT_OK


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(ROOT)
    print("usage: push_verdict_gate.py --check | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
