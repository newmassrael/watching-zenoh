#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

r"""R2441 (no register item) — pin the replay ABI's SYMBOL SET, its revision,
and its record layout, all three read from the ARTIFACT.

The citation is `no register item` for `debt_plane_census.py`'s reason: the item
this gate answers for -- unregistered open-debt item 693 -- lives in the
agent-memory register outside this repository and has no `debt-` row in the
store. The round is `Round 2441` in the atomic ledger.

## Why this is a second copy of `capi_abi_pin.py`'s idea and not a call into it

That script is written against `wz-capi-dissect`: its symbol prefix, its
version function, its record's fourteen-value layout and its pinned set are all
literals in its own body, and its module doc argues at length that the pin
being a deliberate edit IN THAT FILE is the property that makes it work.
Parameterising it would turn two pins that must each be edited on purpose into
one mechanism with two configurations, and the first time a round widened both
sets it would edit one table. The shared thing here is a technique, not a value,
and this workspace's rule for that is the one `wz-packet-fixtures` states: only
the arithmetic is shared, never the claims.

## What is read, and from where

Nothing is parsed out of source text, because a gate that reads the file its
author just edited is pinning the edit rather than checking it:

  * the SYMBOL SET comes from `nm -D --defined-only` over the release cdylib —
    the thing a consumer links, so a `#[no_mangle]` that LTO removed is absent
    here too;
  * the REVISION comes from LOADING that cdylib and CALLING
    `wz_replay_abi_version()` through ctypes;
  * the LAYOUT comes from calling `wz_replay_emission_layout()` on the same
    loaded library, sized first and read second, so this file never holds a
    copy of the count.

One thing IS read from source text, and it is the exception that proves the
rule: the header's `WZ_REPLAY_ABI_REVISION`. It is not read to be pinned. It is
read to be HELD AGAINST the revision the loaded library reports, because that
agreement is the whole claim the macro makes -- what a build was compiled
against is what it is running against -- and no compiler checks it. The define
is read off its `#define` line and not found anywhere in the file, since the
header names the macro in prose and a prose mention with a number after it
would otherwise answer for the define; `--selftest` holds that case red.

## Both directions fail

`EXPECTED_*` below is the pin. Drift in any of the three reds and names what
moved. That deliberately includes a symbol REMOVAL and a revision that moves
with no symbol change: the second is legitimate — the memory rule may change on
its own — and must still be a deliberate edit here, because a revision that
moves for reasons nobody wrote down is a revision nobody can reason about.
"""

from __future__ import annotations

import ctypes
import pathlib
import re
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import artifact  # noqa: E402  (a sibling: where products are)

# The pinned triple. Edit each half deliberately -- see the module doc.
EXPECTED_VERSION = 1

# Each symbol maps to the revision that first exported it, so a consumer reads
# here what its pinned revision can call (`--history` prints the table) and a
# finding names the revision of the symbol it is about. DERIVED as the dissect
# pin's are: the commit that first wrote a symbol into this file (`git log
# --reverse -S'"<symbol>"' -- scripts/lib/capi_replay_abi_pin.py`) and
# `EXPECTED_VERSION` as that commit left the file. Every symbol here came with
# the file's first commit, at revision 1, and the revision has not moved since
# (`git log -G'^EXPECTED_VERSION' -- scripts/lib/capi_replay_abi_pin.py` names
# that commit alone).
EXPECTED_SYMBOLS: dict[str, int] = {
    "wz_replay_abi_version": 1,
    # The record layout, reported by the artifact so a binding in any language
    # can check its own `sizeof` against it.
    "wz_replay_emission_layout": 1,
    # The cheap door: is this schedule playable at all.
    "wz_replay_schedule_check": 1,
    # The plan half proper -- delays and their sources, and the whole-plan
    # refusal that still shows the plan.
    "wz_replay_plan_delays": 1,
    # The mutation half, answered in the same door for both of its operands.
    "wz_replay_mutate": 1,
}

# `size, align, offset(delay_millis), offset(source), offset(reserved)`.
#
# Pinned as a TUPLE rather than as five names, because the order is part of what
# the door promises: a consumer reads these positionally.
EXPECTED_LAYOUT = (16, 8, 0, 8, 12)

# A product, so it is where the artifact root rule puts it; the header below is
# source and stays relative to the checkout.
CDYLIB = artifact("crates/target/release/libwz_capi_replay.so")
HEADER = pathlib.Path("crates/wz-capi-replay/include/wz_replay.h")


def header_revision(text: str) -> int | None:
    """`WZ_REPLAY_ABI_REVISION` as the C preprocessor would see it, or None.

    Anchored to a `#define` line, for the reason in the module doc: the header
    explains the macro in prose, with the comparison it is for written out, and
    a search for the token would be answered by that prose.
    """
    m = re.search(r"^#define\s+WZ_REPLAY_ABI_REVISION\s+(-?\d+)\s*$", text, re.M)
    return int(m.group(1)) if m else None


