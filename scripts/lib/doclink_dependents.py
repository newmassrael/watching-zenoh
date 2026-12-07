#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y794 (no register item) — expand a crate set to every workspace crate
whose DOCS LINK INTO one of them. Prints the union, one crate per line, sorted.

WHY IT EXISTS. R311y792 gave the pre-push hook a doc-link gate over the crates a
push CHANGES; R311y793 widened it to the crates that link INTO them, matching the
QUALIFIED spelling `[wz_session_core::Foo]`. That round wrote down what it could
not see, and this round measured it: the spelling it missed is the LARGER half.

    qualified   `[wz_session_core::Foo]`     ~250 sites
    unqualified `[Foo]` + `use wz_session_core::Foo`   304 sites, 35 crate pairs

The two disagree on the crate SET, which is the thing the caller acts on:
wz-session-core is linked from 14 crates by the qualified spelling and 9 by the
unqualified one, and the union is 18 -- four crates (wz-access-control,
wz-mcu-multicast-e2e, wz-mcu-session-acceptor, wz-statechart-bridge) are reachable
ONLY through the unqualified form. A gate that saw one spelling would have
measured 14 of 18 and reported clean over the other four.

WHY NOT THE DEPENDENCY GRAPH, unchanged from y793: reverse cargo dependencies of
wz-session-core are very nearly the whole workspace and almost none of those edges
carry a doc link. The link TEXT is the population that can actually break.

HOW THE UNQUALIFIED FORM IS RESOLVED. rustdoc resolves a bare `[Foo]` through the
file's imports, so this reads the same thing: for each file, the `use wz_x::..`
lines give an identifier -> crate map, and a doc-comment link naming one of those
identifiers is an edge to that crate. It is a per-FILE map because that is the
scope rustdoc itself resolves in.

R311y795 CLOSED THE THREE GAPS y794 WROTE DOWN, and measuring them first was
the point -- y794's own lesson was that a gap nobody measured turned out to be
the larger half. This time the three measured very differently:

  * `#[cfg]`-gated `use` -- THE CLAIM WAS FALSE. 130 such sites over 6 crates,
    and every one was already captured: the attribute sits on the line ABOVE and
    the `use` line itself is what this reader matches. Removed rather than
    "fixed", because a gap that does not exist is not closed by code.
  * RE-EXPORT chains -- REAL. `[Foo]` in a crate that wrote `use wz_a::Foo`,
    where wz_a itself wrote `pub use wz_x::Foo`, is an edge to wz_x and was read
    as one to wz_a. 8 crates re-export 158 wz identifiers between them; the
    edges actually missed are 3, all into wz-session-core (wz-capi-c,
    wz-capi-core, wz-runtime-tokio-test-support). Resolved transitively below.
  * GLOB imports -- REAL and tiny. `use wz_x::*` binds names this reader cannot
    enumerate. 6 sites, 1 crate pair, 1 missed edge (wz-session-core ->
    wz-session-core-test-support).

R311y796 MEASURED THE LAST TWO AND ALL THREE PARTS CAME BACK EMPTY:

  * MODULE-PATH re-export (`pub use crate::inner::Thing`) -- 37 such identifiers
    over 2 crates and NONE traces to a wz crate. The concern was also
    structurally wrong: the map below is keyed by CRATE, not by file, so a
    `pub use wz_x::Thing` anywhere in the crate already registers it and the
    module path inside that crate never mattered.
  * `#[doc = "..."]` attributes -- 19 sites, 0 containing a link at all.
  * MACRO-generated docs -- 14 `macro_rules!` DO emit doc comments carrying
    links, and 0 of those links name a foreign wz crate.

The third is live machinery that merely happens to point inward today, so its
emptiness is PINNED by `--check-blind-spots` (run-ci Layer C0d) rather than
asserted in prose. The check lives here because this reader is the authority on
what it cannot see; a gate elsewhere would drift from it.

USAGE
    doclink_dependents.py <crate-name>...
    doclink_dependents.py --check-blind-spots

