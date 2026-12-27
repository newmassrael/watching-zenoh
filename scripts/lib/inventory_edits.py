# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- changes of the store's inventory written down as DATA, so they
can travel in a commit.

A lane does not write the store, and its change can still make an entry of the inventory untrue (a
debt it repays, a line an entry cites that it deletes) or owe a new one. It commits the change as

    docs/rounds/pending/<slug>.inventory.toml

    [[inventory_set]]
    id         = "<an entry's id>"
    reason_old = '''<a part of its reason>'''
    reason_new = '''<what stands there instead>'''
    status_old = "active"                 # these two, or neither
    status_new = "deprecated"

    [[inventory_add]]
    id      = "<an id the inventory lacks>"
    status  = "active"                    # active, deprecated or reserved
    reason  = '''<why>'''
    source  = "<where it comes from>"     # may be left out
    section = "<a section id>"            # may be left out

any number of either, applied in the order they stand, and `scripts/file-round.sh` applies them where
the landing files its rounds (`round_descriptor.py append`), with the store's own primitives.

`reason_old` stands in the reason exactly ONCE where it is applied. That is what keeps two items that
change one entry apart: of two that change different parts both hold, and of two that change one part
the second finds its text gone and is refused, where a whole new reason would have written over the
first without a word. The line ends around a text are not part of it.

It is a file of its own, beside a round's descriptor and never in it: a round no open item holds is left
out of the filing by the next one `land.sh` writes on its branch (`leaves`, `round_descriptor.py`), and a
lane's edits must stay. An edit file is left out only when main has held its path, since the filing
deletes what it applies.

The reasons are read as the filing will leave them by `reason_citation_gate.py` (`pending`), so a
change that deletes a line and the entry's citation of it is one commit.

    inventory_edits.py --selftest
"""

from __future__ import annotations

import re
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
import toml_lines  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402

FOLDER = "docs/rounds/pending/"
SUFFIX = ".inventory.toml"
SET, ADD = "inventory_set", "inventory_add"
#: The key under which a round's descriptor names files beside it that the filing takes out and does not file.
LEAVES = "leaves"
#: The keys of each table: those it must have, and those it may.
KEYS = {
    SET: (("id", "reason_old", "reason_new"), ("status_old", "status_new")),
    ADD: (("id", "status", "reason"), ("source", "section")),
}
STATUSES = ("active", "deprecated", "reserved")
#: The longest text one argument of a program holds on Linux (MAX_ARG_STRLEN less its closing zero):
#: the store's primitives take a reason as one argument.
ONE_ARGUMENT = 32 * 4096 - 1

Entries = dict[str, dict]


@dataclass(frozen=True)
class Edit:
    path: Path
    text: str
    table: int
    kind: str
    fields: dict[str, str]

    @property
    def id(self) -> str:
        return self.fields["id"]

    def at(self, key: str) -> str:
        """`<path>:<line> (<key>)` of one of the edit's keys."""
        return f"{self.path}:{toml_lines.line_of(self.text, key, table=self.table)} ({key})"

    def written(self) -> tuple[str, str]:
        """The key of the reason text the edit writes, and the text."""
        key = "reason_new" if self.kind == SET else "reason"
        return key, self.fields[key]


def is_edits(path: str) -> bool:
    return path.startswith(FOLDER) and path.endswith(SUFFIX)


def leaves(text: str) -> list[str]:
    """The files beside it a round's descriptor names under `LEAVES`; none of one that does not read, which the
    filing refuses for that."""
    try:
        named = read_decl_toml(text).get(LEAVES)
    except ValueError:
        return []
    return [name for name in named if isinstance(name, str)] if isinstance(named, list) else []


def left_out(paths: list[Path]) -> dict[Path, Path]:
    """Those of the files of a landing that a round's descriptor among them leaves out, each with that descriptor."""
    by: dict[Path, Path] = {}
    for path in paths:
        if path.name.endswith(SUFFIX):
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, ValueError):
            continue
        for name in leaves(text):
            by.setdefault(path.parent / name, path)
    return {path: by[path] for path in paths if path in by}


