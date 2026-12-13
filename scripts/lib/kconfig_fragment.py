#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the build profiles (`configs/profiles/*.conf`): Kconfig fragments a
person writes, merged by their `CONFIG_` keys.

## The defect

A profile is a Kconfig fragment: comment lines, which say why the profile is what it is, and
`CONFIG_<NAME>=<value>` lines, in the order their author grouped them, a switch a lane adds
going at the end of its group (most often the end of the file) and a door's line in the comment
list above the doors. Two lanes that each turn a switch on add one line each at that one place,
and git's text merge meets them as a conflict though no key of theirs conflicts: a landing
returned the item, and a merge left the profiles, and with them every derived file of that merge
(scripts/lib/derived_merge.py, which refuses while another path is unmerged), to a person.

## Merging a profile by its keys

`--merge O A B [P]` is a git merge driver (`%O %A %B %P`). It makes git's text merge of the three
copies (`git merge-file --zdiff3`) and leaves every line that merged as git merged it. Each
conflict is merged alone:

* where the ancestor holds nothing there, both sides added lines at one place: ours are kept, then
  theirs, in the order each side wrote them, so the lines keep the order they were added in; a
  side's assignment the other side added there too is kept once, and a key both sides added there
  with other values stays a conflict;
* where every side holds assignments alone, the lines merge by key: a line is taken from the side
  that changed, added or removed it, or from either where both agree, our lines in our order and
  a line of theirs after the key before it on their side and after the lines ours added there;
* any other conflict (a comment both sides rewrote, a key both sides set differently) stays as
  git's conflict, with the ancestor's lines.

Then the whole merge is held to the keys of the three copies, wherever their lines stand: a key
both sides set, removed or added differently, a key one copy sets twice, or a key the merged text
sets otherwise than the side that changed it, refuses the merge, so a switch set on two places
never merges silently. The driver ends 0 when no conflict is left and the keys hold, and 1
otherwise, so the path stays unmerged as it would with no driver; it never ends 2.

`.gitattributes` names the driver `wz-kconfig-fragment` for the profiles; git config keeps a
driver's command, so each clone registers it once:

    git config merge.wz-kconfig-fragment.driver \\
      'python3 scripts/lib/kconfig_fragment.py --merge %O %A %B %P --marker-size=%L || { [ $? -eq 2 ] && git merge-file --marker-size=%L %A %O %B; }'

%L is the size of the conflict markers git asks the merge for: two more than the outer merge's
where git first merges a history's two merge bases into one, so that inner merge's conflicts stay
inside the outer conflict's ancestor part. The text merge is made, and its conflicts read, at that
size. git runs the program of our side's tree, and a tree from before this module has none that
takes the arguments: python ends 2 and writes nothing, and the second half gives that merge git's
text merge. The landing queue's integrator installs the driver from
`[land.merge.kconfig-fragments]` of bx.toml.

## Interface

    PROFILES                           the glob of the files the driver merges, from the root
    Refused                            a ValueError: a conflict, or a merge, the keys do not settle
    key_of(line) -> (key, value) | None
                                       an assignment's key and value (`# CONFIG_X is not set`
                                       among them), or None for any other line
    merge_conflict(base, ours, theirs) -> [line]
                                       one conflict's lines merged (above); `Refused`
    merge_texts(base, ours, theirs, label, marker_size) -> (text, [why a conflict stays])
    merge_files(base, ours, theirs, path, marker_size) -> (status, why)

    python3 scripts/lib/kconfig_fragment.py --selftest
    python3 scripts/lib/kconfig_fragment.py --check     every profile is a fragment whose keys
                                                        are each set once, and .gitattributes and
                                                        [land.merge.kconfig-fragments] name
                                                        exactly the profiles
    python3 scripts/lib/kconfig_fragment.py --merge O A B [P] [--marker-size=N]

## The replay

