#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh sce_feature_model by the lane
# that judges main. This file stays for --write, which the landing runs, for
# --owed, which the landing preflight asks, and for its selftest.
"""R3733 (no register item) -- the feature model a crate's state machines are gated by, derived from
the crate's own cargo features (docs/upstream-parity.md decision D7, SCE's ADR 0057).

## What this is

SCE gates an element of a state machine on a feature (`sce:requires="P"`, P a name, `all(..)` or
`any(..)`), and its Rust backend emits the gated item under `#[cfg(feature = "...")]`. That `cfg` is
read by the crate that compiles the generated module, so the names a machine may gate on are
exactly that crate's cargo features, and the implications between them are the crate's own
(`a = ["b"]`). The feature model is the document SCE reads them from (`sce:kind="feature-model"`,
one `<sce:feature name requires>` per feature), imported by every machine the crate compiles.

The crate's `Cargo.toml` is therefore the source, and the model is GENERATED from it, never
written by hand: a model that drifted from the manifest would let a machine gate on a feature
the crate does not have (a `cfg` that is never true) or miss an implication (a `compile_error!`
guard SCE emits for a requires edge that cargo would not enforce).

## What is left out, and said so

* `default`: cargo's default set, not a capability anything is gated on;
* a feature whose name SCE cannot spell (`[a-z][a-z0-9]*(-[a-z0-9]+)*`; `no_std` is one): a
  machine cannot gate on it, and the model's header lists it;
* an implication that names another crate (`dep:x`, `x/y`, `x?/y`): that is the crate's link to
  another manifest, not an edge between two features of this one.

## Who writes it

The landing queue (the action `feature-models` of bx.toml) writes the models on each candidate that
moves one of their manifests, before it regenerates `out/**`, whose machines import them. So a commit
that adds a feature carries the manifest alone. The action reads that manifest and nothing else of the
workspace: `manifest_features` gives what `cargo metadata` gives, which reads the manifest of every
member. `--owed` holds the two to one another and says which model the landing writes; it refuses what
the landing could not write.

Usage:
    sce_feature_model.py --emit CRATE    print the model of CRATE
    sce_feature_model.py --write         write every model in MODELS
    sce_feature_model.py --owed          name the models the landing writes; 1 where it cannot
    sce_feature_model.py --selftest
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree

ROOT = pathlib.Path(__file__).resolve().parents[2]

#: The crates whose generated state machines are gated, and where each one's model lives. A crate
#: joins when it compiles a machine from `sources/`; `wz-session-core` compiles all six today.
MODELS: dict[str, str] = {
    "wz-session-core": "sources/features/wz-session-core.scxml",
}

#: The command of the landing's action that writes them.
WRITE_RUN = "python3 -I scripts/lib/sce_feature_model.py --write"

#: The name SCE accepts for a feature (ADR 0057, section 2).
NAME = re.compile(r"[a-z][a-z0-9]*(-[a-z0-9]+)*\Z")

HEADER = """<?xml version="1.0" encoding="UTF-8"?>
<!--
  SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
  SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
-->
<!--
  GENERATED from crates/{crate}/Cargo.toml by scripts/lib/sce_feature_model.py in its write mode.
  Do not edit: the same script in its check mode fails when this file is stale. (No two
  hyphens in a row appear in this comment: an XML comment cannot hold them, and SCE parses it.)

  The features the state machines {crate} compiles may be gated on (SCE's ADR 0057,
  docs/upstream-parity.md decision D7): the crate's cargo features, each with the features of
  the same crate it implies. Left out: `default`{skipped}.
-->
"""


def condition_names(text: str) -> list[str]:
    """The features a presence condition names (`sce:requires`), in its order, each once. The grammar is SCE's (ADR 0057):
    a name, or `all(` or `any(` over conditions with a comma between two. A ValueError for any other text."""
    tokens = re.findall(r"[(),]|[^\s(),]+", text)
    names: list[str] = []

    def read(at: int) -> int:
        word = tokens[at] if at < len(tokens) else ""
        if tokens[at + 1:at + 2] != ["("]:
            if not NAME.match(word):
                raise ValueError(f"`{text}` is no condition: {word!r} is no feature name")
            names.append(word)
            return at + 1
        if word not in ("all", "any"):
            raise ValueError(f"`{text}` is no condition: it combines with `all(` and `any(`, not {word!r}")
        at += 1
        while True:
            at = read(at + 1)
            if tokens[at:at + 1] == [")"]:
                return at + 1
            if tokens[at:at + 1] != [","]:
                raise ValueError(f"`{text}` is no condition: a `,` or a `)` is missing")

    if read(0) != len(tokens):
        raise ValueError(f"`{text}` is no condition: more follows its end")
    return list(dict.fromkeys(names))


def workspace_features() -> dict[str, dict[str, list[str]]]:
    """Every workspace crate's `[features]`, as cargo reads them (`cargo metadata`), so the model
    is the manifest cargo builds from and not a second reader's idea of it."""
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
        cwd=ROOT / "crates", capture_output=True, text=True, check=True,
    ).stdout
    return {p["name"]: p["features"] for p in json.loads(out)["packages"]}


