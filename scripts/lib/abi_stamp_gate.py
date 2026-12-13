#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R3521 (no register item) -- the ABI stamp of every shipped artifact, read from the BUILT artifact
and held to a pin.

`docs/target-build-contract.md` T6: each artifact carries `{family, revision, layout}` as an ELF
note (`wz-abi-stamp`), so a tool describing it for a device it cannot run on reads the number from
the file. This gate holds that note.

## What is read, and from where

The note comes out of the artifact's BYTES (`elf_facts.read_abi_stamp`). A gate that read the
`revision` constant out of the Rust source would pin the text an author had just edited; the
number a deployment tool receives is the one in the file, so the file is what is judged.

## What is pinned

`EXPECTED` is the declared half, and it is deliberately not derived from the artifact: a pin that
followed the artifact could not fail. A family's revision moves when an author edits the constant
and this table in one commit, which is the whole mechanism (`capi_abi_pin.py` and
`capi_c_abi_pin.py` argue the same for their symbol sets). It pins three things for the default
build: the family's revision, the exact set of layout keys, and each key's value.

The pico C library's revision is declared in one place already, the register of its ABI
(`docs/abi/capi-pico/register.toml`), which only a landing moves (`abi_register.py`,
`docs/design/abi-revision-at-landing.md`); the constant its stamp carries is generated from it. A
second copy written here could only fall behind it, as it did (9 here while the register stood at
19). So that family's pinned revision is read from the register: still a number the artifact did
not supply, so a library built from another tree, or a stamp that stopped carrying the constant,
fails as before. The capi-c library's revision is its register's too (`docs/abi/capi-c/register.toml`),
read here through `capi_c_abi_pin.expected_revision`.

## What must agree

* every profile the lane builds (`debug` and `release`) must carry the SAME stamp: a stamp present
  or different in one profile is a claim about that build only, and `lto = "thin"` runs in release.
  The pico C library is the exception: the default build is the cooperative engine's, which has no
  `std` form, so no profile that unwinds builds it and its one profile is `capi-nostd`, for the
  host's own target (`target/<triple>/capi-nostd/`);
* a stamp must survive `strip`, which the gate runs on a copy of each artifact: the note is what a
  consumer reads from a binary it ships stripped;
* for `capi-c`, whose library has a door that reports the same number (`wz_capi_c_abi_version`),
  the stamp must equal the number the loaded library returns, so the two ways of asking cannot
  drift apart.

`--selftest` drives every FAIL path through a synthetic ELF and a clean control first: a gate that
had started passing everything cannot be mistaken for artifacts that are in order.
"""

from __future__ import annotations

import ast
import ctypes
import pathlib
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import abi_register  # noqa: E402  the registers of the C ABIs' numbers
import capi_c_abi_pin  # noqa: E402
import elf_facts  # noqa: E402


def register_revision() -> int:
    """The pico C ABI's revision as its register states it: the last revision row's, with the
    checkout's pending records numbered when `abi_register.py generate` has numbered them."""
    return abi_register.stated_register(abi_register.ROOT, "capi-pico")["revisions"][-1]["revision"]


# The pinned stamp of each family's DEFAULT build. Edit with the family's revision constant, in the
# same commit, but for capi-pico and capi-c, whose revisions a landing writes into their registers:
#   capi-pico        docs/abi/capi-pico/register.toml         (read by register_revision)
#   capi-c           docs/abi/capi-c/register.toml            (read by capi_c_abi_pin)
#   ap-demo-surface  crates/wz-ap-demo/src/surface.rs         SURFACE_REVISION
#   declared-node    deploy/host-slot-node/src/bin/declared_node.rs   SURFACE_REVISION
# A revision is what answers it when it is asked: a register is read for a stamp that is judged, not
# as this module is imported, which may be in the tree of a commit older than the register
# (`dll_lanes.py`).
EXPECTED = {
    "capi-pico": {
        "revision": register_revision,
        "layout": {
            "multi_thread": True,
            # The default build is zenoh-pico's own, whose config.h leaves Z_FEATURE_UNSTABLE_API
            # off (deploy/wz-config.toml, the pico ABI's default of each capability).
            "unstable_api": False,
            "local_subscriber": False,
            "local_queryable": False,
            "admin_space": False,
        },
    },
    "capi-c": {
        # Read from capi_c_abi_pin.expected_revision, the pin of the header and the export list,
        # which reads the register of the library's ABI; a second copy here fell behind it once (14
        # in the artifact, 13 here), and one pin cannot fall behind itself.
        "revision": capi_c_abi_pin.expected_revision,
        "layout": {"unstable_api": True, "shared_memory": False},
    },
    "ap-demo-surface": {"revision": lambda: 1, "layout": {}},
    "declared-node": {"revision": lambda: 1, "layout": {}},
}


