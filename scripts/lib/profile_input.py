#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the profile a library is built from, as every tool that builds one takes it.

A profile is a Kconfig fragment whose header names its base original. It is given one of two ways:

- `--profile ID`, one registered in this tree (`configs/profiles/<ID>.conf`), the combinations wz's
  own lanes build;
- `--profile-file PATH`, one kept outside it (`<ID>.conf`). Which of wz's extensions a shipped
  library turns on is the input of the repository that ships it, as the library's name is. The file is
  read as a registered profile is and named by its stem, so a stem that names a registered profile or
  is the word of a preset's package is refused: one name never says two builds. What a library that
  ships may not carry (`shipped_findings`) is refused in such a build, as `wz_config.py --check`
  refuses it in a registered release profile.

The tools that take both, all by `given`: `pico_windows_package.py --build`, `wz_package.py`,
`ship_image.py build` (this reading by the packager of the tree it measures) and, for the package arm
of `scripts/pico-compare.sh`, `perf_matrix.py package-include` beside `wz_package.py`. The record each
leaves names a profile file by its name and the digest of its bytes (`record`).

## A run on another machine

bx sends a run the files of this tree, so a path outside it names nothing there. The file goes as a
declared input of the run (`[[untracked_input]]` `profile-file` of bx.toml): `--carry PATH` writes its
bytes to `profile-input/<ID>.conf` of this checkout, which git ignores, and prints that path, the same
on both sides. bx sends it by its content and holds the far side to it:

    bx --untracked-inputs profile-file -- python3 scripts/lib/wz_package.py ... \\
        --profile-file "$(python3 scripts/lib/profile_input.py --carry PATH)"

## Modes

- `--said (--profile ID | --profile-file PATH)`: print the profile in words, its name first and a
  file's digest after it (`scripts/pico-compare.sh`); a refusal is printed on standard error and
  exits 2.
- `--carry PATH [--abi ABI]`: as above; a file whose header the resolver refuses, or with `--abi` one
  built through another ABI (`pico` for the Windows package runs), is refused and nothing is written.
- `--selftest`
"""

from __future__ import annotations

import hashlib
import pathlib
import re
import sys
import tempfile
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import wz_config  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
PROFILE_ID_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
#: The originals a package is made as the own default build in wz of (`--preset`): those built
#: through the pico ABI.
PRESETS = tuple(original for original, abi in wz_config.BASE_ABI.items() if abi == "pico")
#: The options that name a profile, in the order a usage line gives them.
REGISTERED, FILE = OPTIONS = ("--profile", "--profile-file")
#: Where `--carry` puts a profile file in this checkout, and the name bx.toml declares it by.
CARRIED_DIR = "profile-input"
CARRIED_INPUT = "profile-file"


class Refusal(Exception):
    """A profile that will not be built from."""


@dataclass(frozen=True)
class Profile:
    """A profile to build from: its name, its file, the bytes of it and whether it is registered."""

    id: str
    path: pathlib.Path
    source: bytes
    registered: bool

    @property
    def sha256(self) -> str:
        return hashlib.sha256(self.source).hexdigest()

    @property
    def said(self) -> str:
        """The profile in words: a registered one by its name, whose content the tree's commit says,
        and a file by its name and the digest of its bytes."""
        return self.id if self.registered else f"{self.id} (profile file, sha256 {self.sha256})"


def preset_word(original: str, with_features: tuple[str, ...] | list[str] = ()) -> str:
    """The word a package's name gives the own default build in wz of `original`, with the features
    `--with` added to it named after it."""
    return f"{original}-preset" + "".join(f"-with-{feature}" for feature in with_features)


def name_refusal(profile: str) -> str | None:
    """Why `profile` cannot name a profile's build, or None: a name that is no word list, or that a
    preset package's name gives its build (`preset_word`), is refused, so a package's name tells the
    two apart."""
    if not PROFILE_ID_RE.match(profile):
        return f"`{profile}` is not the name of a profile (lower-case words joined by single dashes)"
    if profile in {preset_word(original) for original in PRESETS}:
        return f"`{profile}` is the word of a preset package's name, not a profile's"
    return None


def file_refusal(path: pathlib.Path) -> str | None:
    """Why the file `path` cannot be `--profile-file`'s profile, or None: it is a profile
    (`<ID>.conf`, a file), its stem a name `name_refusal` takes, and that name is no registered
    profile's, so one package name never says two builds."""
    if path.suffix != ".conf" or not path.is_file():
        return f"`{path}` is no profile file (a file `<ID>.conf`)"
    refused = name_refusal(path.stem)
    if refused:
        return refused
    if (wz_config.PROFILES / path.name).is_file():
        return (f"`{path.stem}` is the name of a registered profile (configs/profiles/{path.name}); "
                "a profile kept outside this tree takes a name of its own")
    return None


