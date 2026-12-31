#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every value wz declares has a basis beside its definition, and
an item that has none is a row of a table that only shrinks.

## The rule

docs/design/neutral-basis.md. wz holds general mechanisms; a value or a behaviour that one
deployment alone wants is made in a package, on top of a wz mechanism. So each item below has a
basis: `upstream: <text>`, the text holding an anchored citation of the pinned zenoh, zenoh-c or
zenoh-pico (the forms of `upstream_citation_anchor_gate.py`, which the citation gate resolves at
the pin), or `use: <one sentence>`, the general use the protocol permits that it serves.

## The items

    policy <id> <value>        each value of a [[policy]] of deploy/wz-config.toml
    capability <id>            a [[capability]]
    limit <id>                 a [[limit]] (its default)
    axis_option <axis> <id>    an [[axis_option]]
    profile <id>               a [[profile]]
    protocol_fact <id>         a [[protocol_fact]]
    feature <package> <name>   a feature of a manifest under crates/, `default` excepted

A feature of one of `CAPABILITY_MANIFESTS` named as a capability is that capability, whose
manifests `wz_config.py --check` holds to the capability graph: it is no item of its own.

## Where a basis is

The key `basis` of a row; a policy's `[policy.basis]`, one key per value; a manifest's
`[package.metadata.wz.basis]`, one key per feature. Where a key another gate holds to the pin
states the basis, it is read from there (`derived`), and a basis written there as well is a copy:

    capability   `upstream_on` names an original, or a `maps` row of [[upstream_switch]]
                 anchors `<manifest>/<capability>`
    axis_option  `upstream_on` names an original
    policy value an original runs it (`[policy.original_default]`)
    limit        `[limit.upstream] zenoh` names a key, or `[limit.pico] bound` names
                 zenoh-pico's; a `cite` alone may show what upstream lacks, and is none
    protocol_fact it states what zenoh-pico or zenoh-c runs (`pico`, `c`)
    feature      a `maps` row of [[upstream_switch]] anchors `<package>/<feature>`

A policy's default is always an original's: a value no upstream runs is one a build or a document
turns on, never what a node runs when nothing is stated.

## The owed table

`deploy/neutral-basis-owed.toml`, a row table (`row_table.py`), `"<item>" = "<class>"`, one row an
item with no basis. The class is the package's reading of the item (`CLASSES`). The rows are
exactly the items with no basis, and a commit adds none (`--range`).

## Interface

    python3 scripts/lib/neutral_basis_gate.py --check              the checkout
    python3 scripts/lib/neutral_basis_gate.py --range BASE..TIP    the commit TIP, read from git,
                                                                    and no row TIP's table adds
    python3 scripts/lib/neutral_basis_gate.py --fill               the owed table the checkout's
                                                                    items make, on stdout, each
                                                                    row's class kept
    python3 scripts/lib/neutral_basis_gate.py --list               every item, a tab, its basis
    python3 scripts/lib/neutral_basis_gate.py --selftest
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import row_table  # noqa: E402
import upstream_citation_anchor_gate as anchors  # noqa: E402
import wz_config  # noqa: E402