def pin_findings(pinned: dict[str, int], pinned_version: int) -> list[str]:
    """What is wrong with the table itself, with no artifact to read: a symbol
    pinned at a revision the pin has not reached, or below the first."""
    findings = []
    for name, since in sorted(pinned.items()):
        if since > pinned_version:
            findings.append(
                f"{name} is pinned since revision {since}, after the pinned "
                f"revision {pinned_version}"
            )
        elif since < 1:
            findings.append(f"{name} is pinned since revision {since}; revisions start at 1")
    return findings


def drift_findings(
    symbols: set[str], version: int, pinned: dict[str, int], pinned_version: int
) -> list[str]:
    """Each symbol the artifact and the pin disagree about, with its revision:
    a lost symbol names the revision that promised it, and a new one the
    revision it has to be pinned at -- the build's when the revision moved, the
    next when it did not, because then the move is what is missing."""
    lines = []
    new_at = version if version > pinned_version else pinned_version + 1
    for name in sorted(set(pinned) - symbols):
        lines.append(
            f"PIN NAMES `{name}` (since revision {pinned[name]}) and the "
            "artifact does not export it"
        )
    for name in sorted(symbols - set(pinned)):
        lines.append(
            f"artifact exports `{name}` and the pin does not name it -- pin it "
            f"as \"{name}\": {new_at}. A new symbol is a new question a consumer "
            "can ask, which is exactly what the revision answers -- move both."
        )
    return lines


def history(pinned: dict[str, int]) -> str:
    """The table a consumer reads: each revision and the symbols it brought."""
    by_revision: dict[int, list[str]] = {}
    for name, since in pinned.items():
        by_revision.setdefault(since, []).append(name)
    return "\n".join(
        f"revision {since}: {', '.join(sorted(by_revision[since]))}"
        for since in sorted(by_revision)
    )


def selftest() -> int:
    """The define is read; a prose mention with a number after it is NOT.

    And the revision arms: a finding names the revision of the symbol it is
    about, an impossible table is refused, and the table this file pins is not.
    """
    cases = [
        ("#define WZ_REPLAY_ABI_REVISION 7\n", 7),
        (" * compare it against WZ_REPLAY_ABI_REVISION 3 before reading\n", None),
        ("/* no revision here */\n", None),
        (" * WZ_REPLAY_ABI_REVISION 4\n#define WZ_REPLAY_ABI_REVISION 9\n", 9),
    ]
    for text, want in cases:
        got = header_revision(text)
        if got != want:
            print(
                f"capi-replay-abi-pin: selftest FAIL -- {text!r} read as {got}, "
                f"expected {want}",
                file=sys.stderr,
            )
            return 1

    pinned = {"wz_replay_a": 1, "wz_replay_b": 3}
    drift_cases = [
        ({"wz_replay_a", "wz_replay_b"}, 3, []),
        ({"wz_replay_a", "wz_replay_b", "wz_replay_c"}, 4, ['"wz_replay_c": 4.']),
        ({"wz_replay_a", "wz_replay_b", "wz_replay_c"}, 3, ['"wz_replay_c": 4.']),
        ({"wz_replay_a"}, 3, ["`wz_replay_b` (since revision 3)"]),
    ]
    for symbols, version, wanted in drift_cases:
        got = drift_findings(symbols, version, pinned, 3)
        if len(got) != len(wanted) or not all(w in g for w, g in zip(wanted, got)):
            print(
                f"capi-replay-abi-pin: selftest FAIL -- symbols {sorted(symbols)} "
                f"at revision {version} gave {got}, expected lines containing {wanted}",
                file=sys.stderr,
            )
            return 1
    for table, version, count in [
        ({"wz_replay_a": 1, "wz_replay_b": 3}, 3, 0),
        ({"wz_replay_a": 1, "wz_replay_b": 4}, 3, 1),
        ({"wz_replay_a": 0}, 3, 1),
    ]:
        if len(pin_findings(table, version)) != count:
            print(
                f"capi-replay-abi-pin: selftest FAIL -- table {table} at revision "
                f"{version} misjudged",
                file=sys.stderr,
            )
            return 1
    if history({"wz_replay_b": 3, "wz_replay_a": 1}) != (
        "revision 1: wz_replay_a\nrevision 3: wz_replay_b"
    ):
        print("capi-replay-abi-pin: selftest FAIL -- the history table", file=sys.stderr)
        return 1
    own = pin_findings(EXPECTED_SYMBOLS, EXPECTED_VERSION)
    if own:
        print(
            "capi-replay-abi-pin: selftest FAIL -- this file's own table:\n  "
            + "\n  ".join(own),
            file=sys.stderr,
        )
        return 1
    print("capi-replay-abi-pin: selftest OK")
    return 0


