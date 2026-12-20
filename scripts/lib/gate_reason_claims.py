#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh gate_reason_claims by every
# caller of the gate. This file stays for the modules that import it until they
# are ported: lib/upstream_release_distance.py.
"""R2213 (no register item) — WHAT A GATE WRITES IN BACKTICKS INSIDE ITS OWN
TABLES MUST EXIST, ACROSS EVERY GATE AND NOT JUST THE ONE THAT CHECKS ITSELF.

Answers item 566 of the unregistered register, which lives outside this
repository -- the reason the citation reads "no register item", the position
`debt_plane_census.py` and `armed_oracle_census.py` already record for
themselves.

## The gap, measured rather than asserted

R2212 widened `analysis_surface_parity.py` so that every backticked token in
every one of ITS four reason tables resolves against the tree, and left behind
the number that made the class visible: fifteen scripts under `scripts/lib`
carry backticked tokens inside module-level UPPERCASE tables, 182 of them, and
exactly ONE of those scripts checked its own. The other fourteen assert things
nothing has ever looked at.

That is the shape this repository keeps paying for from the other side. A
citation that rots does not go red; it keeps reading like a fact. CLAUDE.md
carries its rule against machine-local paths because one sat there for months
pointing at a directory that had ceased to exist, quoted rather than checked
the whole time.

## THREE CLASSES, and the default is the strict one

Not every backtick is a citation, and item 566 named that as the hard part. It
is genuinely hard, and it is derivable -- MEASURED this round, in the order the
derivations must run:

  REGEX    The table IS a regular expression: it is built by an `re` call, or
           it reaches an `re` function AS THE PATTERN ARGUMENT. Its backtick is
           grammar being matched, not a name being cited. A TOKEN-SHAPE test,
           and it runs FIRST -- `dissect_name_census.py`'s `REASON_BACKTICK` is
           a pattern that is read only from inside the selftest closure, so the
           reader test below would have called it a fixture. Who reads a regex
           says nothing about whether its backtick is a claim.

  FIXTURE  Every function that reaches the table is inside the selftest's own
           call closure. Derived twice over: the closure is seeded from the `if
           ... selftest` BRANCH and walked through the call graph, never from a
           function's name, and the readers are followed THROUGH module-level
           composition -- `unhonoured_kind_evidence_gate.py`'s `_FIXTURE_SRC`
           is assembled into `_FIXTURE_FILES` at module level, so a direct-only
           reader test reports `<module>` and reads like a counterexample. It
           is not one; it is a chain.

  REASON   Everything else, and it is the DEFAULT on purpose. A table this file
           cannot classify is one whose claims must resolve, so an unrecognised
           shape lands on the strict side rather than slipping through. Rule:
           unclassified is red, never a pass.

MEASURED over the tree the round it was written: 163 REASON, 15 FIXTURE, 4
REGEX. Eleven of the fifteen scripts have no selftest at all, so their FIXTURE
class is empty by construction rather than by judgement, and this file says so
rather than letting a zero read as a verdict.

## How a REASON token resolves, and where it may NOT look

Five arms, typed by the token's own shape, and the corpus is the half that
matters most:

  * a SIBLING ROW KEY -- a token naming a key of some table in the same module,
    which is a claim about that module and true by inspection;
  * a TRACKED PATH -- slash-bearing, whitespace-free, first segment a directory
    git tracks; resolved against `git ls-files`, globs included;
  * an INVENTORY-ID GLOB -- see below;
  * an IDENTIFIER -- resolved in COMMENT-STRIPPED `crates/**` source;
  * a PHRASE (it has a space) -- resolved in the whole text, comments included,
    because a sentence is a claim about what the documentation SAYS.

## The INVENTORY-ID GLOB arm (R2214), and why its shape is narrow

`apfull_membership.py` cites `platform-*`, `runtime-*` and `api-compat-*`. Those
are neither source identifiers nor files: they are GLOBS OVER THE STORE'S
INVENTORY IDS, and the claim is that the inventory holds members under those
prefixes. MEASURED: seven, six and two respectively.

The shape test is deliberately narrow -- lowercase, digits, hyphen and glob
characters only, with at least one glob character and no whitespace. A wider
"has a glob char and no slash" test was written first and MEASURED to catch
seven tokens where only three are inventory globs: `#[must_use] Discarded` and
`*lost +=` carry `[` and `*`, and `((?:z|ze|zc|zp)_[A-Za-z0-9_]*\\*?)` is a
regular expression. Those three must keep falling through to the arms that own
them.

⚠ MEASURED rather than asserted, because the obvious claim is too strong: with
the loose shape restored, the live budget does NOT move. Two of the three carry
whitespace and are refused either way, and the regular expression, read as an
`fnmatch` pattern, happens to match no inventory id -- so today the narrowness
buys nothing at the tree and everything at the SELFTEST, which is where it is
enforced. That is the honest statement of what this shape is for: it keeps the
arm's SCOPE from drifting, and the day a citation like `wz-*` arrives it is the
difference between an answer and a coincidence.

⚠ The oracle is the tracked store's `inventory_entries` KEYS and nothing else.
Not its reasons, not its changelog, not `mnemosyne-cli`. The prose in that file
mentions these very tokens, so reading the store as TEXT would resolve every one
of them against the sentence citing it -- the vacuity this gate's header opens
with, rebuilt one file over. Reading a structured field is what keeps the arm
honest, and it also keeps this gate free of a binary that Layer C0 would then
have to guarantee.

⚠⚠ `scripts/**` IS NOT IN THE CORPUS, and leaving it in was measured to make
this whole gate vacuous. With every tracked text file in the corpus, all 163
REASON tokens "resolved" -- because a token resolves against THE VERY SENTENCE
CITING IT. That is R2131's recorded defect arriving from a new direction, and
the control that caught it is in the selftest: an invented token must not
resolve.

## The BUDGET, and why it is a ratchet rather than an exemption

Seventeen REASON tokens across six files resolve nowhere today. They are real
citations of things this resolver has no arm for -- upstream crate names
(`zenoh-transport`), upstream paths (`network/request.rs`), atom-id globs
(`platform-*`), composites (`QoSType::{D_FLAG, F_FLAG}`), a shell command
(`west build`). Forcing them red would be forcing a WRONG verdict, and naming
them in an exemption list would be writing the escape hatch item 566 warned
against in the same breath as the item.

So they are a per-file BUDGET, on `C1bz`'s contract exactly: a count ABOVE
budget is a citation this change added -- fix the citation, never the budget --
and a count BELOW it is one the change repaired, which lowers the budget in
that same commit. The number can reach zero, and the arms that would take it
there are the next round's, not a list this one writes.

## What this deliberately does NOT reach, stated rather than left implicit

DOCSTRINGS AND COMMENTS. The population is the string VALUES of tables, because
that is where a claim is machine-readable data rather than narration, and it is
where a gate's own vocabulary lives. A backtick in a module docstring -- this
file's own header included -- is prose, and prose about a gate is checked by
the reader, not here. `prose_dep_graph_gate.py` and `prose_build_closure_gate.py`
hold parts of that other surface; the rest is unmeasured and this sentence is
the admission rather than a claim of coverage.
"""

