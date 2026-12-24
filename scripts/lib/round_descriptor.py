#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""A ledger round written down as DATA, so it can travel in a commit.

R4392 (no register item) -- the descriptor a queue integrator files a round from.

An author writes a round's prose in four files outside the repository, and its number
is the store's last round plus one on the tree it lands on. A commit can carry neither,
so a queue integrator, which cherry-picks a commit onto the remote tip, would have
nowhere to read a round from. A descriptor is the same round as one tracked file: the
prose, the impact ids and no number. The number is the one fact the commit cannot
know, so it is not in the descriptor and `scripts/file-round.sh` computes it on the
candidate. `scripts/land.sh` writes the descriptor from `append-round.sh`'s own
arguments (`write`), so the author's files become data before the commit leaves.

    docs/rounds/pending/<slug>.toml

    impact       = ["<store section id>", ...]     # list_sections ids, as --impact takes
    decision     = '''...'''
    changes      = '''...'''
    verification = '''...'''
    carry        = '''...'''

Exactly these five keys. An unknown key is refused because a typo would otherwise
file a round with a field silently missing; a missing or empty key is refused because
`append-round.sh` refuses an entry with no prose. An impact id holding a comma or white
space is refused: `--impact` splits at commas, and no section id holds white space.

These rules read the descriptor alone, so they are what `scripts/land.sh` judges of a round
before it is submitted. Whether each id names a section, and the prose's citations and
shape, are judged where the round is filed, on the candidate (`file-round.sh` in the
landing's derive), against the store and the tree it lands on
(docs/design/land-submit-side.md, 2).

    round_descriptor.py append --check <descriptor>...
    round_descriptor.py append --first <n> <descriptor>...
                                                     every descriptor's prose and ids given to
                                                     append-round.sh at once: judged alone, or
                                                     filed as ledger rounds n, n+1, ...
    round_descriptor.py write <descriptor> <args>    write a new descriptor from
                                                     append-round.sh's arguments:
                                                     --decision-file, --changes-file,
                                                     --verification-file, --carry-file
                                                     and --impact, each once (`--x v` or
                                                     `--x=v`); any other is refused
    round_descriptor.py --selftest                   every refusal and the happy path

WHOSE A REFUSAL IS. `append` files nothing when anything is refused, and ends with one line for
each thing refused: `<descriptor>:<line> (<key> line <n>): <why>`, the line in the descriptor and
the line of the key's prose. The queue's integrator knows an item by the paths it changes, a
descriptor is a path of one item, and what it shows the item's author is the action's last
lines, so the lines stand last and each names its descriptor. Whether a descriptor is refused
does not depend on the others beside it, which is what lets the integrator find the item by
running the filing over fewer of them (bx RFC 0134, 4.3).

A written descriptor is read back by the same reader `emit` uses and compared with
what was given; one that does not read back as written is removed and refused, so
`write` never leaves a file `file-round.sh` would file differently.

Exit 0 ok; 1 the descriptor is not a round; 2 usage.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Callable

# The repository's reader of TOML for the floor interpreter: `tomllib` is stdlib only from 3.11,
# and the hosted floor is 3.10 (`python_floor_lint.py`). Named by this file's own directory, since
# the callers run it isolated (`python3 -I`), which leaves the script's directory off the path.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from wz_config import read_decl_toml  # noqa: E402

#: The one door a round is appended through, and what judges its ids and prose first.
APPEND = Path(__file__).resolve().parents[1] / "append-round.sh"

PROSE_KEYS = ("decision", "changes", "verification", "carry")
KEYS = ("impact",) + PROSE_KEYS

#: `append-round.sh`'s arguments a descriptor carries, and the key each one fills.
ROUND_ARGS = {
    "--decision-file": "decision",
    "--changes-file": "changes",
    "--verification-file": "verification",
    "--carry-file": "carry",
    "--impact": "impact",
}

#: What a `'''` string cannot hold as it is. TOML refuses the control characters but tab
#: in a literal string, and the floor reader splits its document with `str.splitlines`,
#: which also breaks a line at U+0085, U+2028 and U+2029, so prose holding any of them
#: would read back as other text.
#: White space inside an impact id: no section id of a store holds any.
_SPACE = re.compile(r"\s")

_NOT_LITERAL = re.compile("'''|[\x00-\x08\x0b-\x1f\x7f\x85\U00002028\U00002029]")


class NotARound(Exception):
    """The descriptor cannot be filed as a round; the message says which rule."""


def read(path: Path) -> dict:
    """The descriptor as a validated mapping, or `NotARound` naming the rule broken."""
    if not path.is_file():
        raise NotARound(f"{path} is not a file")
    try:
        raw = path.read_bytes()
    except OSError as err:
        raise NotARound(f"{path}: cannot be read: {err}") from err
    try:
        data = read_decl_toml(raw.decode("utf-8"))
    except (UnicodeDecodeError, ValueError) as err:
        raise NotARound(f"{path}: not a TOML document: {err}") from err
    unknown = sorted(set(data) - set(KEYS))
    if unknown:
        raise NotARound(f"{path}: unknown key(s) {', '.join(unknown)}; a round has exactly {', '.join(KEYS)}")
    for key in KEYS:
        if key not in data:
            raise NotARound(f"{path}: key `{key}` is missing")
    impact = data["impact"]
    if not isinstance(impact, list) or not impact or not all(isinstance(i, str) and i.strip() for i in impact):
        raise NotARound(f"{path}: `impact` must be a non-empty list of section ids")
    if any("," in i for i in impact):
        raise NotARound(f"{path}: an impact id holds a comma, which --impact reads as two ids")
    spaced = [i for i in impact if _SPACE.search(i.strip())]
    if spaced:
        raise NotARound(f"{path}: impact id {spaced[0]!r} holds white space; a section id holds none "
                        "(copy it from `mnemosyne-cli query --list-sections`)")
    for key in PROSE_KEYS:
        value = data[key]
        if not isinstance(value, str) or not value.strip():
            raise NotARound(f"{path}: `{key}` must be a non-empty string")
    return data


def emit(path: Path, outdir: Path) -> str:
    """Write the four prose files and return the impact ids as `--impact` takes them."""
    data = read(path)
    outdir.mkdir(parents=True, exist_ok=True)
    for key in PROSE_KEYS:
        text = data[key].strip("\n") + "\n"
        (outdir / f"{key}.txt").write_text(text, encoding="utf-8")
    return ",".join(i.strip() for i in data["impact"])


#: The line a key of the descriptor begins on, with the quote its text runs to when it is one that
#: may hold line ends.
_ENTRY = re.compile(r"""(\w+)\s*=\s*('''|\"""\")?""")


def line_of(text: str, key: str, nth: int = 1) -> int:
    """The line of the descriptor `text` holding line `nth` of `key`'s prose, as `emit` writes it:
    the text of a `'''` string less the empty lines before it. A string on one line is on its key's."""
    lines = text.split("\n")
    until: str | None = None
    for at, line in enumerate(lines, 1):
        if until is not None:
            if until in line:
                until = None
            continue
        entry = _ENTRY.match(line)
        if entry is None:
            continue
        quote, rest = entry[2], line[entry.end():]
        if entry[1] != key:
            until = quote if quote and quote not in rest else None
            continue
        if not quote:
            return at
        first = at if rest else at + 1
        while not rest and first < len(lines) and not lines[first - 1]:
            first += 1
        return first + nth - 1
    return 1


def ask_append(args: list[str], said: Callable[[str], None], script: Path = APPEND,
               env: dict[str, str] | None = None) -> int:
    """Run `append-round.sh` with `args`: each line it says, as it says it, and the status it ends with."""
    with subprocess.Popen(["bash", str(script), *args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          text=True, encoding="utf-8", errors="replace", env=env) as run:
        assert run.stdout is not None
        for line in run.stdout:
            said(line.rstrip("\n"))
    return run.returncode


#: What `append-round.sh` says of a refusal that names no prose file: an id, and an entry.
_NO_SECTION = re.compile(r"append-round: FAIL impact ref names no section: '(.+)'")
_NOT_TAKEN = re.compile(r"append-round: FAIL the store did not take Round ([0-9]+)")


def append(paths: list[Path], first: int | None, say: Callable[[str], None],
           ask: Callable[[list[str], Callable[[str], None]], int] = ask_append) -> bool:
    """Give the rounds of `paths` to `append-round.sh` in one call, to be filed from ledger round
    `first` on, or judged alone when it is None; whether nothing was refused. A descriptor that is no
    round leaves the others judged and none filed."""
    refused: list[str] = []
    asked: list[str] = []
    citing: dict[str, list[Path]] = {}
    with tempfile.TemporaryDirectory() as tmp:
        # `<n>/<key>.txt` is a prose file of the nth descriptor.
        prose = re.compile(re.escape(tmp) + r"/([0-9]+)/(\w+)\.txt(?::([0-9]+))?")
        for at, path in enumerate(paths):
            outdir = Path(tmp) / str(at)
            try:
                impact = emit(path, outdir)
            except NotARound as err:
                refused.append(str(err))
                continue
            for section in dict.fromkeys(i.removeprefix("§") for i in impact.split(",")):
                citing.setdefault(section, []).append(path)
            if first is not None:
                asked += ["--entry-id", f"Round {first + at}"]
            for name, key in ROUND_ARGS.items():
                asked += [name, impact if key == "impact" else str(outdir / f"{key}.txt")]

        def at_line(path: Path, key: str, nth: int = 1) -> str:
            return f"{path}:{line_of(path.read_text(encoding='utf-8'), key, nth)}"

        def named(m: re.Match[str]) -> str:
            path = paths[int(m[1])]
            if m[3] is None:
                return f"{path} ({m[2]})"
            return f"{at_line(path, m[2], int(m[3]))} ({m[2]} line {m[3]})"

        def said(line: str) -> None:
            shown = prose.sub(named, line)
            say(shown)
            finding = prose.match(line.lstrip(" -"))
            if finding and finding[3] is not None:
                refused.append(shown.lstrip(" -"))
            elif section := _NO_SECTION.fullmatch(line):
                refused.extend(f"{at_line(path, 'impact')} (impact): names no section: '{section[1]}'"
                               for path in citing.get(section[1], []))
            elif entry := _NOT_TAKEN.fullmatch(line):
                if first is not None:
                    refused.append(f"{paths[int(entry[1]) - first]}: the store did not take it")

        if asked:
            check = ["--check-only"] if first is None or refused else []
            before = len(refused)
            status = ask(check + asked, said)
            if status != 0 and len(refused) == before:
                refused.append(f"append-round.sh ended {status} and named no descriptor; its own words are above")
            elif status == 0:
                del refused[before:]
    if refused:
        say(f"round_descriptor: REFUSED; of {len(paths)} descriptor(s):")
        for line in refused:
            say(f"  {line}")
    return not refused


def parse_round_args(args: list[str]) -> dict[str, str]:
    """`append-round.sh`'s arguments as `{key: value}`: each prose key's file, and `impact`."""
    given: dict[str, str] = {}
    at = 0
    while at < len(args):
        arg = args[at]
        name, eq, value = arg.partition("=")
        if name == "--entry-id":
            raise NotARound("--entry-id is refused: a round's number is the store's on the tree it lands on")
        if name not in ROUND_ARGS:
            raise NotARound(f"`{arg}` is not an argument a round carries; it takes {', '.join(ROUND_ARGS)}")
        if not eq:
            if at + 1 >= len(args):
                raise NotARound(f"`{name}` has no value")
            at += 1
            value = args[at]
        key = ROUND_ARGS[name]
        if key in given:
            raise NotARound(f"`{name}` is given twice")
        given[key] = value
        at += 1
    missing = [name for name, key in ROUND_ARGS.items() if key not in given]
    if missing:
        raise NotARound(f"missing {', '.join(missing)}")
    return given


#: What `json.dumps` leaves bare that TOML refuses (DEL) or that the floor reader's
#: `str.splitlines` would break a line at.
_JSON_BARE = {"\x7f": "\\u007f", "\x85": "\\u0085", "\U00002028": "\\u2028", "\U00002029": "\\u2029"}


def _one_line(value: object) -> str:
    """`value` as a one-line JSON value, which is also a TOML basic string or string array."""
    text = json.dumps(value, ensure_ascii=False)
    for bare, escaped in _JSON_BARE.items():
        text = text.replace(bare, escaped)
    return text


def _toml_string(key: str, text: str) -> str:
    """`key = <text>` as one entry the floor reader and TOML both read back as `text`."""
    if text.endswith("\n") and not _NOT_LITERAL.search(text):
        return f"{key} = '''\n{text}'''\n"
    return f"{key} = {_one_line(text)}\n"


def render(fields: dict[str, object]) -> str:
    """The descriptor's text for `impact` (a list of ids) and the four prose strings."""
    lines = [f"impact = {_one_line(fields['impact'])}\n"]
    lines += [_toml_string(key, str(fields[key])) for key in PROSE_KEYS]
    return "".join(lines)


def write(path: Path, args: list[str]) -> None:
    """A new descriptor at `path` from `append-round.sh`'s arguments, read back before it stays."""
    given = parse_round_args(args)
    if path.exists():
        raise NotARound(f"{path}: exists; a descriptor is never written over")
    fields: dict[str, object] = {"impact": [i.strip() for i in given["impact"].split(",")]}
    for key in PROSE_KEYS:
        source = Path(given[key])
        try:
            text = source.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as err:
            raise NotARound(f"{source}: cannot be read: {err}") from err
        fields[key] = text.strip("\n") + "\n"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(render(fields), encoding="utf-8")
    try:
        back = read(path)
        if back != fields:
            raise NotARound(f"{path}: does not read back as it was written")
    except NotARound:
        path.unlink()
        raise


def selftest() -> int:
    good = (
        'impact = ["a/b", "c/d"]\n'
        "decision = '''why'''\nchanges = '''what'''\n"
        "verification = '''how'''\ncarry = '''open'''\n"
    )
    arms: list[tuple[str, str, str | None]] = [
        ("a complete round is read", good, None),
        ("a missing key is refused", good.replace("carry = '''open'''\n", ""), "`carry` is missing"),
        ("an unknown key is refused", good + "round = 4400\n", "unknown key(s) round"),
        ("an empty impact is refused", good.replace('["a/b", "c/d"]', "[]"), "non-empty list"),
        # The floor reader reads an array of strings only, so a number among the ids is refused
        # as no document before the impact rule is asked.
        ("a non-string impact id is refused", good.replace('"a/b"', "7"), "not a TOML document"),
        ("an impact that is no list is refused", good.replace('["a/b", "c/d"]', '"a/b"'), "non-empty list"),
        ("a comma in an id is refused", good.replace('"a/b"', '"a,b"'), "holds a comma"),
        # Red when an id is resolved by its words instead of refused for its white space.
        ("white space in an id is refused", good.replace('"a/b"', '"5.4 session"'), "holds white space"),
        ("CONTROL: white space around an id is not in it", good.replace('"a/b"', '" a/b "'), None),
        ("an empty prose field is refused", good.replace("'''why'''", "'''  '''"), "`decision` must be"),
        ("a non-TOML file is refused", "this is = = not toml", "not a TOML document"),
    ]
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name, text, refusal in arms:
            descriptor = root / "round.toml"
            descriptor.write_text(text, encoding="utf-8")
            try:
                impact = emit(descriptor, root / "out")
            except NotARound as err:
                ok = refusal is not None and refusal in str(err)
                detail = str(err)
            else:
                ok = refusal is None and impact == "a/b,c/d"
                detail = f"filed with impact {impact!r}"
            print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {detail}"))
            failed += 0 if ok else 1
        files = sorted(p.name for p in (root / "out").iterdir())
        ok = files == ["carry.txt", "changes.txt", "decision.txt", "verification.txt"]
        print(f"  {'ok  ' if ok else 'FAIL'} the four prose files are written: {files}")
        failed += 0 if ok else 1
        (root / "round.toml").write_text(good, encoding="utf-8")
        emit(root / "round.toml", root / "again")
        ok = (root / "again" / "decision.txt").read_text() == "why\n"
        print(f"  {'ok  ' if ok else 'FAIL'} the prose is written with one closing newline")
        failed += 0 if ok else 1
        write_failed, write_total = _selftest_write(root / "write")
        append_failed, append_total = _selftest_append(root / "append")
        failed += write_failed + append_failed
    total = len(arms) + 2 + write_total + append_total
    print(f"round_descriptor selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def _selftest_write(root: Path) -> tuple[int, int]:
    """`write`'s arms in `root`: (failed, total)."""
    root.mkdir()
    prose = {
        "decision": "why\n\nit is so\n",
        "changes": "what",
        "verification": "how ''' closed",
        "carry": "open \x7f\U00002028 \U0001f600 \t tab",
    }
    for key, text in prose.items():
        (root / f"{key}.txt").write_text(text, encoding="utf-8")

    def args(**override: str) -> list[str]:
        given = {name: str(root / f"{key}.txt") for name, key in ROUND_ARGS.items() if key != "impact"}
        given["--impact"] = "a/b, c/d"
        given.update({"--" + k.replace("_", "-"): v for k, v in override.items()})
        return [part for name, value in given.items() for part in (name, value)]

    failed = 0
    total = 0

    def arm(name: str, ok: bool, detail: str = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} write: {name}" + ("" if ok else f": {detail}"))

    target = root / "pending" / "one.toml"
    write(target, args())
    text = target.read_text(encoding="utf-8")
    back = read(target)
    arm(
        "plain prose is a ''' string and reads back with one closing newline",
        "decision = '''\n" in text and back["decision"] == "why\n\nit is so\n" and back["changes"] == "what\n",
        text,
    )
    arm(
        "prose holding ''' is a one-line string and reads back as written",
        'verification = "' in text and back["verification"] == "how ''' closed\n",
        text,
    )
    arm(
        "DEL and U+2028 are escaped, a character beyond the BMP stays as it is",
        "\x7f" not in text
        and "\U00002028" not in text
        and "\U0001f600" in text
        and back["carry"] == "open \x7f\U00002028 \U0001f600 \t tab\n",
        text,
    )
    arm("the impact ids are split at commas and trimmed", back["impact"] == ["a/b", "c/d"], repr(back["impact"]))
    out = root / "emitted"
    arm("emit gives the ids as --impact takes them", emit(target, out) == "a/b,c/d")

    eq_form = [f"{name}={value}" for name, value in zip(args()[::2], args()[1::2])]
    write(root / "eq.toml", eq_form)
    arm("the `--x=v` form is read as `--x v`", read(root / "eq.toml") == back)

    refusals: list[tuple[str, list[str], str]] = [
        ("--entry-id is refused", args() + ["--entry-id", "Round 9"], "--entry-id is refused"),
        ("an argument append-round takes but a round does not", args() + ["--check-only"], "not an argument"),
        ("a missing prose file argument", args()[:4] + args()[6:], "missing --verification-file"),
        ("an argument given twice", args() + ["--impact", "e/f"], "given twice"),
        ("an argument with no value", args() + ["--carry-file"], "has no value"),
        ("a prose file that cannot be read", args(carry_file=str(root / "absent.txt")), "cannot be read"),
        ("an empty impact id", args(impact="a/b,,c/d"), "non-empty list"),
        ("an impact id holding white space", args(impact="a/b,5.4 session"), "holds white space"),
    ]
    for name, given, refusal in refusals:
        path = root / "refused.toml"
        try:
            write(path, given)
        except NotARound as err:
            arm(f"{name} (nothing is left behind)", refusal in str(err) and not path.exists(), str(err))
        else:
            arm(name, False, "written")
            path.unlink()
    try:
        write(target, args())
    except NotARound as err:
        arm("an existing descriptor is never written over", "never written over" in str(err), str(err))
    else:
        arm("an existing descriptor is never written over", False, "written")
    (root / "blank.txt").write_text("\n\n", encoding="utf-8")
    try:
        write(root / "blank.toml", args(decision_file=str(root / "blank.txt")))
    except NotARound as err:
        arm(
            "empty prose is refused and its file removed",
            "`decision` must be" in str(err) and not (root / "blank.toml").exists(),
            str(err),
        )
    else:
        arm("empty prose is refused and its file removed", False, "written")
    return failed, total


#: What stands for the store: two sections, and a line for each entry it takes (its id, its decision and
#: its impact ids), but the entry the file `full` names.
_STORE = """#!/bin/bash
if [ "$1" = query ]; then
    printf 'a/b\\nc/d\\n'
    exit 0
fi
[ "$1 $2 $4 ${12}" = "append-changelog-entry --entry-id --decision-file --impact" ] || exit 9
[ "$(cat "$FX/full" 2>/dev/null)" != "$3" ] || exit 1
echo "$3|$(cat "$5")|${13}" >>"$FX/filed"
"""
#: What stands for the gates' binary: one refuses each line that holds its name, as the gates say one.
_GATES = """gate="$1"
shift 2
echo "$gate $#" >>"$FX/asked"
grep -n "$gate" "$@" /dev/null | sed "s/^\\([^:]*:[0-9]*\\):.*/  - \\1: refused by $gate/"
! grep -q "$gate" "$@"
"""


def _selftest_append(root: Path) -> tuple[int, int]:
    """`append`'s arms in `root`, through the tree's own `append-round.sh`: (failed, total)."""
    (root / "scripts" / "lib").mkdir(parents=True)
    for source in (APPEND, APPEND.parent / "lib" / "home-path-scan.sh"):
        copy = root / "scripts" / source.relative_to(APPEND.parent)
        copy.write_text(source.read_text(encoding="utf-8"), encoding="utf-8")
    (root / "scripts" / "wz-verify.sh").write_text(_GATES, encoding="utf-8")
    (root / "bin").mkdir()
    store = root / "bin" / "mnemosyne-cli"
    store.write_text(_STORE, encoding="utf-8")
    store.chmod(0o755)
    home = "/fixture-home/someone"
    env = dict(os.environ, PATH=f"{root / 'bin'}{os.pathsep}{os.environ['PATH']}", HOME=home, FX=str(root))

    failed = 0
    total = 0

    def arm(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} append: {name}" + ("" if ok else f": {detail}"))

    def descriptor(name: str, impact: str = '["a/b"]', decision: str = "Why {name}.", carry: str = "Open.") -> Path:
        path = root / f"{name}.toml"
        path.write_text(f"impact = {impact}\ndecision = '''\n{decision.format(name=name)}\n'''\n"
                        f"changes = '''What.'''\nverification = '''\n\nHow.\n'''\ncarry = '''\n{carry}\n'''\n",
                        encoding="utf-8")
        return path

    def run(paths: list[Path], first: int | None) -> tuple[bool, list[str], list[str], list[str]]:
        """Whether it passed, what it said, what the store took and how often each gate was asked."""
        for name in ("filed", "asked"):
            (root / name).write_text("", encoding="utf-8")
        said: list[str] = []
        ok = append(paths, first, said.append,
                    lambda args, say: ask_append(args, say, root / "scripts" / "append-round.sh", env))
        return ok, said, (root / "filed").read_text().splitlines(), (root / "asked").read_text().splitlines()

    three = [descriptor("one"), descriptor("two", '["c/d", "a/b"]'), descriptor("three", '["§c/d"]')]
    once = ["upstream_citation_anchor_gate 12", "tree_citation_gate 12", "round_prose_shape 9"]
    ok, said, filed, asked = run(three, 7)
    # Red when a round is given another's arguments, or its own number is not the next.
    arm("three rounds are filed in one call, each its own prose, ids and number", ok and filed == [
        "Round 7|Why one.|a/b", "Round 8|Why two.|c/d,a/b", "Round 9|Why three.|§c/d"], (said, filed))
    # Red when a gate is asked once a round.
    arm("each gate is asked once, of the prose of all three", asked == once, asked)
    arm("what each part took is said", any(re.fullmatch(
        r"append-round: took: sections \d+ ms;home paths \d+ ms;upstream citations \d+ ms;tree citations \d+ ms;"
        r"bullet shape \d+ ms;3 append\(s\) \d+ ms", line) for line in said), said)
    ok, said, filed, asked = run(three, None)
    arm("a check asks the same and files nothing", ok and not filed and asked == once, (said, filed, asked))

    cites = descriptor("cites", decision="First.\nSee tree_citation_gate.\n\nAnd upstream_citation_anchor_gate.")
    homes = descriptor("homes", '["a/b", "5.4-x"]', carry=f"Open.\nIn {home}/there.")
    also = descriptor("also", '["5.4-x"]')
    broken = root / "broken.toml"
    broken.write_text('impact = ["a/b"]\n', encoding="utf-8")
    absent = root / "absent.toml"
    ok, said, filed, asked = run([three[0], cites, broken, homes, also, absent], 7)
    want = [
        f"{broken}: key `decision` is missing",
        f"{absent} is not a file",
        f"{homes}:1 (impact): names no section: '5.4-x'",
        f"{also}:1 (impact): names no section: '5.4-x'",
        f"{homes}:12 (carry line 2): names this machine's home directory",
        f"{cites}:6 (decision line 4): refused by upstream_citation_anchor_gate",
        f"{cites}:4 (decision line 2): refused by tree_citation_gate",
    ]
    # Red when a check that refuses keeps the next from being asked, or a refusal is named by the scratch
    # file of its prose.
    arm("every refusal of every descriptor is named by its line, last of all that is said",
        not ok and said[-len(want) - 1:] == ["round_descriptor: REFUSED; of 6 descriptor(s):"]
        + [f"  {line}" for line in want], said)
    arm("where one is refused none is filed", filed == [], filed)
    arm("the rounds beside one that is no descriptor are still judged", asked == [
        "upstream_citation_anchor_gate 16", "tree_citation_gate 16", "round_prose_shape 12"], asked)

    # Red when a descriptor that is no round leaves the good ones beside it to be filed.
    ok, said, filed, _ = run([three[0], broken], 7)
    arm("a good round beside one that is no descriptor is not filed", not ok and filed == [], (said, filed))

    (root / "full").write_text("Round 8", encoding="utf-8")
    ok, said, filed, _ = run(three, 7)
    arm("an entry the store does not take is named by its descriptor",
        not ok and said[-1] == f"  {three[1]}: the store did not take it", said)
    (root / "full").unlink()

    said = []
    ok = append(three, 7, said.append, lambda args, say: 3)
    arm("a call that ends without naming one is refused and says so",
        not ok and said[-1].startswith("  append-round.sh ended 3 and named no descriptor"), said)

    several = ["--decision-file", "x", "--entry-id", "Round 1", "--impact", "a/b", "--entry-id", "Round 2"]
    heard: list[str] = []
    status = ask_append(several, heard.append, root / "scripts" / "append-round.sh", env)
    arm("of several rounds, arguments before the first --entry-id are refused",
        status == 1 and any("begin with its --entry-id" in line for line in heard), heard)
    status = ask_append(several[2:], heard.append, root / "scripts" / "append-round.sh", env)
    arm("of several rounds, one with no --impact is refused",
        status == 1 and "  1 of 2 round(s) name one." in heard, heard)

    text = "impact = [\"a\"]\ndecision = '''\n\n\nchanges = 1\nb\n'''\nchanges = '''x\ny'''\ncarry = \"z\"\n"
    got = [line_of(text, "decision", 2), line_of(text, "changes"), line_of(text, "changes", 2),
           line_of(text, "carry"), line_of(text, "impact")]
    arm("a prose line is found past the empty lines before it, on its key's line, and not in another's text",
        got == [6, 8, 9, 10, 1], got)
    return failed, total


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) >= 3 and argv[:2] == ["append", "--check"]:
        return 0 if append([Path(a) for a in argv[2:]], None, lambda line: print(line, flush=True)) else 1
    if len(argv) >= 4 and argv[:2] == ["append", "--first"] and re.fullmatch("[1-9][0-9]*", argv[2]):
        paths, first = [Path(a) for a in argv[3:]], int(argv[2])
        if not append(paths, first, lambda line: print(line, flush=True)):
            return 1
        for at, path in enumerate(paths):
            print(f"round_descriptor: {path} is ledger round {first + at}")
        return 0
    if len(argv) >= 2 and argv[0] == "write":
        try:
            write(Path(argv[1]), argv[2:])
        except NotARound as err:
            print(f"round_descriptor: REFUSED {err}", file=sys.stderr)
            return 1
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