DECL = "deploy/wz-config.toml"
OWED = "deploy/neutral-basis-owed.toml"
#: The classes an owed row may have: the package's reading of an item with no basis.
CLASSES = {
    "unclassified": "not read yet",
    "upstream": "an upstream basis exists and is owed here",
    "use": "a general use exists and is owed here",
    "target": "it serves one comparison target alone and is owed a move to a package",
    "target-candidate": "read as a general use, its default and its words held until it is decided",
}
#: The manifests whose feature of a capability's name is that capability: the ABI crates'.
CAPABILITY_MANIFESTS = ("crates/wz-capi-pico/Cargo.toml", "crates/wz-capi-c/Cargo.toml")
#: The citations an `upstream:` basis may stand on: the anchored forms, each resolved at the pin.
ANCHORED = (anchors.ANCHOR_CITE, anchors.PICO_ANCHOR_CITE, anchors.ZENOH_C_ANCHOR_CITE)
#: A path and a line, a form the citation gate counts and no landing may add to.
LINE_FORM = re.compile(r"\.(?:rs|c|h):\d")
#: A sentence that ends and another that starts.
SENTENCE_BREAK = re.compile(r"[.!?]\s+[A-Z\x60]")
USE_MOST = 300
#: The keys of a row whose words are read as the item's.
TEXT_KEYS = ("help", "upstream")
#: What an owed row of the class `target-candidate` is held to while it is decided.
CANDIDATE = "target-candidate"
#: What a candidate's name and words may not hold, each a public rule of description: a candidate
#: describes a use the protocol permits, never one deployment, its owner or one instance of it. The
#: protected vocabulary of a package is no part of it (it is kept out of the repository).
DEPLOYMENT_SHAPES = (
    ("a word that names a deployment or its owner, not a use", re.compile(
        r"(?i)\b(?:vehicles?|cars?|ECUs?|OEMs?|customers?|brands?|factor(?:y|ies)|plants?|our|we"
        r"|(?:this|that|the) deployment)\b")),
    ("a ticket's id", re.compile(r"\b[A-Z][A-Z0-9]{1,9}-\d{2,}\b")),
    ("an address", re.compile(r"\b\d{1,3}(?:\.\d{1,3}){3}\b")),
    ("an endpoint", re.compile(r"\b(?:tcp|udp|tls|quic|ws|serial|unixsock-stream)/\S*:\d+")),
    ("a node's id", re.compile(r"\b[0-9a-f]{16,32}\b")),
)
#: What each arm that builds nothing reads of the tree (changed_gate_selftests.py).
ARM_READS = {
    "--check": (
        "deploy/wz-config.toml",
        "deploy/neutral-basis-owed.toml",
        "crates/**/Cargo.toml",
    )
}

HEADER = (
    "# The items of wz that have no basis yet (docs/design/neutral-basis.md): a row table\n"
    "# (scripts/lib/row_table.py), \"<item>\" = \"<class>\", sorted by item. The class is the\n"
    "# package's reading of the item: unclassified, upstream or use (a basis is owed here), target\n"
    "# (owed a move to a package), target-candidate (held while it is decided).\n"
    "#\n"
    "# It only shrinks: a row goes in the commit that gives its item a basis or takes the item out of\n"
    "# wz, and no commit adds one (scripts/lib/neutral_basis_gate.py --range).\n"
)


class Refused(ValueError):
    """An input this gate cannot read."""


@dataclass(frozen=True)
class Item:
    key: str
    where: str
    basis: str | None = None
    derived: str | None = None
    #: The words a reader is given of it: its help and what it says upstream does.
    text: str = ""
    #: False where it is on by default and zenoh-pico does not run it, but for a judged defect of its own.
    pico_default: bool = True


# --- reading a tree ---------------------------------------------------------------------------


class Tree:
    """The files of the checkout (`rev` None) or of a commit."""

    def __init__(self, rev: str | None = None, root: Path = ROOT):
        self.rev = rev
        self.root = root

    def _git(self, *args: str) -> str:
        proc = subprocess.run(["git", "-C", str(self.root), *args], capture_output=True, text=True)
        if proc.returncode != 0:
            raise Refused(f"git {' '.join(args)}: {proc.stderr.strip()}")
        return proc.stdout

    def read(self, path: str) -> str | None:
        if self.rev is None:
            file = self.root / path
            return file.read_text(encoding="utf-8") if file.is_file() else None
        proc = subprocess.run(["git", "-C", str(self.root), "show", f"{self.rev}:{path}"],
                              capture_output=True, text=True)
        return proc.stdout if proc.returncode == 0 else None

    def manifests(self) -> list[str]:
        if self.rev is None:
            listed = self._git("ls-files", "-z", "--", "crates").split("\0")
        else:
            listed = self._git("ls-tree", "-r", "-z", "--name-only", self.rev, "--", "crates").split("\0")
        return sorted(p for p in listed if p.endswith("/Cargo.toml") or p == "crates/Cargo.toml")


