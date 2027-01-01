#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4800 (debt-pico-preset-table-in-code) -- the code of the pico C library does not depend on the
capacities its build states: a size case built with every bound at the build's defaults and built
again with every bound at an MCU image's values holds the same text, function by function.

## Why this exists

A capacity is data. A build states how many rows a table holds (`deploy/wz-config.toml`, the
`bound` limits, set through Kconfig as `WZ_LIMIT_*`), and the memory the tables take grows with
it; the code that walks a table is the same whatever its length, as lwIP's code is the same for
any `MEMP_NUM_*` and zenoh-pico's for any of its constants. Only then does the owner's rule of
2026-12-01 hold for code as it holds for memory: a session opens at its build's values, an MCU
image saves memory through its own Kconfig, and a generous host build pays in RAM and not in code.
A table whose capacity is a const generic its methods are compiled under is code of that capacity:
the compiler unrolls a walk of one row, folds a bound into an instruction, and drops a branch a
table of one never takes, so the text a size case measures moves when a capacity does. Measured on
2026-12-01: the pico preset's bounds raised to the build's defaults moved the Windows twin's text
by 3,311 bytes over 38 functions, and the size ceilings set under the small values read that as
growth.

## What is read

Each case of capability_cost_gate.py the table names (`deploy/capacity_text.json`, `cases`) is
built twice, each in a target directory of its own, with the case's own limits and policies (its
ABI's preset, `capability_cost_gate.case_limits`) except its `bound` limits:

  large  every bound at the build's default (no `WZ_LIMIT_*` of a bound stated): what a host
         build that states nothing holds, the Windows library's form;
  small  every bound at the value the table's `small` Kconfig fragment gives it (an MCU image's
         `prj.conf`, read with the pinned kconfiglib over the generated Kconfig with the switch
         an MCU image's own Kconfig turns on, WZ_LIMITS_NO_OS: a bound the fragment leaves
         unstated takes the default of a target with no operating system, as that image does).

A parameter (a batch size, a timeout) is a protocol's number and not a table's length, so it is
left as the case states it. Bytes and not instructions are compared: read instruction by
instruction with the numbers taken out, four functions in five of the Windows twin differed on
2026-12-01, through register choices and copies that follow a larger layout, which says nothing a
size reads; the bytes are what the size ledger and the packaged library carry. Each build's defined text symbols are read with `nm -S -C` and summed
by name, the name with every integer argument of a generic list replaced by `N` (`key`): a
function instantiated at the capacity (`pin_subscribers::<100>` and `::<1>`) is one function,
and only what its code does differently is a difference. A function's DIFFERENCE is its large
build's bytes less its small build's.

## The structures a capacity turns on

A few tables are found by a walk while they are short and by a structure of their own once a build
lets them be long (a tree of ids, blocks past the first rows). Such a structure is code of the
builds whose bound passes its threshold, and no body over a slice takes it back. It is a row of
`structures`, one for the structure and not one for each body it grows:

  const  the bool the code asks, in `file`: read from the source, its expression of comparisons
         `caps::LIMIT > THRESHOLD`, other consts of the file and `cfg!`;
  past   each limit that expression compares, or each sum of limits (`A + B`, in the source's
         order), and the threshold it is compared with;
  bodies the functions the structure is charged to, by their paths with no generic argument: a path
         that ends in `::` names every function under it, any other that one and its closures. A
         function of another crate's that is the structure's only by a closure it is made over is
         named whole, as the gate prints it;
  bytes  per case, the most their differences may add up to, each taken without its sign. `null` is
         not filled yet: the check fails with the value its run reads, which is committed.

A row is refused where the source has no such const, compares other limits or other thresholds than
the row says, or is not turned on by the large vector and off by the small one; and where a limit is
no bound, which both vectors hold at one value. A `cfg!` is what a build's features say, which this
gate does not read: the const may then be on in the large build, and must be off in the small one
whatever the features are. `cfg!(test)` is off, as no case is a test.

`--measure` builds a third vector, `held`: the large one with each limit of the structures at its
threshold, so that none is turned on. Large less held is what the structures cost, by function and
with what was inlined into their callers; held less small is what depends on a capacity for no
structure's sake, which is to be given one body.

## The verdict

Every function whose difference is not zero is a finding unless a structure is charged with it or the
table carries it (`carried`, per case, the absolute difference allowed and the name of its reason
among `whys`, which says how it is known), and so is a structure past
its bytes, and a carried function whose difference grew past its row: a row is never raised. A row that carries more than its function
differs by now is printed as a tighter row and refused nothing, so a landing that takes a function
off a capacity is never made red for it (the inline copies gate prints its tighter rows the same
way); the table is lowered in that commit or the next. A case that builds no text, or a table that names a case the cost gate does not have,
fails. Zero carried rows and zero findings is the end state: the rows of the structures stay, each as
low as the structure is.

    capacity_text_gate.py --check [--shards N --shard K | --part P] [CASE...]
    capacity_text_gate.py --measure [...]   print what the structures cost and what differs for no
                                            structure's sake, grade nothing
    capacity_text_gate.py --selftest