from __future__ import annotations

import argparse
import ast
import fnmatch
import json
import pathlib
import re
import subprocess
import sys
from collections.abc import Callable

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import rust_comments  # noqa: E402  -- after the path insert that finds it
import upstream_citation_anchor_gate as anchor_gate  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
GATES = "scripts/lib"
STORE = "docs/.atomic/workspace.atomic.json"

# An inventory id is lowercase words joined by hyphens; a CITATION of a family
# of them adds glob characters and nothing else. Anything carrying whitespace,
# an underscore, a capital or a regex metacharacter is some other kind of
# token and must reach the arm that owns it -- see the header for the three
# that a looser shape swallowed.
INVENTORY_GLOB = re.compile(r"^[a-z0-9-]*[*?\[\]][a-z0-9*?\[\]-]*$")

# R2216 — the punctuation a RUST EXPRESSION is made of. A citation like
# `QoSType::{D_FLAG, F_FLAG}` or `#[must_use] Discarded` is one expression and
# no single identifier, so no arm above can answer it.
#
# ⛔ `/` and `-` are OUT, and that is the whole of the shape's precision.
# MEASURED by putting them back: three of item 567's four upstream citations
# then RESOLVE, because `network/request.rs` decomposes into `network`,
# `request` and `rs` and every one of those lives in this tree. The budget
# DROPS from four to one, so the live number reads like the arm got better --
# which is why the shape control lives in the selftest and not in the count.
# A false pass is the one direction this classifier must not fail in, and it
# is also the one that looks like progress.
#
# A bare SPACE is out too, so `west build` stays budgeted: two words with no
# punctuation are a shell command, not an expression, and an arm that swallowed
# it would be answering a question it was not built for.
EXPRESSION_PUNCT = frozenset(".()[]{}:,#")
IDENTIFIER = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")

# R2217 (open-debt item 567) — a citation of a repository this tree does not
# hold, saying WHICH one. `zenoh:network/request.rs`.
#
# The single colon is the whole shape, and `(?!:)` is why it does not collide
# with Rust: `link::decapsulate` and `QoSType::{D_FLAG, F_FLAG}` both carry
# `::` and are left to the arms that own them. MEASURED over all 182 tokens
# before the form was introduced: ZERO already matched, so nothing is
# reclassified by the shape arriving.
UPSTREAM_CITATION = re.compile(r"^([a-z][a-z0-9-]*):(?!:)(\S.*)$")

# Where a `git clone` URL may be written down. Not a list of upstreams -- a
# list of PLACES the tree already records them, which is the difference
# between deriving the set and re-typing it.
UPSTREAM_SOURCES = (".gitmodules", "scripts/", ".github/")

# The `re` entry points whose FIRST argument is a pattern. `split` and `sub`
# are here and `str.split` is not, which is why the check below insists the
# call's receiver is the `re` module by name: `_FIXTURE_SRC.split(...)` looked
# like a pattern use to the first draft, and `re.sub(P, "", _FIXTURE_SRC)`
# looked like one to the second. Only argument ZERO is the pattern.
RE_FUNCS = frozenset(
    {"compile", "search", "match", "fullmatch", "findall", "finditer", "sub", "subn", "split"}
)

# R2213 — citations that resolve NOWHERE today, per file. See the header: a
# ratchet, not an exemption. Each of these is a real claim about something this
# resolver has no arm for yet; the arms are the work, the numbers are the
# holding pattern, and both directions are enforced.
BUDGET = {
    # R2214 — `apfull_membership.py` LEFT this table. Its three citations were
    # `platform-*` / `runtime-*` / `api-compat-*`, globs over the store's
    # inventory ids, and the arm that reads that field resolves all three. The
    # ratchet is what made the removal compulsory rather than optional: with
    # the arm in and the row still at 3, this gate went red in the OTHER
    # direction and named the number to write.
    # R3081 — `apt_package_census.py` LEFT this table. Its one citation was
    # `west build`, a shell command of the Zephyr toolchain, two bare words that
    # the EXPRESSION arm refused by shape. The gate MEASURED 0 unresolved against
    # the budget of 1 once the `zephyr-admin` job joined that file's Zephyr rows,
    # and named the number to write; no arm was added, so this is the ratchet
    # turning on a measurement and not an arm that resolves the shape.
    # R2216 — `discard_site_lint.py` LEFT this table: `#[must_use] Discarded`
    # and its sibling are Rust EXPRESSIONS, and the arm that decomposes one
    # into identifiers resolves both.
    #
    # R2216 — and `dissect_name_census.py` came down from NINE to four. The
    # five that left were expressions (`.transmute()`, both `to_bytes_le()`,
    # `OpenSyn { user, hmac }`, `QoSType::{D_FLAG, F_FLAG}`). What remains is
    # exactly item 567's subject: `zenoh-transport`, `WCodec`,
    # `network/request.rs` and `unicast/establishment/ext/shm.rs` -- four
    # citations of a codebase this tree does not hold, which R2215 measured to
    # be uncheckable here rather than merely unchecked.
    #
    # R2217 — and those four left as well, by DECLARING their repository. They
    # are NOT resolved: they moved to `DECLARED_UPSTREAM`, a separate pinned
    # line, for the reason stated there.
    # R2215 — `expired_blocker_lint.py` LEFT this table too. Its `IDENT` was never
    # a citation at all: it is a regex fragment CONCATENATED into
    # `ABSENCE_PATTERNS`, which a comprehension hands to `re.compile`. The
    # REGEX arm now follows both hops, so the table is classified rather than
    # budgeted -- which is the difference between an answer and a note.
    # R2214 — `verdict_leg_mutation.py` LEFT this table too, and not because an
    # arm was added: its citation was STALE. It named `link::strip_transport`,
    # which this tree has never held; the function that returns the
    # `SkipReason` the sentence is about is `link::decapsulate`. That is the
    # class this gate was built for, found on its first day, and the fix is the
    # one the ratchet's own message names -- correct the citation, never the
    # budget.
}

# R2217 (open-debt item 567) — HOW MANY citations declare an upstream, pinned.
#
# ⚠⚠ THIS PIN IS WHY THE DECLARATION FORM IS NOT AN ESCAPE HATCH, and without
# it the form would be one. `zenoh:` written in front of any invented remainder
# would otherwise buy silence: the NAME is checked against the repositories
# this tree clones, and nothing can check the part after the colon -- R2215
# measured why, and that measurement has not changed.
#
# So a declaration does not buy a pass. It buys a line in a DIFFERENT ledger,
# pinned in both directions exactly as the budget is: one more and this gate
# asks whether the new citation is real, one fewer and the pin comes down in
# the same commit. An author who wants to quiet an unresolved citation by
# prefixing it still has to move a number and answer for it.
#
# 3 -> 2: `dissect_name_census`'s row for a Request's target no longer cites
# `zenoh:network/request.rs`; the codec names that field now.
DECLARED_UPSTREAM = 2


class Fatal(Exception):
    """A derivation that cannot be made. Never a silent pass."""


def tracked() -> list[str]:
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout
    return [p for p in out.split("\0") if p]