_SECTION = re.compile(r"^(\[\[?)([^\[\]]+)\]\]?\s*(?:#.*)?$")
_KEY = re.compile(r'^\s*([A-Za-z0-9_][A-Za-z0-9_.+-]*|"[^"\\]+")\s*=\s*(.*)$')


def _string(value: str, where: str) -> str:
    value = value.strip()
    m = re.fullmatch(r'"((?:[^"\\]|\\.)*)"\s*(?:#.*)?', value)
    if m:
        return json.loads(f'"{m.group(1)}"')
    m = re.fullmatch(r"'([^']*)'\s*(?:#.*)?", value)
    if m:
        return m.group(1)
    raise Refused(f"{where}: a basis is a one-line string, not {value!r}")


@dataclass
class Manifest:
    path: str
    package: str | None
    features: list[str]
    bases: dict[str, str]


def read_manifest(path: str, text: str) -> Manifest:
    """A manifest's package name, its features in their order and its feature bases: the keys of
    `[features]` and `[package.metadata.wz.basis]` and `name` of `[package]`, read line by line
    (a value that runs over lines is an array whose later lines hold no `=`)."""
    section = None
    package = None
    features: list[str] = []
    bases: dict[str, str] = {}
    for number, line in enumerate(text.splitlines(), 1):
        head = _SECTION.match(line)
        if head:
            # An array of tables (`[[bin]]`) is no table this reader reads.
            name = head.group(2).strip()
            section = name if head.group(1) == "[" else f"[[{name}]]"
            continue
        key = _KEY.match(line)
        if not key or section is None:
            continue
        name = key.group(1).strip('"')
        if section == "package" and name == "name":
            package = _string(key.group(2), f"{path}:{number}")
        elif section == "features":
            features.append(name)
        elif section == "package.metadata.wz.basis":
            bases[name] = _string(key.group(2), f"{path}:{number}")
    return Manifest(path, package, features, bases)


# --- the items --------------------------------------------------------------------------------


def _maps_anchors(data: dict) -> dict[str, str]:
    """`<manifest package>/<feature>` of each `maps` row of [[upstream_switch]], to the switch."""
    out = {}
    for row in data.get("upstream_switch", []):
        anchor = row.get("anchor", "")
        if row.get("class") == "maps" and "/" in anchor and not anchor.startswith("crates/"):
            out[anchor] = f"upstream_switch {row.get('original')} {row.get('switch')}"
    return out


def _words(row: dict) -> str:
    return "\n".join(row[k] for k in TEXT_KEYS if isinstance(row.get(k), str))