def pending(root: Path) -> list[Path]:
    """The edit files of a tree the filing applies, in the order it takes them."""
    files = sorted((root / FOLDER).glob("*.toml"), key=lambda path: path.name.encode())
    out = left_out(files)
    return [path for path in files if path.name.endswith(SUFFIX) and path not in out]


def _refusal(kind: str, given: dict) -> tuple[str, str] | None:
    """The key a table is refused for, and why; None when it is an edit."""
    must, may = KEYS[kind]
    for key in given:
        if key not in must + may:
            return key, f"`{key}` is no key of [[{kind}]]; it takes {', '.join(must + may)}"
    for key in must:
        if key not in given:
            return key, f"`{key}` is missing"
    for key, value in given.items():
        if not isinstance(value, str) or "\0" in value:
            return key, f"`{key}` must be a string"
        if not value.strip() and key != "reason_new":
            return key, f"`{key}` is empty"
        if key.startswith("status") and value not in STATUSES:
            return key, f"`{value}` is no status; it is one of {', '.join(STATUSES)}"
    if re.search(r"\s", given["id"]):
        return "id", "an id holds no white space"
    if kind == SET:
        if ("status_old" in given) != ("status_new" in given):
            return next(k for k in given if k.startswith("status")), "`status_old` and `status_new` come together"
        if given["reason_old"].strip("\n") == given["reason_new"].strip("\n"):
            return "reason_new", "`reason_new` is `reason_old`: say in the reason why the entry changes"
    return None


def read(path: Path) -> tuple[list[Edit], list[str]]:
    """The edits of a file in the order they stand, and each table or file refused, by its line."""
    try:
        text = path.read_bytes().decode("utf-8")
        data = read_decl_toml(text)
    except (OSError, ValueError) as err:
        return [], [f"{path}: cannot be read as TOML: {err}"]
    headers = toml_lines.tables(text)
    if set(data) - set(KEYS) or not headers or len(headers) != sum(
            len(rows) for rows in data.values() if isinstance(rows, list)):
        return [], [f"{path}: holds [[{SET}]] and [[{ADD}]] tables, at least one of them, and nothing else"]
    rows = {kind: iter(data.get(kind, [])) for kind in KEYS}
    edits: list[Edit] = []
    refused: list[str] = []
    for kind, line in headers:
        given = next(rows[kind])
        edit = Edit(path, text, line, kind, given)
        said = _refusal(kind, given)
        if said is not None:
            refused.append(f"{edit.at(said[0])}: {said[1]}")
            continue
        edits.append(Edit(path, text, line, kind, {key: value.strip("\n") for key, value in given.items()}))
    return edits, refused


def _set(now: Entries, edit: Edit, before: str) -> tuple[str, str] | None:
    entry = now.get(edit.id)
    if entry is None:
        return "id", f"`{edit.id}` is no entry of the inventory"
    given = edit.fields
    if "status_old" in given and entry.get("status") != given["status_old"]:
        return "status_old", f"`{edit.id}` is {entry.get('status')}{before}, not {given['status_old']}"
    reason = entry.get("reason") or ""
    held = reason.count(given["reason_old"])
    if held != 1:
        return "reason_old", (f"this text is not in the reason of `{edit.id}`{before}: read it again" if held == 0
                              else f"this text is in the reason of `{edit.id}`{before} {held} times: write more of it")
    reason = reason.replace(given["reason_old"], given["reason_new"])
    if not reason.strip():
        return "reason_new", f"the reason of `{edit.id}` would be empty"
    now[edit.id] = {**entry, "status": given.get("status_new", entry.get("status")), "reason": reason}
    return None