A name that is not a workspace member passes through unchanged: the caller owns
its own crate-set discipline, and the lane that consumes this refuses an unknown
name for real. An EMPTY argument list is refused (exit 2) -- a caller that
computed no crates must not be handed a clean answer.
"""

import contextlib
import io
import os
import pathlib
import re
import subprocess
import sys
import tempfile

# `[`Foo`]` and `[Foo]` in a doc comment. Anchored at the doc-comment marker so
# ordinary code and plain `//` comments do not contribute edges.
LINK = re.compile(r"^\s*(?://[/!])\s*.*?\[`?([A-Za-z_][A-Za-z0-9_]*)`?\]")
# `use wz_x::a::{B, C};` / `pub use wz_x::D;`
USE = re.compile(r"^\s*(?:pub\s+)?use\s+(wz_[a-z0-9_]+)::([^;]+);")
# R311y795 — the RE-EXPORT half: `pub use wz_x::Foo;` makes Foo reachable as the
# re-exporting crate's own, so a downstream `use that_crate::Foo` + `[Foo]` is
# really an edge to wz_x.
PUB_USE = re.compile(r"^\s*pub\s+use\s+(wz_[a-z0-9_]+)::([^;]+);")
# R311y795 — `use wz_x::*;` (or `use wz_x::a::*;`) binds names this reader cannot
# enumerate, so the import itself is taken as the edge.
GLOB_USE = re.compile(r"^\s*(?:pub\s+)?use\s+(wz_[a-z0-9_]+)::(?:[^;]*::)?\*\s*;")
# The qualified link spelling, both backtick forms.
QUAL = re.compile(r"\[`?(wz_[a-z0-9_]+)::")
IDENT = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]*)\b")


def repo_root() -> pathlib.Path:
    out = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
    )
    return pathlib.Path(out.stdout.strip())


def read_files(crates_dir: pathlib.Path):
    """(source crate, lines) for every crate source file, in path order. A `target` directory is
    not walked at all: a build's output there holds far more files than the sources."""
    for dirpath, dirnames, filenames in os.walk(crates_dir):
        dirnames[:] = sorted(d for d in dirnames if d != "target")
        here = pathlib.Path(dirpath)
        for name in sorted(filenames):
            if not name.endswith(".rs"):
                continue
            path = here / name
            try:
                yield path.relative_to(crates_dir).parts[0], path.read_text(errors="ignore").splitlines()
            except OSError:
                continue


def reexports(crates_dir: pathlib.Path, files=None) -> dict:
    """crate (module form) -> {ident: the wz crate it was re-exported FROM}; `files` the
    sources as `read_files` gives them, read here when None."""
    out: dict = {}
    for source, lines in read_files(crates_dir) if files is None else files:
        module = source.replace("-", "_")
        for line in lines:
            # Each pattern below needs its keyword or bracket: a line without it is not matched.
            m = PUB_USE.match(line) if "use" in line else None
            if m:
                for ident in IDENT.findall(m.group(2)):
                    out.setdefault(module, {})[ident] = m.group(1)
    return out


def origin(module: str, ident: str, chain: dict) -> str:
    """Walk `module::ident` back to the crate that first exported it.

    Bounded by a visited set rather than a hop count: the re-export map is tiny
    and a cycle is the only thing that could not terminate. One hop is what the
    measurement found (3 missed edges, all into wz-session-core), but hop count
    is not a property worth hard-coding -- a second re-export would be silently
    missed by a fixed `1`.
    """
    seen = {module}
    while True:
        nxt = chain.get(module, {}).get(ident)
        if nxt is None or nxt in seen:
            return module
        seen.add(nxt)
        module = nxt


def edges(crates_dir: pathlib.Path) -> dict:
    """target crate name -> set of crate names whose docs link into it."""
    graph: dict = {}
    # The sources are read once for both passes.
    files = list(read_files(crates_dir))
    chain = reexports(crates_dir, files)

    def add(target_module: str, source: str) -> None:
        graph.setdefault(target_module.replace("_", "-"), set()).add(source)

    for source, lines in files:
        imported = {}
        globs = set()
        for line in lines:
            if "use" not in line:
                continue
            m = USE.match(line)
            if m:
                for ident in IDENT.findall(m.group(2)):
                    imported[ident] = m.group(1)
            g = GLOB_USE.match(line)
            if g:
                globs.add(g.group(1))

        # A glob import is taken as an edge on its own: the names it binds
        # cannot be enumerated here, so the file's docs may name any of them.
        # An over-approximation whose whole cost today is one crate pair.
        for target in globs:
            add(target, source)

        for line in lines:
            if "[" not in line:
                continue
            for target in QUAL.findall(line) if "wz_" in line else ():
                add(target, source)
            m = LINK.match(line) if "//" in line else None
            if m and m.group(1) in imported:
                direct = imported[m.group(1)]
                add(direct, source)
                # And the crate the item actually came from, if `direct` is
                # only passing it through.
                add(origin(direct, m.group(1), chain), source)
    return graph