def decl_items(data: dict) -> list[Item]:
    """The items of a read declaration (`wz_config.read_decl_toml`)."""
    maps = _maps_anchors(data)
    axis_default = {a.get("id"): a.get("default") for a in data.get("axis", [])}
    items: list[Item] = []
    for cap in data.get("capability", []):
        cid = cap["id"]
        derived = None
        if cap.get("upstream_on"):
            derived = "upstream_on " + ",".join(cap["upstream_on"])
        else:
            derived = next((maps[f"{Path(m).parent.name}/{cid}"] for m in CAPABILITY_MANIFESTS
                            if f"{Path(m).parent.name}/{cid}" in maps), None)
        # A capability with no `default` is on (`wz_config.py`).
        on = cap.get("default", "on") == "on"
        items.append(Item(f"capability {cid}", f"[[capability]] {cid}", cap.get("basis"), derived, _words(cap),
                          not on or wz_config.DEFECT_KEY in cap or "zenoh-pico" in cap.get("upstream_on", [])))
    for opt in data.get("axis_option", []):
        derived = "upstream_on " + ",".join(opt["upstream_on"]) if opt.get("upstream_on") else None
        on = axis_default.get(opt.get("axis")) == opt["id"]
        items.append(Item(f"axis_option {opt.get('axis')} {opt['id']}",
                          f"[[axis_option]] {opt['id']}", opt.get("basis"), derived, _words(opt),
                          not on or "zenoh-pico" in opt.get("upstream_on", [])))
    for pol in data.get("policy", []):
        pid = pol["id"]
        own = pol.get(wz_config.ORIGINAL_DEFAULT_KEY, {})
        stated = pol.get("basis", {}) if isinstance(pol.get("basis"), dict) else {}
        for value in wz_config.policy_values(pol):
            runs = sorted(o for o, v in own.items() if v == value) if isinstance(own, dict) else []
            on = value == pol.get("default")
            items.append(Item(f"policy {pid} {value}", f"[[policy]] {pid}", stated.get(value),
                              "original_default " + ",".join(runs) if runs else None, _words(pol),
                              not on or wz_config.DEFECT_KEY in pol or wz_config.OWNER_DEFAULT_KEY in pol
                              or (isinstance(own, dict) and own.get("zenoh-pico") == value)))
    for lim in data.get("limit", []):
        up = lim.get("upstream", {})
        pico = lim.get("pico", {})
        derived = None
        if isinstance(up, dict) and up.get("zenoh") not in (None, "none"):
            derived = "upstream.zenoh"
        elif isinstance(pico, dict) and pico.get("bound") not in (None, "none"):
            derived = "pico.bound"
        items.append(Item(f"limit {lim['id']}", f"[[limit]] {lim['id']}", lim.get("basis"), derived,
                          _words(lim)))
    for prof in data.get("profile", []):
        items.append(Item(f"profile {prof['id']}", f"[[profile]] {prof['id']}", prof.get("basis"),
                          text=_words(prof)))
    for fact in data.get("protocol_fact", []):
        said = [k for k in ("pico", "c") if k in fact]
        items.append(Item(f"protocol_fact {fact['id']}", f"[[protocol_fact]] {fact['id']}",
                          fact.get("basis"), "states " + ",".join(said) if said else None,
                          _words(fact)))
    return items


def feature_items(data: dict, manifests: list[Manifest]) -> tuple[list[Item], list[str]]:
    """The items of the manifests' features, and the findings of a basis no feature has."""
    maps = _maps_anchors(data)
    caps = {c["id"] for c in data.get("capability", [])}
    items: list[Item] = []
    findings: list[str] = []
    for man in manifests:
        if man.package is None:
            continue
        held = man.path in CAPABILITY_MANIFESTS
        names = set(man.features)
        for feature in man.features:
            if feature == "default":
                continue
            if held and feature in caps:
                if feature in man.bases:
                    findings.append(f"{man.path}: the basis of `{feature}` is a copy: the feature is "
                                    f"the capability `{feature}`, whose basis is its row's")
                continue
            items.append(Item(f"feature {man.package} {feature}", man.path, man.bases.get(feature),
                              maps.get(f"{man.package}/{feature}")))
        for stale in sorted(set(man.bases) - names):
            findings.append(f"{man.path}: [package.metadata.wz.basis] names `{stale}`, which is no "
                            "feature of the manifest")
    return items, findings


# --- judging ----------------------------------------------------------------------------------


def basis_findings(basis: str) -> list[str]:
    """What is wrong with what a basis says (empty when it is in the form)."""
    if basis.startswith("upstream: "):
        text = basis[len("upstream: "):]
        out = []
        if not any(form.search(text) for form in ANCHORED):
            out.append("an upstream basis cites the pin in the anchored form, `<path>` @ `<needle>`")
        if LINE_FORM.search(text):
            out.append("an upstream basis cites no line: the line names something else once "
                       "upstream moves")
        return out
    if basis.startswith("use: "):
        text = basis[len("use: "):].strip()
        if not text or not text.endswith("."):
            return ["a use is one sentence, ending in a full stop"]
        if SENTENCE_BREAK.search(text[:-1]):
            return ["a use is one sentence"]
        if len(text) > USE_MOST:
            return [f"a use is one sentence of at most {USE_MOST} characters"]
        return []
    return ["a basis starts with `upstream: ` or `use: `"]