`scripts/lib/kconfig_fragment_replay.json` holds every merge of main's history whose two parents
both changed one profile, and the merge whose profiles a landing met on 2026-12-12 (31ec5127b7),
read from git's objects when this program was written: the ancestor's copy as indexes into one
pool of lines, each other copy (ours, theirs and the one the person committed) as its edits of the
ancestor's (`[start, end, [lines]]`), and a comment line as the sha256 of its text (12 digits
after `# `), which is all a merge compares. --selftest merges each with the driver and holds it to
its recorded verdict and to whether git's text merge alone conflicts there.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from wz_config import read_decl_toml  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]

#: The files the driver merges, from the root.
PROFILES = "configs/profiles/*.conf"
#: The name .gitattributes gives the driver.
DRIVER = "wz-kconfig-fragment"
#: The landing queue's declaration of the driver: `[land.merge.<BX_MERGE>]` of bx.toml.
BX_TOML = "bx.toml"
BX_MERGE = "kconfig-fragments"
BX_DRIVER = "python3 scripts/lib/kconfig_fragment.py --merge %O %A %B %P --marker-size=%L"
#: The size of a conflict marker where git asks for none other (its `conflict-marker-size`).
MARKER_SIZE = 7
REPLAY = "scripts/lib/kconfig_fragment_replay.json"
#: A replay case's verdict: the person's lines, other lines, or refused.
VERDICTS = ("same", "differs", "refused")

_ASSIGNED = re.compile(r"(CONFIG_[A-Za-z0-9_]+)=(.*)\Z")
_UNSET = re.compile(r"# (CONFIG_[A-Za-z0-9_]+) is not set\Z")


class Refused(ValueError):
    """A conflict, or a merge, whose keys do not settle."""


def key_of(line: str) -> tuple[str, str] | None:
    m = _ASSIGNED.match(line)
    if m:
        return m.group(1), m.group(2)
    m = _UNSET.match(line)
    return (m.group(1), "is not set") if m else None


def is_fragment_line(line: str) -> bool:
    """A line a fragment holds: an assignment, a comment or a blank line."""
    return key_of(line) is not None or line == "" or line.startswith("#")


def keys(lines: list[str], side: str) -> dict[str, str]:
    """The lines of `lines` that set a key, by the key; `Refused` where one key is set twice."""
    out: dict[str, str] = {}
    for line in lines:
        got = key_of(line)
        if got is None:
            continue
        if got[0] in out:
            raise Refused(f"{side} sets {got[0]} twice")
        out[got[0]] = line
    return out


def _pick(key: str, b: str | None, o: str | None, t: str | None) -> str | None:
    if o == t:
        return o
    if b == o:
        return t
    if b == t:
        return o
    what = ("added on both sides, differently" if b is None
            else "changed on one side and removed on the other" if o is None or t is None
            else "set on both sides, differently")
    raise Refused(f"{key} was {what}")


def merge_conflict(base: list[str], ours: list[str], theirs: list[str]) -> list[str]:
    """The lines of one conflict merged (the module's docstring); `Refused`."""
    if ours == theirs:
        return list(ours)
    if not base:
        o, t = keys(ours, "our side"), keys(theirs, "their side")
        for key in o.keys() & t.keys():
            _pick(key, None, o[key], t[key])
        return ours + [line for line in theirs if key_of(line) is None or line not in ours]
    if not all(key_of(line) is not None for line in base + ours + theirs):
        raise Refused("both sides changed comment lines at one place")
    b, o, t = keys(base, "the ancestor"), keys(ours, "our side"), keys(theirs, "their side")
    out: list[tuple[str, str | None]] = [(key, _pick(key, b.get(key), o[key], t.get(key))) for key in o]
    for key in b:
        if key not in o:
            _pick(key, b[key], None, t.get(key))
    order = list(t)
    for i, key in enumerate(order):
        if key in o:
            continue
        line = _pick(key, b.get(key), None, t[key])
        if line is None:
            continue
        placed = [k for k, _ in out]
        at = 0
        for before in reversed(order[:i]):
            if before in placed:
                at = placed.index(before) + 1
                break
        # Past the lines our side added there, so two sides' additions at one place keep ours first.
        while at < len(out) and out[at][0] not in b and out[at][0] not in t:
            at += 1
        out.insert(at, (key, line))
    return [line for _, line in out if line is not None]