def _without_comment(line: str) -> str:
    """'line' up to its comment: a `#` inside a string opens none."""
    return re.match(r"""(?:[^"'#]|"(?:[^"\\]|\\.)*"|'[^']*')*""", line).group(0).rstrip()


def manifest_features(text: str) -> dict[str, list[str]]:
    """The features of the package whose Cargo.toml is 'text', as cargo gives them: its `[features]`, and
    one named after each optional dependency no feature names as `dep:`. A shape this does not read is a
    ValueError, never a feature left out."""
    section = own = ""
    body: list[str] = []
    optional: set[str] = set()
    for number, raw in enumerate(text.splitlines(), 1):
        line = _without_comment(raw).strip()
        if not line:
            continue
        # A line of an array of [features] opens with a quote or the bracket that closes it.
        if re.fullmatch(r"\[\[?[^\[\]]+\]\]?|\[target\..+\]", line):
            section = line.strip("[]").strip()
            of = re.search(r"""(?:^|\.)(?:build-)?dependencies\.(.+)$""", section)
            # A dependency with a table of its own, its name bare or quoted.
            named = re.fullmatch(r'"?([A-Za-z0-9_-]+)"?', of.group(1)) if of else None
            if of and not named:
                raise ValueError(f"line {number}: a table in a dependency's own is not read: {line}")
            own = named.group(1) if named else ""
        elif section == "features":
            body.append(line)
        elif own:
            if re.fullmatch(r"optional\s*=\s*true", line):
                optional.add(own)
        elif re.search(r"(^|\.)(build-)?dependencies$", section):
            named = re.match(r'"?([A-Za-z0-9_-]+)"?\s*=', line)
            if named and re.search(r"\boptional\s*=\s*true\b", line):
                optional.add(named.group(1))
    features: dict[str, list[str]] = {}
    joined, at = "\n".join(body), 0
    entry = re.compile(r'\s*"?([A-Za-z0-9_+.-]+)"?\s*=\s*\[((?:\s*"[^"\\]*"\s*,?)*)\s*\]\s*')
    while at < len(joined):
        found = entry.match(joined, at)
        if found is None:
            raise ValueError(f"[features]: not `name = [strings]`: {joined[at:at + 80]!r}")
        if found.group(1) in features:
            raise ValueError(f"[features]: `{found.group(1)}` is set twice")
        features[found.group(1)] = re.findall(r'"([^"]*)"', found.group(2))
        at = found.end()
    named_as_dep = {edge[4:] for edges in features.values() for edge in edges if edge.startswith("dep:")}
    for name in sorted(optional - named_as_dep - set(features)):
        features[name] = [f"dep:{name}"]
    return features


def read_features(root: pathlib.Path = ROOT) -> dict[str, dict[str, list[str]]]:
    """The features of each crate of MODELS, read from its manifest alone; each has some, so a manifest
    that gives none is a ValueError."""
    read = {crate: manifest_features((root / "crates" / crate / "Cargo.toml").read_text(encoding="utf-8"))
            for crate in MODELS}
    if bare := sorted(crate for crate, features in read.items() if not features):
        raise ValueError(f"{', '.join(bare)}: no [features] was read")
    return read


def model(crate: str, features: dict[str, list[str]]) -> tuple[str, list[str]]:
    """The model document of `crate`, and the features it could not carry."""
    skipped = sorted(f for f in features if f != "default" and not NAME.match(f))
    carried = {f for f in features if f != "default" and NAME.match(f)}
    lines = []
    for name in sorted(carried):
        requires = sorted({e for e in features[name] if e in carried})
        attr = f' requires="{" ".join(requires)}"' if requires else ""
        lines.append(f'  <sce:feature name="{name}"{attr}/>')
    skipped_text = "".join(f", `{s}` (a name SCE cannot spell)" for s in skipped)
    doc = (HEADER.format(crate=crate, skipped=skipped_text)
           + '<scxml xmlns="http://www.w3.org/2005/07/scxml" xmlns:sce="http://sce.dev/ext"\n'
           + f'       version="1.0" sce:kind="feature-model" name="{crate}">\n'
           + "\n".join(lines) + "\n</scxml>\n")
    return doc, skipped