def basis_place(item: Item) -> str:
    """Where the basis of `item` is written, and how: what a refusal tells the writer of a new
    value."""
    kind, *name = item.key.split(" ")
    if kind == "feature":
        at = f'the table [package.metadata.wz.basis] of {item.where}, as `{name[-1]} = "..."`'
    elif kind == "policy":
        at = f'the table [policy.basis] of its row in {DECL}, as `{name[-1]} = "..."`'
    else:
        at = f"the key `basis` of its row in {DECL}"
    return (f"{at}: `upstream: ` and a text with an anchored citation of the pin, or `use: ` and "
            "one sentence")


def judge(items: list[Item], owed: dict[str, str]) -> list[str]:
    """The findings of the items against the owed table: each basis in its form, none a copy of a
    derived one, a policy's default an original's, and the rows exactly the items with none."""
    out: list[str] = []
    seen: set[str] = set()
    for item in items:
        if item.key in seen:
            out.append(f"{item.where}: `{item.key}` is two items")
        seen.add(item.key)
        if item.basis is not None and item.derived is not None:
            out.append(f"{item.where}: the basis of `{item.key}` is a copy: it is read from "
                       f"{item.derived}")
        elif item.basis is not None:
            out += [f"{item.where}: `{item.key}`: {f}" for f in basis_findings(item.basis)]
        grounded = item.basis is not None or item.derived is not None
        if not grounded and item.key not in owed:
            out.append(f"{item.where}: `{item.key}` has no basis. Write it in "
                       f"{basis_place(item)} (docs/design/neutral-basis.md); or make the value in "
                       "a package")
        if grounded and item.key in owed:
            out.append(f"{OWED}: `{item.key}` has a basis now: remove its row in this commit")
    for key in sorted(set(owed) - seen):
        out.append(f"{OWED}: `{key}` names no item: remove its row in this commit")
    for key, cls in sorted(owed.items()):
        if cls not in CLASSES:
            out.append(f"{OWED}: `{key}` has the class `{cls}`, one of {', '.join(CLASSES)}")
    return out


def grown(base: dict[str, str] | None, tip: dict[str, str]) -> list[str]:
    """The rows TIP's table adds to BASE's; a table BASE lacks is the first, and adds none."""
    if base is None:
        return []
    return [f"{OWED}: `{key}` is a row this commit adds; the table only shrinks: give the item a "
            "basis, or make it in a package" for key in sorted(set(tip) - set(base))]


def described_instance(words: str) -> list[str]:
    """The `DEPLOYMENT_SHAPES` the words hold, each named with what it matched."""
    return [f"{what} ({m.group(0)!r})" for what, shape in DEPLOYMENT_SHAPES
            for m in [shape.search(words)] if m]


def candidate_findings(items: list[Item], owed: dict[str, str]) -> list[str]:
    """What holds a `target-candidate` row while it is decided: the item is not on where zenoh-pico
    does not run it, and its name and words describe a use, not a deployment."""
    out: list[str] = []
    for item in items:
        if owed.get(item.key) != CANDIDATE:
            continue
        if not item.pico_default:
            out.append(f"{item.where}: `{item.key}` is a candidate and on by default, which "
                       "zenoh-pico is not: a candidate keeps zenoh-pico's default")
        for shape in described_instance(f"{item.key}\n{item.text}"):
            out.append(f"{item.where}: `{item.key}` is a candidate and its name or words hold "
                       f"{shape}: a candidate describes a use the protocol permits")
    return out


# --- a tree, whole ----------------------------------------------------------------------------


def read_rows(text: str | None) -> dict[str, row_table.Row] | None:
    """The owed table's rows by item, each with its notes; None for no table."""
    if text is None:
        return None
    try:
        table = row_table.parse(text)
    except row_table.Malformed as exc:
        raise Refused(f"{OWED}: {exc}") from exc
    return {row.key: row for row in table.rows}


