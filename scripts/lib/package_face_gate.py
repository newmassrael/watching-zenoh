#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the face a package implements and the slot its crate takes, held
to the rules that keep a package's crate off wz's structure (docs/design/package-extension-points.md,
sections 1, 2 and 7).

A package hands a wz build values and behaviour through one trait, `Package` of `wz-package-face`,
which its own crate implements in the place of `wz-package-slot`. The build takes that crate by a
cargo patch of the slot's path source on its command line. What keeps
the package's crate from reaching anything of wz but the face is read here, from the tree's text,
with no compiler:

1. The face is a leaf: its manifest declares no dependency of any kind but dev-dependencies, and
   its root is `#![no_std]` and `#![forbid(unsafe_code)]`. With no dependency, no public item of it
   can name a type outside it.
2. Every item of `Package` but the stamp (`FACE_MAJOR`, `FACE_REVISION`) has a default, so a point
   the face gains breaks no package's crate; the stamp has none, so every package states the face it
   was written against.
3. The tree's slot depends on the face alone, by path, and implements `Package` for its `Selected`
   with the stamp alone: the default build is the preset's at every point. Its manifest inherits
   nothing from the workspace, which it is no member of (5).
4. `Cargo.lock` lists the face as the slot's one dependency and the face with none but its
   dev-dependencies (1), which no build of a package has and the lock tells from no other, so a build with
   `--locked` refuses a package crate that depends on anything else. The slot is in the lock as a
   path dependency of the crates that read it (6), not as a member.
5. The workspace's root makes the face a member and excludes the slot, since cargo refuses to put a
   patch in the place of a member and a path dependency under the root is made one unless excluded;
   it excludes `profile-input`, where a package's crate is carried, and no `[patch]` of it names
   the slot: the build's patch is the one.
6. Every crate that reads the slot declares it by its path in the tree, the source the build's
   patch replaces, so every workspace that reaches it resolves it with no row of its own, and
   evaluates the stamp (`wz_package_face::accept::<wz_package_slot::Selected>()`). At least one
   crate reads it: a patch that no crate uses is one cargo warns of and builds without.
7. Each policy whose value `package` hands its answer to the package's crate names an item of
   `Package` (`package_item`, deploy/wz-config.toml), an `Option` whose default is `None`: what the
   build's own check reads to refuse a build that offers the value and has no answer. Each such
   item is named by one policy, so no item of the face is read by nothing.
8. The Kconfig string that names a package's crate (`WZ_PACKAGE_SLOT`, deploy/Kconfig) and the bx
   `[[untracked_input]]` that carries it (`package-slot`) are there together.

## Modes

