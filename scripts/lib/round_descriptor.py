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

and, where the item's branch holds descriptors of landings that came back,

    leaves       = ["<file beside this one>.toml", ...]

These five keys, and `leaves` where there is something to leave. An unknown key is refused because a typo would otherwise
file a round with a field silently missing; a missing or empty key is refused because
`append-round.sh` refuses an entry with no prose. An impact id holding a comma or white
space is refused: `--impact` splits at commas, and no section id holds white space.

WHAT A ROUND LEAVES OUT. A branch whose item came back still holds that item's descriptor, and the round
its next landing writes tells the same work. That one names the older under `leaves`, and the filing deletes
what is named with what it files, unread. The item deletes nothing: a commit that takes one round out and
adds another that tells the same work is a rename to git, and where a second branch holds the first and
does the same the two items conflict, on a path no merge driver is asked about.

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
    round_descriptor.py leave <descriptor> <file>... name the files beside it that the filing
                                                     deletes and does not file
    round_descriptor.py --selftest                   every refusal and the happy path

WHOSE A REFUSAL IS. `append` files nothing when anything is refused, and ends with one line for
each thing refused: `<descriptor>:<line> (<key> line <n>): <why>`, the line in the descriptor and
the line of the key's prose. The queue's integrator knows an item by the paths it changes, a
descriptor is a path of one item, and what it shows the item's author is the action's last
lines, so the lines stand last and each names its descriptor. Whether a descriptor is refused
does not depend on the others beside it, which is what lets the integrator find the item by
running the filing over fewer of them (bx RFC 0134, 4.3). The one exception is a change of the inventory that
meets another's: the later of the two files is refused, and named.

A written descriptor is read back by the same reader `emit` uses and compared with
what was given; one that does not read back as written is removed and refused, so
`write` never leaves a file `file-round.sh` would file differently.

THE INVENTORY'S CHANGES TRAVEL THE SAME WAY, in a file of their own beside the rounds
(`<slug>.inventory.toml`, `inventory_edits.py` states its form), and `append` takes both. What is
refused of an edit is refused with the rounds: every file is judged before the first write, and where
the store does not take what was judged, a round or an edit, its files are put back as they were. The
citations of the text an edit writes are asked of the candidate's tree with the rounds' prose.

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
import inventory_edits  # noqa: E402
from inventory_edits import LEAVES  # noqa: E402
from toml_lines import line_of  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402

#: The one door a round is appended through, and what judges its ids and prose first.
APPEND = Path(__file__).resolve().parents[1] / "append-round.sh"
#: The store the rounds and the edits go to, and its ledger's segments beside it.
STORE = Path(__file__).resolve().parents[2] / "docs" / ".atomic" / "workspace.atomic.json"

#: What the selftest runs beside the modules this one imports (changed_gate_selftests.py): a landing that changes the
#: filing's scripts runs it first.
ARM_READS = {"--selftest": ("scripts/file-round.sh", "scripts/append-round.sh", "scripts/lib/ledger-round.sh",
                            "scripts/lib/home-path-scan.sh", "scripts/lib/tool_budgets.toml")}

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
#: A file beside a descriptor.
_BESIDE = re.compile(r"[^/\s]+\.toml")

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
    unknown = sorted(set(data) - {*KEYS, LEAVES})
    if unknown:
        raise NotARound(f"{path}: unknown key(s) {', '.join(unknown)}; a round has exactly {', '.join(KEYS)}, "
                        f"and may have {LEAVES}")
    left = data.get(LEAVES, [])
    if not isinstance(left, list) or any(
            not isinstance(name, str) or not _BESIDE.fullmatch(name) or name == path.name for name in left):
        raise NotARound(f"{path}: `{LEAVES}` must be a list of names of other .toml files beside it, not {left!r}")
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


def ask_store(args: list[str], root: Path, env: dict[str, str] | None = None) -> tuple[int, str]:
    """One of the store's primitives, by its one door: the status it ends with, and what it says."""
    run = subprocess.run(["mnemosyne-cli", *args], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                         text=True, encoding="utf-8", errors="replace", env=env)
    return run.returncode, run.stdout