def _add(now: Entries, sections: set[str] | None, edit: Edit, before: str) -> tuple[str, str] | None:
    if edit.id in now:
        return "id", f"`{edit.id}` is an entry of the inventory already{before}"
    given = edit.fields
    entry = {"status": given["status"], "reason": given["reason"]}
    if "source" in given:
        entry["source"] = given["source"]
    if "section" in given:
        entry["section_ref"] = given["section"].removeprefix("§")
        if sections is not None and entry["section_ref"] not in sections:
            return "section", f"names no section: '{entry['section_ref']}'"
    now[edit.id] = entry
    return None


def applied(entries: Entries, edits: list[Edit], sections: set[str] | None = None) -> tuple[Entries, list[str]]:
    """The inventory as the edits leave it, and each edit refused, by its line. The sections an entry may
    name are not asked where `sections` is None."""
    now = dict(entries)
    refused: list[str] = []
    moved: set[str] = set()
    for edit in edits:
        before = " as the edits before this one leave it" if edit.id in moved else ""
        said = _set(now, edit, before) if edit.kind == SET else _add(now, sections, edit, before)
        if said is None and (long := len(now[edit.id]["reason"].encode("utf-8"))) > ONE_ARGUMENT:
            said = edit.written()[0], (f"the reason of `{edit.id}` would be {long} bytes, and the store takes at most "
                                       f"{ONE_ARGUMENT} in one call: shorten it")
        if said is not None:
            refused.append(f"{edit.at(said[0])}: {said[1]}")
        else:
            moved.add(edit.id)
    return now, refused


def calls(before: Entries, after: Entries) -> list[tuple[str, list[str]]]:
    """What `mnemosyne-cli` is given to take the inventory from `before` to `after`: an id and its
    arguments, one call an entry."""
    out: list[tuple[str, list[str]]] = []
    for entry_id, entry in after.items():
        if entry_id not in before:
            args = ["add-inventory-entry", "--id", entry_id, "--status", entry["status"], "--reason", entry["reason"]]
            for flag, key in (("--source", "source"), ("--section", "section_ref")):
                args += [flag, entry[key]] if key in entry else []
        elif entry != before[entry_id]:
            args = ["set-inventory-status", "--id", entry_id, "--status", entry["status"], "--reason", entry["reason"]]
        else:
            continue
        out.append((entry_id, args))
    return out


def as_filed(rows: list[dict], root: Path) -> tuple[list[dict], list[str]]:
    """The rows of `mnemosyne-cli query --list-inventory --json` as the filing of the tree's edit files
    will leave them, and what it would refuse."""
    edits: list[Edit] = []
    refused: list[str] = []
    for path in pending(root):
        found, said = read(path)
        edits += found
        refused += said
    if not edits:
        return rows, refused
    after, said = applied({row["id"]: row for row in rows}, edits)
    return [{**entry, "id": entry_id} for entry_id, entry in after.items()], refused + said