def pinned_layouts(text: str) -> dict[str, dict]:
    """The layout `EXPECTED` pins for each family, read from the text of this file at any revision:
    `capi_abi_baseline_gate.py` judges a change of the pico ABI's default build by it against the
    stamp the last written baselines record, so the pin is kept here alone and read the same way
    at any revision. A family whose
    layout is not written as a literal, and a text with no `EXPECTED`, pins none."""
    try:
        body = ast.parse(text).body
    except SyntaxError:
        return {}
    for node in body:
        if not (isinstance(node, ast.Assign) and isinstance(node.value, ast.Dict)
                and any(isinstance(t, ast.Name) and t.id == "EXPECTED" for t in node.targets)):
            continue
        out = {}
        for family, pin in zip(node.value.keys, node.value.values):
            if not (isinstance(family, ast.Constant) and isinstance(pin, ast.Dict)):
                continue
            for key, value in zip(pin.keys, pin.values):
                if isinstance(key, ast.Constant) and key.value == "layout":
                    try:
                        out[family.value] = ast.literal_eval(value)
                    except ValueError:
                        pass
        return out
    return {}

# The profiles each family is built under. `capi-nostd` is the one profile that builds the pico C
# library without `std` (it does not unwind).
DEFAULT_PROFILES = frozenset({"debug", "release"})
REQUIRED_PROFILES = {
    "capi-pico": frozenset({"capi-nostd"}),
    "capi-c": DEFAULT_PROFILES,
    "ap-demo-surface": DEFAULT_PROFILES,
    "declared-node": DEFAULT_PROFILES,
}

# The families whose library answers the same question through a door.
DOORS = {"capi-c": "wz_capi_c_abi_version"}


class Fatal(Exception):
    pass


def profile_of(path: pathlib.Path) -> str:
    """The cargo profile an artifact was built under, from its place under `target/`: the
    directory holding it, which is `target/<profile>/` for a build of the host and
    `target/<triple>/<profile>/` for a build that names its target (`--target`)."""
    profile = path.parent
    if profile.name and profile.name != "target" and (
            profile.parent.name == "target" or profile.parent.parent.name == "target"):
        return profile.name
    raise Fatal(
        f"cannot tell which cargo profile {path} was built under: it is not under "
        f"<...>/target/<profile>/ or <...>/target/<triple>/<profile>/"
    )


def stamp_findings(family: str, stamp: dict) -> list[str]:
    """What is wrong with one stamp, against the pin of the family it should be."""
    if family not in EXPECTED:
        return [f"{family}: no such family is pinned (known: {', '.join(sorted(EXPECTED))})"]
    want = EXPECTED[family]
    out = []
    if stamp["family"] != family:
        out.append(f"the stamp's family is {stamp['family']!r}, the artifact is a {family!r}")
    revision = want["revision"]()
    if stamp["revision"] != revision:
        out.append(f"{family} revision is {stamp['revision']} in the artifact and pinned at {revision}")
    have, pinned = stamp["layout"], want["layout"]
    for key in sorted(set(have) - set(pinned)):
        out.append(f"{family} layout has the key {key!r}, which the pin does not")
    for key in sorted(set(pinned) - set(have)):
        out.append(f"{family} layout lacks the pinned key {key!r}")
    for key in sorted(set(have) & set(pinned)):
        if have[key] != pinned[key]:
            out.append(f"{family} layout {key} is {have[key]} in the artifact and pinned at {pinned[key]}")
    return out


