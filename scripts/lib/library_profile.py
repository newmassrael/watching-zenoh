#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R5003 (no register item) -- the profile a release of the C library is compiled by: which library a
record is of, and the refusal of one that is of another (docs/design/release-profile.md).

    library_profile.py --selftest

A record is two tracked files side by side: `<name>.profdata`, what the compiler reads
(`-C profile-use`), and `<name>.json`, its key. The key says what the compiler read when the record
was made, by its content and by no commit: the crates of the library's graph that have a directory
in a tree, each by its files; every other one by its version and the checksum the lock holds; the
toolchain; the target; the features, limits and policies; the configurations; the list of scenes the
record was made from; and the record itself. `capi_library_build.py --profile-record` computes the key
of the library it is about to build and holds the record's to it (`hold`) before anything is compiled:
a field that differs refuses the build and is named, each crate that moved by its own name.

A crate's files are every file under its directory that reaches the compiler of the library or its
build script, its own tests in `src` among them, since no reader of the tree can tell which module a
configuration leaves out: a change of one asks for a new record that would have been the same. A C
source outside every crate's directory is not in the key, for a record weighs no C.

A record is for a GNU/Linux host's library alone. One for Windows is refused until a reading on
Windows is filed that shows its gain, and one for a device always (docs/design/release-profile.md
section 7 and 8).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import re
import sys
import tempfile
from collections.abc import Iterable, Mapping

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_normalization  # noqa: E402  (a crate's sources, and a configuration of rustc's flags)

#: The form of the key's file. A key of another is refused, and is written again with its record.
SCHEMA = 1
#: The fields of a key, in the order they are written and refused in.
FIELDS = ("crates", "locked", "toolchain", "target", "build", "configs", "scenes", "profdata")
#: Those of them that map a name to what it is of, so a refusal names what moved.
NAMED = ("crates", "locked", "configs")
#: The list of scenes a record is made from, beside the records.
SCENES = "scenes.toml"
#: What a refusal ends with: how the record is made again.
def again(name: str) -> str:
    """How the record `name`, by the name of either of its files, is made again."""
    return f"record it again (the action {action(name)} of bx.toml) and commit the record with its key"


def action(name: str) -> str:
    """The action of a workspace's bx.toml that makes the record `name`, by the name of either of its files
    (docs/design/release-profile.md section 6.1): an action's name holds no underscore, which a target's does."""
    return "library-profile-" + pathlib.PurePath(name).stem.replace("_", "-")


#: The directories of a crate that hold no source of the library.
BESIDE_THE_LIBRARY = ("tests", "benches", "examples", "target")
#: A target whose library a release compiles by a record.
RECORDED_TARGET = re.compile(r"-linux-gnu\w*$")


class Refusal(Exception):
    """The record cannot be read, or is not of the library."""


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def files_digest(files: Iterable[tuple[str, pathlib.Path]]) -> str:
    """The digest of `files`, each by its name and its content, in the order of the names. The line
    ends of a checkout are not in it: a text file is read with each written as one newline."""
    out = hashlib.sha256()
    for name, path in sorted(files):
        data = path.read_bytes()
        if b"\0" not in data:
            data = data.replace(b"\r\n", b"\n")
        out.update(f"{name}\0{digest(data)}\n".encode())
    return out.hexdigest()


def crate_files(directory: pathlib.Path) -> list[tuple[str, pathlib.Path]]:
    """The files of the crate at `directory` a build of it reads, each named by its path there: every
    file but those of `BESIDE_THE_LIBRARY` at its root, of a hidden directory, of another crate below
    it, and the prose; the sources generated for it, beside the crates (`GENERATED_FROM_PACKAGE`); and
    the files of other crates its modules name by a `path`."""
    found: list[tuple[str, pathlib.Path]] = []

    def walk(here: pathlib.Path, prefix: str, root: bool) -> None:
        for entry in sorted(here.iterdir()):
            if entry.name.startswith("."):
                continue
            if entry.is_dir():
                if (root and entry.name in BESIDE_THE_LIBRARY) or (entry / "Cargo.toml").is_file():
                    continue
                walk(entry, f"{prefix}{entry.name}/", False)
            elif entry.suffix != ".md":
                found.append((f"{prefix}{entry.name}", entry))

    walk(directory, "", True)
    generated = directory.joinpath(*build_normalization.GENERATED_FROM_PACKAGE, directory.name)
    if generated.is_dir():
        walk(generated, "generated/", False)
    own = {path.resolve() for _, path in found}
    for name, path in list(found):
        if path.suffix != ".rs":
            continue
        for spelled, target in build_normalization.module_files(name, path, "/"):
            if target.resolve() not in own:
                own.add(target.resolve())
                found.append((f"named/{spelled}", target))
    return found


