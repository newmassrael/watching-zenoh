#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y741 (N43) -- a gate must say WHICH register item it answers for.

R311y742 refined the wording, because the first form said "closes" and that was
too narrow to be true. `count_guard_lint.py` IS the measurement for base item
§7.1, and §7.1 is still OPEN -- it reports 53 bare guards, 22 checked, 31 out of
scope every run. A gate like that is exactly what the register needs to find,
and "closes" would have forced it to either lie or stay silent. What the
citation names is the item this gate ANSWERS FOR: it closed the item, or it
stands as the item's standing measurement.

## The problem this is the structural half of

The open-debt register carries ~196 base items. R311y739 re-counted them and
found the count was right, but could only re-establish whether FOUR of them
were still open -- because nothing in the tree points back at a register item.
Deciding "is §7.1 closed?" means re-investigating the tree, which is the same
investigation that was done when the item was first opened. The waste is built
into the arrangement, and it is why that list drifts.

`solo_plane_page_lint.py` already showed the fix: its docstring opens
`R311y621 (§7.14)`, so anyone asking about §7.14 finds the gate that closed it
in one grep. As of R311y740 that convention was followed by 11 of 33 gate
scripts under `scripts/lib` -- a convention nothing enforced.

## What is required

Every gate script's header (first 60 lines, after SPDX / shebang) must open
with a provenance citation:

    R311y<round> (<item>)      e.g. R311y621 (§7.14), R311y736 (N28)

where `<item>` is a §-numbered base item, a carry `N<nn>`, or `CENSUS` for the
domain-census axis. When the gate answers for no register item at all -- and
most predate the register, closing a DEFECT found that round rather than a
listed debt -- the explicit escape hatch:

    R311y<round> (no register item)

The escape hatch is NAMED on purpose. Silence cannot distinguish "this gate
closes nothing" from "nobody wrote it down", and it was that ambiguity, not
the absence of an item, that made the register unmaintainable. Declaring
"nothing" costs one line and is a real answer.

## The citation is checked against the REGISTER (R311y743, carry N48)

R311y741 could only check the SHAPE of a citation, because the register lived
in the operator's notes rather than in the tree — so `(§9.9)` passed. R311y743
moved the carry axis into the atomic store's INVENTORY, the same record type
the 213 atoms already use, under a `debt-` prefix. A `N<nn>` citation is now
resolved against `debt-carry-N<nn>`: naming an item the store does not hold is
a FAIL that prints the id.

Why the store and not a text file: the two debt axes in this project have
opposite drift histories. The atoms are typed, section-bound inventory entries
that four gates re-derive, and four independent re-measurements produced
identical numbers; the register's lists were prose, and R311y739 could
re-establish the open/closed state of four of roughly two hundred. The
difference is the mechanism, not the content.

STILL SHAPE-ONLY: `§N.N` base items and `CENSUS`. The §F base list has not
migrated yet, so a `(§9.9)` citation still passes. That is the remaining half
of N48 and it is stated here rather than implied by silence.

## Baseline, and why it is now EMPTY

R311y741 carried the 22 pre-convention gates in a named baseline because
retrofitting them meant investigating what each closed. R311y742 did that
investigation and it was far cheaper than feared: every one of those files
ALREADY stated what it was for, usually under a heading like "the defect this
closes". Eighteen answered `(no register item)` -- they close a defect found in
their own round, not a listed debt -- and four named an item: `§5.27` twice,
`§7.1` for the count-guard measurement, and `CENSUS` for the domain census.

The baseline stays as a mechanism at size zero rather than being deleted. An
empty set that is still CHECKED in both directions is what stops the list
silently regrowing; deleting it would leave the next hurried gate with nowhere
to be caught. It is NOT an exemption list to add to -- the way off it is the
citation:

  * a script here that now complies      -> FAIL, remove it from the baseline
  * a script here that no longer exists  -> FAIL, remove it from the baseline
  * a script not here that does not comply -> FAIL, name what it answers for

## A new gate cites the round its landing files

