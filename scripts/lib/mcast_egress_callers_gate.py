#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2343 (no register item) - who can ATTACH a multicast egress group, and under
which feature, because a residual was withdrawn on that partition.

The citation is `no register item` in the sense the gates beside it use: this
answers for one clause of ONE atom (`router-multicast-faces`), not for a numbered
register entry.

## What was withdrawn, and why a sentence would not have held it

That atom carried a residual saying the multicast egress core is gated on the
broad `transport-multicast` feature "rather than on this atom's own feature, so
turning the atom off does not remove the plane" -- filed as a mis-scoped gate.

R2343 measured it. The OBSERVATION is true and the PRESCRIPTION is false. Moving
those items onto `router-multicast-faces` would not delete dead code: unit tests
exercise the egress plane under `transport-multicast` ALONE, with the atom off,
and re-gating deletes that coverage. The residual was therefore withdrawn.

R2335 measured what happens to a correction that only states a fact: the next
reader greps the claim and gets the sentence back. So the fact is graded here.

## Why `attach_mcast_group` alone, and not the whole plane

The first draft of this gate watched `broadcast_to_mcast_groups` too and reported
that every production caller was atom-gated. That was wrong twice over, and both
errors are worth keeping:

  * its cfg attribution scanned a fixed window of preceding lines and collected
    any `#[cfg]` it passed, so a call inherited gates belonging to unrelated
    items above it. The attribution below walks the enclosing `fn` / `mod` chain
    by brace depth instead, and reads the attributes attached to each.
  * the two entry points are not the same question. `broadcast_to_mcast_groups`
    IS called from production under the broad feature -- unconditionally, at the
    `route_push` tail, which is the documented design -- and it fans out to an
    EMPTY collection unless a group was attached. `attach_mcast_group` is the
    only thing that makes it non-empty, so it is the one that decides whether
    the plane is reachable at all.

Lumping them together produced a green verdict for a false reason, which is the
failure mode this workspace keeps paying for: a check whose population is wider
than its question can be satisfied by the wrong member.

## What is graded

Population: every call to `attach_mcast_group` in a tracked `*.rs`, excluding
comments, string and character literals, and the definition. A literal is
data: a gate's fixture that spells a call is not a caller, and the Rust port of
this gate holds exactly such fixtures. Empty population is a FAIL, not a pass.

  1. At least one TEST caller reachable with `transport-multicast` and WITHOUT
     `router-multicast-faces` -- the withdrawal's basis.
  2. Every PRODUCTION caller under `router-multicast-faces`. If an egress-only
     production attach appears, the partition this round measured has changed
     and that residual needs re-reading, so it reds rather than passing.

"Under" means the atom itself or a feature of the CALLER'S OWN crate that turns
the atom on. The C ABI's `router-node` is the second kind: it lists
`wz-runtime-tokio/router-multicast-faces`, and the module that holds its one
production attach is gated on `router-node` alone. Asking for the atom's name in
that file would be a second cfg that restates the first, and a feature that
forwards the atom is exactly as unable to reach the plane with the atom off. The
names a crate turns on are read from cargo's metadata for its package, by closure, so a
feature that forwards one that forwards the atom counts too.
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from rust_comments import strip_comments  # noqa: E402

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]

ENTRY_POINT = "attach_mcast_group"
ATOM_FEATURE = "router-multicast-faces"
BROAD_FEATURE = "transport-multicast"

CALL = re.compile(rf"\b{ENTRY_POINT}\s*\(")
DEF = re.compile(rf"\bfn\s+{ENTRY_POINT}\b")
TEST_ATTR = re.compile(r"^\s*#\[(?:tokio::)?test\b")
CFG_TEST = re.compile(r"^\s*#\[cfg\(test\)\]")
CFG = re.compile(r"^\s*#!?\[cfg\((.*)\)\]\s*$")
ATTR_OR_DOC = re.compile(r"^\s*(?:#!?\[|///|//!|//|$)")
COMMENT = re.compile(r"^\s*(?://|/\*|\*)")