def read_owed(text: str | None) -> dict[str, str] | None:
    rows = read_rows(text)
    return None if rows is None else {key: row.value for key, row in rows.items()}


def tree_items(tree: Tree) -> tuple[list[Item], list[str]]:
    text = tree.read(DECL)
    if text is None:
        raise Refused(f"{DECL} is not in the tree")
    data = wz_config.read_decl_toml(text)
    manifests = []
    for path in tree.manifests():
        body = tree.read(path)
        if body is not None:
            manifests.append(read_manifest(path, body))
    features, findings = feature_items(data, manifests)
    return decl_items(data) + features, findings


def check_tree(tree: Tree) -> tuple[list[str], list[Item], dict[str, str]]:
    items, findings = tree_items(tree)
    owed = read_owed(tree.read(OWED)) or {}
    return findings + judge(items, owed), items, owed


def render(items: list[Item], kept: dict[str, row_table.Row]) -> str:
    """The owed table of `items`: a row for each with no basis, its class and notes kept."""
    rows = tuple(
        row_table.Row(item.key, kept[item.key].value, kept[item.key].comments)
        if item.key in kept else row_table.Row(item.key, "unclassified")
        for item in sorted(items, key=lambda i: i.key)
        if item.basis is None and item.derived is None)
    return row_table.render(row_table.Table(tuple(HEADER.rstrip("\n").split("\n")), rows))


# --- selftest ---------------------------------------------------------------------------------

CITE = "\x60zenoh/src/api/session.rs\x60 @ \x60pub(crate) queryables\x60"