def locked_checksums(lock: str) -> dict[tuple[str, str], str]:
    """The checksum a `Cargo.lock` holds of each package it takes from a registry, by name and version."""
    out: dict[tuple[str, str], str] = {}
    for block in lock.split("[[package]]")[1:]:
        said = dict(re.findall(r'^(name|version|checksum) = "([^"]*)"', block, re.M))
        if "checksum" in said:
            out[(said["name"], said["version"])] = said["checksum"]
    return out


def packages_key(metadata: Mapping, graph: Iterable[tuple[str, str, bool]], lock: str
                 ) -> tuple[dict[str, str], dict[str, str]]:
    """The `crates` and `locked` of the library whose graph is `graph` (`tree_packages`), its packages
    read from `metadata` and the checksums from the lock `lock`: a package of a registry is what the
    lock says it is, any other its files."""
    known = {(p["name"], p["version"]): p for p in metadata.get("packages", [])}
    checksums = locked_checksums(lock)
    crates: dict[str, str] = {}
    locked: dict[str, str] = {}
    for name, version, _ in graph:
        package = known.get((name, version))
        if package is None:
            raise Refusal(f"{name} {version} is in the library's graph and not in its metadata")
        if str(package.get("source") or "").startswith("registry+"):
            if (name, version) not in checksums:
                raise Refusal(f"the lock holds no checksum of {name} {version}")
            locked[f"{name} {version}"] = checksums[(name, version)]
        else:
            crates[f"{name} {version}"] = files_digest(crate_files(pathlib.Path(package["manifest_path"]).parent))
    return crates, locked


def toolchain_line(version: str) -> str:
    """The compiler a `rustc -vV` states, by what decides the code it writes: its release, its commit
    and its LLVM."""
    said = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    missing = [field for field in ("release", "commit-hash", "LLVM version") if field not in said]
    if missing:
        raise Refusal(f"the compiler states no {', '.join(missing)}")
    return f"rustc {said['release']} ({said['commit-hash']}), LLVM {said['LLVM version']}"


def profile_tables(manifest: str) -> str:
    """The `[profile...]` tables of the workspace manifest `manifest`, without comments and blanks: what
    of it the library is compiled by."""
    kept: list[str] = []
    inside = False
    for line in manifest.splitlines():
        stated = line.split("#", 1)[0].strip()
        if stated.startswith("["):
            inside = stated.startswith("[profile.")
        if inside and stated:
            kept.append(stated)
    return "\n".join(kept)


def key_of(*, metadata: Mapping, graph: Iterable[tuple[str, str, bool]], lock: str, rustc: str, target: str,
           build: str, configs: Mapping[str, str], scenes: bytes, profdata: bytes) -> dict:
    """The key of the library (module doc), `configs` the text of each configuration by its name."""
    crates, locked = packages_key(metadata, graph, lock)
    return {"crates": crates, "locked": locked, "toolchain": toolchain_line(rustc), "target": target,
            "build": build,
            "configs": {name: digest(text.replace("\r\n", "\n").encode()) for name, text in configs.items()},
            "scenes": digest(scenes.replace(b"\r\n", b"\n")), "profdata": digest(profdata)}


def key_text(key: Mapping) -> str:
    """The key's file."""
    return json.dumps({"schema": SCHEMA, **{field: key[field] for field in FIELDS}}, indent=1,
                      sort_keys=False) + "\n"