- `--check`: the checkout; exit 1 with a line a finding.
- `--selftest`: a fixture tree that passes, then one change a rule, each refused.
"""

from __future__ import annotations

import posixpath
import re
import sys
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parents[2]
FACE = "wz-package-face"
SLOT = "wz-package-slot"
FACE_DIR = f"crates/{FACE}"
SLOT_DIR = f"crates/{SLOT}"
STAMP = ("FACE_MAJOR", "FACE_REVISION")
CARRIED = "profile-input"
KCONFIG = "deploy/Kconfig"
DECLARATION = "deploy/wz-config.toml"
KCONFIG_SYMBOL = "WZ_PACKAGE_SLOT"
BX_TOML = "bx.toml"
INPUT_NAME = "package-slot"
INPUT_PATHS = f'["{CARRIED}/{INPUT_NAME}/**"]'
STAMP_CALL = "wz_package_face::accept::<wz_package_slot::Selected>()"

HEADER = re.compile(r"^\s*\[(?P<name>[^\[\]]+)\]\s*(?:#.*)?$")
DEP_TABLE = re.compile(r"^(?:target\.(?:'[^']*'|\"[^\"]*\"|[^.]+)\.)?"
                       r"(?P<kind>dependencies|build-dependencies|dev-dependencies)(?:\.(?P<crate>[A-Za-z0-9_-]+))?$")
KEY = re.compile(r"^\s*(?P<key>[A-Za-z0-9_-]+)\s*=\s*(?P<value>.*?)\s*$")


class Tree:
    """The files a check reads: `read` a path from the root (None when there is none), and `files`
    the paths under a directory."""

    def __init__(self, read: Callable[[str], "str | None"], files: Callable[[str], "list[str]"]):
        self.read = read
        self.files = files


def fs_tree(root: Path) -> Tree:
    def read(path: str) -> str | None:
        p = root / path
        return p.read_text(encoding="utf-8") if p.is_file() else None

    def files(prefix: str) -> list[str]:
        base = root / prefix
        if not base.is_dir():
            return []
        return sorted(p.relative_to(root).as_posix() for p in base.rglob("*")
                      if p.is_file() and "target" not in p.relative_to(root).parts)

    return Tree(read, files)


def dict_tree(files_by_path: dict[str, str]) -> Tree:
    def files(prefix: str) -> list[str]:
        head = prefix.rstrip("/") + "/"
        return sorted(p for p in files_by_path if p.startswith(head))

    return Tree(files_by_path.get, files)


def without_comments(text: str) -> str:
    """Rust source without its comments and attributes."""
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    text = re.sub(r"//[^\n]*", "", text)
    return re.sub(r"#!?\[[^\]]*\]", "", text)


def dependency_entries(manifest: str) -> list[tuple[str, str, str]]:
    """Each dependency a manifest declares: (kind, name, the declaration's text)."""
    out: list[tuple[str, str, str]] = []
    table = None
    for line in manifest.splitlines():
        if line.strip().startswith("#"):
            continue
        head = HEADER.match(line)
        if head:
            table = DEP_TABLE.match(head.group("name").strip())
            if table is not None and table.group("crate"):
                out.append((table.group("kind"), table.group("crate"), "table"))
            continue
        if table is None:
            continue
        if table.group("crate"):
            kind, name, text = out[-1]
            out[-1] = (kind, name, text + "\n" + line.strip())
            continue
        key = KEY.match(line)
        if key:
            out.append((table.group("kind"), key.group("key"), key.group("value")))
    return out


def block_after(text: str, start: int) -> str | None:
    """The text between the brace that opens at or after `start` and the one that closes it."""
    open_at = text.find("{", start)
    if open_at < 0:
        return None
    depth = 0
    for at in range(open_at, len(text)):
        if text[at] == "{":
            depth += 1
        elif text[at] == "}":
            depth -= 1
            if depth == 0:
                return text[open_at + 1:at]
    return None


FN_ITEM = re.compile(r"\s*(?:pub\s+)?(?:const\s+)?(?:unsafe\s+)?fn\b")


def items(body: str) -> list[str]:
    """The items of a trait's or an impl's body, each one string: ended by a `;` at the body's
    depth, or by the block that closes a function's body."""
    out: list[str] = []
    depth = 0
    start = 0
    for at, ch in enumerate(body):
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
            if depth == 0 and ch == "}" and FN_ITEM.match(body[start:]):
                out.append(body[start:at + 1].strip())
                start = at + 1
        elif ch == ";" and depth == 0:
            out.append(body[start:at + 1].strip())
            start = at + 1
    return [item for item in out if item]


def item_name(item: str) -> tuple[str, str] | None:
    """(`const`, `fn` or `type`, its name) of a trait's or an impl's item."""
    m = re.match(r"(?:pub\s+)?(?:const\s+(?=fn\b))?(?:unsafe\s+)?(const|fn|type)\s+([A-Za-z_]\w*)", item)
    return (m.group(1), m.group(2)) if m else None


def has_default(item: str) -> bool:
    kind = item_name(item)
    if kind is None:
        return False
    if kind[0] == "fn":
        return item.endswith("}")
    head = item.split(":", 1)[1] if kind[0] == "const" and ":" in item else item
    return "=" in head.replace("=>", "").replace("->", "")


def package_items(lib: str) -> dict[str, str] | None:
    """The items of the face's `Package` by name, or None where the source has no such trait."""
    code = without_comments(lib)
    at = re.search(r"\bpub\s+trait\s+Package\b", code)
    body = block_after(code, at.end()) if at else None
    if body is None:
        return None
    return {kind[1]: item for item in items(body) for kind in [item_name(item)] if kind}


OPTIONAL_ITEM = re.compile(r"const\s+\w+\s*:\s*Option\s*<.*>\s*=\s*None\s*;", re.S)


def point_findings(tree: Tree) -> list[str]:
    """Rule 7. A policy's row is read as the lines of its table, so a key of another table that
    names an item is no policy's."""
    named: dict[str, list[str]] = {}
    for table in re.split(r"^\[", tree.read(DECLARATION) or "", flags=re.M):
        if not table.startswith("[policy]]"):
            continue
        item = re.search(r'^package_item = "([^"]*)"', table, re.M)
        if item:
            pid = re.search(r'^id = "([^"]*)"', table, re.M)
            named.setdefault(item.group(1), []).append(pid.group(1) if pid else "?")
    have = package_items(tree.read(f"{FACE_DIR}/src/lib.rs") or "") or {}
    out: list[str] = []
    for item, policies in named.items():
        if len(policies) > 1:
            out.append(f"{DECLARATION}: {' and '.join(policies)} both take Package::{item}; an item answers "
                       "one policy")
        if item not in have:
            out.append(f"{DECLARATION}: {policies[0]} takes Package::{item}, which the face does not have")
        elif not OPTIONAL_ITEM.fullmatch(have[item]):
            out.append(f"{FACE_DIR}/src/lib.rs: `Package::{item}`, which {policies[0]} takes, is no "
                       "`Option` whose default is `None`, so no build can tell a package that answers it")
    for item in have:
        if item not in STAMP and item not in named:
            out.append(f"{FACE_DIR}/src/lib.rs: no policy takes `Package::{item}` (`package_item` in "
                       f"{DECLARATION}), so a package that states it changes nothing")
    return out


def face_findings(tree: Tree) -> list[str]:
    out: list[str] = []
    manifest = tree.read(f"{FACE_DIR}/Cargo.toml")
    lib = tree.read(f"{FACE_DIR}/src/lib.rs")
    if manifest is None or lib is None:
        return [f"{FACE_DIR}: no crate (Cargo.toml and src/lib.rs): the face a package implements is not there"]
    for kind, name, _ in dependency_entries(manifest):
        if kind != "dev-dependencies":
            out.append(f"{FACE_DIR}/Cargo.toml: the face declares a dependency ({kind} {name}); it is a leaf, "
                       "so no item of it can name a type outside it")
    for attribute in ("#![no_std]", "#![forbid(unsafe_code)]"):
        if attribute not in lib:
            out.append(f"{FACE_DIR}/src/lib.rs: the face's root is not {attribute}")
    code = without_comments(lib)
    at = re.search(r"\bpub\s+trait\s+Package\b", code)
    body = block_after(code, at.end()) if at else None
    if body is None:
        return out + [f"{FACE_DIR}/src/lib.rs: no `pub trait Package`"]
    named: dict[str, str] = {}
    for item in items(body):
        kind = item_name(item)
        if kind is None:
            out.append(f"{FACE_DIR}/src/lib.rs: an item of `Package` that is no const, fn or type: {item[:60]!r}")
            continue
        named[kind[1]] = item
    for stamp in STAMP:
        if stamp not in named:
            out.append(f"{FACE_DIR}/src/lib.rs: `Package` has no {stamp}: a package must state the face it "
                       "was written against")
        elif has_default(named[stamp]):
            out.append(f"{FACE_DIR}/src/lib.rs: `Package::{stamp}` has a default: every package must state it")
    for name, item in named.items():
        if name not in STAMP and not has_default(item):
            out.append(f"{FACE_DIR}/src/lib.rs: `Package::{name}` has no default, so a package's crate "
                       "written before it no longer builds: every item but the stamp has one")
    return out


def slot_findings(tree: Tree) -> list[str]:
    out: list[str] = []
    manifest = tree.read(f"{SLOT_DIR}/Cargo.toml")
    lib = tree.read(f"{SLOT_DIR}/src/lib.rs")
    if manifest is None or lib is None:
        return [f"{SLOT_DIR}: no crate (Cargo.toml and src/lib.rs): the place a package's crate takes is not there"]
    normal = [(kind, name, text) for kind, name, text in dependency_entries(manifest) if kind != "dev-dependencies"]
    if [(kind, name) for kind, name, _ in normal] != [("dependencies", FACE)]:
        out.append(f"{SLOT_DIR}/Cargo.toml: the slot declares {[name for _, name, _ in normal]}; it depends on "
                   f"{FACE} alone")
    elif f'path = "../{FACE}"' not in normal[0][2]:
        out.append(f"{SLOT_DIR}/Cargo.toml: the slot does not name {FACE} by its path in the tree")
    if re.search(r"^\s*(?:[A-Za-z0-9_-]+\.)?workspace\s*=\s*true\b|\bworkspace\s*=\s*true\s*}", manifest, re.M):
        out.append(f"{SLOT_DIR}/Cargo.toml: the slot inherits from the workspace, which it is no member of; "
                   "it states its own fields")
    code = without_comments(lib)
    at = re.search(r"\bimpl\s+(?:wz_package_face::)?Package\s+for\s+Selected\b", code)
    body = block_after(code, at.end()) if at else None
    if body is None:
        return out + [f"{SLOT_DIR}/src/lib.rs: no `impl Package for Selected`"]
    stated = sorted(kind[1] for kind in (item_name(item) for item in items(body)) if kind)
    if stated != sorted(STAMP):
        out.append(f"{SLOT_DIR}/src/lib.rs: the tree's slot states {stated}; it states the stamp alone "
                   f"({', '.join(STAMP)}), so every point is the preset's")
    return out


def lock_packages(lock: str) -> dict[str, list[str]]:
    """The packages of a Cargo.lock by name, each with the names of its dependencies (a version or a
    source after a name dropped)."""
    out: dict[str, list[str]] = {}
    for block in lock.split("[[package]]")[1:]:
        name = re.search(r'^name = "([^"]+)"', block, re.M)
        if name is None:
            continue
        deps_text = re.search(r"^dependencies = \[(.*?)\]", block, re.M | re.S)
        out[name.group(1)] = re.findall(r'^\s*"([^" ]+)', deps_text.group(1), re.M) if deps_text else []
    return out


def lock_findings(tree: Tree) -> list[str]:
    lock = tree.read("Cargo.lock")
    if lock is None:
        return ["Cargo.lock: not there"]
    packages = lock_packages(lock)
    out: list[str] = []
    if packages.get(SLOT) != [FACE]:
        out.append(f"Cargo.lock: {SLOT} depends on {packages.get(SLOT)}; the lock holds it to {FACE} alone, so "
                   "a build with --locked refuses a package crate that depends on more")
    declared = dependency_entries(tree.read(f"{FACE_DIR}/Cargo.toml") or "")
    tests = ({name for kind, name, _ in declared if kind == "dev-dependencies"}
             - {name for kind, name, _ in declared if kind != "dev-dependencies"})
    linked = None if FACE not in packages else [name for name in packages[FACE] if name not in tests]
    if linked != []:
        out.append(f"Cargo.lock: {FACE} depends on {linked}; it is a leaf")
    return out


def section(text: str, name: str) -> str | None:
    lines = text.splitlines()
    for at, line in enumerate(lines):
        head = HEADER.match(line)
        if head and head.group("name").strip() == name:
            body = []
            for rest in lines[at + 1:]:
                if HEADER.match(rest) or rest.startswith("[["):
                    break
                body.append(rest)
            return "\n".join(body)
    return None


def root_findings(tree: Tree) -> list[str]:
    root = tree.read("Cargo.toml")
    if root is None:
        return ["Cargo.toml: not there"]
    out: list[str] = []
    members = re.search(r"^members = \[(.*?)^\]", root, re.M | re.S)
    listed = re.findall(r'^\s*"([^"]+)"', members.group(1), re.M) if members else []
    if FACE_DIR not in listed:
        out.append(f"Cargo.toml: {FACE_DIR} is no member of the workspace")
    if SLOT_DIR in listed:
        out.append(f"Cargo.toml: {SLOT_DIR} is a member of the workspace; cargo refuses to put a patch in "
                   "the place of a member, so no build could link a package's crate")
    exclude = re.search(r"^exclude = \[([^\]]*)\]", root, re.M)
    excluded = re.findall(r'"([^"]+)"', exclude.group(1)) if exclude else []
    if CARRIED not in excluded:
        out.append(f"Cargo.toml: the workspace does not exclude {CARRIED}, where a package's crate is carried")
    if SLOT_DIR not in excluded:
        out.append(f"Cargo.toml: the workspace does not exclude {SLOT_DIR}, so the crates that read it by "
                   "path make it a member")
    for name in patch_sections(root):
        if re.search(rf"^\s*{SLOT}\s*=", section(root, name) or "", re.M):
            out.append(f"Cargo.toml: [{name}] names {SLOT}; the slot is patched by the build that links a "
                       "package, on its command line, and by nothing of the tree")
    return out


def patch_sections(text: str) -> list[str]:
    return [m.group("name").strip() for m in (HEADER.match(line) for line in text.splitlines())
            if m and m.group("name").strip().startswith("patch.")]


def reader_findings(tree: Tree) -> list[str]:
    out: list[str] = []
    readers = []
    for path in tree.files("crates"):
        if not path.endswith("/Cargo.toml") or path.count("/") != 2:
            continue
        crate_dir = path[: -len("/Cargo.toml")]
        if crate_dir == SLOT_DIR:
            continue
        for kind, name, text in dependency_entries(tree.read(path) or ""):
            if name != SLOT:
                continue
            readers.append(crate_dir)
            named = re.search(r'\bpath\s*=\s*"([^"]+)"', text)
            if named is None or posixpath.normpath(posixpath.join(crate_dir, named.group(1))) != SLOT_DIR:
                out.append(f"{path}: {SLOT} is not declared by its path in the tree ({SLOT_DIR}), the source "
                           "the build's patch puts a package's crate in the place of")
            if kind != "dev-dependencies":
                sources = "".join(without_comments(tree.read(p) or "")
                                  for p in tree.files(f"{crate_dir}/src") if p.endswith(".rs"))
                if STAMP_CALL not in re.sub(r"\s", "", sources):
                    out.append(f"{crate_dir}: reads {SLOT} and does not evaluate the stamp "
                               f"(`const _: () = {STAMP_CALL};`)")
    if not readers:
        out.append(f"no crate reads {SLOT}: a build's patch of it would be one cargo warns of and builds "
                   "without")
    return out


def carry_findings(tree: Tree) -> list[str]:
    out: list[str] = []
    if not re.search(rf"^config {KCONFIG_SYMBOL}$", tree.read(KCONFIG) or "", re.M):
        out.append(f"{KCONFIG}: no `config {KCONFIG_SYMBOL}`, the string that names a package's crate")
    declared = re.search(rf'^\[\[untracked_input\]\]\nname = "{INPUT_NAME}"\npaths = (\[[^\]]*\])$',
                         tree.read(BX_TOML) or "", re.M)
    if declared is None:
        out.append(f"{BX_TOML}: no `[[untracked_input]]` named {INPUT_NAME}, which carries a package's crate "
                   "to a run on another machine")
    elif declared.group(1) != INPUT_PATHS:
        out.append(f"{BX_TOML}: {INPUT_NAME} carries {declared.group(1)}, not {INPUT_PATHS}")
    return out


def findings(tree: Tree) -> list[str]:
    return (root_findings(tree) + face_findings(tree) + slot_findings(tree) + lock_findings(tree)
            + reader_findings(tree) + point_findings(tree) + carry_findings(tree))


def fixture() -> dict[str, str]:
    return {
        "Cargo.toml": (
            f'[workspace]\nexclude = ["vendor", "third-party", "profile-input", "{SLOT_DIR}"]\nmembers = [\n'
            f'    "{FACE_DIR}",\n    "crates/reader",\n]\n\n'
            '[patch.crates-io]\nring = { path = "third-party/ring" }\n'),
        "Cargo.lock": (f'[[package]]\nname = "{FACE}"\nversion = "0.1.0"\n\n'
                       f'[[package]]\nname = "{SLOT}"\nversion = "0.1.0"\ndependencies = [\n "{FACE}",\n]\n'),
        f"{FACE_DIR}/Cargo.toml": f'[package]\nname = "{FACE}"\n\n[lints]\nworkspace = true\n',
        f"{FACE_DIR}/src/lib.rs": (
            "#![no_std]\n#![forbid(unsafe_code)]\n/// The face.\npub trait Package {\n"
            "    /// The major.\n    const FACE_MAJOR: u16;\n    const FACE_REVISION: u32;\n"
            "    const HOOK: Option<fn(u8) -> u8> = None;\n}\n"),
        f"{SLOT_DIR}/Cargo.toml": (f'[package]\nname = "{SLOT}"\n\n[dependencies]\n'
                                   f'{FACE} = {{ path = "../{FACE}" }}\n'),
        f"{SLOT_DIR}/src/lib.rs": ("pub struct Selected;\nimpl wz_package_face::Package for Selected {\n"
                                   "    const FACE_MAJOR: u16 = wz_package_face::MAJOR;\n"
                                   "    const FACE_REVISION: u32 = wz_package_face::REVISION;\n}\n"),
        "crates/reader/Cargo.toml": (f'[package]\nname = "reader"\n\n[dependencies]\n'
                                     f'{FACE} = {{ path = "../{FACE}" }}\n{SLOT} = {{ path = "../{SLOT}" }}\n'),
        "crates/reader/src/lib.rs": f"const _: () = {STAMP_CALL};\n",
        DECLARATION: ('[[policy]]\nid = "point"\nchoices = ["own", "package"]\npackage_item = "HOOK"\n\n'
                      '[policy.original_default]\nzenoh-pico = "own"\n'),
        KCONFIG: f'config {KCONFIG_SYMBOL}\n\tstring "The package crate"\n',
        BX_TOML: f'[[untracked_input]]\nname = "{INPUT_NAME}"\npaths = {INPUT_PATHS}\n',
    }


def selftest() -> int:
    failed = 0

    def expect(what: str, files: dict[str, str], needle: str | None) -> None:
        nonlocal failed
        found = findings(dict_tree(files))
        ok = found == [] if needle is None else any(needle in f for f in found)
        if not ok:
            failed += 1
            print(f"FAIL {what}: {found}")

    def changed(path: str, old: str, new: str) -> dict[str, str]:
        files = fixture()
        if old not in files[path]:
            raise AssertionError(f"the fixture's {path} holds no {old!r}")
        files[path] = files[path].replace(old, new)
        return files

    def without(path: str) -> dict[str, str]:
        files = fixture()
        del files[path]
        return files

    face_lib = f"{FACE_DIR}/src/lib.rs"
    face_toml = f"{FACE_DIR}/Cargo.toml"
    slot_lib = f"{SLOT_DIR}/src/lib.rs"
    slot_toml = f"{SLOT_DIR}/Cargo.toml"
    face_path = f'{{ path = "../{FACE}" }}'
    expect("the fixture passes", fixture(), None)
    expect("a tree with no face is refused", without(face_lib), "the face a package implements")
    expect("a tree with no slot is refused", without(slot_lib), "the place a package's crate takes")
    expect("a face with a dependency is refused",
           changed(face_toml, "[lints]", '[dependencies]\nlibc = "0.2"\n\n[lints]'),
           "declares a dependency (dependencies libc)")
    expect("a face with a target's dependency is refused",
           changed(face_toml, "[lints]", "[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n\n[lints]"),
           "declares a dependency (dependencies libc)")
    expect("a face with a dependency in a table of its own is refused",
           changed(face_toml, "[lints]", '[dependencies.libc]\nversion = "0.2"\n\n[lints]'),
           "declares a dependency (dependencies libc)")
    expect("a face's dev-dependency is no finding",
           changed(face_toml, "[lints]", '[dev-dependencies]\nx = { path = "../x" }\n\n[lints]'), None)
    expect("a face that is not no_std is refused", changed(face_lib, "#![no_std]\n", ""), "is not #![no_std]")
    expect("a face that allows unsafe code is refused", changed(face_lib, "#![forbid(unsafe_code)]\n", ""),
           "forbid(unsafe_code)")
    item = "const HOOK: Option<fn(u8) -> u8> = None;"
    expect("a constant without a default is refused", changed(face_lib, " = None;", ";"),
           "`Package::HOOK` has no default")
    expect("a function without a body is refused",
           changed(face_lib, item, "fn hook(a: u8) -> Option<u8>;"), "`Package::hook` has no default")
    expect("an item a policy takes that no build can ask for an answer is refused",
           changed(face_lib, item, "fn HOOK(a: u8) -> Option<u8> {\n        let _ = a;\n        None\n    }"),
           "is no `Option` whose default is `None`")
    expect("an item a policy takes that answers by default is refused",
           changed(face_lib, item, "const HOOK: Option<u8> = Some(1);"), "is no `Option` whose default")
    expect("a policy that takes an item the face does not have is refused",
           changed(DECLARATION, '"HOOK"', '"HOOKS"'), "takes Package::HOOKS, which the face does not have")
    expect("an item no policy takes is refused", changed(DECLARATION, 'package_item = "HOOK"\n', ""),
           "no policy takes `Package::HOOK`")
    expect("an item named outside a policy's row is named by none",
           changed(DECLARATION, 'package_item = "HOOK"\n\n[policy.original_default]\n',
                   '\n[policy.original_default]\npackage_item = "HOOK"\n'), "no policy takes `Package::HOOK`")
    expect("an item two policies take is refused",
           changed(DECLARATION, "[policy.original_default]",
                   '[[policy]]\nid = "other"\npackage_item = "HOOK"\n\n[policy.original_default]'),
           "point and other both take Package::HOOK")
    expect("a stamp with a default is refused",
           changed(face_lib, "const FACE_REVISION: u32;", "const FACE_REVISION: u32 = 1;"),
           "`Package::FACE_REVISION` has a default")
    expect("a face without the stamp is refused", changed(face_lib, "    const FACE_MAJOR: u16;\n", ""),
           "has no FACE_MAJOR")
    expect("a comment that reads like an item is no item", changed(face_lib, "/// The major.", "// const X: u8;"),
           None)
    expect("a slot with a second dependency is refused",
           changed(slot_toml, f"{FACE} = {face_path}\n",
                   f'{FACE} = {face_path}\nwz-session-core = {{ path = "../wz-session-core" }}\n'),
           f"depends on {FACE} alone")
    expect("a slot that names the face by version is refused", changed(slot_toml, face_path, '"0.1.0"'),
           "by its path in the tree")
    expect("a slot that states a point is refused",
           changed(slot_lib, "REVISION;\n}", "REVISION;\n    const HOOK: Option<fn(u8) -> u8> = Some(u8::not);\n}"),
           "states the stamp alone")
    expect("a slot that implements nothing is refused",
           changed(slot_lib, "impl wz_package_face::Package for Selected", "impl Selected"),
           "no `impl Package for Selected`")
    expect("a lock that gives the slot a second dependency is refused",
           changed("Cargo.lock", f' "{FACE}",\n]', f' "{FACE}",\n "wz-session-core",\n]'),
           f"Cargo.lock: {SLOT} depends on")
    expect("a lock that gives the face a dependency is refused",
           changed("Cargo.lock", f'name = "{FACE}"\nversion = "0.1.0"\n',
                   f'name = "{FACE}"\nversion = "0.1.0"\ndependencies = [\n "libc",\n]\n'),
           f"Cargo.lock: {FACE} depends on")
    # The lock names what the face's tests link beside what it links: red if the first is a finding, or hides the second.
    tested = changed(face_toml, "[lints]", '[dev-dependencies]\nx = { path = "../x" }\n\n[lints]')
    for what, listed, needle in (("holds what its tests link", ' "x",\n', None),
                                 ("and a dependency beside it is refused", ' "libc",\n "x",\n', f"{FACE} depends on ['libc']")):
        expect(f"a lock of the face {what}", {**tested, "Cargo.lock": tested["Cargo.lock"].replace(
            f'name = "{FACE}"\nversion = "0.1.0"\n', f'name = "{FACE}"\nversion = "0.1.0"\ndependencies = [\n{listed}]\n')}, needle)
    # Red if a name the face's tests link is let by where a build of the face links it too.
    for table in ("dependencies", "build-dependencies"):
        expect(f"a lock of the face that holds what its tests and its [{table}] both name is refused", {
            **tested, face_toml: tested[face_toml].replace("[lints]", f'[{table}]\nx = {{ path = "../x" }}\n\n[lints]'),
            "Cargo.lock": tested["Cargo.lock"].replace(f'name = "{FACE}"\nversion = "0.1.0"\n',
                                                       f'name = "{FACE}"\nversion = "0.1.0"\ndependencies = [\n "x",\n]\n')},
               f"Cargo.lock: {FACE} depends on ['x']")
    expect("a lock without the face is refused",
           changed("Cargo.lock", f'[[package]]\nname = "{FACE}"\nversion = "0.1.0"\n\n', ""), f"{FACE} depends on None")
    expect("a workspace that patches the slot is refused",
           changed("Cargo.toml", 'ring = { path = "third-party/ring" }\n',
                   f'ring = {{ path = "third-party/ring" }}\n{SLOT} = {{ path = "{SLOT_DIR}" }}\n'),
           f"[patch.crates-io] names {SLOT}")
    expect("a workspace that does not exclude the carried crate is refused",
           changed("Cargo.toml", ', "profile-input"', ""), "does not exclude profile-input")
    expect("a face that is no member is refused", changed("Cargo.toml", f'    "{FACE_DIR}",\n', ""),
           f"{FACE_DIR} is no member")
    expect("a slot that is a member is refused",
           changed("Cargo.toml", f'    "{FACE_DIR}",\n', f'    "{FACE_DIR}",\n    "{SLOT_DIR}",\n'),
           f"{SLOT_DIR} is a member of the workspace")
    expect("a slot the workspace does not exclude is refused",
           changed("Cargo.toml", f', "{SLOT_DIR}"]', "]"), f"does not exclude {SLOT_DIR}")
    expect("a slot that inherits a field from the workspace is refused",
           changed(slot_toml, f'name = "{SLOT}"\n', f'name = "{SLOT}"\nversion.workspace = true\n'),
           "inherits from the workspace")
    expect("a slot that inherits a dependency from the workspace is refused",
           changed(slot_toml, face_path, "{ workspace = true }"), "inherits from the workspace")
    # Out of the members, the slot is held to the face in the one lock by the crates that read it
    # by path (6), whose graph the lock records: a lock that lost the slot is refused.
    expect("a lock that no longer holds the slot is refused",
           changed("Cargo.lock", f'\n[[package]]\nname = "{SLOT}"\nversion = "0.1.0"\ndependencies = [\n "{FACE}",\n]\n', ""),
           f"Cargo.lock: {SLOT} depends on None")
    reader_slot = f'{SLOT} = {{ path = "../{SLOT}" }}'
    expect("a reader that names the slot by version is refused",
           changed("crates/reader/Cargo.toml", reader_slot, f'{SLOT} = "0.1.0"'), "not declared by its path")
    expect("a reader that names a slot outside the tree's is refused",
           changed("crates/reader/Cargo.toml", reader_slot, f'{SLOT} = {{ path = "../../{CARRIED}/{SLOT}" }}'),
           "not declared by its path")
    expect("a reader that names the slot by git is refused",
           changed("crates/reader/Cargo.toml", reader_slot, f'{SLOT} = {{ git = "https://example.invalid/x" }}'),
           "not declared by its path")
    expect("a reader that does not evaluate the stamp is refused",
           changed("crates/reader/src/lib.rs", STAMP_CALL, "()"), "does not evaluate the stamp")
    expect("a stamp in a comment is no stamp",
           changed("crates/reader/src/lib.rs", f"const _: () = {STAMP_CALL};", f"// {STAMP_CALL}"),
           "does not evaluate the stamp")
    expect("a tree where no crate reads the slot is refused",
           changed("crates/reader/Cargo.toml", reader_slot + "\n", ""), "no crate reads")
    expect("a tree without the Kconfig string is refused",
           changed(KCONFIG, f"config {KCONFIG_SYMBOL}", "config X"), f"no `config {KCONFIG_SYMBOL}`")
    expect("a tree without the carried input is refused",
           changed(BX_TOML, f'name = "{INPUT_NAME}"', 'name = "x"'), f"named {INPUT_NAME}")
    expect("a carried input of other paths is refused",
           changed(BX_TOML, INPUT_PATHS, f'["{CARRIED}/*.toml"]'), f"{INPUT_NAME} carries")
    print(f"package-face selftest: {'FAIL' if failed else 'PASS'} ({failed} failed)")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        found = findings(fs_tree(ROOT))
        for finding in found:
            print(f"package-face: {finding}")
        print(f"package-face: {'FAIL' if found else 'PASS'} ({len(found)} finding(s))")
        return 1 if found else 0
    print("usage: package_face_gate.py --check | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
