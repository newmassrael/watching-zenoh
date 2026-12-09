#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2301 (no register item) — PIN `wz-capi-c`'s WZ-OWN SYMBOL SET TO ITS
REVISION NUMBER, with the set read from the BUILT LIBRARY.

Answers item 634 of the unregistered register, which lives OUTSIDE this
repository -- the reason the citation above reads "no register item", the same
position `capi_c_config_surface.py` records for 548 and
`analysis_surface_config_free.py` for 564. The item is named in full here so a
reader grepping for it lands on this file.

## The item, and why R2300 created it

R2300 answered item 631 by shipping `wz_capi_c.h` and thirteen `wz_capi_c_*`
doors. Writing a header is what MADE this debt: from that moment "which build of
the library is this header for?" is a question a consumer can ask, and nothing
could answer it. `wz_dissect.h` has answered it since R311y748 --
`wz_dissect_abi_version` plus `capi_abi_pin.py` -- and `wz_capi_c.h` shipped
with neither. A door could be added and the only signal to a consumer was
whether their program still compiled.

The item forbids closing this by reusing the dissect revision, and it is right
to: the two libraries move independently, and one number covering both would
force a bump on every consumer of either whenever either moved. The MECHANISM is
shared; the numbers are not.

## What is derived and what is declared, because they are not the same thing

The item's own instruction is that the POPULATION be derived and never a
hand-written list. Both are honoured, and the distinction is what makes a pin
work at all:

  POPULATION (derived, three ways)  what symbols exist right now.
  BASELINE   (declared, one place)  what the current revision covers.

A pin with a derived baseline could not fail: the baseline would follow the
population wherever it went. So the baseline IS written down, in the register of
the library's ABI (`docs/abi/capi-c/register.toml`): each revision and each door
with the revision that brought it, which only a landing writes
(`abi_register.py`, family capi-c). A door added without a pending record that
adds it is red here and in `abi_register.py --check`, so a symbol added is a
symbol whose revision move is unavoidable. `capi_abi_pin.py` records the same reasoning for the record
layout it pins: "two pins that move together are one pin".

## Three corners, and each sees something the others cannot

  ARTIFACT   `nm -D --defined-only` over the built cdylib. THE SSOT for what
             the library exports, and the reason the population is not read from
             Rust alone: a gate reading the source would pin the text its author
             had just edited, which is not evidence. It is also the only corner
             that can see a `#[no_mangle]` a CFG removed.

             EVERY PROFILE THE LANE BUILDS, and the set must be the SAME in
             each. R2309 (open-debt item 637) widened this: until then the lane
             handed over the DEBUG cdylib alone, so `lto` — `thin` in
             `[profile.release]` and off in debug — never ran over what this
             read, and a symbol only LTO could drop would have passed. See
             "Profile invariance" below.
  SOURCE     `capi_c_wz_door_header.exported`, IMPORTED rather than
             reimplemented. Two derivations of one population is the second copy
             this file exists to prevent, and the item names that gate's
             derivation specifically.
  REVISION   obtained by LOADING the cdylib and CALLING `wz_capi_c_abi_version`,
             so it is the number a consumer receives rather than a literal a
             regex found. The header's `WZ_CAPI_C_ABI_REVISION` is read too and
             must agree: that pair is what lets a consumer detect a library it
             was not compiled against, and a pair that disagreed at rest would
             make the check meaningless before anyone ran it.

## Profile invariance (R2309, open-debt item 637)

The item's charge was that this pin "cannot structurally see a symbol LTO
removes", and the answer is NOT to swap debug for release -- that would only
move the blind spot to the other profile, since a symbol present in release
and missing from debug is an ABI event too. The answer is that the wz-own
door set is a claim about the LIBRARY, not about a build of it, so this gate
reads EVERY profile the lane produces and requires them to AGREE.

  * `REQUIRED_PROFILES` is DECLARED, not derived from what the caller passed.
    A required set read off the arguments would be satisfied by whatever
    arrived and could never fail -- the trap R2300 named for baselines. So
    handing this one profile is a FAIL that says which one is missing.
  * The comparison is symmetric and names the direction: a door in release
    and not in debug reads as clearly as the reverse, and neither is assumed
    to be the mistake.
  * The pin, the source scan and the header are then checked against EACH
    profile rather than against a union, so a finding always says which build
    it came from.

