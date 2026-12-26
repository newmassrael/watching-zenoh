#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a tool's `git fetch` moves no ref another process reads.

## The defect

`git fetch origin main` writes FETCH_HEAD and, by the configured refspec, moves
`refs/remotes/origin/main`, a ref every worktree of the clone shares. Two tools fetching at once
race on that ref's lock, and one fails: on 2026-12-10 `scripts/size-verdict.sh` ended without
measuring because another worktree's fetch held it. A tool that reads what it fetched reads
FETCH_HEAD or a ref of its own; the remote-tracking refs are the user's.

## What the gate asserts

Every `git fetch` a tool runs says `--refmap=` (an empty refmap: no remote-tracking ref is
moved; an explicit `<src>:<dst>` still writes its destination). Read:

- shell: every tracked file under `scripts/` and `.githooks/` that is not Python, and the
  workflows (`.github/workflows/*.yml`, `.github/actions/**`): a `git [-C <dir>] fetch` in command
  position (not inside a quoted message, not in a comment);
- Python: every tracked `.py` under `scripts/`: a call whose arguments, or a list whose items,
  hold the string `"fetch"` after `git` (a function whose name ends in `git` or holds `git_`, or a
  list that starts with `"git"`). A string that only holds shell text is not a call.

A fetch without `--refmap=` fails, named by file and line.

    python3 scripts/lib/fetch_ref_gate.py --check
    python3 scripts/lib/fetch_ref_gate.py --selftest
"""

from __future__ import annotations

import ast
import re
import subprocess
import sys
from pathlib import Path

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {"--check": ("scripts/**", ".githooks/**", ".github/workflows/**", ".github/actions/**")}

ROOT = Path(__file__).resolve().parents[2]
#: The tracked paths read, as `git ls-files` pathspecs.
SCOPE = ("scripts", ".githooks", ".github/workflows", ".github/actions")
REFMAP = "--refmap="
#: A git fetch in command position: at the line's start or after an operator, `!`, `(`, `$(`,
#: `then`, `do`, `else` or a wrapper word, with any `-C <dir>` and `-c <k=v>` between.
SHELL_FETCH = re.compile(r"(?:^|[;&|(!]|\$\(|\b(?:(?:then|do|else|exec|time)\b|run:?))\s*git"
                         r"(?:\s+-[Cc]\s+(?:\"[^\"]*\"|'[^']*'|\S+))*\s+fetch(?=\s|$|[;&|)])")
PYTHON_FETCH = re.compile(r"[\"']fetch[\"']")
#: `--refmap=` with nothing after it but an empty quote pair.
SHELL_REFMAP = re.compile(r"(?:^|\s)--refmap=(?:''|\"\")?(?=\s|$|[;&|)])")


def _quoted(line: str, at: int) -> bool:
    """Whether column `at` of a shell line is inside a quoted string."""
    quote = None
    i = 0
    while i < at:
        c = line[i]
        if quote is None and c in "\"'":
            quote = c
        elif c == quote:
            quote = None
        elif c == "\\" and quote != "'":
            i += 1
        i += 1
    return quote is not None


def shell_findings(path: str, text: str) -> list[str]:
    """`path:line` of each git fetch of shell `text` without an empty refmap."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if line.lstrip().startswith("#"):
            continue
        for m in SHELL_FETCH.finditer(line):
            start = m.end() - len("fetch")
            if _quoted(line, start):
                continue
            rest = line[m.end():]
            end = re.search(r"\|\||&&|;|\|", rest)
            if not SHELL_REFMAP.search(rest[:end.start()] if end else rest):
                out.append(f"{path}:{n}")
    return out


def _gitish(func: ast.expr) -> bool:
    name = func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""
    return name.endswith("git") or "git_" in name


def _strings(nodes: list[ast.expr]) -> list[str | None]:
    """The strings of `nodes`, None for any other node; a list or tuple among them read in place."""
    out: list[str | None] = []
    for n in nodes:
        if isinstance(n, (ast.List, ast.Tuple)):
            out += _strings(n.elts)
        else:
            out.append(n.value if isinstance(n, ast.Constant) and isinstance(n.value, str) else None)
    return out