"""

from __future__ import annotations

import argparse
import collections
import json
import pathlib
import re
import sys
import tempfile
from typing import Iterable, Mapping

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import capability_cost_gate as cost  # noqa: E402
import symbol_listing  # noqa: E402

TABLE = ROOT / "deploy" / "capacity_text.json"
KCONFIG_ROOT = ROOT / "deploy" / "Kconfig"
#: The two capacity vectors, in the order a difference is taken (large less small).
VECTORS = ("large", "small")
#: The vector of `--measure` between them: the large one with no structure turned on.
HELD = "held"
#: The text symbol types `nm` prints: global and local code, weak code.
TEXT_TYPES = frozenset("tTwW")
#: An integer that is a whole argument of a generic list: `<100>`, `<T, 4>`, `<16, Static>`.
GENERIC_INT = re.compile(r"(?<=[<,]) ?\d+(?=\s*[,>])")
#: The hash rustc's legacy mangling leaves on a demangled name.
LEGACY_HASH = re.compile(r"::h[0-9a-f]{16}$")


def key(name: str) -> str:
    """`name` with every integer argument of a generic list replaced by `N` and its hash taken
    off: one key for a function at every capacity."""
    return GENERIC_INT.sub(lambda m: (" " if m.group(0).startswith(" ") else "") + "N",
                           LEGACY_HASH.sub("", name))


def text_by_key(nm_lines: Iterable[str]) -> dict[str, int]:
    """The bytes of each key's defined text symbols, from `nm -S -C --defined-only` lines."""
    sizes: collections.Counter[str] = collections.Counter()
    for line in nm_lines:
        parts = line.split(None, 3)
        if len(parts) == 4 and parts[2] in TEXT_TYPES:
            try:
                sizes[key(parts[3])] += int(parts[1], 16)
            except ValueError:
                continue
    return dict(sizes)


def differences(large: Mapping[str, int], small: Mapping[str, int]) -> dict[str, int]:
    """Each key whose bytes differ between the builds, to the large build's bytes less the small's."""
    out = {}
    for name in set(large) | set(small):
        delta = large.get(name, 0) - small.get(name, 0)
        if delta:
            out[name] = delta
    return out


def tighter_rows(case_id: str, diffs: Mapping[str, int], carried: Mapping[str, int]) -> list[str]:
    """The rows that carry more than the difference they name now: printed so the commit that
    took the bytes back, or the next one, lowers or drops them. Not a finding: a landing that
    takes a function off a capacity is never refused for it, as the inline copies gate prints a
    tighter row and refuses none."""
    out = []
    for name, row in sorted(carried.items()):
        now = abs(diffs.get(name, 0))
        if now < row:
            out.append(f"{case_id}: {name}: carried at {row}, differs by {now} now: "
                       + ("drop the row" if now == 0 else f"lower the row to {now}"))
    return out


def path_of(name: str) -> str:
    """The path of a function with no generic argument, through the type it is a method of:
    `<a::B<T> as c::D>::f::<U>` is `a::B::f`."""
    import size_ledger_gate  # noqa: PLC0415 -- the one reader of a demangled name's generics

    plain = size_ledger_gate.generic_key(name)
    method = re.match(r"<(?:&(?:mut )?)?(.*?)(?: as .*?)?>(::.*)$", plain)
    return method.group(1) + method.group(2) if method else plain


def claims(body: str, path: str) -> bool:
    """Whether the entry `body` of a structure names the function at `path`."""
    if body.endswith("::"):
        return path.startswith(body)
    return path == body or path.startswith(body + "::{closure")


def structure_of(name: str, structures: Iterable[Mapping]) -> str | None:
    """The structure charged with the function `name`: the one whose entry says the most of its
    path, so that a function named alone is its structure's in a module that is another's."""
    path = path_of(name)
    held = [(len(body), row["name"]) for row in structures for body in row["bodies"]
            if body == name or claims(body, path)]
    return max(held)[1] if held else None


def split(diffs: Mapping[str, int], structures: Iterable[Mapping]) -> tuple[dict[str, int], dict[str, int]]:
    """(the differences no structure is charged with, what each structure is charged with in all)."""
    structures = list(structures)
    rest: dict[str, int] = {}
    charged = {row["name"]: 0 for row in structures}
    for name, delta in diffs.items():
        owner = structure_of(name, structures)
        if owner is None:
            rest[name] = delta
        else:
            charged[owner] += abs(delta)
    return rest, charged


def grade_structures(case_id: str, charged: Mapping[str, int],
                     structures: Iterable[Mapping]) -> tuple[list[str], list[str]]:
    """(the findings, the notes) of a case's structures against the bytes their rows allow."""
    findings, notes = [], []
    for row in structures:
        now, most = charged[row["name"]], row["bytes"][case_id]
        if most is None:
            findings.append(f"{case_id}: the structure `{row['name']}` has no bytes yet: it takes {now}")
        elif now > most:
            findings.append(f"{case_id}: the structure `{row['name']}` takes {now} bytes, past its row of {most}")
        elif now < most:
            notes.append(f"{case_id}: the structure `{row['name']}`: {most} allowed, {now} taken now: "
                         f"lower the row to {now}")
    return findings, notes


class Unread(ValueError):
    """A const whose expression this gate does not read."""


#: What joins the limits of a sum in `past`.
SUM = " + "

#: The words of a const's expression.
WORDS = re.compile(r"\s*(?:(\|\||&&|[()>+])|(\d[\d_]*)(?:[ui](?:\d+|size))?\b|((?:\w+::)*\w+))")


def without_forms(text: str) -> str:
    """`text` with each `cfg!(..)` of it a word: `off_form` for `cfg!(test)`, which no case is, and
    `some_form` for any other, which the features decide."""
    while (at := text.find("cfg!(")) >= 0:
        depth, end = 0, at
        for end in range(at + 4, len(text)):
            depth += (text[end] == "(") - (text[end] == ")")
            if depth == 0:
                break
        form = "off_form" if "".join(text[at:end + 1].split()) == "cfg!(test)" else "some_form"
        text = f"{text[:at]}{form}{text[end + 1:]}"
    return text