TAG_ARCHIVE = re.compile(r"(https://github\.com/[\w.-]+/[\w.-]+)/archive/refs/tags/@VERSION@\.tar\.gz")


def pin_file_sources(text: str) -> dict[str, str]:
    """`repository URL -> tag`, for each source a pin file (`scripts/*.pin`) fetches.

    The third place the tree names an upstream, beside a submodule and a
    `git clone`: a pin kept as data fetches the source as the tag's archive,
    `<P>_SOURCE_URL=https://github.com/O/R/archive/refs/tags/@VERSION@.tar.gz`,
    and the tag is the same file's `<P>_VERSION`. `install-zenoh-c.sh` moved
    from a clone to this archive so that the pin holds the source to a digest;
    read only from clones, zenoh-c would drop out of every gate that derives
    the upstreams and their pins. One reader, for both of those.
    """
    values = {}
    for line in text.splitlines():
        if line and not line.startswith("#") and "=" in line:
            key, value = line.split("=", 1)
            values[key] = value
    sources: dict[str, str] = {}
    for key, value in values.items():
        if not key.endswith("_SOURCE_URL"):
            continue
        got = TAG_ARCHIVE.fullmatch(value)
        version = values.get(key[: -len("SOURCE_URL")] + "VERSION")
        if got and version:
            sources[got.group(1)] = version
    return sources


def upstream_urls(paths: list[str]) -> frozenset[str]:
    """Every repository URL this tree already fetches, DERIVED from the tree.

    R2217 (item 567) — the item asked where a "known references list" should
    live, and the answer measured out to be NOWHERE NEW. The tree already
    names its upstreams in two machine-readable places: the `url` of every
    submodule, and every `git clone` in a tracked script or workflow. Reading
    those is the list; writing a third one would be the second copy this whole
    area exists to prevent.

    ⚠ LINE CONTINUATIONS ARE JOINED FIRST, and skipping that step is how the
    first probe of that round concluded that zenoh was absent from the tree.
    `build-zenohd.sh` writes `git clone --depth 1 --branch "$V" \\` and puts
    the URL on the next line, so a line-at-a-time scan finds the clone and not
    what it clones -- and the set came back five names short of the truth,
    missing the very repository item 567 is about.

    R2228 (item 578) split this out of [`upstream_names`], which discarded
    everything but the last path segment. A second consumer needs the OWNER
    too — "how many releases behind is this pin" is a question about
    `eclipse-zenoh/zenoh`, not about `zenoh` — and deriving the same set twice
    from the same two places is exactly the second copy item 567 refused. The
    name half is now a projection of this one.
    """
    urls: set[str] = set()
    for path in paths:
        if not path.startswith(UPSTREAM_SOURCES):
            continue
        try:
            text = (ROOT / path).read_text(errors="replace")
        except OSError:
            continue
        joined = text.replace("\\\n", " ")
        found: list[str] = []
        if path == ".gitmodules":
            found += re.findall(r"url\s*=\s*(\S+)", joined)
        if path.endswith(".pin"):
            found += pin_file_sources(text)
        for clone in re.findall(r"git\s+clone[^\n]*", joined):
            found += re.findall(r"(?:https://|git@)\S+", clone)
        for url in found:
            cleaned = url.strip("\"' \\").rstrip("/")
            if cleaned:
                urls.add(cleaned)
    return frozenset(urls)


def upstream_names(paths: list[str]) -> frozenset[str]:
    """The last path segment of every URL [`upstream_urls`] derives.

    The shape this file's own arms want: a citation writes `zenoh:...`, not
    `eclipse-zenoh/zenoh:...`.
    """
    names: set[str] = set()
    for url in upstream_urls(paths):
        name = url.split("/")[-1]
        if name.endswith(".git"):
            name = name[: -len(".git")]
        if name:
            names.add(name)
    return frozenset(names)


def _inventory_ids() -> frozenset[str]:
    """The store's inventory ids, read as a STRUCTURED FIELD.

    Keys only. The store also holds every inventory reason and every changelog
    entry this repository has ever written, and those name the very tokens an
    inventory glob cites -- so reading the file as text would resolve each of
    them against the sentence citing it. That is the vacuity the header opens
    with, and taking a field rather than a blob is what keeps it out.

    A missing or unreadable store is FATAL rather than an empty set: an arm
    that cannot reach its oracle must not answer "resolves nowhere" and let a
    true citation go red, nor answer "resolves" and let a false one pass.
    """
    path = ROOT / STORE
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError) as exc:
        raise Fatal(
            f"the inventory oracle {STORE} could not be read ({exc}); the "
            "inventory-glob arm has no input and must not guess in either "
            "direction."
        ) from exc
    entries = data.get("inventory_entries")
    if isinstance(entries, dict):
        ids = frozenset(entries)
    elif isinstance(entries, list):
        ids = frozenset(
            e.get("id") or e.get("inventory_id") for e in entries if isinstance(e, dict)
        ) - {None}
    else:
        raise Fatal(f"{STORE} holds no `inventory_entries` this arm can read.")
    if not ids:
        raise Fatal(
            f"{STORE} reports an EMPTY inventory. Every glob would resolve "
            "nowhere for the wrong reason, which reads as a citation defect."
        )
    return ids