class Kept:
    """The files of the store as they are now, to be put back where what follows is not all taken."""

    def __init__(self, store: Path) -> None:
        self._store = store
        self._files = {path: path.read_bytes() for path in self._there()}

    def _there(self) -> list[Path]:
        return [path for path in (self._store, *self._store.parent.glob("ledger/*")) if path.is_file()]

    def put_back(self) -> None:
        for path in self._there():
            if path not in self._files:
                path.unlink()
        for path, held in self._files.items():
            if not path.is_file() or path.read_bytes() != held:
                path.write_bytes(held)


def _edit(edits: list[inventory_edits.Edit], store: Path, mutate: Callable[[list[str]], tuple[int, str]],
          say: Callable[[str], None]) -> list[str]:
    """Give the store the edits, judged already: what it did not take, by the line of the last edit of
    that entry."""
    before = json.loads(store.read_text(encoding="utf-8"))["inventory_entries"]
    after, refused = inventory_edits.applied(before, edits)
    if refused:
        return refused
    last = {edit.id: edit for edit in edits}
    for entry_id, args in inventory_edits.calls(before, after):
        status, said = mutate(args)
        if status != 0:
            for line in said.splitlines():
                say(line)
            return [f"{last[entry_id].at('id')}: the store did not take `{entry_id}`"]
    now = json.loads(store.read_text(encoding="utf-8"))["inventory_entries"]
    return [f"{last[entry_id].at('id')}: the store holds `{entry_id}` otherwise than it was given"
            for entry_id in last if now.get(entry_id) != after[entry_id]]


def to_file(paths: list[Path]) -> list[Path]:
    """The files of a landing that are filed: those no descriptor among them leaves out."""
    out = inventory_edits.left_out(paths)
    return [path for path in paths if path not in out]


def append(paths: list[Path], first: int | None, say: Callable[[str], None], store: Path,
           ask: Callable[[list[str], Callable[[str], None]], int] = ask_append,
           mutate: Callable[[list[str]], tuple[int, str]] | None = None) -> bool:
    """Give the rounds of `paths` to `append-round.sh` in one call, to be filed from ledger round
    `first` on, and the inventory's edits among them to the store after it; judged alone when `first`
    is None. Whether nothing was refused: a file that is refused leaves the others judged and none filed."""
    if mutate is None:
        def mutate(args: list[str]) -> tuple[int, str]:
            return ask_store(args, store.parents[2])
    for path, by in inventory_edits.left_out(paths).items():
        say(f"round_descriptor: {path} is not filed: {by} leaves it out")
    paths = to_file(paths)
    rounds = [path for path in paths if not path.name.endswith(inventory_edits.SUFFIX)]
    refused: list[str] = []
    edits: list[inventory_edits.Edit] = []
    for path in paths:
        if path not in rounds:
            found, words = inventory_edits.read(path)
            edits += found
            refused += words
    if edits:
        try:
            held = json.loads(store.read_text(encoding="utf-8"))
            refused += inventory_edits.applied(held["inventory_entries"], edits, set(held["sections"]))[1]
        except (OSError, ValueError, KeyError) as err:
            refused.append(f"the store's inventory cannot be read: {err!r}")
    asked: list[str] = []
    citing: dict[str, list[Path]] = {}
    #: The text each file was judged by. The checkout may have moved off it by the time a gate has answered.
    judged = {edit.path: edit.text for edit in edits}
    with tempfile.TemporaryDirectory() as tmp:
        #: Where each text file of `tmp` comes from, by its name there: the file, the key and the line of
        #: its table (0 of a round's).
        texts: dict[str, tuple[Path, str, int]] = {}
        prose = re.compile(re.escape(tmp) + r"/([0-9]+/\w+\.txt)(?::([0-9]+))?")
        for at, path in enumerate(rounds):
            outdir = Path(tmp) / str(at)
            try:
                impact = emit(path, outdir)
                judged[path] = path.read_text(encoding="utf-8")
            except (NotARound, OSError) as err:
                refused.append(str(err))
                continue
            for section in dict.fromkeys(i.removeprefix("§") for i in impact.split(",")):
                citing.setdefault(section, []).append(path)
            texts |= {f"{at}/{key}.txt": (path, key, 0) for key in PROSE_KEYS}
            if first is not None:
                asked += ["--entry-id", f"Round {first + at}"]
            for name, key in ROUND_ARGS.items():
                asked += [name, impact if key == "impact" else str(outdir / f"{key}.txt")]
        for at, edit in enumerate(edits, len(rounds)):
            key, text = edit.written()
            if text:
                name = f"{at}/{key}.txt"
                texts[name] = (edit.path, key, edit.table)
                (Path(tmp) / name).parent.mkdir()
                (Path(tmp) / name).write_text(text + "\n", encoding="utf-8")
                asked += ["--reason-file", str(Path(tmp) / name)]

        def at_line(path: Path, key: str, nth: int = 1, table: int = 0) -> str:
            return f"{path}:{line_of(judged[path], key, nth, table)}"

        def named(m: re.Match[str]) -> str:
            path, key, table = texts[m[1]]
            if m[2] is None:
                return f"{path} ({key})"
            return f"{at_line(path, key, int(m[2]), table)} ({key} line {m[2]})"

        def said(line: str) -> None:
            shown = prose.sub(named, line)
            say(shown)
            finding = prose.match(line.lstrip(" -"))
            if finding and finding[2] is not None:
                refused.append(shown.lstrip(" -"))
            elif section := _NO_SECTION.fullmatch(line):
                refused.extend(f"{at_line(path, 'impact')} (impact): names no section: '{section[1]}'"
                               for path in citing.get(section[1], []))
            elif entry := _NOT_TAKEN.fullmatch(line):
                if first is not None:
                    refused.append(f"{rounds[int(entry[1]) - first]}: the store did not take it")

        filing = first is not None and not refused
        kept = Kept(store) if filing else None
        try:
            if asked:
                check = [] if filing and rounds else ["--check-only"]
                before = len(refused)
                status = ask(check + asked, said)
                if status != 0 and len(refused) == before:
                    refused.append(f"append-round.sh ended {status} and named no descriptor; its own words are above")
                elif status == 0:
                    del refused[before:]
            if filing and edits and not refused:
                refused += _edit(edits, store, mutate, say)
            if not refused:
                kept = None
        finally:
            if kept is not None:
                kept.put_back()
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
    """The descriptor's text for `impact` (a list of ids), the four prose strings, and what it leaves out."""
    lines = [f"impact = {_one_line(fields['impact'])}\n"]
    lines += [f"{LEAVES} = {_one_line(fields[LEAVES])}\n"] if fields.get(LEAVES) else []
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
    try:
        _put(path, fields)
    except NotARound:
        path.unlink()
        raise