class ConstReader:
    """Reads a bool const of a Rust source in a build whose limits are `limits` (id to value): `value`
    answers `True`, `False`, or `None` where a `cfg!` decides; `past` is then each limit compared and
    its threshold. What it does not read is refused and never passed over."""

    def __init__(self, source: str, limits: Mapping[str, int]) -> None:
        self.source = re.sub(r"//[^\n]*", "", source)
        self.limits = limits
        self.past: dict[str, int] = {}
        self.reading: list[str] = []

    def value(self, name: str) -> bool | None:
        got = self._const(name)
        if not (got is None or isinstance(got, bool)):
            raise Unread(f"`{name}` is no bool")
        return got

    def _const(self, name: str) -> object:
        """The value of the file's const `name`: a bool, `None`, an int, or the id of a limit."""
        held = re.findall(rf"\bconst\s+{re.escape(name)}\s*:\s*[\w:]+\s*=\s*([^;]*);", self.source)
        if len(held) != 1:
            raise Unread(f"the file has {len(held)} const(s) `{name}`")
        if name in self.reading:
            raise Unread(f"`{name}` names itself")
        self.reading.append(name)
        words, at = [], 0
        text = without_forms(held[0]).strip()
        while at < len(text):
            word = WORDS.match(text, at)
            if word is None:
                raise Unread(f"`{name}`: `{text[at:at + 30]}` is not read")
            words.append(word)
            at = word.end()
        got, rest = self._any([next(g for g in w.groups() if g is not None) for w in words])
        if rest:
            raise Unread(f"`{name}`: `{' '.join(rest)}` is not read")
        self.reading.pop()
        return got

    def _any(self, words: list[str]) -> tuple[object, list[str]]:
        return self._joined(words, "||", True, lambda w: self._joined(w, "&&", False, self._compared))

    def _joined(self, words: list[str], sign: str, wins: bool, part) -> tuple[object, list[str]]:
        """Parts joined by `sign`, whose value is `wins` where one's is, and unknown where one is that
        would decide it."""
        got, words = part(words)
        while words[:1] == [sign]:
            other, words = part(words[1:])
            for one in (got, other):
                if not (one is None or isinstance(one, bool)):
                    raise Unread(f"`{sign}` joins what is no bool")
            got = wins if wins in (got, other) else None if None in (got, other) else not wins
        return got, words

    def _compared(self, words: list[str]) -> tuple[object, list[str]]:
        left, words = self._one(words)
        while words[:1] == ["+"]:
            more, words = self._one(words[1:])
            if not isinstance(left, str) or not isinstance(more, str):
                raise Unread("a sum is not of limits")
            left = f"{left}{SUM}{more}"
        if words[:1] != [">"]:
            return left, words
        right, words = self._one(words[1:])
        if not isinstance(left, str) or isinstance(right, bool) or not isinstance(right, int):
            raise Unread("a comparison is not of a limit with a threshold")
        if self.past.setdefault(left, right) != right:
            raise Unread(f"{left} is compared with two thresholds")
        return sum(self.limits[limit] for limit in left.split(SUM)) > right, words

    def _one(self, words: list[str]) -> tuple[object, list[str]]:
        if not words:
            raise Unread("an expression ends early")
        word, words = words[0], words[1:]
        if word == "(":
            got, words = self._any(words)
            if words[:1] != [")"]:
                raise Unread("a parenthesis is not closed")
            words = words[1:]
        elif word in ("off_form", "some_form"):
            got = False if word == "off_form" else None
        elif word[0].isdigit():
            got = int(word.replace("_", ""))
        elif "caps" in word.split("::")[:-1]:
            got = word.rsplit("::", 1)[1]
            if got not in self.limits:
                raise Unread(f"{got} is no bound limit, so the two capacities hold it at one value")
        elif re.fullmatch(r"[A-Z][A-Z0-9_]*", word):
            got = self._const(word)
        else:
            raise Unread(f"`{word}` is not read")
        while words[:1] == ["as"]:
            words = words[2:]
        return got, words


def structure_findings(table: Mapping, root: pathlib.Path,
                       vectors: Mapping[str, Mapping[str, int]]) -> list[str]:
    """What is wrong with the rows of the structures: `vectors` holds every bound's value, by its id,
    in the large and in the small build."""
    rows = table.get("structures")
    if not isinstance(rows, list):
        return ["`structures` is not a list"]
    out: list[str] = []
    named: dict[str, str] = {}
    for at, row in enumerate(rows):
        texts = ("name", "file", "const", "why")
        if not isinstance(row, dict) or not all(isinstance(row.get(k), str) and row[k] for k in texts):
            out.append(f"`structures`: row {at} does not say its {', '.join(texts)}")
            continue
        who = f"the structure `{row['name']}`"
        past, bodies, most = row.get("past"), row.get("bodies"), row.get("bytes")
        if not isinstance(bodies, list) or not bodies or not all(isinstance(b, str) and b for b in bodies):
            out.append(f"{who} names no bodies")
            bodies = []
        for body in bodies:
            if named.setdefault(body, row["name"]) != row["name"] or bodies.count(body) > 1:
                out.append(f"{who}: `{body}` is named twice")
        if not isinstance(most, dict) or sorted(most) != sorted(table.get("cases") or []) or not all(
                v is None or isinstance(v, int) and not isinstance(v, bool) and v >= 0 for v in most.values()):
            out.append(f"{who}: `bytes` is not a count, or null, for each case")
        file = root / row["file"]
        if not file.is_file():
            out.append(f"{who}: {row['file']} is not a file of this tree")
            continue
        source, on = file.read_text(encoding="utf-8"), {}
        try:
            for vector in VECTORS:
                reader = ConstReader(source, vectors[vector])
                on[vector] = reader.value(row["const"])
        except Unread as err:
            out.append(f"{who}: `{row['const']}` of {row['file']}: {err}")
            continue
        if reader.past != past:
            out.append(f"{who}: `{row['const']}` is turned on past {reader.past}, and the row says {past}")
        if on["large"] is False:
            out.append(f"{who}: `{row['const']}` is off at the large capacity, so no difference is its")
        if on["small"] is not False:
            out.append(f"{who}: `{row['const']}` is not off at the small capacity, so it tells the two not apart")
    if out:
        return out
    return [f"`carried`: {case_id}: {name} is charged to the structure `{owner}` already"
            for case_id, carried in table.get("carried", {}).items() for name in carried
            if (owner := structure_of(name, rows)) is not None]