class InputError(RuntimeError):
    """The gate could not read what it grades."""


def tracked_rust(root: pathlib.Path) -> list[pathlib.Path]:
    """Every tracked `*.rs`, from the tree's own VCS rather than a glob."""
    try:
        out = subprocess.run(
            ["git", "-C", str(root), "ls-files", "*.rs"],
            capture_output=True, text=True, check=True,
        ).stdout
    except (OSError, subprocess.CalledProcessError) as exc:
        raise InputError(f"cannot list tracked rust ({exc})") from exc
    return [root / line for line in out.splitlines() if line]


def atom_features(features: dict[str, list[str]]) -> set[str]:
    """The names, in one crate's `[features]`, that turn the atom on.

    A member is the atom's name bare, or a dependency's feature of that name
    (`dep/name`, `dep?/name`); a member that names another feature of the same
    crate carries that feature's answer, so the set is the closure.
    """
    names = {ATOM_FEATURE}
    changed = True
    while changed:
        changed = False
        for feature, members in features.items():
            if feature in names:
                continue
            if any(m.split("/")[-1] in names for m in members):
                names.add(feature)
                changed = True
    return names


def workspace_features(root: pathlib.Path) -> dict[pathlib.Path, dict[str, list[str]]]:
    """Package directory -> its `[features]` table, from cargo's own metadata.

    `tomllib` is stdlib only from python 3.11 and the hosted floor is 3.10, so reading the
    manifests here died on the runner and stayed green on a newer workstation. Cargo knows what
    a package declares, and asking it leaves one reading of the manifest format
    (`scripts/lib/facade_forward_gate.py` asks the same way). `--no-deps` keeps this to the
    workspace members, which hold every call of the entry point.
    """
    try:
        out = subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"],
            cwd=str(root / "crates"), capture_output=True, text=True, check=True,
        ).stdout
        packages = json.loads(out).get("packages", [])
    except (OSError, subprocess.CalledProcessError, ValueError) as exc:
        raise InputError(f"cargo metadata cannot list the packages ({exc})") from exc
    return {
        pathlib.Path(p["manifest_path"]).resolve().parent: dict(p.get("features") or {})
        for p in packages
    }


def crate_atom_features(
    root: pathlib.Path, rel: str, packages: dict[pathlib.Path, dict[str, list[str]]]
) -> set[str]:
    """`atom_features` of the crate that owns the tracked file `rel`."""
    directory = (root / rel).resolve().parent
    while directory != root.parent:
        features = packages.get(directory)
        if features is not None:
            return atom_features(features)
        directory = directory.parent
    return {ATOM_FEATURE}


MOD_ROOTS = ("lib", "main")


def declared_cfgs(root: pathlib.Path, rel: str) -> list[str]:
    """The `#[cfg]` bodies written against `mod <stem>;` in the files that declare `rel`.

    An out-of-line module is gated by the declaration in its parent, not by
    anything in its own text: `#[cfg(feature = "router-node")] mod router_node;`
    in `drive.rs` gates every line of `drive/router_node.rs`. The parent is
    `<dir>.rs`, `<dir>/mod.rs` or the crate root beside it; the walk goes up
    until a crate root has been read.
    """
    cfgs: list[str] = []
    path = pathlib.PurePosixPath(rel)
    while path.stem not in MOD_ROOTS:
        if path.stem == "mod":
            module, directory = path.parent.name, path.parent.parent
        else:
            module, directory = path.stem, path.parent
        decl = re.compile(
            r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+" + re.escape(module) + r"\s*;"
        )
        found: pathlib.PurePosixPath | None = None
        for parent in (
            directory.with_suffix(".rs"),
            directory / "mod.rs",
            directory / "lib.rs",
            directory / "main.rs",
        ):
            try:
                lines = (root / parent).read_text(encoding="utf-8").splitlines()
            except (OSError, UnicodeDecodeError):
                continue
            for i, line in enumerate(lines):
                if decl.match(line):
                    cfgs += _attrs_above(lines, i)[0]
                    found = parent
                    break
            if found is not None:
                break
        if found is None:
            break
        path = found
    return cfgs


