#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2241 (no register item) -- the resolver of the pinned zenoh checkout and the
citation forms, kept for the modules that import them. This file is NOT the gate.

The upstream citation anchor gate is the wz-verify port of this module
(`tools/wz-verify`), and every hook and lane runs it as
`bash scripts/wz-verify.sh upstream_citation_anchor_gate`; the store reason
citation gate is ported and run the same way. The rule, the buckets, the
ratchets, their budgets and the selftest are the port's and nowhere else: one
budget authority. The citation is `no register item` because the item the gate
answers, unregistered open-debt 581, lives in the agent-memory register, which
has no store `debt-` id for `gate_provenance_lint.py` to resolve.

The file stays only until its importers are ported, and holds only what they use:

    upstream_root, checkout_at_pin   the one resolver of the pinned checkout:
                                     ap_matrix, family_notice_gate,
                                     rust_api_surface, token_plane_parity_gate,
                                     upstream_link_axis_gate,
                                     upstream_reads_the_surface
    UPSTREAM_ROOTS, resolved_spans   depth_axis_census, gate_reason_claims
    ANCHOR_CITE, PICO_ANCHOR_CITE,   wz_config
    PICO_ROOT
    ZENOH_C_ANCHOR_CITE,             the port's zenoh-c form, for a reader that grades
    ZENOH_C_ROOT                     the form of a zenoh-c citation it does not resolve

`resolved_spans` reads `RESOLVED_FORMS`, so its minimal closure stays with it:
the seven forms that tuple names (`GONE_CITE`, `ABSENT_CITE`, `ANCHOR_CITE`,
`LINE_CITE`, `BARE_CITE`, `ROOTLESS_LINE_CITE`, `ROOTLESS_BARE_CITE`) and the
pieces they are built of (`_PATH`, `_LEADER`, `ROOTLESS_SEGMENTS`,
`_ROOTLESS_PATH`). Nothing here scans, counts or judges.

The forms are a second copy of the port's grammar, and that is the residue this
file carries until its importers are ported: a form, a root or a segment changed
in the port is changed here in the same commit, or a reader of a sentence and
the gate that grades it disagree about what it cites.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "lib"))

#: The pin's top-level directories, as the gate knows them: a citation is
#: root-anchored when it starts with one. A tuple read directly, never recovered
#: from a pattern, because a hyphenated root would split there.
UPSTREAM_ROOTS = (
    "io",
    "commons",
    "zenoh",
    "plugins",
    "zenoh-ext",
    "zenohd",
    "examples",
)
#: An upstream zenoh source path. The lookbehind of each form below keeps it
#: from matching from the middle of a longer path.
_PATH = rf"(?:{'|'.join(UPSTREAM_ROOTS)})/[\w/.-]+\.rs"
LINE_CITE = re.compile(rf"(?<![\w/.-])({_PATH}):(\d+)")
#: The anchor's two halves may sit on different comment lines, so the
#: separator crosses at most one comment leader on each side of the `@`.
_LEADER = r"(?:\s*(?://[/!]?|#!?|\*)?\s*)"
ANCHOR_CITE = re.compile(
    rf"`({_PATH})`{_LEADER}@{_LEADER}`([^`\n]{{1,200}})`"
)
BARE_CITE = re.compile(rf"(?<![\w/.-])({_PATH})(?!:\d)")
#: A path named because it is gone upstream; its path is declared by the
#: marker, so it needs no root.
GONE_CITE = re.compile(
    r"`((?:[\w.-]+/)+[\w.-]+\.rs)`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*REMOVED\b"
)
#: A module that survives upstream while the needle in it does not.
ABSENT_CITE = re.compile(
    rf"`({_PATH})`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*ABSENT\s*`([^`\n]{{1,200}})`"
)

#: The first segments that spell an upstream path without its root, which the
#: gate grades.
ROOTLESS_SEGMENTS = ("hat", "api", "shm")
_ROOTLESS_PATH = rf"(?:{'|'.join(ROOTLESS_SEGMENTS)})/[\w/.-]+\.rs"
ROOTLESS_LINE_CITE = re.compile(rf"(?<![\w/.-])({_ROOTLESS_PATH}):(\d+)")
ROOTLESS_BARE_CITE = re.compile(rf"(?<![\w/.-])({_ROOTLESS_PATH})(?!:\d)")

#: Every form whose occurrence the gate looks up in the pinned checkout.
RESOLVED_FORMS = (
    GONE_CITE,
    ABSENT_CITE,
    ANCHOR_CITE,
    LINE_CITE,
    BARE_CITE,
    ROOTLESS_LINE_CITE,
    ROOTLESS_BARE_CITE,
)