WHY THE DISSECT PIN NEXT DOOR STAYS RELEASE-ONLY, which item 637 also asked
to be said rather than left implicit. `capi_abi_pin.py` reads
`crates/target/release/libwz_capi_dissect.so` because its lane (C1bo) LINKS A
REAL C PROGRAM against that exact file -- `run-ci.sh` compiles the probe with
`-L crates/target/release -lwz_capi_dissect` -- so the artifact it pins is the
one a consumer receives, LTO and all. There is no blind spot to widen there.
C1ch links no C program: it reads the cdylib with `nm` and ctypes, which is
why the cheapest build was enough for it and why the profile question could
sit unasked.

WHAT THE WIDENING COSTS, measured rather than estimated. On the build machine
(31 cores), from an empty `CARGO_TARGET_DIR`: debug 17.88 s, release 24.99 s
-- release is 1.40x debug, not an order of magnitude, because this crate's
dependency graph dominates and `lto = "thin"` is thin. The hosted workflow
runs one job, and C1bo later builds `wz-capi-dissect --release` in it, so the
release profile is warmed here rather than paid for twice; the true increment
is below the 25 s figure.

## Absence is FAIL, never SKIP

The lane builds the cdylib immediately before calling here, so a missing
artifact is a lane defect and not a developer-box condition. A gate that cannot
read its input must not report green -- the shape open-debt item 413 records,
where an untracked-oracle lane skips quietly and prints pass.
"""

from __future__ import annotations

import ctypes
import itertools
import pathlib
import re
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import abi_register  # noqa: E402  the register of the library's ABI numbers
import capi_c_wz_door_header as door_gate  # noqa: E402
import wz_config  # noqa: E402  the declaration: which capabilities the c ABI's coop engine alone has

ROOT = pathlib.Path(__file__).resolve().parents[2]
# The header that defines `WZ_CAPI_C_ABI_REVISION`, generated from the register and included by
# `wz_capi_c.h`.
HEADER = ROOT / abi_register.C_REVISION_H

# ── THE PIN: the register of this library's ABI. ──────────────────────────
#
# The revision and the doors it covers are the register's (docs/abi/capi-c/register.toml, family
# capi-c of `abi_register.py`), as the checkout's generated files state it: a lane declares a door
# added, removed or changed in meaning in a pending record of the family, and the landing numbers
# it, so the revision cannot be forgotten and no lane writes it. A tree after
# `abi_register.py generate` (a verification tree) states its pending records numbered, and so
# does this pin. Each door maps to the revision that first exported it, so a consumer reads here
# what its pinned revision can call (`--history` prints the table by revision).
_STATED = abi_register.stated_register(ROOT, "capi-c")
EXPECTED_REVISION = _STATED["revisions"][-1]["revision"]
EXPECTED_SYMBOLS: dict[str, int] = {
    row["name"]: row["since"] for row in _STATED["rows"] if row["retired"] is None
}

PREFIX = "wz_capi_c_"

#: The ABI of the declaration (`deploy/wz-config.toml`) this library is.
C_ABI = "c"

#: R2309 (item 637) — the profiles this pin must be shown, DECLARED here and
#: never read off the arguments. A required set derived from what the caller
#: happened to pass is satisfied by construction and can never fail, which is
#: the baseline trap R2300 named. Adding a profile to the lane means adding it
#: here, in the same edit, or the lane is proving less than it looks.
REQUIRED_PROFILES = frozenset({"debug", "release"})


class Fatal(Exception):
    """A derivation that cannot be made. Never a silent pass."""


# ── TWO ENGINES, TWO ARTIFACTS. ───────────────────────────────────────────
#
# The library is built on one of two engines. A capability the declaration gives the c ABI on its
# cooperative engine alone (`coop_only_abis`) has doors that are the contract of the build of
# `os-host` with that feature, and that the build of `engine-tokio` refuses by name: so the
# lane shows this gate the tokio artifacts, which must export every door of the source but those
# and NONE of those, and, in a leg of its own (`--coop`), the cooperative artifacts, which must
# export each of those. Which doors they are is read from the source, the feature a door's module
# or the door itself stands under, so an artifact cannot decide what it is judged by.

#: `#[cfg(feature = "<id>")]` over a `mod` the crate root declares: every door of that module
#: stands under the feature.
MOD_CFG_RE = re.compile(
    r'#\[cfg\(feature = "([^"]+)"\)\]\s*(?:#\[[^\]]*\]\s*)*'
    r"(?:pub(?:\([a-z]+\))?\s+)?mod\s+([a-z_0-9]+)\s*;"
)
#: `#[cfg(feature = "<id>")]` among the attributes of a door itself.
DOOR_CFG_RE = re.compile(
    r'#\[cfg\(feature = "([^"]+)"\)\]\s*(?:#\[[^\]]*\]\s*)*#\[no_mangle\]\s*'
    r'(?:#\[[^\]]*\]\s*)*pub\s+(?:unsafe\s+)?extern\s+"C"\s+fn\s+([A-Za-z0-9_]+)'
)
DOOR_RE = re.compile(
    r"#\[no_mangle\]\s*(?:#\[[^\]]*\]\s*)*pub\s+(?:unsafe\s+)?extern\s+\"C\"\s+fn\s+([A-Za-z0-9_]+)"
)


def coop_only_features() -> list[str]:
    """The capabilities the declaration gives the c ABI on its cooperative engine alone, which are
    the crate's features of the same names."""
    data = wz_config.read_decl_toml(wz_config.DECL.read_text(encoding="utf-8"))
    return sorted(c["id"] for c in data["capability"] if C_ABI in c.get("coop_only_abis", []))