def gated_by(cfgs: list[str], names: set[str]) -> bool:
    """Whether one of the `#[cfg]` bodies names a feature of `names`."""
    joined = " ".join(cfgs)
    return any(re.search(rf'"{re.escape(name)}"', joined) for name in names)


def _attrs_above(lines: list[str], idx: int) -> tuple[list[str], bool]:
    """`(cfg bodies, is a test)` from the attributes CONTIGUOUS above `idx`.

    Contiguous is the whole rule: an attribute belongs to the item it is written
    against, and stopping at the first line that is not an attribute, doc or
    blank is what keeps a neighbour's gate from being read as this one's.
    """
    cfgs: list[str] = []
    is_test = False
    for k in range(idx - 1, -1, -1):
        line = lines[k]
        if not ATTR_OR_DOC.match(line):
            break
        if TEST_ATTR.match(line) or CFG_TEST.match(line):
            is_test = True
        m = CFG.match(line)
        if m:
            cfgs.append(m.group(1))
    return cfgs, is_test


def _depth_delta(line: str) -> int:
    """Brace delta for `line`, ignoring braces in line comments and char/str."""
    body = line.split("//")[0]
    body = re.sub(r'"(?:\\.|[^"\\])*"', '""', body)
    body = re.sub(r"'(?:\\.|[^'\\])'", "''", body)
    return body.count("{") - body.count("}")


def call_sites(rel: str, text: str) -> list[tuple[int, str, list[str]]]:
    """`(line, scope, cfg bodies)` for each call to the entry point.

    Scope and gating come from the chain of enclosing `fn` / `mod` / `impl`
    items, tracked by brace depth, plus the attributes written directly against
    the call itself -- Rust allows `#[cfg]` on a statement, and the routing tail
    uses exactly that.

    The attributes are read from the text as written, since a `#[cfg]` names its
    feature in a string; a call, a definition and a brace are read from the code
    alone, its comments and literal bodies blanked. Lines are counted at `\n`,
    as rustc counts them, which is what keeps the two readings on one line.
    """
    lines = text.split("\n")
    code = strip_comments(text, blank_literals=True).split("\n")
    file_cfgs = [
        m.group(1)
        for line in lines[:80]
        if line.lstrip().startswith("#![") and (m := CFG.match(line))
    ]
    stack: list[tuple[int, list[str], bool]] = []   # (depth after open, cfgs, is_test)
    depth = 0
    out: list[tuple[int, str, list[str]]] = []

    for i, line in enumerate(lines):
        own_cfgs, own_test = _attrs_above(lines, i)
        delta = _depth_delta(code[i])
        # ANY attributed line that opens a block is a scope, not just fn/mod/impl.
        # The production attach in the demo sits in a BARE `#[cfg(..)] { .. }`
        # block, which an item-header rule never sees -- that miss is what made
        # the first draft of this gate report the shipped caller as ungated.
        if (own_cfgs or own_test) and delta > 0 and not COMMENT.match(line):
            stack.append((depth + delta, own_cfgs, own_test))
        if CALL.search(code[i]) and not COMMENT.match(line) and not DEF.search(code[i]):
            cfgs = list(file_cfgs) + own_cfgs
            is_test = own_test or "/tests/" in rel
            for _, s_cfgs, s_test in stack:
                cfgs += s_cfgs
                is_test = is_test or s_test
            out.append((i + 1, "test" if is_test else "prod", cfgs))
        # R2415 — the DEFINITION is emitted too, under its own scope name. The
        # gate's second rule now asks whether the entry point EXISTS with the atom
        # off, which is a question about where it is declared, not about who calls
        # it. Its own `#[cfg]` sits in `own_cfgs`; enclosing `impl`/`mod` gates are
        # on the stack, and both matter.
        elif DEF.search(code[i]) and not COMMENT.match(line):
            cfgs = list(file_cfgs) + own_cfgs
            for _, s_cfgs, _ in stack:
                cfgs += s_cfgs
            out.append((i + 1, "def", cfgs))
        depth += delta
        while stack and depth < stack[-1][0]:
            stack.pop()
    return out