def python_findings(path: str, text: str) -> list[str]:
    """`path:line` of each git fetch of Python `text` without an empty refmap."""
    try:
        module = ast.parse(text)
    except SyntaxError as err:
        return [f"{path}:{err.lineno}: does not parse"]
    out = []
    for node in ast.walk(module):
        if isinstance(node, ast.Call) and _gitish(node.func):
            said = _strings(node.args)
        elif isinstance(node, (ast.List, ast.Tuple)) and node.elts and _strings(node.elts[:1]) == ["git"]:
            said = _strings(node.elts)
        else:
            continue
        if "fetch" in said and REFMAP not in said[said.index("fetch"):]:
            out.append(f"{path}:{node.lineno}")
    return out


def findings(files: dict[str, str]) -> list[str]:
    out: list[str] = []
    for path, text in sorted(files.items()):
        if "fetch" not in text:
            continue  # both readings ask for the word
        if path.endswith(".py") and not PYTHON_FETCH.search(text):
            continue  # and Python's for a string that is it
        out += python_findings(path, text) if path.endswith(".py") else shell_findings(path, text)
    return out


def tracked(root: Path) -> dict[str, str]:
    listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z", "--", *SCOPE], capture_output=True,
                            check=True).stdout.decode().split("\0")
    out = {}
    for path in filter(None, listed):
        try:
            out[path] = (root / path).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
    return out


def check(root: Path) -> int:
    found = findings(tracked(root))
    for where in found:
        print(f"fetch-ref gate: {where}: a git fetch without {REFMAP} moves the remote-tracking refs every "
              "worktree shares; fetch with --refmap= and read FETCH_HEAD, or name a destination of its own",
              file=sys.stderr)
    print(f"fetch-ref gate: {'FAIL' if found else 'ok'} -- {len(found)} fetch(es) without {REFMAP}")
    return 1 if found else 0


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"fetch_ref_gate selftest: {name} FAILED {detail}")
        cases += 1

    shell = {
        "a.sh": "git fetch -q origin main\n",                                # 1 moves origin/main
        "b.sh": "git fetch -q --refmap= origin main\n",                      # ok
        "c.sh": 'x=1; git -C "$d" fetch origin "$sha" || true\n',            # 1
        "d.sh": "if ! git fetch --refmap='' origin main; then exit 1; fi\n", # ok
        "e.sh": 'say "  git -C $p fetch --depth 1 origin tag v1"\n',         # a message
        "f.sh": "# git fetch origin main\n",                                 # a comment
        "g.yml": '        run: git cat-file -e "$S" || git fetch --no-tags origin "$S"\n',  # 1
        "h.sh": "git fetch --refmap=x origin main\n",                        # 1 a refmap that maps
        "i.sh": "git fetch origin main && git fetch --refmap= origin dev\n", # 1 the first
    }
    got = findings(shell)
    expect("each shell fetch that may move a remote-tracking ref is named, and no other",
           got == ["a.sh:1", "c.sh:1", "g.yml:1", "h.sh:1", "i.sh:1"], got)
    python = {
        "a.py": 'git(root, "fetch", "-q", "origin", "main")\n',
        "b.py": 'git(root, "fetch", "-q", "--refmap=", "origin", "main")\n',
        "c.py": 'subprocess.run(["git", "-C", str(r), "fetch", remote, *refs])\n',
        "d.py": 'git_tree.git(repo, "fetch", "--refmap=", "origin", sha)\n',
        "e.py": 'TEXT = "git fetch origin main"\nrun(["cargo", "fetch"])\n',
        "f.py": 'git_out(["fetch", "-q", src, "HEAD:refs/heads/x"], bare)\n',
    }
    got = findings(python)
    expect("each python git fetch without an empty refmap is named, a list passed to a git helper too; "
           "a string or cargo's fetch is not", got == ["a.py:1", "c.py:1", "f.py:1"], got)
    got = findings({"r.yml": "      - run: git fetch origin main\n", "s.yml": "      - run: git fetch --refmap= origin x\n"})
    expect("a workflow step that is a fetch is read", got == ["r.yml:1"], got)
    print(f"fetch_ref_gate selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(ROOT)
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