def _labels(label: str) -> tuple[str, str, str]:
    return f"{label} (ours)", f"{label} (ancestor)", f"{label} (theirs)"


def _text_merge(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path, label: str,
                marker_size: int) -> tuple[str, int]:
    """git's text merge of the three copies, the ancestor's lines in each conflict, and its status."""
    mine, common, other = _labels(label)
    done = subprocess.run(["git", "merge-file", "-p", "--zdiff3", f"--marker-size={marker_size}",
                           "-L", mine, "-L", common, "-L", other, str(ours), str(base), str(theirs)],
                          capture_output=True, check=False)
    if done.returncode < 0 or done.returncode > 127:
        raise OSError(f"git merge-file failed (rc={done.returncode}): "
                      f"{done.stderr.decode('utf-8', 'replace').strip()}")
    return done.stdout.decode("utf-8"), done.returncode


def _resolve(text: str, label: str, marker_size: int) -> tuple[str, list[str]]:
    """A text merge with each conflict merged by merge_conflict, and why each other one stays."""
    mine, common, other = (f"{'<' * marker_size} {_labels(label)[0]}", f"{'|' * marker_size} {_labels(label)[1]}",
                           f"{'>' * marker_size} {_labels(label)[2]}")
    lines = text.split("\n")
    out: list[str] = []
    left: list[str] = []
    i = 0
    while i < len(lines):
        if lines[i] != mine:
            out.append(lines[i])
            i += 1
            continue
        sides: dict[str, list[str]] = {"ours": [], "base": [], "theirs": []}
        side = "ours"
        j = i + 1
        while j < len(lines) and lines[j] != other:
            if side == "ours" and lines[j] == common:
                side = "base"
            elif side == "base" and lines[j] == "=" * marker_size:
                side = "theirs"
            else:
                sides[side].append(lines[j])
            j += 1
        if j == len(lines) or side != "theirs":
            left.append(f"line {len(out) + 1}: a conflict this does not read")
            out.extend(lines[i:])
            break
        try:
            out.extend(merge_conflict(sides["base"], sides["ours"], sides["theirs"]))
        except Refused as err:
            left.append(f"line {len(out) + 1}: {err}")
            out.extend(lines[i:j + 1])
        i = j + 1
    return "\n".join(out), left


def key_findings(base: str, ours: str, theirs: str, merged: str) -> list[str]:
    """Where the merged text sets a key otherwise than the three copies settle it, wherever the
    lines stand: a key both sides set differently, one a copy sets twice, or one set otherwise."""
    try:
        copies = [keys(text.split("\n"), side) for text, side in
                  ((base, "the ancestor"), (ours, "our side"), (theirs, "their side"))]
    except Refused as err:
        return [str(err)]
    b, o, t = copies
    out: list[str] = []
    want: dict[str, str] = {}
    for key in sorted(b.keys() | o.keys() | t.keys()):
        try:
            line = _pick(key, b.get(key), o.get(key), t.get(key))
        except Refused as err:
            out.append(str(err))
            continue
        if line is not None:
            want[key] = line
    if out:
        return out
    try:
        got = keys(merged.split("\n"), "the merge")
    except Refused as err:
        return [str(err)]
    for key in sorted(want.keys() | got.keys()):
        if want.get(key) != got.get(key):
            out.append(f"the merge sets {key} as {got.get(key)!r}, the copies settle it as {want.get(key)!r}")
    return out