def cycle(features: dict[str, list[str]]) -> list[str] | None:
    """A cycle of implications among the carried features, which SCE refuses; None when there is
    none. Cargo refuses one too, so a cycle here means the manifest did not build."""
    carried = {f for f in features if f != "default" and NAME.match(f)}
    edges = {f: [e for e in features[f] if e in carried] for f in carried}
    state: dict[str, int] = {}
    path: list[str] = []

    def visit(node: str) -> list[str] | None:
        state[node] = 1
        path.append(node)
        for nxt in edges[node]:
            if state.get(nxt) == 1:
                return path[path.index(nxt):] + [nxt]
            if nxt not in state:
                found = visit(nxt)
                if found:
                    return found
        path.pop()
        state[node] = 2
        return None

    for node in sorted(carried):
        if node not in state:
            found = visit(node)
            if found:
                return found
    return None


def generated(crate: str, workspace: dict[str, dict[str, list[str]]]) -> str:
    features = workspace[crate]
    found = cycle(features)
    if found:
        raise ValueError(f"{crate}: the features imply one another in a cycle: {' -> '.join(found)}")
    return model(crate, features)[0]


def owed(read: dict[str, dict[str, list[str]]], cargo: dict[str, dict[str, list[str]]],
         models: dict[str, str | None]) -> tuple[list[str], list[str]]:
    """What `--owed` says of each crate of 'models' (its model as it stands, None where there is none):
    the models the landing writes, and why it cannot write one. 'read' is what the landing reads of the
    manifests and 'cargo' what cargo does."""
    owes, refused = [], []
    for crate, stands in models.items():
        path = MODELS.get(crate, crate)
        mine, theirs = ({name: sorted(edges) for name, edges in of[crate].items()} for of in (read, cargo))
        if mine != theirs:
            apart = sorted(name for name in mine.keys() | theirs.keys() if mine.get(name) != theirs.get(name))
            refused.append(f"{path}: crates/{crate}/Cargo.toml is read other than cargo reads it at {', '.join(apart)}: "
                           "teach manifest_features the form")
            continue
        try:
            wanted = generated(crate, read)
        except ValueError as err:
            refused.append(f"{path}: {err}")
            continue
        if stands != wanted:
            owes.append(f"{path}, which crates/{crate}/Cargo.toml has moved past")
    return owes, refused


def cmd_owed() -> int:
    try:
        read = read_features()
    except (OSError, ValueError) as err:
        print(f"sce-feature-model FAIL: the landing cannot read a manifest: {err}")
        return 1
    stand = {crate: (ROOT / path).read_text(encoding="utf-8") if (ROOT / path).is_file() else None
             for crate, path in MODELS.items()}
    owes, refused = owed(read, workspace_features(), stand)
    for line in owes:
        print(f"the landing writes {line}")
    for line in refused:
        print(f"sce-feature-model FAIL: {line}")
    return 1 if refused else 0


def cmd_write() -> int:
    features = read_features()
    for crate, path in MODELS.items():
        target = ROOT / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(generated(crate, features), encoding="utf-8")
        print(f"  sce-feature-model: wrote {path}")
    return 0