def _put(path: Path, fields: dict[str, object]) -> None:
    """Write `fields` at `path` and read them back; `NotARound` where they are no descriptor, or another."""
    path.write_text(render(fields), encoding="utf-8")
    if read(path) != fields:
        raise NotARound(f"{path}: does not read back as it was written")


def leave(path: Path, names: list[str]) -> None:
    """Name the files `names` of the descriptor's folder as those its filing leaves out. A refused name leaves the
    descriptor as it was."""
    fields, held = read(path), path.read_bytes()
    astray = [name for name in names if Path(name).parent != path.parent]
    if astray:
        raise NotARound(f"{path}: {astray[0]} is not beside it")
    try:
        _put(path, {**fields, LEAVES: sorted({*fields.get(LEAVES, []), *(Path(name).name for name in names)})})
    except NotARound:
        path.write_bytes(held)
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
        ("what a round leaves out is read", good + 'leaves = ["r.toml", "l.inventory.toml"]\n', None),
        ("a path elsewhere is not left out", good + 'leaves = ["../r.toml"]\n', "other .toml files beside it"),
        ("nor is anything but a descriptor", good + 'leaves = ["r.md"]\n', "other .toml files beside it"),
        ("a round does not leave itself out", good + 'leaves = ["round.toml"]\n', "other .toml files beside it"),
        ("what is left out is a list", good + 'leaves = "r.toml"\n', "other .toml files beside it"),
        ("an empty prose field is refused", good.replace("'''why'''", "'''  '''"), "`decision` must be"),
        ("a non-TOML file is refused", "this is = = not toml", "not a TOML document"),
    ]
    opened: list[str] = []
    ours = f"{STORE.parent}{os.sep}"

    def opens(event: str, args: tuple) -> None:
        if event == "open" and isinstance(args[0], (str, Path)) and os.path.abspath(args[0]).startswith(ours):
            opened.append(os.path.basename(args[0]))

    sys.addaudithook(opens)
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
        filing_failed, filing_total = _selftest_filing(root / "filing")
        failed += write_failed + append_failed + filing_failed
    # Red when an arm files into the repository's own store, or holds a copy of it to put back.
    print(f"  {'FAIL' if opened else 'ok  '} no arm opens the repository's store" + (f": {sorted(set(opened))[:3]}" if opened else ""))
    failed += 1 if opened else 0
    total = len(arms) + 3 + write_total + append_total + filing_total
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
#: its impact ids), but the entry the file `full` names; an entry it takes is a segment more, which holds
#: what every file of the store read as before it, a line at the end of the segment before it and a store that
#: reads otherwise. It finds the store from where it is run, as the store's own program does. An inventory primitive writes what its flags say, and an entry the file `deaf`
#: names it says it took and does not.
_STORE = """#!/bin/bash
if [ "$1" = query ]; then
    [ "$2" = --list-changelog ] && echo "Round 6" || printf 'a/b\\nc/d\\n'
    exit 0
fi
[ "$(cat "$FX/full" 2>/dev/null)" != "$3" ] || { echo "no room"; exit 1; }
case "$1" in *-inventory-*) echo "$*" >>"$FX/told"; exec python3 -I "$FX/inventory.py" "$FX" "$@" ;; esac
[ "$1 $2 $4 ${12}" = "append-changelog-entry --entry-id --decision-file --impact" ] || exit 9
echo "$3|$(cat "$5")|${13}" >>"$FX/filed"
pwd >>"$FX/from"
[ ! -e docs/.atomic ] || {
    was="$(cat docs/.atomic/workspace.atomic.json docs/.atomic/ledger/* | cksum)"
    last="$(ls docs/.atomic/ledger | tail -n 1)"
    echo >>"docs/.atomic/ledger/$last"
    echo >>docs/.atomic/workspace.atomic.json
    echo "$was" >"docs/.atomic/ledger/$3"
}
"""
_INVENTORY = """import json, pathlib, sys
root, verb, *rest = sys.argv[1:]
store = pathlib.Path(root, "docs/.atomic/workspace.atomic.json")
given = dict(zip(rest[::2], rest[1::2]))
entry_id = given.pop("--id")
data = json.loads(store.read_text())
rows = data["inventory_entries"]
if (entry_id in rows) == (verb == "add-inventory-entry"):
    sys.exit(1)
keys = {"--status": "status", "--reason": "reason", "--source": "source", "--section": "section_ref"}
row = rows.setdefault(entry_id, {})
if not pathlib.Path(root, "deaf").exists():
    row.update({keys[flag]: value for flag, value in given.items()})
store.write_text(json.dumps(data))
"""
#: What stands for the gates' binary: one refuses each line that holds its name, as the gates say one.
_GATES = """gate="$1"
shift 2
echo "$gate $#" >>"$FX/asked"
grep -n "$gate" "$@" /dev/null | sed "s/^\\([^:]*:[0-9]*\\):.*/  - \\1: refused by $gate/"
! grep -q "$gate" "$@"
"""