class Corpus:
    """What a claim may be answered by, and nothing else.

    Built once. `scripts/**` is absent by construction rather than by a filter
    somebody could relax: see the header for what including it measured.
    """

    def __init__(self, paths: list[str]) -> None:
        self.paths = frozenset(paths)
        self.tops = frozenset(p.split("/", 1)[0] for p in paths if "/" in p)
        code: list[str] = []
        whole: list[str] = []
        for path in paths:
            if not path.startswith("crates/") or not path.endswith((".rs", ".h", ".c")):
                continue
            try:
                raw = (ROOT / path).read_text(errors="replace")
            except OSError:
                continue
            code.append(rust_comments.strip_comments(raw))
            whole.append(raw)
        self.code = "\n".join(code)
        self.whole = "\n".join(whole)
        self.per_file = whole
        self.files = len(code)
        self.inventory = _inventory_ids()
        self.upstreams = upstream_names(paths)
        if not self.upstreams:
            raise Fatal(
                "no `git clone` URL and no submodule url is readable, so the "
                "upstream set is empty and every declared citation would be "
                "refused for the wrong reason."
            )

    def upstream_declared(self, token: str) -> str | None:
        """A citation that DECLARES its repository, judged on the declaration.

        R2217 (item 567) — this arm CLASSIFIES and does not verify, and the
        difference is the item's whole content. R2215 measured that no oracle
        for these exists here: `git ls-files vendor/` prints four lines because
        the vendored trees are submodules, and `.gitmodules` does not name
        zenoh at all, so the only way to check the path after the colon would
        be to make a checkout the oracle -- a gate whose answer differs per
        clone, which is what CLAUDE.md forbids machine-local paths for.

        So what is judged is the NAME, against the set the tree derives from
        its own clone URLs, and what is not judged is stated rather than
        implied: nothing here knows whether `network/request.rs` is really a
        file of the zenoh repository at the pinned version.

        That is still strictly more than the budget gave. A budget conflates a
        true upstream citation with a mistyped local identifier -- both are
        merely "unresolved". This separates them: `zenohh:x` is refused on the
        spot, and a typo'd wz name never reaches this arm at all.
        """
        match = UPSTREAM_CITATION.match(token)
        if match is None:
            return None
        return "declared upstream" if match.group(1) in self.upstreams else None

    def expression_holds(self, token: str) -> bool:
        """Whether one tracked file carries EVERY identifier of the expression.

        R2216 — per FILE and not over the concatenated corpus, because an
        expression is one thing and its parts belong together. The difference
        is the arm's whole defence against coincidence: the invented
        `QoSType::{D_FLAG, ZZ_NOPE}` scores zero files while its true sibling
        scores one, and a blob search could not tell them apart if `ZZ_NOPE`
        happened to exist somewhere unrelated.

        WHOLE text, comments included, and that is deliberate: these citations
        describe UPSTREAM idioms that wz documents rather than calls. MEASURED
        -- `transmute` appears nowhere in this tree's comment-stripped code and
        in three of its doc comments, because wz explains zenoh's
        `.transmute()` and never performs one.
        """
        parts = IDENTIFIER.findall(token)
        if not any(len(p) > 1 for p in parts):
            # A one-character identifier is satisfied by any corpus of any
            # size, so a token made only of them carries no evidence at all.
            # Not a tunable threshold: one is the minimum an identifier can be.
            return False
        needles = [
            re.compile(r"(?<![A-Za-z0-9_])" + re.escape(p) + r"(?![A-Za-z0-9_])")
            for p in parts
        ]
        return any(all(n.search(text) for n in needles) for text in self.per_file)

    def resolve(self, token: str, siblings: frozenset[str]) -> str | None:
        if token in siblings:
            return "sibling row"
        if UPSTREAM_CITATION.match(token):
            # FIRST among the shape arms, and terminal: a token that declares a
            # repository is answered by that declaration or by nothing. Letting
            # it fall through would give an unknown name a second chance at the
            # identifier arm, where `zenohh:x` might match some substring and
            # the refusal this arm exists for would evaporate.
            return self.upstream_declared(token)
        if "/" in token and not any(c.isspace() for c in token):
            if token.split("/", 1)[0] in self.tops:
                if token in self.paths:
                    return "tracked path"
                # R4239 -- a DIRECTORY, spelled with its trailing slash
                # (`captures/`): the claim is that git tracks something under
                # it, which the tracked paths answer exactly. Without this arm
                # a true citation of a directory could only be "fixed" by
                # unquoting it, which takes it out of the gate's sight.
                if token.endswith("/") and any(p.startswith(token) for p in self.paths):
                    return "tracked path"
                if any(c in token for c in "*?[") and any(
                    fnmatch.fnmatch(p, token) for p in self.paths
                ):
                    return "tracked path"
                return None
        if INVENTORY_GLOB.match(token):
            if any(fnmatch.fnmatch(i, token) for i in self.inventory):
                return "inventory ids"
            return None
        # R2365 — the SINGULAR of the arm above, which was missing. A citation
        # of ONE atom is the tighter claim (a glob answers for a family; this
        # answers for exactly one id the store declares), and its absence sent
        # `routing-client` to the substring arm, where it died: the atom is
        # declared in a `Cargo.toml` and every `.rs` mention of it sits in a
        # comment, so the comment-stripped corpus holds the name nowhere.
        #
        # ⛔ POSITIVE-ONLY -- a miss falls THROUGH and does not refuse. That is
        # the whole of the arm's precision, and it is measured rather than
        # assumed: of the seven bare-id-shaped REASON tokens this tree carries,
        # `quic-datagram` and `not-a-file` are NOT inventory ids and resolve
        # elsewhere (crates source / sibling row). A terminal arm would swallow
        # both and turn two live resolutions into two budget lines.
        #
        # Not an escape hatch, for the same reason the glob arm is not: the
        # oracle is the store's own `inventory_entries` KEYS, a derived set no
        # author can widen from here. A mistyped atom name resolves nowhere.
        if token in self.inventory:
            return "inventory ids"
        # An expression may contain SPACES (`#[must_use] Discarded` does), so a
        # space is tolerated -- but it cannot be the only punctuation, or
        # `west build`, two bare words of a shell command, would be read as an
        # expression. MEASURED: excluding the space outright dropped three TRUE
        # expressions with it, and requiring one non-space mark keeps all of
        # them while still refusing the shell.
        punctuation = {c for c in token if not (c.isalnum() or c == "_")}
        marks = punctuation - {" "}
        if marks and punctuation <= EXPRESSION_PUNCT | {" "}:
            return "one crates file" if self.expression_holds(token) else None
        needle = token.split("::")[-1]
        haystack = self.whole if " " in token else self.code
        return "crates source" if needle in haystack else None


# --------------------------------------------------------------------------
# the classifier -- three derivations, in the order they must run
# --------------------------------------------------------------------------


def _loads(node: ast.AST, pool: set[str]) -> set[str]:
    return {
        s.id
        for s in ast.walk(node)
        if isinstance(s, ast.Name) and s.id in pool and isinstance(s.ctx, ast.Load)
    }


def selftest_closure(tree: ast.Module) -> set[str]:
    """Functions reachable from the `--selftest` BRANCH, by call graph.

    Seeded from the branch and not from a name: a function called `selftest`
    that nothing dispatches to is not a selftest, and one called `_probe` that
    the branch calls is.

    The branch is a statement (`if args.selftest: selftest()`) or an
    expression (`return selftest() if args.selftest else check()`); both
    dispatch the same way, so both seed. Only the TRUE arm seeds: the other
    arm of the expression is the production path.
    """
    funcs = {n.name: n for n in tree.body if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef))}
    seeds: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.If) and "selftest" in ast.dump(node.test):
            for stmt in node.body:
                seeds |= _loads(stmt, set(funcs))
        elif isinstance(node, ast.IfExp) and "selftest" in ast.dump(node.test):
            seeds |= _loads(node.body, set(funcs))
    closure = set(seeds)
    stack = list(seeds)
    while stack:
        name = stack.pop()
        if name not in funcs:
            continue
        for called in _loads(funcs[name], set(funcs)):
            if called not in closure:
                closure.add(called)
                stack.append(called)
    return closure


def _composed_names(value: ast.AST, pool: set[str]) -> set[str]:
    """Module names used to BUILD a string: `+`, `%`, an f-string, format, join.

    R2215 — deliberately narrower than "appears anywhere in the initialiser".
    A pattern assembled out of a fragment is composing it; a pattern that
    SUBSCRIPTS or CALLS a table is merely reading one, and treating that as
    composition would let an ordinary reason table be re-classified REGEX and
    stop having its claims checked. That is a false pass, and it is the one
    direction this classifier must not fail in.

    MEASURED: over the tree the round it was written, the narrow rule and the
    wide one give the SAME answer -- four regex tables become five, and the
    fifth is `expired_blocker_lint.py`'s `IDENT`. So the narrowness costs
    nothing today and is what keeps the arm's scope from drifting.
    """
    out: set[str] = set()
    for node in ast.walk(value):
        if isinstance(node, ast.BinOp) and isinstance(node.op, (ast.Add, ast.Mod)):
            out |= _loads(node, pool)
        elif isinstance(node, ast.JoinedStr):
            out |= _loads(node, pool)
        elif (
            isinstance(node, ast.Call)
            and isinstance(node.func, ast.Attribute)
            and node.func.attr in {"format", "join"}
        ):
            out |= _loads(node, pool)
    return out