def profile_findings(family: str, by_profile: dict[str, dict]) -> list[str]:
    """What is wrong across profiles: a missing profile, or two that disagree."""
    out = []
    for profile in sorted(REQUIRED_PROFILES.get(family, DEFAULT_PROFILES) - set(by_profile)):
        out.append(f"{family}: no {profile} artifact was given; one profile is not a comparison")
    stamps = {p: s for p, s in by_profile.items()}
    first = next(iter(sorted(stamps)), None)
    for profile in sorted(stamps):
        if first is not None and stamps[profile] != stamps[first]:
            out.append(
                f"{family}: the {profile} stamp {stamps[profile]} differs from the {first} stamp {stamps[first]}"
            )
    return out


def door_revision(library: pathlib.Path, symbol: str) -> int:
    """The number the loaded library returns from its own door."""
    try:
        lib = ctypes.CDLL(str(library))
        fn = getattr(lib, symbol)
    except (OSError, AttributeError) as err:
        raise Fatal(f"cannot call {symbol} in {library}: {err}") from err
    fn.restype = ctypes.c_int32
    fn.argtypes = []
    return int(fn())


def survives_strip(path: pathlib.Path) -> dict:
    """The stamp of a stripped copy of `path`."""
    strip = shutil.which("strip")
    if strip is None:
        raise Fatal("strip is absent, so survival of the stamp through stripping cannot be read; "
                    "a gate that cannot reach its input must not report green")
    with tempfile.TemporaryDirectory(prefix="wz-abi-stamp-") as work:
        copy = pathlib.Path(work) / path.name
        shutil.copyfile(path, copy)
        run = subprocess.run([strip, str(copy)], capture_output=True, text=True, check=False)
        if run.returncode != 0:
            raise Fatal(f"strip failed on a copy of {path}: {run.stderr.strip()}")
        try:
            return elf_facts.read_abi_stamp_file(str(copy))
        except elf_facts.ElfError as err:
            raise Fatal(f"{path} loses its stamp when stripped: {err}") from err


def run(items: list[tuple[str, pathlib.Path]], call_doors: bool) -> int:
    by_family: dict[str, dict[str, dict]] = {}
    findings: list[str] = []
    for family, path in items:
        profile = profile_of(path)
        try:
            stamp = elf_facts.read_abi_stamp_file(str(path))
        except (elf_facts.ElfError, OSError) as err:
            findings.append(f"{family} ({path}): {err}")
            continue
        if profile in by_family.setdefault(family, {}):
            raise Fatal(f"{family}: two artifacts were given for the {profile} profile")
        by_family[family][profile] = stamp
        findings += [f"{path}: {f}" for f in stamp_findings(family, stamp)]
        try:
            stripped = survives_strip(path)
        except Fatal as err:
            findings.append(str(err))
        else:
            if stripped != stamp:
                findings.append(f"{path}: the stripped copy carries a different stamp {stripped}")
        if call_doors and family in DOORS:
            called = door_revision(path, DOORS[family])
            if called != stamp["revision"]:
                findings.append(
                    f"{path}: {DOORS[family]}() returns {called} and the stamp says {stamp['revision']}"
                )
    for family, by_profile in sorted(by_family.items()):
        findings += profile_findings(family, by_profile)
    for family in sorted(EXPECTED):
        if family not in by_family and not any(f.startswith(f"{family} (") for f in findings):
            findings.append(f"{family}: no artifact was given")
    if findings:
        for line in findings:
            print(f"  abi-stamp FAIL: {line}", file=sys.stderr)
        return 1
    for family, by_profile in sorted(by_family.items()):
        stamp = by_profile[sorted(by_profile)[0]]
        print(f"  abi-stamp OK: {family} revision {stamp['revision']} layout {stamp['layout']} "
              f"({', '.join(sorted(by_profile))})")
    return 0


# ---------------------------------------------------------------------------
# Self-test: a synthetic ELF, so every FAIL path is driven by a file whose defect is known.
# ---------------------------------------------------------------------------


def mini_elf(notes: list[tuple[str, str, int, bytes]], cls: int = 64, order: str = "<") -> bytes:
    """An ELF with no segments and one note section per entry: (section, owner, type, desc)."""
    return elf_facts.build_test_elf(notes_=notes, cls=cls, order=order)


def stamp_bytes(family: str, revision, layout: dict, schema: int = 1, extra: dict | None = None) -> bytes:
    import json

    obj = {"schema": schema, "family": family, "revision": revision, "layout": layout}
    obj.update(extra or {})
    return json.dumps(obj, separators=(",", ":")).encode() + b"\x00"