def gated_doors(lib_text: str, files: dict[str, str], features: set[str]) -> dict[str, str]:
    """Each door of `files` (each path relative to the crate's `src`) that stands under one of
    `features`, with the feature: by the `cfg` over its module in the crate root `lib_text`, or
    by one of its own."""
    modules = {name: feature for feature, name in MOD_CFG_RE.findall(lib_text) if feature in features}
    out: dict[str, str] = {}
    for path, text in files.items():
        module = pathlib.PurePosixPath(path).parts[0].removesuffix(".rs")
        if module in modules:
            for name in DOOR_RE.findall(text):
                if name.startswith(PREFIX):
                    out[name] = modules[module]
        for feature, name in DOOR_CFG_RE.findall(text):
            if feature in features and name.startswith(PREFIX):
                out[name] = feature
    return out


def coop_only_doors() -> dict[str, str]:
    """The doors of this crate's source that stand under a capability of `coop_only_features`."""
    src = ROOT / door_gate.src_of(door_gate.surface_for(PREFIX))
    files = {
        path.relative_to(src).as_posix(): path.read_text(errors="replace")
        for path in door_gate.tracked(str(src.relative_to(ROOT)))
        if path.suffix == ".rs"
    }
    return gated_doors((src / "lib.rs").read_text(errors="replace"), files, set(coop_only_features()))


def tokio_build_findings(built: set[str], gated: dict[str, str]) -> list[str]:
    """A door of the cooperative engine alone that a tokio build exports."""
    return [
        f"{name} is exported, and it is a door of `{gated[name]}`, which the c ABI carries on its "
        "cooperative engine alone (coop_only_abis): the tokio build refuses the feature by name, "
        "so a door of it there is a cfg that let it through"
        for name in sorted(built & set(gated))
    ]


def coop_build_findings(built: set[str], gated: dict[str, str], pinned: dict[str, int]) -> list[str]:
    """What the cooperative build owes of the doors only it carries: each exported, each pinned."""
    out = [
        f"{name} is a door of `{gated[name]}` and NOT exported: the build whose contract it is lacks it"
        for name in sorted(set(gated) - built)
    ]
    out += [
        f"{name} is exported and NOT in the pin -- declare it in a pending record of the family "
        "capi-c (docs/abi/pending/, adds)"
        for name in sorted(set(gated) & built - set(pinned))
    ]
    return out