def arms(root: Path, arm: Callable[[str, bool, object], None]) -> None:
    """The refusals and the happy path, in `root`, each told to `arm`."""
    folder = root / FOLDER
    folder.mkdir(parents=True)
    entries: Entries = {
        "debt-a": {"status": "active", "source": "s", "reason": "OPEN: one, two and one."},
        "debt-b": {"status": "active", "reason": "OPEN."},
    }

    def edits_of(text: str, name: str = "x") -> tuple[list[Edit], list[str]]:
        path = folder / f"{name}{SUFFIX}"
        path.write_text(text, encoding="utf-8")
        return read(path)

    def after(text: str, sections: set[str] | None = None) -> tuple[Entries, list[str]]:
        edits, refused = edits_of(text)
        now, said = applied(entries, edits, sections)
        return now, [line.removeprefix(f"{folder / ('x' + SUFFIX)}:") for line in refused + said]

    change = "[[inventory_set]]\nid = \"debt-a\"\nreason_old = '''{}'''\nreason_new = '''{}'''\n"
    close = 'status_old = "active"\nstatus_new = "deprecated"\n'
    add = "[[inventory_add]]\nid = \"debt-c\"\nstatus = \"active\"\nreason = '''\nOPEN: c.\n\n[[inventory_set]]\n'''\n"

    now, said = after("# why\n" + change.format("OPEN: one", "PAID: one") + close + add + 'section = "§a/b"\n', {"a/b"})
    arm("a part of a reason, a status and a new entry are applied", not said and now == {
        "debt-a": {"status": "deprecated", "source": "s", "reason": "PAID: one, two and one."},
        "debt-b": entries["debt-b"],
        "debt-c": {"status": "active", "reason": "OPEN: c.\n\n[[inventory_set]]", "section_ref": "a/b"}}, (now, said))
    arm("the inventory it was given is left as it was", entries["debt-a"]["status"] == "active" and len(entries) == 2,
        entries)
    arm("each entry is one call, and one that is as it was none", calls(entries, now) == [
        ("debt-a", ["set-inventory-status", "--id", "debt-a", "--status", "deprecated", "--reason",
                    "PAID: one, two and one."]),
        ("debt-c", ["add-inventory-entry", "--id", "debt-c", "--status", "active", "--reason",
                    "OPEN: c.\n\n[[inventory_set]]", "--section", "a/b"])], calls(entries, now))
    now, said = after(change.format("two", "three") + change.format("three and", "3 and"))
    arm("an edit reads the reason as the one before it left it", not said
        and now["debt-a"]["reason"] == "OPEN: one, 3 and one.", (now, said))
    now, said = after(change.format(", two", ""))
    arm("a part is taken out by an empty `reason_new`", not said and now["debt-a"]["reason"] == "OPEN: one and one.",
        (now, said))

    long = "x" * ONE_ARGUMENT
    refusals: list[tuple[str, str, str]] = [
        ("a text the reason lacks", change.format("four", "4"), "3 (reason_old): this text is not in the reason"),
        ("a text the reason holds twice", change.format("one", "1"), "3 (reason_old): this text is in the reason of "
                                                                      "`debt-a` 2 times"),
        ("a part another edit changed", change.format("two", "2") + change.format("two", "II"),
         "7 (reason_old): this text is not in the reason of `debt-a` as the edits before this one leave it"),
        ("an entry that is not there", change.format("two", "2").replace("debt-a", "debt-z"), "2 (id): `debt-z` is no entry"),
        ("an entry added after it", change.format("OPEN", "PAID").replace("debt-a", "debt-c") + add, "2 (id): `debt-c` is no entry"),
        ("a status it does not have", change.format("two", "2") + close.replace("active", "reserved"),
         "5 (status_old): `debt-a` is active, not reserved"),
        ("one status of the two", change.format("two", "2") + 'status_new = "active"\n', "5 (status_new): `status_old` and"),
        ("a status that is none", change.format("two", "2") + close.replace("deprecated", "closed"),
         "6 (status_new): `closed` is no status"),
        ("an edit that changes nothing", change.format("two", "two"), "4 (reason_new): `reason_new` is"),
        ("a reason emptied", change.format("OPEN: one, two and one.", ""), "4 (reason_new): the reason of `debt-a` would be"),
        ("a reason one call cannot hold", change.format("two", long), "4 (reason_new): the reason of `debt-a` would be "),
        ("an entry added twice", add + add, "10 (id): `debt-c` is an entry of the inventory already as the edits"),
        ("an entry that is there", add.replace("debt-c", "debt-b"), "2 (id): `debt-b` is an entry of the inventory already"),
        ("a section that is none", add + 'section = "a/c"\n', "9 (section): names no section: 'a/c'"),
        ("an id holding white space", add.replace("debt-c", "debt c"), "2 (id): an id holds no white space"),
        ("a key that is missing", add.replace('status = "active"\n', ""), "1 (status): `status` is missing"),
        ("a key the next table has", add.replace('status = "active"\n', "") + add.replace("debt-c", "debt-d"),
         "1 (status): `status` is missing"),
        ("a key it does not know", add + 'modality = "must"\n', "9 (modality): `modality` is no key"),
        ("a value that is no string", add.replace('"active"', "7"), "3 (status): `status` must be a string"),
        ("a text that is empty", add + 'source = " "\n', "9 (source): `source` is empty"),
    ]
    for name, text, want in refusals:
        now, said = after(text, {"a/b"})
        arm(f"{name} is refused by its line", len(said) == 1 and said[0].startswith(want), said)
    # Red when the bound counts characters, or refuses the longest reason the store takes.
    now, said = after("[[inventory_add]]\nid = \"d\"\nstatus = \"active\"\nreason = \"" + long + "\"\n")
    arm("CONTROL: the longest reason one call holds is taken", not said, said)
    now, said = after("[[inventory_add]]\nid = \"d\"\nstatus = \"active\"\nreason = \"" + long[1:] + "é\"\n")
    arm("its length is counted in bytes", len(said) == 1 and f"{ONE_ARGUMENT + 1} bytes" in said[0], said)

    for name, text in (("no table", "# nothing\n"), ("a round's key", 'impact = ["a"]\n' + add),
                       ("another table", add + "[[inventory_remove]]\nid = \"debt-a\"\n"),
                       ("a table that is not one of several", "[inventory_add]\nid = \"debt-c\"\n")):
        edits, said = edits_of(text)
        arm(f"a file with {name} is refused whole", not edits and len(said) == 1 and "and nothing else" in said[0], said)
    edits, said = edits_of("[[inventory_add]\n")
    arm("a file that is no TOML is refused", not edits and len(said) == 1 and "cannot be read as TOML" in said[0], said)

    edits_of(change.format("two", "2"))
    edits_of(change.format("2", "II"), "y")
    (folder / "x.toml").write_text("impact = []\n", encoding="utf-8")
    rows = [{"id": entry_id, "section_ref": None, **entry} for entry_id, entry in entries.items()]
    got, said = as_filed(rows, root)
    arm("a tree's edit files are read in the order of their names, and its rounds are not", not said
        and [row["reason"] for row in got] == ["OPEN: one, II and one.", "OPEN."] and got[0]["id"] == "debt-a", (got, said))
    edits_of(change.format("four", "4"), "y")
    got, said = as_filed(rows, root)
    arm("one the filing would refuse is said where the tree is read", len(said) == 1 and "y.inventory.toml:3" in said[0], said)
    # Red when edits main applied are applied again where the tree is read, or when a round is one of them.
    (folder / "x.toml").write_text('impact = ["a"]\nleaves = ["y.inventory.toml", "w.toml"]\n', encoding="utf-8")
    got, said = as_filed(rows, root)
    arm("one a round's descriptor leaves out is not applied", not said and got[0]["reason"] == "OPEN: one, 2 and one.",
        (got, said))
    (folder / "x.toml").write_text("leaves = [\n", encoding="utf-8")
    got, said = as_filed(rows, root)
    arm("CONTROL: one a descriptor that does not read would leave out is", len(said) == 1, said)
    for path in pending(root):
        path.unlink()
    arm("CONTROL: with none the rows are as they were", as_filed(rows, root) == (rows, []), as_filed(rows, root))


def selftest() -> int:
    told: list[bool] = []

    def arm(name: str, ok: bool, detail: object) -> None:
        told.append(ok)
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {detail}"))

    with tempfile.TemporaryDirectory() as tmp:
        arms(Path(tmp), arm)
    print(f"inventory_edits selftest: {told.count(True)}/{len(told)} arm(s) pass")
    return 0 if all(told) else 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    print(__doc__, file=sys.stderr)
    sys.exit(2)