# R311y796 — a doc comment EMITTED BY A MACRO is invisible to `edges()`: the
# link sits inside a macro body, and the crate it lands in is the expansion site
# rather than the file this reader is looking at. Measured empty (14 macros emit
# linked docs, 0 of the links name a foreign wz crate), and empty is what this
# pins -- the machinery is live, so the emptiness is a fact about today rather
# than a property of the language.
MACRO_HEAD = re.compile(r"macro_rules!\s+(\w+)\s*\{")
# What a brace must NOT be counted inside: a string literal, a char literal or
# a line comment. Alternatives are ordered so the longest token at a position
# wins, and a bare brace is the last resort.
_BRACE_SCAN = re.compile(r'"(?:\\.|[^"\\])*"' r"|'(?:\\.|[^'\\])'" r"|//[^\n]*" r"|[{}]", re.S)


def macro_bodies(text: str):
    """(name, body) for every `macro_rules!`, the body closed by its OWN brace.

    This used to end a macro at the first `}` in column 0. A macro declared
    INDENTED (inside a `mod tests`) has no column-0 close, so the match ran on
    to the next column-0 `}` and swallowed every doc comment after it: the
    first indented macro in the tree reported four links no macro emits. The
    close is found by counting braces, with strings, chars and `//` comments
    skipped so a `{` inside a JSON literal does not move the depth.
    """
    for head in MACRO_HEAD.finditer(text):
        depth = 1
        for tok in _BRACE_SCAN.finditer(text, head.end()):
            if tok.group() == "{":
                depth += 1
            elif tok.group() == "}":
                depth -= 1
                if depth == 0:
                    yield head.group(1), text[head.end() : tok.start()]
                    break


def selftest() -> int:
    """An indented macro closes at its own brace; a column-0 one keeps its body."""
    indented = (
        "mod t {\n"
        "    macro_rules! quiet {\n"
        '        () => { "{\\"k\\": 1}" };\n'
        "    }\n"
        "    /// links [wz_x_thing] which no macro emitted\n"
        "    fn after() {}\n"
        "}\n"
    )
    found = dict(macro_bodies(indented))
    if list(found) != ["quiet"] or "wz_x_thing" in found["quiet"]:
        print(
            "doclink_dependents: selftest FAIL: an indented macro swallowed the file tail",
            file=sys.stderr,
        )
        return 1
    loud = "macro_rules! loud {\n    () => {\n        /// see [wz_y_item]\n        fn f() {}\n    };\n}\n"
    if "wz_y_item" not in dict(macro_bodies(loud)).get("loud", ""):
        print(
            "doclink_dependents: selftest FAIL: a column-0 macro lost its own body",
            file=sys.stderr,
        )
        return 1
    # The edges of a synthetic workspace: an unqualified link through an import and the crate it
    # re-exports, a qualified link, and a build's output under target/, which is not read.
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        sources = {
            "wz-a/src/lib.rs": "use wz_b::Thing;\n/// see [`Thing`]\npub fn f() {}\n",
            "wz-b/src/lib.rs": "pub use wz_c::Thing;\n",
            "wz-c/src/lib.rs": "pub struct Thing;\n",
            "wz-d/src/lib.rs": "/// [`wz_c::Thing`]\npub fn g() {}\n",
            "wz-e/target/debug/out.rs": "/// [`wz_c::Thing`]\n",
        }
        for rel, text in sources.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(text)
        got = {k: sorted(v) for k, v in edges(root).items()}
    want = {"wz-b": ["wz-a"], "wz-c": ["wz-a", "wz-d"]}
    if got != want:
        print(f"doclink_dependents: selftest FAIL: edges {got}, wanted {want}", file=sys.stderr)
        return 1
    return _selftest_blind_spots()


def _blind_spot_rc(sources: dict) -> int:
    """check_blind_spots over a synthetic workspace: {crate-name: lib.rs text}."""
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        for crate, text in sources.items():
            (root / crate / "src").mkdir(parents=True)
            (root / crate / "Cargo.toml").write_text('[package]\nname = "x"\n')
            (root / crate / "src" / "lib.rs").write_text(text)
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            return check_blind_spots(root)