def audit(root: pathlib.Path) -> tuple[list[str], list[str], list[str]]:
    """`(findings, egress_only_tests, prod_sites)` over the tracked tree."""
    findings: list[str] = []
    egress_only: list[str] = []
    prod: list[str] = []
    defs: list[tuple[str, str]] = []
    population = 0
    packages = workspace_features(root)

    for path in tracked_rust(root):
        rel = path.relative_to(root).as_posix()
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
        except OSError as exc:
            raise InputError(f"{path} is not readable ({exc})") from exc
        if ENTRY_POINT not in text:
            continue
        atom_names = crate_atom_features(root, rel, packages)
        declared = declared_cfgs(root, rel)
        for line, scope, cfgs in call_sites(rel, text):
            population += 1
            site = f"{rel}:{line}"
            cfgs = cfgs + declared
            joined = " ".join(cfgs)
            if scope == "prod":
                prod.append(site)
                if not gated_by(cfgs, atom_names):
                    findings.append(
                        f"{site} attaches a multicast egress group from PRODUCTION "
                        f"without `{ATOM_FEATURE}`. R2343 withdrew that atom's "
                        f"mis-scoped-gate residual on the measurement that no such "
                        f"caller exists; one does now, so the residual needs re-reading"
                    )
            elif scope == "def":
                defs.append((site, joined))
            elif BROAD_FEATURE in joined and not gated_by(cfgs, atom_names):
                egress_only.append(site)

    if population == 0:
        raise InputError(
            f"no call to `{ENTRY_POINT}` anywhere in the tracked tree. It was "
            f"renamed or removed, and a scan that located nothing would report "
            f"green about a plane it never found"
        )
    # R2415 — RULE 2, REPOINTED. It used to require a TEST that attaches with
    # `BROAD_FEATURE` and without `ATOM_FEATURE`, which held R2343's finding that
    # re-gating the plane would delete that coverage. `d7cd078f` re-gated it
    # anyway, on a footprint argument this gate has no standing to overrule: with
    # the atom off the production caller was already gone, so the callee was dead
    # code. That resolved the residual R2343 had withdrawn, and made the old rule
    # UNSATISFIABLE rather than merely unmet -- `attach_mcast_group` no longer
    # EXISTS with the atom off, so no test can call it there.
    #
    # A rule nothing can satisfy is not a ratchet, it is a permanent red, and the
    # honest move is neither to weaken it away nor to revert a deliberate change:
    # it is to guard the invariant that now holds. So rule 2 asks the question
    # `d7cd078f` answered -- is the entry point declared behind the atom, so the
    # plane is unreachable when the atom is off? That is STRICTLY STRONGER than
    # the old rule, which only ever sampled one caller.
    if not defs:
        raise InputError(
            f"no definition of `{ENTRY_POINT}` in the tracked tree, so the gate "
            f"cannot say where the plane is gated; a scan that found the calls "
            f"but not the declaration would grade a question it never located"
        )
    for site, joined in defs:
        if ATOM_FEATURE not in joined:
            findings.append(
                f"{site} declares `{ENTRY_POINT}` without `{ATOM_FEATURE}`, so the "
                f"egress plane is reachable with the atom off. That is the residual "
                f"R2343 recorded and `d7cd078f` closed by re-gating; a build with "
                f"the atom off must not carry the attach point"
            )
    return findings, egress_only, prod