def _store_in(root: Path) -> None:
    ledger = root / "docs" / ".atomic" / "ledger"
    ledger.mkdir(parents=True)
    (ledger.parent / "workspace.atomic.json").write_text("{}", encoding="utf-8")
    (ledger / "segment-0001.json").write_text("{}", encoding="utf-8")


def _selftest_filing(root: Path) -> tuple[int, int]:
    """The filing itself, `scripts/file-round.sh` over a tree of its own with the store and the gates' binary stood
    in for: (failed, total). Only a landing runs that script to its end, so what breaks it stops the queue."""
    import gate_provenance_lint  # the script runs it last

    lib = Path(__file__).resolve().parent
    into = root / "scripts" / "lib"
    into.mkdir(parents=True)
    # Copies, since each script takes the tree it stands in for its own.
    names, todo = set(), ["round_descriptor", "gate_provenance_lint"]
    while todo:
        name = todo.pop()
        if name in names or not (lib / f"{name}.py").is_file():
            continue
        names.add(name)
        text = (lib / f"{name}.py").read_text(encoding="utf-8")
        (into / f"{name}.py").write_text(text, encoding="utf-8")
        todo += re.findall(r"^\s*(?:import|from)\s+(\w+)", text, re.MULTILINE)
    for name in ("file-round.sh", "append-round.sh", "lib/ledger-round.sh", "lib/home-path-scan.sh", "lib/tool_budgets.toml"):
        (root / "scripts" / name).write_text((lib.parent / name).read_text(encoding="utf-8"), encoding="utf-8")
    (root / "scripts" / "wz-verify.sh").write_text(_GATES, encoding="utf-8")
    (root / "mnemosyne.toml").write_text("[workspace]\n", encoding="utf-8")
    _store_in(root)
    table = root / gate_provenance_lint.LANDINGS
    table.parent.mkdir(parents=True)
    pending, store = root / inventory_edits.FOLDER, root / "bin" / "mnemosyne-cli"
    pending.mkdir(parents=True)
    store.parent.mkdir()
    store.write_text(_STORE, encoding="utf-8")
    store.chmod(0o755)
    env = dict(os.environ, PATH=f"{store.parent}{os.pathsep}{os.environ['PATH']}", HOME="/fixture-home/someone", FX=str(root))
    total = failed = 0

    def filed(files: dict[str, str]) -> tuple[int, list[str], list[str], str]:
        """The status of a filing of `files`, the rounds the store took, the files left, and what it said."""
        for path in pending.iterdir():
            path.unlink()
        for name, text in files.items():
            (pending / name).write_text(text, encoding="utf-8")
        (root / "filed").write_text("", encoding="utf-8")
        table.write_text(gate_provenance_lint.render_landings({}), encoding="utf-8")
        run = subprocess.run(["bash", str(root / "scripts" / "file-round.sh")], cwd=root, env=env, stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, text=True, check=False)
        return (run.returncode, (root / "filed").read_text(encoding="utf-8").splitlines(),
                sorted(path.name for path in pending.iterdir()), run.stdout)

    def of(decision: str, *left: str, impact: str = "a/b") -> str:
        fields: dict[str, object] = {"impact": [impact], "decision": f"{decision}\n", LEAVES: list(left)}
        return render({**fields, **{key: "Said.\n" for key in PROSE_KEYS[1:]}})

    edits = f"lane{inventory_edits.SUFFIX}"
    for name, files, want in (
        ("a round and none beside it is filed and deleted", {"2.toml": of("Now.")}, (0, ["Round 7|Now.|a/b"], [])),
        # Red when a round of an item that came back is filed, stays in the tree, or takes a number.
        ("what a round leaves out is deleted and not filed",
         {"1.toml": of("Before."), "2.toml": of("Now.", "1.toml", edits), "3.toml": of("Another's."), edits: "no edits\n"},
         (0, ["Round 7|Now.|a/b", "Round 8|Another's.|a/b"], [])),
        # Red when an item is refused for the round it leaves out, which the item landed before it left out too.
        ("one that leaves out what is gone already is filed", {"2.toml": of("Now.", "1.toml", edits)},
         (0, ["Round 7|Now.|a/b"], [])),
        ("one refused deletes nothing, what it leaves out neither",
         {"1.toml": of("Before."), "2.toml": of("Now.", "1.toml", impact="x/y")}, (1, [], ["1.toml", "2.toml"])),
    ):
        *got, said = filed(files)
        # Red when a filing keeps what each part took to itself, or says it after a refusal, whose lines stand last.
        took = re.search(r"^file-round: took: last round \d+ ms;rounds \d+ ms;gate landings \d+ ms;all \d+ ms\Z", said.rstrip(), re.MULTILINE)
        ok = tuple(got) == want and (took is not None) == (want[0] == 0) and ("file-round: took:" in said) == (want[0] == 0)
        total += 1
        failed += not ok
        print(f"  {'ok  ' if ok else 'FAIL'} filing: {name}" + ("" if ok else f": {got}\n{said}"))
    return failed, total