def registered(profile: str) -> Profile:
    """The registered profile `profile`. A name `name_refusal` refuses, and one of no file, is refused."""
    refused = name_refusal(profile)
    if refused:
        raise Refusal(refused)
    path = wz_config.PROFILES / f"{profile}.conf"
    if not path.is_file():
        known = sorted(p.stem for p in wz_config.PROFILES.glob("*.conf"))
        raise Refusal(f"no registered profile `{profile}` (known: {', '.join(known)}); a profile kept "
                      f"outside this tree is given by its file with {FILE}")
    return Profile(profile, path, path.read_bytes(), True)


def kept_outside(path: pathlib.Path) -> Profile:
    """The profile of the file `path`. One `file_refusal` refuses is refused."""
    refused = file_refusal(path)
    if refused:
        raise Refusal(refused)
    return Profile(path.stem, path, path.read_bytes(), False)


def option_of(value: str) -> str:
    """The option of `OPTIONS` the value of an option that takes a profile either way stands for: a
    file's name ends in `.conf`, which no registered profile's can (`PROFILE_ID_RE`), so one value
    never says both."""
    return FILE if value.endswith(".conf") else REGISTERED


def given(option: str, value: str) -> Profile:
    """The profile the option `option` (`OPTIONS`) names with `value`."""
    if option == REGISTERED:
        return registered(value)
    if option == FILE:
        return kept_outside(pathlib.Path(value))
    raise Refusal(f"`{option}` names no profile ({', '.join(OPTIONS)})")


def shipped_findings(profile: str, features: list[str], table: dict) -> list[str]:
    """What a profile kept outside this tree may not put into a pico library that ships, held as
    `wz_config.py --check` holds the release profiles registered here: a feature that links `std`
    (`wz_config.release_std_only_findings`) and wz's test doors (`wz_config.TEST_DOORS`), named or
    reached through another feature of `features` (`table` is the ABI crate's)."""
    out = wz_config.release_std_only_findings({profile: features}, table)
    if wz_config.TEST_DOORS in wz_config.enabled_features(table, features):
        out.append(f"profile {profile} builds the pico library with `{wz_config.TEST_DOORS}`, wz's "
                   "test doors, which no library that ships carries")
    return out


def refuse_unshippable(profile: Profile, features: list[str], table: dict) -> None:
    """Refuse the pico library of `features` a profile file resolves to when no library that ships
    may be it (`shipped_findings`, whose `table` it is); a registered profile is held by
    `wz_config.py --check`."""
    if profile.registered:
        return
    findings = shipped_findings(profile.id, features, table)
    if findings:
        raise Refusal("; ".join(findings))


def record(profile: Profile) -> dict | None:
    """What a product's record says of a profile file: its name and the digest of its bytes. None for
    a registered profile, whose content the commit the record names holds."""
    return None if profile.registered else {"name": f"{profile.id}.conf", "sha256": profile.sha256}


def abi_refusal(profile: Profile, abi: str | None = None) -> str | None:
    """Why no library is built of `profile`, or None: a header `wz_config.check_preset_header` refuses
    (no `# wz-preset: 1` line, another catalogue, a base that is no original), as the resolver refuses
    it (`wz_config.resolve`), and, where `abi` is named, a base built through another ABI
    (`wz_config.BASE_ABI`). The one judgement of the two for a profile taken before its build reads it: by `carry`, by the run
    bx sends a carried file to, and by the package that resolves it."""
    if abi is not None and abi not in wz_config.BASE_ABI.values():
        return f"`{abi}` is no ABI ({', '.join(sorted(set(wz_config.BASE_ABI.values())))})"
    try:
        text = profile.source.decode("utf-8")
    except UnicodeDecodeError:
        return f"profile {profile.id} is not UTF-8 text"
    problems = wz_config.check_preset_header(wz_config.load_decl(), profile.id, text)
    if problems:
        return "; ".join(problems)
    built = wz_config.BASE_ABI[wz_config.preset_header(text)["base"]]
    if abi is not None and built != abi:
        return f"profile {profile.id} is built through the {built} ABI; this build is the {abi} ABI's"
    return None