def profile_of(cdylib: pathlib.Path) -> str:
    """The cargo profile a `crates/target/<profile>/lib*.so` path names.

    Read from the PATH rather than from the file, because that is what the
    lane controls and what a reviewer of `run-ci.sh` can check. A path that
    does not sit under a target profile directory is a Fatal: guessing would
    let two copies of one profile read as two profiles.
    """
    parent = cdylib.parent.name
    if cdylib.parent.parent.name != "target" or not parent:
        raise Fatal(
            f"{cdylib} does not sit in `crates/target/<profile>/`, so which "
            f"cargo profile built it cannot be read from its path. This gate "
            f"compares profiles; one it cannot name it must not accept."
        )
    return parent


def profile_findings(by_profile: dict[str, set[str]]) -> list[str]:
    """Whether the wz-own door set is the SAME in every profile shown.

    A pure function over sets so the selftest can drive it with shapes no
    build on this machine produces -- in particular the one the pre-R2309
    reader was blind to: a door that debug exports and release does not.
    """
    out: list[str] = []
    missing = sorted(REQUIRED_PROFILES - set(by_profile))
    if missing:
        out.append(
            f"profile(s) {', '.join(missing)} were not shown to this gate. The "
            f"pin requires {', '.join(sorted(REQUIRED_PROFILES))} because a set "
            f"read from one build is a claim about that build and not about the "
            f"library -- `lto` runs in release and not in debug, so exactly one "
            f"of them can see a door LTO drops."
        )
    for left, right in itertools.combinations(sorted(by_profile), 2):
        for name in sorted(by_profile[left] - by_profile[right]):
            out.append(
                f"{name} is exported by the {left} build and NOT by the {right} "
                f"build. The wz-own door set is a property of the library, not "
                f"of a profile; a consumer linking the {right} build cannot call "
                f"a door the {left} build advertises."
            )
        for name in sorted(by_profile[right] - by_profile[left]):
            out.append(
                f"{name} is exported by the {right} build and NOT by the {left} "
                f"build. The wz-own door set is a property of the library, not "
                f"of a profile; a consumer linking the {left} build cannot call "
                f"a door the {right} build advertises."
            )
    return out


