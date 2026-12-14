#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- form coverage: every arm a feature of a local crate gates is
compiled by a declared build, and every shipped image is built in exactly its form.

    form_coverage_gate.py --check [--rev REV]
    form_coverage_gate.py --gaps [--rev REV]
    form_coverage_gate.py --selftest

## Why

Cargo resolves a build's features once for every package it compiles, so a package is compiled
with the union of what each package of the build asks of it. A lane that builds the whole
workspace compiles a crate with a feature on that the crate's own build leaves off, and the
crate's `cfg(not(feature = ".."))` arm is then compiled by no run at all: a defect in it, a
warning or a broken import, is seen first by whoever builds the crate alone (2026-12-12, the legs
of Layer C1bnl). No verdict is red (owner, 2026-12-12), and an arm no build compiles has none.

## What it reads

* **The arms** (`population`): each local package of each workspace of the tree, and each feature
  its manifest declares (or an optional dependency's implicit one) that a `feature = "<f>"` of one
  of its Rust sources names, outside comments. Each such feature has two arms, on and off.
  A copy of a published crate that `[patch]` selects (`patched_copies`) has no arms here: which
  of them hold together is its publisher's statement, the copy exists for the one form the graph
  resolves, and a build of it in another form is its publisher's. That a build compiles the copy is
  asked of it as of any package.
* **The forms** (`forms`), each one resolution of features, as a build makes it:
  - each cargo call of each lane of lanes.toml that `lane_digest` reads (`lane_digest.lane_forms`);
    a call it cannot read is in no form, as it is in no lane's key but as opaque;
  - each leg of the legs table (Layer C1bnl's `cargo test -p <pkg> --features <tokens>`, without
    the default set where a token says `-default`);
  - each cargo call a hosted job's step makes itself, outside run-ci.sh, read the same way;
  - each case of the size and capability gate (`capability_cost_gate.CASES`, Layer C1cs), with the
    features `capability_cost_gate.feature_list` resolves for it, which a profile's case reads
    from the one resolver (`wz_config`).
  Each form's set of features of every package it compiles is `lane_graph.feature_sets`: a set
  that may hold more than cargo turns on (a weak feature's dependency) and never less, so an off
  arm is counted only where it is surely off. A package asked for every feature has no set and
  covers on arms only.
* **The images**: each image `scripts/size-verdict.sh` judges a landing by (`IMAGE`) is a case of
  that gate, so it is built in exactly its form by the lane that runs it.

## The verdict

A gap is a package no form compiles (`<dir> * built`), a feature arm no form compiles
(`<dir> <feature> on|off`), a program that spawns cargo from an argv list no reader names
(`spawner <program>`, unless `READ_SPAWNERS` reads its forms another way), or a lane's or a hosted
job's call whose features are computed (`unnamed <lane> <subcommand> <package>`): what those build
is unknown, so a new one fails as a new gap does, and its features are spelled in the call or read
from a declaration this gate reads. `GAPS` lists the gaps the tree had when this gate came, each a debt;
a gap not listed fails (a feature, a `cfg` or a crate added with no build of its arm), and so does
a listed one that is no gap any more (the list shrinks with the work that pays it). A lane whose
calls cannot be read, a leg whose package resolves to nothing, a case whose features do not
resolve and an image that is no case fail too: a form unread is coverage unknown.

## What it does NOT see

Whether a test runs in the arm: a build that compiles it is coverage, as the compiler is the
first reader of an arm. A cfg on a target, `test` or a combination of features: the population is
one feature at a time. A change this tree makes inside a feature's arm of a patched copy: its patch
note says what it changes. A call whose features are computed (`"$F"`, an argv list): it builds a form
no reader can name, so the arms it may compile are gaps until a call names them.
"""

from __future__ import annotations

import argparse
import posixpath
import re
import sys
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_graph  # noqa: E402 -- after the path insert

GAPS = "scripts/lib/form_coverage_gaps.txt"
SIZE_VERDICT = "scripts/size-verdict.sh"
WORKFLOWS = ".github/workflows"
EXIT_PASS, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
#: (lane, subcommand, package) of each call whose features no reader can name, read by `lane_forms`
UNNAMED: set[tuple[str, str, str]] = set()
#: The programs that spawn cargo from an argv list whose forms this gate reads another way: a
#: spawner not here builds forms no reader names, and is a finding unless `GAPS` lists it.
READ_SPAWNERS = {
    "scripts/lib/capability_cost_gate.py": "each case is a form (case_forms)",
    "scripts/lib/nondefault_legs.py": "each leg is a form (leg_forms)",
}


def unnamed_rows(unnamed: Iterable[tuple[str, str, str]]) -> set[str]:
    """The rows of the calls no reader names: `spawner <program>` for a program that spawns cargo
    from an argv list and is not read another way (`READ_SPAWNERS`), `unnamed <lane> <sub>
    <package>` for a shell call whose features are computed. Each is a gap: what it builds is unknown."""
    out: set[str] = set()
    for lane, sub, pkg in unnamed:
        if sub.startswith("argv of "):
            program = sub[len("argv of "):]
            if program not in READ_SPAWNERS:
                out.add(f"spawner {program}")
        else:
            out.add(f"unnamed {lane} {sub.split()[0]} {pkg}")
    return out

#: A feature a cfg names, after comments are taken out.
FEATURE = re.compile(r'\bfeature\s*=\s*"([^"\\]+)"')
#: Where a `[patch]` entry says its copy is.
PATCH_PATH = re.compile(r'\bpath\s*=\s*"([^"]+)"')
#: The images of a landing's size verdict: `declare -A IMAGE=([nostd]=<case id> ...)`.
IMAGES = re.compile(r"^declare -A IMAGE=\((?P<body>[^)]*)\)", re.M)


class Form(NamedTuple):
    """One resolution of features: who builds it, the workspace, the packages named, what is asked."""
    source: str
    root: str
    keys: tuple[str, ...]
    ask: lane_graph.Ask


class Gap(NamedTuple):
    path: str
    feature: str
    arm: str

    def line(self) -> str:
        return f"{self.path} {self.feature} {self.arm}"


def without_comments(text: str) -> str:
    """Rust text with its line and block comments blanked; string literals kept."""
    out: list[str] = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif text.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
            out.append(" ")
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(text[i:j + 1])
            i = j + 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def cfg_features(text: str) -> set[str]:
    return set(FEATURE.findall(without_comments(text)))


class Arms(NamedTuple):
    #: the package's directory, which names it across workspaces
    path: str
    name: str
    features: frozenset[str]


def patched_copies(root: str, manifest: str) -> set[str]:
    """The directories the `[patch.<registry>]` tables of the workspace manifest of `root` select."""
    out: set[str] = set()
    inside = False
    for line in manifest.splitlines():
        if line.startswith("["):
            inside = line.startswith("[patch.")
        elif inside and not line.startswith("#"):
            out.update(posixpath.normpath(posixpath.join(root, at)) for at in PATCH_PATH.findall(line))
    return out


def population(tree, spaces: dict[str, lane_graph.Workspace]) -> dict[str, Arms]:
    """{package directory: its gated features} of every local package of every workspace."""
    out: dict[str, Arms] = {}
    for root, ws in sorted(spaces.items()):
        local = [k for k, p in ws.packages.items() if not p.source and len(p.dirs) == 1 and not p.gitlinks]
        rs = [p for p in tree.under(root) if p.endswith(".rs")]
        sources = lane_graph.package_sources(spaces, root, local, rs)
        ws_text = tree.text(f"{root}/Cargo.toml" if root else "Cargo.toml") or ""
        copies = patched_copies(root, ws_text)
        for key in local:
            p = ws.packages[key]
            d = p.dirs[0]
            if d in out:
                continue
            if d in copies and not p.member:
                out[d] = Arms(d, p.name, frozenset())
                continue
            model = lane_graph.feature_model(tree.text(f"{d}/Cargo.toml" if d else "Cargo.toml") or "", ws_text)
            declared = set(model.features) | {x.name for x in model.deps if x.optional} if model else set()
            named: set[str] = set()
            for path in sources.get(key, []):
                named |= cfg_features(tree.text(path) or "")
            out[d] = Arms(d, p.name, frozenset((named & declared) - {"default"}))
    return out


def compiled(tree, spaces: dict[str, lane_graph.Workspace], forms: Iterable[Form]
             ) -> dict[str, list[tuple[str, frozenset[str] | None]]]:
    """{package directory: (the form's source, the features it compiles the package with, None for
    every one)} of every local package a form compiles."""
    out: dict[str, list[tuple[str, frozenset[str] | None]]] = {}
    for f in forms:
        ws = spaces[f.root]
        for key, on in lane_graph.feature_sets(tree, ws, {k: f.ask for k in f.keys}).items():
            p = ws.packages[key]
            if not p.source and len(p.dirs) == 1 and not p.gitlinks:
                out.setdefault(p.dirs[0], []).append((f.source, on))
    return out


def gaps(arms: dict[str, Arms], built: dict[str, list[tuple[str, frozenset[str] | None]]]) -> list[Gap]:
    """Each package no form compiles, and each arm of a gated feature no form compiles."""
    out: list[Gap] = []
    for d, a in sorted(arms.items()):
        got = built.get(d) or []
        if not got:
            out.append(Gap(d, "*", "built"))
            continue
        for feat in sorted(a.features):
            if not any(on is None or feat in on for _, on in got):
                out.append(Gap(d, feat, "on"))
            if not any(on is not None and feat not in on for _, on in got):
                out.append(Gap(d, feat, "off"))
    return out


def why_gap(g: Gap, built: dict[str, list[tuple[str, frozenset[str] | None]]]) -> str:
    """What compiles a gap's package: the forms that hold its other arm, which name the build an
    arm's leg is shaped after."""
    got = built.get(g.path) or []
    if g.arm == "built":
        return "no form compiles the package"
    if g.arm == "off":
        held = sorted({s for s, on in got if on is None or g.feature in on})
        return f"on in all {len(held)} form(s) that compile it: {', '.join(held[:4])}{' ...' if len(held) > 4 else ''}"
    held = sorted({s for s, on in got if on is not None and g.feature not in on})
    return f"off in all {len(held)} form(s) that compile it: {', '.join(held[:4])}{' ...' if len(held) > 4 else ''}"


def held_by(line: str, built: dict[str, list[tuple[str, frozenset[str] | None]]]) -> list[str]:
    """The forms that compile the arm a row of `GAPS` names, for a row that is no gap now."""
    parts = line.split()
    if len(parts) != 3 or parts[2] not in ("on", "off", "built"):
        return []
    path, feat, arm = parts
    got = built.get(path) or []
    if arm == "built":
        return sorted({s for s, _ in got})
    if arm == "on":
        return sorted({s for s, on in got if on is None or feat in on})
    return sorted({s for s, on in got if on is not None and feat not in on})


def read_gaps(text: str | None) -> set[str]:
    return {line.strip() for line in (text or "").splitlines() if line.strip() and not line.startswith("#")}


def judge(found: list[Gap], listed: set[str], unnamed: set[str] | None = None,
          built: dict[str, list[tuple[str, frozenset[str] | None]]] | None = None) -> list[str]:
    """The findings: a gap or an unnamed call `GAPS` does not list, and a listed row that is
    neither now."""
    now = {g.line() for g in found} | (unnamed or set())
    out = [f"NEW {line}: no reader names the form it builds; spell its features, or read them from a "
           f"declaration this gate reads" if line.startswith(("spawner ", "unnamed ")) else
           f"NEW {line}: no declared build compiles it; add a leg or a lane call that does"
           for line in sorted(now - listed)]
    for line in sorted(listed - now):
        by = held_by(line, built or {})
        out.append(f"STALE {line}: a declared build compiles it now; take its row out of {GAPS}"
                   + (f" (compiled by {', '.join(by[:6])}{' ...' if len(by) > 6 else ''})" if by else ""))
    return out


# -- the forms of the tree ---------------------------------------------------------------------------


def lane_forms(ctx) -> tuple[list[Form], list[str]]:
    import lane_digest

    forms: list[Form] = []
    unread: list[str] = []
    for lane in sorted(ctx.decls):
        if lane not in ctx.dispatch:
            continue
        try:
            got = lane_digest.lane_forms(ctx, lane)
        except lane_digest.DigestError as err:
            unread.append(f"UNREAD lane {lane}: {err}")
            continue
        forms += [Form(f"lane {lane}", f.root, f.keys, f.ask) for f in got]
        UNNAMED.update((lane, sub, ctx.spaces[root].packages[key].name)
                       for root, sub, key in lane_digest.lane_unnamed(ctx, lane))
    return forms, unread


def job_forms(ctx, workflows: dict[str, str]) -> list[Form]:
    """Each cargo call a hosted job's step makes itself, outside the dispatch script
    (`lane_digest.text_forms`): a step that runs a lane is the lane's."""
    import lane_digest

    out: list[Form] = []
    for source, run in job_steps(workflows):
        out += [Form(source, f.root, f.keys, f.ask) for f in lane_digest.text_forms(ctx, run)]
        UNNAMED.update((source.replace(" ", ":"), sub, ctx.spaces[root].packages[key].name)
                       for root, sub, key in lane_digest.text_unnamed(ctx, run))
    return out


def job_steps(workflows: dict[str, str]) -> list[tuple[str, str]]:
    """(`job <workflow>:<job>`, the step's shell text) of each step of each job that names cargo."""
    import commit_verdict

    out: list[tuple[str, str]] = []
    for name, text in sorted(workflows.items()):
        doc = commit_verdict.workflow_doc(text) or {}
        for job_id, job in sorted((doc.get("jobs") or {}).items()):
            for step in (job or {}).get("steps") or [] if isinstance(job, dict) else []:
                run = step.get("run") if isinstance(step, dict) else None
                if isinstance(run, str) and "cargo" in run:
                    out.append((f"job {name}:{job_id}", run))
    return out


def leg_forms(spaces: dict[str, lane_graph.Workspace], text: str | None) -> tuple[list[Form], list[str]]:
    import row_table

    forms: list[Form] = []
    unread: list[str] = []
    for leg in row_table.legs(row_table.parse(text or "")):
        got = lane_graph.resolve(spaces, leg.package)
        if not got:
            unread.append(f"UNREAD leg {leg.name}: its package {leg.package} resolves to no package")
            continue
        feats = frozenset(t for t in leg.tokens if t != "-default" and not t.startswith("@"))
        for root, key in got:
            forms.append(Form(f"leg {leg.name}", root, (key,), lane_graph.Ask(feats, "-default" not in leg.tokens)))
    return forms, unread


def case_forms(spaces: dict[str, lane_graph.Workspace]) -> tuple[list[Form], list[str], set[str]]:
    import capability_cost_gate as g

    forms: list[Form] = []
    unread: list[str] = []
    for case in g.CASES:
        try:
            listed = g.feature_list(case)
        except Exception as err:  # noqa: BLE001 -- a profile that does not resolve says why
            unread.append(f"UNREAD case {case.id}: its features do not resolve: {err}")
            continue
        package = g.artifact_package(case.package)
        feats = frozenset() if listed is None else frozenset(
            f for f in g.artifact_features(case.package, listed).split(",") if f)
        got = lane_graph.resolve(spaces, package)
        if not got:
            unread.append(f"UNREAD case {case.id}: its package {package} resolves to no package")
        for root, key in got:
            forms.append(Form(f"case {case.id}", root, (key,), lane_graph.Ask(feats, listed is None, None, False)))
    return forms, unread, {c.id for c in g.CASES}


def images(text: str | None) -> dict[str, str]:
    m = IMAGES.search(text or "")
    if not m:
        return {}
    return dict(re.findall(r"\[(\w+)\]=([\w.-]+)", m.group("body")))


def image_findings(named: dict[str, str], cases: set[str]) -> list[str]:
    if not named:
        return [f"IMAGE {SIZE_VERDICT}: no IMAGE table names the images a landing is judged by"]
    return [f"IMAGE {short}: {case} is no case of capability_cost_gate.CASES, so no lane builds it in its form"
            for short, case in sorted(named.items()) if case not in cases]


def read(root: Path, rev: str) -> tuple[list[Gap], list[str], dict]:
    import lane_digest
    import row_table

    ctx = lane_digest.context(root, rev)
    tree, spaces = ctx.tree, ctx.spaces
    forms, unread = lane_forms(ctx)
    forms += job_forms(ctx, {p.rsplit("/", 1)[1]: tree.text(p) or "" for p in tree.under(WORKFLOWS)
                             if p.endswith((".yml", ".yaml"))})
    more, why = leg_forms(spaces, tree.text(row_table.LEGS_TABLE))
    forms += more
    unread += why
    more, why, cases = case_forms(spaces)
    forms += more
    unread += why
    unread += image_findings(images(tree.text(SIZE_VERDICT)), cases)
    arms = population(tree, spaces)
    built = compiled(tree, spaces, forms)
    found = gaps(arms, built)
    stats = {"packages": len(arms), "arms": 2 * sum(len(a.features) for a in arms.values()), "forms": len(forms),
             "why": {g.line(): why_gap(g, built) for g in found}, "built": built}
    return found, unread, stats


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    from git_tree import MemoryTree

    failures: list[str] = []

    def check(name: str, ok: bool, got: object = None) -> None:
        if not ok:
            failures.append(f"{name}: {got!r}")

    check("a comment's feature is no arm, a cfg's and a cfg_attr's are",
          cfg_features('// #[cfg(feature = "a")]\n/* feature = "b" /* nested */ */\n#[cfg(not(feature = "c"))]\n'
                       '#[cfg_attr(feature = "d", derive(Debug))]\nconst S: &str = "//";\n#[cfg(feature = "e")]\n')
          == {"c", "d", "e"})
    files = {
        "w/Cargo.toml": '[workspace]\nmembers = ["top", "low", "lone"]\n',
        "w/top/Cargo.toml": '[package]\nname = "top"\nversion = "0.1.0"\n\n[dependencies]\n'
                            'low = { path = "../low", features = ["fast"] }\n\n[features]\ndefault = ["log"]\nlog = []\n',
        "w/top/src/lib.rs": '#[cfg(feature = "log")]\npub fn l() {}\n#[cfg(feature = "undeclared")]\npub fn u() {}\n',
        "w/low/Cargo.toml": '[package]\nname = "low"\nversion = "0.1.0"\n\n[features]\nfast = []\nslow = []\n',
        "w/low/src/lib.rs": '#[cfg(feature = "fast")]\npub fn f() {}\n#[cfg(not(feature = "fast"))]\npub fn n() {}\n'
                            '#[cfg(feature = "slow")]\npub fn s() {}\n',
        "w/lone/Cargo.toml": '[package]\nname = "lone"\nversion = "0.1.0"\n\n[features]\nx = []\n',
        "w/lone/src/lib.rs": '#[cfg(feature = "x")]\npub fn x() {}\n',
        "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "lone"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "low"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "top"\nversion = "0.1.0"\ndependencies = [\n "low",\n]\n'),
    }
    tree = MemoryTree(files)
    spaces = lane_graph.workspaces(tree)
    ws = spaces["w"]
    top, low, lone = ws.find("top")[0], ws.find("low")[0], ws.find("lone")[0]
    arms = population(tree, spaces)
    # Red if an undeclared name or `default` is an arm, or a package's arms are another's.
    check("each package's gated features are its declared ones",
          {d: sorted(a.features) for d, a in arms.items()} == {"w/top": ["log"], "w/low": ["fast", "slow"],
                                                               "w/lone": ["x"]}, arms)

    patched = {
        "Cargo.toml": '[workspace]\nmembers = ["own"]\nexclude = ["third"]\n\n[patch.crates-io]\n'
                      '# kept = { path = "own" }\nx = { path = "third/x" }\n\n[profile.dev]\n',
        "own/Cargo.toml": '[package]\nname = "own"\nversion = "0.1.0"\n\n[dependencies]\nx = "1"\n\n'
                          '[features]\na = []\n',
        "own/src/lib.rs": '#[cfg(feature = "a")]\npub fn a() {}\n',
        "third/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\n\n[features]\nb = []\n',
        "third/x/src/lib.rs": '#[cfg(feature = "b")]\npub fn b() {}\n',
        "Cargo.lock": ('version = 3\n\n[[package]]\nname = "own"\nversion = "0.1.0"\ndependencies = [\n "x",\n]\n\n'
                       '[[package]]\nname = "x"\nversion = "1.0.0"\n'),
    }
    copied = population(MemoryTree(patched), lane_graph.workspaces(MemoryTree(patched)))
    # Red if a published crate's arms are this tree's to build, or a member's are taken for a copy's.
    check("a patched copy of a published crate is a package with no arm of its own",
          {d: sorted(a.features) for d, a in copied.items()} == {"own": ["a"], "third/x": []}, copied)
    check("and one no form compiles is a gap", [g.line() for g in gaps(copied, {"own": [("leg", frozenset())]})]
          == ["own a on", "third/x * built"], [g.line() for g in gaps(copied, {"own": [("leg", frozenset())]})])
    check("a patch of no table is none", patched_copies("w", '[dependencies]\nx = { path = "../x" }\n') == set()
          and patched_copies("w", '[patch.crates-io]\nx = { path = "../x" }\n') == {"x"})

    def form(source: str, key: str, feats, default: bool = True) -> Form:
        return Form(source, "w", (key,), lane_graph.Ask(None if feats is None else frozenset(feats), default))

    # The workspace's build alone: top turns low's `fast` on, so low's off arm is compiled by none.
    whole = [form("lane W", top, ())]
    found = {g.line() for g in gaps(arms, compiled(tree, spaces, whole))}
    check("a feature a dependent turns on leaves its off arm uncompiled; a package no form builds is a gap",
          found == {"w/top log off", "w/low fast off", "w/low slow on", "w/lone * built"}, sorted(found))
    alone = whole + [form("leg low", low, ()), form("leg top", top, (), False), form("lane all", lone, None),
                     form("leg slow", low, ("slow",))]
    found = {g.line() for g in gaps(arms, compiled(tree, spaces, alone))}
    # Red if a form's features are read as the merge of the forms (low built alone is low with
    # `fast` off), or every feature is read as covering an off arm.
    check("the crate built alone compiles the off arm; every feature covers on arms only",
          found == {"w/lone x off"}, sorted(found))
    check("a gap the list does not hold and a row that is no gap fail",
          judge(gaps(arms, compiled(tree, spaces, alone)), {"w/lone x off", "w/top log off"})
          == [f"STALE w/top log off: a declared build compiles it now; take its row out of {GAPS}"])
    built_whole = compiled(tree, spaces, whole)
    check("a gap says which forms hold the arm it lacks",
          why_gap(Gap("w/low", "fast", "off"), built_whole) == "on in all 1 form(s) that compile it: lane W"
          and why_gap(Gap("w/lone", "*", "built"), built_whole) == "no form compiles the package",
          why_gap(Gap("w/low", "fast", "off"), built_whole))
    rows = unnamed_rows({("C0", "argv of scripts/lib/x.py", "a"), ("C0", "argv of scripts/lib/x.py", "b"),
                         ("C1cs", "argv of scripts/lib/capability_cost_gate.py", "a"), ("C1", "build", "wz")})
    # Red if a spawner whose forms are read another way is a gap, or one that is not is no gap.
    check("an unread spawner is one row, a read one none, a computed shell call its own row",
          rows == {"spawner scripts/lib/x.py", "unnamed C1 build wz"}, rows)
    check("an unnamed call not listed fails, and one listed passes",
          judge([], {"unnamed C1 build wz"}, rows)[0].startswith("NEW spawner scripts/lib/x.py: no reader names")
          and judge([], rows, rows) == [], judge([], {"unnamed C1 build wz"}, rows))
    check("a row that is no gap names the forms that compile its arm",
          judge([], {"w/low fast off"}, set(), compiled(tree, spaces, alone))
          == [f"STALE w/low fast off: a declared build compiles it now; take its row out of {GAPS} "
              "(compiled by leg low, leg slow)"],
          judge([], {"w/low fast off"}, set(), compiled(tree, spaces, alone)))
    check("a listed gap passes", judge(gaps(arms, compiled(tree, spaces, alone)), {"w/lone x off"}) == [])
    check("and a new one does not", judge(gaps(arms, compiled(tree, spaces, whole)), set())[0].startswith("NEW "))

    import row_table

    legs_text = row_table.legs_text(["low|lane|-default,slow|", "ghost|lane|x|"])
    got, unread = leg_forms(spaces, legs_text)
    check("a leg is its package without the default set where it says so; a ghost package is unread",
          [(f.keys, f.ask.features, f.ask.default) for f in got] == [((low,), frozenset({"slow"}), False)]
          and len(unread) == 1 and unread[0].startswith("UNREAD leg ghost:"), (got, unread))
    wf = ("on: push\njobs:\n  fuzz:\n    runs-on: x\n    steps:\n      - uses: a/b@v1\n"
          "      - run: cargo build -p wz-fuzz\n      - run: echo hi\n  lane:\n    runs-on: x\n    steps:\n"
          "      - run: bash scripts/run-ci.sh --layer C1\n")
    check("each step of a job that names cargo is read, and no other",
          job_steps({"f.yml": wf}) == [("job f.yml:fuzz", "cargo build -p wz-fuzz")], job_steps({"f.yml": wf}))
    script = 'x=1\ndeclare -A IMAGE=([nostd]=pico-client [pdef]=pico-default [api]=pico-api)\n'
    check("the images of the size verdict are read",
          images(script) == {"nostd": "pico-client", "pdef": "pico-default", "api": "pico-api"})
    check("an image that is no case fails, as does no table",
          image_findings(images(script), {"pico-client", "pico-default"})
          == ["IMAGE api: pico-api is no case of capability_cost_gate.CASES, so no lane builds it in its form"]
          and image_findings({}, set())[0].startswith("IMAGE "))
    if failures:
        for f in failures:
            print(f"form-coverage selftest FAIL: {f}", file=sys.stderr)
        return EXIT_FAIL
    print("form-coverage selftest: OK")
    return EXIT_PASS


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="form_coverage_gate.py", description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--gaps", action="store_true", help="print every gap, the lines of " + GAPS)
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--rev", default="HEAD")
    ap.add_argument("--root", type=Path, default=ROOT)
    try:
        args = ap.parse_args(argv)
    except SystemExit as exit_:
        return EXIT_USAGE if exit_.code else EXIT_PASS
    if args.selftest:
        return selftest()
    root = args.root.resolve()
    found, unread, stats = read(root, args.rev)
    if args.gaps:
        for line in sorted({g.line() for g in found} | unnamed_rows(UNNAMED)):
            print(line)
        for line in unread:
            print(f"# {line}", file=sys.stderr)
        return EXIT_PASS
    import lane_digest

    listed = read_gaps(lane_digest.context(root, args.rev).tree.text(GAPS))
    unnamed = unnamed_rows(UNNAMED)
    findings = unread + judge(found, listed, unnamed, stats["built"])
    print(f"form-coverage: {stats['packages']} package(s), {stats['arms']} arm(s), {stats['forms']} form(s); "
          f"{len(found)} gap(s), {len(listed)} listed; {len(findings)} finding(s)")
    for line in findings:
        print(f"  {line}")
    for line in sorted(listed & {g.line() for g in found}):
        print(f"  listed: {line} -- {stats['why'][line]}")
    said = {f"unnamed {lane} {sub.split()[0]} {pkg}": sub for lane, sub, pkg in UNNAMED if not sub.startswith("argv ")}
    for line in sorted(listed & unnamed):
        print(f"  listed: {line}" + (f" -- {said[line]}" if line in said else ""))
    return EXIT_FAIL if findings else EXIT_PASS


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