def merge_texts(base: str, ours: str, theirs: str, label: str,
                marker_size: int = MARKER_SIZE) -> tuple[str, list[str]]:
    """The three copies merged (the module's docstring), and why the merge stays a conflict."""
    with tempfile.TemporaryDirectory(prefix="wz-kconfig-fragment-") as held:
        paths = [pathlib.Path(held, name) for name in ("base", "ours", "theirs")]
        for path, text in zip(paths, (base, ours, theirs)):
            path.write_bytes(text.encode("utf-8"))
        text, status = _text_merge(*paths, label, marker_size)
    left: list[str] = []
    if status:
        text, left = _resolve(text, label, marker_size)
    if not left:
        left = [f"keys: {why}" for why in key_findings(base, ours, theirs, text)]
    return text, left


def merge_files(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path,
                path: str | None, marker_size: int = MARKER_SIZE) -> tuple[int, str | None]:
    """A git merge driver's work: the merge written into `ours` and 0, or with what stays, its
    conflict markers `marker_size` characters long (git's %L), and 1 with why it stays."""
    label = path or str(ours)
    try:
        texts = [p.read_bytes().decode("utf-8") for p in (base, ours, theirs)]
        text, left = merge_texts(*texts, label, marker_size)
    except (OSError, UnicodeDecodeError) as err:
        mine, common, other = _labels(label)
        try:
            subprocess.run(["git", "merge-file", "-q", f"--marker-size={marker_size}", "-L", mine, "-L", common,
                            "-L", other, str(ours), str(base), str(theirs)], check=False, capture_output=True)
        except OSError:
            pass
        return 1, f"{label} is left as git's text merge of the three copies: {err}"
    # Bytes, so no platform turns the profile's line ends into its own.
    ours.write_bytes(text.encode("utf-8"))
    if left:
        return 1, f"{label}: {len(left)} conflict(s) stay: " + "; ".join(left)
    return 0, None


# --- the check ------------------------------------------------------------------------------------


def _tracked(root: pathlib.Path) -> list[str]:
    listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z", "--", PROFILES],
                            capture_output=True, text=True, check=True)
    return sorted(p for p in listed.stdout.split("\0") if p)


def attributed_paths(root: pathlib.Path) -> set[str]:
    """The tracked paths that .gitattributes gives `merge=wz-kconfig-fragment`, as git reads them."""
    listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True, text=True, check=True)
    names = [p for p in listed.stdout.split("\0") if p]
    run = subprocess.run(["git", "-C", str(root), "check-attr", "-z", "--stdin", "merge"],
                         input="\0".join(names) + "\0", capture_output=True, text=True, check=True)
    fields = run.stdout.split("\0")
    return {fields[i] for i in range(0, len(fields) - 2, 3) if fields[i + 2] == DRIVER}


def merge_table(bx_text: str) -> dict:
    """bx.toml read as far as `[land.merge.<BX_MERGE>]`, the table's own lines up to the next header."""
    m = re.search(rf"(?ms)^\[land\.merge\.{re.escape(BX_MERGE)}\]$.*?(?=^\[|\Z)", bx_text)
    return {} if m is None else read_decl_toml(m.group(0))


def declaration_findings(profiles: list[str], attributed: set[str], bx: dict) -> list[str]:
    """Where .gitattributes or `[land.merge.kconfig-fragments]` of bx.toml does not name exactly
    the profiles."""
    out: list[str] = []
    want = set(profiles)
    for p in sorted(want - attributed):
        out.append(f"{p}: .gitattributes does not give it merge={DRIVER}")
    for p in sorted(attributed - want):
        out.append(f"{p}: .gitattributes gives it merge={DRIVER}, but it is no profile")
    decl = bx.get("land", {}).get("merge", {}).get(BX_MERGE)
    if not isinstance(decl, dict):
        return out + [f"{BX_TOML}: no [land.merge.{BX_MERGE}], so the landing queue merges the profiles as text"]
    if decl.get("driver") != BX_DRIVER:
        out.append(f"{BX_TOML}: [land.merge.{BX_MERGE}] driver is {decl.get('driver')!r}, not {BX_DRIVER!r}")
    paths = decl.get("paths")
    if not isinstance(paths, list) or not all(isinstance(p, str) for p in paths):
        return out + [f"{BX_TOML}: [land.merge.{BX_MERGE}] paths is no list of paths"]
    for p in sorted(want - set(paths)):
        out.append(f"{p}: [land.merge.{BX_MERGE}] of {BX_TOML} does not name it")
    for p in sorted(set(paths) - want):
        out.append(f"{p}: [land.merge.{BX_MERGE}] of {BX_TOML} names it, but it is no profile")
    return out