def _iteration_binds(tree: ast.Module, pool: set[str]) -> dict[str, set[str]]:
    """Local name -> the module tables it iterates over.

    `[re.compile(p) for p in ABSENCE_PATTERNS]` compiles a table without ever
    naming it at the call, so a check that reads only `re.*`'s argument sees a
    LOCAL and stops. The binding is what carries it back to the table.
    """
    binds: dict[str, set[str]] = {}
    for node in ast.walk(tree):
        target = iterable = None
        if isinstance(node, ast.comprehension):
            target, iterable = node.target, node.iter
        elif isinstance(node, (ast.For, ast.AsyncFor)):
            target, iterable = node.target, node.iter
        if isinstance(target, ast.Name) and iterable is not None:
            binds.setdefault(target.id, set()).update(_loads(iterable, pool))
    return binds


def _regex_tables(tree: ast.Module, assigns: dict[str, ast.Assign]) -> set[str]:
    """Every module table that IS a regular expression, by dataflow.

    Three seeds and one closure. A table is a pattern when its own initialiser
    calls `re`, when `re`'s pattern argument names it, or when that argument
    names a LOCAL that iterates over it -- and then, transitively, so is every
    fragment COMPOSED into a pattern.

    R2215 — the closure is the half that was missing, and item 566's budget
    named the cost: `expired_blocker_lint.py`'s `IDENT` is a fragment
    concatenated into `ABSENCE_PATTERNS`, which a comprehension compiles. Two
    hops, neither of them visible to a check that reads only the call.
    """
    pool = set(assigns)
    seeds: set[str] = set()
    for name, node in assigns.items():
        if any(_is_re_call(sub) for sub in ast.walk(node.value)):
            seeds.add(name)
    binds = _iteration_binds(tree, pool)
    for node in ast.walk(tree):
        if not (_is_re_call(node) and node.args):
            continue
        argument = node.args[0]
        # The argument IS the table, or COMPOSES it. Not "mentions it": R2215's
        # own selftest control caught this seed reading `re.compile(REASONS[k])`
        # as proof that `REASONS` is a pattern, which would have exempted an
        # ordinary reason table from ever having its claims checked.
        if isinstance(argument, ast.Name) and argument.id in pool:
            seeds.add(argument.id)
        seeds |= _composed_names(argument, pool)
        for sub in ast.walk(argument):
            if isinstance(sub, ast.Name) and sub.id in binds:
                seeds |= binds[sub.id]
    out = set(seeds)
    stack = list(seeds)
    while stack:
        name = stack.pop()
        node = assigns.get(name)
        if node is None:
            continue
        for fragment in _composed_names(node.value, pool):
            if fragment not in out:
                out.add(fragment)
                stack.append(fragment)
    return out


def _is_re_call(node: ast.AST) -> bool:
    return (
        isinstance(node, ast.Call)
        and isinstance(node.func, ast.Attribute)
        and node.func.attr in RE_FUNCS
        and isinstance(node.func.value, ast.Name)
        and node.func.value.id == "re"
    )


def _reader_functions(tree: ast.Module, name: str, seen: set[str] | None = None) -> set[str]:
    """Top-level functions reaching `name`, THROUGH module-level composition."""
    seen = seen or set()
    if name in seen:
        return set()
    seen.add(name)
    funcs: set[str] = set()
    tables: set[str] = set()
    for top in tree.body:
        if isinstance(top, (ast.FunctionDef, ast.AsyncFunctionDef)):
            if _loads(top, {name}):
                funcs.add(top.name)
        elif isinstance(top, ast.Assign) and _loads(top.value, {name}):
            for target in top.targets:
                if isinstance(target, ast.Name):
                    tables.add(target.id)
    for table in tables:
        funcs |= _reader_functions(tree, table, seen)
    return funcs


def sibling_keys(tree: ast.Module) -> frozenset[str]:
    """Every string that is a KEY or a member of some UPPERCASE table here."""
    keys: set[str] = set()
    for node in tree.body:
        if not isinstance(node, ast.Assign):
            continue
        if not any(isinstance(t, ast.Name) and t.id.isupper() for t in node.targets):
            continue
        for sub in ast.walk(node.value):
            if isinstance(sub, ast.Dict):
                keys |= {
                    k.value for k in sub.keys if isinstance(k, ast.Constant) and isinstance(k.value, str)
                }
            elif isinstance(sub, (ast.Set, ast.List, ast.Tuple)):
                keys |= {
                    e.value for e in sub.elts if isinstance(e, ast.Constant) and isinstance(e.value, str)
                }
    return frozenset(keys)


# Reads a string constant `name` of the sibling module `module` under scripts/lib, or None.
Sibling = Callable[[str, str], "str | None"]


def no_sibling(_module: str, _name: str) -> str | None:
    return None


def module_strings(tree: ast.Module) -> dict[str, str]:
    """The names this module binds, at its top level, to one string literal."""
    out: dict[str, str] = {}
    for node in tree.body:
        if (
            isinstance(node, ast.Assign)
            and len(node.targets) == 1
            and isinstance(node.targets[0], ast.Name)
            and isinstance(node.value, ast.Constant)
            and isinstance(node.value.value, str)
        ):
            out[node.targets[0].id] = node.value.value
    return out


def module_imports(tree: ast.Module) -> dict[str, tuple[str, str | None]]:
    """Name -> (module, name) for each top-level import of a one-segment module.

    `import m [as a]` binds `a` to (m, None), whose attributes are m's names;
    `from m import n [as a]` binds `a` to (m, n). That is the shape a sibling
    under scripts/lib is imported in; a dotted or relative import names no
    sibling.
    """
    out: dict[str, tuple[str, str | None]] = {}
    for node in tree.body:
        if isinstance(node, ast.Import):
            for alias in node.names:
                if "." not in alias.name:
                    out[alias.asname or alias.name] = (alias.name, None)
        elif (
            isinstance(node, ast.ImportFrom)
            and node.level == 0
            and node.module
            and "." not in node.module
        ):
            for alias in node.names:
                if alias.name != "*":
                    out[alias.asname or alias.name] = (node.module, alias.name)
    return out


def _dotted(node: ast.AST) -> str:
    if isinstance(node, ast.Name):
        return node.id
    if isinstance(node, ast.Attribute):
        return f"{_dotted(node.value)}.{node.attr}"
    return "value"


