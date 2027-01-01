#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- form coverage: every arm a feature of a local crate gates is
compiled by a declared build, and every packaged image is built in exactly its form.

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
  An arm the crate refuses has no build (`refused_arms`): a `compile_error!` of its library that a
  build of the arm fires whatever its other features are. One that another feature can answer
  (`not(any(feature = "a", feature = "b"))`) refuses a combination and no arm.
* **The forms** (`forms`), each one resolution of features, as a build makes it:
  - each cargo call of each lane of lanes.toml that `lane_digest` reads (`lane_digest.lane_forms`);
    a call it cannot read is in no form, as it is in no lane's key but as opaque;
  - each leg of the legs table (Layer C1bnl's `cargo test -p <pkg> --features <tokens>`, without
    the default set where a token says `-default`);
  - each cargo call a hosted job's step makes itself, outside run-ci.sh, read the same way;
  - each configuration Layer C1bf clippies (`plan_forms`): the lane's call is computed, from what
    each member's manifest declares, and `doc_feature_sets.clippy_arguments` reads that
    declaration, so each member is compiled in each of its largest sets and as it builds alone;
  - each case of the size and capability gate (`capability_cost_gate.CASES`, Layer C1cs), with the
    features `capability_cost_gate.feature_list` resolves for it, which a profile's case reads
    from the one resolver (`wz_config`).
  Each form's set of features of every package it compiles is `lane_graph.feature_sets`: a set
  that may hold more than cargo turns on (a weak feature's dependency) and never less, so an off
  arm is counted only where it is surely off. A package asked for every feature has no set and
  covers on arms only.
* **The images**: each image `scripts/size-verdict.sh` judges a landing by (its `ACTION` table) is
  made by the bx product action it names, whose `run` (bx.toml) builds that image with
  `scripts/lib/size_image.py`; and each image that program builds as a case of that gate (its
  `IMAGES`) is a case, so it is built in exactly its form by the lane that runs it. The all-doors
  DLL (its `SHIP`) is no case: Layer C1pd links it.
* **The package libraries** (`alone_findings`): each member of the tree's workspace whose library is
  a `cdylib` or a `staticlib` (its manifest's `crate-type`) is built by the program that links it
  with `-p <member>` alone: its library target, its default features, no dev-dependency. A test
  build compiles the member's dev-dependencies, and cargo unifies what they ask of a dependency into
  the library, so a member every lane tests can still package a library no lane compiled
  (2026-12-17: the dissection library, twice). A form of a presubmit lane (`lanes.toml`'s `tier`)
  must resolve every package that build compiles with that build's features; Layer C1bf's
  `library` configuration is one. A workspace of its own is built alone by whoever builds it.
* **The consumer shapes** (`consumer_shapes`): each shape a member's manifest declares a program
  outside the workspace builds it in (`[[package.metadata.wz.consumer-shapes]]`: its features,
  default set and profile) is built so by a presubmit form too; Layer C1bf's `consumer-<name>`
  configuration builds and links it.

## The verdict

A packaged library no presubmit form builds alone (`ALONE <dir>`) and a declared consumer shape no
presubmit form builds (`SHAPE <dir> <name>`) fail, and no list holds them: a landing they let
through has a build no one compiled. A gap is a package no form compiles (`<dir> * built`), a feature arm no form compiles
(`<dir> <feature> on|off`), a program that spawns cargo from an argv list no reader names
(`spawner <program>`, unless `READ_SPAWNERS` reads its forms another way or `FORMLESS_SPAWNERS` says
why no lane builds one of its), or a lane's or a hosted job's call whose features are computed (`unnamed <lane> <subcommand> <package>`): what those build
is unknown, so a new one fails as a new gap does, and its features are spelled in the call or read
from a declaration this gate reads (`GENERATED` names the one of a package a script generates). `GAPS` lists the gaps the tree had when this gate came, each a debt;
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
#: The program a size image's bx action runs, and the file that declares the actions.
SIZE_IMAGE, BX_TOML = "scripts/lib/size_image.py", "bx.toml"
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
#: The packages of the tree a package a script generates builds (`lane-digest: builds`), whose own
#: manifest no tree has: each with the set and the member of `FORMS_TABLE` that names the form of it.
GENERATED = {"zenoh": ("zenoh-examples", "wz")}
FORMS_TABLE = "scripts/lib/lane_forms_derived.toml"
#: The programs that hold a cargo argv list no lane builds a form with, each with why. One no lane
#: reads such a list of any more is a finding: its row would hide the next one of its name.
FORMLESS_SPAWNERS = {
    "scripts/lib/build_path_independence.py": "its check builds a library it writes for the run, which is no "
                                              "package of the tree; its run builds the cases case_forms reads",
    "scripts/lib/build_inputs.py": "it starts no process: its lists are the commands of builds "
                                   "others made, which it digests, and its selftest's",
    "scripts/lib/cargo_locks.py": "it asks cargo for the downloads and the resolution of a lock, "
                                  "which compile nothing",
    "scripts/lib/test_sets.py": "its list is the command it prints for a hand to run, and a hand's "
                                "own command is what it starts; a lane runs its checks alone",
    "scripts/lib/windows_crate_test.py": "its one build is what WZ_WIN_TEST asks on a Windows machine, "
                                         "by the hand that asks; a lane runs its selftest alone",
}
#: The lane whose cargo calls are the sets the manifests declare (`plan_forms`), and the workspace
#: whose members it clippies, which is the tree's own.
PLAN_LANE, PLAN_ROOT = "C1bf", ""
#: The label of the member as it builds when no one names a feature (`DEFAULT_LABEL` of the planner).
DEFAULT_LABEL = "default"
#: The crate types of a library a program outside the workspace links, and the label of the
#: configuration Layer C1bf builds it in as that program does (`SHIPPED_CRATE_TYPES` and
#: `LIBRARY_LABEL` of tools/wz-verify/wz-verify/src/gates/allfeat_clippy_plan.rs).
SHIPPED_CRATE_TYPES = frozenset({"cdylib", "staticlib"})
LIBRARY_LABEL = "library"
#: What the program that links a packaged library asks of its package: the library target, the
#: default features, no dev-dependency.
CONSUMER_ASK = lane_graph.Ask(frozenset(), True, frozenset({"lib"}), False)
#: The prefix of the label of a shape a manifest declares a consumer builds its package in
#: (`CONSUMER_PREFIX` of the planner), and the keys such a shape may hold.
CONSUMER_PREFIX = "consumer-"
SHAPE_KEYS = frozenset({"name", "features", "default-features", "profile"})
_SHAPE_NAME = re.compile(r"[a-z0-9-]+\Z")


class Shape(NamedTuple):
    """A shape a program outside the workspace builds a package in
    (`[[package.metadata.wz.consumer-shapes]]`): its name, features, default set and profile."""
    name: str
    features: tuple[str, ...]
    default: bool
    profile: str

    @property
    def label(self) -> str:
        return CONSUMER_PREFIX + self.name

    def args(self) -> list[str]:
        """The arguments of its `cargo build` after the package, as the planner writes them."""
        out = [] if self.profile == "dev" else ["--release"] if self.profile == "release" \
            else [f"--profile={self.profile}"]
        if not self.default:
            out.append("--no-default-features")
        if self.features:
            out.append(f"--features={','.join(self.features)}")
        return out

    def ask(self) -> lane_graph.Ask:
        """What its build asks of the package: its library and binaries, no dev-dependency."""
        return lane_graph.Ask(frozenset(self.features), self.default, frozenset({"lib", "bins"}), False)


def consumer_shapes(manifest: dict, declared: Iterable[str]) -> list[Shape]:
    """The shapes a manifest declares a consumer builds its package in, as the planner reads them
    (`consumer_shapes` of allfeat_clippy_plan.rs); a ValueError says what of one does not read."""
    listed = ((manifest.get("package") or {}).get("metadata") or {}).get("wz") or {}
    listed = listed.get("consumer-shapes") if isinstance(listed, dict) else None
    if listed is None:
        return []
    if not isinstance(listed, list):
        raise ValueError("`consumer-shapes` is no list of tables")
    known = set(declared)
    out: list[Shape] = []
    for shape in listed:
        if not isinstance(shape, dict):
            raise ValueError("a consumer shape is no table")
        if set(shape) - SHAPE_KEYS:
            raise ValueError(f"a consumer shape has the key `{sorted(set(shape) - SHAPE_KEYS)[0]}`, which no shape reads")
        name = shape.get("name")
        if not isinstance(name, str) or not _SHAPE_NAME.match(name):
            raise ValueError(f"a consumer shape's name {name!r} is not lower-case letters, digits and `-`")
        if any(s.name == name for s in out):
            raise ValueError(f"two consumer shapes are named `{name}`")
        profile = shape.get("profile", "dev")
        default = shape.get("default-features", True)
        features = shape.get("features", [])
        if not isinstance(profile, str) or not profile:
            raise ValueError(f"the consumer shape `{name}`'s `profile` is no profile name")
        if not isinstance(default, bool):
            raise ValueError(f"the consumer shape `{name}`'s `default-features` is no boolean")
        if not isinstance(features, list) or not all(isinstance(x, str) for x in features):
            raise ValueError(f"the consumer shape `{name}`'s `features` is no list of names")
        unknown = [x for x in features if x not in known]
        if unknown:
            raise ValueError(f"the consumer shape `{name}` names the feature `{unknown[0]}`, which the package "
                             "does not declare")
        out.append(Shape(name, tuple(features), default, profile))
    return out


def unnamed_rows(unnamed: Iterable[tuple[str, str, str]]) -> set[str]:
    """The rows of the calls no reader names: `spawner <program>` for a program that spawns cargo
    from an argv list and is neither read another way (`READ_SPAWNERS`) nor of no form
    (`FORMLESS_SPAWNERS`), `unnamed <lane> <sub>
    <package>` for a shell call whose features are computed. Each is a gap: what it builds is unknown."""
    out: set[str] = set()
    for lane, sub, pkg in unnamed:
        if sub.startswith("argv of "):
            program = sub[len("argv of "):]
            if program not in READ_SPAWNERS and program not in FORMLESS_SPAWNERS:
                out.add(f"spawner {program}")
        else:
            out.add(f"unnamed {lane} {sub.split()[0]} {pkg}")
    return out


def generated_forms(source: str, unnamed: Iterable[tuple[str, str, str]], names: Callable[[str, str], str],
                    table: str) -> tuple[list[Form], set[tuple[str, str, str]]]:
    """The forms of those of `unnamed`, the calls (workspace, subcommand, package) of `source` no
    reader names, that build a generated package of `GENERATED`, of which no word is unread; and the rest."""
    import row_table

    forms: list[Form] = []
    rest: set[tuple[str, str, str]] = set()
    for root, sub, key in unnamed:
        declared = GENERATED.get(names(root, key)) if " " not in sub else None
        if declared is None:
            rest.add((root, sub, key))
            continue
        feats = frozenset(row_table.form(row_table.parse(table), *declared).split(","))
        forms.append(Form(source, root, (key,), lane_graph.Ask(feats, False)))
    return forms, rest


def generated_findings(forms: Iterable[Form], names: Callable[[str, str], str]) -> list[str]:
    """Each row of `GENERATED` whose package no generated package of a lane builds."""
    built = {names(f.root, key) for f in forms for key in f.keys}
    return [f"STALE GENERATED {name}: no script a lane runs generates a package that builds it; take its row out"
            for name in sorted(set(GENERATED) - built)]


def formless_findings(unnamed: Iterable[tuple[str, str, str]]) -> list[str]:
    """Each row of `FORMLESS_SPAWNERS` that names a program no lane reads a cargo argv list of."""
    seen = {sub[len("argv of "):] for _, sub, _ in unnamed if sub.startswith("argv of ")}
    return [f"STALE FORMLESS_SPAWNERS {program}: no lane reads a cargo argv list of it; take its row out"
            for program in sorted(set(FORMLESS_SPAWNERS) - seen)]


#: A feature a cfg names, after comments are taken out.
FEATURE = re.compile(r'\bfeature\s*=\s*"([^"\\]+)"')
#: Where a `[patch]` entry says its copy is.
PATCH_PATH = re.compile(r'\bpath\s*=\s*"([^"]+)"')
#: The images of a landing's size verdict: `declare -A ACTION=([nostd]=<bx action> ...)`.
ACTIONS = re.compile(r"^declare -A ACTION=\((?P<body>[^)]*)\)", re.M)
#: A bx action's header in bx.toml, and its `run`.
ACTION_HEADER = re.compile(r"^\[actions\.([\w.-]+)\]\s*$")
ACTION_RUN = re.compile(r'^run\s*=\s*"([^"]*)"')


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
    #: the (feature, "on" | "off") no build of the package has (`refused_arms`)
    refused: frozenset[tuple[str, str]] = frozenset()


def _of_one(predicate: tuple, feature: str) -> tuple:
    """`predicate` with every option but `feature` one that nothing decides."""
    kind, value = predicate
    if kind == "feature":
        return predicate if value == feature else ("other", value)
    return predicate if kind == "other" else (kind, tuple(_of_one(arg, feature) for arg in value))


def refused_arms(tree, directory: str, manifest: dict, features: Iterable[str]) -> frozenset[tuple[str, str]]:
    """The arms of `features` the library of the package in `directory` refuses by a
    `compile_error!` that fires with the feature so, whatever the rest of the build is."""
    import doc_feature_sets as sets

    lib = manifest.get("lib") or {}
    root = Path(directory, lib.get("path") or "src/lib.rs")
    if "compile_error!" not in (tree.text(root.as_posix()) or ""):
        return frozenset()
    guards = sets.module_guards(lambda path: tree.text(posixpath.normpath(path.as_posix())), root)
    return frozenset((f, arm) for f in features for arm, on in (("on", {f}), ("off", set()))
                     if any(sets.evaluate(_of_one(guard, f), on) is True for guard in guards))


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
            gated = frozenset((named & declared) - {"default"})
            manifest = lane_graph.read_toml(tree.text(f"{d}/Cargo.toml" if d else "Cargo.toml") or "") if gated else {}
            out[d] = Arms(d, p.name, gated, refused_arms(tree, d, manifest, gated))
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
            if (feat, "on") not in a.refused and not any(on is None or feat in on for _, on in got):
                out.append(Gap(d, feat, "on"))
            if (feat, "off") not in a.refused and not any(on is not None and feat not in on for _, on in got):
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
        out.append(f"STALE {line}: " + ("a declared build compiles it now" if by else "it is no gap now")
                   + f"; take its row out of {GAPS}"
                   + (f" (compiled by {', '.join(by[:6])}{' ...' if len(by) > 6 else ''})" if by else ""))
    return out


# -- the forms of the tree ---------------------------------------------------------------------------


def lane_forms(ctx) -> tuple[list[Form], list[str]]:
    import lane_digest

    forms: list[Form] = []
    unread: list[str] = []
    generated: list[Form] = []

    def names(root: str, key: str) -> str:
        return ctx.spaces[root].packages[key].name

    table = ctx.tree.text(FORMS_TABLE) or ""
    for lane in sorted(ctx.decls):
        if lane not in ctx.dispatch:
            continue
        try:
            got = lane_digest.lane_forms(ctx, lane)
        except lane_digest.DigestError as err:
            unread.append(f"UNREAD lane {lane}: {err}")
            continue
        forms += [Form(f"lane {lane}", f.root, f.keys, f.ask) for f in got]
        made, rest = generated_forms(f"lane {lane}", lane_digest.lane_unnamed(ctx, lane), names, table)
        generated += made
        UNNAMED.update((lane, sub, names(root, key)) for root, sub, key in rest)
    return forms + generated, unread + generated_findings(generated, names)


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


def declared_package(name: str, manifest: dict) -> dict:
    """The part of a package's `cargo metadata` its declared feature sets are read from
    (`doc_feature_sets`), of its manifest: an optional dependency no feature names with `dep:`
    is a feature of its own name, as cargo lists it."""
    features = {f: list(asks) for f, asks in (manifest.get("features") or {}).items()}
    named = {ask[len("dep:"):] for asks in features.values() for ask in asks if ask.startswith("dep:")}
    model = [manifest, *(manifest.get("target") or {}).values()]
    for tables in model:
        for kind in ("dependencies", "build-dependencies"):
            for dep, spec in (tables.get(kind) or {}).items():
                if isinstance(spec, dict) and spec.get("optional") is True and dep not in named:
                    features.setdefault(dep, [f"dep:{dep}"])
    return {"name": name, "features": features, "metadata": (manifest.get("package") or {}).get("metadata")}


class Planned(NamedTuple):
    """What Layer C1bf does with one member: the features the member declares, the label and the arguments of each
    configuration it clippies, the shapes it builds as a consumer does, and what of the manifest does not read."""
    features: tuple[str, ...]
    clippied: list[tuple[str, list[str]]]
    shapes: list[Shape]
    unread: list[str]


def planned(tree, p: lane_graph.Package) -> Planned:
    """The configurations of one member as the lane's planner deals them (`allfeat_clippy_plan`): each declared
    set, and the member as it builds alone where it declares a feature, its library alone where it builds one
    (`ships_a_library`), and each shape its manifest declares a consumer builds it in (`consumer_shapes`)."""
    import doc_feature_sets as sets

    features: tuple[str, ...] = ()
    try:
        manifest = lane_graph.read_toml(tree.text(f"{p.dirs[0]}/Cargo.toml") or "")
        package = declared_package(p.name, manifest)
        features = tuple(package["features"])
        asked = sets.clippy_arguments(package)
    except (sets.ManifestError, lane_graph.TomlError) as err:
        return Planned(features, [], [], [f"the feature sets of {p.name}: {err}"])
    if features:
        asked = [*asked, (DEFAULT_LABEL, [sets.ALL_TARGETS])]
    if ships_a_library(manifest):
        asked = [*asked, (LIBRARY_LABEL, ["--lib"])]
    try:
        shapes, unread = consumer_shapes(manifest, features), []
    except ValueError as err:
        shapes, unread = [], [f"the consumer shapes of {p.name}: {err}"]
    return Planned(features, asked, shapes, unread)


def plan_texts(tree, ws: lane_graph.Workspace) -> tuple[list[tuple[str, str]], list[str]]:
    """(`<package> <label>`, the cargo call) of each configuration Layer C1bf clippies or builds (`planned`).
    A manifest whose sets or shapes do not read is unread."""
    out: list[tuple[str, str]] = []
    unread: list[str] = []
    for key in ws.members:
        p = ws.packages[key]
        got = planned(tree, p)
        unread += [f"UNREAD lane {PLAN_LANE}: {why}" for why in got.unread]
        out += [(f"{p.name} {label}", f"cd {ws.root or '.'}\ncargo clippy -p {p.name} {' '.join(args)} -- -D warnings\n")
                for label, args in got.clippied]
        out += [(f"{p.name} {s.label}", f"cd {ws.root or '.'}\ncargo build -p {' '.join([p.name, *s.args()])}\n")
                for s in got.shapes]
    return out, unread


def ships_a_library(manifest: dict) -> bool:
    """Whether a package's manifest makes its library a `SHIPPED_CRATE_TYPES` type."""
    lib = manifest.get("lib") or {}
    return bool(SHIPPED_CRATE_TYPES & set(lib.get("crate-type") or []))


def _resolves_as(tree, ws: lane_graph.Workspace, form: Form, want: dict) -> bool:
    """Whether `form` compiles each package of `want` with the features `want` gives it."""
    got = lane_graph.feature_sets(tree, ws, {k: form.ask for k in form.keys})
    return all(got.get(k) == on for k, on in want.items())


def consumer_findings(tree, ws: lane_graph.Workspace, forms: Iterable[Form], tiers: dict[str, str]) -> list[str]:
    """`ALONE <dir>` for each member of `ws` that builds a library (`ships_a_library`) and no form
    of a presubmit lane builds as the program that links it does, and `SHAPE <dir> <name>` for each
    shape its manifest declares a consumer builds it in (`consumer_shapes`) that no such form
    builds: a form that resolves each package that build compiles with the features the build
    gives it. A form is a lane's where its source is `lane <id> ...`; `tiers` is each lane's
    tier. A shape that does not read is the plan's to say (`plan_texts`)."""
    def presubmit(source: str) -> bool:
        words = source.split()
        return len(words) > 1 and words[0] == "lane" and tiers.get(words[1]) == "presubmit"

    gating = [f for f in forms if f.root == ws.root and presubmit(f.source)]
    out: list[str] = []
    for key in ws.members:
        p = ws.packages[key]
        manifest = lane_graph.read_toml(tree.text(f"{p.dirs[0]}/Cargo.toml") or "")
        wants: list[tuple[lane_graph.Ask, str]] = []
        if ships_a_library(manifest):
            wants.append((CONSUMER_ASK, f"ALONE {p.dirs[0]}: no presubmit lane builds {p.name}'s library as the "
                                        f"program that links it does (`-p {p.name} --lib`, its default features, "
                                        "no dev-dependency)"))
        try:
            shapes = consumer_shapes(manifest, declared_package(p.name, manifest)["features"])
        except ValueError:
            shapes = []
        wants += [(s.ask(), f"SHAPE {p.dirs[0]} {s.name}: no presubmit lane builds {p.name} in the shape its "
                            f"manifest declares a consumer builds it in (`cargo build -p "
                            f"{' '.join([p.name, *s.args()])}`)") for s in shapes]
        for ask, finding in wants:
            want = lane_graph.feature_sets(tree, ws, {key: ask})
            if not any(_resolves_as(tree, ws, f, want) for f in gating if key in f.keys):
                out.append(finding)
    return out


def plan_forms(ctx) -> tuple[list[Form], list[str]]:
    """The forms of `plan_texts`. One whose call is read as no form is unread."""
    import lane_digest

    if PLAN_LANE not in ctx.decls or PLAN_ROOT not in ctx.spaces:
        return [], [f"UNREAD lane {PLAN_LANE}: no lane of that name clippies the members of a workspace at the root"]
    texts, unread = plan_texts(ctx.tree, ctx.spaces[PLAN_ROOT])
    forms: list[Form] = []
    for label, text in texts:
        got = lane_digest.text_forms(ctx, text)
        forms += [Form(f"lane {PLAN_LANE} {label}", f.root, f.keys, f.ask) for f in got]
        if not got:
            unread.append(f"UNREAD lane {PLAN_LANE}: its call for {label} is read as no form")
    return forms, unread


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
    """{image: the bx action that makes it} of the verdict's `ACTION` table."""
    m = ACTIONS.search(text or "")
    if not m:
        return {}
    return dict(re.findall(r"\[(\w+)\]=([\w.-]+)", m.group("body")))


def action_runs(text: str | None) -> dict[str, str]:
    """{action: its `run`} of each `[actions.<name>]` table of bx.toml."""
    out: dict[str, str] = {}
    current = None
    for line in (text or "").splitlines():
        header = ACTION_HEADER.match(line)
        if header:
            current = header.group(1)
        elif line.startswith("["):
            current = None
        elif current is not None and current not in out:
            run = ACTION_RUN.match(line)
            if run:
                out[current] = run.group(1)
    return out


class ImageBuilds(NamedTuple):
    """What size_image.py builds: {image: case id} of the images that are cases, and the DLL's image."""
    cases: dict[str, str]
    ship: str | None


def image_builds(text: str | None) -> ImageBuilds:
    """The `IMAGES` and `SHIP` assignments of size_image.py's text, read as literals."""
    import ast

    cases: dict[str, str] = {}
    ship = None
    try:
        tree = ast.parse(text or "")
    except SyntaxError:
        return ImageBuilds({}, None)
    for node in tree.body:
        if not isinstance(node, ast.Assign) or len(node.targets) != 1:
            continue
        target = node.targets[0]
        if isinstance(target, ast.Name) and target.id == "IMAGES":
            try:
                value = ast.literal_eval(node.value)
            except ValueError:
                continue
            if isinstance(value, dict):
                cases = {str(k): str(v) for k, v in value.items()}
        elif (isinstance(target, ast.Tuple) and target.elts and isinstance(target.elts[0], ast.Name)
              and target.elts[0].id == "SHIP" and isinstance(node.value, ast.Tuple) and node.value.elts):
            first = node.value.elts[0]
            if isinstance(first, ast.Constant) and isinstance(first.value, str):
                ship = first.value
    return ImageBuilds(cases, ship)


def image_findings(named: dict[str, str], runs: dict[str, str], builds: ImageBuilds,
                   cases: set[str]) -> list[str]:
    """Each image of the verdict whose action does not build it with size_image.py, that program
    does not build, or whose case is no case of the cost gate; and no table at all."""
    if not named:
        return [f"IMAGE {SIZE_VERDICT}: no ACTION table names the images a landing is judged by"]
    out: list[str] = []
    for short, action in sorted(named.items()):
        words = (runs.get(action) or "").split()
        built = any(w.endswith(SIZE_IMAGE) and words[i + 1:i + 3] == ["build", short] for i, w in enumerate(words))
        if not built:
            out.append(f"IMAGE {short}: the bx action {action} ({BX_TOML}) does not build it with {SIZE_IMAGE}")
        elif short == builds.ship:
            continue
        elif short not in builds.cases:
            out.append(f"IMAGE {short}: {SIZE_IMAGE} builds no image of that name")
        elif builds.cases[short] not in cases:
            out.append(f"IMAGE {short}: {builds.cases[short]} is no case of capability_cost_gate.CASES, "
                       "so no lane builds it in its form")
    return out


def read(root: Path, rev: str) -> tuple[list[Gap], list[str], dict]:
    import lane_digest
    import row_table

    ctx = lane_digest.context(root, rev)
    tree, spaces = ctx.tree, ctx.spaces
    forms, unread = lane_forms(ctx)
    forms += job_forms(ctx, {p.rsplit("/", 1)[1]: tree.text(p) or "" for p in tree.under(WORKFLOWS)
                             if p.endswith((".yml", ".yaml"))})
    more, why = plan_forms(ctx)
    forms += more
    unread += why
    more, why = leg_forms(spaces, tree.text(row_table.LEGS_TABLE))
    forms += more
    unread += why
    more, why, cases = case_forms(spaces)
    forms += more
    unread += why
    unread += image_findings(images(tree.text(SIZE_VERDICT)), action_runs(tree.text(BX_TOML)),
                             image_builds(tree.text(SIZE_IMAGE)), cases)
    if PLAN_ROOT in spaces:
        unread += consumer_findings(tree, spaces[PLAN_ROOT], forms, {i: d.tier for i, d in ctx.decls.items()})
    unread += formless_findings(UNNAMED)
    arms = population(tree, spaces)
    built = compiled(tree, spaces, forms)
    found = gaps(arms, built)
    stats = {"packages": len(arms), "arms": sum(2 * len(a.features) - len(a.refused) for a in arms.values()),
             "forms": len(forms),
             "why": {g.line(): why_gap(g, built) for g in found}, "built": built}
    return found, unread, stats


# -- selftest --------------------------------------------------------------------------------------


def selftest() -> int:
    import doc_feature_sets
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
          == [f"STALE w/top log off: it is no gap now; take its row out of {GAPS}"])
    refusing = MemoryTree({
        "w/Cargo.toml": '[workspace]\nmembers = ["r"]\n',
        "w/r/Cargo.toml": '[package]\nname = "r"\nversion = "0.1.0"\n\n[lib]\npath = "src/root.rs"\n\n'
                          '[features]\nhost = []\nrtos = []\nold = []\n',
        "w/r/src/root.rs": '#[cfg(not(feature = "host"))]\ncompile_error!("no engine");\n'
                           '#[cfg(not(any(feature = "host", feature = "rtos")))]\ncompile_error!("no os");\n'
                           '#[cfg(feature = "old")]\nmod gone;\n#[cfg(feature = "rtos")]\npub fn r() {}\n',
        "w/r/src/gone.rs": 'compile_error!("not a guard: no cfg of its own");\n'
                           '#[cfg(feature = "old")]\ncompile_error!("old is gone");\n',
        "w/Cargo.lock": 'version = 3\n\n[[package]]\nname = "r"\nversion = "0.1.0"\n',
    })
    refusals = population(refusing, lane_graph.workspaces(refusing))["w/r"].refused
    # Red if a guard another feature answers refuses an arm (`rtos off`), or one under its module's
    # own cfg refuses none.
    check("an arm the library refuses whatever the rest of the build is has no build",
          refusals == {("host", "off"), ("old", "on")}, sorted(refusals))
    only = {"w/r": Arms("w/r", "r", frozenset({"host", "old", "rtos"}), refusals)}
    check("and is no gap, where its other arm is",
          [g.line() for g in gaps(only, {"w/r": [("leg", frozenset({"rtos"}))]})] == ["w/r host on", "w/r rtos off"])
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
    declared = '# forms\n\n"forms zenoh-examples" = "the examples"\n"forms zenoh-examples wz" = "a,b"\n'
    made, rest = generated_forms("lane C1", [("w", "build", "zenoh"), ("w", "build --features $F in x.sh", "zenoh"),
                                             ("w", "build", "top")], lambda _root, key: key, declared)
    # Red if a generated package is read with other features than its row's, or one whose features a
    # word computes, or one no row names, is read as that form.
    check("a generated package is built in the form its row names, and no other call is",
          made == [Form("lane C1", "w", ("zenoh",), lane_graph.Ask(frozenset({"a", "b"}), False))]
          and rest == {("w", "build --features $F in x.sh", "zenoh"), ("w", "build", "top")}
          and generated_findings(made, lambda _root, key: key) == []
          and len(generated_findings([], lambda _root, key: key)) == len(GENERATED), (made, rest))
    formless = {("C0", f"argv of {p}", "a") for p in FORMLESS_SPAWNERS}
    check("a program of no form is no gap, and its row fails once no lane reads a list of it",
          unnamed_rows(formless) == set() and formless_findings(formless) == []
          and len(formless_findings(sorted(formless)[1:])) == 1, formless_findings(sorted(formless)[1:]))
    check("a row that is no gap names the forms that compile its arm",
          judge([], {"w/low fast off"}, set(), compiled(tree, spaces, alone))
          == [f"STALE w/low fast off: a declared build compiles it now; take its row out of {GAPS} "
              "(compiled by leg low, leg slow)"],
          judge([], {"w/low fast off"}, set(), compiled(tree, spaces, alone)))
    check("a listed gap passes", judge(gaps(arms, compiled(tree, spaces, alone)), {"w/lone x off"}) == [])
    check("and a new one does not", judge(gaps(arms, compiled(tree, spaces, whole)), set())[0].startswith("NEW "))

    planned = MemoryTree({
        "w/Cargo.toml": '[workspace]\nmembers = ["bare", "both", "pick"]\n',
        "w/bare/Cargo.toml": '[package]\nname = "bare"\nversion = "0.1.0"\n',
        "w/both/Cargo.toml": '[package]\nname = "both"\nversion = "0.1.0"\n\n[lib]\ncrate-type = ["cdylib", "rlib"]\n\n'
                             '[[package.metadata.wz.consumer-shapes]]\nname = "app"\nfeatures = ["a"]\n'
                             'default-features = false\nprofile = "release"\n\n[features]\na = []\n',
        "w/pick/Cargo.toml": '[package]\nname = "pick"\nversion = "0.1.0"\n\n[package.metadata.wz-docs]\n'
                             'feature-sets = [\n    { name = "heap", except = ["slot"] },\n'
                             '    { name = "slot", except = ["heap"], clippy-targets = ["--lib"] },\n]\n\n'
                             '[dependencies]\nbare = { path = "../bare", optional = true }\n\n'
                             '[features]\ndefault = ["heap"]\nheap = []\nslot = []\n',
        "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "bare"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "both"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "pick"\nversion = "0.1.0"\ndependencies = [\n "bare",\n]\n'),
    })
    texts, unread = plan_texts(planned, lane_graph.workspaces(planned)["w"])
    calls = {label: text.splitlines()[1] for label, text in texts}

    def held(members: list[str]) -> str:
        return " ".join(doc_feature_sets.features_argument(members))

    # Red if a member that declares sets is taken for one every feature holds in, if an optional
    # dependency's own feature is in no set, if a member with no feature is planned twice, or if a
    # packaged library is not planned alone, or an rlib is.
    check("the plan's calls are each member's declared sets and the member alone",
          not unread and calls == {
              "bare all": "cargo clippy -p bare --all-targets --all-features -- -D warnings",
              "both all": "cargo clippy -p both --all-targets --all-features -- -D warnings",
              "both default": "cargo clippy -p both --all-targets -- -D warnings",
              "both library": "cargo clippy -p both --lib -- -D warnings",
              "both consumer-app": "cargo build -p both --release --no-default-features --features=a",
              "pick heap": f"cargo clippy -p pick --all-targets {held(['default', 'heap', 'bare'])} -- -D warnings",
              "pick slot": f"cargo clippy -p pick --lib {held(['slot', 'bare'])} -- -D warnings",
              "pick default": "cargo clippy -p pick --all-targets -- -D warnings"}, (calls, unread))
    shipping = MemoryTree({
        "w/Cargo.toml": '[workspace]\nmembers = ["lib", "dep", "plain"]\n',
        "w/lib/Cargo.toml": '[package]\nname = "lib"\nversion = "0.1.0"\n\n[lib]\ncrate-type = ["cdylib"]\n\n'
                            '[[package.metadata.wz.consumer-shapes]]\nname = "app"\nfeatures = ["fast"]\n'
                            'profile = "release"\n\n[features]\nfast = ["dep/extra"]\n\n'
                            '[dependencies]\ndep = { path = "../dep" }\n\n'
                            '[dev-dependencies]\ndep = { path = "../dep", features = ["extra"] }\n',
        "w/plain/Cargo.toml": '[package]\nname = "plain"\nversion = "0.1.0"\n\n[dependencies]\ndep = { path = "../dep" }\n',
        "w/dep/Cargo.toml": '[package]\nname = "dep"\nversion = "0.1.0"\n\n[features]\nextra = []\n',
        "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "dep"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "lib"\nversion = "0.1.0"\ndependencies = [\n "dep",\n]\n\n'
                         '[[package]]\nname = "plain"\nversion = "0.1.0"\ndependencies = [\n "dep",\n]\n'),
    })
    sws = lane_graph.workspaces(shipping)["w"]
    lib = sws.find("lib")[0]
    tested = Form("lane T", "w", (lib,), lane_graph.Ask(frozenset(), True))
    linked = Form("lane T library", "w", (lib,), CONSUMER_ASK)
    late = Form("lane P", "w", (lib,), CONSUMER_ASK)
    shaped = Form("lane T consumer-app", "w", (lib,), Shape("app", ("fast",), True, "release").ask())
    tiers = {"T": "presubmit", "P": "postsubmit"}
    alone = consumer_findings(shipping, sws, [tested, shaped], tiers)
    # Red if a test build, whose dev-dependency turns `extra` on, is taken for the library's own
    # build, or if a member that builds no library is held to one.
    check("a packaged library that only its tests build is a finding, and an rlib is none",
          len(alone) == 1 and alone[0].startswith("ALONE w/lib: no presubmit lane builds lib's library"), alone)
    check("a presubmit build of the library alone and of its shape holds both",
          consumer_findings(shipping, sws, [tested, linked, shaped], tiers) == [],
          consumer_findings(shipping, sws, [tested, linked, shaped], tiers))
    # Red if a postsubmit lane's build is read as one that gates a landing.
    check("a postsubmit lane's build of it does not",
          len(consumer_findings(shipping, sws, [late, shaped], tiers)) == 1)
    shapeless = consumer_findings(shipping, sws, [linked, tested], tiers)
    # Red if a build of another feature set (the library's default, or its tests', which turn
    # `extra` on as `fast` does) is taken for the declared shape, which names `fast`.
    check("a declared shape no presubmit form builds in its features is a finding",
          len(shapeless) == 1 and shapeless[0].startswith("SHAPE w/lib app: no presubmit lane builds lib")
          and "cargo build -p lib --release --features=fast" in shapeless[0], shapeless)
    for bad, says in [({"name": "x", "features": ["gone"]}, "`gone`"), ({"name": "X"}, "lower-case"),
                      ({"name": "x", "target": "y"}, "`target`"), ({"name": "x", "profile": True}, "`profile`")]:
        try:
            consumer_shapes({"package": {"metadata": {"wz": {"consumer-shapes": [bad]}}}}, ["fast"])
            check(f"a consumer shape refused for {says}", False)
        except ValueError as err:
            check(f"a consumer shape refused for {says}", says in str(err), str(err))
    try:
        consumer_shapes({"package": {"metadata": {"wz": {"consumer-shapes": [{"name": "x"}, {"name": "x"}]}}}}, [])
        check("two shapes of one name are refused", False)
    except ValueError as err:
        check("two shapes of one name are refused", "two consumer shapes" in str(err), str(err))

    holed = MemoryTree({**{p: planned.text(p) for p in planned.entries},
                        "w/pick/Cargo.toml": planned.text("w/pick/Cargo.toml").replace('except = ["heap"]',
                                                                                     'except = ["heap", "bare"]')
                        .replace('except = ["slot"]', 'except = ["slot", "bare"]')})
    unread = plan_texts(holed, lane_graph.workspaces(holed)["w"])[1]
    check("a manifest whose sets leave a feature out is unread, by name",
          len(unread) == 1 and unread[0].startswith("UNREAD lane C1bf: the feature sets of pick: "), unread)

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
    script = 'x=1\ndeclare -A ACTION=([nostd]=size-nostd [api]=size-api [ship]=size-ship [gone]=size-gone)\n'
    named = images(script)
    check("the images of the size verdict are read",
          named == {"nostd": "size-nostd", "api": "size-api", "ship": "size-ship", "gone": "size-gone"}, named)
    bx = ('[actions.size-nostd]\nrun = "python3 scripts/lib/size_image.py build nostd products/size-nostd"\n'
          'sources = []\n\n[actions.size-api]\nrun = "python3 scripts/lib/size_image.py build api products/a"\n\n'
          '[actions.size-ship]\nrun = "python3 scripts/lib/size_image.py build ship products/s"\n\n'
          '[actions.size-gone]\nrun = "python3 scripts/lib/size_image.py build nostd products/g"\n\n'
          '[other]\nrun = "x"\n')
    runs = action_runs(bx)
    check("each action's run is read, and a run of another table is none",
          sorted(runs) == ["size-api", "size-gone", "size-nostd", "size-ship"], runs)
    builder = ('IMAGES = {"nostd": "pico-client", "api": "pico-api"}\n'
               'SHIP, SHIP_PROFILE = "ship", "a-profile"\nOTHER = 1\n')
    builds = image_builds(builder)
    check("the images size_image.py builds are read as its literals",
          builds == ImageBuilds({"nostd": "pico-client", "api": "pico-api"}, "ship"), builds)
    found = image_findings(named, runs, builds, {"pico-client"})
    # Red if the DLL is held to be a case, if an action that builds another image is taken for the
    # image's own, or if an image whose case the gate has not is let through.
    check("an image whose action builds another, or whose case is no case, fails; the DLL is none",
          found == ["IMAGE api: pico-api is no case of capability_cost_gate.CASES, so no lane builds it in its form",
                    f"IMAGE gone: the bx action size-gone ({BX_TOML}) does not build it with {SIZE_IMAGE}"], found)
    check("an image size_image.py does not build fails",
          image_findings({"x": "size-x"}, {"size-x": "python3 scripts/lib/size_image.py build x o"}, builds, set())
          == [f"IMAGE x: {SIZE_IMAGE} builds no image of that name"])
    check("no table fails", image_findings({}, {}, builds, set())[0].startswith(f"IMAGE {SIZE_VERDICT}: no ACTION"))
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
    said = {f"unnamed {lane} {sub.split()[0]} {pkg}": sub for lane, sub, pkg in UNNAMED if not sub.startswith("argv ")}
    for line in findings:
        # A call no reader names is found by the word it could not read and the file that holds it.
        call = said.get(line.removeprefix("NEW ").split(":", 1)[0])
        print(f"  {line}" + (f" -- {call}" if call else ""))
    for line in sorted(listed & {g.line() for g in found}):
        print(f"  listed: {line} -- {stats['why'][line]}")
    for line in sorted(listed & unnamed):
        print(f"  listed: {line}" + (f" -- {said[line]}" if line in said else ""))
    return EXIT_FAIL if findings else EXIT_PASS


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