def grade(case_id: str, diffs: Mapping[str, int], carried: Mapping[str, int]) -> list[str]:
    """The findings of one case among the functions no structure is charged with: a difference the
    table does not carry, and one past its row."""
    out = []
    for name, delta in sorted(diffs.items(), key=lambda kv: -abs(kv[1])):
        row = carried.get(name)
        if row is None:
            out.append(f"{case_id}: {name}: {delta:+d} bytes between the large and the small "
                       "capacities, carried by no row: its code depends on a capacity; give the "
                       "table's walk one body over a slice and keep the capacity in the storage")
        elif abs(delta) > row:
            out.append(f"{case_id}: {name}: {delta:+d} bytes, past its row of {row}")
    return out


def carried_bytes(table: Mapping, case_id: str) -> dict[str, int]:
    """The bytes each function the table carries in the case may differ by."""
    return {name: row["bytes"] for name, row in table.get("carried", {}).get(case_id, {}).items()}


def table_findings(table: object, known: Iterable[str]) -> list[str]:
    """What is wrong with the table itself."""
    if not isinstance(table, dict):
        return ["the table is not an object"]
    out = []
    cases, carried, small = table.get("cases"), table.get("carried"), table.get("small")
    if not isinstance(cases, list) or not cases or not all(isinstance(c, str) for c in cases):
        out.append("`cases` is not a list of case ids")
        cases = []
    if not isinstance(small, str) or not small:
        out.append("`small` names no Kconfig fragment")
    elif not (ROOT / small).is_file():
        out.append(f"`small`: {small} is not a file of this tree")
    known = set(known)
    out += [f"`cases`: {c} is no size case of capability_cost_gate.py" for c in cases if c not in known]
    whys = table.get("whys")
    if not isinstance(whys, dict) or not all(isinstance(v, str) and v for v in whys.values()):
        out.append("`whys` is not an object of reason to what it says")
        whys = {}
    if not isinstance(carried, dict):
        out.append("`carried` is not an object of case to rows")
    else:
        for case_id, rows in carried.items():
            if case_id not in cases:
                out.append(f"`carried`: {case_id} is not a case of the table")
            elif not isinstance(rows, dict) or not all(
                    isinstance(row, dict) and isinstance(row.get("bytes"), int)
                    and not isinstance(row["bytes"], bool) and row["bytes"] > 0 for row in rows.values()):
                out.append(f"`carried`: {case_id}'s rows are not positive byte counts")
            else:
                out += [f"`carried`: {case_id}: {name}: its reason is none of `whys`"
                        for name, row in rows.items() if row.get("why") not in whys]
        named = {row.get("why") for rows in carried.values() if isinstance(rows, dict)
                 for row in rows.values() if isinstance(row, dict)}
        out += [f"`whys`: no row is carried for `{why}`" for why in whys if why not in named]
    return out


def bound_kconfigs() -> set[str]:
    """The `WZ_LIMIT_*` names of the `bound` limits of the declaration."""
    return {lim["kconfig"] for lim in bound_limits()}


def bound_limits() -> list[Mapping]:
    """The `bound` limits of the declaration."""
    import wz_config  # noqa: PLC0415 -- the one reader of the declaration

    return [lim for lim in wz_config.load_decl()["limits"] if lim.get("kind") == "bound"]


def bound_values(small: Mapping[str, str]) -> dict[str, dict[str, int]]:
    """Each bound's value, by its id, in the large build and in the small one. One the small
    configuration gives no value has the large one's there, as no build states it."""
    large = {lim["id"]: lim["default"] for lim in bound_limits() if isinstance(lim.get("default"), int)}
    of = {lim["kconfig"]: lim["id"] for lim in bound_limits()}
    return {"large": large, "small": {**large, **{of[k]: int(v, 0) for k, v in small.items()}}}


def held_limits(large: Mapping[str, str], structures: Iterable[Mapping]) -> dict[str, str]:
    """The large vector with each limit of the structures at the least threshold one is turned on past;
    of a sum the largest limit alone is lowered, to what the others leave it of the threshold."""
    kconfig = {lim["id"]: lim["kconfig"] for lim in bound_limits()}
    value = bound_values({})["large"]
    least: dict[str, int] = {}
    for row in structures:
        for compared, threshold in row["past"].items():
            limits = compared.split(SUM)
            limit = max(limits, key=value.__getitem__)
            left = threshold - sum(value[other] for other in limits if other != limit)
            least[limit] = min(left, least.get(limit, left))
    return {**large, **{kconfig[limit]: str(threshold) for limit, threshold in least.items()}}


