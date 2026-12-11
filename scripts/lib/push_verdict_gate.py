#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the pre-push hook's exit status says its verdict and nothing else.

The landing queue's integrator judges a candidate by that status (bx RFC 0024, 4.5): 0 it passes, 1
it breaks a gate, 2 or more it was not judged. A candidate that breaks a gate is narrowed to the item
that does, and one that was not judged is judged again as it stands. The hook ended in the number of
gates that refused until 2026-12-11, so a candidate two gates refused was "not judged" and held the
queue for an hour. scripts/lib/push-verdict.sh is where the status is made now.

  python3 scripts/lib/push_verdict_gate.py --check     the hook ends in 0, in 1, or by
                                    `_prepush_settle` of push-verdict.sh, which it sources; and bash
                                    parses both, whose error ends a script in 2
  python3 scripts/lib/push_verdict_gate.py --selftest  push-verdict.sh's functions in bash, each
                                    way a gate can end, and the rule of --check

Exit codes: 0 the hook holds; 1 a finding; 2 usage, or the hook cannot be read.
"""

from __future__ import annotations

import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HOOK = ".githooks/pre-push"
VERDICT = "scripts/lib/push-verdict.sh"
EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
#: An `exit` in command position and the word it takes.
EXIT = re.compile(r"(?:^\s*|[;&|({]\s*|\b(?:then|else|do)\s+)exit\b[ \t]*(?P<status>[^\s;&|)}]*)")
SOURCES = re.compile(r"^\s*(?:source|\.)\s[^\n;]*" + re.escape(VERDICT) + r"\"?\s*$", re.M)
DEFINES = re.compile(r"^\s*(?:function\s+)?_prepush_(?:judged|refuse|settle)\s*\(\)", re.M)
MESSAGE = re.compile(r"^\s*(?:#|echo\b|printf\b)")


def findings(text: str) -> list[str]:
    """What of the hook's `text` ends it in a status push-verdict.sh does not make."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if MESSAGE.match(line):
            continue
        out += [f"{HOOK}:{n}: ends the hook in `{m['status']}`; end it in 0 or 1, or record the gate "
                "(`_prepush_refuse`) and settle (`_prepush_settle`)"
                for m in EXIT.finditer(line) if m["status"] not in ("0", "1")]
    if not SOURCES.search(text):
        out.append(f"{HOOK}: does not source {VERDICT}")
    if DEFINES.search(text):
        out.append(f"{HOOK}: defines a function of {VERDICT} again")
    return out


def unparsed(path: Path) -> list[str]:
    """What bash says of the script at `path` where it does not parse."""
    done = subprocess.run(["bash", "-n", str(path)], capture_output=True, text=True, check=False)
    return [f"bash does not parse it: {done.stderr.strip()}"] if done.returncode else []


def check(root: Path) -> int:
    try:
        text = (root / HOOK).read_text(encoding="utf-8")
        found = findings(text) + [f"{rel}: {why}" for rel in (HOOK, VERDICT) for why in unparsed(root / rel)]
    except (OSError, UnicodeDecodeError) as err:
        print(f"push-verdict gate: {HOOK} cannot be judged: {err}", file=sys.stderr)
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

    good = f'source "$(dirname "$0")/../{VERDICT}"\nif x; then\n    exit 1\nfi\nexit 0\n'
    expect("a hook that ends in 0 or 1 holds", findings(good) == [], findings(good))
    for name, text, words in (
        ("a count", good + 'exit "$(( refused > 125 ? 125 : refused ))"\n', "ends the hook in"),
        ("a status of its own", good + "x || exit 2\n", "ends the hook in `2`"),
        ("the last command's status", good + "exit\n", "ends the hook in ``"),
        ("no source of the verdict", "exit 0\n", "does not source"),
        ("a settle of its own", good + "_prepush_settle() {\n    :\n}\n", "again"),
    ):
        found = findings(text)
        expect(f"a hook with {name} is refused", len(found) == 1 and words in found[0], found)
    quoted = good + "# it ended in exit 3\necho 'the hook would exit 3'\n"
    expect("CONTROL: a status a comment or a message names is not the hook's", findings(quoted) == [],
           findings(quoted))
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / "hook"
        script.write_text("if x; then\n", encoding="utf-8")
        broken = unparsed(script)
        script.write_text(good, encoding="utf-8")
        expect("a hook bash does not parse is refused, and one it parses is not",
               len(broken) == 1 and unparsed(script) == [], broken)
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
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