def string_texts(tree: ast.Module, value: ast.AST, sibling: Sibling = no_sibling) -> list[str]:
    """The texts of the string literals under `value`, an f-string read WHOLE.

    Adjacent literals with one f-string among them are ONE `JoinedStr`, so
    reading its constant parts one by one splits a backticked citation at the
    formatted value and pairs each half's backtick with the wrong one: the
    sentence between two citations becomes a token. Read whole, a formatted
    value that names a string constant of this module or of a sibling it
    imports stands as that string, so the citation it builds is checked like
    a written one. Any other value (a call, a conversion, a format spec) stands
    as `<unread NAME>`, which no arm resolves: a citation the gate cannot
    read is refused, never passed.
    """
    own = module_strings(tree)
    imports = module_imports(tree)

    def read(node: ast.AST) -> str | None:
        if isinstance(node, ast.Name):
            if node.id in own:
                return own[node.id]
            bound = imports.get(node.id)
            if bound is not None and bound[1] is not None:
                return sibling(bound[0], bound[1])
        elif isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name):
            bound = imports.get(node.value.id)
            if bound is not None and bound[1] is None:
                return sibling(bound[0], node.attr)
        return None

    def formatted(part: ast.AST) -> str:
        if isinstance(part, ast.Constant) and isinstance(part.value, str):
            return part.value
        if isinstance(part, ast.FormattedValue) and part.conversion == -1 and part.format_spec is None:
            text = read(part.value)
            if text is not None:
                return text
        inner = part.value if isinstance(part, ast.FormattedValue) else part
        return f"<unread {_dotted(inner)}>"

    walked = list(ast.walk(value))
    parts = {id(p) for n in walked if isinstance(n, ast.JoinedStr) for p in n.values}
    specs = {
        id(n.format_spec)
        for n in walked
        if isinstance(n, ast.FormattedValue) and n.format_spec is not None
    }
    texts: list[str] = []
    for sub in walked:
        if isinstance(sub, ast.JoinedStr) and id(sub) not in specs:
            texts.append("".join(formatted(p) for p in sub.values))
        elif isinstance(sub, ast.Constant) and isinstance(sub.value, str) and id(sub) not in parts:
            texts.append(sub.value)
    return texts


def claimed_tokens(text: str) -> list[str]:
    """The backticked tokens of `text` that are this gate's to resolve.

    An upstream citation the anchor gate grades against the pin (a span of
    `anchor_gate.resolved_spans`) is that gate's claim, both halves of it: the
    path is not a file of this tree and the needle is upstream's text, so no arm
    here could answer either, and the gate that can already does.
    """
    spans = anchor_gate.resolved_spans(text)
    return [
        m.group(1)
        for m in re.finditer(r"`([^`]+)`", text)
        if not any(a <= m.start(1) and m.end(1) <= b for a, b in spans)
    ]


def classify(
    tree: ast.Module, sibling: Sibling = no_sibling
) -> dict[str, tuple[str, list[str]]]:
    """Table name -> (class, backticked tokens), for the tables that carry any."""
    assigns: dict[str, ast.Assign] = {}
    for node in tree.body:
        if isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name) and target.id.isupper():
                    assigns[target.id] = node
    regexy = _regex_tables(tree, assigns)
    closure = selftest_closure(tree)
    out: dict[str, tuple[str, list[str]]] = {}
    for name, node in assigns.items():
        tokens = [
            token
            for text in string_texts(tree, node.value, sibling)
            for token in claimed_tokens(text)
        ]
        if not tokens:
            continue
        if name in regexy:
            out[name] = ("REGEX", tokens)
            continue
        readers = _reader_functions(tree, name)
        fixture = bool(readers) and bool(closure) and readers <= closure
        out[name] = ("FIXTURE" if fixture else "REASON", tokens)
    return out


# --------------------------------------------------------------------------


def survey(
    corpus: Corpus, paths: list[str]
) -> tuple[dict[str, int], dict[str, list[str]], int, list[str]]:
    """(class counts, per-file unresolved tokens, tables seen, declarations)."""
    counts = {"REASON": 0, "FIXTURE": 0, "REGEX": 0}
    unresolved: dict[str, list[str]] = {}
    declared: list[str] = []
    tables = 0
    tracked_paths = frozenset(paths)

    def sibling(module: str, name: str) -> str | None:
        path = f"{GATES}/{module}.py"
        if path not in tracked_paths:
            return None
        try:
            tree = ast.parse((ROOT / path).read_text(errors="replace"))
        except (OSError, SyntaxError):
            return None
        return module_strings(tree).get(name)

    for path in paths:
        if not path.startswith(f"{GATES}/") or not path.endswith(".py"):
            continue
        try:
            tree = ast.parse((ROOT / path).read_text(errors="replace"))
        except (OSError, SyntaxError):
            continue
        siblings = sibling_keys(tree)
        for _name, (kind, tokens) in classify(tree, sibling).items():
            tables += 1
            counts[kind] += len(tokens)
            if kind != "REASON":
                continue
            for token in tokens:
                where = corpus.resolve(token, siblings)
                if where is None:
                    unresolved.setdefault(pathlib.Path(path).name, []).append(token)
                elif where == "declared upstream":
                    # NOT counted as resolved: a declaration is its own ledger
                    # line, because nothing here can check what it declares.
                    declared.append(token)
    return counts, unresolved, tables, declared


def run() -> int:
    paths = tracked()
    corpus = Corpus(paths)
    if corpus.files == 0:
        raise Fatal(
            "the corpus holds no crates source, so every identifier claim would "
            "resolve nowhere for the wrong reason."
        )
    counts, unresolved, tables, declared = survey(corpus, paths)
    if sum(counts.values()) == 0:
        raise Fatal(
            "no gate table carries a backticked token at all. The population is "
            "derived from the tables' own backticks; zero of them means this "
            "gate is checking nothing and reporting green."
        )

    print(
        f"gate-reason-claims: {tables} table(s) carrying "
        f"{sum(counts.values())} backticked token(s) -- "
        f"{counts['REASON']} REASON, {counts['FIXTURE']} FIXTURE, "
        f"{counts['REGEX']} REGEX; corpus is {corpus.files} crates file(s), "
        f"scripts/** deliberately absent"
    )

    findings: list[str] = []
    if len(declared) != DECLARED_UPSTREAM:
        verb = "ADDED" if len(declared) > DECLARED_UPSTREAM else "REMOVED"
        findings.append(
            f"{len(declared)} citation(s) declare an upstream, pinned at "
            f"{DECLARED_UPSTREAM} -- this change {verb} one "
            f"({sorted(set(declared))[:4]}). The name is checked against the "
            f"repositories this tree clones and the REMAINDER is checked by "
            f"nothing, so a declaration moves this number rather than buying "
            f"silence: move the pin and say which citation it is."
        )
    for name, missing in sorted(unresolved.items()):
        budget = BUDGET.get(name, 0)
        if len(missing) > budget:
            findings.append(
                f"{name}: {len(missing)} unresolved citation(s), budget {budget} "
                f"-- {sorted(set(missing))[:4]}. A count above budget is a "
                f"citation this change ADDED: fix the citation, never the budget."
            )
    for name, budget in sorted(BUDGET.items()):
        actual = len(unresolved.get(name, []))
        if actual < budget:
            findings.append(
                f"{name}: {actual} unresolved citation(s) against a budget of "
                f"{budget} -- the change REPAIRED one, so lower the budget to "
                f"{actual} in this same commit or the ratchet stops turning."
            )

    if findings:
        print("gate-reason-claims: FAIL", file=sys.stderr)
        for finding in findings:
            print(f"  - {finding}", file=sys.stderr)
        return 1
    spent = sum(len(v) for v in unresolved.values())
    print(
        f"  budget: {spent} citation(s) resolve nowhere, across "
        f"{len(unresolved)} file(s), exactly as pinned"
    )
    print(
        f"  declared upstream: {len(declared)} citation(s) name a repository "
        f"this tree clones ({len(corpus.upstreams)} known), exactly as pinned; "
        f"what follows the colon is checked by nothing and says so"
    )
    return 0