def artifact_symbols(cdylib: pathlib.Path) -> set[str]:
    """The `wz_capi_c_*` symbols the BUILT library defines, read from itself."""
    out = subprocess.run(
        ["nm", "-D", "--defined-only", str(cdylib)],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return {m.group(1) for m in re.finditer(rf"\b({PREFIX}[a-z_0-9]+)$", out, re.M)}


def artifact_revision(cdylib: pathlib.Path) -> int:
    """The revision a consumer receives: the loaded library, asked."""
    lib = ctypes.CDLL(str(cdylib))
    lib.wz_capi_c_abi_version.restype = ctypes.c_int32
    lib.wz_capi_c_abi_version.argtypes = []
    return int(lib.wz_capi_c_abi_version())


def header_revision(text: str) -> int:
    """`WZ_CAPI_C_ABI_REVISION` as the C preprocessor would see it.

    Read as a DEFINE rather than by finding the token anywhere, because this
    header explains the macro at length and names it while doing so.
    """
    m = re.search(r"^#define\s+WZ_CAPI_C_ABI_REVISION\s+(-?\d+)\s*$", text, re.M)
    if m is None:
        raise Fatal(
            f"{HEADER.relative_to(ROOT)} defines no WZ_CAPI_C_ABI_REVISION. A "
            "consumer cannot then tell what it compiled against, which is the "
            "whole of item 634."
        )
    return int(m.group(1))


def pin_findings(pinned: dict[str, int], pinned_revision: int) -> list[str]:
    """What is wrong with the table itself, with no artifact to read: a door
    pinned at a revision the pin has not reached, or below the first. A revision
    that brought no door is not a finding, since a memory-rule change moves the
    revision alone."""
    findings = []
    for name, since in sorted(pinned.items()):
        if since > pinned_revision:
            findings.append(
                f"{name} is pinned since revision {since}, after the pinned "
                f"revision {pinned_revision}"
            )
        elif since < 1:
            findings.append(f"{name} is pinned since revision {since}; revisions start at 1")
    return findings


def drift_findings(
    built: set[str], revision: int, pinned: dict[str, int], pinned_revision: int
) -> list[str]:
    """Each door the artifact and the pin disagree about, with its revision.

    A pinned door the build lost names the revision that promised it, so the
    reader knows which consumers it breaks. An exported door nobody pinned is
    named with the revision it has to be pinned at: the one the build answers
    when the revision has moved, the next one when it has not, because then the
    move is what is missing -- a new door under the old revision is a library
    whose version cannot answer the only question a new door raises.
    """
    lines = []
    new_at = revision if revision > pinned_revision else pinned_revision + 1
    for name in sorted(built - set(pinned)):
        lines.append(
            f"{name} is exported and NOT in the pin -- declare it in a pending record of "
            f"the family capi-c (docs/abi/pending/, adds), which the landing gives revision {new_at}"
        )
    for name in sorted(set(pinned) - built):
        lines.append(
            f"{name} is in the pin (since revision {pinned[name]}) and NOT "
            "exported. A removal is an ABI event too: retire it in a pending "
            "record of the family capi-c (a break), which the landing numbers."
        )
    return lines


def history(pinned: dict[str, int]) -> str:
    """The table a consumer reads: each revision and the doors it brought."""
    by_revision: dict[int, list[str]] = {}
    for name, since in pinned.items():
        by_revision.setdefault(since, []).append(name)
    return "\n".join(
        f"revision {since}: {', '.join(sorted(by_revision[since]))}"
        for since in sorted(by_revision)
    )


def run(cdylibs: list[pathlib.Path], coop: bool = False) -> int:
    """Judge `cdylibs`, one a profile, as the tokio build or, with `coop`, as the cooperative
    build of the doors the c ABI carries there alone."""
    findings: list[str] = list(pin_findings(EXPECTED_SYMBOLS, EXPECTED_REVISION))

    by_profile: dict[str, set[str]] = {}
    revisions: dict[str, int] = {}
    for cdylib in cdylibs:
        if not cdylib.is_file():
            print(
                f"capi-c-abi-pin: FAIL -- {cdylib} is absent. The lane must "
                "build the cdylib before this gate runs; a symbol set read from "
                "nothing is not a symbol set.",
                file=sys.stderr,
            )
            return 1
        profile = profile_of(cdylib)
        if profile in by_profile:
            # Two paths naming one profile would satisfy REQUIRED_PROFILES by
            # arithmetic while proving nothing about the other one.
            print(
                f"capi-c-abi-pin: FAIL -- profile {profile} was passed twice. "
                "Each profile must be shown exactly once, or a count of two "
                "arguments reads as a comparison that never happened.",
                file=sys.stderr,
            )
            return 1
        by_profile[profile] = artifact_symbols(cdylib)
        revisions[profile] = artifact_revision(cdylib)

    # The SOURCE corner, from the gate that already derives it. Imported, never
    # reimplemented -- see the header.
    # R2773 -- the src is DERIVED by the same gate, never spelled here. R2766
    # widened `exported` to take it and this call kept the old arity, so this
    # line raised TypeError on hosted run 35558290992 and Layer C1ch graded
    # nothing at all. Asking `door_gate` for both halves is what stops the
    # next widening from splitting them again.
    from_source = door_gate.exported(
        PREFIX, door_gate.src_of(door_gate.surface_for(PREFIX))
    )
    if not from_source:
        findings.append(
            "the source derivation returned no door, so its agreement with the "
            "artifact means nothing."
        )

    gated = coop_only_doors()
    if coop:
        if not gated:
            findings.append(
                "no door stands under a capability the c ABI carries on its cooperative engine "
                "alone (coop_only_abis): the cooperative build is judged by nothing"
            )
        findings.extend(profile_findings({p: s & set(gated) for p, s in by_profile.items()}))
        for profile in sorted(by_profile):
            findings.extend(
                f"the cooperative {profile} build: {line}"
                for line in coop_build_findings(by_profile[profile], gated, EXPECTED_SYMBOLS)
            )
    else:
        findings.extend(profile_findings(by_profile))
    # The tokio build: every door of the source but the cooperative engine's, and none of those.
    for profile in [] if coop else sorted(by_profile):
        built = by_profile[profile]
        findings.extend(
            f"the {profile} build: {line}" for line in tokio_build_findings(built, gated)
        )
        built = built - set(gated)
        if not built:
            findings.append(
                f"the {profile} artifact defines no `{PREFIX}*` symbol at all. "
                "Either `nm` has stopped being read or the library stopped "
                "exporting wz's own doors; an empty population agrees with any "
                "pin."
            )

        for name in sorted(built - from_source):
            findings.append(
                f"{name} is EXPORTED by the {profile} artifact and found in no "
                "tracked source. The source scanner has drifted from what "
                "actually ships."
            )
        for name in sorted(from_source - set(gated) - built):
            findings.append(
                f"{name} is declared `#[no_mangle]` in source and ABSENT from "
                f"the {profile} artifact. A cfg or LTO removed it, so a consumer "
                "linking against this build cannot call it however the source "
                "reads."
            )

        got = revisions[profile]
        findings.extend(
            f"the {profile} build: {line}"
            for line in drift_findings(
                built,
                got,
                {name: since for name, since in EXPECTED_SYMBOLS.items() if name not in gated},
                EXPECTED_REVISION,
            )
        )

    for profile in sorted(by_profile):
        got = revisions[profile]
        if got != EXPECTED_REVISION:
            findings.append(
                f"the {profile} library reports revision {got} and the pin says "
                f"{EXPECTED_REVISION}. A revision may move on its own (the "
                "memory rule can change without a symbol changing), but it moves "
                "through a pending record the register files, or it moved for a "
                "reason nobody wrote down."
            )

    header_text = HEADER.read_text(errors="replace")
    said = header_revision(header_text)
    for profile in sorted(revisions):
        if said != revisions[profile]:
            findings.append(
                f"{HEADER.relative_to(ROOT)} says WZ_CAPI_C_ABI_REVISION is "
                f"{said} and the {profile} library answers {revisions[profile]}. "
                "The pair exists so a CONSUMER can detect a library it was not "
                "compiled against; disagreeing at rest makes that check "
                "meaningless before anyone runs it."
            )

    if findings:
        print("capi-c-abi-pin: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  {f}", file=sys.stderr)
        return 1

    covered = next(iter(by_profile.values()))
    if coop:
        print(
            f"capi-c-abi-pin: OK -- the cooperative build exports the {len(gated)} door(s) of "
            f"{', '.join(sorted(set(gated.values())))} in the "
            f"{', '.join(sorted(by_profile))} artifacts, each pinned at revision {said}"
        )
        return 0
    print(
        f"capi-c-abi-pin: OK -- revision {said} covers {len(covered)} "
        f"`{PREFIX}*` door(s), agreed by the sources, the header and the "
        f"{', '.join(sorted(by_profile))} artifacts, whose sets are identical"
    )
    return 0


def selftest() -> int:
    """Drive the readers against text and sets the real files cannot produce."""
    if header_revision("#define WZ_CAPI_C_ABI_REVISION 7\n") != 7:
        print("selftest: the define reader misread a revision", file=sys.stderr)
        return 1
    # A MENTION is not a definition: this header discusses the macro in prose
    # and in an example `if`, and either would be a false read.
    for text in [
        " * compare wz_capi_c_abi_version() against WZ_CAPI_C_ABI_REVISION\n",
        "if (v != WZ_CAPI_C_ABI_REVISION) { }\n",
    ]:
        try:
            header_revision(text)
        except Fatal:
            pass
        else:
            print(f"selftest: a mention was read as a define: {text!r}", file=sys.stderr)
            return 1

    # And the real header must still parse -- a gate aimed at a macro that moved
    # is the failure most likely to arrive silently.
    real = header_revision(HEADER.read_text(errors="replace"))
    if real != EXPECTED_REVISION:
        print(
            f"selftest: the header says {real}, the pin says {EXPECTED_REVISION}",
            file=sys.stderr,
        )
        return 1

    # The pin must not be empty, or every comparison above is vacuous.
    if not EXPECTED_SYMBOLS:
        print("selftest: the pin is empty and agrees with anything", file=sys.stderr)
        return 1

    # The revision arms: a finding names the revision of the door it is about,
    # an impossible table is refused, and the table this file pins is not.
    pinned = {"wz_capi_c_a": 1, "wz_capi_c_b": 3}
    drift_cases = [
        ({"wz_capi_c_a", "wz_capi_c_b"}, 3, []),
        (
            {"wz_capi_c_a", "wz_capi_c_b", "wz_capi_c_c"},
            4,
            ["wz_capi_c_c is exported and NOT in the pin -- declare it in a pending record of the family capi-c (docs/abi/pending/, adds), which the landing gives revision 4"],
        ),
        (
            {"wz_capi_c_a", "wz_capi_c_b", "wz_capi_c_c"},
            3,
            ["wz_capi_c_c is exported and NOT in the pin -- declare it in a pending record of the family capi-c (docs/abi/pending/, adds), which the landing gives revision 4"],
        ),
        ({"wz_capi_c_a"}, 3, ["wz_capi_c_b is in the pin (since revision 3)"]),
    ]
    for built, revision, wanted in drift_cases:
        got = drift_findings(built, revision, pinned, 3)
        if len(got) != len(wanted) or not all(w in g for w, g in zip(wanted, got)):
            print(
                f"selftest: doors {sorted(built)} at revision {revision} gave "
                f"{got}, expected lines containing {wanted}",
                file=sys.stderr,
            )
            return 1
    for table, revision, count in [
        ({"wz_capi_c_a": 1, "wz_capi_c_b": 3}, 3, 0),
        ({"wz_capi_c_a": 1, "wz_capi_c_b": 4}, 3, 1),
        ({"wz_capi_c_a": 0}, 3, 1),
    ]:
        if len(pin_findings(table, revision)) != count:
            print(f"selftest: table {table} at revision {revision} misjudged", file=sys.stderr)
            return 1
    if history({"wz_capi_c_b": 3, "wz_capi_c_a": 1}) != (
        "revision 1: wz_capi_c_a\nrevision 3: wz_capi_c_b"
    ):
        print("selftest: the history table", file=sys.stderr)
        return 1
    own = pin_findings(EXPECTED_SYMBOLS, EXPECTED_REVISION)
    if own:
        print("selftest: this file's own table:\n  " + "\n  ".join(own), file=sys.stderr)
        return 1

    # R2309 (item 637) — the profile axis. Driven over SETS, because the shape
    # that matters is one no build on this machine currently produces: a door
    # present in one profile and absent from the other. That is precisely what
    # the pre-R2309 reader, holding a single debug artifact, could not see.
    if profile_of(pathlib.Path("crates/target/release/libwz_capi_c.so")) != "release":
        print("selftest: the profile reader misread a target path", file=sys.stderr)
        return 1
    # Under WZ_ARTIFACT_ROOT the artifact is the mirrored path below the root.
    if profile_of(pathlib.Path("/srv/wz/crates/target/debug/libwz_capi_c.so")) != "debug":
        print("selftest: the profile reader misread a path under an artifact root",
              file=sys.stderr)
        return 1
    for bad in ["libwz_capi_c.so", "crates/target/libwz_capi_c.so", "/tmp/x/lib.so"]:
        try:
            profile_of(pathlib.Path(bad))
        except Fatal:
            pass
        else:
            print(f"selftest: a non-profile path was accepted: {bad}", file=sys.stderr)
            return 1

    both = {"debug": {"wz_capi_c_a"}, "release": {"wz_capi_c_a"}}
    if profile_findings(both):
        print("selftest: identical sets in both profiles were reported", file=sys.stderr)
        return 1
    # A door LTO dropped: present in debug, gone from release.
    dropped = {"debug": {"wz_capi_c_a", "wz_capi_c_b"}, "release": {"wz_capi_c_a"}}
    said = profile_findings(dropped)
    if not any("wz_capi_c_b" in f and "release" in f for f in said):
        print("selftest: a door missing from release was not reported", file=sys.stderr)
        return 1
    # And the reverse, which is an ABI event too and must not be assumed away.
    gained = {"debug": {"wz_capi_c_a"}, "release": {"wz_capi_c_a", "wz_capi_c_b"}}
    if not any("wz_capi_c_b" in f and "debug" in f for f in profile_findings(gained)):
        print("selftest: a door missing from debug was not reported", file=sys.stderr)
        return 1
    # One profile is not a comparison. The pre-R2309 lane passed exactly this.
    if not any("release" in f for f in profile_findings({"debug": {"wz_capi_c_a"}})):
        print("selftest: a single profile was accepted as a pin", file=sys.stderr)
        return 1

    # The two engines: which doors stand under a capability the cooperative engine alone has,
    # read from the crate root's module gates and a door's own, a feature of no such capability
    # left out; the tokio build refused one of them, the cooperative build owed each.
    lib = (
        '#[cfg(feature = "lone")]\npub mod lone;\n'
        '#[cfg(feature = "other")]\npub mod other;\nmod plain;\n'
    )
    door = '#[no_mangle]\npub unsafe extern "C" fn {}() {{}}\n'
    files = {
        "lone.rs": door.format("wz_capi_c_lone_a"),
        "other.rs": door.format("wz_capi_c_other_a"),
        "plain.rs": door.format("wz_capi_c_plain_a")
        + '#[cfg(feature = "lone")]\n' + door.format("wz_capi_c_lone_b"),
    }
    gated = gated_doors(lib, files, {"lone"})
    if gated != {"wz_capi_c_lone_a": "lone", "wz_capi_c_lone_b": "lone"}:
        print(f"selftest: the doors of the cooperative engine alone read as {gated}", file=sys.stderr)
        return 1
    if tokio_build_findings({"wz_capi_c_plain_a"}, gated):
        print("selftest: a tokio build without the coop doors was refused", file=sys.stderr)
        return 1
    if len(tokio_build_findings({"wz_capi_c_plain_a", "wz_capi_c_lone_b"}, gated)) != 1:
        print("selftest: a tokio build exporting a coop door was taken", file=sys.stderr)
        return 1
    pinned_both = {"wz_capi_c_lone_a": 1, "wz_capi_c_lone_b": 1}
    if coop_build_findings({"wz_capi_c_lone_a", "wz_capi_c_lone_b"}, gated, pinned_both):
        print("selftest: a cooperative build with every coop door was refused", file=sys.stderr)
        return 1
    if not any("wz_capi_c_lone_b" in f for f in coop_build_findings(
            {"wz_capi_c_lone_a"}, gated, pinned_both)):
        print("selftest: a cooperative build missing a coop door was taken", file=sys.stderr)
        return 1
    if not any("NOT in the pin" in f for f in coop_build_findings(
            {"wz_capi_c_lone_a", "wz_capi_c_lone_b"}, gated, {"wz_capi_c_lone_a": 1})):
        print("selftest: an unpinned coop door was taken", file=sys.stderr)
        return 1
    # And the real tree: the declaration names coop-only capabilities, and the source has doors
    # under them, or the cooperative leg judges nothing.
    if not coop_only_features() or not coop_only_doors():
        print("selftest: the declaration or the source names no coop-only door", file=sys.stderr)
        return 1

    print("capi-c-abi-pin: selftest OK")
    return 0


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if a not in ("--selftest", "--coop")]
    try:
        if "--selftest" in sys.argv[1:]:
            sys.exit(selftest())
        if sys.argv[1:] == ["--history"]:
            print(history(EXPECTED_SYMBOLS))
            sys.exit(0)
        if sys.argv[1:] == ["--coop-features"]:
            # The features the lane builds the cooperative artifacts with, beside `os-host`.
            print(",".join(coop_only_features()))
            sys.exit(0)
        if not args:
            print(
                "usage: capi_c_abi_pin.py [--coop] <libwz_capi_c.so>... | --selftest | --history"
                " | --coop-features\n"
                "  one path per cargo profile; "
                f"{', '.join(sorted(REQUIRED_PROFILES))} are required; --coop judges the "
                "build of os-host with the coop-only features",
                file=sys.stderr,
            )
            sys.exit(2)
        sys.exit(run([pathlib.Path(a) for a in args], coop="--coop" in sys.argv[1:]))
    except Fatal as e:
        print(f"capi-c-abi-pin: FAIL -- {e}", file=sys.stderr)
        sys.exit(1)