def _fixture() -> dict:
    return {
        "capability": [
            {"id": "own-door", "upstream_on": []},
            {"id": "pico-door", "upstream_on": ["zenoh-pico"]},
        ],
        "axis": [{"id": "role", "default": "client"}],
        "axis_option": [{"id": "client", "axis": "role", "upstream_on": ["zenoh-pico"]}],
        "policy": [{"id": "keep", "kind": "bool", "default": "off",
                    "original_default": {"zenoh-pico": "off"}}],
        "limit": [{"id": "ROWS", "upstream": {"zenoh": "none", "cite": ["a cite"]},
                   "pico": {"bound": "none"}}],
        "profile": [],
        "protocol_fact": [{"id": "patch", "pico": "1"}],
        "upstream_switch": [],
    }


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, cond: bool) -> None:
        if not cond:
            failures.append(name)

    base = _fixture()
    items = decl_items(base)
    keys = {i.key for i in items}
    owed_now = {"capability own-door": "unclassified", "policy keep on": "unclassified",
                "limit ROWS": "unclassified"}
    expect("the items of a declaration are its rows and each policy value",
           keys == {"capability own-door", "capability pico-door", "axis_option role client",
                    "policy keep off", "policy keep on", "limit ROWS", "protocol_fact patch"})
    expect("a declaration whose ungrounded items are all owed passes", judge(items, owed_now) == [])
    expect("an item added with no basis and no row is refused",
           any("\x60capability new-door\x60 has no basis" in f for f in judge(
               decl_items({**base, "capability": base["capability"] + [{"id": "new-door"}]}),
               owed_now)))
    expect("a refusal names the place its item's basis is written in",
           all(place in judge([Item(key, where)], {})[0] for key, where, place in (
               ("feature wz-x own-door", "crates/wz-x/Cargo.toml",
                "[package.metadata.wz.basis] of crates/wz-x/Cargo.toml, as `own-door = "),
               ("policy keep on", "[[policy]] keep",
                f"[policy.basis] of its row in {DECL}, as `on = "),
               ("limit ROWS", "[[limit]] ROWS", f"the key `basis` of its row in {DECL}: "))))
    expect("a row whose item now has a basis is refused until it is removed",
           any("has a basis now" in f for f in judge(decl_items({**base, "capability": [
               {"id": "own-door", "basis": "use: answer a peer that asks."},
               base["capability"][1]]}), owed_now)))
    expect("a row that names no item is refused", any("names no item" in f for f in judge(
        items, {**owed_now, "capability gone": "unclassified"})))
    expect("a class no reading has is refused", any("has the class" in f for f in judge(
        items, {**owed_now, "limit ROWS": "maybe"})))
    expect("a commit that adds a row to the table is refused",
           grown(owed_now, {**owed_now, "capability new-door": "target"}) != []
           and grown(owed_now, {k: v for k, v in owed_now.items() if k != "limit ROWS"}) == []
           and grown(None, owed_now) == [])
    expect("a basis written where a key already states one is a copy",
           any("is a copy" in f for f in judge(decl_items({**base, "capability": [
               base["capability"][0], {**base["capability"][1], "basis": "use: a door."}]}),
               owed_now)))
    expect("an upstream basis stands on an anchored citation, and a use is one sentence",
           basis_findings(f"upstream: zenoh keeps them in a map ({CITE}).") == []
           and basis_findings("upstream: zenoh does this.") != []
           # Split, so the citation gate's scan of this file finds no line form in it.
           and basis_findings("upstream: see zenoh/src/api/session" + ".rs:12 there.") != []
           and basis_findings("use: a peer on a lossy link resends.") == []
           and basis_findings("use: one. Two.") != []
           and basis_findings("use: no stop") != []
           and basis_findings("because the deployment wants it.") != [])
    pico_cite = ("upstream: zenoh-pico does (\x60vendor/zenoh-pico/src/net/session.c\x60 @ "
                 "\x60_z_open\x60).")
    zc_cite = "upstream: zenoh-c does (\x60zenoh-c/src/get.rs\x60 @ \x60z_get\x60)."
    expect("a zenoh-pico and a zenoh-c anchor are upstream bases too",
           basis_findings(pico_cite) == [] and basis_findings(zc_cite) == [])
    flagged = {**base, "capability": base["capability"] + [
        {"id": "on-door", "upstream_off": ["zenoh-pico"], "help": "Opens a door."},
        {"id": "mends", "upstream_off": ["zenoh-pico"], "defect": "z_put 0 scene-lost", "help": "Asks again."},
        {"id": "off-door", "default": "off", "help": "Opens the door our cars ask for."}]}
    rows = {**owed_now, "capability on-door": CANDIDATE, "capability off-door": CANDIDATE,
            "capability mends": CANDIDATE}
    held = candidate_findings(decl_items(flagged), rows)
    expect("a candidate on by default where zenoh-pico is not, or describing a deployment, is "
           "refused", len(held) == 2 and any("on-door` is a candidate and on by default" in f
                                              for f in held)
           and any("off-door` is a candidate and its name or words hold a word" in f for f in held))
    expect("a candidate policy value that is not the default holds",
           candidate_findings(decl_items(base), {"policy keep on": CANDIDATE}) == [])
    expect("a ticket's id, an address, an endpoint and a node's id describe an instance, and a "
           "use does not", all(described_instance(w) for w in (
               "asked in AB-1234", "at 192.168.1.10", "tcp/[::1]:7447", "node 0123456789abcdef"))
           and described_instance("UTF-8 text of a deployment, kept by a vendor/zenoh-pico "
                                  "consumer for a product of two sizes.") == [])
    manifest = read_manifest("crates/x/Cargo.toml", (
        '[package]\nname = "x"\n\n[features]\ndefault = ["a"]\na = []\nb = [\n    "a",\n]\n'
        '"c" = []\n\n[[bin]]\nname = "x"\n\n[package.metadata.wz.basis]\na = "use: a thing."\nz = \'use: gone.\'\n'))
    expect("a manifest's features and bases are read",
           manifest.package == "x" and manifest.features == ["default", "a", "b", "c"]
           and manifest.bases == {"a": "use: a thing.", "z": "use: gone."})
    fitems, ffind = feature_items(base, [manifest])
    expect("each feature but default is an item, with its basis",
           {i.key: i.basis for i in fitems} == {"feature x a": "use: a thing.",
                                                "feature x b": None, "feature x c": None})
    expect("a basis of no feature is refused", any("\x60z\x60, which is no feature" in f
                                                    for f in ffind))
    held = read_manifest(CAPABILITY_MANIFESTS[1], '[package]\nname = "wz-capi-pico"\n[features]\n'
                         'own-door = []\nplumbing = []\n[package.metadata.wz.basis]\n'
                         'own-door = "use: x."\n')
    hitems, hfind = feature_items(base, [held])
    expect("a capability's feature is the capability, and a basis on it is a copy",
           [i.key for i in hitems] == ["feature wz-capi-pico plumbing"]
           and any("is a copy" in f for f in hfind))
    switched = {**base, "upstream_switch": [{"original": "zenoh-pico", "switch": "Z_FEATURE_X",
                                             "class": "maps", "anchor": "wz-capi-pico/plumbing"}]}
    expect("a feature a maps row anchors is derived",
           feature_items(switched, [held])[0][0].derived == "upstream_switch zenoh-pico Z_FEATURE_X")
    noted = row_table.Row("limit ROWS", "target", ("# owed a move",))
    owed_text = render(items, {"limit ROWS": noted})
    expect("the rendered table is the owed items, each class and note kept, and reads back",
           read_owed(owed_text) == {"capability own-door": "unclassified",
                                    "limit ROWS": "target", "policy keep on": "unclassified"}
           and read_rows(owed_text)["limit ROWS"] == noted)
    hook = (ROOT / ".githooks" / "pre-push").read_text(encoding="utf-8")
    lanes = (ROOT / "scripts" / "run-ci.sh").read_text(encoding="utf-8")
    expect("the push hook runs this gate on the landing, and Layer C0 runs both arms",
           "scripts/lib/neutral_basis_gate.py --range" in hook
           and "scripts/lib/neutral_basis_gate.py --selftest" in lanes
           and "scripts/lib/neutral_basis_gate.py --check" in lanes)
    for name in failures:
        print(f"neutral_basis_gate selftest: FAIL {name}", file=sys.stderr)
    if failures:
        return 1
    print("neutral_basis_gate selftest: every case passes")
    return 0