def measured(texts: Mapping[str, Mapping[str, int]], structures: Iterable[Mapping]) -> dict:
    """What `--measure` says of a case: what each structure is charged with in all, each function that
    differs as the structures are turned on, with the one charged with it, and each that differs
    between the capacities while none is."""
    structures = list(structures)

    def listed(diffs: Mapping[str, int]) -> list[dict]:
        return [{"bytes": delta, "structure": structure_of(name, structures), "path": path_of(name), "name": name}
                for name, delta in sorted(diffs.items(), key=lambda kv: (-abs(kv[1]), kv[0]))]

    return {"charged": split(differences(texts["large"], texts["small"]), structures)[1],
            "turned_on": listed(differences(texts["large"], texts[HELD])),
            "no_structure": listed(differences(texts[HELD], texts["small"]))}


def no_os_root(root: pathlib.Path, switch: str) -> str:
    """A Kconfig root over `root` that turns `switch` on, as an MCU image's own Kconfig does
    (deploy/zephyr-common/Kconfig.wz): the switch has no prompt, so no fragment can set it, and
    the image's tree itself sources Zephyr's, which this gate does not have."""
    return f'source "{root}"\n\nconfig {switch}\n\tbool\n\tdefault y\n'


def small_bounds(fragment: pathlib.Path, bounds: set[str]) -> dict[str, str]:
    """Each bound's value in the generated Kconfig, read as an MCU image reads it (`no_os_root`),
    with `fragment` merged onto its defaults."""
    import wz_config  # noqa: PLC0415 -- the pinned interpreter is located by it

    kconfiglib = wz_config.kconfiglib_module()
    if kconfiglib is None:
        raise RuntimeError("kconfiglib is not installed: run scripts/provision-kconfiglib.sh")
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp) / "Kconfig"
        root.write_text(no_os_root(KCONFIG_ROOT, wz_config.LIMIT_NO_OS_SWITCH), encoding="utf-8")
        kconf = kconfiglib.Kconfig(str(root), warn_to_stderr=False)
    kconf.warn_assign_undef = False
    kconf.load_config(str(fragment), replace=True)
    return stated_bounds(((sym.name, sym.str_value) for sym in kconf.unique_defined_syms), bounds)


def stated_bounds(values: Iterable[tuple[str, str]], bounds: set[str]) -> dict[str, str]:
    """The bounds among `values` that have a value. A limit read only by a capability the
    configuration turns off has no value, its `depends on` not holding: it is read nowhere, and
    a build states nothing for it rather than an empty value, which its build script refuses."""
    return {name: text for name, text in values if name in bounds and text}


def vector_limits(case_limits: Mapping[str, str], bounds: set[str],
                  small: Mapping[str, str]) -> dict[str, dict[str, str]]:
    """The case's limits and policies for each vector: its own, with every bound left out (large)
    or at the small fragment's value (small)."""
    kept = {k: v for k, v in case_limits.items() if k not in bounds}
    return {"large": dict(kept), "small": {**kept, **{k: v for k, v in small.items() if k in bounds}}}


def build_text(case: cost.Case, env: Mapping[str, str], prefixes: object, vector: str,
               limits: Mapping[str, str]) -> dict[str, int]:
    """Build `case` under `limits` in its own directory for `vector` and read its text by key."""
    target = cost.case_target(case).parent / f"{case.id}-capacity-{vector}"
    plan = cost.case_build(case, env, limits=limits, prefixes=prefixes, target_dir=target)
    cost.refuse_unshipped(plan)
    cost.run_held(list(plan.cmd), plan.env, None)
    return text_by_key(symbol_listing.defined(plan.lib, "-S").splitlines())


def shard_case_ids(selection: cost.Selection) -> list[str]:
    """The cases the cost gate deals to a shard or a part (`cost.Selection`)."""
    import census_shard_plan  # noqa: PLC0415

    weights = census_shard_plan.read_weights(cost.CASE_WEIGHTS.read_text(encoding="utf-8"))
    notes: list[str] = []
    ids = cost.selection_cases(selection, weights, notes)
    for note in notes:
        print(f"  capacity-text: {note}", file=sys.stderr)
    return ids


def cmd_run(mode: str, shard: cost.Selection | None, only: Iterable[str]) -> int:
    table = json.loads(TABLE.read_text(encoding="utf-8"))
    blocking = table_findings(table, (c.id for c in cost.CASES))
    for finding in blocking:
        print(f"  capacity-text FAIL: {finding}", file=sys.stderr)
    if blocking:
        return 1
    named = list(only)
    chosen = [c for c in table["cases"] if not named or c in named]
    if shard is not None:
        planned = set(shard_case_ids(shard))
        chosen = [c for c in chosen if c in planned]
    if not chosen:
        print("  capacity-text: no case on this shard")
        return 0
    env, prefixes = cost.build_env()
    bounds = bound_kconfigs()
    small = small_bounds(ROOT / table["small"], bounds)
    if not small:
        print(f"  capacity-text FAIL: {table['small']} gives no bound a value", file=sys.stderr)
        return 1
    blocking = structure_findings(table, ROOT, bound_values(small))
    for finding in blocking:
        print(f"  capacity-text FAIL: {finding}", file=sys.stderr)
    if blocking:
        return 1
    structures = table["structures"]
    by_id = {c.id: c for c in cost.CASES}
    rc = 0
    for case_id in chosen:
        case = by_id[case_id]
        limits = vector_limits(cost.case_limits(case), bounds, small)
        if mode == "measure":
            limits[HELD] = held_limits(limits["large"], structures)
        texts = {v: build_text(case, env, prefixes, v, stated) for v, stated in limits.items()}
        if not all(texts.values()):
            print(f"  capacity-text FAIL: {case_id}: a build holds no text symbol", file=sys.stderr)
            rc = 1
            continue
        diffs = differences(texts["large"], texts["small"])
        net = sum(texts["large"].values()) - sum(texts["small"].values())
        print(f"  capacity-text: {case_id}: {len(texts['large'])} functions, {len(diffs)} differ "
              f"between the capacities, {net:+d} bytes of text")
        if mode == "measure":
            print(json.dumps({case_id: measured(texts, structures)}, indent=1))
            continue
        carried = carried_bytes(table, case_id)
        rest, charged = split(diffs, structures)
        over, notes = grade_structures(case_id, charged, structures)
        for note in tighter_rows(case_id, rest, carried) + notes:
            print(f"  capacity-text: tighter row: {note}")
        findings = grade(case_id, rest, carried) + over
        for finding in findings:
            print(f"  capacity-text FAIL: {finding}", file=sys.stderr)
        rc = max(rc, 1 if findings else 0)
    return rc