# --------------------------------------------------------------------------
# selftest -- every derivation driven by a fixture that must move it
# --------------------------------------------------------------------------


def fail(message: str) -> int:
    print(f"gate-reason-claims: SELFTEST FAIL -- {message}", file=sys.stderr)
    return 1


def _classes(source: str) -> dict[str, str]:
    return {name: kind for name, (kind, _t) in classify(ast.parse(source)).items()}


def selftest() -> int:
    # A regex whose ONLY reader sits inside the selftest closure. The reader
    # test would call it a fixture; the shape test must win, and this is the
    # shape `REASON_BACKTICK` really has in the tree.
    regex_in_selftest = (
        "import re\n"
        "PAT = r'`([^`]+)`'\n"
        "def helper(s):\n"
        "    return re.findall(PAT, s)\n"
        "def selftest():\n"
        "    return helper('x')\n"
        "if args.selftest:\n"
        "    selftest()\n"
    )
    got = _classes(regex_in_selftest)
    if got.get("PAT") != "REGEX":
        return fail(f"a regex read only from the selftest was classed {got.get('PAT')!r}")

    # R2215 — the two hops the REGEX arm has to follow. A fragment is
    # CONCATENATED into a table, and a comprehension hands that table to
    # `re.compile`, so neither the fragment nor the table is ever named at the
    # call. This is `expired_blocker_lint.py`'s real shape.
    two_hops = (
        "import re\n"
        "FRAG = r'`(z_[a-z]*)`'\n"
        # The table carries a backtick of its OWN as well, so both it and the
        # fragment are in the population and both verdicts are asserted.
        "PATTERNS = [FRAG + r' is not declared', r'no `exported` ' + FRAG]\n"
        "def main():\n"
        "    return [re.compile(p) for p in PATTERNS]\n"
    )
    got = _classes(two_hops)
    if got.get("FRAG") != "REGEX":
        return fail(f"a fragment concatenated into a compiled table was {got.get('FRAG')!r}")
    if got.get("PATTERNS") != "REGEX":
        return fail(f"a table a comprehension compiles was {got.get('PATTERNS')!r}")

    # The NARROWNESS control: a pattern that merely READS a table is not
    # composing one, and the table must keep having its claims checked.
    subscripted = (
        "import re\n"
        "REASONS = {'k': 'cites `something`'}\n"
        "PAT = re.compile(REASONS['k'])\n"
        "def main():\n"
        "    return PAT\n"
    )
    got = _classes(subscripted)
    if got.get("REASONS") == "REGEX":
        return fail("a table a pattern SUBSCRIPTS was exempted as a regex")

    # A fixture assembled into ANOTHER fixture at module level: the direct
    # reader is `<module>`, and only following the chain reaches the closure.
    chained = (
        "SRC = 'a `first` token'\n"
        "FILES = {'src': SRC}\n"
        "def _selftest():\n"
        "    return FILES\n"
        "if args.selftest:\n"
        "    _selftest()\n"
    )
    got = _classes(chained)
    if got.get("SRC") != "FIXTURE":
        return fail(f"a fixture composed into another was classed {got.get('SRC')!r}")

    # The same fixture dispatched by a conditional EXPRESSION, the shape
    # `unguarded_test_filter_lint.py` has: its true arm is the selftest branch,
    # and its other arm is production and seeds nothing.
    as_expression = (
        "SRC = 'a `first` token'\n"
        "def _selftest():\n"
        "    return SRC\n"
        "def check():\n"
        "    return 0\n"
        "def main():\n"
        "    return _selftest() if args.selftest else check()\n"
    )
    got = _classes(as_expression)
    if got.get("SRC") != "FIXTURE":
        return fail(f"a fixture behind a conditional-expression dispatch was {got.get('SRC')!r}")
    got = _classes(as_expression.replace("return 0", "return SRC"))
    if got.get("SRC") != "REASON":
        return fail(f"a table the expression's production arm reads was {got.get('SRC')!r}")

    # The same table, read by production code as well: it stops being a fixture
    # the moment anything outside the closure reads it.
    escaped = chained.replace("def _selftest():", "def main():\n    return FILES\ndef _selftest():")
    got = _classes(escaped)
    if got.get("SRC") != "REASON":
        return fail(f"a table read outside the closure was classed {got.get('SRC')!r}")

    # No selftest in the module at all: the fixture class is empty by
    # construction, and a table must not be granted it by default.
    plain = "TABLE = {'k': 'cites `something`'}\ndef main():\n    return TABLE\n"
    got = _classes(plain)
    if got.get("TABLE") != "REASON":
        return fail(f"a table in a module with no selftest was classed {got.get('TABLE')!r}")

    # An upstream citation the anchor gate grades is that gate's claim: neither
    # half of `path` @ `needle` is a token here. The fixture's path is split
    # in this source so that the line is not itself a citation.
    anchored = (
        "TABLE = {'k': 'cites `zenoh/src/api/' 'session.rs` @ `fn x()` and `something`'}\n"
        "def main():\n    return TABLE\n"
    )
    if classify(ast.parse(anchored)).get("TABLE") != ("REASON", ["something"]):
        return fail("the halves of an anchored upstream citation were read as tokens of this gate")

    # An f-string among adjacent literals is ONE string: read part by part, the
    # citation it formats splits at the value and the sentence after it is
    # paired into a token. Read whole, a module constant stands as its text.
    formatted = (
        "PATH = 'crates/x.rs'\n"
        "TABLE = {'k': 'reads ' f'`{PATH}` -- and then ' 'cites `after`'}\n"
        "def main():\n    return TABLE\n"
    )
    got_tokens = classify(ast.parse(formatted)).get("TABLE")
    if got_tokens != ("REASON", ["crates/x.rs", "after"]):
        return fail(f"an f-string citation of a module constant was read as {got_tokens!r}")

    # The constant of a SIBLING the module imports, in both import shapes.
    def sib(module: str, name: str) -> str | None:
        return "crates/y.rs" if (module, name) == ("sib", "P") else None

    for imported in ("import sib\nV = f'`{sib.P}`'\n", "from sib import P\nV = f'`{P}`'\n"):
        got_tokens = classify(ast.parse(imported + "def main():\n    return V\n"), sib).get("V")
        if got_tokens != ("REASON", ["crates/y.rs"]):
            return fail(f"a sibling's constant in an f-string was read as {got_tokens!r}")

    # A value the gate cannot read stands as a placeholder, never as nothing:
    # the citation is still counted, and still has to resolve.
    unread = "T = {'k': f'`{make()}` and `{sib.P!r}`'}\ndef main():\n    return T\n"
    got_tokens = classify(ast.parse(unread)).get("T")
    if got_tokens != ("REASON", ["<unread value>", "<unread sib.P>"]):
        return fail(f"an unread f-string value was read as {got_tokens!r}")

    # `.split` is a str method too, and `re.sub(P, '', SUBJECT)` passes its
    # subject as argument TWO. Neither makes a table a pattern.
    not_a_pattern = (
        "import re\n"
        "SUBJ = 'a `token` here'\n"
        "def main():\n"
        "    return re.sub(r'x', '', SUBJ) + SUBJ.split(',')[0]\n"
    )
    got = _classes(not_a_pattern)
    if got.get("SUBJ") != "REASON":
        return fail(f"a regex SUBJECT was classed {got.get('SUBJ')!r}")

    # The corpus control, which is the whole reason `scripts/**` is out: an
    # invented token must resolve NOWHERE, and a real one must resolve.
    corpus = Corpus(tracked())
    if corpus.resolve("ZzQqInventedTokenXx", frozenset()) is not None:
        return fail("an invented token resolved; the corpus answers anything")
    if corpus.resolve("crates/wz-capture/src/agg.rs", frozenset()) != "tracked path":
        return fail("a real tracked path did not resolve as one")
    if corpus.resolve("a sibling", frozenset({"a sibling"})) != "sibling row":
        return fail("a sibling row key did not resolve as one")
    if corpus.resolve("deploy/*.nosuchext", frozenset()) is not None:
        return fail("a glob matching nothing resolved")
    if corpus.resolve("<unread sib.P>", frozenset()) is not None:
        return fail("the placeholder of an unread f-string value resolved")

    # R2214 — the inventory-glob arm, both directions and its SHAPE.
    if corpus.resolve("platform-*", frozenset()) != "inventory ids":
        return fail("a glob over real inventory ids did not resolve as one")
    if corpus.resolve("zzqq-nosuch-*", frozenset()) is not None:
        return fail("an inventory glob matching NOTHING resolved; the arm passes anything")
    # The three tokens a looser shape swallowed. None of them is a claim about
    # the inventory, and each must reach the arm that owns it instead.
    for other in ("#[must_use] Discarded", "*lost +=", r"((?:z|ze|zc|zp)_[A-Za-z0-9_]*\*?)"):
        if INVENTORY_GLOB.match(other):
            return fail(f"{other!r} was claimed by the inventory-glob shape")

    # R2365 — the SINGULAR inventory arm. Its hits matter less than the two
    # things it must not do, so both directions are driven here.
    if corpus.resolve("routing-client", frozenset()) != "inventory ids":
        return fail("a bare id the store declares did not resolve as one")
    if corpus.resolve("zzqq-nosuch-atom", frozenset()) is not None:
        return fail("a bare id the store does NOT declare resolved; the arm passes anything")
    # ⛔ THE FALL-THROUGH CONTROL, and it is the one that makes the arm safe to
    # add. A bare-id SHAPE the inventory does not hold must keep reaching the
    # arm that owns it -- `quic-datagram` is a fragment of a feature name and
    # lives in crates source. An arm that refused on a miss would convert it
    # from a resolution into a budget line, which is the failure direction this
    # gate's header says must never look like progress.
    if corpus.resolve("quic-datagram", frozenset()) != "crates source":
        return fail("a bare-id-SHAPED non-atom stopped reaching the crates-source arm")

    # R2216 — the EXPRESSION arm, and its shape controls matter more than its
    # hits. It must resolve a real expression, refuse an invented one, and
    # above all leave the upstream citations alone: decomposing those would
    # resolve `network/request.rs` on `network` + `request` + `rs`, every one
    # of which lives here, and item 567 has judged them uncheckable.
    for real in (
        "QoSType::{D_FLAG, F_FLAG}",
        "#[must_use] Discarded",
        "OpenSyn { user, hmac }",
        ".transmute()",
    ):
        if corpus.resolve(real, frozenset()) != "one crates file":
            return fail(f"the real expression {real!r} did not resolve")
    for invented in ("QoSType::{D_FLAG, ZZ_NOPE}", ".zzqqmute()", "ZzQqInvented { user }"):
        if corpus.resolve(invented, frozenset()) is not None:
            return fail(f"the invented expression {invented!r} resolved")
    # A token of only ONE-CHARACTER identifiers carries no evidence: any corpus
    # holds every single letter. Measured -- `n.x()` co-occurs in 93 files.
    if corpus.resolve("n.x()", frozenset()) is not None:
        return fail("an expression of single-letter identifiers resolved")
    # THE SHAPE CONTROLS. A slash or a hyphen makes it somebody else's token,
    # and two bare words are a shell command.
    for outside in (
        "network/request.rs",
        "zenoh-transport",
        "unicast/establishment/ext/shm.rs",
        "west build",
    ):
        marks = {c for c in outside if not (c.isalnum() or c == "_")} - {" "}
        if marks and marks <= EXPRESSION_PUNCT:
            return fail(f"{outside!r} was claimed by the expression shape")

    # R2217 — the UPSTREAM DECLARATION arm. It judges the NAME and nothing
    # else, so the controls are about what it refuses.
    if corpus.resolve("zenoh:network/request.rs", frozenset()) != "declared upstream":
        return fail("a citation declaring a cloned repository was not accepted")
    if corpus.resolve("zenohh:x", frozenset()) is not None:
        return fail("a citation declaring an UNKNOWN repository was accepted")
    # `::` is Rust, not a declaration, and the arm runs first -- so if it
    # claimed these the arms that own them would never see them.
    for rust in ("link::decapsulate", "QoSType::{D_FLAG, F_FLAG}"):
        if UPSTREAM_CITATION.match(rust):
            return fail(f"{rust!r} was claimed by the declaration shape")

    # ⚠ THE LINE-CONTINUATION CONTROL, and it is the one this round needed. A
    # scan that reads `git clone` a line at a time finds the clone and not what
    # it clones: `build-zenohd.sh` puts the URL on the continuation line, and
    # the round's first probe concluded from that that zenoh was absent.
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        holder = pathlib.Path(tmp) / "scripts"
        holder.mkdir()
        (holder / "provision.sh").write_text(
            'git clone --depth 1 --branch "$V" \\\n'
            "    https://github.com/example-org/example-repo \"$DEST\"\n"
        )
        saved = globals()["ROOT"]
        try:
            globals()["ROOT"] = pathlib.Path(tmp)
            names = upstream_names(["scripts/provision.sh"])
        finally:
            globals()["ROOT"] = saved
    if "example-repo" not in names:
        return fail("a clone whose URL sits on the continuation line was missed")
    if not corpus.upstreams or "zenoh" not in corpus.upstreams:
        return fail(f"the tree's own upstream set is wrong: {sorted(corpus.upstreams)}")

    print("gate-reason-claims: selftest OK (34 derivations driven)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="every backticked token in a gate's own tables must exist"
    )
    parser.add_argument("--selftest", action="store_true", help="drive each derivation")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    try:
        return run()
    except Fatal as exc:
        print(f"gate-reason-claims: FAIL -- {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    raise SystemExit(main())