def read_key(text: str, name: str) -> dict:
    """The key the file `name` states, `text` its content; refused where it is none of this form."""
    try:
        stated = json.loads(text)
    except ValueError as err:
        raise Refusal(f"{name} is no key: {err}") from err
    if not isinstance(stated, dict) or stated.get("schema") != SCHEMA:
        raise Refusal(f"{name} is a key of another form, not {SCHEMA}: {again(name)}")
    key = {field: value for field, value in stated.items() if field != "schema"}
    odd = sorted(set(key) ^ set(FIELDS))
    if odd:
        raise Refusal(f"{name} is no key: it misses, or should not hold, {', '.join(odd)}")
    for field in FIELDS:
        if not isinstance(key[field], dict if field in NAMED else str):
            raise Refusal(f"{name} is no key: its {field} is no {'table' if field in NAMED else 'text'}")
    return key


def differences(stated: Mapping, actual: Mapping) -> list[str]:
    """What of the key `stated`, a record's, is not the library's `actual`, a line for each field."""
    out = []
    for field in FIELDS:
        was, now = stated[field], actual[field]
        if was == now:
            continue
        if field not in NAMED:
            out.append(f"{field}: the record is of {was}, the build of {now}")
            continue
        moved = sorted(name for name in was if name in now and was[name] != now[name])
        came = sorted(set(now) - set(was))
        went = sorted(set(was) - set(now))
        said = [f"{word} {', '.join(names)}" for word, names in
                (("moved:", moved), ("came:", came), ("went:", went)) if names]
        out.append(f"{field}: {'; '.join(said)}")
    return out


def hold(record: pathlib.Path, stated: Mapping, actual: Mapping) -> None:
    """Refuse the record `record`, whose key is `stated`, unless it is of the library `actual` names."""
    found = differences(stated, actual)
    if found:
        raise Refusal("\n    ".join([f"the record {record.name} is not of this library", *found, again(record.name)]))


def target_refusal(target: str) -> str | None:
    """Why no library of `target` is compiled by a record, or None where one is."""
    if RECORDED_TARGET.search(target):
        return None
    if "-windows-" in target:
        return (f"no reading on Windows shows what a record gives a {target} library, so none is compiled by one "
                "(docs/design/release-profile.md section 7)")
    return f"a {target} library is compiled by no record (docs/design/release-profile.md section 8)"


class Record:
    """The record at `path`, its `.profdata`, with the key beside it and the list of its scenes."""

    def __init__(self, path: pathlib.Path) -> None:
        if path.suffix != ".profdata":
            raise Refusal(f"{path.name} is no record: a record is a .profdata with its key beside it")
        try:
            self.profdata = path.read_bytes()
            stated = path.with_suffix(".json").read_text(encoding="utf-8")
            self.scenes = (path.parent / SCENES).read_bytes()
        except (OSError, UnicodeDecodeError) as err:
            raise Refusal(f"the record {path} is not whole, its key and {SCENES} beside it: {err}") from err
        self.path = path
        self.stated = read_key(stated, path.with_suffix(".json").name)

    def config(self, out_dir: pathlib.Path, target: str) -> pathlib.Path:
        """The configuration that has every crate built for `target` compiled by the record, in
        `out_dir`: the record is copied there under a name of its content, since cargo compares a flag
        and not the file it names, so another record is another build."""
        out_dir.mkdir(parents=True, exist_ok=True)
        name = f"library-profile-{digest(self.profdata)[:16]}"
        held = out_dir / f"{name}.profdata"
        held.write_bytes(self.profdata)
        if "'" in str(held):
            raise Refusal(f"{held} has a quote in its path, which a TOML literal string cannot hold")
        path = out_dir / f"{name}.{target}.toml"
        path.write_text("# The record a release is compiled by, named with --config (library_profile.py).\n"
                        f"[target.{target}]\nrustflags = ['-C', 'profile-use={held}']\n",
                        encoding="utf-8", newline="\n")
        return path