def _selftest_blind_spots() -> int:
    """The check reports a REAL foreign link a macro emits, and only that.

    The pin at zero is green on an empty population, so it is witnessed from
    both sides here: a foreign crate's link inside a macro must turn it red,
    while an own-crate name, a link outside any macro, and the docs after an
    indented macro must leave it green.
    """
    macro_emitting = "macro_rules! m {{\n    () => {{\n        /// see [{}]\n        fn f() {{}}\n    }};\n}}\n"
    cases = [
        ("a foreign crate's link inside a macro", {"wz-a": macro_emitting.format("wz_b::Thing"), "wz-b": ""}, 1),
        ("a link to the file's own crate", {"wz-a": macro_emitting.format("wz_a::Thing"), "wz-b": ""}, 0),
        ("a wz_ name that is no crate (a C-ABI function)", {"wz-a": macro_emitting.format("wz_live_push"), "wz-b": ""}, 0),
        (
            "a foreign link after an indented macro, outside it",
            {"wz-a": "mod t {\n    macro_rules! q {\n        () => { 1 };\n    }\n    /// see [wz_b::Thing]\n    fn g() {}\n}\n", "wz-b": ""},
            0,
        ),
    ]
    for what, sources, want in cases:
        got = _blind_spot_rc(sources)
        if got != want:
            print(
                f"doclink_dependents: selftest FAIL: {what}: check returned {got}, wanted {want}",
                file=sys.stderr,
            )
            return 1
    print(
        "doclink_dependents: selftest OK (an indented macro closes at its own brace; "
        "the blind-spot check reports a foreign macro link and nothing else)"
    )
    return 0


ANY_LINK = re.compile(r"\[`?([A-Za-z_][A-Za-z0-9_:]*)`?\]")
DOC_ATTR = re.compile(r'#\[doc\s*=\s*"([^"]*)"')


def check_blind_spots(crates_dir: pathlib.Path) -> int:
    """0 when this reader's known blind spots hold nothing; 1 when they do."""
    findings = []
    # The workspace's own crate names in module form. A `wz_`-prefixed head is a
    # FOREIGN crate only when it names one of these and not the crate the file
    # belongs to: `wz_dissect_live_push` is a C-ABI function of wz-capi-dissect
    # itself, and a link to it crosses no crate edge, whatever its prefix says.
    crate_modules = {
        p.name.replace("-", "_")
        for p in crates_dir.iterdir()
        if (p / "Cargo.toml").is_file()
    }
    for source, lines in read_files(crates_dir):
        text = "\n".join(lines)
        own = source.replace("-", "_")
        imported = {}
        for line in lines:
            m = USE.match(line)
            if m:
                for ident in IDENT.findall(m.group(2)):
                    imported[ident] = m.group(1)

        def foreign(target: str):
            head = target.split("::")[0]
            if head.startswith("wz_"):
                return head if head in crate_modules and head != own else None
            return imported.get(head)

        # A `#[doc = "..."]` body carrying a link.
        for line in lines:
            for body in DOC_ATTR.findall(line):
                for target in ANY_LINK.findall(body):
                    owner = foreign(target)
                    if owner:
                        findings.append(f"{source}: #[doc] attribute links [{target}] -> {owner}")

        # A macro body emitting a doc comment that carries a link.
        if "macro_rules!" in text:
            for name, body in macro_bodies(text):
                for line in body.splitlines():
                    if "#[doc" not in line and "///" not in line:
                        continue
                    for target in ANY_LINK.findall(line):
                        owner = foreign(target)
                        if owner:
                            findings.append(f"{source}: macro {name}! emits [{target}] -> {owner}")

    if findings:
        print(
            "doclink_dependents: BLIND SPOT NOW OCCUPIED -- "
            f"{len(findings)} doc link(s) this reader cannot attribute:",
            file=sys.stderr,
        )
        for f in sorted(set(findings)):
            print(f"  - {f}", file=sys.stderr)
        print(
            "  A link emitted by a macro, or written in a #[doc] attribute, lands in the\n"
            "  EXPANSION site rather than in the file read here, so the crate edge it\n"
            "  creates is missed and pre-push gate 4 measures one crate too few. This was\n"
            "  measured empty at R311y796; it is not any more. Teach edges() to read the\n"
            "  spelling above, or record why that edge does not need the gate.",
            file=sys.stderr,
        )
        return 1

    print("doclink_dependents: blind spots empty (no macro- or attribute-emitted doc link "
          "names a foreign wz crate)")
    return 0


def main(argv) -> int:
    if not argv:
        print(
            "doclink_dependents: usage: doclink_dependents.py <crate-name>... |"
            " --check-blind-spots | --selftest",
            file=sys.stderr,
        )
        return 2

    if argv[0] == "--selftest":
        if len(argv) != 1:
            print("doclink_dependents: --selftest takes no other argument", file=sys.stderr)
            return 2
        return selftest()

    if argv[0] == "--check-blind-spots":
        if len(argv) != 1:
            print("doclink_dependents: --check-blind-spots takes no other argument", file=sys.stderr)
            return 2
        return check_blind_spots(repo_root() / "crates")

    root = repo_root()
    graph = edges(root / "crates")

    out = set(argv)
    for crate in argv:
        out |= graph.get(crate, set())

    for name in sorted(out):
        print(name)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