def form_findings(path: str, text: str) -> list[str]:
    """Where a profile is no fragment the driver reads: a line that is no assignment, comment or
    blank line, or a key set twice."""
    out = [f"{path}:{n}: no assignment, comment or blank line: {line[:60]!r}"
           for n, line in enumerate(text.split("\n"), 1) if not is_fragment_line(line)]
    try:
        keys(text.split("\n"), path)
    except Refused as err:
        out.append(str(err))
    return out


def check(root: pathlib.Path = ROOT) -> list[str]:
    profiles = _tracked(root)
    out: list[str] = []
    for path in profiles:
        try:
            out += form_findings(path, (root / path).read_text(encoding="utf-8"))
        except OSError as err:
            out.append(f"{path}: does not read: {err}")
    try:
        bx = merge_table((root / BX_TOML).read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        return out + [f"{BX_TOML}: [land.merge.{BX_MERGE}] does not read: {err}"]
    return out + declaration_findings(profiles, attributed_paths(root), bx)


# --- the replay -----------------------------------------------------------------------------------


def _side(case: dict, side: str, pool: list[str]) -> str:
    lines = list(case["ancestor"])
    for i1, i2, new in reversed(case[side] if side != "ancestor" else []):
        lines[i1:i2] = new
    return "\n".join(pool[i] for i in lines)


def replay_verdict(case: dict, pool: list[str]) -> tuple[bool, str]:
    """Whether git's text merge alone conflicts in the case, and the driver's verdict on it."""
    base, ours, theirs = (_side(case, side, pool) for side in ("ancestor", "ours", "theirs"))
    with tempfile.TemporaryDirectory(prefix="wz-kconfig-replay-") as held:
        paths = [pathlib.Path(held, name) for name in ("base", "ours", "theirs")]
        for path, text in zip(paths, (base, ours, theirs)):
            path.write_bytes(text.encode("utf-8"))
        _text, status = _text_merge(*paths, case["path"], MARKER_SIZE)
    merged, left = merge_texts(base, ours, theirs, case["path"])
    if left:
        return status != 0, "refused"
    return status != 0, "same" if merged == _side(case, "human", pool) else "differs"


def replay(data: dict) -> tuple[dict[str, int], list[str]]:
    counts = {v: 0 for v in VERDICTS}
    mismatches: list[str] = []
    for case in data["cases"]:
        conflicts, verdict = replay_verdict(case, data["pool"])
        counts[verdict] += 1
        if (conflicts, verdict) != (case["text_conflicts"], case["verdict"]):
            mismatches.append(f"{case['merge']} {case['path']}: recorded {case['verdict']} "
                              f"(text conflicts: {case['text_conflicts']}), merged {verdict} "
                              f"(text conflicts: {conflicts})")
    return counts, mismatches


# --- the selftest ---------------------------------------------------------------------------------


def selftest() -> int:
    failures: list[str] = []
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        cases += 1
        if not ok:
            failures.append(name)
            print(f"kconfig_fragment selftest: FAIL {name}: {detail}")

    def refused(name: str, word: str, base: list[str], ours: list[str], theirs: list[str]) -> None:
        try:
            got = merge_conflict(base, ours, theirs)
        except Refused as err:
            expect(f"refused: {name}", word in str(err), err)
        else:
            expect(f"refused: {name}", False, f"it merged: {got}")

    expect("an assignment, an unset key and a comment are read as they are",
           [key_of(x) for x in ("CONFIG_A=y", "CONFIG_N=8", '# CONFIG_B is not set', "# CONFIG_A=y", "#")]
           == [("CONFIG_A", "y"), ("CONFIG_N", "8"), ("CONFIG_B", "is not set"), None, None])
    a, b, c = "CONFIG_A=y", "CONFIG_B=y", "CONFIG_C=y"
    # Red if a switch one side added at a place the other added one too is lost, or ours is not first.
    got = merge_conflict([], [a], [b])
    expect("lines both sides added at one place are both kept, ours first", got == [a, b], got)
    got = merge_conflict([], ["#", "# why a", a], ["#", "# why b", b])
    expect("each side's comment stays with its lines, the separators of both kept",
           got == ["#", "# why a", a, "#", "# why b", b], got)
    got = merge_conflict([], [a, b], [a, c])
    expect("an assignment both sides added at one place is kept once", got == [a, b, c], got)
    refused("a key both sides added at one place with other values", "added on both sides, differently",
            [], ["CONFIG_A=y"], ["CONFIG_A=n"])
    got = merge_conflict([a, b], ["CONFIG_A=n", b], [a, "CONFIG_B=n", c])
    expect("assignments both sides changed at one place merge by key",
           got == ["CONFIG_A=n", "CONFIG_B=n", c], got)
    refused("a key both sides set differently", "set on both sides, differently",
            [a], ["CONFIG_A=n"], ["CONFIG_A=m"])
    refused("comment lines both sides rewrote", "comment lines", ["# one", a], ["# two", a], ["# three", a])
    refused("a side that sets a key twice", "twice", [], [a, a + "x"], [b])

    head = "# a profile\n#\n# why it is what it is\nCONFIG_ROLE_PEER=y\n#\n# the doors\n"
    base = head + "CONFIG_DOOR_1=y\n"
    ours = base + "CONFIG_DOOR_2=y\n"
    theirs = base + "CONFIG_DOOR_3=y\n"
    text, left = merge_texts(base, ours, theirs, "p.conf")
    # Red if two switches added at the end of one profile stay a conflict, or lose the header.
    expect("two switches added at the end merge in the order they were added, the header kept",
           left == [] and text == base + "CONFIG_DOOR_2=y\nCONFIG_DOOR_3=y\n", (text, left))
    text, left = merge_texts(base, ours.replace("CONFIG_ROLE_PEER=y", "CONFIG_ROLE_PEER=n"), theirs, "p.conf")
    expect("a change on one side and an addition on the other both hold",
           left == [] and "CONFIG_ROLE_PEER=n\n" in text and text.endswith("CONFIG_DOOR_2=y\nCONFIG_DOOR_3=y\n"),
           (text, left))
    # Red if a key the two sides set at two places merges silently: git's text merge has no conflict.
    text, left = merge_texts(base, base + "CONFIG_X=y\n", base.replace("#\n# the doors", "CONFIG_X=n\n#\n# the doors"),
                             "p.conf")
    expect("a key both sides added at two places with other values is refused",
           any("CONFIG_X was added on both sides, differently" in why for why in left), (text, left))
    text, left = merge_texts(base, base + "CONFIG_X=y\n", base.replace("#\n# the doors", "CONFIG_X=y\n#\n# the doors"),
                             "p.conf")
    expect("a key both sides added at two places with one value is refused as set twice",
           any("the merge sets CONFIG_X twice" in why for why in left), (text, left))
    with tempfile.TemporaryDirectory(prefix="wz-kconfig-fragment-test-") as held:
        o, x, t = (pathlib.Path(held, n) for n in ("o", "a", "b"))

        def driven(texts: tuple[str, str, str], size: int = MARKER_SIZE) -> tuple[int, str, str | None]:
            for path, body in zip((o, x, t), texts):
                path.write_text(body, encoding="utf-8")
            status, why = merge_files(o, x, t, "p.conf", size)
            return status, x.read_text(encoding="utf-8"), why

        status, text, why = driven((base, ours, theirs))
        expect("the driver writes the merge and ends 0", status == 0 and why is None
               and text == base + "CONFIG_DOOR_2=y\nCONFIG_DOOR_3=y\n", (status, text, why))
        wide = MARKER_SIZE + 2
        status, text, why = driven((base, ours.replace("# why it is", "# ours says"),
                                    theirs.replace("# why it is", "# theirs says")), wide)
        # Red if a conflict that stays is written at another marker size than git asked for (%L).
        expect("a conflict that stays is git's, at the marker size asked for, and the driver ends 1",
               status == 1 and f"{'<' * wide} p.conf (ours)\n# ours says what it is\n" in text
               and "CONFIG_DOOR_2=y\nCONFIG_DOOR_3=y\n" in text and "1 conflict(s)" in (why or ""), (status, text, why))

    expect("a profile in the form has no finding", form_findings("p.conf", base + "\n") == [])
    found = form_findings("p.conf", base + "stray\nCONFIG_DOOR_1=n\n")
    expect("a line no fragment holds and a key set twice are named",
           len(found) == 2 and "p.conf:8" in found[0] and "twice" in found[1], found)
    bx = {"land": {"merge": {BX_MERGE: {"driver": BX_DRIVER, "paths": ["configs/profiles/a.conf"]}}}}
    expect("profiles the attributes and the landing's table both name have no finding",
           declaration_findings(["configs/profiles/a.conf"], {"configs/profiles/a.conf"}, bx) == [])
    found = declaration_findings(["configs/profiles/a.conf", "configs/profiles/b.conf"], {"configs/profiles/a.conf"}, bx)
    # Red if a new profile is left to git's text merge unseen.
    expect("a profile the attributes or the landing's table does not name is named",
           found == ["configs/profiles/b.conf: .gitattributes does not give it merge=wz-kconfig-fragment",
                     "configs/profiles/b.conf: [land.merge.kconfig-fragments] of bx.toml does not name it"], found)

    data = json.loads((ROOT / REPLAY).read_text(encoding="utf-8"))
    counts, mismatches = replay(data)
    for line in mismatches:
        print(f"kconfig_fragment selftest: replay {line}")
    # Red if a merge of the replay comes out other than its recorded verdict.
    expect("every replayed merge has its recorded verdict", not mismatches, len(mismatches))
    landed = [c for c in data["cases"] if c["merge"] == "31ec5127b7"]
    # Red if the profiles the 2026-12-12 landing met in stay a conflict: each is one switch added by
    # each side at the end and one door added by each side to the comment list.
    expect("the five profiles of 31ec5127b7 conflict as text and merge as the person merged them",
           len(landed) == 5 and all(c["text_conflicts"] and c["verdict"] == "same" for c in landed),
           [(c["path"], c["text_conflicts"], c["verdict"]) for c in landed])
    print("kconfig_fragment selftest: replay: " + ", ".join(f"{counts[v]} {v}" for v in VERDICTS)
          + f", {sum(c['text_conflicts'] for c in data['cases'])} of {len(data['cases'])} a text conflict")
    if failures:
        print(f"kconfig_fragment selftest: FAIL {len(failures)} of {cases} cases")
        return 1
    print(f"kconfig_fragment selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--merge", nargs="+", type=pathlib.Path, metavar="PATH",
                      help="the ancestor's, our and their copy, and the file's path")
    parser.add_argument("--marker-size", type=int, default=MARKER_SIZE, metavar="N",
                        help="the size of the conflict markers git asks the merge for (%%L)")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.merge:
        if len(args.merge) not in (3, 4):
            print("kconfig_fragment: FAIL --merge takes O A B and the file's path", file=sys.stderr)
            return 1
        path = args.merge[3].as_posix() if len(args.merge) == 4 else None
        status, why = merge_files(*args.merge[:3], path, args.marker_size)
        if why:
            print(f"kconfig_fragment: FAIL {why}", file=sys.stderr)
        return status
    findings = check(ROOT)
    for line in findings:
        print(f"kconfig_fragment: FAIL {line}")
    if findings:
        return 1
    print(f"kconfig_fragment: PASS -- {len(_tracked(ROOT))} profiles, each a fragment, the driver declared")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