# ---------------------------------------------------------------------------


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  library-profile selftest FAIL: {name}", file=sys.stderr)

    def refused(call, *why: str) -> bool:
        try:
            call()
        except Refusal as err:
            return all(part in str(err) for part in why)
        return False

    linux = "x86_64-unknown-linux-gnu"
    rustc = "rustc 1.97.0 (abc 2026-01-01)\nrelease: 1.97.0\ncommit-hash: abcdef\nLLVM version: 21.1.0\n"
    lock = ('[[package]]\nname = "a"\nversion = "0.1.0"\n\n[[package]]\nname = "r"\nversion = "1.0.0"\n'
            'source = "registry+https://example.invalid"\nchecksum = "c0"\n')
    manifest = ('[workspace]\nmembers = ["a"]\n[profile.release]\nlto = "fat" # why\n\n[dependencies]\nx = "1"\n'
                '[profile.release.package.a]\nopt-level = 3\n')
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp).resolve()

        def put(rel: str, text: str) -> pathlib.Path:
            path = top / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8", newline="\n")
            return path

        for rel, text in (("crates/a/Cargo.toml", "[package]\n"), ("crates/a/build.rs", "fn main() {}\n"),
                          ("crates/a/src/lib.rs", '#[path = "../../o/src/shared.rs"]\nmod shared;\n'),
                          ("crates/a/src/tests/t.rs", "// unit\n"), ("crates/a/tests/t.rs", "// apart\n"),
                          ("crates/a/README.md", "prose\n"), ("crates/a/target/t.rs", "// built\n"),
                          ("crates/a/.hidden/h.rs", "// hidden\n"), ("crates/a/inner/Cargo.toml", "[package]\n"),
                          ("crates/a/inner/lib.rs", "// another\n"), ("crates/o/src/shared.rs", "// lent\n"),
                          ("out/a/gen.rs", "// made\n")):
            put(rel, text)
        crate = top / "crates" / "a"
        names = [name for name, _ in crate_files(crate)]
        expect("a crate's files are its sources, build script and manifest, its generated sources and the files its "
               "modules name, and no test apart, prose, product or other crate below it",
               sorted(names) == ["Cargo.toml", "build.rs", "generated/gen.rs",
                                 "named/src/../../o/src/shared.rs", "src/lib.rs", "src/tests/t.rs"])
        metadata = {"packages": [
            {"name": "a", "version": "0.1.0", "source": None, "manifest_path": str(crate / "Cargo.toml")},
            {"name": "r", "version": "1.0.0", "source": "registry+https://example.invalid",
             "manifest_path": "/nowhere/r/Cargo.toml"}]}
        graph = [("a", "0.1.0", False), ("r", "1.0.0", True)]
        configs = {"capi-nostd": "[profile.capi-nostd]\n", "workspace": profile_tables(manifest)}

        def key(**changed) -> dict:
            asked = {"metadata": metadata, "graph": graph, "lock": lock, "rustc": rustc, "target": linux,
                     "build": "b0", "configs": configs, "scenes": b"s", "profdata": b"p", **changed}
            return key_of(**asked)

        first = key()
        expect("the workspace's profiles alone are of the library, without their comments",
               configs["workspace"] == '[profile.release]\nlto = "fat"\n[profile.release.package.a]\nopt-level = 3')
        expect("the key names each crate with a directory by its files and each other one by the lock's checksum",
               set(first) == set(FIELDS) and list(first["crates"]) == ["a 0.1.0"]
               and first["locked"] == {"r 1.0.0": "c0"}
               and first["toolchain"] == "rustc 1.97.0 (abcdef), LLVM 21.1.0")
        expect("a key reads back as it was written, and is of its own library",
               read_key(key_text(first), "k") == first and differences(first, key()) == [])
        moved = {}
        for rel in ("crates/a/src/lib.rs", "crates/a/build.rs", "crates/a/Cargo.toml", "out/a/gen.rs",
                    "crates/o/src/shared.rs"):
            path = top / rel
            was = path.read_bytes()
            path.write_bytes(was + b"\n")
            moved[rel] = differences(first, key())
            path.write_bytes(was)
        expect("a file the library is compiled from that changed names its crate, whichever file it is",
               all(found == ["crates: moved: a 0.1.0"] for found in moved.values()))
        for rel in ("crates/a/tests/t.rs", "crates/a/README.md", "crates/a/inner/lib.rs"):
            (top / rel).write_text("changed\n", encoding="utf-8")
        expect("a file no library is compiled from leaves the record standing", differences(first, key()) == [])
        lib_rs = crate / "src" / "lib.rs"
        unix = lib_rs.read_bytes()
        lib_rs.write_bytes(unix.replace(b"\n", b"\r\n"))
        expect("a checkout's line ends are not in the key", differences(first, key()) == [])
        lib_rs.write_bytes(unix)
        other = {**metadata["packages"][0], "name": "b"}
        put("crates/b/Cargo.toml", "[package]\n")
        other["manifest_path"] = str(top / "crates" / "b" / "Cargo.toml")
        wider = {"packages": [*metadata["packages"], other]}
        expect("a crate that came and one that went are named so",
               differences(first, key(metadata=wider, graph=[*graph, ("b", "0.1.0", False)]))
               == ["crates: came: b 0.1.0"]
               and differences(first, key(graph=graph[1:])) == ["crates: went: a 0.1.0"])
        by_field = {
            "locked": key(lock=lock.replace('"c0"', '"c1"')), "toolchain": key(rustc=rustc.replace("21.1.0", "21.1.1")),
            "target": key(target="aarch64-unknown-linux-gnu"), "build": key(build="b1"),
            "configs": key(configs={**configs, "capi-nostd": "[profile.capi-nostd]\nlto = false\n"}),
            "scenes": key(scenes=b"t"), "profdata": key(profdata=b"q")}
        expect("each other field that moved is named, and it alone",
               all(len(found := differences(first, now)) == 1 and found[0].startswith(f"{field}: ")
                   for field, now in by_field.items())
               and set(by_field) | {"crates"} == set(FIELDS))
        expect("a record of another library is refused with every field that moved and how it is made again",
               refused(lambda: hold(top / "x.profdata", first, key(build="b1", profdata=b"q")), "x.profdata",
                       "build: ", "profdata: ", again("x.json")))
        expect("the action that makes a record is named by the record's name, with no underscore",
               action("x86_64-unknown-linux-gnu-mt.profdata") == "library-profile-x86-64-unknown-linux-gnu-mt"
               == action("x86_64-unknown-linux-gnu-mt.json"))
        expect("a package the metadata does not hold and one the lock holds no checksum of are refused",
               refused(lambda: key(graph=[("z", "1.0.0", False)]), "z 1.0.0", "not in its metadata")
               and refused(lambda: key(lock=""), "no checksum of r 1.0.0"))
        expect("a compiler that states no commit is refused", refused(lambda: toolchain_line("release: 1.97.0\n"),
                                                                      "commit-hash, LLVM version"))

        profdata = top / "p" / "lib.profdata"
        profdata.parent.mkdir()
        profdata.write_bytes(b"p\0\r\n")
        expect("a record without its key, or without the list of its scenes, is refused",
               refused(lambda: Record(profdata), "is not whole"))
        put("p/lib.json", key_text(first))
        expect("the list of scenes is part of a record", refused(lambda: Record(profdata), SCENES))
        put(f"p/{SCENES}", "s")
        record = Record(profdata)
        made = record.config(top / "t", linux)
        said = made.read_text(encoding="utf-8")
        held = pathlib.Path(re.search(r"profile-use=([^']+)'", said).group(1))
        expect("a record reaches the compiler by a copy named by its content, in the target's own table",
               record.stated == first and f"[target.{linux}]\n" in said and held.read_bytes() == b"p\0\r\n"
               and digest(b"p\0\r\n")[:16] in held.name)
        profdata.write_bytes(b"other")
        expect("another record is another path, so another build", Record(profdata).config(top / "t", linux) != made)
        expect("a file that is no record is refused", refused(lambda: Record(top / "p" / "lib.json"), "is no record"))
        without = {field: value for field, value in first.items() if field != "build"}
        expect("a key that is none, of another form, short of a field, or with a field of another kind is refused",
               refused(lambda: read_key("{", "k"), "is no key")
               and refused(lambda: read_key(json.dumps({"schema": 0, **first}), "k"), "another form", again("k"))
               and refused(lambda: read_key(json.dumps({"schema": SCHEMA, **without}), "k"), "build")
               and refused(lambda: read_key(json.dumps({"schema": SCHEMA, **first, "crates": "x"}), "k"),
                           "its crates is no table"))
    expect("a GNU/Linux library alone is compiled by a record: Windows until a reading there, a device never",
           target_refusal(linux) is None and target_refusal("i686-unknown-linux-gnu") is None
           and "reading on Windows" in (target_refusal("x86_64-pc-windows-msvc") or "")
           and "no record" in (target_refusal("thumbv7em-none-eabihf") or ""))
    print(f"  library-profile selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="The profile a release of the C library is compiled by (module doc).")
    ap.add_argument("--selftest", action="store_true", required=True)
    ap.parse_args(argv)
    return selftest()


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