The round half names the ledger round a gate came with, and that number is not
known until the gate lands: the landing queue's integrator files the round on
the candidate, with the number the store gives it there (`scripts/file-round.sh`,
the `file-round` action of `bx.toml`'s `[land]`). So a gate written before its
landing has no number to cite. It cites the placeholder `LANDING` in the round's
place, the item half as always, and keeps it: the filing writes no gate. It writes
the round in a row of its own, in `LANDINGS` (`deploy/gate-landings.toml`), a table
the filing writes whole (`--fill`): a row for each gate whose header cites the
placeholder, the row it had or else the round it files (the first, when a landing
files several), and none for a gate that is gone or states its round. A number the
filing wrote into a gate's own text was an edit of a file an item edits, and the
landing queue settles a conflict on a derive output with main's side
(docs/design/derived-values-in-derived-files.md).

The placeholder is a citation here, because on a branch it is the true answer.
On main each one has its row: a placeholder with none is a gate whose landing
filed no round, and the number nobody wrote cannot be told afterwards. The push
of the commit for main runs after the filing, and its gate 1d refuses a commit
that holds one (`--landed <rev>:`, `.githooks/pre-push`). An item whose landing
would file no round for one is refused before it is submitted (`without_round`, asked
by `land_preflight.py`), and not when its turn has come. This mode of the
lint cannot tell a branch from main by the tree it reads, so the refusal is made
there, at the one push that puts a commit on main. A gate's round is
`cited_round`: the one its header states, or its row's.

  python3 scripts/lib/gate_provenance_lint.py [--check]       # the tree's gates
  python3 scripts/lib/gate_provenance_lint.py --emit          # item -> gate rows
  python3 scripts/lib/gate_provenance_lint.py --fill <round>  # the filing's writer
  python3 scripts/lib/gate_provenance_lint.py --landed <rev>: # the commit for main
  python3 scripts/lib/gate_provenance_lint.py --selftest
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import inventory_kinds  # noqa: E402
from git_tree import clean_env  # noqa: E402
import row_table  # noqa: E402  the form of the landings table

# `R<round> (<item>)` where <item> is a §-item, a carry N<nn>, CENSUS, or the
# explicit no-item declaration. Anchored to a citation so a bare round number in
# running prose does not satisfy it.
#
# The round half is deliberately loose. This tree's round ids are not one shape:
# `R290`, `R121d`, `R311n`, `R311di-13` and `R311y740` are all in use, and
# R311y742 found that out the hard way -- a `R311y\d+` form retrofitted 21 of 22
# gates and then reported `feature_implies.py` as undeclared when it had said
# `R311n (no register item)` all along. What this gate is for is the ITEM, so
# the round pattern must not become a second, accidental convention.
#
# R311y750 (N40) — the item half is a comma-separated LIST, not a single item.
# One gate can answer for more than one register entry: the self-report gate
# closes N40 (nothing gated the sweep) and N41 (its vocabulary was guessed) in
# one mechanism, because measuring the vocabulary is what makes the gate
# possible. Citing only one of them would make the other unfindable by `--emit`,
# which is the join the register's open/closed column is supposed to be
# mechanical through. A one-item citation parses exactly as before.
# R311y854 — the item half admits a `debt-<name>` id, not only the carry-N
# subset. The register moved into the store under a `debt-` PREFIX (R311y743),
# and `debt-carry-N<nn>` is one namespace inside it; the others
# (`debt-analysis-surface-parity`, `debt-doc-budget`, `debt-pf-5`, …) had no
# spelling here at all, so a gate closing one of them could only cite
# `(no register item)` — which is false — or invent a duplicate carry number,
# which is the collision this project has already paid for once. Measured: the
# first gate to close a non-carry debt item hit exactly that wall. Resolution
# below checks these against the store the same way, so widening the grammar
# does not widen what can go unresolved.
_ITEM = r"(?:§[^,)]{1,24}|N\d{1,2}|debt-[a-z0-9][a-z0-9-]{1,60}|CENSUS|no register item)"
_ITEMS = rf"\s*\(\s*{_ITEM}(?:\s*,\s*{_ITEM})*\s*\)"

#: The round half of a gate whose landing has not yet given it a number (the
#: module doc's last section). Spelled with characters no round id holds, so it
#: never reads as one.
LANDING = "R<landing>"
PENDING = re.compile(rf"{re.escape(LANDING)}(?={_ITEMS})")

PROVENANCE = re.compile(rf"(?:R\d+[a-z]{{0,3}}(?:-\d+)?\d*|{re.escape(LANDING)}){_ITEMS}")

HEADER_LINES = 60

# EMPTY as of R311y742: all 22 pre-convention gates were retrofitted from what
# each file's own header already said it closed, so the baseline has nothing
# left to carry. It stays as a named, both-directions-checked mechanism rather
# than being deleted -- the next gate written in a hurry lands here or nowhere,
# and an empty set that is still CHECKED is what keeps the list from silently
# regrowing. NOT an exemption list to add to: the way off it is the citation.
BASELINE: set[str] = set()

#: Where the gates are, from the repository's root, and the suffixes of a gate's name.
LIB = Path("scripts") / "lib"
GATE_SUFFIXES = (".py", ".sh")


#: The round each gate's landing filed, for the gates whose header cites `LANDING`: a row table
#: (`row_table.py`), `"<gate file name>" = "<round>"`, which the filing alone writes (`--fill`).
LANDINGS = Path("deploy") / "gate-landings.toml"
LANDINGS_HEAD = (
    "# The round each gate's landing filed, for the gates under scripts/lib whose header cites",
    "# `R<landing>` (scripts/lib/gate_provenance_lint.py, its last section): a row table",
    "# (scripts/lib/row_table.py), `\"<gate file name>\" = \"<round>\"`, sorted by name.",
    "#",
    "# Written whole by the landing's filing (`gate_provenance_lint.py --fill`, which",
    "# scripts/file-round.sh runs), never by hand: the round is a fact of the order in which",
    "# changes reach main, which only the landing knows (docs/design/derived-values-in-derived-files.md).",
)


def is_gate_name(name: str) -> bool:
    """A file name directly under scripts/lib that this lint holds to a citation."""
    return name.endswith(GATE_SUFFIXES) and name != "__init__.py"


def gate_scripts(lib_root: Path) -> list[Path]:
    return sorted(
        (p for p in lib_root.iterdir() if p.is_file() and is_gate_name(p.name)),
        key=lambda p: p.name,
    )


def header(text: str) -> str:
    """The lines a citation is read from."""
    return "".join(text.splitlines(keepends=True)[:HEADER_LINES])


def citation_of(text: str) -> str | None:
    """The item a gate's text answers for, or None when its header carries no citation."""
    m = PROVENANCE.search(header(text))
    if m is None:
        return None
    inner = m.group(0)
    return inner[inner.index("(") + 1 : inner.rindex(")")].strip()


def citation(path: Path) -> str | None:
    """The item this gate answers for, or None when it carries no citation."""
    return citation_of(path.read_text(encoding="utf-8"))


def pending(text: str) -> int:
    """How many citations of a gate's header wait for their landing's round."""
    return len(PENDING.findall(header(text)))


def read_landings(text: str) -> dict[str, int]:
    """The rows of the landings table `text`, gate name -> round; ValueError naming what does
    not read as one."""
    rows: dict[str, int] = {}
    for row in row_table.parse(text).rows:
        if "/" in row.key or not is_gate_name(row.key):
            raise ValueError(f"{LANDINGS}: the row {row.key!r} names no gate's file name")
        if not re.fullmatch(r"[1-9][0-9]*", row.value):
            raise ValueError(f"{LANDINGS}: the row {row.key!r} holds {row.value!r}, no round's number")
        rows[row.key] = int(row.value)
    return rows


def render_landings(rows: dict[str, int]) -> str:
    """The landings table of `rows` (gate name -> round), in the one form its readers take."""
    return row_table.render(row_table.Table(
        LANDINGS_HEAD, tuple(row_table.Row(name, str(number)) for name, number in sorted(rows.items()))))


def cited_round(name: str, text: str, rows: dict[str, int]) -> str | None:
    """The round the gate `name`'s header cites: the one it states, or for a placeholder the
    round of its row; None with no citation, or a placeholder whose landing filed no row yet."""
    m = PROVENANCE.search(header(text))
    if m is None:
        return None
    stated = m.group(0)[: m.group(0).index("(")].rstrip()
    if stated != LANDING:
        return stated
    return f"R{rows[name]}" if name in rows else None


def without_round(texts: dict[str, str], rows: dict[str, int]) -> list[str]:
    """The gates (name -> text) whose placeholder has no row in the landings table `rows`, sorted:
    those the next filing gives its round."""
    return sorted(name for name, text in texts.items() if pending(text) and name not in rows)


def landed_findings(texts: dict[str, str], rows: dict[str, int]) -> list[str]:
    """What refuses a commit for main: each gate `without_round`."""
    return [
        f"{name}: its header cites `{LANDING}` and {LANDINGS} holds no row for it, so it reached "
        f"the commit for main with no round filed for it. Land it with a round "
        f"(`scripts/land.sh --commit <sha> -- <append-round arguments>`), whose filing writes its row"
        for name in without_round(texts, rows)
    ]


def commit_landings(rev: str) -> dict[str, int]:
    """The landings table of a commit (`rev` ends `:`)."""
    shown = subprocess.run(["git", "show", f"{rev}{LANDINGS.as_posix()}"],
                           capture_output=True, text=True, check=True).stdout
    return read_landings(shown)


def commit_gates(rev: str, root: Path | None = None) -> dict[str, str]:
    """The gate scripts of a commit (`rev` ends `:`, as `git show` takes it), by name, of the repository
    at `root` and no other where one is given."""
    env = None if root is None else clean_env()
    commit = rev[:-1]
    listed = subprocess.run(
        ["git", "ls-tree", "--name-only", f"{commit}:scripts/lib"],
        capture_output=True, text=True, check=True, cwd=root, env=env,
    ).stdout.split()
    names = [name for name in listed if is_gate_name(name)]
    # One reader for every blob: a process per gate is a second for a few hundred gates.
    out = subprocess.run(
        ["git", "cat-file", "--batch"],
        input="".join(f"{commit}:scripts/lib/{name}\n" for name in names).encode(),
        capture_output=True, check=True, cwd=root, env=env,
    ).stdout
    return parse_batch(out, names)


def parse_batch(out: bytes, names: list[str]) -> dict[str, str]:
    """The texts `git cat-file --batch` printed for `names`, in order, by name."""
    texts: dict[str, str] = {}
    at = 0
    for name in names:
        eol = out.find(b"\n", at)
        fields = out[at:eol].split() if eol >= 0 else []
        if len(fields) != 3 or fields[1] != b"blob":
            raise OSError(f"scripts/lib/{name} is no blob of the commit: {out[at:eol]!r}")
        size = int(fields[2])
        texts[name] = out[eol + 1 : eol + 1 + size].decode("utf-8", "replace")
        at = eol + 1 + size + 1
    return texts


def filed_landings(texts: dict[str, str], rows: dict[str, int], number: int) -> dict[str, int]:
    """The landings table a filing of round `number` writes over `rows`, for the gates `texts`
    (name -> text): a row for each gate whose header cites the placeholder, the one it had or else
    `number`. The rows of a gate that is gone or now states its round go with it."""
    return {name: rows.get(name, number) for name, text in texts.items() if pending(text)}


def fill_tree(repo_root: Path, number: int) -> int:
    """Write the landings table of the tree at `repo_root` for a filing of round `number`; the
    filing's writer. It writes no gate: a header keeps its placeholder, read through its row."""
    path = repo_root / LANDINGS
    rows = read_landings(path.read_text(encoding="utf-8"))
    texts = {gate.name: gate.read_text(encoding="utf-8") for gate in gate_scripts(repo_root / LIB)}
    filed = filed_landings(texts, rows, number)
    text = render_landings(filed)
    if path.read_text(encoding="utf-8") != text:
        path.write_text(text, encoding="utf-8")
    new = sorted(set(filed) - set(rows))
    print(f"gate-provenance: {LANDINGS} gives R{number} to {len(new)} gate(s)"
          + (f": {', '.join(new)}" if new else "")
          + f", keeps {len(filed) - len(new)} row(s), drops {len(set(rows) - set(filed))}")
    return 0


def landed(rev: str) -> int:
    """Refuse a commit for main that holds a placeholder (pre-push gate 1d)."""
    try:
        texts = commit_gates(rev)
        rows = commit_landings(rev)
    except (subprocess.CalledProcessError, OSError, ValueError) as exc:
        print(f"gate-provenance: FAIL -- the gates of {rev} cannot be read ({exc}); a gate "
              f"that cannot read its input must not pass", file=sys.stderr)
        return 1
    if not texts:
        print(f"gate-provenance: FAIL -- {rev} holds ZERO gate scripts under scripts/lib",
              file=sys.stderr)
        return 1
    findings = landed_findings(texts, rows)
    if findings:
        print("gate-provenance: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        return 1
    print(f"gate-provenance: {len(texts)} gate(s) of {rev} cite a filed round, "
          f"{sum(1 for text in texts.values() if pending(text))} of them through {LANDINGS}")
    return 0


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + repr(detail)}")
        if not ok:
            failures.append(name)

    def gate(cite: str, body: str = "") -> str:
        return f'#!/usr/bin/env python3\n"""{cite} -- a gate.\n"""\n{body}'

    waiting = gate(LANDING + " (no register item)")
    expect("a placeholder citation answers for its item",
           citation_of(waiting) == "no register item", citation_of(waiting))
    two = gate(LANDING + " (debt-pf-5, N43)")
    numbered = gate("R4654 (no register item)", LANDING + " is the spelling\n")
    below = gate("R4654 (no register item)", "\n" * HEADER_LINES + LANDING + " (N43)\n")
    # Red if the filing gives a placeholder no row, moves a row a landing filed before, keeps
    # the row of a gate that is gone or states its round, or reads a placeholder in prose or past
    # the header as a citation.
    rows = filed_landings({"new_gate.py": waiting, "two.sh": two, "kept.py": waiting,
                           "old_gate.py": numbered, "below.py": below},
                          {"kept.py": 4001, "gone.py": 4002, "old_gate.py": 4003}, 4980)
    expect("the filing gives each placeholder with no row the round and keeps the rows it had",
           rows == {"new_gate.py": 4980, "two.sh": 4980, "kept.py": 4001}, rows)
    expect("CONTROL: a placeholder past the header is no citation", pending(below) == 0)
    # Red if the filing writes a gate, or does not write the table the readers take.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / LIB).mkdir(parents=True)
        (root / LANDINGS).parent.mkdir(parents=True)
        (root / LIB / "new_gate.py").write_text(waiting, encoding="utf-8")
        (root / LIB / "old_gate.py").write_text(numbered, encoding="utf-8")
        (root / LANDINGS).write_text(render_landings({"gone.py": 4002}), encoding="utf-8")
        fill_tree(root, 4980)
        expect("the filing leaves every gate as it was",
               (root / LIB / "new_gate.py").read_text(encoding="utf-8") == waiting
               and (root / LIB / "old_gate.py").read_text(encoding="utf-8") == numbered)
        table = (root / LANDINGS).read_text(encoding="utf-8")
        expect("the filing writes the table whole, in its form",
               table == render_landings({"new_gate.py": 4980}), table)
        (root / LANDINGS).unlink()
        try:
            fill_tree(root, 4981)
            expect("a filing with no table is refused", False)
        except OSError:
            expect("a filing with no table is refused", True)
    # Red if a commit for main that holds a placeholder with no row passes, or one with its row
    # (or a numbered one) is refused.
    found = landed_findings({"new_gate.py": waiting, "old_gate.py": numbered}, {})
    expect("a commit for main holding a placeholder with no row is refused, naming the gate",
           len(found) == 1 and found[0].startswith("new_gate.py:"), found)
    expect("the same commit with the gate's row passes",
           landed_findings({"new_gate.py": waiting, "old_gate.py": numbered},
                           {"new_gate.py": 4980}) == [])
    expect("a row of another gate does not stand for the placeholder's",
           len(landed_findings({"new_gate.py": waiting}, {"old_gate.py": 4980})) == 1)
    expect("a gate with no citation is not this check's finding",
           landed_findings({"bare.py": gate("no citation")}, {}) == [])
    # Red if the table does not read back what was written, or reads a row that is no gate's
    # round as one.
    table = render_landings({"b.sh": 7, "a.py": 4980})
    expect("the landings table reads back its rows, sorted by name",
           read_landings(table) == {"a.py": 4980, "b.sh": 7}
           and table.index('"a.py"') < table.index('"b.sh"'), table)
    expect("an empty landings table reads", read_landings(render_landings({})) == {})
    for bad, why in ((table.replace('"7"', '"R7"'), "a round that is not a number"),
                     (table.replace('"b.sh"', '"b.md"'), "a key that is no gate's name"),
                     (table.replace('"4980"', '"0"'), "round zero"),
                     ('"a.py" = "1"\n', "no header")):
        try:
            read_landings(bad)
            expect(f"the landings table refuses {why}", False, bad)
        except ValueError:
            expect(f"the landings table refuses {why}", True)
    # Red if a placeholder is not read through its row, or a stated round through the table.
    expect("a placeholder cites the round of its row",
           cited_round("new_gate.py", waiting, {"new_gate.py": 4980}) == "R4980")
    expect("a placeholder with no row cites no round yet",
           cited_round("new_gate.py", waiting, {}) is None)
    expect("a stated round is the header's, whatever the table holds",
           cited_round("old_gate.py", numbered, {"old_gate.py": 1}) == "R4654")
    # Red if the reader of the commit's blobs mis-cuts one: a blob holding newlines, then the
    # next, and a name the commit does not hold refused rather than read as empty.
    batch = (b"1111 blob 6\na\nb\nc\n\n" + b"2222 blob 3\nxyz\n")
    expect("the commit's blobs are cut by their sizes",
           parse_batch(batch, ["one.py", "two.sh"]) == {"one.py": "a\nb\nc\n", "two.sh": "xyz"},
           parse_batch(batch, ["one.py", "two.sh"]))
    try:
        parse_batch(b"HEAD:scripts/lib/gone.py missing\n", ["gone.py"])
        expect("a name the commit does not hold is refused", False)
    except OSError:
        expect("a name the commit does not hold is refused", True)
    # This file names the placeholder, and only below its header.
    own = Path(__file__).read_text(encoding="utf-8")
    expect("this file's own header holds no placeholder", pending(own) == 0)
    expect("the shell population is read too", is_gate_name("x.sh") and not is_gate_name("x.md")
           and not is_gate_name("__init__.py"))

    print(f"gate-provenance selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def items(cite: str) -> list[str]:
    """The individual register items a citation names (R311y750, N40)."""
    return [part.strip() for part in cite.split(",") if part.strip()]


def complies(path: Path) -> bool:
    return citation(path) is not None


def emit(scripts: list[Path]) -> int:
    """R311y742 (N49) -- walk the citations the OTHER way.

    The lint alone makes every gate declare its item; that is only half of what
    carry N43 wanted. The half that makes the register's open/closed column
    mechanical is being able to ask "which gate answers §7.1?" and get an
    answer without reading 34 files. This prints one `<item>\tTAB\t<script>`
    row per citing gate, sorted, so the register can be joined against the tree
    instead of remembered.

    Gates that answer for no register item are counted but not listed as items
    -- they are the majority and listing them would bury the four that matter.
    """
    rows: list[tuple[str, str]] = []
    none_count = 0
    for p in scripts:
        cite = citation(p)
        if cite is None:
            continue
        if cite == "no register item":
            none_count += 1
            continue
        for item in items(cite):
            rows.append((item, p.name))

    for item, name in sorted(rows):
        print(f"{item}\t{name}")
    print(
        f"# {len(rows)} gate(s) answer for a register item; "
        f"{none_count} declare none; {len(scripts)} scanned",
    )
    return 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 2 and argv[0] == "--landed" and argv[1].endswith(":") and argv[1] != ":":
        return landed(argv[1])
    repo_root = Path(__file__).resolve().parents[2]
    lib_root = repo_root / LIB
    if len(argv) == 2 and argv[0] == "--fill" and argv[1].isdigit() and int(argv[1]) > 0:
        try:
            return fill_tree(repo_root, int(argv[1]))
        except (OSError, ValueError) as exc:
            print(f"gate-provenance: FAIL -- the filing cannot write {LANDINGS} ({exc})",
                  file=sys.stderr)
            return 1
    scripts = gate_scripts(lib_root)

    # A scan that finds nothing must not report green -- the same rule every
    # other gate here follows, and the reason is that an empty population is
    # indistinguishable from total compliance.
    if not scripts:
        print(
            f"gate-provenance: FAIL -- found ZERO gate scripts under {lib_root}. "
            f"A gate that cannot see its subject must not pass.",
            file=sys.stderr,
        )
        return 1

    if argv == ["--emit"]:
        return emit(scripts)
    if argv and argv != ["--check"]:
        print("usage: gate_provenance_lint.py [--check | --emit | --fill <round> | "
              "--landed <rev>: | --selftest]", file=sys.stderr)
        return 2

    # R311y743 (N48) — resolve every carry citation against the store. A gate
    # that cannot read its input must not report green, so an unreadable
    # inventory is a FAIL rather than a skipped check.
    #
    # R311y747 (N54) — AND THIS GATE HAS TWO HALVES WITH DIFFERENT INPUTS, which
    # is what R311y743 did not notice when it added the store read. The SHAPE
    # half reads only the gate scripts; the RESOLUTION half reads the store
    # through `mnemosyne-cli`. Layer C0 runs on the hosted job that DELIBERATELY
    # does not provision that tool -- the install is ~88s and was split out to
    # the Layers A+B job for exactly that reason -- so an unconditional FAIL
    # reddened every hosted run from R311y743 on, while every local run stayed
    # green because a dev box has the tool on PATH.
    #
    # So the halves are armed separately, in this tree's own idiom: absent tool
    # is a SKIP of the RESOLUTION half where nothing provisions it, and a FAIL
    # under `WZ_C0_REQUIRE`, which ci.yml sets on the job that DOES provision it
    # (the same rule as WZ_A3_REQUIRE / WZ_A5_REQUIRE: a lane that skips where
    # its input is provisioned is a provisioning regression wearing a green
    # badge). The shape half runs unconditionally either way -- it never needed
    # the store, and silencing it too would have been the wider hole.
    registered: set[str] | None
    try:
        registered = set(inventory_kinds.debt())
    except Exception as exc:  # noqa: BLE001 - the reason is reported, not swallowed
        if os.environ.get("WZ_C0_REQUIRE"):
            print(
                f"gate-provenance: FAIL -- required (WZ_C0_REQUIRE set) but the "
                f"store inventory cannot be read ({exc}). The citation check "
                f"cannot run, and a gate that cannot read its input must not "
                f"pass where its input is provisioned.",
                file=sys.stderr,
            )
            return 1
        registered = None
        # STDERR, and that is load-bearing rather than a style choice: run-ci
        # invokes this gate with `>/dev/null`, so a skip announced on stdout is
        # a skip nobody can see -- which is the exact shape ("a half that goes
        # quiet reads as a half that passed") this arming exists to avoid.
        # MEASURED: the notice was invisible in the Layer C0 log until it moved
        # here.
        print(
            f"gate-provenance: RESOLUTION HALF SKIPPED -- the store inventory "
            f"is unreadable here ({exc}); the shape half below still runs, and "
            f"the hosted job that provisions mnemosyne-cli runs this half under "
            f"WZ_C0_REQUIRE",
            file=sys.stderr,
        )

    names = {p.name for p in scripts}
    failures = []
    declared = 0
    waiting = []
    rows: dict[str, int] = {}
    try:
        landings_text = (repo_root / LANDINGS).read_text(encoding="utf-8")
        rows = read_landings(landings_text)
        if landings_text != render_landings(rows):
            failures.append(f"{LANDINGS}: not in the form the filing writes (render_landings): "
                            f"its header is LANDINGS_HEAD of this file")
    except (OSError, ValueError) as exc:
        failures.append(f"{LANDINGS} does not read ({exc}); a gate that cannot read its input "
                        f"must not pass")

    for path in scripts:
        text = path.read_text(encoding="utf-8")
        item = citation_of(text)
        ok = item is not None
        if ok:
            declared += 1
        if pending(text) and path.name not in rows:
            waiting.append(path.name)
        # A carry citation must name an item the store actually holds. §-items
        # and CENSUS stay shape-only until the base list migrates.
        if registered is not None and item:
            for one in items(item):
                # R311y854 — two spellings, ONE resolution: a carry number names
                # `debt-carry-N<nn>` and a `debt-<name>` id names itself. Both
                # must be in the store, which is the property this check is for.
                if one.startswith("N") and one[1:].isdigit():
                    expect = f"debt-carry-{one}"
                elif one.startswith("debt-"):
                    expect = one
                else:
                    continue
                if expect not in registered:
                    failures.append(
                        f"{path.name}: cites `{one}`, which the store's debt "
                        f"inventory does not hold. Register it "
                        f"(`add-inventory-entry --id {expect}`) or correct "
                        f"the citation -- a citation nothing can resolve is the "
                        f"shape R311y741 could not catch"
                    )
        if ok and path.name in BASELINE:
            failures.append(
                f"{path.name}: now carries its provenance citation -- remove it "
                f"from BASELINE in this file, so the baseline can only shrink"
            )
        elif not ok and path.name not in BASELINE:
            failures.append(
                f"{path.name}: no provenance citation in the first {HEADER_LINES} "
                f"lines. Open the header with `R311y<round> (<item>)` naming the "
                f"register item this gate closes, or `R311y<round> "
                f"(no register item)` if it closes none; a gate not yet landed "
                f"writes `{LANDING}` for the round, which its landing numbers"
            )

    for stale in sorted(BASELINE - names):
        failures.append(
            f"{stale}: listed in BASELINE but no such gate script exists -- "
            f"remove the stale entry"
        )

    if failures:
        print("gate-provenance: FAIL", file=sys.stderr)
        for f in failures:
            print(f"  - {f}", file=sys.stderr)
        print(
            "\n  A gate that does not name what it closed leaves the open-debt "
            "register unable to tell, mechanically, whether that item is still "
            "open (R311y741, carry N43).",
            file=sys.stderr,
        )
        return 1

    # R311y747 (N54) — the resolution half's state is IN THE OK LINE, not only
    # in the skip notice above it. A reader scanning for the green word must be
    # able to see which halves earned it, or a permanently-skipped half reads as
    # a passing one.
    resolved = (
        f"{len(registered)} debt item(s) registered"
        if registered is not None
        else "citation resolution SKIPPED (no store here)"
    )
    print(
        f"gate-provenance OK -- {declared} of {len(scripts)} gate script(s) "
        f"declare what they answer for; {resolved}; "
        f"{len(BASELINE)} carried from before the convention; "
        f"{sum(1 for name in rows if name in names)} cite their landing's round through {LANDINGS}; "
        f"{len(waiting)} wait for their landing's round"
        + (f" ({', '.join(waiting)})" if waiting else "")
    )
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