def selftest() -> int:
    def expect(label: str, condition: bool) -> None:
        if not condition:
            raise Fatal(f"selftest: {label}")

    good = {**EXPECTED["capi-pico"], "revision": EXPECTED["capi-pico"]["revision"]()}
    clean = stamp_bytes("capi-pico", good["revision"], good["layout"])
    elf = mini_elf([(elf_facts.STAMP_SECTION, elf_facts.STAMP_OWNER, 1, clean)])

    # The control: a clean stamp in every ELF shape reads back and raises no finding.
    for cls, order in [(64, "<"), (32, "<"), (64, ">"), (32, ">")]:
        data = mini_elf([(elf_facts.STAMP_SECTION, elf_facts.STAMP_OWNER, 1, clean)], cls, order)
        stamp = elf_facts.read_abi_stamp(data)
        expect(f"a clean stamp was misread in ELF{cls} {order!r}", stamp["revision"] == good["revision"])
        expect("the clean control raised a finding", stamp_findings("capi-pico", stamp) == [])

    def reads(data: bytes) -> bool:
        try:
            elf_facts.read_abi_stamp(data)
        except elf_facts.ElfError:
            return False
        return True

    s, o = elf_facts.STAMP_SECTION, elf_facts.STAMP_OWNER
    expect("a file with no note was read as a stamp", not reads(mini_elf([("other", "x", 1, b"abcd")])))
    expect("two stamps were read as one", not reads(mini_elf([(s, o, 1, clean), (s, o, 1, clean)])))
    expect("a stamp in the wrong section was accepted", not reads(mini_elf([("other", o, 1, clean)])))
    expect("a note of another owner was read as a stamp", not reads(mini_elf([(s, "gnu", 1, clean)])))
    expect("a note of another type was read as a stamp", not reads(mini_elf([(s, o, 2, clean)])))
    expect("a stamp with no NUL was accepted", not reads(mini_elf([(s, o, 1, clean[:-1])])))
    expect("schema 2 was accepted", not reads(mini_elf([(s, o, 1, stamp_bytes("capi-pico", 1, {}, schema=2))])))
    expect("a boolean revision was accepted",
           not reads(mini_elf([(s, o, 1, stamp_bytes("capi-pico", True, {}))])))
    expect("a negative revision was accepted",
           not reads(mini_elf([(s, o, 1, stamp_bytes("capi-pico", -1, {}))])))
    expect("a layout of non-booleans was accepted",
           not reads(mini_elf([(s, o, 1, stamp_bytes("capi-pico", 1, {"multi_thread": 1}))])))
    expect("an extra key was accepted",
           not reads(mini_elf([(s, o, 1, stamp_bytes("capi-pico", 1, {}, extra={"more": 1}))])))
    expect("a stamp that is not JSON was accepted", not reads(mini_elf([(s, o, 1, b"{nope\x00")])))
    expect("a truncated file was read", not reads(elf[: len(elf) // 2]))
    expect("a file that is not ELF was read", not reads(b"not an elf file at all, sixteen+ bytes"))
    expect("an empty file was read", not reads(b""))

    # The pin: each of the three things it holds fails alone, and names the family.
    def findings_of(family: str, revision, layout: dict) -> list[str]:
        return stamp_findings(family, {"schema": 1, "family": family, "revision": revision, "layout": layout})

    layout = dict(good["layout"])
    expect("a moved revision was not reported",
           any("revision" in f for f in findings_of("capi-pico", good["revision"] + 1, layout)))
    expect("an extra layout key was not reported",
           any("extra_switch" in f for f in findings_of("capi-pico", good["revision"], {**layout, "extra_switch": True})))
    missing = {k: v for k, v in layout.items() if k != "multi_thread"}
    expect("a missing layout key was not reported",
           any("multi_thread" in f for f in findings_of("capi-pico", good["revision"], missing)))
    flipped = {**layout, "unstable_api": not layout["unstable_api"]}
    expect("a flipped layout value was not reported",
           any("unstable_api" in f for f in findings_of("capi-pico", good["revision"], flipped)))
    expect("a stamp of the wrong family was not reported",
           any("family" in f for f in stamp_findings("capi-c", {"schema": 1, "family": "capi-pico",
                                                                 "revision": 6, "layout": EXPECTED["capi-c"]["layout"]})))
    expect("an unpinned family was not reported", any("no such family" in f for f in findings_of("nope", 1, {})))

    # The profile axis: one profile is not a comparison; two that disagree are reported.
    a = {"schema": 1, "family": "capi-c", "revision": 6, "layout": {}}
    b = {**a, "revision": 7}
    expect("two agreeing profiles were reported",
           profile_findings("capi-c", {"debug": a, "release": dict(a)}) == [])
    expect("two disagreeing profiles were not reported",
           any("differs" in f for f in profile_findings("capi-c", {"debug": a, "release": b})))
    expect("a single profile was accepted",
           any("release" in f for f in profile_findings("capi-c", {"debug": a})))
    # The pico C library's one profile is the one that builds it without `std`.
    p = {"schema": 1, "family": "capi-pico", "revision": 6, "layout": {}}
    expect("the pico library's one profile was reported",
           profile_findings("capi-pico", {"capi-nostd": p}) == [])
    expect("a pico library of a profile that unwinds stood in for its own",
           any("capi-nostd" in f for f in profile_findings("capi-pico", {"debug": p, "release": p})))
    expect("the profile reader misread a path of a build that names its target",
           profile_of(pathlib.Path("crates/target/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so"))
           == "capi-nostd")
    expect("the profile reader misread a target path",
           profile_of(pathlib.Path("crates/target/release/libwz_capi_c.so")) == "release")
    # Under WZ_ARTIFACT_ROOT the artifact is the mirrored path below the root,
    # a root whose own name may carry a `target` component.
    expect("the profile reader misread a target path under an artifact root",
           profile_of(pathlib.Path("/srv/target/wz/crates/target/debug/libwz_capi_c.so")) == "debug")
    for bad in ["libwz_capi_c.so", "crates/target/libwz_capi_c.so", "/tmp/x/lib.so",
                "/tmp/x/y/lib.so"]:
        try:
            profile_of(pathlib.Path(bad))
        except Fatal:
            continue
        raise Fatal(f"selftest: a non-profile path was accepted: {bad}")

    # The pin is not vacuous, and every family has a door entry or none.
    expect("the pin is empty and agrees with anything", len(EXPECTED) == 4)
    expect("a pinned family names no profile it is built under", set(REQUIRED_PROFILES) == set(EXPECTED))
    expect("a door is named for a family that is not pinned", set(DOORS) <= set(EXPECTED))
    expect("a pinned revision is not a non-negative integer",
           all(isinstance(r, int) and r >= 0 for r in (v["revision"]() for v in EXPECTED.values())))
    expect("the layouts read off this file's text are not the pin",
           pinned_layouts(pathlib.Path(__file__).read_text(encoding="utf-8"))
           == {family: pin["layout"] for family, pin in EXPECTED.items()})
    expect("a text with no EXPECTED, or one that is no Python, pins a layout",
           pinned_layouts("LAYOUT = {}\n") == {} and pinned_layouts("EXPECTED = {\n") == {})
    expect("a layout that is no literal is read as a pin",
           pinned_layouts('EXPECTED = {"a": {"layout": f()}, "b": {"layout": {"k": True}}}\n')
           == {"b": {"k": True}})

    print("abi-stamp-gate: selftest OK")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    argv = sys.argv[1:]
    try:
        if "--selftest" in argv:
            sys.exit(selftest())
        doors = "--call-doors" in argv
        pairs = [a for a in argv if a != "--call-doors"]
        if not pairs or not all("=" in a for a in pairs):
            print(
                "usage: abi_stamp_gate.py [--call-doors] FAMILY=PATH... | --selftest\n"
                f"  families: {', '.join(sorted(EXPECTED))}; one path per cargo profile, each "
                f"family's required: "
                f"{'; '.join(f'{k} {sorted(v)}' for k, v in sorted(REQUIRED_PROFILES.items()))}",
                file=sys.stderr,
            )
            sys.exit(2)
        sys.exit(run([(a.split("=", 1)[0], pathlib.Path(a.split("=", 1)[1])) for a in pairs], doors))
    except Fatal as e:
        print(f"abi-stamp-gate: FAIL -- {e}", file=sys.stderr)
        sys.exit(1)