# --- main -------------------------------------------------------------------------------------


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="Every value wz declares has a basis beside it.")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="judge the checkout")
    mode.add_argument("--range", metavar="BASE..TIP", help="judge TIP and the rows it adds")
    mode.add_argument("--fill", action="store_true", help="print the owed table of the checkout")
    mode.add_argument("--list", action="store_true", help="print every item and its basis")
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        if args.fill or args.list:
            items, _ = tree_items(Tree())
            kept = read_rows(Tree().read(OWED)) or {}
            owed = {key: row.value for key, row in kept.items()}
            if args.fill:
                sys.stdout.write(render(items, kept))
            else:
                for item in sorted(items, key=lambda i: i.key):
                    where = ("basis" if item.basis is not None else item.derived
                             or f"owed {owed.get(item.key, 'unclassified')}")
                    print(f"{item.key}\t{where}")
            return 0
        if args.range:
            base, sep, tip = args.range.partition("..")
            if not sep or not base or not tip:
                ap.error("--range takes BASE..TIP")
            findings, items, owed = check_tree(Tree(tip))
            findings += grown(read_owed(Tree(base).read(OWED)), owed)
        else:
            findings, items, owed = check_tree(Tree())
        findings += candidate_findings(items, owed)
    except Refused as exc:
        print(f"neutral_basis_gate: cannot judge: {exc}", file=sys.stderr)
        return 2
    for finding in findings:
        print(f"neutral_basis_gate: FAIL {finding}")
    grounded = sum(1 for i in items if i.basis is not None or i.derived is not None)
    print(f"neutral_basis_gate: {len(items)} item(s), {grounded} with a basis, {len(owed)} owed "
          f"row(s): {'FAIL' if findings else 'PASS'}")
    return 1 if findings else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