def resolved_spans(text: str) -> list[tuple[int, int]]:
    """The spans of `text` that the gate's resolving arm grades against the pin.

    For a reader that finds a path in prose and has to say whether an oracle
    judges it: a path inside one of these spans is an upstream claim the gate
    resolves, and one outside all of them is a path no resolver reads. The
    answer comes from the grammar itself, not from a second list of roots and
    segments, so the two readers of one sentence do not disagree.
    """
    return sorted(m.span() for form in RESOLVED_FORMS for m in form.finditer(text))


#: zenoh-pico, cited by its in-tree submodule path: its own forms, since both
#: halves of `_PATH` (the roots and the extension) are zenoh-Rust's. The trailing
#: guard refuses a longer extension, so the configure template is never read as
#: the header it generates.
PICO_ROOT = "vendor/zenoh-pico"
_PICO_PATH = rf"{re.escape(PICO_ROOT)}/[\w/.-]+\.(?:c|h|h\.in)(?![\w-]|\.\w)"
PICO_ANCHOR_CITE = re.compile(
    rf"`({_PICO_PATH})`{_LEADER}@{_LEADER}`([^`\n]{{1,200}})`"
)

#: zenoh-c, cited by its repository's name: an anchor whose path starts `zenoh-c/` claims the
#: file of that path in zenoh-c's checkout at the version `scripts/zenoh-c-oracle.pin` states,
#: which the port resolves. Anchored only: a line or a bare zenoh-c path is in no bucket.
ZENOH_C_ROOT = "zenoh-c"
_ZENOH_C_PATH = rf"{re.escape(ZENOH_C_ROOT)}/[\w/.-]+\.(?:rs|h|c|in|toml|txt|cmake)"
ZENOH_C_ANCHOR_CITE = re.compile(
    rf"`({_ZENOH_C_PATH})`{_LEADER}@{_LEADER}`([^`\n]{{1,200}})`"
)


def upstream_root() -> pathlib.Path | None:
    """The pinned zenoh checkout, DERIVED through the discovery this tree
    already has rather than a second one of our own.

    `upstream_feature_census.upstream_anchors()` is the chain
    `build-zenohd.sh` mirrors -- an explicit `ZENOHD_SRC`, then the metadata
    beside the provisioned oracle, then the shallow clone, then the cargo git
    checkout, then the registry. Two derivations could disagree about WHICH
    upstream the tree means, and that disagreement is exactly what open debt
    578 was opened for.

    ⚠ THE VERSION IS CHECKED, and it is not optional. `upstream_anchors()`
    globs `~/.cargo/git/checkouts/zenoh-*/*/zenoh/Cargo.toml` and returns them
    SORTED, so a machine that still holds the previous pin's checkout offers it
    first -- measured here: the first draft of this gate resolved every citation
    against `49c8a53` (1.5.0) while the tree pins `c479f0c` (1.10.0), and
    reported a completely different finding set with no sign anything was
    wrong. A checkout whose manifest does not declare the pinned version is
    skipped, and running out of candidates is a FAIL rather than a fallback.
    """
    try:
        import upstream_feature_census as ufc
    except ImportError:
        return None
    want = ufc.UPSTREAM_VERSION
    for kind, path in ufc.upstream_anchors():
        if kind != "manifest" or not path.is_file():
            continue
        # `<root>/zenoh/Cargo.toml` -> `<root>`
        root = path.parent.parent
        if not (root / "commons" / "zenoh-protocol" / "src" / "lib.rs").is_file():
            continue
        if checkout_at_pin(root, want):
            return root
    return None


def checkout_at_pin(root: pathlib.Path, want: str | None = None) -> bool:
    """Whether a zenoh checkout declares the pinned version (`want`, by default
    `UPSTREAM_VERSION`), read the way `upstream_root` reads it: the `zenoh`
    crate's manifest, else the workspace manifest it inherits from.

    The one answer for every reader that keeps a checkout of its own (open-debt
    item 718): a hand-kept root that came before the version-keyed ones in a
    resolver's order won whatever release it held. A root whose version cannot
    be read is not at the pin.
    """
    if want is None:
        try:
            import upstream_feature_census as ufc
        except ImportError:
            return False
        want = ufc.UPSTREAM_VERSION
    for manifest in (root / "zenoh" / "Cargo.toml", root / "Cargo.toml"):
        if not manifest.is_file():
            continue
        m = re.search(
            r'^version\s*=\s*"([^"]+)"', manifest.read_text(errors="replace"), re.M
        )
        if m and m.group(1) == want:
            return True
    return False