def cmd_selftest() -> int:
    failures = []

    def expect(what: str, ok: bool) -> None:
        print(f"  {'ok  ' if ok else 'FAIL'} {what}")
        if not ok:
            failures.append(what)

    # Red if a part of one case builds another case at both capacities.
    expect("a part of one case reads that case alone",
           shard_case_ids("case-pico-client-coop-nostd") == ["pico-client-coop-nostd"])
    expect("an integer argument of a generic list is one key at every capacity",
           key("a::b::<1>") == key("a::b::<100>") == "a::b::<N>")
    expect("an integer among other arguments is replaced, its spacing kept",
           key("x::Legs<u64, H, Lent, 352, G>::f") == "x::Legs<u64, H, Lent, N, G>::f")
    expect("CONTROL: a number that is part of a name is kept",
           key("x::f32_to_u8::<T>") == "x::f32_to_u8::<T>")
    expect("the legacy hash is taken off", key("a::b::h0123456789abcdef") == "a::b")
    nm = ["0000000000001000 0000000000000010 T a::f::<1>",
          "0000000000002000 0000000000000020 t a::g",
          "0000000000003000 0000000000000008 D a::DATA",
          "0000000000004000 0000000000000004 W a::f::<1>"]
    expect("text symbols are summed by key and data is not read",
           text_by_key(nm) == {"a::f::<N>": 0x14, "a::g": 0x20})
    expect("only what differs is a difference, large less small",
           differences({"f": 10, "g": 5, "h": 3}, {"f": 10, "g": 7, "k": 2})
           == {"g": -2, "h": 3, "k": -2})
    expect("an uncarried difference is a finding",
           any("carried by no row" in f for f in grade("c", {"f": 12}, {})))
    expect("a difference within its row is no finding", grade("c", {"f": 12}, {"f": 12}) == [])
    expect("a difference past its row is a finding",
           any("past its row" in f for f in grade("c", {"f": -13}, {"f": 12})))
    expect("a row larger than its difference is no finding, and is printed to be lowered",
           grade("c", {"f": 5}, {"f": 12}) == []
           and any("lower the row to 5" in n for n in tighter_rows("c", {"f": 5}, {"f": 12})))
    expect("a row whose function no longer differs is printed to be dropped",
           grade("c", {}, {"f": 12}) == []
           and any("drop the row" in n for n in tighter_rows("c", {}, {"f": 12})))
    expect("CONTROL: no difference and no row is clean", grade("c", {}, {}) == [])
    hang = "<w::row_pool::RawRows>::hang::{closure#0}"
    expect("a function's path has no generic argument and no impl's brackets",
           [path_of(n) for n in (hang, "<w::hold::Held<w::Region> as w::hold::Hold>::offer::<T>", "z_open",
                                 "<&mut w::map::Map<w::row_pool::Raw, N> as w::map::Rows>::take")]
           == ["w::row_pool::RawRows::hang::{closure#0}", "w::hold::Held::offer", "z_open", "w::map::Map::take"])
    trees = [{"name": "tree", "bodies": ["w::row_pool::"], "bytes": {"c": 12}},
             {"name": "shared", "bodies": ["w::row_pool::RawRows::past", "w::take"], "bytes": {"c": 5}}]
    expect("a structure is charged with what its entries name, the longest entry first, and with no function that "
           "only has the name among its generic arguments or begins with it",
           split({hang: 9, "<w::row_pool::RawRows>::past": -4, "w::take::{closure#1}": 1, "w::take_all": 2,
                  "<w::Filter<w::row_pool::Rows>>::next": 3}, trees)
           == ({"w::take_all": 2, "<w::Filter<w::row_pool::Rows>>::next": 3}, {"tree": 9, "shared": 5}))
    made_over = "<core::option::Option<u16>>::or_else::<<w::hold::Held>::queue::{closure#2}>"
    expect("a function of another crate's is a structure's by its whole name, and no other instance of it is",
           [structure_of(n, [{"name": "hold", "bodies": [made_over]}])
            for n in (made_over, "<core::option::Option<u16>>::or_else::<w::other::{closure#0}>")] == ["hold", None])
    over, lower = grade_structures("c", {"tree": 13, "shared": 4}, trees)
    expect("a structure past its bytes is a finding, and one under them is printed to be lowered",
           over == ["c: the structure `tree` takes 13 bytes, past its row of 12"]
           and len(lower) == 1 and "lower the row to 4" in lower[0])
    unfilled = grade_structures("c", {"tree": 7}, [{"name": "tree", "bytes": {"c": None}}])
    expect("a structure whose bytes are not filled is a finding that says them", "it takes 7" in unfilled[0][0])

    rust = ("// const TREE: bool = caps::A > 1;\nconst FEW: u16 = 1_6;\nconst OWN: usize = FEW as usize;\n"
            "const TREE: bool = cfg!(test)\n    || crate::caps::A > FEW as usize\n    || crate::caps::B > OWN;\n"
            "const BESIDE: bool = cfg!(any(test, feature = \"some-form\"));\n"
            "const SHARES: bool =\n    BESIDE && (TREE || crate::caps::C > OWN);\n"
            "const HELD: bool = caps::D > 2;\nconst MIXED: bool = caps::A > 3 || TREE;\n"
            "const SIZE: usize = { 4 };\nconst BLOCKS: bool = caps::A > SIZE;\nconst SPLIT: usize = caps::A;\n"
            "const ADDED: bool =\n    caps::A + caps::B + caps::C > MANY;\nconst MANY: usize = 22;\n"
            "const ODD: bool = caps::A + 4 > FEW;\nconst NEVER: bool = caps::A > 9999;\nconst LOOP: bool = LOOP || TREE;\n")
    sizes = {"large": {"A": 100, "B": 100, "C": 100}, "small": {"A": 4, "B": 16, "C": 2}}

    def read(name: str, vector: str = "large") -> object:
        reader = ConstReader(rust, sizes[vector])
        try:
            return reader.value(name), reader.past
        except Unread as err:
            return str(err)

    expect("a const is read through the consts it names, past each limit's threshold, which it does not reach",
           read("TREE") == (True, {"A": 16, "B": 16}) and read("TREE", "small") == (False, {"A": 16, "B": 16}))
    expect("a const a build's features decide is not known where they do, and off where they do not",
           read("SHARES") == (None, {"A": 16, "B": 16, "C": 16})
           and read("SHARES", "small") == (False, {"A": 16, "B": 16, "C": 16}))
    expect("a sum of limits is compared as one, over its threshold by all of them together and at it not",
           read("ADDED") == (True, {"A + B + C": 22}) and read("ADDED", "small") == (False, {"A + B + C": 22}))
    expect("what is no comparison of a bound with a threshold is not read",
           all(isinstance(read(n), str) for n in ("HELD", "MIXED", "BLOCKS", "SPLIT", "LOOP", "GONE", "ODD"))
           and "no bound limit" in read("HELD"))
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "rows.rs").write_text(rust, encoding="utf-8")
        row = {"name": "tree", "file": "rows.rs", "const": "TREE", "past": {"A": 16, "B": 16},
               "bodies": ["w::row_pool::"], "why": "a walk is long", "bytes": {"a": None}}

        def said(*rows: Mapping, carried: Mapping | None = None) -> str:
            return "; ".join(structure_findings(
                {"cases": ["a"], "structures": list(rows), "carried": {"a": carried or {}}}, root, sizes))

        expect("CONTROL: a structure the source holds, turned on between the capacities, is no finding",
               said(row) == "" and said({**row, "const": "SHARES", "past": {"A": 16, "B": 16, "C": 16}}) == "")
        expect("a const the source does not hold is refused, and so is a file", "0 const(s)" in said({**row, "const": "GONE"})
               and "not a file" in said({**row, "file": "gone.rs"}))
        expect("a threshold or a limit that is not the source's is refused",
               "turned on past" in said({**row, "past": {"A": 17, "B": 16}})
               and "turned on past" in said({**row, "past": {"A": 16}}))
        expect("a const that does not tell the capacities apart is refused",
               "off at the large" in said({**row, "const": "NEVER", "past": {"A": 9999}})
               and "not off at the small" in "; ".join(structure_findings(
                   {"cases": ["a"], "structures": [row]}, root, {**sizes, "small": sizes["large"]})))
        expect("a row that says no reason, no body or no bytes for a case is refused",
               "does not say its" in said({**row, "why": ""}) and "names no bodies" in said({**row, "bodies": []})
               and "for each case" in said({**row, "bytes": {}}) and "for each case" in said({**row, "bytes": {"a": -1}}))
        expect("a body of two structures is refused, and a carried function that is a structure's",
               "named twice" in said(row, {**row, "name": "other"}) and "already" in said(row, carried={hang: 9})
               and said(row, carried={"z_open": 9}) == "")
    texts = {"large": {hang: 30, "f": 5, "g": 2}, "held": {hang: 10, "f": 5, "g": 1}, "small": {hang: 10, "f": 3, "g": 1}}
    told = measured(texts, trees[:1])
    expect("what turning the structures on costs is told apart from what differs with none on",
           told["charged"] == {"tree": 20}
           and [(r["path"], r["bytes"], r["structure"]) for r in told["turned_on"]]
           == [("w::row_pool::RawRows::hang::{closure#0}", 20, "tree"), ("g", 1, None)]
           and [(r["path"], r["bytes"]) for r in told["no_structure"]] == [("f", 2)])
    good = {"cases": ["a"], "small": "deploy/wz-config.toml", "carried": {"a": {"f": {"bytes": 3, "why": "w"}}},
            "whys": {"w": "an offset"}}
    expect("a well-formed table has no finding", table_findings(good, ["a"]) == [])
    expect("a case the cost gate does not have is refused",
           any("no size case" in f for f in table_findings({**good, "cases": ["a", "z"]}, ["a"])))
    expect("a row that is not a positive count is refused",
           any("positive byte counts" in f
               for f in table_findings({**good, "carried": {"a": {"f": {"bytes": 0, "why": "w"}}}}, ["a"])))
    expect("a row of no reason the table gives is refused, and a reason no row names",
           any("none of `whys`" in f
               for f in table_findings({**good, "carried": {"a": {"f": {"bytes": 3, "why": "z"}}}}, ["a"]))
           and any("no row is carried for" in f
                   for f in table_findings({**good, "whys": {"w": "an offset", "x": "a loop"}}, ["a"]))
           and table_findings({**good, "carried": {}, "whys": {}}, ["a"]) == [])
    expect("the bytes of a case's rows are read out of them",
           carried_bytes(good, "a") == {"f": 3} and carried_bytes(good, "b") == {})
    expect("a carried case the table does not build is refused",
           any("not a case of the table" in f
               for f in table_findings({**good, "carried": {"b": {"f": {"bytes": 1, "why": "w"}}}}, ["a"])))
    bounds = {"WZ_LIMIT_A", "WZ_LIMIT_B"}
    vec = vector_limits({"WZ_LIMIT_A": "2", "WZ_LIMIT_P": "9", "WZ_POLICY_X": "on"}, bounds,
                        {"WZ_LIMIT_A": "1", "WZ_LIMIT_B": "3", "WZ_LIMIT_P": "7"})
    expect("the large vector states no bound and keeps parameters and policies",
           vec["large"] == {"WZ_LIMIT_P": "9", "WZ_POLICY_X": "on"})
    expect("a bound the configuration gives no value is not stated, and one it gives is",
           stated_bounds([("WZ_LIMIT_A", ""), ("WZ_LIMIT_B", "3"), ("WZ_LIMIT_P", "7")], bounds)
           == {"WZ_LIMIT_B": "3"})
    expect("the small vector states every bound the fragment gives and no parameter of it",
           vec["small"] == {"WZ_LIMIT_P": "9", "WZ_POLICY_X": "on", "WZ_LIMIT_A": "1",
                            "WZ_LIMIT_B": "3"})
    image_root = no_os_root(pathlib.Path("/r/Kconfig"), "WZ_LIMITS_NO_OS")
    expect("the small vector's root sources the generated Kconfig and turns the no-OS switch on",
           image_root.startswith('source "/r/Kconfig"\n')
           and "\nconfig WZ_LIMITS_NO_OS\n\tbool\n\tdefault y\n" in image_root)
    import wz_config  # noqa: PLC0415 -- the one reader of the declaration

    if wz_config.kconfiglib_module() is not None:
        table = json.loads(TABLE.read_text(encoding="utf-8"))
        fragment = ROOT / table["small"]
        stated = fragment.read_text(encoding="utf-8")
        limits = wz_config.load_decl()["limits"]
        no_os = {lim["kconfig"]: str(lim["no_os"]["value"]) for lim in limits
                 if lim.get("kind") == "bound" and isinstance(lim.get("no_os"), dict)
                 and f"CONFIG_{lim['kconfig']}=" not in stated}
        small = small_bounds(fragment, bound_kconfigs())
        rows = structure_findings(table, ROOT, bound_values(small))
        expect(f"the source holds the structures of the committed table, each turned on between the two capacities: {rows}",
               rows == [])
        held = held_limits({"WZ_LIMIT_MAX_FACES": "3"}, table["structures"])
        at = {**bound_values(small)["large"],
              **{lim["id"]: int(held[lim["kconfig"]]) for lim in bound_limits() if lim["kconfig"] in held}}
        on = [ConstReader((ROOT / row["file"]).read_text(encoding="utf-8"), at).value(row["const"])
              for row in table["structures"]]
        expect("the held vector turns none of them on and states one bound for each it lowers",
               on == [False] * len(on) and held["WZ_LIMIT_MAX_FACES"] == "3"
               and len(held) == 1 + len({limit for row in table["structures"] for limit in row["past"]}))
        expect(f"each bound the fragment leaves unstated takes its no-OS default in the small "
               f"vector: {sorted(no_os)}",
               bool(no_os) and all(small.get(name) == value for name, value in no_os.items()))
    committed = table_findings(json.loads(TABLE.read_text(encoding="utf-8")), (c.id for c in cost.CASES))
    expect(f"the committed table holds to its own rules: {committed}", committed == [])
    print(f"capacity-text selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    modes = ("--check", "--measure", "--selftest")
    if len(argv) < 2 or argv[1] not in modes or (argv[1] == "--selftest" and len(argv) != 2):
        print(__doc__, file=sys.stderr)
        return 2
    if argv[1] == "--selftest":
        return cmd_selftest()
    parser = argparse.ArgumentParser(prog=f"capacity_text_gate.py {argv[1]}", add_help=False)
    parser.add_argument("--shards", type=int)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--part")
    parser.add_argument("ids", nargs="*")
    try:
        args = parser.parse_intermixed_args(argv[2:])
    except SystemExit:
        return 2
    shard: cost.Selection | None = None
    if args.part is not None:
        if args.shards is not None or args.shard is not None:
            print("  capacity-text: give a part or --shards N --shard K, not both", file=sys.stderr)
            return 2
        try:
            cost.part_cases(args.part, {}, [])
        except ValueError as e:
            print(f"  capacity-text: {e}", file=sys.stderr)
            return 2
        shard = args.part
    elif args.shards is not None or args.shard is not None:
        if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
            print("  capacity-text: give --shards N and --shard K with 0 <= K < N", file=sys.stderr)
            return 2
        shard = (args.shards, args.shard)
    sys.stdout.reconfigure(line_buffering=True)
    return cmd_run(argv[1][2:], shard, args.ids)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