def carry(path: pathlib.Path, root: pathlib.Path = ROOT, abi: str | None = None) -> str:
    """The bytes of the profile file `path` at the place of `root` bx sends a declared input from; that
    place from `root`. A file `abi_refusal` refuses, for `abi` where it is named, is refused before
    anything is written, so a run is not sent a profile its build would refuse."""
    profile = kept_outside(path)
    refused = abi_refusal(profile, abi)
    if refused:
        raise Refusal(refused)
    place = f"{CARRIED_DIR}/{profile.id}.conf"
    (root / CARRIED_DIR).mkdir(exist_ok=True)
    (root / place).write_bytes(profile.source)
    return place


# -- selftest ---------------------------------------------------------------------------------


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    def refused(what: str, words: str, call) -> None:
        try:
            got = call()
        except Refusal as err:
            expect(f"{what} is refused, naming {words}", words in str(err), str(err))
        else:
            failures.append(f"{what} is not refused: {got!r}")

    release = wz_config.PACKAGE_PICO_PROFILE
    named = given(REGISTERED, release.stem)
    expect("a registered profile is its file of this tree, said by its name alone",
           (named.path, named.source, named.registered, named.said, record(named))
           == (release, release.read_bytes(), True, release.stem, None), named.said)
    expect("every registered profile has a name the option takes",
           [p.stem for p in wz_config.PROFILES.glob("*.conf") if name_refusal(p.stem)] == [])
    refused("a profile nobody registered", "no registered profile", lambda: given(REGISTERED, "no-such"))
    refused("a path given as a registered profile's name", "not the name of a profile",
            lambda: given(REGISTERED, f"../profiles/{release.stem}"))
    refused("a preset's word", "preset package", lambda: given(REGISTERED, preset_word(PRESETS[0])))
    refused("an option that names no profile", "names no profile", lambda: given("--preset", PRESETS[0]))
    expect("an option that takes either reads a name as a registered profile and `<ID>.conf` as a file",
           [option_of(value) for value in (release.stem, f"{release.stem}.conf", "profile-input/a.conf", "a/b")]
           == [REGISTERED, FILE, FILE, REGISTERED]
           and [p.stem for p in wz_config.PROFILES.glob("*.conf") if option_of(p.stem) != REGISTERED] == [])

    with tempfile.TemporaryDirectory(prefix="wz-profile-input-") as tmp:
        outside = pathlib.Path(tmp) / "outside"
        outside.mkdir()
        kept = outside / "pkg-release.conf"
        kept.write_bytes(release.read_bytes())
        profile = given(FILE, str(kept))
        digest = hashlib.sha256(release.read_bytes()).hexdigest()
        expect("a profile file is named by its stem and recorded by the digest of its bytes",
               (profile.id, profile.registered, record(profile))
               == ("pkg-release", False, {"name": "pkg-release.conf", "sha256": digest}), record(profile))
        expect("a profile file is said with its digest", digest in profile.said, profile.said)
        for name, words in (("not-a-profile.txt", "no profile file"), ("Bad_Name.conf", "not the name of a profile"),
                            (f"{preset_word(PRESETS[0])}.conf", "preset package"),
                            (release.name, "registered profile")):
            (outside / name).write_text("", encoding="utf-8")
            refused(f"the profile file {name}", words, lambda name=name: given(FILE, str(outside / name)))
        refused("a profile file that is not there", "no profile file", lambda: given(FILE, str(outside / "absent.conf")))

        # The carried copy holds the bytes of the file it was made from, at a place that says the same
        # profile, and a second carry of a changed file replaces it.
        tree = pathlib.Path(tmp) / "tree"
        tree.mkdir()
        place = carry(kept, tree)
        carried = kept_outside(tree / place)
        expect("a carried profile is the file's own, at the declared place",
               place == f"{CARRIED_DIR}/pkg-release.conf" and (carried.id, carried.sha256) == (profile.id, profile.sha256),
               place)
        kept.write_bytes(release.read_bytes() + b"# changed\n")
        expect("a changed file is carried again under another digest",
               carry(kept, tree) == place and kept_outside(tree / place).sha256 == given(FILE, str(kept)).sha256
               != profile.sha256)
        refused("a file that is no profile is not carried", "no profile file", lambda: carry(outside / "absent.conf", tree))

        # Red when a profile whose header the resolver refuses is carried, so the run it is sent to is
        # refused only once its build reads it, or when a carry for the pico ABI takes another ABI's.
        text = release.read_text(encoding="utf-8")
        other = next(base for base, abi in wz_config.BASE_ABI.items() if abi != "pico")
        expect("the release profile names its base in the line a carry's test rewrites", "# base: zenoh-pico\n" in text)
        (outside / "no-header.conf").write_text("CONFIG_WZ_ROLE_PEER=y\n", encoding="utf-8")
        (outside / "other-base.conf").write_text(text.replace("# base: zenoh-pico\n", f"# base: {other}\n", 1),
                                                 encoding="utf-8")
        refused("a profile with no header is not carried", "no `# wz-preset: 1` line",
                lambda: carry(outside / "no-header.conf", tree))
        refused("a profile with no header is not carried for the pico ABI", "no `# wz-preset: 1` line",
                lambda: carry(outside / "no-header.conf", tree, "pico"))
        expect("a refused carry leaves nothing at its place", not (tree / CARRIED_DIR / "no-header.conf").exists())
        refused("a carry for the pico ABI of a profile built through another",
                f"built through the {wz_config.BASE_ABI[other]} ABI", lambda: carry(outside / "other-base.conf", tree, "pico"))
        expect("a refused carry for the pico ABI leaves nothing at its place",
               not (tree / CARRIED_DIR / "other-base.conf").exists())
        expect("a carry for no ABI in particular takes a profile of any",
               carry(outside / "other-base.conf", tree) == f"{CARRIED_DIR}/other-base.conf")
        expect("a carry for the pico ABI takes a profile built through it", carry(kept, tree, "pico") == place)
        refused("a carry for an ABI there is none of", "no ABI", lambda: carry(kept, tree, "rust"))

        # A feature table of the crate's shape: each feature to what it turns on.
        std = wz_config.STD_ONLY_PICO_FEATURES[0]
        pico_table = {"query": [], wz_config.TEST_DOORS: [], "doors": [wz_config.TEST_DOORS],
                      **{feature: [] for feature in wz_config.STD_ONLY_PICO_FEATURES}}
        expect("a shipped build takes neither wz's test doors nor a feature that links std",
               shipped_findings("p", ["query"], pico_table) == []
               and "test doors" in " ".join(shipped_findings("p", ["doors"], pico_table))
               and f"`{std}`" in " ".join(shipped_findings("p", [std], pico_table)))
        refuse_unshippable(profile, ["query"], pico_table)
        refuse_unshippable(named, [wz_config.TEST_DOORS], pico_table)
        refused("a profile file's library with wz's test doors", "test doors",
                lambda: refuse_unshippable(profile, [wz_config.TEST_DOORS], pico_table))

    # bx sends the carried file only as bx.toml declares it, and git must ignore it there.
    declared = wz_config.read_decl_toml((ROOT / "bx.toml").read_text(encoding="utf-8")).get("untracked_input", [])
    expect("bx.toml declares the carried profile as a run's input, by its name and its place",
           [d.get("paths") for d in declared if d.get("name") == CARRIED_INPUT] == [[f"{CARRIED_DIR}/*.conf"]], declared)
    expect("git ignores the place a profile is carried to",
           f"/{CARRIED_DIR}/" in (ROOT / ".gitignore").read_text(encoding="utf-8").splitlines())

    for failure in failures:
        print(f"profile_input selftest: FAIL {failure}")
    print(f"profile_input selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    try:
        if len(argv) == 3 and argv[0] == "--said":
            print(given(argv[1], argv[2]).said)
            return 0
        if len(argv) in (2, 4) and argv[0] == "--carry" and argv[2:3] in ([], ["--abi"]):
            print(carry(pathlib.Path(argv[1]), abi=argv[3] if len(argv) == 4 else None))
            return 0
    except (Refusal, OSError) as err:
        print(f"profile-input: REFUSED -- {err}", file=sys.stderr)
        return 2
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