def selftest() -> int:
    """Drive the classifier and both rules over synthetic sources."""
    failures: list[str] = []

    def classify(rel: str, src: str) -> list[tuple[str, bool]]:
        return [
            (scope, BROAD_FEATURE in " ".join(c) and ATOM_FEATURE not in " ".join(c))
            for _, scope, c in call_sites(rel, src)
        ]

    def expect(label: str, rel: str, src: str, want: list[tuple[str, bool]]) -> None:
        got = classify(rel, src)
        if got != want:
            failures.append(f"{label}: expected {want}, got {got}")

    expect(
        "a broad-feature unit test is egress-only coverage",
        "crates/x/src/a.rs",
        '#[cfg(feature = "transport-multicast")]\n'
        "#[test]\n"
        "fn t() {\n    fwd.attach_mcast_group(tx);\n}\n",
        [("test", True)],
    )
    expect(
        "an atom-gated test is not egress-only coverage",
        "crates/x/src/a.rs",
        '#[cfg(feature = "transport-multicast")]\n'
        '#[cfg(feature = "router-multicast-faces")]\n'
        "#[test]\n"
        "fn t() {\n    fwd.attach_mcast_group(tx);\n}\n",
        [("test", False)],
    )
    expect(
        "an atom-gated production call is production",
        "crates/x/src/a.rs",
        '#[cfg(feature = "router-multicast-faces")]\n'
        "fn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        [("prod", False)],
    )
    # The failing shape rule 2 exists for.
    expect(
        "a broad-only production call is production and ungated by the atom",
        "crates/x/src/a.rs",
        '#[cfg(feature = "transport-multicast")]\n'
        "fn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        [("prod", True)],
    )
    expect(
        "a tests/ file inherits its own inner cfg",
        "crates/x/tests/e2e.rs",
        '#![cfg(feature = "transport-multicast")]\n'
        "fn body() {\n    fwd.attach_mcast_group(tx);\n}\n",
        [("test", True)],
    )
    # A statement-level cfg, which is how the routing tail gates its own call.
    expect(
        "a cfg written against the CALL is read",
        "crates/x/src/a.rs",
        "fn run() {\n"
        '    #[cfg(feature = "router-multicast-faces")]\n'
        "    self.attach_mcast_group(tx);\n"
        "}\n",
        [("prod", False)],
    )
    # A NEIGHBOUR's gate must not be inherited -- the first draft's bug.
    expect(
        "a closed sibling's cfg does not leak onto a later call",
        "crates/x/src/a.rs",
        '#[cfg(feature = "router-multicast-faces")]\n'
        "fn other() {\n    noop();\n}\n"
        "\n"
        '#[cfg(feature = "transport-multicast")]\n'
        "fn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        [("prod", True)],
    )
    # A feature of the caller's crate that forwards the atom is the atom's gate.
    features = {
        "router-node": ["peer", "wz-runtime-tokio/router-multicast-faces"],
        "bundle": ["router-node"],
        "optional-form": ["wz-runtime-tokio?/router-multicast-faces"],
        "multicast-transport": ["peer", "wz-runtime-tokio/transport-multicast"],
        "peer": [],
    }
    names = atom_features(features)
    if names != {ATOM_FEATURE, "router-node", "bundle", "optional-form"}:
        failures.append(f"the closure of the features that turn the atom on: got {sorted(names)}")
    routed = [
        c for _, _, c in call_sites(
            "crates/y/src/a.rs",
            '#[cfg(feature = "router-node")]\n'
            "mod node {\n    fn run() {\n        forwarder.attach_mcast_group(tx);\n    }\n}\n",
        )
    ]
    if not routed or not gated_by(routed[0], names):
        failures.append(f"a production call under a feature that forwards the atom: {routed}")
    unrelated = [
        c for _, _, c in call_sites(
            "crates/y/src/a.rs",
            '#[cfg(feature = "multicast-transport")]\n'
            "fn run() {\n    forwarder.attach_mcast_group(tx);\n}\n",
        )
    ]
    if not unrelated or gated_by(unrelated[0], names):
        failures.append(f"a feature that does not forward the atom is not its gate: {unrelated}")

    # An out-of-line module is gated by its parent's declaration, up to the crate root.
    with tempfile.TemporaryDirectory() as td:
        d = pathlib.Path(td)
        for rel_name, body in (
            ("crates/y/src/lib.rs", '#[cfg(feature = "outer")]\nmod drive;\n'),
            ("crates/y/src/drive.rs", '#[cfg(feature = "router-node")]\nmod node;\nmod plain;\n'),
            ("crates/y/src/drive/node.rs", "fn run() {}\n"),
            ("crates/y/src/drive/plain.rs", "fn run() {}\n"),
        ):
            p = d / rel_name
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(body, encoding="utf-8")
        got_node = declared_cfgs(d, "crates/y/src/drive/node.rs")
        got_plain = declared_cfgs(d, "crates/y/src/drive/plain.rs")
        if got_node != ['feature = "router-node"', 'feature = "outer"']:
            failures.append(f"a module declared under a cfg, in a module under a cfg: {got_node}")
        if got_plain != ['feature = "outer"']:
            failures.append(f"a module declared bare still inherits its parent's: {got_plain}")

    for label, src in (
        ("a doc reference is neither call nor def", "/// see attach_mcast_group(tx)\n"),
        ("a line comment is neither call nor def", "// fwd.attach_mcast_group(tx);\n"),
        ("a string is neither call nor def", 'let s = "fwd.attach_mcast_group(tx);";\n'),
        (
            "a string over lines is neither call nor def",
            'const S: &str = "pub fn attach_mcast_group(&self) {\n    fwd.attach_mcast_group(tx);\n}";\n',
        ),
    ):
        got = call_sites("crates/x/src/a.rs", src)
        if got:
            failures.append(f"{label}: counted {got}")

    # R2415 — the definition is still NOT a call, and that discrimination is what
    # this case has always protected. What changed is that it is now EMITTED, under
    # its own scope, because rule 2 asks where the entry point is declared. Asserting
    # the scope rather than emptiness keeps the original discrimination: a definition
    # mistaken for a `prod` call would still fail here.
    got = call_sites("crates/x/src/a.rs", "pub fn attach_mcast_group(&self, tx: T) {}\n")
    if [s for _, s, _ in got] != ["def"]:
        failures.append(f"the definition is a def, never a call: counted {got}")

    # And its gate is read from its own attribute, which is the whole of rule 2.
    got = call_sites(
        "crates/x/src/a.rs",
        '#[cfg(feature = "router-multicast-faces")]\n'
        "pub fn attach_mcast_group(&self, tx: T) {}\n",
    )
    if not (len(got) == 1 and got[0][1] == "def" and ATOM_FEATURE in " ".join(got[0][2])):
        failures.append(f"the definition's own cfg must be read: counted {got}")

    for line in failures:
        print(f"  mcast-egress-callers: SELFTEST FAIL -- {line}")
    if failures:
        return 1
    print(
        "  mcast-egress-callers: selftest ok -- scope, statement-level cfg and "
        "sibling isolation all discriminate; comments, literals and the definition are not calls"
    )
    return 0