def selftest() -> int:
    fails = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal fails
        print(f"  sce-feature-model selftest: {'ok  ' if cond else 'FAIL'} {name}")
        fails += not cond

    features = {
        "default": ["alloc"],
        "alloc": [],
        "no_std": ["dep:portable-atomic"],
        "session-unicast": ["alloc", "dep:sha2", "wz-codecs/alloc"],
        "session-unicast-accept": ["session-unicast", "other?/x"],
    }
    doc, skipped = model("demo", features)
    expect("default is not a feature of the model", 'name="default"' not in doc)
    expect("a name SCE cannot spell is left out and named", skipped == ["no_std"]
           and "`no_std` (a name SCE cannot spell)" in doc)
    expect("an implication within the crate is a requires edge",
           '<sce:feature name="session-unicast-accept" requires="session-unicast"/>' in doc)
    expect("an edge to another crate or a dependency is not",
           '<sce:feature name="session-unicast" requires="alloc"/>' in doc)
    expect("a feature that implies nothing has no requires", '<sce:feature name="alloc"/>' in doc)
    expect("the document is a feature model", 'sce:kind="feature-model" name="demo"' in doc)
    # SCE parses this file (`<sce:import kind="feature-model">`), and a comment holding two
    # hyphens in a row is not well-formed XML: the first header of this script had one, and no
    # check read the file as XML until a machine imported it.
    try:
        xml.etree.ElementTree.fromstring(doc)
        well_formed = True
    except xml.etree.ElementTree.ParseError:
        well_formed = False
    expect("the document is well-formed XML", well_formed)
    expect("no cycle in an acyclic manifest", cycle(features) is None)
    for text, want in (("a-b", ["a-b"]), (" all(a-b, c) ", ["a-b", "c"]), ("any(a,all(b , any(c)),a)", ["a", "b", "c"]), ("all", ["all"])):
        expect(f"the condition `{text}` names {want}", condition_names(text) == want)
    for text in ("", "a b", "all()", "all(a", "all(a b)", "all(a,)", "not(a)", "(a)", "a)", "A", "a,b"):
        try:
            said = str(condition_names(text))
        except ValueError as err:
            said = str(err)
        expect(f"`{text}` is refused as no condition", "is no condition" in said)
    expect("a cycle is found", cycle({"a": ["b"], "b": ["c"], "c": ["a"]}) == ["a", "b", "c", "a"])
    manifest = """[package]
name = "demo"  # optional = true
[features]
default = [
    "alloc", # the "std" of
    "session-unicast"
]
alloc = []
no_std = ["dep:portable-atomic"]
[dependencies]
sha2 = { version = "1", optional = true }
portable-atomic = { version = "1", optional = true }
always = "1"
[target.'cfg(unix)'.dependencies]
libc = { version = "0.2", optional = true }
[dev-dependencies]
proptest = { version = "1", optional = true }
[[test]]
name = "x"
"""
    want = {"default": ["alloc", "session-unicast"], "alloc": [], "no_std": ["dep:portable-atomic"],
            "sha2": ["dep:sha2"], "libc": ["dep:libc"]}
    expect("a manifest gives its features, and one of each optional dependency no feature names",
           manifest_features(manifest) == want)
    tables = "[dependencies.serde]\noptional = true\n[target.'cfg(windows)'.dependencies.ws]\nversion = \"1\"\noptional = true\n"
    tables += "[dependencies.kept]\nversion = \"1\"\n[dev-dependencies.dev]\noptional = true\n"
    # Red if a dependency's own table is passed over, or one that is not optional is made a feature.
    expect("and one of each optional dependency with a table of its own",
           manifest_features(manifest + tables) == {**want, "serde": ["dep:serde"], "ws": ["dep:ws"]})
    for what, text in (("a value that is no array of strings", "[features]\na = true\n"),
                       ("a table in a dependency's own", manifest + "[dependencies.serde.x]\noptional = true\n"),
                       ("a feature set twice", "[features]\na = []\na = []\n")):
        try:
            manifest_features(text)
            expect(f"{what} is refused", False)
        except ValueError:
            expect(f"{what} is refused", True)
    # Red if a manifest cut short makes a model of nothing: the landing would write it.
    with tempfile.TemporaryDirectory() as tmp:
        for crate in MODELS:
            bare = pathlib.Path(tmp) / "crates" / crate / "Cargo.toml"
            bare.parent.mkdir(parents=True)
            bare.write_text('[package]\nname = "demo"\n', encoding="utf-8")
        try:
            read_features(pathlib.Path(tmp))
            expect("a model's manifest with no features is refused", False)
        except ValueError:
            expect("a model's manifest with no features is refused", manifest_features("[package]\n") == {})
    demo = {"demo": want}
    stands = generated("demo", demo)
    expect("a model its manifest gives is owed nothing", owed(demo, demo, {"demo": stands}) == ([], []))
    # Red if a lane that adds a feature is refused for the model the landing writes, or it goes unsaid.
    owes, refused = owed(demo, demo, {"demo": stands.replace('name="alloc"', 'name="gone"')})
    expect("a model the manifest moved past is the landing's to write, and said", len(owes) == 1 and refused == [])
    expect("one that is missing is too", len(owed(demo, demo, {"demo": None})[0]) == 1)
    owes, refused = owed(demo, {"demo": {**want, "serde": ["dep:serde"]}}, {"demo": stands})
    expect("a manifest read other than cargo reads it is refused, and the feature named",
           owes == [] and len(refused) == 1 and "serde" in refused[0])
    looped = {"demo": {"a": ["b"], "b": ["a"]}}
    expect("a model the landing cannot write is refused", len(owed(looped, looped, {"demo": stands})[1]) == 1)
    expect("every model's crate is a crate of the workspace",
           all((ROOT / "crates" / c / "Cargo.toml").is_file() for c in MODELS))
    print(f"  sce-feature-model selftest: {'PASS' if not fails else f'{fails} FAIL'}")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--owed"]:
        return cmd_owed()
    if argv == ["--write"]:
        return cmd_write()
    if len(argv) == 2 and argv[0] == "--emit":
        print(generated(argv[1], workspace_features()), end="")
        return 0
    print(__doc__.split("Usage:")[1], file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