def exported(cdylib: pathlib.Path) -> set[str]:
    """The `wz_replay_*` symbols the artifact DEFINES, read from itself."""
    out = subprocess.run(
        ["nm", "-D", "--defined-only", str(cdylib)],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return {m.group(1) for m in re.finditer(r"\b(wz_replay_[a-z_0-9]+)$", out, re.M)}


def revision(lib: ctypes.CDLL) -> int:
    """The revision a consumer receives: the loaded library, asked."""
    lib.wz_replay_abi_version.restype = ctypes.c_int
    lib.wz_replay_abi_version.argtypes = []
    return int(lib.wz_replay_abi_version())


def layout(lib: ctypes.CDLL) -> tuple[int, ...]:
    """The record layout the BUILT library reports, sized first then read.

    Two calls on purpose: the door answers its own length when handed a null,
    so this file never holds a copy of the count -- which would be one more
    place the layout is written down, and there being too many of those is the
    whole reason the door exists.
    """
    lib.wz_replay_emission_layout.restype = ctypes.c_size_t
    lib.wz_replay_emission_layout.argtypes = [
        ctypes.POINTER(ctypes.c_size_t),
        ctypes.c_size_t,
    ]
    count = int(lib.wz_replay_emission_layout(None, 0))
    if count == 0:
        return ()
    buf = (ctypes.c_size_t * count)()
    if int(lib.wz_replay_emission_layout(buf, count)) != count:
        return ()
    return tuple(int(v) for v in buf)


def main() -> int:
    if not CDYLIB.is_file():
        # A gate that cannot read its input must not report green. The lane
        # builds this artifact immediately before calling here, so its absence
        # is a lane defect rather than a dev-box condition.
        print(
            f"capi-replay-abi-pin: FAIL -- {CDYLIB} is absent. The lane must "
            "build the release cdylib before this gate runs; a symbol set read "
            "from nothing is not a symbol set.",
            file=sys.stderr,
        )
        return 1

    symbols = exported(CDYLIB)
    if not symbols:
        print(
            f"capi-replay-abi-pin: FAIL -- {CDYLIB} exports ZERO `wz_replay_*` "
            "symbols. An empty population is indistinguishable from total "
            "compliance, so it cannot pass.",
            file=sys.stderr,
        )
        return 1

    lib = ctypes.CDLL(str(CDYLIB))
    version = revision(lib)
    reported = layout(lib)

    # The header half of the pair, held against the loaded library. A missing
    # define is named on its own rather than hidden behind another finding.
    header_text = HEADER.read_text(errors="replace") if HEADER.is_file() else ""
    compiled = header_revision(header_text)

    problems: list[str] = []
    if compiled is None:
        problems.append(
            f"  - {HEADER} defines no WZ_REPLAY_ABI_REVISION. A consumer can then "
            "ask only what it is RUNNING against, never what it COMPILED "
            "against, and keeps its own copy of the number -- the copy that "
            "goes stale with no signal."
        )
    elif compiled != version:
        problems.append(
            f"  - the header says WZ_REPLAY_ABI_REVISION is {compiled} and the "
            f"built library answers {version}. A consumer that compares the two, "
            "as the header tells it to, would refuse a correct build; one that "
            "does not would read this library through a header describing "
            "another. They move together or not at all."
        )
    problems.extend(
        f"  - {line}" for line in pin_findings(EXPECTED_SYMBOLS, EXPECTED_VERSION)
    )
    problems.extend(
        f"  - {line}"
        for line in drift_findings(symbols, version, EXPECTED_SYMBOLS, EXPECTED_VERSION)
    )
    if version != EXPECTED_VERSION:
        problems.append(
            f"  - revision is {version}, pinned at {EXPECTED_VERSION}"
        )
    if reported != EXPECTED_LAYOUT:
        problems.append(
            f"  - wz_replay_emission layout is {reported}, pinned at "
            f"{EXPECTED_LAYOUT}. A consumer built against the pinned layout "
            "would read `source` out of the wrong bytes."
        )

    if problems:
        print("capi-replay-abi-pin: FAIL")
        print("\n".join(problems))
        print(
            "\n  Update EXPECTED_VERSION / EXPECTED_SYMBOLS / EXPECTED_LAYOUT "
            f"in {pathlib.Path(__file__).name}, deliberately and in the commit "
            "that moved them."
        )
        return 1

    print(
        f"capi-replay-abi-pin: OK -- revision {version}, {len(symbols)} symbol(s), "
        f"layout {reported}"
    )
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    if sys.argv[1:] == ["--history"]:
        print(history(EXPECTED_SYMBOLS))
        sys.exit(0)
    if sys.argv[1:]:
        print(
            f"usage: {pathlib.Path(__file__).name} [--selftest | --history]",
            file=sys.stderr,
        )
        sys.exit(2)
    sys.exit(main())