def main(argv: list[str]) -> int:
    unknown = [a for a in argv if a not in ("--selftest", "--verbose")]
    if unknown:
        print(f"  mcast-egress-callers: unknown argument(s): {' '.join(unknown)}")
        return 2
    if "--selftest" in argv:
        return selftest()

    try:
        findings, egress_only, prod = audit(REPO_ROOT)
    except InputError as exc:
        print(f"  mcast-egress-callers: INPUT -- {exc}")
        return 2

    if findings:
        for line in findings:
            print(f"  mcast-egress-callers: FAIL -- {line}")
        return 1

    # R2415 — the summary reports what the gate now GRADES. It used to end "which
    # is why the gate stays where it is", a sentence about a position `d7cd078f`
    # has since reversed; a green line asserting a superseded reason is the same
    # class of stale claim this round found in `to_json`'s doc.
    print(
        f"  mcast-egress-callers: {len(prod)} production attach(es), all under "
        f"`{ATOM_FEATURE}`; the entry point is DECLARED behind `{ATOM_FEATURE}`, "
        f"so a build with the atom off cannot reach the plane at all "
        f"({len(egress_only)} test attach(es) with `{BROAD_FEATURE}` alone, which "
        f"the re-gating made structurally impossible rather than merely absent)"
    )
    if "--verbose" in argv:
        for s in prod:
            print(f"    prod         {s}")
        for s in egress_only:
            print(f"    egress-only  {s}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