def _selftest_append(root: Path) -> tuple[int, int]:
    """`append`'s arms in `root`, through the tree's own `append-round.sh`: (failed, total)."""
    (root / "scripts" / "lib").mkdir(parents=True)
    for source in (APPEND, APPEND.parent / "lib" / "ledger-round.sh", APPEND.parent / "lib" / "home-path-scan.sh"):
        copy = root / "scripts" / source.relative_to(APPEND.parent)
        copy.write_text(source.read_text(encoding="utf-8"), encoding="utf-8")
    (root / "scripts" / "wz-verify.sh").write_text(_GATES, encoding="utf-8")
    (root / "bin").mkdir()
    store = root / "bin" / "mnemosyne-cli"
    store.write_text(_STORE, encoding="utf-8")
    store.chmod(0o755)
    at = root / "docs" / ".atomic" / "workspace.atomic.json"
    _store_in(root)
    (root / "mnemosyne.toml").write_text("[workspace]\n", encoding="utf-8")
    home = "/fixture-home/someone"
    env = dict(os.environ, PATH=f"{root / 'bin'}{os.pathsep}{os.environ['PATH']}", HOME=home, FX=str(root), WZ_APPEND_MEMORY=str(root / "memory"))
    (root / "memory").mkdir()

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
        ok = append(paths, first, said.append, at,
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
        r"bullet shape \d+ ms;store copied \d+ ms;3 append\(s\) \d+ ms;store put back \d+ ms;all \d+ ms", line) for line in said), said)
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

    # Red when a round of an item that came back is filed beside the one that tells its work again, when what is
    # wrong with it refuses that one, or when the numbers count it.
    told, before = descriptor("told"), three[1].read_text(encoding="utf-8")
    leave(told, [str(three[1]), str(broken)])
    ok, said, filed, asked = run([three[0], three[1], broken, told], 7)
    arm("what a round leaves out is neither judged nor filed, and is said", ok and filed == [
        "Round 7|Why one.|a/b", "Round 8|Why told.|a/b"] and three[1].read_text(encoding="utf-8") == before
        and [f"round_descriptor: {path} is not filed: {told} leaves it out" in said for path in (three[1], broken)] == [True, True],
        (said, filed))
    leave(told, [str(three[2])])
    arm("a second call adds to what is left out", read(told)[LEAVES] == ["broken.toml", "three.toml", "two.toml"], read(told))
    held, refusals = told.read_bytes(), []
    for name in (str(told), "elsewhere/one.toml", str(root / "one.md")):
        try:
            leave(told, [name])
        except NotARound as err:
            refusals.append(str(err))
    arm("itself, a file elsewhere and no descriptor are refused, and the round is as it was",
        len(refusals) == 3 and told.read_bytes() == held, refusals)

    (root / "full").write_text("Round 8", encoding="utf-8")
    ok, said, filed, _ = run(three, 7)
    arm("an entry the store does not take is named by its descriptor",
        not ok and said[-1] == f"  {three[1]}: the store did not take it", said)
    (root / "full").unlink()

    said = []
    ok = append(three, 7, said.append, at, lambda args, say: 3)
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

    def edit(name: str, text: str) -> Path:
        path = root / f"{name}{inventory_edits.SUFFIX}"
        path.write_text(text, encoding="utf-8")
        return path

    def change(entry: str, old: str, new: str) -> str:
        return f"[[inventory_set]]\nid = \"{entry}\"\nreason_old = '''{old}'''\nreason_new = '''\n{new}\n'''\n"

    def new(entry: str) -> str:
        return f"[[inventory_add]]\nid = \"{entry}\"\nstatus = \"active\"\nreason = \"OPEN.\"\nsection = \"c/d\"\n"

    (root / "inventory.py").write_text(_INVENTORY, encoding="utf-8")
    held = json.dumps({"sections": {"a/b": {}, "c/d": {}}, "inventory_entries": {
        "debt-a": {"status": "active", "source": "s", "reason": "OPEN: one, two."}}})

    def files() -> list[str]:
        return sorted(p.name for p in at.parent.rglob("*") if p.is_file())

    def give(paths: list[Path], first: int | None) -> tuple[bool, list[str], dict, list[str], list[str]]:
        """Whether it passed, what it said, the inventory after it, what each primitive was given and how
        often each gate was asked, of a store as it was made."""
        for name in ("filed", "asked", "told"):
            (root / name).write_text("", encoding="utf-8")
        for path in at.parent.rglob("*"):
            if path.is_file():
                path.unlink()
        at.write_text(held, encoding="utf-8")
        (at.parent / "ledger" / "segment-0001.json").write_text("{}", encoding="utf-8")
        said: list[str] = []
        ok = append(paths, first, said.append, at,
                    lambda args, say: ask_append(args, say, root / "scripts" / "append-round.sh", env),
                    lambda args: ask_store(args, root, env))
        return (ok, said, json.loads(at.read_text(encoding="utf-8"))["inventory_entries"],
                (root / "told").read_text().splitlines(), (root / "asked").read_text().splitlines())

    def held_now() -> dict[str, bytes]:
        return {str(p.relative_to(at.parent)): p.read_bytes() for p in at.parent.rglob("*") if p.is_file()}

    # Red when a call leaves out a file the store's program wrote, or gives one round a store without the round before.
    give([], None)
    for number, path in enumerate(three, 7):
        ids = emit(path, root / "alone")
        prose = [word for key in PROSE_KEYS for word in (f"--{key}-file", str(root / "alone" / f"{key}.txt"))]
        ask_store(["append-changelog-entry", "--entry-id", f"Round {number}", *prose, "--impact", ids], root, env)
    alone = held_now()
    memory = env["WZ_APPEND_MEMORY"]
    for where in (memory, str(root / "none")):
        (root / "from").write_text("", encoding="utf-8")
        env["WZ_APPEND_MEMORY"] = where
        ok, said, *_ = give(three, 7)
        arm(f"rounds filed in one call leave the store byte for byte as each filed alone, {'in memory' if where == memory else 'in the tree'}",
            ok and held_now() == alone and len(alone) == 5, (said, alone, held_now()))
        made = (root / "from").read_text(encoding="utf-8").splitlines()
        arm("each was appended there, and nothing of it is left", len(made) == 3 and len(set(made)) == 1
            and made[0].startswith(memory) == (where == memory) and not list(Path(memory).iterdir()), made)
    env["WZ_APPEND_MEMORY"] = memory
    # Red when a path the caller gave from the tree is looked for in the copy.
    give([], None)
    near = [os.path.relpath(word, root) if word.startswith("/") else word for word in prose]
    heard = []
    status = ask_append([word for number in (7, 8) for word in ("--entry-id", f"Round {number}", *near, "--impact", "a/b")],
                        heard.append, root / "scripts" / "append-round.sh", env)
    arm("a prose file named from the tree is found", status == 0 and (root / "filed").read_text().splitlines()
        == ["Round 7|Why three.|a/b", "Round 8|Why three.|a/b"], heard)
    # Red when what was appended before a refusal reaches the tree; the script is asked alone, with none to put it back.
    (root / "full").write_text("Round 8", encoding="utf-8")
    give([], None)
    heard = []
    status = ask_append([word for number in (7, 8) for word in ("--entry-id", f"Round {number}", *prose, "--impact", "a/b")],
                        heard.append, root / "scripts" / "append-round.sh", env)
    arm("where the store refuses one, none reaches the tree", status == 1 and files() == ["segment-0001.json", "workspace.atomic.json"]
        and at.read_text(encoding="utf-8") == held and not list(Path(memory).iterdir()), heard)
    (root / "full").unlink()

    pays = edit("pays", change("debt-a", "two", "2") + new("debt-b"))
    also = edit("qays", change("debt-a", "one", "1"))
    after = {"debt-a": {"status": "active", "source": "s", "reason": "OPEN: 1, 2."},
             "debt-b": {"status": "active", "reason": "OPEN.", "section_ref": "c/d"}}
    ok, said, rows, told, asked = give([three[0], pays, also, three[1]], 7)
    filed = (root / "filed").read_text().splitlines()
    # Red when a file of edits takes a round's number, or two files' edits of one entry lose one.
    arm("edits are applied beside the rounds, which are numbered without them", ok and rows == after
        and [line.split("|")[0] for line in filed] == ["Round 7", "Round 8"] and len(told) == 2, (said, rows, filed, told))
    arm("the gates are asked once, of the rounds' prose and the edits' texts together", asked == [
        "upstream_citation_anchor_gate 11", "tree_citation_gate 11", "round_prose_shape 6"], asked)
    ok, said, rows, told, asked = give([pays, also], 7)
    arm("edits with no round are judged by the gates of prose and applied", ok and rows == after and asked == [
        "upstream_citation_anchor_gate 3", "tree_citation_gate 3"], (said, rows, asked))
    ok, said, rows, told, asked = give([three[0], pays, also], None)
    arm("a check of edits writes nothing", ok and "debt-b" not in rows and not told
        and not (root / "filed").read_text() and at.read_text(encoding="utf-8") == held, (said, rows, told))

    late = edit("rate", new("debt-c") + change("debt-a", "two", "II"))
    ok, said, rows, told, _ = give([three[0], pays, late], 7)
    arm("of two files that change one part the second is refused, and nothing is filed", not ok and said[-1] == (
        f"  {late}:8 (reason_old): this text is not in the reason of `debt-a` as the edits before this one leave it: "
        "read it again") and len(said) - said.index("round_descriptor: REFUSED; of 3 descriptor(s):") == 2
        and at.read_text(encoding="utf-8") == held and not told and not (root / "filed").read_text(), said)
    cited = edit("cited", new("debt-c") + change("debt-a", "two", "2\nSee tree_citation_gate."))
    ok, said, rows, told, _ = give([three[0], cited], 7)
    arm("a citation of a new reason that does not hold is refused by its line", not ok and said[-1] == (
        f"  {cited}:11 (reason_new line 2): refused by tree_citation_gate") and at.read_text(encoding="utf-8") == held, said)
    moving = [descriptor("moving"), edit("moves", change("debt-a", "two", "2\nSee tree_citation_gate."))]

    def leaves_it(args: list[str], heard: Callable[[str], None]) -> int:
        for path in moving:
            path.unlink()
        for file in (args[args.index("--decision-file") + 1], args[args.index("--reason-file") + 1]):
            heard(f"{file}:1: does not hold")
        return 1

    said = []
    ok = append(moving, None, said.append, at, leaves_it)
    # Red when a refusal is worded by the checkout, which a landing by commit has not on that commit.
    arm("a refusal is said by its line where the checkout has left the commit", not ok and said[-2:] == [
        f"  {moving[0]}:3 (decision line 1): does not hold", f"  {moving[1]}:5 (reason_new line 1): does not hold"], said)
    apart = edit("apart", new("debt-b").replace("c/d", "c/e"))
    ok, said, *_ = give([apart], None)
    arm("a section the store lacks is refused of an edit", not ok
        and said[-1] == f"  {apart}:5 (section): names no section: 'c/e'", said)
    ok, said, *_ = give([edit("shape", "impact = []\n"), broken], 7)
    arm("a file of edits that is none is refused beside a descriptor that is none", not ok and len(said) == 3
        and "and nothing else" in said[1] and "is missing" in said[2], said)

    (root / "full").write_text("Round 8", encoding="utf-8")
    ok, said, rows, _, _ = give([*three, pays], 7)
    # Red when the round before the one that was not taken stays, in the store or as a segment.
    arm("where a round is not taken the store's files are what they were", not ok
        and (root / "filed").read_text().startswith("Round 7|") and at.read_text(encoding="utf-8") == held
        and files() == ["segment-0001.json", "workspace.atomic.json"], (said, files()))
    (root / "full").write_text("debt-b", encoding="utf-8")
    ok, said, rows, _, _ = give([three[0], pays], 7)
    arm("nor does an edit the store does not take leave the round before it", not ok and "no room" in said
        and said[-1] == f"  {pays}:8 (id): the store did not take `debt-b`" and at.read_text(encoding="utf-8") == held
        and files() == ["segment-0001.json", "workspace.atomic.json"], (said, files()))
    (root / "full").unlink()
    (root / "deaf").touch()
    ok, said, rows, _, _ = give([pays], 7)
    arm("an entry the store says it took and holds otherwise is refused", not ok and any(
        f"{pays}:2 (id): the store holds `debt-a` otherwise" in line for line in said)
        and at.read_text(encoding="utf-8") == held, said)
    (root / "deaf").unlink()
    ok, said, rows, _, _ = give([three[0], pays], 7)
    arm("CONTROL: the same call files both once the store takes them", ok and "debt-b" in rows
        and files() == ["Round 7", "segment-0001.json", "workspace.atomic.json"], (said, files()))
    at.write_text("{", encoding="utf-8")
    said = []
    ok = append([pays], None, said.append, at, lambda args, say: 0)
    arm("a store that cannot be read refuses the edits", not ok and "inventory cannot be read" in said[-1], said)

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
        return 0 if append([Path(a) for a in argv[2:]], None, lambda line: print(line, flush=True), STORE) else 1
    if len(argv) >= 4 and argv[:2] == ["append", "--first"] and re.fullmatch("[1-9][0-9]*", argv[2]):
        paths, number = [Path(a) for a in argv[3:]], int(argv[2])
        if not append(paths, number, lambda line: print(line, flush=True), STORE):
            return 1
        for path in to_file(paths):
            if path.name.endswith(inventory_edits.SUFFIX):
                print(f"round_descriptor: {path} is in the inventory")
            else:
                print(f"round_descriptor: {path} is ledger round {number}")
                number += 1
        return 0
    if len(argv) >= 2 and argv[0] == "write" or len(argv) >= 3 and argv[0] == "leave":
        try:
            (write if argv[0] == "write" else leave)(Path(argv[1]), argv[2:])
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
