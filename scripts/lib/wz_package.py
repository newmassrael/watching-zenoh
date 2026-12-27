#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R3521 (no register item) -- the entry of `docs/target-build-contract.md`: build for a platform,
describe what was built.

    wz_package.py --platform ID --artifact ID... --out DIR [--cargo-profile release|debug]
                  [--profile ID | --profile-file PATH] [--capability ID...]
                  [--node ID | --node-file PATH]
                  [--first-link DIR | --run-text LIST --run-text-record FILE]
                  [--profile-record RECORD]
    wz_package.py --verify DIR
    wz_package.py --sdk-bundle-check ID
    wz_package.py --write-fixtures | --check-fixtures | --record-measured DIR
    wz_package.py --selftest
    wz_package.py ... --print-cargo-argv
                  the cargo commands that run would make, one JSON object a line ({"cwd", "env",
                  "argv"}), and run none (scripts/lib/preflight_shapes.py reads them)

`package` (the default) builds the named artifacts for the platform with cargo, copies each into
`DIR/lib` or `DIR/bin` (a package build with its debug information taken off, `strip_debug`, and a
shared library its symbol table too; a C library is built by the packaging rule, in the package form
of its platform, its relative relocations packed only where the oldest C library the platform states
loads them and its linker writes them (`library_form`), and held to `shipped_names.py`),
measures every file from its own bytes (`elf_facts`) and writes `DIR/wz-target-manifest.json`: the
one file a deployment tool reads. `--verify` is the gate on it: it re-measures every artifact the
manifest names and compares, so a manifest that no longer says what the files are is a finding.

`--cargo-profile release` (the default) is the package build: an artifact of the crates
workspace is built with its packaging profile (`SHIP_PROFILE`, fat LTO, one codegen unit) and not
with `release`, that workspace's thin-LTO build of daily work; a node, a package of a workspace of
its own, with that workspace's `release`. `debug` is the dev profile.

## Fixtures (step 7)

`deploy/fixtures/manifests/` is a conformance corpus a consumer's reader and `--verify` are both held
to: synthetic packages made here (valid ones, and each with one defect, at the level a reader sees it:
`shape`, `manifest` or `files`), measured manifests of real builds, and an `index.json` of verdicts.
`--check-fixtures` (in the selftest) holds the corpus to what the entry makes now.

## Bundling (T5)

A NEEDED is `system` when the platform row assumes every device of its kind has it, and `bundled`
when the row lists it in `bundle_from_sdk`: the SDK ships it for applications to carry and a device
may lack it. The entry then copies the file the platform's linker finds into `DIR/lib/<SONAME>`,
measures it, and does the same for what it needs in turn, so the package's closure is closed. The
manifest's `bundled` lists each with its own measurements, and the artifact's NEEDED entry names the
file. `--sdk-bundle-check ID` reads every library a row bundles from the SDK in the environment,
whether or not an artifact needs it today (Layer C1sp runs it where the SDK is).

## What it refuses, and why that is an exit and not a warning (T10)

A refusal writes NO manifest and removes the directory it made: a tool that reads a half-described
artifact would install it. It refuses a platform it has no statement for (a platform that does not
state `os_provides` and `system_assumed` is unassessed), a missing toolchain variable (named, so
the caller sees which), a build whose capabilities ask for a facility the platform does not give
(naming the capability), a NEEDED nobody assumed and nothing bundles (naming the library), a
library to bundle that the SDK does not have or that is another library than its name says, and a
stamp whose family is not the artifact's.

## A node declaration as an input

An artifact whose row says `input = "node"` is built from a node declaration
(`docs/target-build-contract.md` 5b): a registered one (`deploy/nodes/ID.toml`) named with `--node
ID`, whose tracked generated constants must be current, or a file a consumer wrote, given with
`--node-file PATH` and generated into the build's own directory. Both are validated the same way
before anything is built. The build takes the declaration's features and budgets, and the file's
facts note carries the node's id and the digest of the declaration. The package carries the
declaration itself (`node/<id>.toml`, the manifest's `inputs`), and `--verify` resolves it from those
bytes and holds the node file to it with no tree consulted: a node is identified by the digest of what
it was built from, so a file built from another declaration is a finding. The artifact row states the
operating systems its port exists for (`os`), and a platform outside them is refused by name.

## A profile as an input

A library is built by its ABI's original configuration, or by a profile: one registered in this tree
(`--profile ID`, `configs/profiles/ID.conf`) or one kept outside it (`--profile-file PATH`), whose
repository packages the library. Both are read by `profile_input.py`, as every tool that builds one
reads them, which refuses a file that takes a registered profile's name and a pico library no
package may carry, and says how a run on another machine is given the file. The package of a
profile file carries the file (`profile/<id>.conf`, the manifest's `inputs`), so the manifest names
the digest of what it was built from and `--verify` resolves the recorded profile from those bytes
with no other repository consulted; a registered profile's content is the commit's.

## A C library laid out by a run

On a GNU/Linux platform the package form lays the C library's code out by a plan of its own build
(docs/design/rss-parity.md section 7.6): its first link, run against wz's cells under the tracer
(`capi_library_build.own_plan`, `scripts/pico-compare.sh package-plan`, its probe compiled against
the headers of that build), and the same compilation linked again by that plan (by `cargo rustc`, so
no dependency is compiled again). The trace runs on the host, so a package for another GNU/Linux
triple is laid out by the plan of the same build for the host, whose functions it places by their
names. The plan is kept by its key under the target directory, so a second build of the same tree
links by the plan the first made. A missing tracer, a plan not made, and a link the plan does not
lay out (`run_text.py same` and `check`) each fail the build: no package library is linked in the
linker's own order in its place.
`--first-link DIR` packages the first link and copies it to DIR as cargo made it, with the symbols
the packaged file has not: the link a trace of a deployment's own programs is made on
(`scripts/host-bench/perf_matrix.py lay-out-external` makes the list of such a trace).
`--run-text LIST` lays that first link out by LIST in the place of the plan and packages the second link
where it holds the first link's functions at their sizes and LIST lays it out, the first link
otherwise: which one was packaged, the list's digest and why are written to the JSON file
`--run-text-record` names, outside the package, and a first link packaged in its place is printed.
DIR and FILE lie outside the package. `--first-link` and `--run-text` are each refused for an artifact
that is no C library, and on a platform whose package form lays out no code.

## A C library compiled by a record of its runs

`--profile-record RECORD` has the pico C library compiled by RECORD (docs/design/release-profile.md), whose key
is held to the library this build is of before anything is compiled (`capi_library_build.record_config`): a
record of another library is refused by what moved. The package carries the record's key
(`record/<name>.json`, the manifest's `inputs`), which names the record by its digest and the library by what
the compiler read, so a package says what its library was compiled by; one that carries none was compiled by
no record. Every build that is measured is of that kind. It is refused with `--cargo-profile debug`, for an
artifact that is no pico C library, and with `--print-cargo-argv`, since its configuration is a file the build
writes.

## A capability turned on over the build

`--capability ID` turns one capability on over the build each library is resolved to (its ABI's
defconfig, or the profile), in the library of each ABI it reaches and no other, as a line
`CONFIG_<symbol>=y` merged last would; an executable is built as before. The features of each
library record it, as they record every build. It is how a package carries a door its defconfig
leaves off for a judge that holds runs to that door (Layer C1st), while the package a deployer
receives and the size ledgers stay the defconfig's. A capability the declaration does not have, one
that reaches none of the libraries named, or one the build already has on is refused: the library
would be the one built without the word, and its size would be read as the capability's.
`--print-cargo-argv` prints the features each build of a comparison resolves to before any is made.

## Under an artifact root

With `WZ_ARTIFACT_ROOT` set (scripts/lib/artifact-root.sh) a run writes nothing into the checkout,
which a consumer may mount read-only: every cargo build names its target directory at that
directory's place under the root (`build_target_dir`), the packaging rule's files go there too, the
bytecode of the modules it imports goes under the root, and `--out`, `--first-link` or
`--run-text-record` inside the checkout is refused before anything is built.

## What it does not do

A profile builds the libraries only: it resolves to an ABI's features, which an
executable has no mapping for. A native build (the platform's triple is the compiler's host) is built without
`--target`, so it shares the workspace's own build directory; a cross build passes it.

Exit 0 on success, 2 on a refusal, 1 on a failed `--verify` or a failure of the entry itself.
"""

from __future__ import annotations

import copy
import functools
import hashlib
import json
import os
import argparse
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import types
from collections.abc import Mapping
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
# Under an artifact root the bytecode of the modules imported below goes under the root, as
# scripts/lib/artifact-root.sh has it (`PYTHONPYCACHEPREFIX`), and not beside them in the checkout:
# set before the first of them is imported, so the variable is read here by its name, which the
# selftest holds to `artifact_root.ENV`.
_ROOT_SPELLED = os.environ.get("WZ_ARTIFACT_ROOT", "")
if sys.pycache_prefix is None and os.path.isabs(_ROOT_SPELLED):
    sys.pycache_prefix = os.path.join(os.path.normpath(_ROOT_SPELLED), ".pycache")
import build_normalization  # noqa: E402  (the packaging rule of a packaged C library)
import capi_library_build  # noqa: E402  (how a C library's build names its target)
import decl_toml  # noqa: E402
import elf_facts  # noqa: E402
import instrumentation  # noqa: E402  (what an image shows of a build that is no product)
import pico_windows_package  # noqa: E402  (zenoh-pico's headers and a build's config.h, one render for both packages)
import profile_input  # noqa: E402  (the one reading of a profile, registered or kept outside this tree)
import run_text  # noqa: E402  (the list a C library's code is laid out by, and its checks)
import shipped_names  # noqa: E402  (the check of what a packaged C library holds)
import unwind_debug_frame  # noqa: E402  (the frame descriptions a release-form C library's debug file keeps)
import wz_config  # noqa: E402
import wz_node  # noqa: E402
import library_profile  # noqa: E402  (the record a release is compiled by)
from artifact_root import ENV as ARTIFACT_ROOT_ENV  # noqa: E402  (the one rule of where products are)
from artifact_root import artifact, artifact_dir, root_set  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
MANIFEST_NAME = "wz-target-manifest.json"
# The profile of the crates workspace a package's build is made with (Cargo.toml: fat
# LTO, one codegen unit), and not `release`, that workspace's thin-LTO build of daily work. A node
# is a package of a workspace of its own, whose `release` is already its packaging build.
SHIP_PROFILE = "ship"
# A package artifact is ONE build with its line tables (`ship_debug_env`), and the package carries
# that build with its debug information taken off (`strip_debug`): the code a deployer receives is
# the code the line tables describe, which the size ledger reads its areas from
# (scripts/lib/size_ledger_gate.py), with no second build beside it whose code could differ (a build
# with line tables next to one without them was measured to differ in its code). The debug
# information is kept beside the build's output, `<file>` + `DEBUG_SUFFIX`, where a debugger finds it
# by the build id the packaged file keeps; the package itself carries only what its manifest names.
SHIP_DEBUG = "line-tables-only"
DEBUG_SUFFIX = ".debug"
# `bundled` (the libraries copied from the SDK, T5) was added within schema 1: an added key changes
# the meaning of none, and a reader ignores a key it does not know (T7).
MANIFEST_SCHEMA = 1

TOP_KEYS = ["schema", "catalog_version", "built_from", "platform", "profile", "toolchain", "system_assumed",
            "bundled", "inputs", "artifacts", "headers"]
# `headers` (the files under INCLUDE_DIR a program compiles against) was added within schema 1, as
# `bundled` was: a manifest an entry wrote before it has every other key and is read as one that
# carries no header, which a package holding a pico library may not (`manifest_header_findings`).
HEADERLESS_TOP_KEYS = TOP_KEYS[:-1]
HEADER_KEYS = ["path", "sha256", "size"]
# Where a package of a pico library carries the headers a C program compiles against it (`-I include`),
# the config.h of the library's build among them, and the ones a package of one holds at the least.
INCLUDE_DIR = "include"
CONFIG_H = f"{INCLUDE_DIR}/zenoh-pico/config.h"
REQUIRED_HEADERS = (f"{INCLUDE_DIR}/zenoh-pico.h", CONFIG_H, f"{INCLUDE_DIR}/zext.h")
BUNDLED_KEYS = ["soname", "path", "sha256", "size", "elf"]
# An input the package carries beside what was built from it: a node declaration, under `node/`, a
# profile kept outside this tree, under `profile/`, and the key of the record a C library was compiled
# by, under `record/`, so the package says what it was made from in bytes a reader can hold the built
# file to with no tree.
INPUT_KEYS = ["kind", "id", "path", "sha256", "size"]
NODE_INPUT, PROFILE_INPUT, RECORD_INPUT = "node-declaration", "profile", "compile-record"
# `features` is the feature list each ABI's library is built with under the profile, on that ABI's
# engine; an ABI whose build the profile refuses has no entry.
PROFILE_KEYS = ["id", "base", "capabilities", "features", "limits"]
BUILT_FROM_KEYS = ["commit", "tree_clean"]
PLATFORM_KEYS = ["id", "triple", "os", "libc", "network_stack", "support", "strongest_green_lane"]
TOOLCHAIN_KEYS = ["rustc", "cc", "sdk"]
ARTIFACT_KEYS = ["id", "name", "kind", "path", "sha256", "size", "elf", "abi", "provides", "features",
                 "resolved_features", "device_requires", "requires", "may_require", "unassessed_features"]
# What an entry wrote before `requires` and `may_require` were added within schema 1 (T9): the same
# keys without the two, a bound that is not split. A reader takes the whole of such a
# `device_requires` as what a run may ask. A package built before the split is of this form, and an
# entry writes the other; the synthetic `host-unsplit-bound` fixture holds the form now that every
# measured record has been recorded again in the split one.
UNSPLIT_ARTIFACT_KEYS = [k for k in ARTIFACT_KEYS if k not in ("requires", "may_require")]
ELF_KEYS = ["class", "machine", "linking", "interpreter", "soname", "runpath", "rpath", "needed", "os_floor"]
FLOOR_KEYS = ["glibc", "android_api_note", "symbol_version_tags"]


# The entry will not describe this build: one class with the profile's, so a profile no build is made
# from is refused where every other refusal is said.
Refusal = profile_input.Refusal


# ---------------------------------------------------------------------------
# What a built file is, from its bytes and the declaration
# ---------------------------------------------------------------------------


def declaration_path(node_id: str) -> str:
    """Where a node declaration lies in the package: under `node`, by the node's id, which is the
    name the declaration's own `[node] id` must match."""
    return f"node/{node_id}.toml"


def input_entry(view: dict) -> dict:
    """The manifest's entry for the declaration a node was built from, from the bytes the build read."""
    return {"kind": NODE_INPUT, "id": view["id"], "path": declaration_path(view["id"]),
            "sha256": view["declaration_sha256"], "size": len(view["source"])}


def profile_path(profile_id: str) -> str:
    """Where a profile kept outside this tree lies in the package: under `profile`, by its name."""
    return f"profile/{profile_id}.conf"


def profile_entry(profile: profile_input.Profile) -> dict:
    """The manifest's entry for the profile file a library was built by, from the bytes the build read."""
    return {"kind": PROFILE_INPUT, "id": profile.id, "path": profile_path(profile.id),
            "sha256": profile.sha256, "size": len(profile.source)}


def record_path(name: str) -> str:
    """Where the key of the record a C library was compiled by lies in the package: under `record`, by
    the record's name."""
    return f"record/{name}.json"


def record_findings(key: bytes, name: str, manifest: dict, decl: dict) -> list[str]:
    """What of the key `key` of the record `name` a package carries does not say what a library of the
    package `manifest` was compiled by."""
    try:
        stated = library_profile.read_key(key.decode("utf-8"), record_path(name))
    except (UnicodeDecodeError, library_profile.Refusal) as err:
        return [str(err)]
    out = []
    if stated["target"] != manifest["platform"]["triple"]:
        out.append(f"it is of a {stated['target']} library, and the package is for {manifest['platform']['triple']}")
    compiled = {row["id"] for row in decl["artifacts"] if takes_record(row)}
    if not compiled & {art["id"] for art in manifest["artifacts"]}:
        out.append("the package carries it and nothing in it is compiled by a record")
    return out


def record_entry(name: str, key: bytes) -> dict:
    """The manifest's entry for the key `key` of the record `name` a C library was compiled by."""
    return {"kind": RECORD_INPUT, "id": name, "path": record_path(name),
            "sha256": hashlib.sha256(key).hexdigest(), "size": len(key)}


#: Where each kind of input lies in the package, from its id.
INPUT_PATHS = {NODE_INPUT: declaration_path, PROFILE_INPUT: profile_path, RECORD_INPUT: record_path}


def bundled_path(soname: str) -> str:
    """Where a bundled library lies in the package: under `lib`, by its SONAME, which is the name the
    loader looks for."""
    return f"lib/{soname}"


def classify_needed(needed: list[str], platform: dict, who: str) -> list[dict]:
    """Every NEEDED as `system` (assumed by the platform row), `bundled` (a library the row bundles
    from the SDK, named by the file it becomes in the package), or a refusal naming the library."""
    out = []
    for soname in needed:
        if soname in platform["system_assumed"]:
            out.append({"soname": soname, "provided_by": "system"})
        elif soname in platform.get("bundle_from_sdk", []):
            out.append({"soname": soname, "provided_by": "bundled", "artifact": bundled_path(soname)})
        else:
            raise Refusal(f"{who} needs {soname}, which the platform does not assume and nothing bundles: "
                          "name it in the platform's system_assumed (every device of the kind has it) or "
                          "bundle_from_sdk (the SDK ships it and a device may lack it)")
    return out


def elf_object(measured: dict, platform: dict, who: str) -> dict:
    return {
        "class": measured["class"],
        "machine": measured["machine"],
        "linking": measured["linking"],
        "interpreter": measured["interpreter"],
        "soname": measured["soname"],
        "runpath": measured["runpath"],
        "rpath": measured["rpath"],
        "needed": classify_needed(measured["needed"], platform, who),
        "os_floor": {
            "glibc": measured["glibc_floor"],
            "android_api_note": measured["android_api_note"],
            "symbol_version_tags": measured["symbol_version_tags"],
        },
    }


def provides_of(decl: dict, row: dict, features: list[str], measured: dict) -> list[dict]:
    """The roles a built artifact provides: a role whose feature is off is absent."""
    out = []
    for role in decl["roles"]:
        if role["artifact"] != row["id"]:
            continue
        need = role.get("needs_feature")
        if need is not None and need not in features:
            continue
        entry: dict = {"role": role["id"]}
        via = {}
        for key, name in (("via_argument", "argument"), ("via_kind", "kind"), ("via_key", "key")):
            if key in role:
                via[name] = role[key]
        if via:
            entry["via"] = via
        for name in ([role["facts_list"]] if "facts_list" in role else role.get("facts_lists", [])):
            lists = measured["facts"]
            if lists is None or name not in lists:
                raise Refusal(f"{row['id']} provides {role['id']} but its file has no facts list "
                              f"`{name}`: it was not built with the facts note")
            entry[name] = lists[name]
        out.append(entry)
    return out


def executable_requires(decl: dict, platform: dict, row: dict,
                        resolved: dict[str, list[str]]) -> tuple[list[str] | None, list[str]]:
    """An executable's facilities from its assessed packages and the features cargo resolved for it.

    `None` is UNKNOWN (an enabled feature nobody assessed), with those features named beside it.
    A facility the platform lacks is a refusal naming the packages and features that ask for it.
    """
    needs, unassessed = wz_config.resolve_package_needs(decl, resolved, row["package"])
    provided = set(platform["os_provides"])
    rows = {(r["package"], r["feature"]): set(r["os_needs"]) for r in decl["package_features"]}
    present = {p["package"]: set(p["os_needs"]) for p in decl["assessed_packages"]
               if p["package"] in resolved or p["package"] == row["package"]}
    for facility in sorted(set(decl["os_base"]) | {f for s in rows.values() for f in s}
                           | {f for s in present.values() for f in s}):
        if facility in provided:
            continue
        asking = [p for p, s in sorted(present.items()) if facility in s]
        asking += [f"{p}/{f}" for (p, f), s in sorted(rows.items())
                   if facility in s and f in resolved.get(p, [])]
        if facility in decl["os_base"]:
            asking.insert(0, "base")
        if asking:
            raise Refusal(f"{row['id']} may ask for {facility}, which platform {platform['id']} does not "
                          f"provide (asked by {', '.join(asking)})")
    return needs, unassessed


def device_requires(decl: dict, platform: dict, row: dict, features: list[str]) -> list[str] | None:
    """The facilities a library may ask for: what its capabilities may ask, and what its ABI surface
    asks whatever they are (its own package's `[[assessed_package]]` row, when it has one, as an
    executable's own package does). A facility the platform lacks is a refusal naming who asks.
    (An executable's come from `executable_requires`.)"""
    on = {f for f in features if f in decl["caps"]}
    asks = wz_config.os_needs_of(decl, on)
    for assessed in decl["assessed_packages"]:
        if assessed["package"] == row["package"]:
            for facility in assessed["os_needs"]:
                asks.setdefault(facility, []).append(row["package"])
    provided = set(platform["os_provides"])
    gaps = {facility: who for facility, who in asks.items() if facility not in provided}
    if gaps:
        why = "; ".join(f"{facility} (asked by {', '.join(who)})" for facility, who in sorted(gaps.items()))
        raise Refusal(f"{row['id']} may ask for facilities platform {platform['id']} does not provide: {why}")
    return sorted(asks)


def node_of_file(row: dict, measured: dict, features: list[str], declarations: dict[str, dict]) -> dict:
    """The declaration a node-built executable says it was built from, among those the caller holds.

    The file's facts note carries the node's id and the digest of the declaration it was generated
    from. A declaration is identified by that digest, not by a name: `declarations` maps a digest to
    the resolved declaration (the build's own input when packaging, the copy the package carries when
    verifying), so a file built from any other declaration describes a node the package does not
    declare. The id must be that declaration's, and the features the build used the ones it asks for.
    """
    lists = measured["facts"] or {}
    for name in ("node_id", "declaration_sha256"):
        if len(lists.get(name, [])) != 1:
            raise Refusal(f"{row['id']} is built from a node declaration and its facts note has no single "
                          f"`{name}`: it was not built by this entry")
    node_id, built = lists["node_id"][0], lists["declaration_sha256"][0]
    view = declarations.get(built)
    if view is None:
        raise Refusal(f"{row['id']} was built from declaration {built[:12]} of `{node_id}`, and the package "
                      "carries no declaration with that digest: the file describes a node nobody declares")
    if view["id"] != node_id:
        raise Refusal(f"{row['id']} says it is the node `{node_id}`, and declaration {built[:12]} is the "
                      f"node `{view['id']}`")
    # Cargo lists the package's `default` feature among those it enabled, whatever it contains.
    chosen = sorted(set(features) - {"default"})
    if chosen != sorted(view["features"]):
        raise Refusal(f"{row['id']} was built with the features {chosen}, the declaration of "
                      f"`{node_id}` asks for {sorted(view['features'])}")
    return view


def node_requires(platform: dict, row: dict, node: dict) -> tuple[list[str], list[str]]:
    """What a node asks of a device, on every run and on some: its target's own needs and the
    sockets its endpoints' schemes use, and what a group may list (`wz_node.view_of`). A facility
    the platform lacks is a refusal naming the node."""
    asked = sorted(set(node["requires"]) | set(node["may_require"]))
    lacking = [f for f in asked if f not in platform["os_provides"]]
    if lacking:
        raise Refusal(f"{row['id']} (the node `{node['id']}`) asks for {', '.join(lacking)}, which platform "
                      f"{platform['id']} does not provide")
    return node["requires"], node["may_require"]


def split_requires(decl: dict, upper: list[str] | None) -> tuple[list[str], list[str] | None]:
    """A host build's facilities as `requires` (the `[os] always` every run asks for and cannot go
    on without) and `may_require` (the rest of the upper bound `upper`, `None` when it is UNKNOWN).

    `requires` is known whatever is unassessed: an unassessed feature can only add to what a run
    may ask, and `always` is asked by the runtime before any feature is reached.
    """
    requires = sorted(decl["os_always"])
    return requires, (None if upper is None else sorted(set(upper) - set(requires)))


def requires_findings(where: str, art: dict) -> list[str]:
    """What breaks the three lists' invariant (T9): `requires` is a list, `may_require` a list
    disjoint from it or `None`, `device_requires` their union or `None` exactly with
    `may_require`, and `unassessed_features` non-empty exactly when they are `None`."""
    req, may, union, unassessed = (art["requires"], art["may_require"], art["device_requires"],
                                   art["unassessed_features"])
    if not isinstance(req, list) or req != sorted(set(req)):
        return [f"{where}: requires is not a sorted list of distinct facilities"]
    if may is None or union is None:
        if may is not None or union is not None:
            return [f"{where}: one of may_require and device_requires is null and the other is not"]
        if not unassessed:
            return [f"{where}: may_require is unknown and no unassessed feature says why"]
        return []
    out = []
    if not isinstance(may, list) or may != sorted(set(may)):
        out.append(f"{where}: may_require is not a sorted list of distinct facilities")
    elif set(req) & set(may):
        out.append(f"{where}: {sorted(set(req) & set(may))} are in both requires and may_require")
    elif union != sorted(set(req) | set(may)):
        out.append(f"{where}: device_requires {union} is not requires and may_require together")
    if unassessed:
        out.append(f"{where}: device_requires is known and unassessed_features is not empty")
    return out


def artifact_entry(decl: dict, platform: dict, row: dict, relpath: str, blob: bytes, features: list[str],
                   resolved: dict[str, list[str]] | None = None,
                   declarations: dict[str, dict] | None = None) -> dict:
    """The manifest's entry for one built file, from its bytes: the same call serves `package`
    (which writes it) and `--verify` (which compares it). A file built under coverage or a sanitizer is
    refused by what it holds (`instrumentation.marks`).

    `resolved` is the features cargo enabled in each package of the build (a build fact, recorded
    in the manifest for the assessed packages only, so a re-measurement can recompute from it).
    `declarations` are the node declarations the package carries, by digest (`node_of_file`).
    """
    measured = elf_facts.describe(blob)
    held = instrumentation.marks((section.name for section in elf_facts.sections(blob)),
                                 elf_facts.imported_symbols(blob))
    if held:
        raise Refusal(f"{row['id']}'s file was built instrumented (it holds {', '.join(held)}), and a package carries what "
                      "runs, with no counters or checks of a test build")
    for_tests = sorted(package for package, on in (resolved or {}).items()
                       if wz_config.TEST_SUPPORT_FEATURE in on)
    if for_tests:
        raise Refusal(f"{row['id']}'s build has `{wz_config.TEST_SUPPORT_FEATURE}` on in {', '.join(for_tests)}, "
                      "which tests alone turn on")
    stamp = measured["abi_stamp"]
    if stamp["family"] != row["family"]:
        raise Refusal(f"{row['id']}'s stamp says family {stamp['family']!r}, not {row['family']!r}")
    features = sorted(features)
    kept = {p["package"]: sorted(set(resolved[p["package"]])) for p in decl["assessed_packages"]
            if p["package"] in (resolved or {})}
    if row.get("input") == "node":
        node = node_of_file(row, measured, features, declarations or {})
        required, may, unassessed = *node_requires(platform, row, node), []
    else:
        if row["kind"] == "executable":
            upper, unassessed = executable_requires(decl, platform, row, kept)
        else:
            upper, unassessed = device_requires(decl, platform, row, features), []
        required, may = split_requires(decl, upper)
    union = None if may is None else sorted(set(required) | set(may))
    # The file's own imports against the bound derived for it: a definite import the bound lacks, or
    # one no facility names, is a refusal, so no manifest describes a file its bytes contradict.
    refuted = wz_config.import_findings(elf_facts.imported_symbols(blob), union)
    if refuted:
        raise Refusal(f"{row['id']}'s file contradicts its declared bound: " + "; ".join(refuted))
    return {
        "id": row["id"],
        "name": pathlib.PurePosixPath(relpath).name,
        "kind": row["kind"],
        "path": relpath,
        "sha256": hashlib.sha256(blob).hexdigest(),
        "size": len(blob),
        "elf": elf_object(measured, platform, row["id"]),
        "abi": {"family": stamp["family"], "revision": stamp["revision"], "layout": stamp["layout"]},
        "provides": provides_of(decl, row, features, measured),
        "features": features,
        "resolved_features": kept,
        "device_requires": union,
        "requires": required,
        "may_require": may,
        "unassessed_features": unassessed,
    }


def bundled_entry(platform: dict, soname: str, blob: bytes) -> dict:
    """The manifest's entry for one library the package carries from the SDK, from its bytes: the
    same call serves `bundle` (which writes it) and `--verify` (which compares it). The file must be
    the library the NEEDED names (its own SONAME), one the platform bundles, and its own NEEDED are
    classified like an artifact's, so the closure of the package is closed or refused."""
    who = f"the bundled {soname}"
    if soname not in platform.get("bundle_from_sdk", []):
        raise Refusal(f"{who} is not a library platform {platform['id']} bundles from its SDK")
    measured = elf_facts.linkage_facts(blob)
    if measured["soname"] != soname:
        raise Refusal(f"{who}: the SDK's file says SONAME {measured['soname']!r}, so it is not the library "
                      "the NEEDED names")
    return {
        "soname": soname,
        "path": bundled_path(soname),
        "sha256": hashlib.sha256(blob).hexdigest(),
        "size": len(blob),
        "elf": elf_object(measured, platform, who),
    }


def bundle(platform: dict, entries: list[dict], out: pathlib.Path, locate=None) -> list[dict]:
    """Copy into `out/lib` every library the package needs from the SDK, and what those need in turn,
    and describe each; in SONAME order, so the same inputs give the same manifest.

    `locate` finds a SONAME's file in the SDK (`sdk_library`, the search the platform's linker does);
    a library the SDK does not have is a refusal naming it, since a package that says `bundled` for a
    file it does not hold is a closure that is not closed.
    """
    locate = locate or sdk_library
    wanted = [n["soname"] for e in entries for n in e["elf"]["needed"] if n["provided_by"] == "bundled"]
    done: dict[str, dict] = {}
    while wanted:
        soname = wanted.pop(0)
        if soname in done:
            continue
        found = locate(platform, soname)
        if found is None:
            raise Refusal(f"{soname} is to be bundled for platform {platform['id']} and the SDK's linker does "
                          "not find it")
        dest = out / bundled_path(soname)
        if dest.exists():
            raise Refusal(f"{soname} is to be bundled and an artifact of the package has that file name")
        dest.parent.mkdir(exist_ok=True)
        # The bytes only: the SDK's own mode (often read-only) is not a property of the library.
        shutil.copyfile(found, dest)
        entry = bundled_entry(platform, soname, dest.read_bytes())
        done[soname] = entry
        wanted += [n["soname"] for n in entry["elf"]["needed"] if n["provided_by"] == "bundled"]
    return [done[name] for name in sorted(done)]


def preflight(decl: dict, platform_id: str, artifact_ids: list[str]) -> tuple[dict, list[dict]]:
    """The platform and the artifact rows, or the refusal that stops the build before it starts."""
    platform = next((p for p in decl["platforms"] if p["id"] == platform_id), None)
    if platform is None:
        raise Refusal(f"no platform `{platform_id}` is declared "
                      f"(known: {', '.join(p['id'] for p in decl['platforms'])})")
    for key in ("os_provides", "system_assumed"):
        if key not in platform:
            raise Refusal(f"platform {platform_id} is unassessed: it states no `{key}`, and the entry does "
                          "not guess what a device has")
    rows = []
    for aid in artifact_ids:
        row = next((a for a in decl["artifacts"] if a["id"] == aid), None)
        if row is None:
            raise Refusal(f"no artifact `{aid}` is declared "
                          f"(known: {', '.join(a['id'] for a in decl['artifacts'])})")
        if row.get("os") is not None and platform["os"] not in row["os"]:
            raise Refusal(f"artifact {aid} is not built for platform {platform_id} (operating system "
                          f"{platform['os']}): {row['os_note']}; it is built for {', '.join(row['os'])} only")
        rows.append(row)
    # Declaration order, whatever order the caller named them in: the manifest is reproducible.
    order = {a["id"]: i for i, a in enumerate(decl["artifacts"])}
    return platform, sorted(rows, key=lambda r: order[r["id"]])


def lane_plan(decl: dict, platform_id: str) -> tuple[list[str], list[str]]:
    """What Layer C1sp packages for a platform: the artifacts its operating system supports that need
    no declaration, and, when it supports the declared-node artifact, every registered node (a node
    artifact is made from one declaration, so each is a package call of its own). An artifact the
    platform's operating system is not in the `os` of is left out here and refused by `preflight`
    when named, so the lane asks for what the platform can have and never for a refusal."""
    platform = next((p for p in decl["platforms"] if p["id"] == platform_id), None)
    if platform is None:
        raise Refusal(f"no platform `{platform_id}` is declared "
                      f"(known: {', '.join(p['id'] for p in decl['platforms'])})")
    plain, with_nodes = [], False
    for row in decl["artifacts"]:
        if row.get("os") is not None and platform["os"] not in row["os"]:
            continue
        if row.get("input") == "node":
            with_nodes = True
        else:
            plain.append(row["id"])
    nodes = sorted(p.stem for p in wz_node.NODES.glob("*.toml")) if with_nodes else []
    return plain, nodes


# ---------------------------------------------------------------------------
# A profile as an input (docs/target-build-contract.md T13)
# ---------------------------------------------------------------------------


def resolve_profile(decl: dict, profile: profile_input.Profile) -> dict:
    """What a profile asks of a build: its base original,
    the capabilities that are on once the original's defaults and the profile are merged, and the
    limits it sets off their defaults. Resolved strictly by the pinned Kconfig interpreter (C9)."""
    if wz_config.kconfiglib_module() is None:
        raise Refusal("a profile is resolved by the pinned Kconfig interpreter, which is not installed: "
                      "run scripts/provision-kconfiglib.sh")
    try:
        kconf = wz_config.resolve([profile.path])
    except wz_config.PresetError as err:
        raise Refusal(f"profile {profile.id} does not resolve: {err}") from err
    limits = {}
    for line in wz_config.resolved_limit_env(decl, kconf):
        key, _, value = line.partition("=")
        limits[key] = int(value)
    # The resolution the build itself takes (`artifact_build`), so each ABI's engine is in the
    # record as its capabilities are. A build the profile refuses leaves that ABI no entry, and a
    # library of it is refused by name.
    features = {}
    for abi in wz_config.ABIS:
        try:
            features[abi] = wz_config.resolved_features(decl, abi, kconf)
        except wz_config.PresetError:
            continue
    return {
        "id": profile.id,
        "base": wz_config.preset_header(profile.source.decode("utf-8")).get("base"),
        "capabilities": sorted(wz_config.resolved_caps(decl, kconf)),
        "features": features,
        "limits": dict(sorted(limits.items())),
    }


def profile_cargo_args(row: dict, view: dict) -> list[str]:
    """The cargo arguments a library artifact is built with under a profile: no default features
    and exactly the features the profile resolves its ABI's build to (`resolve_profile`)."""
    if row["kind"] != "shared-library":
        raise Refusal(f"profile {view['id']} cannot apply to {row['id']}: a profile resolves to the "
                      "features of an ABI library, and an executable has no such mapping")
    named = view["features"].get(row.get("abi"))
    if named is None:
        raise Refusal(f"profile {view['id']} cannot apply to {row['id']}: it resolves no build of the "
                      f"{row.get('abi')} ABI")
    return wz_config.cargo_args_of(named).split()


def profile_given(decl: dict, rows: list[dict], named: tuple[str, str] | None
                  ) -> tuple[profile_input.Profile | None, dict | None]:
    """The profile the option and value `named` give (`profile_input.given`) and what it resolves to,
    applied to each of `rows` or refused: a row it builds no library of (`profile_cargo_args`), and a
    pico library of a profile file that may not be packaged (`profile_input.refuse_unshippable`). None twice
    for a build by no profile."""
    if named is None:
        return None, None
    profile = profile_input.given(*named)
    view = resolve_profile(decl, profile)
    for row in rows:
        profile_cargo_args(row, view)
        if row["abi"] == "pico":
            profile_input.refuse_unshippable(profile, view["features"]["pico"],
                                             wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    return profile, view


def check_capabilities(decl: dict, rows: list[dict], capabilities: list[str]) -> None:
    """Refuse a capability to turn on that the declaration does not have, or that reaches none of
    the libraries named: a package asked for a door it would not carry is not built."""
    abis = {row["abi"] for row in rows if row["kind"] == "shared-library" and row.get("abi") in wz_config.ABIS}
    for cid in capabilities:
        cap = decl["caps"].get(cid)
        if cap is None:
            raise Refusal(f"`{cid}` is no capability of the declaration")
        if not abis & set(cap["abis"]):
            raise Refusal(f"capability `{cid}` reaches the ABIs {sorted(cap['abis'])}, and no library "
                          f"named is built through one of them")


def artifact_build(decl: dict, row: dict, profile: profile_input.Profile | None,
                   capabilities: list[str] | None = None) -> tuple[list[str], dict[str, str]] | None:
    """The cargo arguments and the environment a library artifact is built with: the
    profile's, or with none its ABI's original defconfig, both from the one resolver
    (`wz_config.build_of`), so a package carries the limits and policies of the build it names and
    not the host defaults of its build constants. `None` for an artifact that is not an ABI's
    library, which is built as its package states."""
    if row["kind"] != "shared-library" or row.get("abi") not in wz_config.ABIS:
        return None
    presets = [profile.path] if profile is not None else []
    # Turned on in the library of each ABI the capability reaches and no other: a door of one ABI
    # that selects a shared capability would otherwise change the other library's build too.
    mine = [cid for cid in capabilities or [] if row["abi"] in decl["caps"][cid]["abis"]]
    try:
        already = sorted(set(mine) & wz_config.resolved_caps(decl, wz_config.configuration_of(row["abi"], presets)))
        if already:
            raise Refusal(f"capability `{already[0]}` is already on in the build of {row['id']}"
                          + (f" under the profile {profile.id}" if profile is not None else "")
                          + ": turning it on changes nothing, so the library would not say what it adds")
        args, env = wz_config.build_of(decl, row["abi"], presets, mine)
    except wz_config.PresetError as err:
        raise Refusal(f"the build of {row['id']} does not resolve: {err}") from err
    return args, dict(line.partition("=")[::2] for line in env)


def carries_headers(row: dict) -> bool:
    """Whether a package of the artifact `row` carries the headers a C program compiles against it: a
    library of the pico ABI, whose structs a program allocates at the sizes its build's config.h states."""
    return row["kind"] == "shared-library" and row.get("abi") == "pico"


def library_config_h(decl: dict, platform_id: str, features: list[str], env: dict[str, str]) -> str:
    """The `zenoh-pico/config.h` of the pico library built with the ABI crate's `features` under the limits
    `env` states (`WZ_LIMIT_<ID>`), for the declared platform `platform_id`: the Windows package's render
    of a build's header (`pico_windows_package.arm_header`, over `wz_config.pico_config_header`), so every
    package of one build carries one header and a program compiled against it allocates what the library
    writes."""
    return pico_windows_package.arm_header(decl, features, env, platform_id)


def build_limits(decl: dict, row: dict, profile: dict | None) -> dict[str, str]:
    """The limits the library `row` of a package was built under, as its manifest says: the profile's
    (`resolve_profile`, which `verify_dir` holds the manifest's to), else those of its ABI's original
    configuration (`artifact_build` with none)."""
    if profile is not None:
        return {name: str(value) for name, value in profile["limits"].items()}
    built = artifact_build(decl, row, None)
    return {name: value for name, value in (built[1] if built else {}).items() if name.startswith("WZ_LIMIT_")}


def stage_headers(include: pathlib.Path, config_h: str) -> None:
    """The headers a package of a pico library carries, written under `include`
    (`capi_library_build.stage_headers`, which the plan of a build's own is traced over too)."""
    try:
        capi_library_build.stage_headers(include, config_h)
    except capi_library_build.Refusal as err:
        raise Refusal(str(err)) from None


def header_entries(files: dict[str, bytes]) -> list[dict]:
    """The manifest's `headers`: each file of `files` (a path in the package -> its bytes) under
    INCLUDE_DIR, in path order."""
    return [{"path": path, "sha256": hashlib.sha256(blob).hexdigest(), "size": len(blob)}
            for path, blob in sorted(files.items()) if path.startswith(INCLUDE_DIR + "/")]


def pico_libraries(decl: dict, manifest: dict) -> list[tuple[dict, dict]]:
    """The artifacts of `manifest` whose package carries headers (`carries_headers`), each with its
    declared row."""
    return [(art, row) for art in manifest["artifacts"] for row in decl["artifacts"]
            if row["id"] == art["id"] and carries_headers(row)]


def header_path_stays(path: str) -> bool:
    """Whether a listed header's path is a relative one inside INCLUDE_DIR."""
    return safe_relpath(path) and path.startswith(INCLUDE_DIR + "/")


def manifest_header_findings(decl: dict, manifest: dict) -> list[str]:
    """What is wrong with the headers of a package as its manifest alone says, a manifest of this
    schema's shape (`shape_findings`) and no file of the package read: paths out of order or repeated, or
    outside INCLUDE_DIR; headers with no pico library to compile against; and for a pico library, no
    headers (a manifest written before them included) or one of REQUIRED_HEADERS not listed. The one
    judgement of both readers: of a package (`header_findings`) and of a measured manifest, which is kept
    without its files (`measured_findings`)."""
    findings: list[str] = []
    paths = [item["path"] for item in manifest.get("headers") or []]
    picos = pico_libraries(decl, manifest)
    if paths != sorted(set(paths)):
        findings.append(f"headers is {paths}, not one entry per path in path order")
    findings += [f"header {path!r}: not a relative path inside {INCLUDE_DIR}/"
                 for path in paths if not header_path_stays(path)]
    if paths and not picos:
        findings.append("the manifest lists headers and the package carries no pico library to compile against")
    for art, _ in picos:
        who = f"artifact {art['id']!r}"
        if not paths:
            findings.append(f"{who} is a pico library and the package carries no headers of its build")
            continue
        findings += [f"{who} is a pico library and the package carries no {name}"
                     for name in REQUIRED_HEADERS if name not in paths]
    return findings


def header_findings(out: pathlib.Path, decl: dict, manifest: dict, listed: set[str]) -> list[str]:
    """What is wrong with the headers of the package in `out`: what its manifest alone shows
    (`manifest_header_findings`), a listed header missing or re-measured otherwise, and for a pico library
    a config.h other than the render of the build the manifest records (`library_config_h` of the
    library's features and `build_limits`). The path of every header inside INCLUDE_DIR joins `listed`."""
    findings = manifest_header_findings(decl, manifest)
    headers = manifest.get("headers") or []
    for item in headers:
        who = f"header {item['path']!r}"
        if not header_path_stays(item["path"]):
            continue
        listed.add(item["path"])
        file = out / item["path"]
        if not file.is_file():
            findings.append(f"{who} is missing")
            continue
        blob = file.read_bytes()
        for key, value in (("sha256", hashlib.sha256(blob).hexdigest()), ("size", len(blob))):
            if item[key] != value:
                findings.append(f"{who}: {key} is {item[key]!r} in the manifest and {value!r} read now")
    if CONFIG_H not in [item["path"] for item in headers] or not (out / CONFIG_H).is_file():
        return findings
    for art, row in pico_libraries(decl, manifest):
        who = f"artifact {art['id']!r}"
        try:
            want = library_config_h(decl, manifest["platform"]["id"], art["features"],
                                    build_limits(decl, row, manifest["profile"]))
        except Refusal as err:
            findings.append(f"{who}: the config.h of its build does not render: {err}")
            continue
        if (out / CONFIG_H).read_bytes() != want.encode("utf-8"):
            findings.append(f"{CONFIG_H} is not the config.h of the build of {art['id']} (its features and limits, "
                            "wz_config.pico_config_header)")
    return findings


def profile_findings(decl: dict, view: dict, entries: list[dict]) -> list[str]:
    """What is wrong with the artifacts a profile built: a feature the profile builds a library's
    ABI with (a capability, or the engine it chooses) that the library's ABI crate does not have
    on, a capability the profile leaves off that the library has, or a library of an ABI the
    profile resolves no build of. Both sides are features of the ABI crate: the profile's are the
    ones its build names, the artifact's the ones cargo enabled there (`read_build`)."""
    out = []
    closed = wz_config.closure(decl["caps"], set(view["capabilities"]))
    for art in entries:
        row = next((a for a in decl["artifacts"] if a["id"] == art["id"]), None)
        if row is None or row["kind"] != "shared-library":
            out.append(f"artifact {art['id']!r}: a profile does not apply to it")
            continue
        abi = row["abi"]
        named = view["features"].get(abi)
        if named is None:
            out.append(f"artifact {art['id']!r}: profile {view['id']} resolves no build of the {abi} ABI")
            continue
        built = set(art["features"])
        for feature in sorted(set(named) - built):
            out.append(f"artifact {art['id']!r} lacks the feature `{feature}` profile {view['id']} asks for")
        for cid in sorted(c for c in built
                          if c in decl["caps"] and abi in decl["caps"][c]["abis"] and c not in closed):
            out.append(f"artifact {art['id']!r} has the capability `{cid}`, which profile {view['id']} leaves off")
    return out


def assemble(decl: dict, platform: dict, built_from: dict, toolchain: dict, entries: list[dict],
             profile: dict | None = None, bundled: list[dict] | None = None,
             inputs: list[dict] | None = None, headers: list[dict] | None = None) -> dict:
    return {
        "schema": MANIFEST_SCHEMA,
        "catalog_version": decl["catalog_version"],
        "built_from": built_from,
        "platform": {
            "id": platform["id"],
            "triple": platform["triple"],
            "os": platform["os"],
            "libc": platform["libc"],
            "network_stack": platform.get("network_stack"),
            "support": platform["support"],
            "strongest_green_lane": platform["lane"],
        },
        "profile": profile,
        "toolchain": toolchain,
        "system_assumed": list(platform["system_assumed"]),
        "bundled": list(bundled or []),
        "inputs": sorted(inputs or [], key=lambda item: item["path"]),
        "artifacts": entries,
        "headers": list(headers or []),
    }


def render(manifest: dict) -> str:
    return json.dumps(manifest, indent=2, ensure_ascii=True) + "\n"


# ---------------------------------------------------------------------------
# The gate: re-measure what a manifest describes
# ---------------------------------------------------------------------------


def shape_findings(manifest: object) -> list[str]:
    """The manifest's shape: the keys of schema 1, in order, none more."""
    if not isinstance(manifest, dict):
        return ["the manifest is not a JSON object"]
    out: list[str] = []

    def keys(where: str, obj: object, want: list[str]) -> bool:
        if not isinstance(obj, dict):
            out.append(f"{where} is not an object")
            return False
        if list(obj) != want:
            out.append(f"{where} has the keys {list(obj)}, schema {MANIFEST_SCHEMA} has {want}, in that order")
            return False
        return True

    headerless = list(manifest) == HEADERLESS_TOP_KEYS
    if not keys("the manifest", manifest, HEADERLESS_TOP_KEYS if headerless else TOP_KEYS):
        return out
    if not headerless:
        if not isinstance(manifest["headers"], list):
            out.append("headers is not a list")
            return out
        for i, item in enumerate(manifest["headers"]):
            keys(f"headers[{i}]", item, HEADER_KEYS)
    keys("built_from", manifest["built_from"], BUILT_FROM_KEYS)
    keys("platform", manifest["platform"], PLATFORM_KEYS)
    if manifest["profile"] is not None:
        keys("profile", manifest["profile"], PROFILE_KEYS)
    keys("toolchain", manifest["toolchain"], TOOLCHAIN_KEYS)
    if not isinstance(manifest["bundled"], list):
        out.append("bundled is not a list")
        return out
    for i, lib in enumerate(manifest["bundled"]):
        if keys(f"bundled[{i}]", lib, BUNDLED_KEYS):
            if keys(f"bundled[{i}].elf", lib["elf"], ELF_KEYS):
                keys(f"bundled[{i}].elf.os_floor", lib["elf"]["os_floor"], FLOOR_KEYS)
    if not isinstance(manifest["inputs"], list):
        out.append("inputs is not a list")
        return out
    for i, item in enumerate(manifest["inputs"]):
        keys(f"inputs[{i}]", item, INPUT_KEYS)
    if not isinstance(manifest["artifacts"], list) or not manifest["artifacts"]:
        out.append("artifacts is not a non-empty list")
        return out
    forms = set()
    for i, art in enumerate(manifest["artifacts"]):
        split = not isinstance(art, dict) or list(art) != UNSPLIT_ARTIFACT_KEYS
        forms.add(split)
        if keys(f"artifacts[{i}]", art, ARTIFACT_KEYS if split else UNSPLIT_ARTIFACT_KEYS):
            if keys(f"artifacts[{i}].elf", art["elf"], ELF_KEYS):
                keys(f"artifacts[{i}].elf.os_floor", art["elf"]["os_floor"], FLOOR_KEYS)
            if split:
                out.extend(requires_findings(f"artifacts[{i}]", art))
    if len(forms) > 1:
        out.append("the artifacts split the bound in one and not in another: one entry wrote the manifest")
    return out


def safe_relpath(path: str) -> bool:
    """A manifest path is a relative, `/`-separated string that stays inside the directory. It is
    judged as text (a manifest's path is not a place on this machine's filesystem), so no walked
    root's position can change the answer."""
    return bool(path) and not path.startswith("/") and ".." not in path.split("/") and "\\" not in path


def loader_findings(manifest: dict, row: dict) -> tuple[list[str], list[str]]:
    """The platform's dynamic loader (the row's `loader`), read from the package's executables alone:
    (findings, what was not measured). An executable names its loader by path as its interpreter
    (PT_INTERP) and the kernel starts it by that path, so one that names another is a finding. A shared
    library names none, so a package with no executable leaves the loader not measured, which is said,
    never passed."""
    loader = row["loader"]
    named = sorted({art["elf"]["interpreter"] for art in manifest["artifacts"] if art["elf"]["interpreter"]})
    if not named:
        return [], [f"the loader {loader}: no artifact of the package is an executable, and only an "
                    "executable names its loader (PT_INTERP)"]
    return [f"an executable's interpreter is {name}, and the platform's loader is {loader}"
            for name in named if name != loader], []


def unmeasured_assumptions(out: pathlib.Path, decl: dict) -> list[str]:
    """What the platform row assumes of a device that the package in `out` cannot measure
    (`loader_findings`); none for a directory `verify_dir` refuses before it reads its platform."""
    try:
        manifest = json.loads((out / MANIFEST_NAME).read_text(encoding="utf-8"))
        row = next((p for p in decl["platforms"] if p["id"] == manifest["platform"]["id"]), None)
        return [] if row is None else loader_findings(manifest, row)[1]
    except (OSError, ValueError, KeyError, TypeError):
        return []


def verify_dir(out: pathlib.Path, decl: dict, resolver=None) -> list[str]:
    """What is wrong with a packaged directory, from its files and the declaration.

    Every measured field is read again from the file and compared with the manifest, so a file
    replaced after packaging, a manifest edited by hand and a declaration that moved are each a
    finding, and a file the manifest does not mention is one too.
    """
    path = out / MANIFEST_NAME
    if not path.is_file():
        return [f"{path} is missing"]
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        return [f"{path} is not readable JSON: {err}"]
    out_findings = shape_findings(manifest)
    if out_findings:
        return out_findings
    findings: list[str] = []
    if manifest["schema"] != MANIFEST_SCHEMA:
        findings.append(f"schema is {manifest['schema']!r}, this gate reads {MANIFEST_SCHEMA}")
        return findings
    if manifest["catalog_version"] != decl["catalog_version"]:
        findings.append(f"catalog_version is {manifest['catalog_version']}, the declaration's is "
                        f"{decl['catalog_version']}")
    plat = manifest["platform"]
    row = next((p for p in decl["platforms"] if p["id"] == plat["id"]), None)
    if row is None:
        return findings + [f"the platform `{plat['id']}` is not declared"]
    want_platform = {"id": row["id"], "triple": row["triple"], "os": row["os"], "libc": row["libc"],
                     "network_stack": row.get("network_stack"), "support": row["support"],
                     "strongest_green_lane": row["lane"]}
    if plat != want_platform:
        findings.append(f"platform {plat} differs from its declaration {want_platform}")
    if "system_assumed" not in row or manifest["system_assumed"] != row["system_assumed"]:
        findings.append("system_assumed differs from the platform row's")
    sdk = manifest["toolchain"]["sdk"]
    if (sdk or {}).get("kind") != row.get("sdk_kind") and sdk is not None:
        findings.append(f"toolchain.sdk is a `{sdk.get('kind')}` and the platform row names "
                        f"`{row.get('sdk_kind')}`")
    sdk_keys = {"android-ndk": {"kind", "revision"}, "qnx-sdp": {"kind", "revision"},
                "yocto": {"kind", "revision", "target_arch", "target_os"},
                "gcc-multilib": {"kind", "compiler", "libc"}}
    if sdk is not None and set(sdk) != sdk_keys.get(sdk.get("kind"), set()):
        findings.append(f"toolchain.sdk has the keys {sorted(sdk)}, the entry writes "
                        f"{sorted(sdk_keys.get(sdk.get('kind'), set())) or 'a kind it knows'} for that kind")
    if "os_provides" not in row or "system_assumed" not in row:
        return findings + [f"platform {row['id']} is unassessed in the declaration"]
    listed = set()
    # The declarations the package carries, each re-measured and resolved from its own bytes (no tree
    # is consulted: a node is identified by the digest of what it was built from), so a node file is
    # held to the declaration beside it and a declaration nothing was built from is a finding.
    declarations: dict[str, dict] = {}
    # The profile files the package carries, by name, which the recorded profile is resolved from.
    carried: dict[str, profile_input.Profile] = {}
    paths = [item["path"] for item in manifest["inputs"]]
    if paths != sorted(set(paths)):
        findings.append(f"inputs is {paths}, not one entry per path in path order")
    with tempfile.TemporaryDirectory(prefix="wz-verify-node-") as work:
        for item in manifest["inputs"]:
            who = f"input {item['id']!r}"
            if item["kind"] not in INPUT_PATHS:
                findings.append(f"{who}: kind {item['kind']!r} is not an input this entry carries")
                continue
            place = INPUT_PATHS[item["kind"]](item["id"])
            if "/" in item["id"] or not safe_relpath(item["path"]) or item["path"] != place:
                findings.append(f"{who}: path {item['path']!r} is not {place.split('/')[0]}/ and the id, inside "
                                "the directory")
                continue
            listed.add(item["path"])
            file = out / item["path"]
            if not file.is_file():
                findings.append(f"{who}: {item['path']} is missing")
                continue
            blob = file.read_bytes()
            measured = {"sha256": hashlib.sha256(blob).hexdigest(), "size": len(blob)}
            for key, value in measured.items():
                if item[key] != value:
                    findings.append(f"{who}: {key} is {item[key]!r} in the manifest and {value!r} read from "
                                    f"{item['path']} now")
            if item["kind"] == PROFILE_INPUT:
                if item["id"] != (manifest["profile"] or {}).get("id"):
                    findings.append(f"{who}: the package carries it and its manifest names no such profile")
                    continue
                try:
                    carried[item["id"]] = profile_input.kept_outside(file)
                except Refusal as err:
                    findings.append(f"{who}: {err}")
                continue
            if item["kind"] == RECORD_INPUT:
                findings += [f"{who}: {why}" for why in record_findings(blob, item["id"], manifest, decl)]
                continue
            try:
                view = wz_node.resolve_file(file, decl, pathlib.Path(work))
            except (ValueError, OSError) as err:
                findings.append(f"{who}: {item['path']} does not resolve: {err}")
                continue
            declarations[view["declaration_sha256"]] = view
    built_from = {sha for art in manifest["artifacts"] for role in art.get("provides", [])
                  if isinstance(role, dict) for sha in role.get("declaration_sha256", [])}
    for item in manifest["inputs"]:
        if item.get("kind") == NODE_INPUT and item.get("sha256") not in built_from:
            findings.append(f"input {item.get('id')!r}: the package carries it and nothing in it was built from it")
    for art in manifest["artifacts"]:
        who = f"artifact {art['id']!r}"
        arow = next((a for a in decl["artifacts"] if a["id"] == art["id"]), None)
        if arow is None:
            findings.append(f"{who} is not declared")
            continue
        if not safe_relpath(art["path"]):
            findings.append(f"{who}: path {art['path']!r} is not a relative path inside the directory")
            continue
        listed.add(art["path"])
        file = out / art["path"]
        if not file.is_file():
            findings.append(f"{who}: {art['path']} is missing")
            continue
        blob = file.read_bytes()
        try:
            again = artifact_entry(decl, row, arow, art["path"], blob, art["features"], art["resolved_features"],
                                   declarations)
        except (Refusal, elf_facts.ElfError) as err:
            findings.append(f"{who}: re-measuring {art['path']}: {err}")
            continue
        for key in (ARTIFACT_KEYS if "requires" in art else UNSPLIT_ARTIFACT_KEYS):
            if again[key] != art[key]:
                findings.append(f"{who}: {key} is {art[key]!r} in the manifest and {again[key]!r} "
                                f"read from {art['path']} now")
    # The libraries carried from the SDK: each re-measured like an artifact, and the set held to the
    # closure, so a bundled file nothing needs and a `bundled` NEEDED with no file are both findings.
    bundled = manifest["bundled"]
    names = [lib["soname"] for lib in bundled]
    if bundled and sdk is None:
        findings.append("libraries are bundled and the manifest names no SDK they were taken from")
    if names != sorted(set(names)):
        findings.append(f"bundled is {names}, not one entry per SONAME in SONAME order")
    for lib in bundled:
        who = f"bundled {lib['soname']!r}"
        if "/" in lib["soname"] or not safe_relpath(lib["path"]) or lib["path"] != bundled_path(lib["soname"]):
            findings.append(f"{who}: path {lib['path']!r} is not lib/ and the SONAME, inside the directory")
            continue
        listed.add(lib["path"])
        file = out / lib["path"]
        if not file.is_file():
            findings.append(f"{who}: {lib['path']} is missing")
            continue
        try:
            again = bundled_entry(row, lib["soname"], file.read_bytes())
        except (Refusal, elf_facts.ElfError) as err:
            findings.append(f"{who}: re-measuring {lib['path']}: {err}")
            continue
        for key in BUNDLED_KEYS:
            if again[key] != lib[key]:
                findings.append(f"{who}: {key} is {lib[key]!r} in the manifest and {again[key]!r} "
                                f"read from {lib['path']} now")
    asked = {n.get("soname") for item in [*manifest["artifacts"], *bundled]
             for n in item["elf"]["needed"] if isinstance(n, dict) and n.get("provided_by") == "bundled"}
    for name in sorted(asked - set(names)):
        findings.append(f"{name} is needed as bundled and the manifest bundles no {name}")
    for name in sorted(set(names) - asked):
        findings.append(f"{name} is bundled and nothing in the package needs it")
    findings += loader_findings(manifest, row)[0]
    profile = manifest["profile"]
    if profile is not None:
        # A profile is a contract, so it is resolved again from its file, the one the package carries
        # or the one registered here: a manifest that names a profile the tree no longer resolves the
        # same way, or artifacts that no longer hold what the profile turns on and off, are findings.
        resolver = resolver or (
            lambda d, i: resolve_profile(d, carried[i] if i in carried else profile_input.registered(i)))
        try:
            want = resolver(decl, profile["id"])
        except Refusal as err:
            findings.append(f"profile {profile['id']!r}: {err}")
        else:
            if profile != want:
                findings.append(f"profile {profile} differs from what {profile['id']} resolves to now {want}")
            findings += profile_findings(decl, want, manifest["artifacts"])
    findings += header_findings(out, decl, manifest, listed)
    extra = sorted(str(p.relative_to(out)) for p in out.rglob("*")
                   if p.is_file() and p.name != MANIFEST_NAME and str(p.relative_to(out)) not in listed)
    for name in extra:
        findings.append(f"{name} is in the directory and the manifest does not describe it")
    return findings


# ---------------------------------------------------------------------------
# The entry
# ---------------------------------------------------------------------------


def command_output(argv: list[str], cwd: pathlib.Path | None = None) -> str | None:
    """What `argv` printed, or None when it could not run or failed. Not named for the module
    `run_text`, which its name would hide."""
    try:
        run = subprocess.run(argv, capture_output=True, text=True, check=False, cwd=cwd)
    except OSError:
        return None
    return run.stdout if run.returncode == 0 else None


def rustc_identity() -> tuple[str, str]:
    """The compiler's own one line and its host triple, from `rustc -vV`."""
    text = command_output(["rustc", "-vV"])
    if text is None:
        raise RuntimeError("rustc -vV failed")
    fields = dict(line.split(": ", 1) for line in text.splitlines() if ": " in line)
    return (f"rustc {fields['release']} ({fields['commit-hash'][:9]} {fields['commit-date']})", fields["host"])


# The `qcc` variant (its `-V` selector) of each architecture the QNX rows cover: the one the SDP's
# compiler driver is told to compile C for, which is also the one cc-rs passes for these triples.
QNX_QCC_VARIANT = {"aarch64": "gcc_ntoaarch64le_cxx"}
#: The directory of an architecture's libraries under QNX_TARGET.
QNX_LIBRARY_DIR = {"aarch64": "aarch64le"}


def qnx_cc_identity(platform: dict, command: str) -> str | None:
    """What the SDP's compiler driver reports about the compiler it drives. `qcc` answers neither
    `--version` nor `-dumpversion`; with a variant selected it does answer the preprocessor's macro
    dump, whose `__VERSION__` is the GCC it runs, so that is what is read."""
    arch = platform["triple"].split("-", 1)[0]
    variant = QNX_QCC_VARIANT.get(arch)
    if variant is None:
        raise Refusal(f"platform {platform['id']}: no qcc variant is known for architecture {arch}")
    with tempfile.TemporaryDirectory(prefix="wz-qcc-") as work:
        empty = pathlib.Path(work) / "empty.c"
        empty.write_text("")
        text = command_output([*shlex.split(command), f"-V{variant}", "-E", "-dM", str(empty)])
    for line in (text or "").splitlines():
        if line.startswith("#define __VERSION__ "):
            version = line.split(" ", 2)[2].strip().strip('"')
            return f"{pathlib.Path(shlex.split(command)[0]).name} (GCC {version}, variant {variant})"
    return None


def cc_identity(platform: dict, cross: bool) -> str | None:
    """The first line of the C compiler's `--version`. A cross build must name one it can run."""
    words = platform["triple"].replace("-", "_")
    command = os.environ.get(f"CC_{words}") or (None if cross else os.environ.get("CC") or "cc")
    if command is None:
        raise Refusal(f"CC_{words} is not set")
    text = command_output([*shlex.split(command), "--version"])
    if text is None and cross and platform.get("sdk_kind") == "qnx-sdp":
        identity = qnx_cc_identity(platform, command)
        if identity is not None:
            return identity
        raise Refusal(f"CC_{words} ({command}) answered neither --version nor the qcc macro dump")
    if text is None:
        if cross:
            raise Refusal(f"CC_{words} ({command}) did not answer --version")
        return None
    return text.splitlines()[0] if text.strip() else None


def read_ndk_revision(cc: str) -> str | None:
    """The NDK release a compiler path belongs to: `Pkg.Revision` of the `source.properties` the
    first directory above it that has one. Only the value is returned, never the path."""
    first = shlex.split(cc)[0] if cc.strip() else ""
    here = pathlib.Path(first).resolve().parent if first else None
    while here is not None and here != here.parent:
        props = here / "source.properties"
        if props.is_file():
            for line in props.read_text(encoding="utf-8", errors="replace").splitlines():
                key, _, value = line.partition("=")
                if key.strip() == "Pkg.Revision":
                    return value.strip()
            return None
        here = here.parent
    return None


def read_qnx_sdp_release(target: str) -> str | None:
    """The SDP release a `QNX_TARGET` belongs to: the one directory under the SDP's
    `.packages/metadata/com.qnx.qnx<NNN>` (the release package, not one of its parts), two levels
    above the target directory. None when there is not exactly one, so a tree that holds two
    releases is refused rather than guessed. Only the directory's name is returned, never a path."""
    if not target.strip():
        return None
    root = pathlib.Path(target).resolve().parent.parent
    metadata = root / ".packages" / "metadata"
    if not metadata.is_dir():
        return None
    releases = sorted(entry.name for package in metadata.iterdir()
                      if re.fullmatch(r"com\.qnx\.qnx\d+", package.name) and package.is_dir()
                      for entry in package.iterdir() if entry.is_dir())
    return releases[0] if len(releases) == 1 else None


def sdk_identity(platform: dict, cross: bool) -> dict | None:
    """What identifies the SDK a cross build used; None for a native build (T2).

    Only the kinds the entry can read are read: a platform that names another is refused, so the
    manifest never carries a guessed identity.
    """
    if not cross:
        return None
    kind = platform.get("sdk_kind")
    if kind is None:
        raise Refusal(f"platform {platform['id']} is a cross build and names no sdk_kind")
    if kind == "yocto":
        # The values the SDK's environment script exports, never a path (T2).
        values = {key: os.environ.get(var, "") for key, var in
                  (("revision", "OECORE_SDK_VERSION"), ("target_arch", "OECORE_TARGET_ARCH"),
                   ("target_os", "OECORE_TARGET_OS"))}
        missing = [var for key, var in (("revision", "OECORE_SDK_VERSION"), ("target_arch", "OECORE_TARGET_ARCH"),
                                        ("target_os", "OECORE_TARGET_OS")) if not values[key]]
        if missing:
            raise Refusal(f"platform {platform['id']} names a yocto SDK and {', '.join(missing)} is not set: "
                          "source the SDK's environment script (scripts/yocto-toolchain-env.sh does)")
        return {"kind": kind, **values}
    if kind == "qnx-sdp":
        release = read_qnx_sdp_release(os.environ.get("QNX_TARGET", ""))
        if release is None:
            raise Refusal(f"platform {platform['id']} names a qnx-sdp SDK and QNX_TARGET does not lead to exactly "
                          "one release under .packages/metadata: source the SDP's environment script "
                          "(scripts/qnx-toolchain-env.sh does)")
        return {"kind": kind, "revision": release}
    if kind == "gcc-multilib":
        return gcc_multilib_identity(platform)
    if kind != "android-ndk":
        raise Refusal(f"platform {platform['id']}: the entry cannot read a `{kind}` SDK")
    cc = os.environ.get(f"CC_{platform['triple'].replace('-', '_')}", "")
    revision = read_ndk_revision(cc)
    if revision is None:
        raise Refusal(f"CC_{platform['triple'].replace('-', '_')} is not inside an NDK "
                      "(no source.properties with a Pkg.Revision above it)")
    return {"kind": kind, "revision": revision}


#: The ELF class of the C library a host's multilib compiler links for a triple's architecture.
MULTILIB_CLASS = {"i686": 32, "i586": 32, "x86_64": 64}
GLIBC_RELEASE_RE = re.compile(rb"GNU C Library [^\n\x00]*? release version (\d+\.\d+(?:\.\d+)?)")


def glibc_release(blob: bytes) -> str | None:
    """The release a GNU C library states in its own banner (`release version 2.39.`), None without one."""
    found = GLIBC_RELEASE_RE.search(blob)
    return found.group(1).decode("ascii") if found else None


def gcc_multilib_identity(platform: dict) -> dict:
    """The host's own GCC building for another width of the same system (`CC_<triple>` = `cc -m32`):
    the compiler's release (`-dumpfullversion`) and the release of the C library of that width it links
    (the `libc.so.6` it names with `-print-file-name`, read from its banner and held to the width), so
    the manifest holds two values and never a path."""
    width = MULTILIB_CLASS.get(platform["triple"].split("-", 1)[0])
    if width is None:
        raise Refusal(f"platform {platform['id']}: no multilib width is known for its architecture")
    words = platform["triple"].replace("-", "_")
    command = os.environ.get(f"CC_{words}", "")
    if not command.strip():
        raise Refusal(f"CC_{words} is not set: a gcc-multilib platform builds with the host's compiler of "
                      "its width (`cc -m32`)")
    argv = shlex.split(command)
    compiler = (command_output([*argv, "-dumpfullversion"]) or "").strip()
    if not re.fullmatch(r"\d+(?:\.\d+)*", compiler):
        raise Refusal(f"CC_{words} ({command}) did not answer -dumpfullversion")
    named = (command_output([*argv, "-print-file-name=libc.so.6"]) or "").strip()
    libc = pathlib.Path(named)
    if not libc.is_absolute() or not libc.is_file():
        raise Refusal(f"CC_{words} ({command}) finds no libc.so.6 of its width: install the C library of "
                      "that width (the multilib packages)")
    blob = libc.read_bytes()
    try:
        found = elf_facts.header_facts(blob)["class"]
    except elf_facts.ElfError as err:
        raise Refusal(f"the libc.so.6 CC_{words} links is no ELF file: {err}") from err
    if found != width:
        raise Refusal(f"the libc.so.6 CC_{words} ({command}) links is {found}-bit and the platform is "
                      f"{width}-bit: the compiler is not set to the platform's width")
    release = glibc_release(blob)
    if release is None:
        raise Refusal(f"the libc.so.6 CC_{words} links states no GNU C Library release")
    return {"kind": "gcc-multilib", "compiler": compiler, "libc": release}


def unique(items: list[str]) -> list[str]:
    return list(dict.fromkeys(items))


def search_dirs_of(text: str) -> list[str]:
    """The library directories a GCC or Clang driver states in `-print-search-dirs`, in its order:
    the `libraries: =a:b:...` line."""
    for line in text.splitlines():
        if line.startswith("libraries: "):
            return unique([d for d in line[len("libraries: "):].lstrip("=").split(":") if d])
    return []


def qcc_link_dirs(text: str) -> list[str]:
    """The library directories `qcc -v` hands the linker when it links a program, in the linker's
    order: each `-L`, then the default path `-Y` replaces the built-in one with. `qcc` answers neither
    `-print-file-name` nor `-print-search-dirs` (measured on the QNX 7.1 SDP), and the GCC under it
    states a sysroot the SDP was built in, not the one it links with; the link line is what it does."""
    for line in text.splitlines():
        words = shlex.split(line.rstrip(" \\")) if line.strip() else []
        if not words or not os.path.basename(words[0]).endswith("ld"):
            continue
        dirs, defaults, it = [], [], iter(words[1:])
        for word in it:
            if word == "-L":
                dirs.append(next(it, ""))
            elif word.startswith("-L"):
                dirs.append(word[2:])
            elif word.startswith("-Y"):
                defaults += word[2:].split(":")
        return unique([d for d in dirs + defaults if d])
    return []


def linker_search_dirs(platform: dict) -> list[str]:
    """The directories the platform's linker searches for a library, in its order, as the linker
    driver itself states them, so no list of an SDK's library directories is kept beside the SDK.
    A refusal when the driver states none."""
    variable = linker_variable(platform)
    command = os.environ.get(variable, "")
    if not command.strip():
        raise Refusal(f"{variable} is not set, so the SDK's library search cannot be read")
    argv = shlex.split(command)
    linked_first: list[str] = []
    if platform.get("sdk_kind") == "qnx-sdp":
        variant = QNX_QCC_VARIANT.get(platform["triple"].split("-", 1)[0])
        if variant is None:
            raise Refusal(f"platform {platform['id']}: no qcc variant is known for its architecture")
        # The io-sock libraries lie in a directory qcc does not search: rustc names it in the link of
        # that stack's triple, ahead of the driver's own.
        root = os.environ.get("QNX_TARGET", "")
        if platform.get("network_stack") == "io-sock" and root:
            linked_first = [os.path.join(root, QNX_LIBRARY_DIR[platform["triple"].split("-", 1)[0]],
                                         "io-sock", "lib")]
        with tempfile.TemporaryDirectory(prefix="wz-qcc-link-") as work:
            source = pathlib.Path(work) / "main.c"
            source.write_text("int main(void) { return 0; }\n")
            try:
                run = subprocess.run([*argv, f"-V{variant}", "-v", "-o", str(pathlib.Path(work) / "main"),
                                      str(source)], capture_output=True, text=True, check=False, cwd=work)
            except OSError:
                run = None
        dirs = qcc_link_dirs(run.stdout + run.stderr) if run is not None and run.returncode == 0 else []
    else:
        dirs = search_dirs_of(command_output([*argv, "-print-search-dirs"]) or "")
    if not dirs:
        raise Refusal(f"platform {platform['id']}: the linker ({argv[0]}) did not state the directories it "
                      "searches for a library")
    return unique(linked_first + dirs)


def sdk_library(platform: dict, soname: str) -> pathlib.Path | None:
    """The SDK's file for a SONAME: the first of the linker's search directories that holds it, which
    is the file the link itself would take. None when no directory holds it."""
    for directory in linker_search_dirs(platform):
        found = pathlib.Path(directory) / soname
        if found.is_file():
            return found
    return None


#: The C libraries that give their symbols no versions, so a file linked against one names no version of
#: what it binds there, and a symbol no library defines looks like any of them: QNX's. The committed
#: records of real builds show which do (`_selftest_needed_exports`).
UNVERSIONED_LIBC = frozenset({"nto"})


def needed_exports(platform: dict, blob: bytes, locate=None) -> dict[str, frozenset[str] | None] | None:
    """What each library the built file `blob` needs exports, by SONAME, read from the SDK's file the link
    took (`sdk_library`), for the judgement of the file's imports (`shipped_names.Rule.exports`): None for
    a library that is not found or not readable, and None in place of it all for a platform whose C
    library gives its symbols versions, where the file itself says what it binds."""
    if platform["libc"] not in UNVERSIONED_LIBC:
        return None
    locate = locate or sdk_library
    exports: dict[str, frozenset[str] | None] = {}
    for soname in elf_facts.linkage_facts(blob)["needed"]:
        try:
            found = locate(platform, soname)
            exports[soname] = None if found is None else elf_facts.exported_symbols(found.read_bytes())
        except (Refusal, OSError, elf_facts.ElfError):
            exports[soname] = None
    return exports


def sdk_bundle_check(platform: dict, locate=None) -> list[str]:
    """What the lane holds a platform's `bundle_from_sdk` to where its SDK is: every name is found by
    the linker, is the library it names, and needs only what the platform assumes or bundles. Read
    whether or not an artifact needs it today, so the row is a statement checked against its SDK and
    not one first tested by the build that needs it. One line per library."""
    locate = locate or sdk_library
    lines = []
    for soname in platform.get("bundle_from_sdk", []):
        found = locate(platform, soname)
        if found is None:
            raise Refusal(f"platform {platform['id']} bundles {soname} and the SDK's linker does not find it")
        entry = bundled_entry(platform, soname, found.read_bytes())
        needs = ", ".join(f"{n['soname']} ({n['provided_by']})" for n in entry["elf"]["needed"]) or "nothing"
        lines.append(f"{soname}: {entry['size']} B, needs {needs}")
    return lines


def check_toolchain_env(platform: dict, cross: bool) -> None:
    if not cross:
        return
    missing = [name for name in wz_config.toolchain_env(platform) if not os.environ.get(name)]
    if missing:
        raise Refusal(f"platform {platform['id']} builds with variables the caller sets, and these are not: "
                      f"{', '.join(missing)}")


def git_state() -> dict:
    # `git status` refreshes the checkout's index as a side effect; git's own switch turns that
    # optional write off (scripts/lib/artifact-root.sh), and nothing read here needs it. The
    # switch is git's option and not its variable, so the run reads no name of the environment.
    commit = (command_output(["git", "rev-parse", "HEAD"], ROOT) or "").strip()
    dirty = command_output(["git", "--no-optional-locks", "status", "--porcelain", "--untracked-files=no"], ROOT)
    return {"commit": commit or None, "tree_clean": dirty is not None and dirty.strip() == ""}


def package_name(package_id: str) -> str:
    """The package a cargo `package_id` names: `path+file:///x/crates/NAME#0.1.0`,
    `path+file:///x/DIR#NAME@0.1.0` and the older `NAME 0.1.0 (path+...)` forms."""
    if "#" in package_id:
        head, tail = package_id.split("#", 1)
        return tail.split("@", 1)[0] if "@" in tail else head.rstrip("/").rsplit("/", 1)[-1]
    return package_id.split(" ", 1)[0]


def build_package(row: dict) -> str:
    """The package cargo builds for an artifact: `build_package` when the file is made by a crate
    of its own (the pico C library, `wz-capi-pico-lib`, over the ABI crate's rlib), else the
    artifact's `package`, whose features are the artifact's capabilities either way."""
    return row.get("build_package", row["package"])


def through_dependency(row: dict, args: list[str]) -> list[str]:
    """Cargo arguments that name features of the artifact's `package`, as its `build_package`
    names them: each feature through the build package's dependency on it (`build_dependency`,
    `abi/<feature>`). Unchanged for an artifact its own package builds."""
    dep = row.get("build_dependency")
    if dep is None:
        return list(args)
    out, listing = [], False
    for arg in args:
        if listing:
            arg = ",".join(f"{dep}/{f}" for f in arg.split(",") if f)
        listing = arg == "--features"
        out.append(arg)
    return out


#: The first release of each C library whose dynamic loader reads packed relative relocations (DT_RELR),
#: as its own release notes state it: glibc 2.36 ("Support for DT_RELR relative relocation format has
#: been added to glibc", the NEWS of 2.36). A C library not named here is not known to read them, so a
#: platform on it links its relocations unpacked.
DT_RELR_LIBC = {"glibc": "2.36"}
#: The machine `elf_facts.header_facts` names for the architecture a triple begins with.
TRIPLE_MACHINE = {"x86_64": "x86_64", "aarch64": "aarch64", "i686": "x86", "i586": "x86"}
#: A shared library of pointers to its own data: each a relative relocation, which the linker packs
#: when it honours `-z pack-relative-relocs`. It calls the C library, as every C library wz packages does:
#: a link `--as-needed` drops a C library nothing calls, and with it the version need the packing adds.
RELR_PROBE_SOURCE = ("static int v[8];\nint *p[8] = {&v[0], &v[1], &v[2], &v[3], &v[4], &v[5], &v[6], &v[7]};\n"
                     "int puts(const char *);\nint probe(void) { return puts(\"\"); }\n")
#: The directory, under the workspace's target directory, a C library built in the package form is
#: built in: the form's linker configurations are flags of every crate of its graph, so a build in
#: the workspace's own directory would take the place of the library the profile alone builds there,
#: which the lanes read beside the package.
FORM_TARGET = "wz-package-form"


def release_tuple(text: str) -> tuple[int, ...]:
    """A C library's release (`2.36`) or API level (`30`) as numbers, compared part by part."""
    return tuple(int(part) for part in text.split("."))


def linker_variable(platform: dict) -> str:
    """The variable that names the linker cargo links the platform's artifacts with."""
    return f"CARGO_TARGET_{platform['triple'].replace('-', '_').upper()}_LINKER"


def platform_linker(platform: dict) -> tuple[str, ...]:
    """The linker driver cargo links the platform's artifacts with: the one `linker_variable` names,
    else `cc`, which rustc runs for a GNU/Linux target that names none."""
    command = os.environ.get(linker_variable(platform), "")
    return tuple(shlex.split(command)) if command.strip() else ("cc",)


def builds_std(platform: dict, cross: bool) -> bool:
    """Whether the platform's build compiles the standard library itself: a cross build of a triple
    that has none prebuilt."""
    return cross and platform.get("std") == "build-std"


@functools.lru_cache(maxsize=None)
def linker_packs_relocations(linker: tuple[str, ...], flags: tuple[str, ...], machine: str, libc: str) -> str:
    """Why the linker driver `linker`, given `flags`, does not pack the relative relocations of a
    shared library for `machine`, or an empty text when it does. A probe library is linked with
    `-z pack-relative-relocs` and read: a GNU ld older than 2.38 takes the option with a warning and
    packs nothing, so what the file holds is the answer and the exit is not. Packed, it holds
    `.relr.dyn`, and on glibc the need of `GLIBC_ABI_DT_RELR` by which an older glibc refuses to
    load it rather than run it unrelocated."""
    with tempfile.TemporaryDirectory(prefix="wz-relr-probe-") as work:
        source = pathlib.Path(work) / "probe.c"
        source.write_text(RELR_PROBE_SOURCE, encoding="utf-8")
        library = pathlib.Path(work) / "libprobe.so"
        try:
            run = subprocess.run([*linker, *flags, "-shared", "-fPIC", capi_library_build.PACKED_RELOCS_LINK,
                                  "-o", str(library), str(source)],
                                 capture_output=True, text=True, check=False, cwd=work)
        except OSError as err:
            return f"the linker ({linker[0]}) cannot be run: {err}"
        if run.returncode != 0 or not library.is_file():
            said = (run.stderr or run.stdout).strip().splitlines()
            return f"the linker ({linker[0]}) did not link the probe: {said[-1] if said else f'exit {run.returncode}'}"
        data = library.read_bytes()
    try:
        made = elf_facts.header_facts(data)["machine"]
        sections = {section.name for section in elf_facts.sections(data)}
        tags = elf_facts.version_tags(data)
    except elf_facts.ElfError as err:
        return f"the probe the linker ({linker[0]}) made is no ELF file: {err}"
    if made != machine:
        return f"the linker ({linker[0]}) links for {made}, not {machine}: name it in the platform's linker variable"
    if capi_library_build.PACKED_RELOCS_SECTION not in sections:
        return (f"the linker ({linker[0]}) leaves relative relocations unpacked "
                f"(no {capi_library_build.PACKED_RELOCS_SECTION})")
    if libc == "glibc" and elf_facts.DT_RELR_NEED not in tags:
        return (f"the linker ({linker[0]}) packs them without the need of {elf_facts.DT_RELR_NEED}, "
                "so an older glibc would load the library unrelocated")
    return ""


def packed_relocs_refusal(platform: dict, probe=linker_packs_relocations) -> str:
    """Why a C library built for `platform` in the package form leaves its relative relocations unpacked
    (`capi_library_build.PACKED_RELOCS`, DT_RELR), or an empty text when it packs them. Each is read in
    turn, and the linker only when the rest allow, so a platform that cannot have them runs no probe:
    the form has them on the platform's triple; the platform states the oldest C library its devices run
    (`libc_floor`), whose loader reads them (`DT_RELR_LIBC`); and its linker writes them (`probe`)."""
    triple = platform["triple"]
    items = capi_library_build.form_items(triple)
    if capi_library_build.PACKED_RELOCS not in items:
        return f"the package form packs no relocations on {triple}"
    floor = platform.get("libc_floor")
    if floor is None:
        return f"platform {platform['id']} states no libc_floor, so the oldest loader it runs is not known"
    least = DT_RELR_LIBC.get(platform["libc"])
    if least is None:
        return f"no release of {platform['libc']} is known to load packed relative relocations"
    if release_tuple(floor) < release_tuple(least):
        return f"its {platform['libc']} floor {floor} is older than {least}, the first whose loader reads them"
    machine = TRIPLE_MACHINE.get(triple.split("-", 1)[0])
    if machine is None:
        return f"no machine is known for the architecture of {triple}, so its linker is not probed"
    flags = (capi_library_build.GNU_LD,) if capi_library_build.DISCARD_UNWIND in items else ()
    return probe(platform_linker(platform), flags, machine, platform["libc"])


def library_form(platform: dict, probe=linker_packs_relocations) -> tuple[str, ...]:
    """The configurations of the package form a package's C library is built in for `platform`, in
    order: the one composition of the form (`capi_library_build.form_items`, which the size gate's
    cases and a pinning repository's `--release-form` read), less the packed relocations where
    the platform cannot have them (`packed_relocs_refusal`); none for a triple other than a GNU/Linux
    one. Its `capi_library_build.RUN_TEXT` is a plan the link is given (`Layout`), not a file."""
    left_out = set()
    if packed_relocs_refusal(platform, probe):
        left_out.add(capi_library_build.PACKED_RELOCS)
    return capi_library_build.form_items(platform["triple"], left_out)


@dataclass(frozen=True)
class Layout:
    """How a package lays its C library's code out where its package form lays code out: by the plan of
    its own build (the default, `own_plan_of`), the build failing where the plan does not lay the link
    out; linked without a plan, its file as cargo made it (symbols and all, which the packaged file has
    not) copied to the directory `first`, the one a trace of a deployment's own programs is made on
    (`scripts/host-bench/perf_matrix.py lay-out-external`); or by `run_text_list`, the list of such a
    trace, linked again from the first link's compilation and packaged only where it holds that link's
    functions at their sizes and the list lays it out (`laid_out_refusal`), the first link packaged
    otherwise, and which one was packaged, and why, written to `record`."""
    first: pathlib.Path | None = None
    run_text_list: pathlib.Path | None = None
    record: pathlib.Path | None = None

    @property
    def given(self) -> bool:
        """Whether the caller asked for the first link or a list of its own in the place of the plan."""
        return self.first is not None or self.run_text_list is not None


def takes_record(row: dict) -> bool:
    """Whether the artifact `row` is a library a record of its runs compiles: the pico C library, whose
    scenes are run against it (`profile_scenes.py`)."""
    return row.get("cargo_profile") is not None and row.get("abi") == "pico"


def record_refusal(record: pathlib.Path | None, rows: list[dict], cargo_profile: str) -> str:
    """Why `record` compiles none of the artifacts `rows` in a `cargo_profile` build, or an empty text.
    What library it is of is asked where the build is known (`record_of`)."""
    if record is None:
        return ""
    if cargo_profile != "release":
        return f"a record compiles a release, and this package is a {cargo_profile} one"
    if not any(takes_record(row) for row in rows):
        return "a record compiles the pico C library, and no artifact named is it"
    return ""


def library_graph(platform: dict, row: dict, args: list[str]) -> tuple[capi_library_build.LibraryCrate, list, str]:
    """The crate of the C library `row` for `platform`, the graph of its build with the feature arguments
    `args`, and the compiler (`rustc -vV`): what a record's key is computed from."""
    lib = capi_library_build.library_crate(ROOT / "Cargo.toml", build_package(row), platform["triple"], row["file"])
    return (lib, capi_library_build.graph_refusal(lib, platform["triple"], through_dependency(row, args)),
            capi_library_build.run(["rustc", "-vV"], ROOT))


def record_of(platform: dict, row: dict, build: tuple[list[str], dict[str, str]], record: pathlib.Path,
              reads=library_graph, holds=capi_library_build.record_config) -> pathlib.Path:
    """The configuration that has the C library `row` for `platform` compiled by `record`, once the record's
    key is held to the library of `build` (`holds`), whose crate, graph and compiler `reads` gives."""
    where = library_target_dir(row, platform)
    if where is None:
        raise Refusal(f"{row['id']} is built in no form a record compiles on {platform['triple']}")
    args, env = build
    named = [name for name in library_form(platform) if name in capi_library_build.EXTRA_CONFIGS]
    try:
        lib, graph, rustc = reads(platform, row, args)
        return holds(lib, platform["triple"], graph, args, [f"{name}={value}" for name, value in env.items()],
                     named, record, where / "record", rustc)
    except capi_library_build.Refusal as why:
        raise Refusal(str(why)) from None


def layout_refusal(layout: Layout, platform: dict, rows: list[dict], out: pathlib.Path | None = None) -> str:
    """Why `layout` cannot build the artifacts `rows` for `platform` into `out`, or an empty text: a list of
    its own lays out a C library alone, on a platform whose package form lays code out by a list, and the link
    by a list writes what it packaged to a record; that record and a first link's copy lie outside the package,
    which holds the files its manifest names and no other (`verify_dir`)."""
    if not layout.given:
        return ""
    for what, where in (("the record of what was packaged", layout.record), ("the first link's copy", layout.first)):
        if where is not None and out is not None and where.resolve().is_relative_to(out.resolve()):
            return f"{what}, {where}, must lie outside the package {out}"
    if layout.first is not None and layout.run_text_list is not None:
        return "a first link and a link by a list are two builds; one is asked at a time"
    if (layout.run_text_list is None) != (layout.record is None):
        return "a link by a list names the record of what it packaged (--run-text with --run-text-record)"
    if not any(row.get("cargo_profile") is not None for row in rows):
        return "a list of its own lays out a C library, and no artifact named is one"
    if capi_library_build.RUN_TEXT not in library_form(platform):
        return f"no list lays a library's code out on {platform['triple']}"
    return ""


def lays_out(platform: dict, row: dict) -> bool:
    """Whether the artifact `row` is a C library whose link `platform`'s package form lays out by a plan."""
    return row.get("cargo_profile") is not None and capi_library_build.RUN_TEXT in library_form(platform)


def laid_out_refusal(same: int, check: int) -> str:
    """Why the link by a list is not packaged, from the exit of `run_text.same` of the first link and it
    (`same`) and of `run_text.check` of it and the list (`check`), or an empty text when it is."""
    if same != 0:
        return "the link by the list is not the first link's compilation (run-text same said how above)"
    if check != 0:
        return "the list does not lay the link by it out (run-text check said why above)"
    return ""


def build_cwd(row: dict) -> pathlib.Path:
    """The directory the build of the artifact `row` runs in: its own package's for one built from a
    node declaration (a workspace of its own), else wz's workspace's, whose manifest is the root's."""
    return (ROOT / row["manifest"]).parent if row.get("input") == "node" else ROOT


def workspace_target_dir(cwd: pathlib.Path, env: Mapping[str, str] | None = None) -> pathlib.Path:
    """The target directory of a cargo build run in `cwd`, a workspace's root: the one the caller
    named (`CARGO_TARGET_DIR`, else `CARGO_BUILD_TARGET_DIR`, from `cwd` where it is relative),
    else the workspace's `target`, at its product location (`artifact_root`): under
    `WZ_ARTIFACT_ROOT` a directory of the checkout is its mirror under the root, so the build writes
    nothing into the checkout, which a consumer may mount read-only."""
    named = ((os.environ if env is None else env).get("CARGO_TARGET_DIR")
             or (os.environ if env is None else env).get("CARGO_BUILD_TARGET_DIR"))
    return artifact_dir(cwd / named if named else cwd / "target", None if env is None else dict(env), ROOT)


def library_target_dir(row: dict, platform: dict, env: Mapping[str, str] | None = None) -> pathlib.Path | None:
    """Where the artifact `row` is built for `platform`: `FORM_TARGET` under the workspace's
    target directory (`workspace_target_dir`) for a C library built in a package form, `None` (the
    workspace's own) for any other build."""
    if row.get("cargo_profile") is None or not library_form(platform):
        return None
    return workspace_target_dir(build_cwd(row), env) / FORM_TARGET


def build_target_dir(row: dict, platform: dict, env: Mapping[str, str] | None = None) -> pathlib.Path | None:
    """The target directory the build of `row` for `platform` names (`--target-dir`): a C
    library's package form its own (`library_target_dir`); under an artifact root any other build
    the workspace's at its place under the root, which cargo, not knowing the root, would put in the
    checkout; else none, the build being cargo's own."""
    formed = library_target_dir(row, platform, env)
    if formed is not None or not root_set(env):
        return formed
    return workspace_target_dir(build_cwd(row), env)


def checkout_write_refusal(named: dict[str, pathlib.Path | None], env: Mapping[str, str] | None = None) -> str:
    """Why the paths a caller `named` (by the option that names each) cannot be written, or an empty
    text: under an artifact root nothing is written into the checkout, so a path inside it is refused
    by its option, as the cargo shim refuses a target directory there (scripts/lib/artifact-root-bin)."""
    if not root_set(env):
        return ""
    given = None if env is None else dict(env)
    inside = [f"{option} {path}" for option, path in named.items()
              if path is not None and artifact_dir(path, given, ROOT) != pathlib.Path(
                  os.path.normpath(os.path.abspath(path)))]
    if not inside:
        return ""
    return (f"{', '.join(inside)}: inside the checkout ({ROOT}), and {ARTIFACT_ROOT_ENV} is set, so "
            f"nothing may be written there; name a directory outside it")


def cargo_argv(platform: dict, cross: bool, row: dict, cargo_profile: str,
               extra_args: list[str] | None = None, node: dict | None = None,
               rendered: tuple[pathlib.Path, ...] = (), *,
               laid_out: tuple[str, ...] = (), env: Mapping[str, str] | None = None) -> list[str]:
    """The cargo command that builds one artifact. A platform whose `std` is `build-std` has no
    prebuilt standard library, so the command builds it (`-Z` needs a nightly cargo, which is the
    caller's to put first, as it is the caller's to provide the SDK). An artifact built from a node
    declaration is a binary of a package outside the crates workspace: its own manifest, and the
    features the declaration asks for.

    An artifact that states its own `cargo_profile` (the pico C library, which has no `std` form
    and so does not unwind) is built by that profile and its `cargo_config` whichever profile the
    package asks for, in the package form of the platform's triple (`library_form`) in a target
    directory of its own (`library_target_dir`), and always for the platform's triple named as the
    target: the configuration's code generation flags then reach the library and not the build
    scripts run on the host. Without `laid_out` it is the library's first link; `laid_out`, the arguments
    that lay it out by a plan (`capi_library_build.laid_out_args`), links that compilation again by
    `cargo rustc`, which hands them to the library's own compile alone, so no dependency is compiled
    again. Every build names the target directory `build_target_dir` gives for `env` (the process's when
    not given)."""
    if laid_out and not lays_out(platform, row):
        raise Refusal(f"{row['id']} is laid out by a plan only as a C library on a platform whose form lays code out")
    if row.get("input") == "node":
        argv = ["cargo", "build", "--manifest-path", str(ROOT / row["manifest"]), "--bin", row["bin"],
                "--features", ",".join(node["features"]), "--message-format=json-render-diagnostics", "--locked"]
    else:
        argv = ["cargo", "rustc" if laid_out else "build", "-p", build_package(row),
                "--message-format=json-render-diagnostics", "--locked"]
    own_profile = row.get("cargo_profile")
    if own_profile is not None:
        argv += ["--profile", own_profile, "--config", str(ROOT / row["cargo_config"])]
        # The package form's configurations by their files of the tree: cargo runs the linker in the
        # workspace's root, from which they name their linker scripts by a relative path.
        for name in library_form(platform):
            if name in capi_library_build.EXTRA_CONFIGS:
                argv += ["--config", str(ROOT / "crates" / ".cargo" / f"{name}.toml")]
        # The configurations the build writes: the packaging rule's (`build_normalization.ship_remap`)
        # and the record's (`library_profile.Record.config`), each of which names the target's table and
        # so reaches the library's crates alone, the target being named below.
        for config in rendered:
            argv += ["--config", str(config)]
    elif cargo_profile == "release":
        argv += ["--release"] if row.get("input") == "node" else ["--profile", SHIP_PROFILE]
    placed = build_target_dir(row, platform, env)
    if placed is not None:
        argv += ["--target-dir", str(placed)]
    if cross or own_profile is not None:
        argv += capi_library_build.target_args(platform["triple"])
    if builds_std(platform, cross):
        argv += ["-Z", "build-std=std,panic_abort"]
    return argv + through_dependency(row, extra_args or []) + (["--lib", "--", *laid_out] if laid_out else [])


def cargo_invocation(platform: dict, cross: bool, row: dict, cargo_profile: str,
                     extra_args: list[str] | None = None, extra_env: dict[str, str] | None = None,
                     node: dict | None = None, rendered: tuple[pathlib.Path, ...] = (), *,
                     laid_out: tuple[str, ...] = ()
                     ) -> tuple[list[str], dict[str, str], pathlib.Path]:
    """The command that builds one artifact (`cargo_build`), the environment it adds to the
    caller's, and the directory it runs in."""
    argv = cargo_argv(platform, cross, row, cargo_profile, extra_args, node, rendered, laid_out=laid_out)
    env = dict(extra_env or {})
    if cargo_profile == "release":
        env.update(ship_debug_env("release" if row.get("input") == "node"
                                  else row.get("cargo_profile", SHIP_PROFILE)))
    if row.get("input") == "node":
        env = {**env, "WZ_DECLARED_RS": str(node["generated"]), **node["limits"], **node["policies"]}
    return argv, env, build_cwd(row)


#: The mode scripts/lib/preflight_shapes.py asks for: the cargo commands of a run, printed, none run.
PRINT_CARGO_ARGV = "--print-cargo-argv"
#: What that reader passes for a word the lane computes; a run it decides is refused.
UNKNOWN_WORD = "@UNKNOWN@"
#: The modes of `main` other than `package`: each reads, checks or prints, and none runs cargo.
NO_BUILD_MODES = frozenset({"--sdk-bundle-check",
                            "--write-fixtures", "--check-fixtures", "--record-measured", "--selftest",
                            "--verify"})


def planned_commands(decl: dict, platform_id: str, artifact_ids: list[str], cargo_profile: str,
                     profile_named: tuple[str, str] | None, node_id: str | None, node_file: pathlib.Path | None,
                     capabilities: list[str], layout: Layout = Layout()) -> list[dict]:
    """The cargo commands `package` makes for these arguments, each as {cwd, env, argv} (`cwd`
    from the repository root, `env` what it adds to the caller's), after the refusals it makes
    before it builds; nothing is built or written. The packaging rule's `--config` is left out: it
    holds path maps alone (`build_normalization.ship_remap`), which move no compile, and its file is
    one the build writes. A node given as a file is refused: its constants are generated into the
    build's own directory, which is gone when the build is, and so is a link by a list of its own,
    whose copy of the list is a file the build writes; a first link (`Layout.first`) is printed, and so
    is the first link a plan of the build's own is made of, the compilation its link by the plan keeps."""
    decided = [platform_id, *artifact_ids, cargo_profile, *(profile_named or ()), node_id, *capabilities]
    if UNKNOWN_WORD in decided or node_file is not None:
        raise Refusal("the builds of this run depend on a word not given (a computed value, or a node "
                      "declaration given as a file)")
    if layout.run_text_list is not None:
        raise Refusal("a link by a list of its own is not printed: its copy of the list is a file the build writes")
    platform, rows = preflight(decl, platform_id, artifact_ids)
    refused = layout_refusal(layout, platform, rows)
    if refused:
        raise Refusal(refused)
    check_capabilities(decl, rows, capabilities)
    node = node_input(decl, rows, node_id)
    profile, _ = profile_given(decl, rows, profile_named)
    cross = platform["triple"] != rustc_identity()[1]
    out = []
    for row in rows:
        build = artifact_build(decl, row, profile, capabilities)
        argv, env, cwd = cargo_invocation(platform, cross, row, cargo_profile, build[0] if build else None,
                                          build[1] if build else None,
                                          node if row.get("input") == "node" else None)
        out.append({"cwd": cwd.relative_to(ROOT).as_posix(), "env": env, "argv": argv})
    return out


def link_by_list(platform: dict, cross: bool, row: dict, cargo_profile: str,
                 build: tuple[list[str], dict[str, str]] | None, rendered: tuple[pathlib.Path, ...],
                 first: pathlib.Path, run_text_list: pathlib.Path, fallback: bool = True
                 ) -> tuple[pathlib.Path, list[str], dict[str, list[str]], dict]:
    """The C library `row` linked again by `run_text_list` from the compilation of its first link
    `first` (`cargo_build` with `laid_out`), and the one of the two packaged, with what says which
    and why: the link by the list where it holds the first link's functions at their sizes and the list
    lays it out (`laid_out_refusal`), else the first link, kept beside the build with its debug
    information so the link by the list does not take its place; without `fallback` (the plan of the
    build's own) that is a failure and nothing is packaged. The build's features are its own; the two links
    are of one compilation."""
    where = library_target_dir(row, platform)
    if where is None:
        raise Refusal(f"{row['id']} is built in no form a list lays out on {platform['triple']}")
    kept = where / "first-link" / first.name
    kept.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(first, kept)
    try:
        laid = capi_library_build.laid_out_args(run_text_list, where / "run-text")
    except capi_library_build.Refusal as why:
        raise Refusal(str(why)) from None
    second, features, resolved = cargo_build(platform, cross, row, cargo_profile, build[0] if build else None,
                                             build[1] if build else None, None, rendered, laid_out=laid)
    why = laid_out_refusal(run_text.same(kept, second), run_text.check(second, run_text_list))
    if why and not fallback:
        raise RuntimeError(f"{row['id']} is not laid out by the plan of its own build {run_text_list}: {why}")
    if why:
        print(f"  wz-package: {row['id']} packages its first link, not the one by {run_text_list}: {why}", flush=True)
    said = {"list": str(run_text_list), "list_sha256": hashlib.sha256(run_text_list.read_bytes()).hexdigest(),
            "shipped": "first-link" if why else "laid-out", "why": why}
    return (kept if why else second), features, resolved, said


def own_plan_of(decl: dict, platform: dict, cross: bool, row: dict, cargo_profile: str,
                build: tuple[list[str], dict[str, str]] | None, first: pathlib.Path, features: list[str],
                work: pathlib.Path) -> pathlib.Path:
    """The plan the C library `row` for `platform` is laid out by: a first link run against wz's cells under the
    tracer (`capi_library_build.own_plan`), its probe compiled against that build's own headers. The trace runs on
    the host, so for another triple it is the same build's first link for the host's platform, built here; for the
    host it is `first`, whose features are `features`; a record is of one target, so the host's is compiled
    by none. The plan is kept by its key under the workspace's target
    directory, so a build of the same first link again is not traced again."""
    traced, traced_features = platform, features
    if cross:
        host = rustc_identity()[1]
        traced = next((p for p in decl["platforms"] if p["triple"] == host), None)
        if traced is None or not lays_out(traced, row):
            raise Refusal(f"the plan of {row['id']} for {platform['triple']} is traced on this host, {host}, "
                          "which is no declared platform whose form lays code out")
        ship = library_ship_rule(traced, False, row) if cargo_profile == "release" else None
        first, traced_features, _ = cargo_build(traced, False, row, cargo_profile, build[0] if build else None,
                                                build[1] if build else None, None, (ship[0],) if ship else ())
    include = work / "plan" / row["id"] / "include"
    stage_headers(include, library_config_h(decl, traced["id"], traced_features, build[1] if build else {}))
    where = library_target_dir(row, platform)
    if where is None:
        raise Refusal(f"{row['id']} is built in no form a plan lays out on {platform['triple']}")
    try:
        return capi_library_build.own_plan(first, include, where / "plan" / f"{row['id']}.ld",
                                           workspace_target_dir(build_cwd(row)) / "run-text-plans")
    except capi_library_build.Refusal as why:
        raise Refusal(str(why)) from None


def cargo_build(platform: dict, cross: bool, row: dict, cargo_profile: str,
                extra_args: list[str] | None = None, extra_env: dict[str, str] | None = None,
                node: dict | None = None, rendered: tuple[pathlib.Path, ...] = (), *,
                laid_out: tuple[str, ...] = ()
                ) -> tuple[pathlib.Path, list[str], dict[str, list[str]]]:
    """Build one artifact; the file, the features cargo enabled in the artifact's package, and the
    features it enabled in every package of the build (`read_build`). `laid_out` is `cargo_argv`'s.

    `extra_args` and `extra_env` are what a profile adds: the feature selection and the limits.
    `node` is what a declaration adds to a node-built artifact: the generated constants the build
    includes and the budgets it states. That build runs in its package's own directory, so the
    cargo config there (the image's budgets) applies and the declaration's override it.
    """
    argv, added, cwd = cargo_invocation(platform, cross, row, cargo_profile, extra_args, extra_env, node,
                                        rendered, laid_out=laid_out)
    run = subprocess.run(argv, cwd=cwd, stdout=subprocess.PIPE, text=True, check=False,
                         env={**os.environ, **added})
    if run.returncode != 0:
        raise RuntimeError(f"cargo {argv[1]} -p {build_package(row)} failed ({run.returncode})")
    return read_build(row, run.stdout)


def read_build(row: dict, stdout: str) -> tuple[pathlib.Path, list[str], dict[str, list[str]]]:
    """What cargo's messages (`--message-format=json`) say the build of one artifact made: the
    file, the features of the artifact's `package`, and the features cargo enabled in every package
    of the build (the union over that package's units).

    The manifest's `features` are the features on in the artifact's `package` (an ABI crate, for a
    library) whichever crate makes the file: a build package of its own (the pico C library)
    enables them through its dependency and lists none of them among its own, so they are read
    from the package's units and never from the file's."""
    found = None
    resolved: dict[str, set[str]] = {}
    kind = "cdylib" if row["kind"] == "shared-library" else "bin"
    for line in stdout.splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") != "compiler-artifact":
            continue
        pid = msg.get("package_id", "")
        resolved.setdefault(package_name(pid), set()).update(msg.get("features", []))
        if package_name(pid) != build_package(row):
            continue
        if kind not in msg["target"]["kind"]:
            continue
        if row.get("input") == "node" and msg["target"]["name"] != row["bin"]:
            continue
        files =[f for f in msg["filenames"] if f.endswith(".so")] if kind == "cdylib" else [msg.get("executable")]
        if files and files[0]:
            found = pathlib.Path(files[0])
    if found is None:
        raise RuntimeError(f"cargo built nothing that is the {row['kind']} of {build_package(row)}")
    if row["package"] not in resolved:
        raise RuntimeError(f"cargo reported no unit of {row['package']}, whose features {row['id']} "
                           f"records, in the build of {build_package(row)}")
    return found, sorted(resolved[row["package"]]), {p: sorted(f) for p, f in resolved.items()}


def ship_debug_env(cargo_profile: str) -> dict[str, str]:
    """The variable that gives the cargo profile named `cargo_profile` its line tables
    (`SHIP_DEBUG`) over what the profile states, as cargo reads a profile key from the
    environment."""
    return {f"CARGO_PROFILE_{cargo_profile.upper().replace('-', '_')}_DEBUG": SHIP_DEBUG}


def toolchain_objcopy() -> pathlib.Path:
    """`llvm-objcopy` of the pinned toolchain (the `llvm-tools` component rust-toolchain.toml
    lists): it reads an ELF of any machine, so one tool strips the artifacts of every platform, and
    it comes with the compiler that built them. A refusal naming the component when it is absent."""
    crates = ROOT / "crates"
    sysroot = command_output(["rustc", "--print", "sysroot"], crates)
    version = command_output(["rustc", "-vV"], crates)
    host = next((line.split(":", 1)[1].strip() for line in (version or "").splitlines()
                 if line.startswith("host:")), "")
    if sysroot is None or not host:
        raise Refusal("rustc did not state its sysroot and host, so the toolchain's llvm-objcopy "
                      "cannot be found")
    tool = pathlib.Path(sysroot.strip()) / "lib" / "rustlib" / host / "bin" / "llvm-objcopy"
    if not tool.is_file():
        raise Refusal(f"the toolchain has no llvm-objcopy ({tool}): install its llvm-tools "
                      "component, which rust-toolchain.toml lists")
    return tool


def code_moved(before: dict[str, tuple[int, str]], after: dict[str, tuple[int, str]]) -> list[str]:
    """The executable sections two files do not hold alike (`elf_facts.code_digests` of each), by
    name; empty when the code of both is the same at the same addresses."""
    return sorted(name for name in set(before) | set(after) if before.get(name) != after.get(name))


def strip_debug(built: pathlib.Path, shipped: pathlib.Path, debug: pathlib.Path | None,
                objcopy: pathlib.Path, strip_all: bool = False) -> list[str]:
    """Write `built` without its debug information to `shipped`, with `built`'s mode, and its
    debug information alone to `debug` when one is given. With `strip_all` its symbol table goes
    too (`--strip-all`; the exports, `.dynsym`, stay): a shared library is packaged with no symbol
    table (owner, 2026-12-01), and the debug file keeps one. Returns the executable sections
    `shipped` does not hold as `built` does (`code_moved`): taking debug sections off moves no
    code, and a caller refuses a file where it did, since the line tables would describe other code
    than the file holds.

    A library linked in the package form carries its unwind tables in a section that is not loaded
    (`unwind_debug_frame.ROUTED_SECTION`): `shipped` goes without it, and `debug` keeps them as its
    `.debug_frame`, ahead of the descriptions the link wrote there (`keep_frame_descriptions`)."""
    frames = unwind_debug_frame.debug_frame_for(built.read_bytes())
    routed = [] if frames is None else [f"--remove-section={unwind_debug_frame.ROUTED_SECTION}"]
    if debug is not None:
        subprocess.run([str(objcopy), "--only-keep-debug", str(built), str(debug)],
                       capture_output=True, check=True)
        if frames is not None:
            keep_frame_descriptions(debug, frames, objcopy)
    subprocess.run([str(objcopy), "--strip-all" if strip_all else "--strip-debug", *routed, str(built),
                    str(shipped)], capture_output=True, check=True)
    shutil.copymode(built, shipped)
    return code_moved(elf_facts.code_digests(built.read_bytes()),
                      elf_facts.code_digests(shipped.read_bytes()))


def library_ship_rule(platform: dict, cross: bool, row: dict,
                      remap=None) -> tuple[pathlib.Path, list[tuple[str, str]], dict]:
    """The packaging rule (`build_normalization.ship_remap`, or `remap` given in its place) of the C
    library `row` built for `platform`. The rule is named in the body, not as the default: a
    default is evaluated when this file loads, so every mode of the script would reach the rule and
    what it reads of the environment (`lane_digest`), the ones that build nothing too."""
    return (build_normalization.ship_remap if remap is None else remap)(
        ROOT / "Cargo.toml", build_package(row), platform["triple"],
        target_dir=build_target_dir(row, platform), std_source=builds_std(platform, cross))


def shipped_library_findings(platform: dict, row: dict, path: pathlib.Path, root: pathlib.Path,
                             ship: tuple[pathlib.Path, list[tuple[str, str]], dict],
                             locate=None) -> tuple[list[str], list[str]]:
    """What the library at `path` of the package `root`, built by the rule `ship` (`library_ship_rule`),
    holds that a packaged file must not (`shipped_names.path_findings`), and what of its imports could not
    be measured (`shipped_names.judged_imports`)."""
    _, maps, metadata = ship
    blob = path.read_bytes()
    rule = shipped_names.Rule(
        forbidden=tuple(src for src, _ in maps if not src.startswith("/rustc/")),
        internal=shipped_names.internal_names(metadata, build_package(row)), own=(row["file"],),
        exports=needed_exports(platform, blob, locate))
    return shipped_names.path_findings(path, rule, root), shipped_names.judged_imports(blob, exports=rule.exports)[1]


def keep_frame_descriptions(debug: pathlib.Path, frames: bytes, objcopy: pathlib.Path) -> None:
    """Put `frames` (`unwind_debug_frame.debug_frame_for`) into the debug file `debug` as its
    `.debug_frame`, in place of the one the link wrote and of the routed tables, which `frames`
    holds both of. A section added this way lies at address 0, where the routed one was linked, so
    the pointers in it relative to their own place still name the code."""
    with tempfile.TemporaryDirectory() as tmp:
        content = pathlib.Path(tmp) / "debug_frame"
        content.write_bytes(frames)
        subprocess.run([str(objcopy), f"--remove-section={unwind_debug_frame.ROUTED_SECTION}",
                        f"--remove-section={unwind_debug_frame.DEBUG_FRAME}", str(debug)],
                       capture_output=True, check=True)
        subprocess.run([str(objcopy), f"--add-section={unwind_debug_frame.DEBUG_FRAME}={content}", str(debug)],
                       capture_output=True, check=True)


def node_input(decl: dict, rows: list[dict], node_id: str | None, node_file: pathlib.Path | None = None,
               work: pathlib.Path | None = None) -> dict | None:
    """The node declaration the build takes, when an artifact is built from one.

    A node is an input like a profile, resolved (validated, its constants generated) before anything
    is built. It is given one of two ways: a registered name (`--node ID`, a declaration of
    `deploy/nodes/`, whose tracked generated file must be current) or a file (`--node-file PATH`,
    a declaration a consumer wrote, validated the same way and generated into `work`, the build's own
    directory). Either way the node is identified by the digest of the declaration's bytes, which the
    built file carries and the package holds the file to. An artifact built from a declaration with
    none given, a declaration given when no artifact takes one, and both ways at once are each
    refused: the first would build nothing the caller chose, the others would drop a word the caller
    meant.
    """
    wanting = [r["id"] for r in rows if r.get("input") == "node"]
    given = "--node-file" if node_file is not None else "--node" if node_id is not None else None
    if node_id is not None and node_file is not None:
        raise Refusal("--node and --node-file each name the node declaration; give one")
    if not wanting:
        if given is not None:
            raise Refusal(f"{given} names a node declaration, and none of the artifacts is built from one")
        return None
    known = sorted(p.stem for p in wz_node.NODES.glob("*.toml"))
    if given is None:
        raise Refusal(f"{', '.join(wanting)} is built from a node declaration: give a file with --node-file "
                      f"or name a registered one with --node (known: {', '.join(known)})")
    if node_file is not None:
        if work is None:
            raise RuntimeError("a node declaration given as a file needs the build's own directory")
        if not node_file.is_file():
            raise Refusal(f"--node-file {node_file}: no such file")
        try:
            return wz_node.resolve_file(node_file, decl, work)
        except (ValueError, OSError) as err:
            raise Refusal(f"--node-file {node_file.name}: {err}") from err
    if node_id not in known:
        raise Refusal(f"no registered node `{node_id}` (known: {', '.join(known)}); a declaration that is not "
                      "registered is given as a file with --node-file")
    try:
        return wz_node.resolve(node_id, decl)
    except (ValueError, OSError) as err:
        raise Refusal(f"node {node_id}: {err}") from err


def package(decl: dict, platform_id: str, artifact_ids: list[str], out: pathlib.Path, cargo_profile: str,
            profile_named: tuple[str, str] | None = None, node_id: str | None = None,
            node_file: pathlib.Path | None = None, capabilities: list[str] | None = None,
            layout: Layout = Layout(), record: pathlib.Path | None = None) -> int:
    """Build, describe and verify; a declaration given as a file is generated into a directory of
    the build's own, which is gone when the build is. `profile_named` is the option that names the
    profile and its value (`profile_input.given`). `layout` lays the C library's code out, and `record`
    compiles it (`record_of`)."""
    with tempfile.TemporaryDirectory(prefix="wz-package-node-") as work:
        return _package(decl, platform_id, artifact_ids, out, cargo_profile, profile_named, node_id, node_file,
                        pathlib.Path(work), capabilities or [], layout, record)


def _package(decl: dict, platform_id: str, artifact_ids: list[str], out: pathlib.Path, cargo_profile: str,
             profile_named: tuple[str, str] | None, node_id: str | None, node_file: pathlib.Path | None,
             work: pathlib.Path, capabilities: list[str], layout: Layout = Layout(),
             record: pathlib.Path | None = None) -> int:
    platform, rows = preflight(decl, platform_id, artifact_ids)
    refused = layout_refusal(layout, platform, rows, out) or record_refusal(
        record, rows, cargo_profile) or checkout_write_refusal(
        {"--out": out, "--first-link": layout.first, "--run-text-record": layout.record})
    if refused:
        raise Refusal(refused)
    if layout.run_text_list is not None:
        try:
            capi_library_build.run_text_lines(layout.run_text_list)
        except capi_library_build.Refusal as why:
            raise Refusal(str(why)) from None
    if not layout.given and any(lays_out(platform, row) for row in rows):
        untraced = capi_library_build.tracer_refusal()
        if untraced:
            raise Refusal(untraced)
    check_capabilities(decl, rows, capabilities)
    node = node_input(decl, rows, node_id, node_file, work)
    declarations = {node["declaration_sha256"]: node} if node else {}
    # The profile and every library's build, resolved before anything is built or created.
    profile, view = profile_given(decl, rows, profile_named)
    builds = {row["id"]: artifact_build(decl, row, profile, capabilities) for row in rows}
    rustc, host = rustc_identity()
    cross = platform["triple"] != host
    check_toolchain_env(platform, cross)
    if any(row.get("cargo_profile") is not None for row in rows) and capi_library_build.form_items(platform["triple"]):
        unpacked = packed_relocs_refusal(platform)
        print(f"  wz-package: {platform['id']}: the C library's relative relocations are "
              + (f"unpacked: {unpacked}" if unpacked else "packed (DT_RELR)"), flush=True)
    compiled_by = {} if record is None else {
        row["id"]: record_of(platform, row, builds[row["id"]], record) for row in rows if takes_record(row)}
    objcopy = toolchain_objcopy() if cargo_profile == "release" else None
    if out.exists() and any(out.iterdir()):
        raise Refusal(f"{out} exists and is not empty; the entry does not overwrite")
    created = not out.exists()
    out.mkdir(parents=True, exist_ok=True)
    try:
        toolchain = {"rustc": rustc, "cc": cc_identity(platform, cross), "sdk": sdk_identity(platform, cross)}
        entries = []
        shipped: dict[str, dict] = {}
        for row in rows:
            build = builds[row["id"]]
            # A C library's package build is made by the packaging rule and its file held to the
            # check of what it may hold (docs/design/capi-library-build.md section 3).
            ship = (library_ship_rule(platform, cross, row)
                    if row.get("cargo_profile") is not None and cargo_profile == "release" else None)
            rendered = ((ship[0],) if ship else ()) + (
                (compiled_by[row["id"]],) if row["id"] in compiled_by else ())
            laying = lays_out(platform, row)
            built, features, resolved = cargo_build(
                platform, cross, row, cargo_profile,
                build[0] if build else None,
                build[1] if build else None,
                node if row.get("input") == "node" else None,
                rendered)
            if laying and layout.first is not None:
                layout.first.mkdir(parents=True, exist_ok=True)
                shutil.copy2(built, layout.first / built.name)
            elif laying and layout.run_text_list is not None:
                built, features, resolved, shipped[row["id"]] = link_by_list(
                    platform, cross, row, cargo_profile, build, rendered, built, layout.run_text_list)
            elif laying:
                plan = own_plan_of(decl, platform, cross, row, cargo_profile, build, built, features, work)
                built, features, resolved, _ = link_by_list(platform, cross, row, cargo_profile, build,
                                                            rendered, built, plan, fallback=False)
            want = f"lib{row['file']}.so" if row["kind"] == "shared-library" else row["file"]
            if built.name != want:
                raise RuntimeError(f"cargo built {built.name} for {row['id']}, the declaration says {want}")
            # A linker that drops the packing says so in no exit code: the file is the answer.
            if row.get("cargo_profile") is not None and capi_library_build.PACKED_RELOCS in library_form(platform):
                missed = capi_library_build.form_findings(
                    built.read_bytes(), (capi_library_build.DISCARD_UNWIND, capi_library_build.RUN_TEXT))
                if missed:
                    raise RuntimeError(f"{built.name} was built to pack its relative relocations: " + "; ".join(missed))
            sub = "lib" if row["kind"] == "shared-library" else "bin"
            (out / sub).mkdir(exist_ok=True)
            if objcopy is None:
                shutil.copyfile(built, out / sub / want)
            else:
                debug_file = built.with_name(built.name + DEBUG_SUFFIX)
                moved = strip_debug(built, out / sub / want, debug_file, objcopy,
                                    strip_all=row["kind"] == "shared-library")
                if moved:
                    raise RuntimeError(f"taking the debug information off {built.name} changed its "
                                       f"executable sections {', '.join(moved)}")
                # A library of the package form loads no unwind table, and its debug file describes
                # its frames instead (`unwind_debug_frame`): the package holds both to that.
                if (row.get("cargo_profile") is not None
                        and capi_library_build.DISCARD_UNWIND in library_form(platform)):
                    broken = unwind_debug_frame.contract_findings((out / sub / want).read_bytes(),
                                                                  debug_file.read_bytes())
                    if broken:
                        raise RuntimeError(f"{want} and its debug file break the unwind contract: "
                                           + "; ".join(broken))
            # The file a tool runs or loads is the one cargo made, mode and all: an executable
            # copied without its execute bit is a package that cannot be started.
            shutil.copymode(built, out / sub / want)
            if ship is not None:
                found, unmeasured = shipped_library_findings(platform, row, out / sub / want, out, ship)
                for line in unmeasured:
                    print(f"  wz-package NOT MEASURED: {sub}/{want}: {line}")
                if found:
                    raise RuntimeError(f"{sub}/{want} holds what a packaged file must not: " + "; ".join(found))
            blob = (out / sub / want).read_bytes()
            entries.append(artifact_entry(decl, platform, row, f"{sub}/{want}", blob, features, resolved,
                                          declarations))
            # The headers a program compiles against this library, its config.h rendered from what this
            # build was: the features cargo enabled in the ABI crate and the limits it ran under.
            if carries_headers(row):
                stage_headers(out / INCLUDE_DIR, library_config_h(decl, platform["id"], features,
                                                                  build[1] if build else {}))
        bundled = bundle(platform, entries, out)
        inputs = []
        if node is not None:
            # The declaration travels with what was built from it: the bytes the build read.
            (out / "node").mkdir(exist_ok=True)
            (out / declaration_path(node["id"])).write_bytes(node["source"])
            inputs.append(input_entry(node))
        if profile is not None and not profile.registered:
            (out / "profile").mkdir(exist_ok=True)
            (out / profile_path(profile.id)).write_bytes(profile.source)
            inputs.append(profile_entry(profile))
        if record is not None:
            # The key alone travels: it names the record by its digest, and the record is read by a build.
            key = record.with_suffix(".json").read_bytes()
            (out / "record").mkdir(exist_ok=True)
            (out / record_path(record.stem)).write_bytes(key)
            inputs.append(record_entry(record.stem, key))
        shipped_headers = header_entries({p.relative_to(out).as_posix(): p.read_bytes()
                                          for p in (out / INCLUDE_DIR).rglob("*") if p.is_file()})
        manifest = assemble(decl, platform, git_state(), toolchain, entries, view, bundled, inputs, shipped_headers)
        (out / MANIFEST_NAME).write_text(render(manifest), encoding="utf-8")
        findings = verify_dir(out, decl)
        if findings:
            raise RuntimeError("the manifest just written does not verify: " + "; ".join(findings))
        for line in unmeasured_assumptions(out, decl):
            print(f"  wz-package NOT MEASURED: {line}")
        if layout.record is not None:
            layout.record.write_text(json.dumps({"layout": "own", "artifacts": shipped}, indent=1, sort_keys=True)
                                     + "\n", encoding="utf-8")
    except BaseException:
        # A refusal and a failure alike leave nothing a tool could read as a package.
        if created:
            shutil.rmtree(out)
        else:
            for leftover in out.iterdir():
                shutil.rmtree(leftover) if leftover.is_dir() else leftover.unlink()
        raise
    print(f"  wz-package: {platform['id']}: {len(entries)} artifact(s) and {len(bundled)} bundled "
          f"librar{'y' if len(bundled) == 1 else 'ies'} in {out}, manifest verified")
    return 0


# ---------------------------------------------------------------------------
# Self-test: synthetic artifacts, so every refusal and finding has a file whose defect is known
# ---------------------------------------------------------------------------


def _stamp(family: str, revision: int = 1, layout: dict | None = None) -> bytes:
    return json.dumps({"schema": 1, "family": family, "revision": revision, "layout": layout or {}},
                      separators=(",", ":")).encode() + b"\x00"


def _facts(roles: list[str] | None = None, lists: dict[str, list[str]] | None = None) -> bytes:
    lists = {"driver_roles": roles} if lists is None else lists
    return json.dumps({"schema": 1, "lists": lists}, separators=(",", ":")).encode() + b"\x00"


# The machine, the loader and the C library's version needs a synthetic file of each platform has, so
# a synthetic package reads like one of that platform (the selftest's default is the x86_64 host).
SYNTHETIC_TARGETS = {
    "x86_64-unknown-linux-gnu": (62, "/lib64/ld-linux-x86-64.so.2", [("libc.so.6", ["GLIBC_2.17", "GLIBC_2.34"])]),
    "aarch64-linux-android": (183, "/system/bin/linker64", []),
}


def _synthetic(row: dict, needed: list[str], roles: list[str] | None = None, family: str | None = None,
               revision: int = 1, facts_lists: dict[str, list[str]] | None = None,
               triple: str = "x86_64-unknown-linux-gnu", imports: list[str] | None = None,
               notes_of: str | None = None) -> bytes:
    machine, interp, verneed = SYNTHETIC_TARGETS[triple]
    notes = [(elf_facts.STAMP_SECTION, elf_facts.STAMP_OWNER, 1, _stamp(family or row["family"], revision))]
    if roles is not None:
        notes.append((elf_facts.FACTS_SECTION, elf_facts.STAMP_OWNER, 2, _facts(roles)))
    elif facts_lists is not None:
        notes.append((elf_facts.FACTS_SECTION, elf_facts.STAMP_OWNER, 2, _facts(lists=facts_lists)))
    if notes_of is not None:
        notes.append((notes_of, "n", 1, b"\0"))
    return elf_facts.build_test_elf(
        notes_=notes, needed=needed, machine=machine,
        soname=f"lib{row['file']}.so" if row["kind"] == "shared-library" else None,
        interp=interp if row["kind"] == "executable" else None,
        verneed=verneed, symbols=[(name, False, True) for name in imports or []] or None)


# ---------------------------------------------------------------------------
# Fixtures (docs/target-build-contract.md step 7): one corpus a consumer's reader and this gate are
# both held to
# ---------------------------------------------------------------------------

FIXTURES = ROOT / "deploy" / "fixtures" / "manifests"
FIXTURE_INDEX = "index.json"
FIXTURE_SCHEMA = 1
# What a reader needs to see a defect: the manifest's keys (`shape`), the manifest alone, read for
# its own consistency (`manifest`), or the files it describes, measured again (`files`).
FIXTURE_LEVELS = {
    "shape": "the keys of the manifest, in order, none more (shape_findings)",
    "manifest": "the manifest alone, read for its own consistency (the closure, the inputs, the paths)",
    "files": "the files the manifest describes, measured again from their bytes",
}
FIXTURE_BUILT_FROM = {"commit": "0" * 40, "tree_clean": True}


def _fixture_packages(decl: dict) -> dict[str, tuple[str, dict, dict[str, bytes]]]:
    """The valid synthetic packages, by name: (platform id, manifest, files by path). Each is what
    `package` writes for its inputs, made from synthetic files instead of a build."""
    arts = {a["id"]: a for a in decl["artifacts"]}
    plats = {p["id"]: p for p in decl["platforms"]}
    toolchain = {"rustc": "rustc 0 (synthetic)", "cc": None, "sdk": None}
    out: dict[str, tuple[str, dict, dict[str, bytes]]] = {}

    host = plats["linux-x86_64-glibc"]
    needs = [n for n in host["system_assumed"] if not n.startswith("ld-")]
    pico, demo = arts["capi-pico"], arts["ap-demo"]
    files = {"lib/libwz_capi_pico.so": _synthetic(pico, needs),
             "bin/wz-ap-demo": _synthetic(demo, needs, roles=["publish", "subscribe"]),
             **_synthetic_headers(decl, host["id"], pico, ["peer", "scout", "link-udp", "multi-thread"])}
    resolved = {"wz-runtime-tokio": sorted(r["feature"] for r in decl["package_features"])}
    entries = [artifact_entry(decl, host, pico, "lib/libwz_capi_pico.so", files["lib/libwz_capi_pico.so"],
                              ["peer", "scout", "link-udp", "multi-thread"]),
               artifact_entry(decl, host, demo, "bin/wz-ap-demo", files["bin/wz-ap-demo"],
                              ["zenoh-config"], resolved)]
    out["host-library-and-executable"] = (host["id"], assemble(decl, host, FIXTURE_BUILT_FROM, toolchain, entries,
                                                               headers=header_entries(files)), files)
    # The same package as an entry before the split wrote it: valid, its bound not split.
    unsplit = [{k: v for k, v in e.items() if k in UNSPLIT_ARTIFACT_KEYS} for e in entries]
    out["host-unsplit-bound"] = (host["id"], assemble(decl, host, FIXTURE_BUILT_FROM, toolchain, unsplit,
                                                      headers=header_entries(files)), files)

    android = plats["android-arm64"]
    runtime = android["bundle_from_sdk"][0]
    triple = android["triple"]
    lib = _synthetic(pico, [*android["system_assumed"], runtime], triple=triple)
    bundled_blob = elf_facts.build_test_elf(needed=list(android["system_assumed"]), soname=runtime,
                                            machine=SYNTHETIC_TARGETS[triple][0])
    files = {"lib/libwz_capi_pico.so": lib, bundled_path(runtime): bundled_blob,
             **_synthetic_headers(decl, android["id"], pico, ["peer", "link-udp"])}
    entries = [artifact_entry(decl, android, pico, "lib/libwz_capi_pico.so", lib, ["peer", "link-udp"])]
    bundled = [bundled_entry(android, runtime, bundled_blob)]
    sdk_toolchain = {**toolchain, "sdk": {"kind": "android-ndk", "revision": "0 (synthetic)"}}
    out["android-bundled-runtime"] = (android["id"], assemble(decl, android, FIXTURE_BUILT_FROM, sdk_toolchain,
                                                              entries, None, bundled, None, header_entries(files)),
                                      files)

    node_row = arts["declared-node"]
    view = wz_node.resolve("slot-answerer", decl)
    blob = _synthetic(node_row, needs, facts_lists={"node_id": [view["id"]],
                                                    "declaration_sha256": [view["declaration_sha256"]]})
    files = {"bin/declared-node": blob, declaration_path(view["id"]): view["source"]}
    entries = [artifact_entry(decl, host, node_row, "bin/declared-node", blob, view["features"], None,
                              {view["declaration_sha256"]: view})]
    out["host-declared-node"] = (host["id"], assemble(decl, host, FIXTURE_BUILT_FROM, toolchain, entries, None,
                                                      None, [input_entry(view)]), files)
    return out


def _flip_last(blob: bytes) -> bytes:
    return blob[:-1] + bytes([blob[-1] ^ 0xFF])


def _synthetic_headers(decl: dict, platform_id: str, row: dict, features: list[str]) -> dict[str, bytes]:
    """A pico library's headers in a synthetic package of it built with `features` on its ABI's original
    configuration: the API's and wz's entry headers as synthetic text, and the config.h `package` renders
    for that build (`library_config_h`)."""
    return {f"{INCLUDE_DIR}/zenoh-pico.h": b"/* synthetic: zenoh-pico's API */\n",
            f"{INCLUDE_DIR}/zext.h": b"/* synthetic: wz's own doors */\n",
            CONFIG_H: library_config_h(decl, platform_id, features, build_limits(decl, row, None)).encode("utf-8")}


def _edit_config_h(manifest: dict, files: dict[str, bytes]) -> None:
    """A config.h that is not its build's, its entry in the manifest measured again: only the render can
    tell it from the build's."""
    files[CONFIG_H] = files[CONFIG_H] + b"#define WZ_SYNTHETIC_EDIT 1\n"
    manifest["headers"] = header_entries(files)


def _drop_headers(manifest: dict, files: dict[str, bytes]) -> None:
    """A package of a pico library written with no headers, as an entry before them wrote it."""
    for path in [p for p in files if p.startswith(INCLUDE_DIR + "/")]:
        files.pop(path)
    manifest.pop("headers")


# The invalid synthetic packages: (name, the valid package it damages, level, the words of the
# finding this gate reports, the damage to (manifest, files)). Each has one defect.
FIXTURE_DAMAGES = [
    ("shape-extra-key", "host-library-and-executable", "shape", "keys",
     lambda m, f: m.__setitem__("extra", 1)),
    ("manifest-unknown-schema", "host-library-and-executable", "manifest", "schema is 99",
     lambda m, f: m.__setitem__("schema", 99)),
    ("shape-artifact-key-missing", "host-library-and-executable", "shape", "keys",
     lambda m, f: m["artifacts"][0].pop("sha256")),
    ("shape-requires-also-may", "host-library-and-executable", "shape", "in both requires and may_require",
     lambda m, f: m["artifacts"][0]["may_require"].insert(0, "entropy")),
    ("shape-requires-not-the-bound", "host-library-and-executable", "shape", "is not requires and may_require",
     lambda m, f: m["artifacts"][0]["device_requires"].remove("sockets-udp")),
    ("shape-split-and-unsplit", "host-library-and-executable", "shape", "split the bound in one and not",
     lambda m, f: [m["artifacts"][1].pop(k) for k in ("requires", "may_require")]),
    ("manifest-path-leaves-directory", "host-library-and-executable", "manifest", "relative path",
     lambda m, f: m["artifacts"][0].__setitem__("path", "../libwz_capi_pico.so")),
    ("manifest-bundled-nothing-needs", "android-bundled-runtime", "manifest", "nothing in the package needs it",
     lambda m, f: m["artifacts"][0]["elf"]["needed"].pop()),
    ("manifest-bundled-entry-missing", "android-bundled-runtime", "manifest", "the manifest bundles no",
     lambda m, f: m.__setitem__("bundled", [])),
    ("manifest-input-nothing-built-from", "host-declared-node", "manifest", "nothing in it was built from it",
     lambda m, f: m["artifacts"][0]["provides"][0].__setitem__("declaration_sha256", ["0" * 64])),
    ("files-artifact-byte-changed", "host-library-and-executable", "files", "sha256",
     lambda m, f: f.__setitem__("lib/libwz_capi_pico.so", _flip_last(f["lib/libwz_capi_pico.so"]))),
    ("files-artifact-missing", "host-library-and-executable", "files", "is missing",
     lambda m, f: f.pop("bin/wz-ap-demo")),
    ("files-stray-file", "host-library-and-executable", "files", "does not describe",
     lambda m, f: f.__setitem__("lib/stray.so", b"stray")),
    ("files-bundled-other-library", "android-bundled-runtime", "files", "SONAME",
     lambda m, f: f.__setitem__(bundled_path("libc++_shared.so"), elf_facts.build_test_elf(
         needed=["libc.so"], soname="libother.so", machine=183))),
    ("files-declaration-edited", "host-declared-node", "files", "sha256",
     lambda m, f: f.__setitem__("node/slot-answerer.toml", f["node/slot-answerer.toml"] + b"# edited\n")),
    ("files-config-h-not-the-build", "host-library-and-executable", "files", "is not the config.h of the build",
     _edit_config_h),
    ("manifest-pico-without-headers", "host-library-and-executable", "manifest", "carries no headers",
     _drop_headers),
    ("manifest-header-required-missing", "android-bundled-runtime", "manifest", "carries no include/zext.h",
     lambda m, f: (f.pop("include/zext.h"), m.__setitem__("headers", header_entries(f)))),
    ("files-header-missing", "android-bundled-runtime", "files", "is missing",
     lambda m, f: f.pop("include/zenoh-pico.h")),
]


def fixture_corpus(decl: dict) -> list[dict]:
    """Every synthetic case: its path under the corpus, the platform, the expected verdict, and the
    files of the package (the manifest among them), valid ones first."""
    packages = _fixture_packages(decl)
    cases = []
    for name, (platform_id, manifest, files) in packages.items():
        cases.append({"path": f"synthetic/{name}", "platform": platform_id, "expect": {"verdict": "valid"},
                      "files": {**files, MANIFEST_NAME: render(manifest).encode()}})
    for name, base, level, words, damage in FIXTURE_DAMAGES:
        platform_id, manifest, files = packages[base]
        manifest, files = copy.deepcopy(manifest), dict(files)
        damage(manifest, files)
        cases.append({"path": f"synthetic/{name}", "platform": platform_id,
                      "expect": {"verdict": "invalid", "level": level, "finding": words},
                      "files": {**files, MANIFEST_NAME: render(manifest).encode()}})
    return cases


def fixture_index(cases: list[dict], measured: list[pathlib.Path]) -> dict:
    """The corpus's own description, which a reader reads first: each fixture's path, whether it was
    measured from a build or made here, its platform and the verdict this gate gives it."""
    entries = [{"path": c["path"], "origin": "synthetic", "platform": c["platform"], "expect": c["expect"]}
               for c in cases]
    for path in measured:
        manifest = json.loads(path.read_text(encoding="utf-8"))
        entries.append({"path": f"measured/{path.name}", "origin": "measured",
                        "platform": manifest["platform"]["id"], "expect": {"verdict": "valid", "files": False}})
    return {"schema": FIXTURE_SCHEMA, "manifest_schema": MANIFEST_SCHEMA, "levels": FIXTURE_LEVELS,
            "fixtures": entries}


def _write_case(root: pathlib.Path, case: dict) -> None:
    for rel, blob in case["files"].items():
        target = root / case["path"] / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(blob)


def write_fixtures(decl: dict, root: pathlib.Path = FIXTURES) -> int:
    """Write the synthetic corpus and the index; the measured manifests are kept as they are."""
    cases = fixture_corpus(decl)
    if (root / "synthetic").exists():
        shutil.rmtree(root / "synthetic")
    for case in cases:
        _write_case(root, case)
    measured = sorted((root / "measured").glob("*.json")) if (root / "measured").is_dir() else []
    (root / FIXTURE_INDEX).write_text(json.dumps(fixture_index(cases, measured), indent=2) + "\n", encoding="utf-8")
    print(f"  wz-package: wrote {len(cases)} synthetic fixture(s) and the index of {len(measured)} measured one(s)")
    return 0


def fixture_findings(decl: dict, root: pathlib.Path = FIXTURES) -> list[str]:
    """What is wrong with the corpus: synthetic cases that are not what this entry makes now (byte for
    byte, none missing, none more), an index that does not describe the corpus, a case this gate does
    not judge as the index says (a valid one with a finding, an invalid one without its words, or one
    whose level is not where the defect is), and what is wrong with a measured manifest
    (`measured_findings`)."""
    findings: list[str] = []
    cases = fixture_corpus(decl)
    stale = "regenerate with wz_package.py --write-fixtures"
    want = {f"{c['path']}/{rel}": blob for c in cases for rel, blob in c["files"].items()}
    synthetic = root / "synthetic"
    have = {str(p.relative_to(root)): p.read_bytes() for p in synthetic.rglob("*") if p.is_file()} \
        if synthetic.is_dir() else {}
    for rel in sorted(set(want) - set(have)):
        findings.append(f"fixture {rel} is missing: {stale}")
    for rel in sorted(set(have) - set(want)):
        findings.append(f"fixture {rel} is not one this entry makes: {stale}")
    for rel in sorted(set(want) & set(have)):
        if want[rel] != have[rel]:
            findings.append(f"fixture {rel} is not what this entry makes now: {stale}")
    measured = sorted((root / "measured").glob("*.json")) if (root / "measured").is_dir() else []
    index_path = root / FIXTURE_INDEX
    try:
        index = json.loads(index_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        findings.append(f"{FIXTURE_INDEX} is not readable: {err}")
    else:
        if index != fixture_index(cases, measured):
            findings.append(f"{FIXTURE_INDEX} does not describe the corpus: {stale}")
    with tempfile.TemporaryDirectory(prefix="wz-fixtures-") as work:
        for case in cases:
            _write_case(pathlib.Path(work), case)
            directory = pathlib.Path(work) / case["path"]
            manifest = json.loads(case["files"][MANIFEST_NAME])
            found = verify_dir(directory, decl)
            expect = case["expect"]
            if expect["verdict"] == "valid":
                if found:
                    findings.append(f"{case['path']} is indexed valid and this gate finds {found}")
                continue
            if not any(expect["finding"] in f for f in found):
                findings.append(f"{case['path']} is indexed invalid ({expect['finding']!r}) and this gate "
                                f"finds {found}")
            in_shape = bool(shape_findings(manifest))
            if in_shape != (expect["level"] == "shape"):
                findings.append(f"{case['path']} is indexed at level {expect['level']} and its shape is "
                                f"{'not ' if not in_shape else ''}what breaks")
    return findings + measured_findings(decl, root)


def measured_findings(decl: dict, root: pathlib.Path = FIXTURES) -> list[str]:
    """What is wrong with the measured manifests of the corpus, each kept without its files: a shape that
    is not this schema's, headers that are not what its artifacts need (`manifest_header_findings`), a
    platform that is not declared, an executable that names another loader than the platform's
    (`loader_findings`), or a build of no committed tree."""
    findings: list[str] = []
    platforms = {p["id"]: p for p in decl["platforms"]}
    for path in sorted((root / "measured").glob("*.json")):
        try:
            manifest = json.loads(path.read_text(encoding="utf-8"))
        except ValueError as err:
            findings.append(f"measured/{path.name} is not JSON: {err}")
            continue
        shape = shape_findings(manifest)
        for problem in shape or manifest_header_findings(decl, manifest):
            findings.append(f"measured/{path.name}: {problem}: record it again from a build "
                            "(wz_package.py --record-measured DIR)")
        if not isinstance(manifest, dict):
            continue
        if manifest.get("schema") != MANIFEST_SCHEMA:
            findings.append(f"measured/{path.name} is schema {manifest.get('schema')!r}, this entry writes "
                            f"{MANIFEST_SCHEMA}")
        if not (manifest.get("built_from") or {}).get("tree_clean"):
            findings.append(f"measured/{path.name} was built from a tree with uncommitted changes")
        if shape:
            continue
        row = platforms.get(manifest["platform"]["id"])
        if row is None:
            findings.append(f"measured/{path.name}: the platform `{manifest['platform']['id']}` is not declared")
        else:
            findings += [f"measured/{path.name}: {problem} (deploy/wz-config.toml)"
                         for problem in loader_findings(manifest, row)[0]]
    return findings


def record_measured(decl: dict, directory: pathlib.Path, root: pathlib.Path = FIXTURES) -> int:
    """Record a package this entry built and verified as a measured fixture: its manifest, named by
    the platform (and the node, for a node package), from a committed tree only. The files stay out of
    the tree; the measured fixtures are read for their shape, their values and the headers their
    artifacts need, the synthetic ones for every level."""
    findings = verify_dir(directory, decl)
    if findings:
        raise Refusal(f"{directory} does not verify: " + "; ".join(findings))
    text = (directory / MANIFEST_NAME).read_text(encoding="utf-8")
    manifest = json.loads(text)
    if not manifest["built_from"]["tree_clean"]:
        raise Refusal(f"{directory} was built from a tree with uncommitted changes; a measured fixture is "
                      "built from a commit")
    name = manifest["platform"]["id"] + "".join(f"-{i['id']}" for i in manifest["inputs"])
    (root / "measured").mkdir(parents=True, exist_ok=True)
    (root / "measured" / f"{name}.json").write_text(text, encoding="utf-8")
    write_fixtures(decl, root)
    print(f"  wz-package: recorded measured/{name}.json")
    return 0


def profile_door_findings(decl: dict, row: dict, path: pathlib.Path, scratch: pathlib.Path) -> list[str]:
    """Where the profile file `path` is not one build of the pico library `row` through every tool that
    makes it from one: this entry, the Windows packager (`--build`) and the DLL of the size verdict
    (`ship_image.py build`), each asked as its command line asks it, by the cargo arguments, the limits
    and policies, and the digest of the file it records. Nothing is built: the third is given the link its
    packager would make, named in `scratch`."""
    import ship_image

    named = (profile_input.FILE, str(path))
    digest = {"name": path.name, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
    windows = pico_windows_package.resolve_build(decl, *named)
    profile, _ = profile_given(decl, [row], named)
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    asked: list[dict] = []

    def dll_check(profiles: list[str], _arches: list[str]) -> int:
        asked.append(packager.resolve_build(decl, profile_input.REGISTERED, profiles[0]))
        packager.library_features(asked[-1]["features"], table)
        library.first_link_args(scratch / "ship.map")
        packager.linked_findings(types.SimpleNamespace(dll=scratch / "ship.dll"))
        return 0

    library = types.SimpleNamespace(first_link_args=lambda _map: ())
    packager = types.SimpleNamespace(dll_check=dll_check, resolve_build=pico_windows_package.resolve_build,
                                     library_features=pico_windows_package.library_features)
    linked = ship_image.link(packager, library, named, scratch)

    def build_of(plan: dict) -> tuple[list[str], dict[str, str]]:
        return wz_config.cargo_args_of(plan["features"]).split() + plan["patches"], plan["env"]

    said = {"pico_windows_package.py": (build_of(windows), windows["profile_file"]),
            "wz_package.py": (artifact_build(decl, row, profile),
                              {"name": f"{profile.id}.conf", "sha256": profile_entry(profile)["sha256"]}),
            "ship_image.py": (build_of(asked[0]), linked[3])}
    out = [f"{tool} builds {path.name} as {build}, recorded as {file}" for tool, (build, file) in said.items()
           if (build, file) != (build_of(windows), digest)]
    if linked[1] != pico_windows_package.library_features(windows["features"], table):
        out.append(f"ship_image.py links {path.name} with {linked[1]}, not the features of its library")
    return out


def _selftest() -> int:
    """The selftest reads the builds as they are made with no artifact root, whatever the caller's
    environment; a root's own reading is asserted with an environment of its own
    (`_selftest_artifact_root`)."""
    saved = os.environ.pop(ARTIFACT_ROOT_ENV, None)
    try:
        return _selftest_cases()
    finally:
        if saved is not None:
            os.environ[ARTIFACT_ROOT_ENV] = saved


def _selftest_cases() -> int:
    decl = wz_config.load_decl()

    def expect(label: str, condition: bool) -> None:
        if not condition:
            raise AssertionError(f"selftest: {label}")

    def refuses(label: str, words: str, call) -> None:
        try:
            call()
        except Refusal as err:
            expect(f"{label} (the refusal does not say {words!r}: {err})", words in str(err))
            return
        raise AssertionError(f"selftest: {label}: nothing was refused")

    host = "linux-x86_64-glibc"
    assumed = next(p for p in decl["platforms"] if p["id"] == host)["system_assumed"]
    needs = [n for n in assumed if n != "ld-linux-x86-64.so.2"]
    platform, rows = preflight(decl, host, ["ap-demo", "capi-pico"])
    expect("artifacts come out in declaration order, not the caller's", [r["id"] for r in rows] == ["capi-pico", "ap-demo"])

    # The refusals before a build starts.
    refuses("an undeclared platform", "no platform", lambda: preflight(decl, "nowhere", ["capi-pico"]))
    unassessed_decl = copy.deepcopy(decl)
    for p in unassessed_decl["platforms"]:
        if p["id"] == "linux-aarch64-glibc":
            p.pop("os_provides", None)
    refuses("an unassessed platform", "unassessed",
            lambda: preflight(unassessed_decl, "linux-aarch64-glibc", ["capi-pico"]))
    refuses("an undeclared artifact", "no artifact", lambda: preflight(decl, host, ["nope"]))
    cross_platform = next(p for p in decl["platforms"] if p["id"] == "android-arm64")
    saved = {k: os.environ.pop(k) for k in wz_config.toolchain_env(cross_platform) if k in os.environ}
    try:
        refuses("a cross build with no toolchain variable", "CC_aarch64_linux_android",
                lambda: check_toolchain_env(cross_platform, True))
        check_toolchain_env(cross_platform, False)
    finally:
        os.environ.update(saved)

    # A clean package: assemble, write, verify.
    pico = next(a for a in decl["artifacts"] if a["id"] == "capi-pico")
    demo = next(a for a in decl["artifacts"] if a["id"] == "ap-demo")
    pico_blob = _synthetic(pico, needs)
    demo_blob = _synthetic(demo, needs, roles=["publish", "subscribe"])
    pico_features = ["peer", "scout", "link-udp", "multi-thread"]
    demo_features = ["zenoh-config", "other"]
    # What cargo enabled in the runtime for the default build: every feature the declaration assessed.
    demo_resolved = {"wz-runtime-tokio": sorted(r["feature"] for r in decl["package_features"])}
    with tempfile.TemporaryDirectory(prefix="wz-package-") as work:
        out = pathlib.Path(work) / "out"
        (out / "lib").mkdir(parents=True)
        (out / "bin").mkdir()
        (out / "lib" / "libwz_capi_pico.so").write_bytes(pico_blob)
        (out / "bin" / "wz-ap-demo").write_bytes(demo_blob)
        pico_headers = _synthetic_headers(decl, platform["id"], pico, pico_features)
        for rel, blob in pico_headers.items():
            (out / rel).parent.mkdir(parents=True, exist_ok=True)
            (out / rel).write_bytes(blob)
        entries = [
            artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so", pico_blob, pico_features),
            artifact_entry(decl, platform, demo, "bin/wz-ap-demo", demo_blob, demo_features, demo_resolved),
        ]
        manifest = assemble(decl, platform, {"commit": "0" * 40, "tree_clean": True},
                            {"rustc": "rustc 0", "cc": None, "sdk": None}, entries,
                            headers=header_entries(pico_headers))
        expect("the shape of a manifest it wrote is clean", shape_findings(manifest) == [])
        manifest_path = out / MANIFEST_NAME
        manifest_path.write_text(render(manifest), encoding="utf-8")
        expect("the same inputs give the same bytes", render(manifest) == render(copy.deepcopy(manifest)))
        expect("a clean directory verifies", verify_dir(out, decl) == [])
        expect("an executable that names another loader than the platform's does not verify",
               any("an executable's interpreter is" in f for f in verify_dir(out, {**decl, "platforms": [
                   {**p, "loader": "/other/loader"} if p["id"] == host else p for p in decl["platforms"]]})))
        expect("a manifest an entry wrote before the headers has their shape's every other key, and a header "
               "entry of other keys is a shape finding",
               shape_findings({k: v for k, v in manifest.items() if k != "headers"}) == []
               and any("headers[0] has the keys" in f
                       for f in shape_findings({**manifest, "headers": [{"path": CONFIG_H}]})))
        expect("a package's config.h is the render of the build its library records: other features or other "
               "limits are another header",
               (out / CONFIG_H).read_bytes() == library_config_h(decl, platform["id"], entries[0]["features"],
                                                                 build_limits(decl, pico, None)).encode()
               and library_config_h(decl, platform["id"], [*pico_features, "query"], build_limits(decl, pico, None))
               != (out / CONFIG_H).read_text(encoding="utf-8")
               and library_config_h(decl, platform["id"], pico_features,
                                    {**build_limits(decl, pico, None), "WZ_LIMIT_MAX_FACES": "9"})
               != (out / CONFIG_H).read_text(encoding="utf-8"))
        staged = pathlib.Path(work) / "staged"
        config_h = "/* the build's */\n#define Z_FEATURE_MULTI_THREAD 1\n"
        stage_headers(staged / INCLUDE_DIR, config_h)
        staged_files = {p.relative_to(staged).as_posix(): p.read_bytes() for p in staged.rglob("*") if p.is_file()}
        expect("a pico library's package carries zenoh-pico's API, wz's own headers and its build's config.h, "
               "and the manifest lists each",
               all(name in staged_files for name in REQUIRED_HEADERS)
               and f"{INCLUDE_DIR}/zext/api.h" in staged_files and f"{INCLUDE_DIR}/zenoh-pico/api/types.h" in staged_files
               and staged_files[CONFIG_H] == config_h.encode()
               and [e["path"] for e in header_entries({**staged_files, "lib/x.so": b""})] == sorted(staged_files))
        demo_entry = entries[1]
        expect("the session node is present when its feature is on",
               [p["role"] for p in demo_entry["provides"]] == ["session-node", "traffic-driver"])
        expect("the driver roles are the facts note's, in the manifest",
               demo_entry["provides"][1]["driver_roles"] == ["publish", "subscribe"])
        expect("a library's device_requires is what its capabilities and its own surface may ask",
               entries[0]["device_requires"]
               == ["entropy", "interface-list", "multicast", "name-resolution", "sockets-tcp", "sockets-udp",
                   "threads", "wall-clock"])
        expect("an executable's is the base, its own package's and what its runtime features may ask",
               demo_entry["device_requires"]
               == ["entropy", "filesystem", "interface-list", "multicast", "name-resolution", "sockets-tcp",
                   "sockets-udp", "threads", "wall-clock"]
               and demo_entry["unassessed_features"] == [])
        expect("what every run asks for is required, and the rest of the bound may be asked",
               all(e["requires"] == ["entropy", "threads"] for e in entries)
               and entries[0]["may_require"] == ["interface-list", "multicast", "name-resolution", "sockets-tcp",
                                                 "sockets-udp", "wall-clock"]
               and demo_entry["may_require"] == ["filesystem", "interface-list", "multicast", "name-resolution",
                                                 "sockets-tcp", "sockets-udp", "wall-clock"])
        unknown = artifact_entry(decl, platform, demo, "bin/wz-ap-demo", demo_blob, demo_features,
                                 {"wz-runtime-tokio": [*demo_resolved["wz-runtime-tokio"], "transport-link-ws"]})
        expect("an enabled runtime feature nobody assessed makes it unknown and is named",
               unknown["device_requires"] is None
               and unknown["unassessed_features"] == ["wz-runtime-tokio/transport-link-ws"])
        expect("an unassessed feature leaves what every run requires known, and what it may ask unknown",
               unknown["requires"] == ["entropy", "threads"] and unknown["may_require"] is None)
        expect("the shape of an unknown entry keeps the invariant", requires_findings("u", unknown) == [])

        def broken(**changed) -> list[str]:
            return requires_findings("e", {**demo_entry, **changed})

        expect("a facility in both requires and may_require is a finding",
               "in both" in " ".join(broken(may_require=["entropy", *demo_entry["may_require"]])))
        expect("a device_requires that is not the two together is a finding",
               "not requires and may_require together" in " ".join(broken(device_requires=["threads"])))
        expect("a null on one side of the bound and not the other is a finding",
               "one of may_require" in " ".join(broken(may_require=None, unassessed_features=["p/f"])))
        expect("an unknown bound with no unassessed feature is a finding",
               "no unassessed feature" in " ".join(broken(may_require=None, device_requires=None)))
        expect("a known bound with an unassessed feature is a finding",
               "is not empty" in " ".join(broken(unassessed_features=["p/f"])))
        expect("a manifest whose entry breaks the invariant has a shape finding",
               any("in both" in f for f in shape_findings(
                   {**manifest, "artifacts": [{**demo_entry, "requires": ["entropy", "sockets-tcp", "threads"]}]})))
        bare = artifact_entry(decl, platform, demo, "bin/wz-ap-demo", demo_blob, demo_features)
        expect("an executable with no resolved runtime features asks for the base and its own package's",
               bare["device_requires"] == sorted(set(decl["os_base"]) | {"filesystem", "wall-clock"}))
        expect("a file whose imports its bound covers is described",
               artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so",
                              _synthetic(pico, needs, imports=["getaddrinfo", "pthread_create", "socket"]),
                              pico_features)["device_requires"] is not None)
        # Without the pico surface's own row, its clock read is outside the bound.
        unassessed_surface = copy.deepcopy(decl)
        unassessed_surface["assessed_packages"] = [p for p in decl["assessed_packages"]
                                                   if p["package"] != pico["package"]]
        for imports, words, dec in ((["getaddrinfo", "unix_only_call"], None, decl),
                                    (["gettimeofday"], None, decl),
                                    (["gettimeofday"], "so it may ask for wall-clock, which its bound lacks",
                                     unassessed_surface),
                                    (["fork"], "a request no facility of the vocabulary names", decl)):
            blob = _synthetic(pico, needs, imports=imports)
            try:
                artifact_entry(dec, platform, pico, "lib/libwz_capi_pico.so", blob, ["peer"])
            except Refusal as err:
                expect(f"imports {imports} refute the bound with {words!r} ({err})",
                       words is not None and words in str(err))
            else:
                expect(f"imports {imports} are within the bound", words is None)
        expect("the glibc floor is measured", entries[0]["elf"]["os_floor"]["glibc"] == "GLIBC_2.34")
        no_config = artifact_entry(decl, platform, demo, "bin/wz-ap-demo", demo_blob, ["other"], demo_resolved)
        expect("the session node is absent when its feature is off",
               [p["role"] for p in no_config["provides"]] == ["traffic-driver"])

        def verified_after(label: str, damage, words: str) -> None:
            """Damage a copy of the clean directory, and the gate must say `words`."""
            copy_dir = pathlib.Path(work) / "copy"
            if copy_dir.exists():
                shutil.rmtree(copy_dir)
            shutil.copytree(out, copy_dir)
            damage(copy_dir)
            found = verify_dir(copy_dir, decl)
            expect(f"{label}: not reported ({found})", any(words in f for f in found))

        def flip(dir_: pathlib.Path) -> None:
            file = dir_ / "bin" / "wz-ap-demo"
            data = bytearray(file.read_bytes())
            data[-1] ^= 0xFF
            file.write_bytes(bytes(data))

        verified_after("a byte of an artifact changed", flip, "sha256")
        verified_after("an artifact replaced by one that needs another library",
                       lambda d: (d / "bin" / "wz-ap-demo").write_bytes(_synthetic(demo, [*needs, "libfoo.so.1"],
                                                                                    roles=["publish", "subscribe"])),
                       "libfoo.so.1")
        verified_after("an artifact of another family",
                       lambda d: (d / "bin" / "wz-ap-demo").write_bytes(
                           _synthetic(demo, needs, roles=["publish", "subscribe"], family="capi-c")),
                       "family")
        verified_after("an artifact removed", lambda d: (d / "bin" / "wz-ap-demo").unlink(), "is missing")
        verified_after("a file the manifest does not describe",
                       lambda d: (d / "lib" / "stray.so").write_bytes(b"x"), "does not describe")
        verified_after("a revision moved in the file only",
                       lambda d: (d / "lib" / "libwz_capi_pico.so").write_bytes(_synthetic(pico, needs, revision=9)),
                       "revision")

        def edit_manifest(dir_: pathlib.Path, fn) -> None:
            data = json.loads((dir_ / MANIFEST_NAME).read_text())
            fn(data)
            (dir_ / MANIFEST_NAME).write_text(json.dumps(data, indent=2) + "\n")

        verified_after("a hash edited by hand", lambda d: edit_manifest(
            d, lambda m: m["artifacts"][0].__setitem__("sha256", "0" * 64)), "sha256")
        verified_after("a feature list edited so a role appears or goes", lambda d: edit_manifest(
            d, lambda m: m["artifacts"][1].__setitem__("features", ["other"])), "provides")
        verified_after("a key added to the manifest", lambda d: edit_manifest(
            d, lambda m: m.__setitem__("extra", 1)), "keys")
        verified_after("a key missing from an artifact", lambda d: edit_manifest(
            d, lambda m: m["artifacts"][0].pop("sha256")), "keys")
        verified_after("an unknown schema", lambda d: edit_manifest(d, lambda m: m.__setitem__("schema", 99)), "schema")
        verified_after("a platform edited away from its declaration", lambda d: edit_manifest(
            d, lambda m: m["platform"].__setitem__("triple", "aarch64-linux-android")), "differs from its declaration")
        verified_after("a path that leaves the directory", lambda d: edit_manifest(
            d, lambda m: m["artifacts"][0].__setitem__("path", "../x")), "relative path")
        verified_after("the manifest removed", lambda d: (d / MANIFEST_NAME).unlink(), "is missing")
        verified_after("a manifest that is not JSON", lambda d: (d / MANIFEST_NAME).write_text("{"), "not readable")

    # The refusals while describing a build.
    refuses("a NEEDED nobody assumed", "libfoo.so.1",
            lambda: artifact_entry(decl, platform, demo, "bin/wz-ap-demo",
                                   _synthetic(demo, [*needs, "libfoo.so.1"], roles=["publish"]), demo_features))
    for mark, notes_of, imports in (("__llvm_covmap", "__llvm_covmap", None), ("__llvm_prf_cnts", "__llvm_prf_cnts", None),
                                    ("__asan_init", None, ["__asan_init"])):
        refuses(f"a library that holds {mark}, which an instrumented build alone does", "instrumented",
                lambda notes_of=notes_of, imports=imports: artifact_entry(
                    decl, platform, pico, "lib/libwz_capi_pico.so",
                    _synthetic(pico, needs, imports=imports, notes_of=notes_of), pico_features))
    refuses("a build with a test world in it", "zenoh, which tests alone turn on",
            lambda: artifact_entry(decl, platform, demo, "bin/wz-ap-demo", _synthetic(demo, needs, roles=["publish"]),
                                   demo_features, {**demo_resolved, "zenoh": ["engine-coop", "test-support"]}))
    refuses("a stamp of another family", "family",
            lambda: artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so",
                                   _synthetic(pico, needs, family="capi-c"), pico_features))
    refuses("an executable built without its facts note", "facts note",
            lambda: artifact_entry(decl, platform, demo, "bin/wz-ap-demo", _synthetic(demo, needs), demo_features))
    # A node built from a declaration (T8, docs/target-build-contract.md 5b): the file says which node
    # it is and which declaration it was built from, and the entry holds both to the declaration now.
    node_row = next(a for a in decl["artifacts"] if a["id"] == "declared-node")
    view = wz_node.resolve("slot-answerer", decl)
    held = {view["declaration_sha256"]: view}
    node_lists = {"node_id": ["slot-answerer"], "declaration_sha256": [view["declaration_sha256"]]}

    def node_file(**changed) -> bytes:
        return _synthetic(node_row, needs, facts_lists={**node_lists, **changed})

    def node_entry(blob: bytes, features: list[str] | None = None, plat: dict | None = None,
                   dec: dict | None = None) -> dict:
        return artifact_entry(dec or decl, plat or platform, node_row, "bin/declared-node", blob,
                              view["features"] if features is None else features, None, held)

    described = node_entry(node_file())
    expect("a node's role carries its id and the declaration's digest, read from the file",
           described["provides"] == [{"role": "declared-node", **node_lists}])
    expect("a node asks for entropy and the socket its endpoint uses on every run, and nothing more",
           described["requires"] == described["device_requires"] == ["entropy", "sockets-tcp"]
           and described["may_require"] == [] and described["unassessed_features"] == [])

    def node_package(where: pathlib.Path, resolved: dict, blob: bytes) -> pathlib.Path:
        """A package of one node file and the declaration it was built from, as `package` writes it."""
        (where / "bin").mkdir(parents=True)
        (where / "bin" / "declared-node").write_bytes(blob)
        (where / "node").mkdir()
        (where / declaration_path(resolved["id"])).write_bytes(resolved["source"])
        entry = artifact_entry(decl, platform, node_row, "bin/declared-node", blob, resolved["features"], None,
                               {resolved["declaration_sha256"]: resolved})
        manifest = assemble(decl, platform, {"commit": "0" * 40, "tree_clean": True},
                            {"rustc": "rustc 0", "cc": None, "sdk": None}, [entry], None, None,
                            [input_entry(resolved)])
        expect("the shape of a node manifest is clean", shape_findings(manifest) == [])
        (where / MANIFEST_NAME).write_text(render(manifest), encoding="utf-8")
        return where

    with tempfile.TemporaryDirectory(prefix="wz-package-node-") as node_work:
        root = pathlib.Path(node_work)
        node_out = node_package(root / "out", view, node_file())
        expect(f"a clean node directory verifies ({verify_dir(node_out, decl)})", verify_dir(node_out, decl) == [])
        expect("the package carries the declaration's bytes, named by the node's id",
               (node_out / "node" / "slot-answerer.toml").read_bytes() == (wz_node.NODES / "slot-answerer.toml").read_bytes())
        # A declaration nobody registered: a consumer's file, which the package carries and verify
        # resolves from those bytes alone.
        (root / "mine").mkdir()
        mine = root / "mine" / "slot-answerer.toml"
        mine.write_text(view["source"].decode().replace('help = "', 'help = "A copy outside the registry. ', 1))
        (root / "gen").mkdir()
        outside = wz_node.resolve_file(mine, decl, root / "gen")
        expect("a declaration outside the registry has a digest of its own",
               outside["declaration_sha256"] != view["declaration_sha256"])
        foreign = node_package(root / "foreign", outside,
                               node_file(declaration_sha256=[outside["declaration_sha256"]]))
        expect(f"a package built from a declaration nobody registered verifies from what it carries "
               f"({verify_dir(foreign, decl)})", verify_dir(foreign, decl) == [])

        def node_found(label: str, damage, words: str) -> None:
            """Damage a copy of the clean node package, and the gate must say `words`."""
            copy_dir = root / "copy"
            if copy_dir.exists():
                shutil.rmtree(copy_dir)
            shutil.copytree(node_out, copy_dir)
            damage(copy_dir)
            found = verify_dir(copy_dir, decl)
            expect(f"{label}: not reported ({found})", any(words in f for f in found))

        def edit_node_manifest(fn):
            def damage(dir_: pathlib.Path) -> None:
                data = json.loads((dir_ / MANIFEST_NAME).read_text())
                fn(data)
                (dir_ / MANIFEST_NAME).write_text(json.dumps(data, indent=2) + "\n")
            return damage

        def flip_declaration(dir_: pathlib.Path) -> None:
            file = dir_ / "node" / "slot-answerer.toml"
            file.write_bytes(file.read_bytes() + b"# edited after the build\n")

        node_found("a node file built from another declaration",
                   lambda d: (d / "bin" / "declared-node").write_bytes(node_file(declaration_sha256=["0" * 64])),
                   "nobody declares")
        node_found("the carried declaration edited after the build", flip_declaration, "sha256")
        node_found("the carried declaration edited after the build, seen from the node", flip_declaration,
                   "nobody declares")
        node_found("the carried declaration removed", lambda d: (d / "node" / "slot-answerer.toml").unlink(),
                   "is missing")
        node_found("the declaration's entry removed from the manifest, its file left",
                   edit_node_manifest(lambda m: m["inputs"].pop()), "does not describe")
        node_found("a declaration path that leaves the directory",
                   edit_node_manifest(lambda m: m["inputs"][0].__setitem__("path", "../slot-answerer.toml")),
                   "inside the directory")
        node_found("a carried declaration nothing was built from",
                   edit_node_manifest(lambda m: m["artifacts"][0]["provides"][0].__setitem__(
                       "declaration_sha256", ["0" * 64])), "nothing in it was built from it")

        def invalid_declaration(dir_: pathlib.Path) -> None:
            file = dir_ / "node" / "slot-answerer.toml"
            file.write_bytes(file.read_bytes().replace(b"schema = 1\n", b""))
            data = json.loads((dir_ / MANIFEST_NAME).read_text())
            data["inputs"][0]["sha256"] = hashlib.sha256(file.read_bytes()).hexdigest()
            data["inputs"][0]["size"] = len(file.read_bytes())
            (dir_ / MANIFEST_NAME).write_text(json.dumps(data, indent=2) + "\n")

        node_found("a carried declaration that does not validate", invalid_declaration, "does not resolve")
    refuses("a node file whose declaration the package does not carry", "nobody declares",
            lambda: node_entry(node_file(declaration_sha256=["0" * 64])))
    refuses("a node file that names another node than its declaration", "says it is the node `nope`",
            lambda: node_entry(node_file(node_id=["nope"])))
    refuses("a node file with no facts note", "has no single",
            lambda: node_entry(_synthetic(node_row, needs)))
    refuses("a node file with two ids", "has no single",
            lambda: node_entry(node_file(node_id=["slot-answerer", "other"])))
    refuses("a node built with features its declaration does not ask for", "asks for",
            lambda: node_entry(node_file(), features=["declared", "tls"]))
    expect("the package's default feature, which cargo lists, is not a choice",
           node_entry(node_file(), features=["declared", "default"])["features"] == ["declared", "default"])
    no_tcp = copy.deepcopy(decl)
    for p in no_tcp["platforms"]:
        if p["id"] == host:
            p["os_provides"] = [f for f in p["os_provides"] if f != "sockets-tcp"]
    refuses("a node whose endpoint asks for a socket the platform lacks",
            "which platform linux-x86_64-glibc does not provide",
            lambda: node_entry(node_file(), plat=next(p for p in no_tcp["platforms"] if p["id"] == host),
                               dec=no_tcp))
    # No platform row names an operating system the port lacks, so one is made: the Android row moved
    # to an OS nobody ported to.
    no_port = copy.deepcopy(decl)
    for p in no_port["platforms"]:
        if p["id"] == "android-arm64":
            p["os"] = "haiku"
    refuses("a node for a platform whose operating system has no port",
            "operating system haiku): its runtime is the posix port, which is written for Linux, "
            "Android and QNX Neutrino only",
            lambda: preflight(no_port, "android-arm64", ["declared-node"]))
    plain, nodes = lane_plan(no_port, "android-arm64")
    expect("the lane asks a platform whose operating system has no port for no node",
           nodes == [] and "declared-node" not in plain and plain != [])
    for with_port in ("android-arm64", "qnx710-iosock-aarch64", "qnx710-iopkt-aarch64"):
        expect(f"a node is accepted for the {with_port} platform, whose port exists",
               preflight(decl, with_port, ["declared-node"])[1] == [node_row])
    registered = sorted(p.stem for p in wz_node.NODES.glob("*.toml"))
    for with_port in ("android-arm64", "qnx710-iosock-aarch64", "linux-aarch64-glibc"):
        plain, nodes = lane_plan(decl, with_port)
        expect(f"the lane asks {with_port} for every registered node and the artifacts that need none",
               nodes == registered and registered != [] and "declared-node" not in plain)
    refuses("a lane plan for a platform nobody declared", "no platform `nope`",
            lambda: lane_plan(decl, "nope"))
    expect("a node is accepted for a Linux platform", preflight(decl, host, ["declared-node"])[1] == [node_row])
    node_rows = preflight(decl, host, ["declared-node"])[1]
    refuses("a node artifact with no declaration given", "give a file with --node-file",
            lambda: node_input(decl, node_rows, None))
    refuses("a node declaration nobody registered, named", "no registered node `nope`",
            lambda: node_input(decl, node_rows, "nope"))
    with tempfile.TemporaryDirectory(prefix="wz-package-input-") as input_work:
        work = pathlib.Path(input_work)
        given = work / "slot-answerer.toml"
        given.write_bytes((wz_node.NODES / "slot-answerer.toml").read_bytes())
        refuses("a declaration both named and given as a file", "give one",
                lambda: node_input(decl, node_rows, "slot-answerer", given, work))
        refuses("a declaration file when no artifact takes one", "--node-file names a node declaration",
                lambda: node_input(decl, preflight(decl, host, ["capi-pico"])[1], None, given, work))
        refuses("a declaration file that is not there", "no such file",
                lambda: node_input(decl, node_rows, None, work / "absent.toml", work))
        broken = work / "broken" / "slot-answerer.toml"
        broken.parent.mkdir()
        broken.write_bytes(given.read_bytes().replace(b"schema = 1\n", b""))
        refuses("a declaration file that does not validate", "schema is None",
                lambda: node_input(decl, node_rows, None, broken, work))
        from_file = node_input(decl, node_rows, None, given, work)
        expect("a declaration given as a file is the input, identified by the digest of its bytes",
               from_file["id"] == "slot-answerer"
               and from_file["declaration_sha256"] == hashlib.sha256(given.read_bytes()).hexdigest()
               and from_file["generated"].parent == work)
    refuses("a node declaration named when no artifact takes one", "none of the artifacts",
            lambda: node_input(decl, preflight(decl, host, ["capi-pico"])[1], "slot-answerer"))
    expect("no declaration is no input when no artifact takes one",
           node_input(decl, preflight(decl, host, ["capi-pico"])[1], None) is None)
    expect("the registered declaration is the input of a node artifact",
           node_input(decl, node_rows, "slot-answerer")["id"] == "slot-answerer")
    expect("a node build runs the manifest's binary with the declaration's features",
           cargo_argv(platform, False, node_row, "release", None, view)[:10]
           == ["cargo", "build", "--manifest-path", str(ROOT / node_row["manifest"]), "--bin", "declared-node",
               "--features", "declared", "--message-format=json-render-diagnostics", "--locked"]
           and "-p" not in cargo_argv(platform, False, node_row, "release", None, view))
    invoked, added, where = cargo_invocation(platform, False, node_row, "release", None, None, view)
    expect("a node build runs in its package's directory, given the declaration's constants and the "
           "line tables of its profile",
           invoked == cargo_argv(platform, False, node_row, "release", None, view)
           and where == (ROOT / node_row["manifest"]).parent
           and added.get("WZ_DECLARED_RS") == str(view["generated"])
           and "CARGO_PROFILE_RELEASE_DEBUG" in added)
    refuses("--print-cargo-argv of a run whose platform the lane computes", "a word not given",
            lambda: planned_commands(decl, UNKNOWN_WORD, ["capi-pico"], "release", None, None, None, []))
    refuses("--print-cargo-argv of a profile file the lane computes", "a word not given",
            lambda: planned_commands(decl, host, ["capi-pico"], "release", ("--profile-file", UNKNOWN_WORD),
                                     None, None, []))
    refuses("--print-cargo-argv of a node given as a file", "a word not given",
            lambda: planned_commands(decl, host, ["declared-node"], "release", None, None,
                                     pathlib.Path("x.toml"), []))
    expect("--print-cargo-argv of a build by a record is refused",
           by_words(["--platform", host, "--artifact", "capi-pico", "--out", "x", "--profile-record", "r.profdata",
                     PRINT_CARGO_ARGV]) == 2)
    expect("--print-cargo-argv of a mode that builds nothing prints nothing",
           by_words(["--verify", "x", PRINT_CARGO_ARGV]) == 0)

    # The modes a lane captures, each run as a lane runs it.
    me = [sys.executable, "-I", str(pathlib.Path(__file__).resolve())]

    def mode(*words: str) -> tuple[int, str]:
        done = subprocess.run([*me, *words], capture_output=True, text=True, check=False)
        return done.returncode, done.stdout

    host_triple = rustc_identity()[1]
    required = [p["id"] for p in decl["platforms"]
                if p["lane"] != "none" and "os_provides" in p and p["triple"] != host_triple]
    expect("--required-platforms prints the platforms a lane packages for off this host",
           mode("--required-platforms") == (0, "\n".join(required) + "\n"))
    plain, nodes = lane_plan(decl, host)
    expect("--lane-plan prints what a platform is packaged as",
           mode("--lane-plan", host) == (0, "\n".join([f"artifact {a}" for a in plain] + [f"node {n}" for n in nodes]) + "\n"))
    expect("--ready prints the platforms this machine can build",
           mode("--ready") == (0, "\n".join(ready_platforms(decl, host_triple, dict(os.environ))) + "\n"))
    expect("two modes, a mode with a word it takes none of, and --lane-plan with no platform are refused",
           [mode("--ready", "--required-platforms")[0], mode("--ready", "x")[0], mode("--lane-plan")[0],
            mode("--lane-plan", host, "x")[0]] == [2, 2, 2, 2])
    expect("--print-cargo-argv of a mode a lane captures prints nothing",
           [mode(flag, PRINT_CARGO_ARGV) for flag in ("--ready", "--required-platforms")] == [(0, ""), (0, "")])

    lacking = copy.deepcopy(decl)
    for p in lacking["platforms"]:
        if p["id"] == host:
            p["os_provides"] = [f for f in p["os_provides"] if f != "multicast"]
    lack_platform = next(p for p in lacking["platforms"] if p["id"] == host)
    refuses("a capability asking for a facility the platform lacks", "multicast (asked by multicast-transport",
            lambda: artifact_entry(lacking, lack_platform, pico, "lib/libwz_capi_pico.so", pico_blob,
                                   ["multicast-transport"]))
    refuses("a runtime feature asking for a facility the platform lacks",
            "multicast, which platform linux-x86_64-glibc does not provide (asked by wz-runtime-tokio/scouting-active, "
            "wz-runtime-tokio/transport-multicast)",
            lambda: artifact_entry(lacking, lack_platform, demo, "bin/wz-ap-demo", demo_blob, demo_features,
                                   demo_resolved))
    no_iface = copy.deepcopy(decl)
    for p in no_iface["platforms"]:
        if p["id"] == host:
            p["os_provides"] = [f for f in p["os_provides"] if f != "interface-list"]
    refuses("a platform with no interface listing cannot take a host build at all", "(asked by base",
            lambda: artifact_entry(no_iface, next(p for p in no_iface["platforms"] if p["id"] == host), demo,
                                   "bin/wz-ap-demo", demo_blob, demo_features, demo_resolved))
    expect("the same build is accepted where the platform gives the facility",
           artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so", pico_blob, ["multicast-transport"])
           ["device_requires"] is not None)

    # A registered profile as an input (T13).
    view = {"id": "p-query", "base": "zenoh-c", "capabilities": ["query"],
            "features": {"pico": wz_config.features_for(decl, "pico", {"query"}),
                         "c": wz_config.features_for(decl, "c", {"query"})},
            "limits": {"WZ_LIMIT_X": 7}}
    pico_args = profile_cargo_args(pico, view)
    expect("a profile gives a library no default features and the graph's features for it",
           pico_args[:2] == ["--no-default-features", "--features"] and "query" in pico_args[2].split(","))
    refuses("a profile on an executable", "an executable has no such mapping",
            lambda: profile_cargo_args(demo, view))
    c_row = next(a for a in decl["artifacts"] if a["id"] == "capi-c")
    pico_only = {**view, "features": {"pico": view["features"]["pico"]}}
    refuses("a profile on a library of an ABI it resolves no build of", "resolves no build of the c ABI",
            lambda: profile_cargo_args(c_row, pico_only))
    refuses("a capability the declaration does not have", "no capability of the declaration",
            lambda: check_capabilities(decl, [pico, c_row], ["no-such-capability"]))
    refuses("a capability no library named is built through", "no library named",
            lambda: check_capabilities(decl, [pico, demo], ["config-verdict"]))
    check_capabilities(decl, [pico, c_row, demo], ["device-requires", "config-verdict"])
    wanted = sorted(wz_config.features_for(decl, "pico", {"query"}))
    on_view = artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so", pico_blob, wanted)
    expect("a library built with what the profile asks has no profile finding",
           profile_findings(decl, view, [on_view]) == [])
    # The pico library runs its sessions on the base's engine: one built without it is held to it.
    engineless = {**on_view, "features": [f for f in on_view["features"]
                                          if f != wz_config.BASE_ENGINE_FEATURE]}
    expect("a pico library built without its engine is a finding",
           wz_config.BASE_ENGINE_FEATURE in on_view["features"]
           and any(f"lacks the feature `{wz_config.BASE_ENGINE_FEATURE}`" in f
                   for f in profile_findings(decl, view, [engineless])))
    expect("a library of an ABI the profile resolves no build of is a finding",
           any("resolves no build of the c ABI" in f
               for f in profile_findings(decl, pico_only, [{**on_view, "id": "capi-c"}])))
    short = artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so", pico_blob,
                           [f for f in wanted if f != "query"])
    expect("a library lacking a feature the profile asks for is a finding",
           any("lacks the feature `query`" in f for f in profile_findings(decl, view, [short])))
    extra = artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so", pico_blob, [*wanted, "peer"])
    expect("a library with a capability the profile leaves off is a finding",
           any("has the capability `peer`" in f for f in profile_findings(decl, view, [extra])))
    expect("a profile does not apply to an executable's entry",
           any("does not apply" in f for f in profile_findings(
               decl, view, [artifact_entry(decl, platform, demo, "bin/wz-ap-demo", demo_blob, demo_features,
                                           demo_resolved)])))
    with tempfile.TemporaryDirectory(prefix="wz-package-profile-") as work:
        pdir = pathlib.Path(work) / "out"
        (pdir / "lib").mkdir(parents=True)
        (pdir / "lib" / "libwz_capi_pico.so").write_bytes(pico_blob)
        (pdir / CONFIG_H).parent.mkdir(parents=True)
        profile_headers = {f"{INCLUDE_DIR}/zenoh-pico.h": b"/* api */\n", f"{INCLUDE_DIR}/zext.h": b"/* zext */\n",
                           CONFIG_H: library_config_h(decl, platform["id"], on_view["features"],
                                                      build_limits(decl, pico, view)).encode()}
        for rel, blob in profile_headers.items():
            (pdir / rel).write_bytes(blob)
        pmanifest = assemble(decl, platform, {"commit": "0" * 40, "tree_clean": True},
                             {"rustc": "rustc 0", "cc": None, "sdk": None}, [on_view], view, None, None,
                             header_entries(profile_headers))
        expect("a manifest that names a profile has the profile's keys", shape_findings(pmanifest) == [])
        (pdir / MANIFEST_NAME).write_text(render(pmanifest), encoding="utf-8")
        same = lambda _d, _i: copy.deepcopy(view)  # noqa: E731
        expect("a directory built under a profile verifies against its resolution",
               verify_dir(pdir, decl, same) == [])
        moved = lambda _d, _i: {**view, "capabilities": ["query", "queryable"]}  # noqa: E731
        expect("a profile that now resolves differently is a finding",
               any("differs from what" in f for f in verify_dir(pdir, decl, moved)))

        def gone(_d, _i):
            raise Refusal("no registered profile")

        expect("a profile the tree no longer has is a finding",
               any("profile 'p-query'" in f for f in verify_dir(pdir, decl, gone)))

        # A profile file travels with what was built by it, and is held to the manifest by its bytes.
        outside = pathlib.Path(work) / "p-query.conf"
        outside.write_bytes(wz_config.PACKAGE_PICO_PROFILE.read_bytes())
        kept = profile_input.kept_outside(outside)

        def carrying(entry: dict, blob: bytes, **changed) -> list[str]:
            shutil.rmtree(pdir / "profile", ignore_errors=True)
            (pdir / "profile").mkdir()
            (pdir / "profile" / entry["path"].rsplit("/", 1)[-1]).write_bytes(blob)
            (pdir / MANIFEST_NAME).write_text(render({**pmanifest, "inputs": [entry], **changed}), encoding="utf-8")
            return verify_dir(pdir, decl, same)

        entry = profile_entry(kept)
        expect("the entry of a profile file says its name, its place and the digest of its bytes",
               entry == {"kind": "profile", "id": "p-query", "path": "profile/p-query.conf",
                         "sha256": hashlib.sha256(kept.source).hexdigest(), "size": len(kept.source)})
        expect("a package that carries the profile file it was built by verifies", carrying(entry, kept.source) == [])
        edited = carrying(entry, kept.source + b"# edited\n")
        expect("a carried profile that is not the one the manifest digests is a finding",
               any("input 'p-query': sha256 is" in f for f in edited))
        expect("a carried profile of another place is a finding",
               any("is not profile/ and the id" in f
                   for f in carrying({**entry, "path": "node/p-query.conf"}, kept.source)))
        release = wz_config.PACKAGE_PICO_PROFILE.stem
        expect("a carried profile the manifest does not name is a finding",
               any("names no such profile" in f for f in carrying(
                   {**entry, "id": release, "path": profile_path(release)}, kept.source)))
        expect("a carried profile under a registered name is a finding",
               any("is the name of a registered profile" in f for f in carrying(
                   {**entry, "id": release, "path": profile_path(release)}, kept.source,
                   profile={**view, "id": release})))
        # The key of the record a library was compiled by travels too, and is held to the package.
        key = {**dict.fromkeys(library_profile.FIELDS, ""), **{field: {} for field in library_profile.NAMED}}
        name = f"{platform['triple']}-mt"

        def compiled_by(change: dict | None = None, blob: bytes | None = None, **changed) -> list[str]:
            shutil.rmtree(pdir / "record", ignore_errors=True)
            (pdir / "record").mkdir()
            text = library_profile.key_text({**key, "target": platform["triple"], **(change or {})}).encode()
            (pdir / record_path(name)).write_bytes(text if blob is None else blob)
            (pdir / MANIFEST_NAME).write_text(render({**pmanifest, "inputs": [record_entry(
                name, text if blob is None else blob)], **changed}), encoding="utf-8")
            return verify_dir(pdir, decl, same)

        shutil.rmtree(pdir / "profile", ignore_errors=True)
        plain = [f for f in verify_dir(pdir, decl, same) if "record" in f]
        expect("a package that carries the key of the record its library was compiled by verifies",
               compiled_by() == [] and plain == [])
        expect("a carried key of a library for another target is a finding",
               any("is of a other library" in f for f in compiled_by({"target": "other"})))
        expect("a carried file that is no key is a finding",
               any("is no key" in f for f in compiled_by(blob=b"{}x")))
        expect("a carried key in a package with no library a record compiles is a finding",
               any("nothing in it is compiled by a record" in f for f in compiled_by(
                   artifacts=[{**pmanifest["artifacts"][0], "id": "ap-demo"}])))
        shutil.rmtree(pdir / "record")
        if wz_config.kconfiglib_module() is not None:
            asked = resolve_profile(decl, kept)
            built = artifact_entry(decl, platform, pico, "lib/libwz_capi_pico.so", pico_blob,
                                   asked["features"]["pico"])
            (pdir / CONFIG_H).write_bytes(library_config_h(
                decl, platform["id"], built["features"], build_limits(decl, pico, asked)).encode())
            for rel in profile_headers:
                profile_headers[rel] = (pdir / rel).read_bytes()
            carrying(entry, kept.source, profile=asked, artifacts=[built], headers=header_entries(profile_headers))
            expect("the recorded profile of a profile file is resolved from the bytes the package carries",
                   verify_dir(pdir, decl) == [])
            (pdir / MANIFEST_NAME).write_text(render({**json.loads((pdir / MANIFEST_NAME).read_text()), "inputs": []}))
            expect("a manifest that names a profile neither carried nor registered is a finding",
                   any("no registered profile `p-query`" in f for f in verify_dir(pdir, decl)))
            profile, resolved = profile_given(decl, [pico], ("--profile-file", str(outside)))
            expect("a library is planned by the profile file's own features and limits",
                   profile == kept and resolved == asked
                   and artifact_build(decl, pico, profile) == artifact_build(
                       decl, pico, profile_input.registered(release)))
            apart = profile_door_findings(decl, pico, outside, pathlib.Path(work) / "ship")
            expect(f"one profile file is one build through each tool that makes the library from it: {apart}",
                   apart == [])
            outside.write_bytes(kept.source + f"CONFIG_{decl['caps'][wz_config.TEST_DOORS]['kconfig']}=y\n".encode())
            refuses("a profile file that puts wz's test doors in a pico library", "test doors",
                    lambda: profile_given(decl, [pico], ("--profile-file", str(outside))))
        (pdir / MANIFEST_NAME).write_text(render(pmanifest), encoding="utf-8")
        shutil.rmtree(pdir / "profile")
        data = json.loads((pdir / MANIFEST_NAME).read_text())
        data["profile"]["extra"] = 1
        (pdir / MANIFEST_NAME).write_text(json.dumps(data))
        expect("a profile with an extra key is a shape finding",
               any("profile has the keys" in f for f in verify_dir(pdir, decl, same)))
    if wz_config.kconfiglib_module() is not None:
        real_profile = profile_input.registered("host-client-tcp-query")
        real = resolve_profile(decl, real_profile)
        expect("a registered profile resolves strictly to its capabilities",
               "query" in real["capabilities"] and "peer" not in real["capabilities"]
               and real["base"] == "zenoh-c" and real["id"] == "host-client-tcp-query")
        raweth_profile = profile_input.registered("host-peer-raweth")
        raweth = resolve_profile(decl, raweth_profile)
        expect("a registered profile records the pico ABI's engine among its features",
               wz_config.BASE_ENGINE_FEATURE in raweth["features"]["pico"]
               and "raweth-transport" in raweth["features"]["pico"]
               and wz_config.BASE_ENGINE_FEATURE in real["features"]["pico"])
        for named_profile, registered in ((real_profile, real), (raweth_profile, raweth)):
            for lib_row in (pico, c_row):
                build = artifact_build(decl, lib_row, named_profile)
                expect(f"the record of {registered['id']} is the build of {lib_row['id']} it names",
                       build is not None and build[0] == profile_cargo_args(lib_row, registered))
        refuses("a registered profile named by a path", "not the name of a profile",
                lambda: profile_given(decl, [pico], ("--profile", "../configs/profiles/host-client-tcp-query")))
        refuses("a profile nobody registered", "no registered profile",
                lambda: profile_given(decl, [pico], ("--profile", "nope")))
        refuses("a profile over an executable", "an executable has no such mapping",
                lambda: profile_given(decl, [demo], ("--profile", "host-client-tcp-query")))
        expect("a resolved profile builds the libraries it can",
               profile_cargo_args(next(a for a in decl["artifacts"] if a["id"] == "capi-c"), real)[0]
               == "--no-default-features")

        def built_features(build: tuple[list[str], dict[str, str]] | None) -> set[str]:
            args = build[0] if build else []
            return set(args[args.index("--features") + 1].split(",")) if "--features" in args else set()

        doors = ["device-requires", "config-verdict"]
        pico_plain, c_plain = artifact_build(decl, pico, None), artifact_build(decl, c_row, None)
        pico_doors, c_doors = artifact_build(decl, pico, None, doors), artifact_build(decl, c_row, None, doors)
        expect("a capability turned on reaches the library of its ABI and no other",
               "device-requires" in built_features(pico_doors) - built_features(pico_plain)
               and built_features(c_doors) - built_features(c_plain) == {"config-verdict"}
               and built_features(pico_plain) <= built_features(pico_doors))
        refuses("a capability the ABI's own build has on", "is already on in the build",
                lambda: artifact_build(decl, pico, None, ["device-requires", "query"]))
        refuses("a capability the profile turned on", "under the profile host-peer-raweth",
                lambda: artifact_build(decl, pico, raweth_profile, ["raweth-transport"]))
        expect("an executable is built as its package states whatever is turned on",
               artifact_build(decl, demo, None, doors) is None)
    else:
        print("wz-package selftest: the real-profile arms SKIP, kconfiglib is absent "
              "(scripts/provision-kconfiglib.sh)")

    # Which cross platforms a machine can package.
    env_android = {name: "x" for name in wz_config.toolchain_env(
        next(p for p in decl["platforms"] if p["id"] == "android-arm64"))}
    expect("a cross platform with its toolchain variables set is ready",
           ready_platforms(decl, "x86_64-unknown-linux-gnu", env_android) == ["android-arm64"])
    expect("a cross platform with one variable missing is not ready",
           ready_platforms(decl, "x86_64-unknown-linux-gnu",
                           {k: v for k, v in env_android.items() if k != "AR_aarch64_linux_android"}) == [])
    expect("nothing is ready with no variables", ready_platforms(decl, "x86_64-unknown-linux-gnu", {}) == [])
    expect("the host's own triple is never a cross platform",
           "linux-x86_64-glibc" not in ready_platforms(decl, "x86_64-unknown-linux-gnu", env_android))
    expect("an unassessed platform is never ready, whatever the environment",
           "linux-aarch64-glibc" not in ready_platforms(
               unassessed_decl, "x86_64-unknown-linux-gnu",
               {**env_android, "CC_aarch64_unknown_linux_gnu": "x", "AR_aarch64_unknown_linux_gnu": "x",
                "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER": "x"}))
    expect("an assessed platform with its variables set is ready",
           "linux-aarch64-glibc" in ready_platforms(
               decl, "x86_64-unknown-linux-gnu",
               {"CC_aarch64_unknown_linux_gnu": "x", "AR_aarch64_unknown_linux_gnu": "x",
                "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER": "x"}))

    # The SDK identity of a cross build (T2).
    with tempfile.TemporaryDirectory(prefix="wz-ndk-") as ndk:
        root = pathlib.Path(ndk)
        (root / "toolchains" / "llvm" / "bin").mkdir(parents=True)
        (root / "source.properties").write_text("Pkg.Desc = Android NDK\nPkg.Revision = 30.0.1-beta1\n")
        clang = root / "toolchains" / "llvm" / "bin" / "clang"
        clang.write_text("")
        expect("the NDK revision is read from the source.properties above the compiler",
               read_ndk_revision(f"{clang} --target=x") == "30.0.1-beta1")
        expect("a compiler outside any NDK has no revision", read_ndk_revision("/usr/bin/true") is None)
        (root / "source.properties").write_text("Pkg.Desc = Android NDK\n")
        expect("a source.properties with no revision gives none", read_ndk_revision(str(clang)) is None)
        (root / "source.properties").write_text("Pkg.Revision = 30.0.1-beta1\n")
        android = next(p for p in decl["platforms"] if p["id"] == "android-arm64")
        var = "CC_aarch64_linux_android"
        saved_cc = os.environ.get(var)
        os.environ[var] = str(clang)
        try:
            expect("an Android build records the NDK revision and kind only",
                   sdk_identity(android, True) == {"kind": "android-ndk", "revision": "30.0.1-beta1"})
            os.environ[var] = "/usr/bin/true"
            refuses("a compiler outside an NDK", "not inside an NDK", lambda: sdk_identity(android, True))
        finally:
            if saved_cc is None:
                os.environ.pop(var, None)
            else:
                os.environ[var] = saved_cc
    qnx_plat = next(p for p in decl["platforms"] if p["id"] == "qnx710-iosock-aarch64")
    demo_row = next(a for a in decl["artifacts"] if a["id"] == "ap-demo")
    expect("a platform with no prebuilt std is built with build-std",
           cargo_argv(qnx_plat, True, demo_row, "release")[-4:]
           == ["--target", qnx_plat["triple"], "-Z", "build-std=std,panic_abort"])
    expect("a platform with a prebuilt std is not",
           "-Z" not in cargo_argv(next(p for p in decl["platforms"] if p["id"] == "android-arm64"),
                                  True, demo_row, "release"))
    expect("a native build is not, whatever its std row says",
           "-Z" not in cargo_argv(qnx_plat, False, demo_row, "release"))
    shipped = cargo_argv(qnx_plat, False, demo_row, "release")
    expect("a package build of the crates workspace is made by its packaging profile",
           shipped[shipped.index("--profile") + 1] == SHIP_PROFILE and "--release" not in shipped)
    expect("a debug build names no profile",
           not {"--profile", "--release"} & set(cargo_argv(qnx_plat, False, demo_row, "debug")))
    # The pico C library is its own crate's file, built without `std` by its own profile whichever
    # the package asks for, for the platform's triple once, its features named through the crate's
    # dependency on the ABI crate.
    pico_row = next(a for a in decl["artifacts"] if a["id"] == "capi-pico")
    host_plat = next(p for p in decl["platforms"] if p["id"] == "linux-x86_64-glibc")
    android = next(p for p in decl["platforms"] if p["id"] == "android-arm64")
    for plat, cross, asked in ((host_plat, False, "release"), (host_plat, False, "debug"),
                               (android, True, "release")):
        lib = cargo_argv(plat, cross, pico_row, asked, ["--no-default-features", "--features", "os-host,peer"])
        expect(f"the pico C library's {asked} build for {plat['id']} is its crate's, by its profile",
               lib[:4] == ["cargo", "build", "-p", "wz-capi-pico-lib"]
               and lib[lib.index("--profile") + 1] == "capi-nostd"
               and lib[lib.index("--config") + 1] == str(ROOT / "crates" / ".cargo" / "capi-nostd.toml")
               and lib.count("--target") == 1 and lib[lib.index("--target") + 1] == plat["triple"]
               and "--release" not in lib
               and lib[-3:] == ["--no-default-features", "--features", "abi/os-host,abi/peer"])
    shipped_lib = cargo_argv(host_plat, False, pico_row, "release", ["--features", "os-host"], None,
                             (pathlib.Path("/t/ship.toml"),))

    def configs_of(argv: list[str]) -> list[str]:
        return [argv[at + 1] for at, word in enumerate(argv) if word == "--config"]

    nostd = str(ROOT / "crates" / ".cargo" / "capi-nostd.toml")
    form_files = [str(ROOT / "crates" / ".cargo" / f"{name}.toml")
                  for name in (capi_library_build.DISCARD_UNWIND, capi_library_build.SORT_SECTIONS,
                               capi_library_build.BIND_NOW)]
    expect("the packaging rule's configuration is named after the library's own and its form's, before the features",
           configs_of(shipped_lib) == [nostd, *form_files, str(pathlib.Path("/t/ship.toml"))]
           and shipped_lib[-2:] == ["--features", "abi/os-host"])
    expect("the pico C library's configuration is a file of the tree",
           (ROOT / pico_row["cargo_config"]).is_file())
    # On a GNU/Linux platform the library is built in the package form, less the packed relocations, which
    # its glibc may not load, by the form's files of the tree, in a target directory of its own.
    aarch64 = next(p for p in decl["platforms"] if p["id"] == "linux-aarch64-glibc")
    for plat, cross in ((host_plat, False), (aarch64, True)):
        formed = cargo_argv(plat, cross, pico_row, "release", ["--features", "os-host"])
        where = library_target_dir(pico_row, plat)
        expect(f"the pico C library for {plat['id']} is built in the package form less its packed relocations, "
               "in a target directory of its own",
               library_form(plat) == (capi_library_build.DISCARD_UNWIND, capi_library_build.SORT_SECTIONS,
                                      capi_library_build.BIND_NOW, capi_library_build.RUN_TEXT)
               and configs_of(formed) == [nostd, *form_files] and all(pathlib.Path(f).is_file() for f in form_files)
               and where is not None and where.name == FORM_TARGET
               and formed[formed.index("--target-dir") + 1] == str(where)
               and formed[-2:] == ["--features", "abi/os-host"])
    # Elsewhere the form is empty and the build is the one it was: the profile's configuration
    # alone, in the workspace's target directory.
    expect("the pico C library for a platform other than GNU/Linux is built as before, its argv unchanged",
           cargo_argv(android, True, pico_row, "release", ["--no-default-features", "--features", "os-host"])
           == ["cargo", "build", "-p", "wz-capi-pico-lib", "--message-format=json-render-diagnostics", "--locked",
               "--profile", "capi-nostd", "--config", nostd, "--target", android["triple"],
               "--no-default-features", "--features", "abi/os-host"]
           and library_form(android) == () and library_target_dir(pico_row, android) is None
           and all(library_target_dir(pico_row, p) is None and "--target-dir" not in cargo_argv(
               p, True, pico_row, "release") for p in decl["platforms"] if not library_form(p)))
    expect("an artifact without a profile of its own is built in the workspace's target directory",
           library_target_dir(demo_row, host_plat) is None
           and "--target-dir" not in cargo_argv(host_plat, False, demo_row, "release"))
    # A library laid out by a plan: its first link is the form's files alone, and the link by the plan
    # is that compilation's, by `cargo rustc` with the plan to the library alone.
    laid = ("-C", "link-arg=-Wl,-T,/t/run-text-0.ld")
    first = cargo_argv(host_plat, False, pico_row, "release", ["--features", "os-host"], None,
                       (pathlib.Path("/t/ship.toml"),))
    second = cargo_argv(host_plat, False, pico_row, "release", ["--features", "os-host"], None,
                        (pathlib.Path("/t/ship.toml"),), laid_out=laid)
    by_record = [cargo_argv(host_plat, False, pico_row, "release", ["--features", "os-host"], None,
                            (pathlib.Path("/t/ship.toml"), pathlib.Path("/t/record.toml")), laid_out=how)
                 for how in ((), laid)]
    expect("a library compiled by a record names the record's configuration after the packaging rule's, in its "
           "first link and in the link by a plan alike",
           [configs_of(argv)[len(configs_of(first)):] for argv in by_record]
           == [[str(pathlib.Path("/t/record.toml"))]] * 2)
    expect("a first link names no list, and the link by a plan is that link's compilation with the plan "
           "handed to the library alone",
           first == shipped_lib and not any("run-text" in word for word in first)
           and first[1] == "build" and second[1] == "rustc" and second[2:-4] == first[2:]
           and second[-4:] == ["--lib", "--", *laid]
           and lays_out(host_plat, pico_row) and lays_out(aarch64, pico_row)
           and not lays_out(android, pico_row) and not lays_out(host_plat, demo_row))
    held_by: list[tuple] = []
    configured = record_of(host_plat, pico_row, (["--features", "os-host"], {"WZ_LIMIT_A": "1"}),
                           pathlib.Path("/t/r.profdata"), lambda *_: ("lib", ["graph"], "rustc 1"),
                           lambda *asked: held_by.append(asked) or pathlib.Path("/t/record.toml"))
    expect("a record is held to the library this package builds: its features, its limits and the configurations "
           "of its form, before the build that names it",
           configured == pathlib.Path("/t/record.toml") and held_by == [
               ("lib", host_plat["triple"], ["graph"], ["--features", "os-host"], ["WZ_LIMIT_A=1"],
                [capi_library_build.DISCARD_UNWIND, capi_library_build.SORT_SECTIONS, capi_library_build.BIND_NOW],
                pathlib.Path("/t/r.profdata"), library_target_dir(pico_row, host_plat) / "record", "rustc 1")])

    def of_another(*_args):
        raise capi_library_build.Refusal("the record is of another library")

    refuses("a record of another library", "of another library", lambda: record_of(
        host_plat, pico_row, ([], {}), pathlib.Path("/t/r.profdata"), lambda *_: ("lib", [], ""), of_another))
    refuses("a record on a platform whose form compiles no library by one", "in no form a record compiles",
            lambda: record_of(android, pico_row, ([], {}), pathlib.Path("/t/r.profdata"), of_another, of_another))
    capi_c_row = next(a for a in decl["artifacts"] if a["id"] == "capi-c")
    expect("a record compiles a release of the pico C library and nothing else",
           [record_refusal(None, [demo_row], "debug") == "",
            record_refusal(pathlib.Path("r"), [demo_row, pico_row], "release") == "",
            "a debug one" in record_refusal(pathlib.Path("r"), [pico_row], "debug"),
            "no artifact named is it" in record_refusal(pathlib.Path("r"), [demo_row, capi_c_row], "release")]
           == [True] * 4)
    refused_laid = []
    for lay_row, lay_plat in ((demo_row, host_plat), (pico_row, android)):
        try:
            cargo_argv(lay_plat, lay_plat is android, lay_row, "release", laid_out=laid)
        except Refusal:
            refused_laid.append(lay_row["id"])
    expect("a link by a plan is refused for an artifact that is no C library, and where the form lays nothing out",
           refused_laid == ["ap-demo", "capi-pico"])
    hostless = {**decl, "platforms": [p for p in decl["platforms"] if p["triple"] != rustc_identity()[1]]}
    with tempfile.TemporaryDirectory(prefix="wz-plan-selftest-") as plan_work:
        try:
            own_plan_of(hostless, aarch64, True, pico_row, "release", None, pathlib.Path("/t/first.so"), [],
                        pathlib.Path(plan_work))
            untraced = ""
        except Refusal as why:
            untraced = str(why)
    expect("the plan of another triple is traced on the host's declared platform, and a host that is none is "
           "refused before anything is built",
           "traced on this host" in untraced and "no declared platform" in untraced)
    listed = pathlib.Path("/t/list.ld")
    record = pathlib.Path("/t/record.json")
    kept_dir = pathlib.Path("/t/first")
    expect("a layout of its own is refused but for a C library on a platform whose form lays code out by a list, "
           "one build at a time, and a link by a list with the record of what it packaged",
           layout_refusal(Layout(), android, [demo_row]) == ""
           and layout_refusal(Layout(first=kept_dir), host_plat, [pico_row]) == ""
           and layout_refusal(Layout(run_text_list=listed, record=record), aarch64, [pico_row, demo_row]) == ""
           and "no artifact named" in layout_refusal(Layout(first=kept_dir), host_plat, [demo_row])
           and "no list lays" in layout_refusal(Layout(first=kept_dir), android, [pico_row])
           and "one is asked at a time" in layout_refusal(Layout(kept_dir, listed, record), host_plat, [pico_row])
           and "--run-text-record" in layout_refusal(Layout(run_text_list=listed), host_plat, [pico_row])
           and "--run-text-record" in layout_refusal(Layout(first=kept_dir, record=record), host_plat, [pico_row])
           and layout_refusal(Layout(run_text_list=listed, record=record), host_plat, [pico_row],
                              pathlib.Path("/t/pkg")) == ""
           and "outside the package" in layout_refusal(Layout(run_text_list=listed, record=pathlib.Path(
               "/t/pkg/record.json")), host_plat, [pico_row], pathlib.Path("/t/pkg"))
           and layout_refusal(Layout(first=kept_dir), host_plat, [pico_row], pathlib.Path("/t/pkg")) == ""
           and "outside the package" in layout_refusal(Layout(first=pathlib.Path("/t/pkg/first")), host_plat,
                                                        [pico_row], pathlib.Path("/t/pkg")))
    expect("the link by a list is packaged only where it is the first link's compilation and the list lays it out, "
           "and the first link otherwise, with why",
           laid_out_refusal(0, 0) == "" and "compilation" in laid_out_refusal(1, 0)
           and "compilation" in laid_out_refusal(2, 0) and "does not lay" in laid_out_refusal(0, 1)
           and "does not lay" in laid_out_refusal(0, 3))
    expect("an artifact its own package builds names its features as they are",
           through_dependency(demo_row, ["--features", "a,b"]) == ["--features", "a,b"])
    # What a build records is read from cargo's messages: the features on in the artifact's package,
    # which the pico C library's own crate enables through its dependency and lists none of.

    def unit(package: str, kinds: list[str], features: list[str], files: list[str]) -> str:
        return json.dumps({"reason": "compiler-artifact", "package_id": f"path+file:///w/crates/{package}#0.1.0",
                           "target": {"kind": kinds, "name": package.replace("-", "_")},
                           "features": features, "filenames": files, "executable": None})

    abi_unit = unit("wz-capi-pico", ["lib"], ["peer", "os-host", "scout"], ["/t/libwz_capi_pico.rlib"])
    lib_unit = unit("wz-capi-pico-lib", ["cdylib", "staticlib"], [],
                    ["/t/libwz_capi_pico.so", "/t/libwz_capi_pico.a"])
    split_file, split_features, split_resolved = read_build(
        pico_row, "\n".join([abi_unit, "not a message", json.dumps({"reason": "build-finished"}), lib_unit]))
    expect("a library its own crate makes over the ABI crate records the ABI crate's features",
           split_file == pathlib.Path("/t/libwz_capi_pico.so")
           and split_features == ["os-host", "peer", "scout"] and split_resolved["wz-capi-pico-lib"] == [])
    expect("a library its ABI crate makes itself records that crate's features",
           read_build(c_row, unit("wz-capi-c", ["cdylib"], ["query", "default"], ["/t/libwz_capi_c.so"]))[:2]
           == (pathlib.Path("/t/libwz_capi_c.so"), ["default", "query"]))
    for label, words, stdout in (
            ("a build whose messages name no unit of the ABI crate", "no unit of wz-capi-pico", lib_unit),
            ("a build whose messages name no file of the artifact's crate", "built nothing", abi_unit)):
        try:
            read_build(pico_row, stdout)
        except RuntimeError as err:
            expect(f"{label} is a failure (it does not say {words!r}: {err})", words in str(err))
        else:
            raise AssertionError(f"selftest: {label}: nothing failed")
    node_release = cargo_argv(platform, False, node_row, "release", None, {"features": ["declared"]})
    expect("a node's release build is its own workspace's release",
           "--release" in node_release and "--profile" not in node_release)
    expect("the packaging profile is one Cargo.toml defines",
           re.search(rf"^\[profile\.{re.escape(SHIP_PROFILE)}\]$",
                     (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M) is not None)
    expect("a package build is given its line tables by the variable of the profile it is built with",
           ship_debug_env(SHIP_PROFILE) == {"CARGO_PROFILE_SHIP_DEBUG": SHIP_DEBUG}
           and ship_debug_env("capi-nostd") == {"CARGO_PROFILE_CAPI_NOSTD_DEBUG": "line-tables-only"})
    digests = {".text": (0x1000, "aa"), ".init": (0x900, "bb")}
    expect("a strip that moved no code is no finding, and one that moved a section names it",
           code_moved(digests, dict(digests)) == []
           and code_moved(digests, {**digests, ".text": (0x1000, "ab")}) == [".text"]
           and code_moved(digests, {".text": (0x1000, "aa")}) == [".init"]
           and code_moved(digests, {**digests, ".text": (0x1010, "aa")}) == [".text"])
    expect("a native build has no SDK identity", sdk_identity(platform, False) is None)
    refuses("a cross platform that names no sdk kind", "names no sdk_kind",
            lambda: sdk_identity({"id": "x", "triple": "t-1"}, True))
    refuses("an sdk kind the entry cannot read", "cannot read a `gcc` SDK",
            lambda: sdk_identity({"id": "x", "triple": "t-1", "sdk_kind": "gcc"}, True))
    with tempfile.TemporaryDirectory(prefix="wz-qnx-") as qnx:
        sdp = pathlib.Path(qnx)
        (sdp / "target" / "qnx7").mkdir(parents=True)
        meta = sdp / ".packages" / "metadata"
        (meta / "com.qnx.qnx710" / "7.1.0.00472T202006132107S").mkdir(parents=True)
        (meta / "com.qnx.qnx710.target.net.iosock" / "1.0").mkdir(parents=True)
        target = str(sdp / "target" / "qnx7")
        expect("the SDP release is the one directory of the release package, not of a part",
               read_qnx_sdp_release(target) == "7.1.0.00472T202006132107S")
        (meta / "com.qnx.qnx710" / "7.1.1.0").mkdir()
        expect("two releases under one SDP give none", read_qnx_sdp_release(target) is None)
        expect("an empty QNX_TARGET gives none", read_qnx_sdp_release("") is None)
        expect("a target outside any SDP gives none", read_qnx_sdp_release("/usr") is None)
        (meta / "com.qnx.qnx710" / "7.1.1.0").rmdir()
        qnx_row = {"id": "x", "triple": "t-1", "sdk_kind": "qnx-sdp"}
        saved_t = os.environ.get("QNX_TARGET")
        os.environ["QNX_TARGET"] = target
        try:
            expect("a QNX build records the SDP release and kind only",
                   sdk_identity(qnx_row, True) == {"kind": "qnx-sdp", "revision": "7.1.0.00472T202006132107S"})
            os.environ["QNX_TARGET"] = "/usr"
            refuses("a QNX build whose target leads to no release", "exactly one release",
                    lambda: sdk_identity(qnx_row, True))
        finally:
            if saved_t is None:
                os.environ.pop("QNX_TARGET", None)
            else:
                os.environ["QNX_TARGET"] = saved_t
    # The C compiler identity of a cross build. `qcc` answers no `--version`: with a variant selected it
    # answers the preprocessor's macro dump, and that is what a qnx-sdp platform is read by.
    with tempfile.TemporaryDirectory(prefix="wz-qcc-") as fake:
        qcc = pathlib.Path(fake) / "qcc"
        qcc.write_text('#!/bin/sh\ncase "$*" in\n*--version*) exit 1 ;;\n'
                       '*-Vgcc_ntoaarch64le_cxx*-E*) echo \'#define __VERSION__ "8.3.0 test"\' ;;\n*) exit 1 ;;\nesac\n')
        qcc.chmod(0o755)
        silent = pathlib.Path(fake) / "silent"
        silent.write_text("#!/bin/sh\nexit 1\n")
        silent.chmod(0o755)
        qnx_target = {"id": "x", "triple": "aarch64-unknown-nto-qnx710_iosock", "sdk_kind": "qnx-sdp"}
        cc_var = "CC_aarch64_unknown_nto_qnx710_iosock"
        saved_c = os.environ.get(cc_var)
        try:
            os.environ[cc_var] = str(qcc)
            expect("a qnx-sdp compiler that refuses --version is read through the qcc macro dump",
                   cc_identity(qnx_target, True) == "qcc (GCC 8.3.0 test, variant gcc_ntoaarch64le_cxx)")
            os.environ[cc_var] = str(silent)
            refuses("a qnx-sdp compiler that answers neither", "neither --version nor the qcc macro dump",
                    lambda: cc_identity(qnx_target, True))
            os.environ[cc_var] = str(qcc)
            refuses("a compiler of another sdk kind is not read through qcc", "did not answer --version",
                    lambda: cc_identity({**qnx_target, "sdk_kind": "yocto"}, True))
            os.environ["CC_armv7_unknown_nto_qnx710"] = str(qcc)
            refuses("a qnx-sdp architecture with no known qcc variant", "no qcc variant is known",
                    lambda: cc_identity({**qnx_target, "triple": "armv7-unknown-nto-qnx710"}, True))
        finally:
            os.environ.pop("CC_armv7_unknown_nto_qnx710", None)
            if saved_c is None:
                os.environ.pop(cc_var, None)
            else:
                os.environ[cc_var] = saved_c
    yocto_vars = ("OECORE_SDK_VERSION", "OECORE_TARGET_ARCH", "OECORE_TARGET_OS")
    saved_y = {v: os.environ.pop(v) for v in yocto_vars if v in os.environ}
    try:
        refuses("a yocto build with the SDK's variables unset", "OECORE_SDK_VERSION, OECORE_TARGET_ARCH, "
                "OECORE_TARGET_OS is not set", lambda: sdk_identity({"id": "x", "triple": "t-1",
                                                                     "sdk_kind": "yocto"}, True))
        os.environ.update({"OECORE_SDK_VERSION": "4.0.35", "OECORE_TARGET_ARCH": "aarch64",
                           "OECORE_TARGET_OS": "linux"})
        expect("a yocto build records the SDK's values and no path",
               sdk_identity({"id": "x", "triple": "t-1", "sdk_kind": "yocto"}, True)
               == {"kind": "yocto", "revision": "4.0.35", "target_arch": "aarch64", "target_os": "linux"})
    finally:
        for v in yocto_vars:
            os.environ.pop(v, None)
        os.environ.update(saved_y)
    _selftest_multilib(expect, refuses)
    _selftest_loaders(decl, expect)
    _selftest_needed_exports(decl, expect)
    _selftest_packed_relocs(decl, expect)
    _selftest_record_actions(decl, expect)

    _selftest_bundle(decl, expect, refuses)

    _selftest_measured_headers(decl, expect)

    # The fixture corpus: the tracked one is what this entry makes now and is judged as its index says,
    # and the check sees a corpus that drifted, an index that went, and a measured manifest it cannot
    # trust.
    found = fixture_findings(decl)
    expect(f"the tracked fixture corpus is current ({found})", found == [])
    with tempfile.TemporaryDirectory(prefix="wz-package-fixtures-") as fixture_work:
        root = pathlib.Path(fixture_work) / "corpus"
        shutil.copytree(FIXTURES, root)
        drifted = root / "synthetic" / "host-library-and-executable" / "lib" / "libwz_capi_pico.so"
        drifted.write_bytes(_flip_last(drifted.read_bytes()))
        expect("a fixture that is not what the entry makes is reported",
               any("is not what this entry makes now" in f for f in fixture_findings(decl, root)))
        drifted.write_bytes(_flip_last(drifted.read_bytes()))
        (root / FIXTURE_INDEX).unlink()
        expect("a corpus with no index is reported", any("not readable" in f for f in fixture_findings(decl, root)))
        write_fixtures(decl, root)
        expect("writing the corpus again makes it current", fixture_findings(decl, root) == [])
        clean = root / "synthetic" / "host-declared-node"
        record_measured(decl, clean, root)
        expect("a verified package of a committed tree is recorded as measured and indexed",
               (root / "measured" / "linux-x86_64-glibc-slot-answerer.json").is_file()
               and fixture_findings(decl, root) == [])
        refuses("a package that does not verify is not recorded", "does not verify",
                lambda: record_measured(decl, root / "synthetic" / "files-artifact-missing", root))
        dirty = root / "dirty"
        shutil.copytree(clean, dirty)
        data = json.loads((dirty / MANIFEST_NAME).read_text())
        data["built_from"]["tree_clean"] = False
        (dirty / MANIFEST_NAME).write_text(render(data), encoding="utf-8")
        refuses("a package built from uncommitted changes is not recorded", "uncommitted",
                lambda: record_measured(decl, dirty, root))
        measured = root / "measured" / "linux-x86_64-glibc-slot-answerer.json"
        data = json.loads(measured.read_text())
        data["extra"] = 1
        measured.write_text(render(data), encoding="utf-8")
        expect("a measured manifest of another shape is reported",
               any("record it again" in f for f in fixture_findings(decl, root)))

    expect("the list module a link by a list reads is not hidden by a name of this file",
           callable(getattr(run_text, "same", None)) and callable(getattr(run_text, "check", None)))
    _selftest_artifact_root(decl, expect, refuses)

    # The declaration and the stamp gate agree on which families exist.
    import abi_stamp_gate

    expect("every declared family is pinned by the stamp gate and every pinned family is declared",
           {a["family"] for a in decl["artifacts"]} == set(abi_stamp_gate.EXPECTED))
    expect("a file name is derived from the declaration, not a path",
           all("/" not in a["file"] for a in decl["artifacts"]))
    print("wz-package: selftest OK")
    return 0


def _selftest_measured_headers(decl: dict, expect) -> None:
    """The headers of a manifest kept without its files: each defect the manifest alone shows is found in
    a measured record as in the package it came from, by one judgement, and a package with no pico library
    written before `headers` is valid to both."""
    packages = _fixture_packages(decl)
    host = packages["host-library-and-executable"][1]
    node_id, node, node_files = packages["host-declared-node"]
    older = {key: value for key, value in node.items() if key != "headers"}
    expect("the form before `headers` is the one of a package with no pico library here",
           list(older) == HEADERLESS_TOP_KEYS and not pico_libraries(decl, older))
    with tempfile.TemporaryDirectory(prefix="wz-package-measured-") as work:
        root = pathlib.Path(work) / "corpus"

        def recorded(manifest: dict) -> list[str]:
            """What the corpus check finds with `manifest` as its one measured record."""
            (root / "measured").mkdir(parents=True, exist_ok=True)
            (root / "measured" / "record.json").write_text(render(manifest), encoding="utf-8")
            write_fixtures(decl, root)
            return fixture_findings(decl, root)

        expect("a measured record of a pico library with its headers is clean", recorded(host) == [])
        for what, words, manifest in (
                ("of a pico library written before the headers", "carries no headers of its build",
                 {key: value for key, value in host.items() if key != "headers"}),
                ("of a pico library with an empty list of headers", "carries no headers of its build",
                 {**host, "headers": []}),
                *((f"of a pico library that lists no {name}", f"carries no {name}",
                   {**host, "headers": [item for item in host["headers"] if item["path"] != name]})
                  for name in REQUIRED_HEADERS),
                ("of headers with no pico library", "carries no pico library to compile against",
                 {**node, "headers": host["headers"]}),
                ("of headers out of path order", "not one entry per path in path order",
                 {**host, "headers": host["headers"][::-1]}),
                ("of a header outside the include directory", f"not a relative path inside {INCLUDE_DIR}/",
                 {**host, "headers": [*host["headers"], {**host["headers"][0], "path": "lib/zext.h"}]})):
            found = recorded(manifest)
            expect(f"a measured record {what} is the one finding, and asks for a build ({found})",
                   len(found) == 1 and found[0].startswith("measured/record.json: ") and words in found[0]
                   and "--record-measured" in found[0])
        expect("a measured record of no pico library written before the headers is clean", recorded(older) == [])
        _write_case(root, {"path": "older", "files": {**node_files, MANIFEST_NAME: render(older).encode()}})
        expect("a package of no pico library written before the headers verifies",
               node_id == older["platform"]["id"] and verify_dir(root / "older", decl) == [])
    for case in fixture_corpus(decl):
        if case["expect"].get("level") == "files":
            expect(f"{case['path']} is a defect no manifest shows",
                   manifest_header_findings(decl, json.loads(case["files"][MANIFEST_NAME])) == [])


def _selftest_artifact_root(decl: dict, expect, refuses) -> None:
    """Under an artifact root every build the entry makes names a target directory under the root,
    a path the caller names inside the checkout is refused before anything is built, and the
    bytecode of the modules the entry imports goes under the root: the package path writes nothing
    into a checkout a consumer mounts read-only. Without a root every build is the one it was."""
    expect("the entry reads the artifact root by the name the rule gives it",
           ARTIFACT_ROOT_ENV == "WZ_ARTIFACT_ROOT")
    node = {"features": ["declared"]}

    def target_dirs(argv: list[str]) -> list[str]:
        return [argv[at + 1] for at, word in enumerate(argv) if word == "--target-dir"]

    def without_target_dir(argv: list[str]) -> list[str]:
        at = argv.index("--target-dir") if "--target-dir" in argv else len(argv)
        return argv[:at] + argv[at + 2:]

    with tempfile.TemporaryDirectory(prefix="wz-package-root-") as work:
        root = pathlib.Path(work) / "out"
        on = {ARTIFACT_ROOT_ENV: str(root)}
        for platform in decl["platforms"]:
            for row in decl["artifacts"]:
                who = f"{row['id']} for {platform['id']}"
                formed = library_target_dir(row, platform, {}) is not None
                rooted = cargo_argv(platform, True, row, "release", None, node, env=on)
                plain = cargo_argv(platform, True, row, "release", None, node, env={})
                mirror = root / build_cwd(row).relative_to(ROOT) / "target"
                expect(f"under an artifact root the build of {who} names its target directory there",
                       target_dirs(rooted) == [str(mirror / FORM_TARGET if formed else mirror)])
                expect(f"without an artifact root the build of {who} names its own form's directory alone",
                       target_dirs(plain) == ([str(artifact(f"target/{FORM_TARGET}", env={}))] if formed else []))
                expect(f"the artifact root moves nothing of the build of {who} but its target directory",
                       without_target_dir(rooted) == without_target_dir(plain))
                expect(f"the build of {who} is held to its lock, so a stale lock fails it and is not written",
                       "--locked" in rooted and "--locked" in plain)
        crates = ROOT / "crates"
        expect("a target directory named relative to the workspace is mirrored under the root",
               workspace_target_dir(crates, {**on, "CARGO_TARGET_DIR": "t2"}) == root / "crates" / "t2"
               and workspace_target_dir(crates, {**on, "CARGO_BUILD_TARGET_DIR": "t3"}) == root / "crates" / "t3")
        expect("CARGO_TARGET_DIR is read before CARGO_BUILD_TARGET_DIR, as cargo reads them",
               workspace_target_dir(crates, {"CARGO_TARGET_DIR": "t2", "CARGO_BUILD_TARGET_DIR": "t3"})
               == crates / "t2")
        mine = pathlib.Path(work) / "mine"
        expect("a target directory the caller named outside the checkout is kept, root or none",
               workspace_target_dir(crates, {**on, "CARGO_TARGET_DIR": str(mine)}) == mine
               and workspace_target_dir(crates, {"CARGO_TARGET_DIR": str(mine)}) == mine)
        expect("with no root and nothing named the target directory is the workspace's own",
               workspace_target_dir(crates, {}) == crates / "target")
        inside = ROOT / "wz-package-root-selftest"
        said = checkout_write_refusal({"--out": inside, "--first-link": None}, on)
        expect("under an artifact root a path the caller names inside the checkout is refused by its option",
               "--out" in said and "inside the checkout" in said and "--first-link" not in said)
        expect("under an artifact root a path outside the checkout is written",
               checkout_write_refusal({"--out": pathlib.Path(work) / "pkg"}, on) == "")
        expect("without an artifact root the caller's path is the caller's",
               checkout_write_refusal({"--out": inside}, {}) == "")
        os.environ[ARTIFACT_ROOT_ENV] = str(root)
        try:
            refuses("a package written into the checkout under an artifact root", "inside the checkout",
                    lambda: package(decl, "linux-x86_64-glibc", ["capi-pico"], inside, "release"))
        finally:
            os.environ.pop(ARTIFACT_ROOT_ENV, None)
        expect("a refused package left nothing in the checkout", not inside.exists())
        probe = subprocess.run(
            [sys.executable, "-c", "import sys; sys.path.insert(0, sys.argv[1]); import wz_package; "
             "import build_normalization; print(build_normalization.__cached__)",
             str(pathlib.Path(__file__).resolve().parent)],
            capture_output=True, text=True, check=False,
            env={**{k: v for k, v in os.environ.items() if k != "PYTHONPYCACHEPREFIX"}, ARTIFACT_ROOT_ENV: str(root)})
        expect("under an artifact root the bytecode of the modules the entry imports is kept under the root "
               f"({probe.stdout.strip() or probe.stderr.strip()[-200:]})",
               probe.returncode == 0 and pathlib.Path(probe.stdout.strip()).is_relative_to(root / ".pycache"))


def _selftest_multilib(expect, refuses) -> None:
    """The host's multilib compiler as a platform's SDK, through a stand-in `cc` and C libraries made here."""
    row = {"id": "x", "triple": "i686-unknown-linux-gnu", "sdk_kind": "gcc-multilib"}
    var = "CC_i686_unknown_linux_gnu"
    banner = b"\x00GNU C Library (Test GLIBC 2.39-0test1) stable release version 2.39.\n\x00"
    saved = os.environ.get(var)
    with tempfile.TemporaryDirectory(prefix="wz-multilib-") as work:
        top = pathlib.Path(work)
        lib32 = top / "lib32" / "libc.so.6"
        lib64 = top / "lib64" / "libc.so.6"
        bare = top / "lib32b" / "libc.so.6"
        # EM_386 at 32 bits, EM_X86_64 at 64.
        for path, cls, machine in ((lib32, 32, 3), (lib64, 64, 62), (bare, 32, 3)):
            path.parent.mkdir()
            elf = elf_facts.build_test_elf(soname="libc.so.6", cls=cls, machine=machine)
            path.write_bytes(elf + (b"" if path == bare else banner))

        def cc(name: str, libc: str, version: str = "13.3.0") -> str:
            script = top / name
            script.write_text(f'#!/bin/sh\ncase "$*" in\n*-dumpfullversion*) echo {version} ;;\n'
                              f'*-print-file-name=libc.so.6*) echo {libc} ;;\n*) exit 1 ;;\nesac\n')
            script.chmod(0o755)
            return f"{script} -m32"

        try:
            os.environ.pop(var, None)
            refuses("a gcc-multilib platform with no compiler named", "CC_i686_unknown_linux_gnu is not set",
                    lambda: sdk_identity(row, True))
            os.environ[var] = cc("cc", str(lib32))
            # Red when the identity carries a path, or another key than the kinds of the manifest's check.
            expect("a gcc-multilib build records the compiler's and the C library's releases, no path",
                   sdk_identity(row, True) == {"kind": "gcc-multilib", "compiler": "13.3.0", "libc": "2.39"})
            os.environ[var] = cc("cc64", str(lib64))
            refuses("a compiler that links the C library of another width", "is 64-bit and the platform is 32-bit",
                    lambda: sdk_identity(row, True))
            os.environ[var] = cc("ccnone", "libc.so.6")
            refuses("a compiler that finds no C library of its width", "finds no libc.so.6 of its width",
                    lambda: sdk_identity(row, True))
            os.environ[var] = cc("ccbare", str(bare))
            refuses("a C library with no release banner", "states no GNU C Library release",
                    lambda: sdk_identity(row, True))
            os.environ[var] = cc("ccver", str(lib32), version="")
            refuses("a compiler that states no release", "did not answer -dumpfullversion",
                    lambda: sdk_identity(row, True))
            os.environ[var] = cc("cc", str(lib32))
            refuses("a gcc-multilib platform of an architecture with no known width", "no multilib width",
                    lambda: sdk_identity({**row, "triple": "armv7-unknown-linux-gnueabihf"}, True))
        finally:
            if saved is None:
                os.environ.pop(var, None)
            else:
                os.environ[var] = saved


def _selftest_loaders(decl: dict, expect) -> None:
    """A platform's loader is measured from an executable's interpreter alone, and the row's is the one
    the executables built for the platform name: read here from the committed records of real builds, so
    a row or a judgement that would refuse a platform's package is red with no toolchain of it."""
    row = {"loader": "/lib/ld-linux.so.2"}

    def manifest(*interpreters) -> dict:
        return {"artifacts": [{"elf": {"interpreter": i}} for i in interpreters]}

    # Red when a package of shared libraries alone reads as having measured its loader.
    expect("a package with no executable leaves the loader not measured, and finds nothing",
           loader_findings(manifest(None, None), row) == ([], [
               "the loader /lib/ld-linux.so.2: no artifact of the package is an executable, and only an "
               "executable names its loader (PT_INTERP)"]))
    expect("an executable whose interpreter is the platform's loader measures it",
           loader_findings(manifest(None, "/lib/ld-linux.so.2"), row) == ([], []))
    expect("an executable of another loader is a finding, beside one of the platform's",
           loader_findings(manifest("/lib/ld-linux.so.2", "/lib64/ld-linux-x86-64.so.2"), row) == ([
               "an executable's interpreter is /lib64/ld-linux-x86-64.so.2, and the platform's loader is "
               "/lib/ld-linux.so.2"], []))
    expect("a loader of the platform's name at another path is another loader",
           len(loader_findings(manifest("/opt/lib/ld-linux.so.2"), row)[0]) == 1)

    records = [json.loads(path.read_text(encoding="utf-8")) for path in sorted((FIXTURES / "measured").glob("*.json"))]
    for platform in decl["platforms"]:
        judged = [loader_findings(record, platform) for record in records
                  if record["platform"]["id"] == platform["id"]]
        if platform["lane"] != "none":
            expect(f"a committed record of a real build measures the loader of {platform['id']}, whose lane is "
                   f"{platform['lane']}", any(not unmeasured for _, unmeasured in judged))
        expect(f"the executables built for {platform['id']} name the loader its row states ({judged})",
               not any(found for found, _ in judged))
        if judged:
            other = {**decl, "platforms": [{**p, "loader": "/other/loader"} if p is platform else p
                                           for p in decl["platforms"]]}
            expect(f"the corpus check finds a row of {platform['id']} that states another loader",
                   any(f.startswith(f"measured/{platform['id']}.json: an executable's interpreter is ")
                       and "/other/loader" in f for f in measured_findings(other)))


def _selftest_needed_exports(decl: dict, expect) -> None:
    """The exports a library's imports are held to are read where the C library has no symbol versions,
    and only there; which C libraries those are is what the committed records of real builds show."""
    by_id = {p["id"]: p for p in decl["platforms"]}
    for path in sorted((FIXTURES / "measured").glob("*.json")):
        record = json.loads(path.read_text(encoding="utf-8"))
        libc = by_id[record["platform"]["id"]]["libc"]
        tags = {tag for a in record["artifacts"] for tag in a["elf"]["os_floor"]["symbol_version_tags"]}
        # A version of glibc is `GLIBC_2.17`, one of bionic `LIBC`; a library's own name is no C library's.
        versioned = any(tag.startswith(("GLIBC_", "LIBC")) for tag in tags)
        expect(f"{path.name}: its files bind symbols of {libc} by version exactly when {libc} is not one "
               f"without versions ({sorted(tags)})", versioned == (libc not in UNVERSIONED_LIBC))

    qnx = by_id["qnx710-iosock-aarch64"]
    built = elf_facts.build_test_elf(needed=["libsocket.so.4", "libc.so.5", "libm.so.3"],
                                     symbols=[("malloc", False, True), ("hook", False, True)])
    with tempfile.TemporaryDirectory(prefix="wz-package-exports-") as work:
        root = pathlib.Path(work)
        (root / "libc.so.5").write_bytes(elf_facts.build_test_elf(soname="libc.so.5", symbols=[("malloc", True, False)]))
        (root / "libm.so.3").write_bytes(b"no ELF")

        def locate(_platform: dict, soname: str) -> pathlib.Path | None:
            return root / soname if (root / soname).is_file() else None

        read = needed_exports(qnx, built, locate)
        expect("each needed library's exports are read from the SDK's file, and one absent or unreadable is said so",
               read == {"libsocket.so.4": None, "libc.so.5": frozenset({"malloc"}), "libm.so.3": None})
        expect("with libraries unread, the symbol none of the others exports is not measured, not passed",
               shipped_names.judged_imports(built, exports=read)
               == ([], ["whether a library it needs defines 'hook': libsocket.so.4, libm.so.3 could not be read"]))
        for soname in ("libsocket.so.4", "libm.so.3"):
            (root / soname).write_bytes(elf_facts.build_test_elf(soname=soname, symbols=[("other", True, False)]))
        expect("with every library read, it is a finding, and the one a library exports is none",
               shipped_names.judged_imports(built, exports=needed_exports(qnx, built, locate))
               == ([shipped_names.IMPORT_KIND + ": 'hook'"], []))

        # The same through what the package step asks of the library it built.
        pico = next(a for a in decl["artifacts"] if a["id"] == "capi-pico")
        library = root / "lib" / f"lib{pico['file']}.so"
        library.parent.mkdir()
        library.write_bytes(built)
        ship = (root, [("/sdk/src", "_sysroot")], {"packages": [], "resolve": {"nodes": []}, "workspace_members": []})
        saved = shipped_names.internal_names
        try:
            shipped_names.internal_names = lambda _metadata, _root: ()
            hook = f"lib/{library.name}: {shipped_names.IMPORT_KIND}: 'hook'"
            expect("the package step refuses a QNX library that leaves a symbol no library it needs exports",
                   shipped_library_findings(qnx, pico, library, root, ship, locate) == ([hook], []))
            (root / "libm.so.3").unlink()
            expect("and says what it could not measure where a library it needs is not found",
                   shipped_library_findings(qnx, pico, library, root, ship, locate)
                   == ([], ["whether a library it needs defines 'hook': libm.so.3 could not be read"]))
            expect("and holds the same file to its versions on a platform whose C library has them",
                   len(shipped_library_findings(by_id["android-arm64"], pico, library, root, ship, locate)[0]) == 2)
        finally:
            shipped_names.internal_names = saved

        # qcc's own search, and the directory of the io-sock stack before it on that stack alone.
        driver = root / "qcc"
        driver.write_text("#!/bin/sh\necho '/s/bin/x-ld -L/t/aarch64le/lib -lc'\n")
        driver.chmod(0o755)
        names = {linker_variable(by_id[i]): str(driver) for i in ("qnx710-iosock-aarch64", "qnx710-iopkt-aarch64")}
        names["QNX_TARGET"] = "/t"
        before = {name: os.environ.get(name) for name in names}
        try:
            os.environ.update(names)
            expect("the io-sock libraries are looked for where rustc's link of that stack looks first",
                   linker_search_dirs(qnx) == ["/t/aarch64le/io-sock/lib", "/t/aarch64le/lib"]
                   and linker_search_dirs(by_id["qnx710-iopkt-aarch64"]) == ["/t/aarch64le/lib"])
        finally:
            for name, value in before.items():
                os.environ.pop(name, None) if value is None else os.environ.__setitem__(name, value)

    def no_sdk(_platform: dict, _soname: str):
        raise Refusal("no SDK")

    expect("with no SDK every library is unread, so nothing passes by it",
           set(needed_exports(qnx, built, no_sdk).values()) == {None})
    expect("a platform whose C library has versions reads no SDK file, and keeps the rule of versions",
           [needed_exports(p, built, no_sdk) for p in decl["platforms"] if p["libc"] not in UNVERSIONED_LIBC]
           == [None] * sum(p["libc"] not in UNVERSIONED_LIBC for p in decl["platforms"]))
    asked = {p["id"]: library_ship_rule(p, True, next(a for a in decl["artifacts"] if a["id"] == "capi-pico"),
                                        lambda *_args, **named: named["std_source"])
             for p in decl["platforms"] if p["os"] in ("linux", "android", "nto")}
    expect(f"the packaging rule names the standard library's source where the build compiles it, and there alone ({asked})",
           asked == {i: by_id[i].get("std") == "build-std" for i in asked} and len(set(asked.values())) == 2)
    expect("the standard library is compiled from its source for the rows that say so, in a cross build alone",
           {p["id"] for p in decl["platforms"] if builds_std(p, True)}
           == {p["id"] for p in decl["platforms"] if p.get("std") == "build-std"} != set()
           and not any(builds_std(p, False) for p in decl["platforms"]))


def _selftest_packed_relocs(decl: dict, expect) -> None:
    """Packed relative relocations are derived from a row's stated floor and its linker, never asked for."""
    asked = []

    def probe(answer: str):
        def answers(linker, flags, machine, libc) -> str:
            asked.append((linker, flags, machine, libc))
            return answer
        return answers

    host = next(p for p in decl["platforms"] if p["id"] == "linux-x86_64-glibc")
    board = next(p for p in decl["platforms"] if p["id"] == "linux-aarch64-glibc")
    android = next(p for p in decl["platforms"] if p["libc"] == "bionic")
    packed, unwind, sort, bound, listed = (
        capi_library_build.PACKED_RELOCS, capi_library_build.DISCARD_UNWIND, capi_library_build.SORT_SECTIONS,
        capi_library_build.BIND_NOW, capi_library_build.RUN_TEXT)
    # Red when a row that states no floor, or one older than the first loader of DT_RELR, packs them.
    expect("a row that states no floor leaves them unpacked, and its linker is not probed",
           "states no libc_floor" in packed_relocs_refusal(host, probe("")) and asked == [])
    expect("the board's glibc 2.35 is older than 2.36, and its linker is not probed",
           board.get("libc_floor") == "2.35"
           and "floor 2.35 is older than 2.36" in packed_relocs_refusal(board, probe("")) and asked == [])
    expect("a row with no package form packs nothing, whatever its floor",
           packed_relocs_refusal({**android, "libc_floor": "35"}, probe(""))
           == f"the package form packs no relocations on {android['triple']}" and asked == [])
    expect("a C library no release of which is known to load them leaves them unpacked",
           "no release of nto" in packed_relocs_refusal({**host, "libc": "nto", "libc_floor": "9"}, probe(""))
           and asked == [])
    expect("an architecture with no known machine is not probed",
           "no machine is known" in packed_relocs_refusal(
               {**host, "triple": "riscv64gc-unknown-linux-gnu", "libc_floor": "2.36"}, probe("")) and asked == [])
    saved = os.environ.pop(linker_variable(host), None)
    try:
        newer = {**host, "libc_floor": "2.36"}
        # Red when a floor that loads them packs them without asking the linker, or the linker that writes
        # them is not the one GNU ld the form links with.
        expect("a floor that loads them packs them when the linker writes them, the linker probed as the form "
               "links (GNU ld, cc where no linker is named)",
               packed_relocs_refusal(newer, probe("")) == ""
               and asked == [(("cc",), (capi_library_build.GNU_LD,), "x86_64", "glibc")]
               and library_form(newer, probe=probe("")) == (packed, unwind, sort, bound, listed))
        expect("a linker that does not write them leaves them unpacked, by its own words",
               packed_relocs_refusal(newer, probe("old ld")) == "old ld"
               and library_form(newer, probe=probe("old ld")) == (unwind, sort, bound, listed))
        os.environ[linker_variable(host)] = "gcc -m64"
        asked.clear()
        packed_relocs_refusal({**newer, "libc_floor": "2.40"}, probe(""))
        expect("the linker the platform names is the one probed",
               asked == [(("gcc", "-m64"), (capi_library_build.GNU_LD,), "x86_64", "glibc")])
    finally:
        os.environ.pop(linker_variable(host), None)
        if saved is not None:
            os.environ[linker_variable(host)] = saved
    expect("every row of the catalogue derives a form, and none probes a linker today",
           all(isinstance(library_form(p, probe=probe("")), tuple) for p in decl["platforms"])
           and len(asked) == 1)

    # The probe reads the file the linker made: a fake linker copies a prepared file to its `-o`.
    with tempfile.TemporaryDirectory(prefix="wz-relr-selftest-") as work:
        fake = pathlib.Path(work) / "fake_linker.py"
        fake.write_text("import shutil, sys\n"
                        "if sys.argv[1] == 'fail':\n"
                        "    sys.exit('ld: unrecognized option')\n"
                        "shutil.copyfile(sys.argv[1], sys.argv[sys.argv.index('-o') + 1])\n", encoding="utf-8")

        def made(name: str, sections: list[str], tags: list[str], machine: int = 62) -> tuple[str, ...]:
            path = pathlib.Path(work) / name
            path.write_bytes(elf_facts.build_test_elf(
                notes_=[(s, "x", 1, b"") for s in sections], machine=machine, soname="libprobe.so",
                verneed=[("libc.so.6", tags)] if tags else None))
            return (sys.executable, str(fake), str(path))

        relr, need = capi_library_build.PACKED_RELOCS_SECTION, elf_facts.DT_RELR_NEED
        # Red when a file without `.relr.dyn`, or packed without the glibc need, reads as packed.
        expect("a probe that holds the packed table and the glibc need is packed",
               linker_packs_relocations(made("good", [relr], ["GLIBC_2.34", need]), (), "x86_64", "glibc") == "")
        expect("a probe without the packed table is unpacked",
               "leaves relative relocations unpacked" in linker_packs_relocations(
                   made("none", [".note.x"], ["GLIBC_2.34"]), (), "x86_64", "glibc"))
        expect("a probe packed without the glibc need is refused on glibc, as an older glibc would run it",
               "without the need of GLIBC_ABI_DT_RELR" in linker_packs_relocations(
                   made("noneed", [relr], ["GLIBC_2.34"]), (), "x86_64", "glibc"))
        expect("a probe linked for another machine says which",
               "links for aarch64, not x86_64" in linker_packs_relocations(
                   made("other", [relr], [need], 183), (), "x86_64", "glibc"))
        expect("a linker that fails says its last word",
               linker_packs_relocations((sys.executable, str(fake), "fail"), (), "x86_64", "glibc")
               == f"the linker ({sys.executable}) did not link the probe: ld: unrecognized option")
        expect("a linker that cannot be run says so",
               "cannot be run" in linker_packs_relocations((str(pathlib.Path(work) / "absent"),), (),
                                                           "x86_64", "glibc"))
    # The real probe on an x86_64 GNU/Linux host: its own cc either packs with the need or says why it
    # cannot. Red when the probe drops the C library and so reads a linker that packs as one that
    # leaves an older glibc to run the library unrelocated.
    if sys.platform.startswith("linux") and os.uname().machine == "x86_64" and shutil.which("cc"):
        said = linker_packs_relocations(("cc",), (capi_library_build.GNU_LD,), "x86_64", "glibc")
        print("  wz-package selftest: the host's cc "
              + ("packs relative relocations" if not said else f"does not: {said}"))
        expect("the host's linker packs the probe with the glibc need, or says it does not pack at all",
               "without the need" not in said and "links for" not in said)


def _selftest_record_actions(decl: dict, expect) -> None:
    """Each action of bx.toml that makes a record makes it of the library this entry packages, so the record's
    key is that build's: the crate, the target, the features and limits of the profile, and the form."""
    actions = {name: action for name, action in decl_toml.read_decl_toml(
        (ROOT / "bx.toml").read_text(encoding="utf-8"))["actions"].items() if name.startswith("library-profile-")}
    row = next(a for a in decl["artifacts"] if a["id"] == "capi-pico")
    platforms = {p["triple"]: p for p in decl["platforms"] if p["libc"] == "glibc" and p["lane"] == "none"}
    expect("CONTROL: both threading arms have a record's action",
           {name.rsplit("-", 1)[1] for name in actions} == {"mt", "st"})
    for name, action in actions.items():
        words = shlex.split(action["run"])
        tree = pathlib.PurePosixPath(action["sources"][0]["at"])

        def given(option: str) -> str:
            return words[words.index(option) + 1]

        record, preset = pathlib.PurePosixPath(given("--record-profile")), pathlib.PurePosixPath(words[-1])
        target = given("--target")
        platform = platforms[target]
        expect(f"{name} is named by its record, which lies in its product",
               library_profile.action(record.name) == name and record.stem.startswith(f"{target}-")
               and action["products"] == [str(record.parent)])
        expect(f"{name} runs the recorder of the tree it records, on that tree's library, scenes and profile",
               words[:3] == ["python3", "-I", str(tree / "scripts/lib/capi_library_build.py")]
               and given("--manifest-path") == str(tree / "Cargo.toml")
               and given("--scenes") == str(tree / "deploy/profiles" / library_profile.SCENES)
               and preset.is_relative_to(tree) and (ROOT / preset.relative_to(tree)).is_file())
        without = [words[at + 1] for at, word in enumerate(words) if word == "--without"]
        profile = profile_input.registered(preset.stem)
        expect(f"{name} records the library this entry packages under {profile.id}, in the form it is linked in",
               given("--crate") == build_package(row) and "--release-form" in words
               and capi_library_build.form_items(target, without) == library_form(platform)
               and profile.path.resolve() == (ROOT / preset.relative_to(tree)).resolve())


def _selftest_bundle(decl: dict, expect, refuses) -> None:
    """Bundling (T5): a library a platform bundles is copied from a stand-in SDK, measured, closed
    over what it needs in turn, and re-measured by `--verify`; each defect has a file or a manifest
    whose fault is known, beside the clean package that verifies."""
    host = "linux-x86_64-glibc"
    bdecl = copy.deepcopy(decl)
    platform = next(p for p in bdecl["platforms"] if p["id"] == host)
    # The host row bundles nothing and names no SDK; a copy is given both, so the arms run on files.
    platform["sdk_kind"] = "yocto"
    platform["bundle_from_sdk"] = ["libcxx.so.1", "libcxxabi.so.1"]
    sdk = {"kind": "yocto", "revision": "0", "target_arch": "x86_64", "target_os": "linux"}
    system = [n for n in platform["system_assumed"] if n != "ld-linux-x86-64.so.2"]
    pico = next(a for a in bdecl["artifacts"] if a["id"] == "capi-pico")

    def library(soname: str | None, needed: list[str]) -> bytes:
        return elf_facts.build_test_elf(needed=needed, soname=soname, machine=62,
                                        verneed=[("libc.so.6", ["GLIBC_2.17"])])

    with tempfile.TemporaryDirectory(prefix="wz-package-bundle-") as work:
        root = pathlib.Path(work)
        sdk_dir = root / "sdk"
        sdk_dir.mkdir()
        (sdk_dir / "libcxx.so.1").write_bytes(library("libcxx.so.1", [*system, "libcxxabi.so.1"]))
        (sdk_dir / "libcxxabi.so.1").write_bytes(library("libcxxabi.so.1", system))
        (sdk_dir / "libcxxabi.so.1").chmod(0o444)

        def locate(_platform: dict, soname: str) -> pathlib.Path | None:
            found = sdk_dir / soname
            return found if found.is_file() else None

        pico_blob = _synthetic(pico, [*system, "libcxx.so.1"])
        entry = artifact_entry(bdecl, platform, pico, "lib/libwz_capi_pico.so", pico_blob, ["peer"])
        expect("a NEEDED the platform bundles is `bundled` and names its file",
               entry["elf"]["needed"][-1] == {"soname": "libcxx.so.1", "provided_by": "bundled",
                                              "artifact": "lib/libcxx.so.1"})
        out = root / "out"
        (out / "lib").mkdir(parents=True)
        (out / "lib" / "libwz_capi_pico.so").write_bytes(pico_blob)
        bundled = bundle(platform, [entry], out, locate)
        expect("what a bundled library needs in turn is bundled too, in SONAME order",
               [b["soname"] for b in bundled] == ["libcxx.so.1", "libcxxabi.so.1"])
        expect("a bundled file is the SDK's bytes",
               (out / "lib" / "libcxxabi.so.1").read_bytes() == (sdk_dir / "libcxxabi.so.1").read_bytes())
        expect("a bundled file does not keep the SDK's read-only mode",
               os.access(out / "lib" / "libcxxabi.so.1", os.W_OK))
        headers = _synthetic_headers(bdecl, platform["id"], pico, ["peer"])
        for rel, blob in headers.items():
            (out / rel).parent.mkdir(parents=True, exist_ok=True)
            (out / rel).write_bytes(blob)
        manifest = assemble(bdecl, platform, {"commit": "0" * 40, "tree_clean": True},
                            {"rustc": "rustc 0", "cc": None, "sdk": sdk}, [entry], None, bundled, None,
                            header_entries(headers))
        expect("the shape of a manifest that bundles is clean", shape_findings(manifest) == [])
        (out / MANIFEST_NAME).write_text(render(manifest), encoding="utf-8")
        expect(f"a package that bundles verifies ({verify_dir(out, bdecl)})", verify_dir(out, bdecl) == [])
        again = root / "again"
        (again / "lib").mkdir(parents=True)
        expect("bundling the same SDK twice gives the same entries",
               bundle(platform, [entry], again, locate) == bundled)

        def found_after(label: str, damage, words: str, dec: dict | None = None) -> None:
            copy_dir = root / "copy"
            if copy_dir.exists():
                shutil.rmtree(copy_dir)
            shutil.copytree(out, copy_dir)
            damage(copy_dir)
            found = verify_dir(copy_dir, dec or bdecl)
            expect(f"{label}: not reported ({found})", any(words in f for f in found))

        def flip(dir_: pathlib.Path) -> None:
            file = dir_ / "lib" / "libcxxabi.so.1"
            data = bytearray(file.read_bytes())
            data[-1] ^= 0xFF
            file.write_bytes(bytes(data))

        def edit(fn):
            def damage(dir_: pathlib.Path) -> None:
                data = json.loads((dir_ / MANIFEST_NAME).read_text())
                fn(data)
                (dir_ / MANIFEST_NAME).write_text(json.dumps(data, indent=2) + "\n")
            return damage

        found_after("a byte of a bundled library changed", flip, "sha256")
        found_after("a bundled library removed", lambda d: (d / "lib" / "libcxxabi.so.1").unlink(), "is missing")
        found_after("a bundled library replaced by one with another SONAME",
                    lambda d: (d / "lib" / "libcxxabi.so.1").write_bytes(library("libother.so.1", system)),
                    "SONAME")
        found_after("a bundled library replaced by one that needs what nobody provides",
                    lambda d: (d / "lib" / "libcxxabi.so.1").write_bytes(
                        library("libcxxabi.so.1", [*system, "libfoo.so.1"])), "libfoo.so.1")
        found_after("a bundled entry removed from the manifest, its file left",
                    edit(lambda m: m["bundled"].pop()), "bundles no libcxxabi.so.1")
        found_after("a bundled entry nothing needs", edit(lambda m: m["artifacts"][0]["elf"]["needed"].pop()),
                    "nothing in the package needs it")
        found_after("bundled entries out of order", edit(lambda m: m["bundled"].reverse()), "SONAME order")
        found_after("a bundled path that leaves the directory",
                    edit(lambda m: m["bundled"][0].__setitem__("path", "../libcxx.so.1")), "inside the directory")
        found_after("a bundle with no SDK named", edit(lambda m: m["toolchain"].__setitem__("sdk", None)),
                    "names no SDK")
        unbundled = copy.deepcopy(bdecl)
        next(p for p in unbundled["platforms"] if p["id"] == host)["bundle_from_sdk"] = ["libcxx.so.1"]
        found_after("a library the platform no longer bundles", lambda d: None,
                    "not a library platform", unbundled)

        refuses("a library the SDK does not have", "does not find it",
                lambda: bundle(platform, [entry], root / "missing-sdk", lambda _p, _s: None))
        (sdk_dir / "libcxx.so.1").write_bytes(library("libcxx.so.2", system))
        refuses("an SDK file that is another library", "SONAME 'libcxx.so.2'",
                lambda: sdk_bundle_check(platform, locate))
        (sdk_dir / "libcxx.so.1").write_bytes(library("libcxx.so.1", [*system, "libfoo.so.1"]))
        refuses("an SDK library that needs what the platform neither assumes nor bundles", "libfoo.so.1",
                lambda: sdk_bundle_check(platform, locate))
        (sdk_dir / "libcxx.so.1").write_bytes(library("libcxx.so.1", [*system, "libcxxabi.so.1"]))
        expect("the lane's check reads every library the platform bundles",
               [line.split(":", 1)[0] for line in sdk_bundle_check(platform, locate)]
               == ["libcxx.so.1", "libcxxabi.so.1"])
        clash = root / "clash"
        (clash / "lib").mkdir(parents=True)
        (clash / "lib" / "libcxx.so.1").write_bytes(b"x")
        refuses("a bundled name an artifact already has", "has that file name",
                lambda: bundle(platform, [entry], clash, locate))
    expect("a platform that bundles nothing is checked as such",
           sdk_bundle_check(next(p for p in decl["platforms"] if p["id"] == host)) == [])

    # Where the SDK's file is: the linker driver's own search directories, in its order. The texts
    # have the shapes the drivers print (an NDK Clang's `-print-search-dirs`, `qcc -v` linking).
    expect("a driver's library directories are its `libraries:` line, in order, once each",
           search_dirs_of("programs: =/p\nlibraries: =/a/36:/a:/b:/a\n") == ["/a/36", "/a", "/b"])
    expect("a driver that states no libraries line states no directory", search_dirs_of("programs: =/p\n") == [])
    qcc_text = ("cc: looking for gcc_ntoaarch64le_cxx in /s/etc/qcc/gcc/8.3.0/gcc_ntoaarch64le_cxx.conf\n"
                "/s/lib/cc1 -quiet -Asystem(unix) -isystem /t/usr/include m.c -o - | \\\n"
                " /s/bin/aarch64-unknown-nto-qnx7.1.0-as -EL -o m.o\n"
                "/s/bin/aarch64-unknown-nto-qnx7.1.0-ld --sysroot=/t/aarch64le/ -rpath-link /t/aarch64le/lib "
                "-Y/t/aarch64le/lib:/t/aarch64le/usr/lib -L/s/gcc -L /t/aarch64le/lib -L/t/aarch64le/usr/lib "
                "-lc -lgcc_s /s/crtend.o\n"
                "cc: unlinking m.o\n")
    expect("qcc's link line gives each -L, then the -Y default path, in the linker's order",
           qcc_link_dirs(qcc_text) == ["/s/gcc", "/t/aarch64le/lib", "/t/aarch64le/usr/lib"])
    expect("a qcc run with no link line states no directory", qcc_link_dirs("cc: no files to process\n") == [])
    with tempfile.TemporaryDirectory(prefix="wz-package-driver-") as work:
        root = pathlib.Path(work)
        (root / "first").mkdir()
        (root / "second").mkdir()
        (root / "second" / "libcxx.so.1").write_bytes(b"x")
        (root / "first" / "libcxxabi.so.1").write_bytes(b"x")
        (root / "second" / "libcxxabi.so.1").write_bytes(b"y")
        driver = root / "driver"
        driver.write_text(f"#!/bin/sh\necho 'libraries: ={root / 'first'}:{root / 'second'}'\n")
        driver.chmod(0o755)
        silent = root / "silent"
        silent.write_text("#!/bin/sh\nexit 0\n")
        silent.chmod(0o755)
        android = next(p for p in decl["platforms"] if p["id"] == "android-arm64")
        variable = f"CARGO_TARGET_{android['triple'].replace('-', '_').upper()}_LINKER"
        saved = os.environ.get(variable)
        try:
            os.environ[variable] = str(driver)
            expect("the SDK's file is found in a later directory when the earlier lacks it",
                   sdk_library(android, "libcxx.so.1") == root / "second" / "libcxx.so.1")
            expect("the first directory that holds the name wins, as in the link",
                   sdk_library(android, "libcxxabi.so.1") == root / "first" / "libcxxabi.so.1")
            expect("a name no directory holds is not found", sdk_library(android, "libnone.so.1") is None)
            os.environ[variable] = str(silent)
            refuses("a linker that states no search directory", "did not state the directories",
                    lambda: sdk_library(android, "libcxx.so.1"))
            os.environ.pop(variable)
            refuses("no linker named", "is not set", lambda: sdk_library(android, "libcxx.so.1"))
        finally:
            os.environ.pop(variable, None)
            if saved is not None:
                os.environ[variable] = saved


def ready_platforms(decl: dict, host: str, environ: dict[str, str]) -> list[str]:
    """The cross platforms this machine can package: assessed rows whose triple is not the
    compiler's host and whose toolchain variables are all set in `environ`.

    The lane runs exactly these, so a platform joins it by being declared and having its toolchain
    provided, not by an edit to the lane; an unset variable is "not provisioned here", which the
    lane reports and (when it is told the platform is required) fails.
    """
    out = []
    for p in decl["platforms"]:
        if "os_provides" not in p or "system_assumed" not in p or p["triple"] == host:
            continue
        if all(environ.get(name) for name in wz_config.toolchain_env(p)):
            out.append(p["id"])
    return out


def main() -> int:
    # The modes a lane captures the output of are options a reader of this file can tell apart
    # (`lane_digest.py`, `call_modes`): a run of one reaches its branch alone, so what it reads
    # keys what it prints. Every other mode is read off the words that are left (`by_words`).
    parser = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    parser.add_argument("--ready", action="store_true")
    parser.add_argument("--required-platforms", action="store_true")
    parser.add_argument("--lane-plan", action="store_true")
    args, rest = parser.parse_known_args()
    # A mode is named by its option alone, here as in `add_argument`: a string spelling one where
    # it is not declared reads, to that reader, as this script started again in that mode.
    modes = [on for on in (args.ready, args.required_platforms, args.lane_plan) if on]
    if modes and PRINT_CARGO_ARGV in rest:
        return 0
    extra = rest[1:] if args.lane_plan else rest
    if len(modes) > 1 or (modes and extra):
        print(f"wz-package: {'two modes are given' if len(modes) > 1 else f'unknown argument {extra[0]}'}",
              file=sys.stderr)
        return 2
    if args.ready:
        # What this machine can build: its environment and the compilers it names, so it is
        # asked again on every run.
        decl = wz_config.load_decl()
        print("\n".join(ready_platforms(decl, rustc_identity()[1], dict(os.environ))))
        return 0
    elif args.required_platforms:
        decl = wz_config.load_decl()
        host = rustc_identity()[1]
        print("\n".join(p["id"] for p in decl["platforms"]
                        if p["lane"] != "none" and "os_provides" in p and p["triple"] != host))
        return 0
    elif args.lane_plan:
        if len(rest) != 1:
            print(__doc__.split("\n\n")[0], file=sys.stderr)
            return 2
        try:
            plain, nodes = lane_plan(wz_config.load_decl(), rest[0])
        except Refusal as err:
            print(f"wz-package: REFUSED -- {err}", file=sys.stderr)
            return 2
        print("\n".join([f"artifact {a}" for a in plain] + [f"node {n}" for n in nodes]))
        return 0
    else:
        return by_words(rest)


def by_words(argv: list[str]) -> int:
    """Every mode but the three `main` reads as options: each read off its words. Its name is no
    local name of another function: a reader of this file follows a name to the definition it
    spells (`lane_digest.py`), and a run of one of those three modes reaches none of these."""
    printing = PRINT_CARGO_ARGV in argv
    if printing:
        argv = [a for a in argv if a != PRINT_CARGO_ARGV]
        if argv[:1] and argv[0] in NO_BUILD_MODES:
            return 0
    if len(argv) == 2 and argv[0] == "--sdk-bundle-check":
        decl = wz_config.load_decl()
        platform = next((p for p in decl["platforms"] if p["id"] == argv[1]), None)
        try:
            if platform is None:
                raise Refusal(f"no platform `{argv[1]}` is declared")
            if platform.get("bundle_from_sdk"):
                check_toolchain_env(platform, True)
            lines = sdk_bundle_check(platform)
        except (Refusal, elf_facts.ElfError) as err:
            print(f"wz-package: REFUSED -- {err}", file=sys.stderr)
            return 2
        for line in lines or ["bundles nothing from its SDK"]:
            print(f"  wz-package: {argv[1]}: {line}")
        return 0
    if argv in (["--write-fixtures"], ["--check-fixtures"]) or (len(argv) == 2 and argv[0] == "--record-measured"):
        decl = wz_config.load_decl()
        if argv == ["--write-fixtures"]:
            return write_fixtures(decl)
        if argv == ["--check-fixtures"]:
            findings = fixture_findings(decl)
            for finding in findings:
                print(f"  wz-package FAIL: {finding}", file=sys.stderr)
            if not findings:
                print("  wz-package: the fixture corpus is current and judged as its index says")
            return 1 if findings else 0
        try:
            return record_measured(decl, pathlib.Path(argv[1]))
        except Refusal as err:
            print(f"wz-package: REFUSED -- {err}", file=sys.stderr)
            return 2
    if argv == ["--selftest"]:
        try:
            return _selftest()
        except AssertionError as err:
            print(f"wz-package: FAIL -- {err}", file=sys.stderr)
            return 1
    decl = wz_config.load_decl()
    if len(argv) == 2 and argv[0] == "--verify":
        findings = verify_dir(pathlib.Path(argv[1]), decl)
        for finding in findings:
            print(f"  wz-package FAIL: {finding}", file=sys.stderr)
        if not findings:
            unmeasured = unmeasured_assumptions(pathlib.Path(argv[1]), decl)
            for line in unmeasured:
                print(f"  wz-package NOT MEASURED: {line}")
            print(f"  wz-package: {argv[1]} verifies"
                  + (f", {len(unmeasured)} assumption(s) not measured" if unmeasured else ""))
        return 1 if findings else 0
    platform_id = out = node_id = None
    profile_named: tuple[str, str] | None = None
    node_file: pathlib.Path | None = None
    artifact_ids: list[str] = []
    capabilities: list[str] = []
    cargo_profile = "release"
    first_link: pathlib.Path | None = None
    run_text_list: pathlib.Path | None = None
    run_text_record: pathlib.Path | None = None
    profile_record: pathlib.Path | None = None
    it = iter(argv)
    for arg in it:
        if arg == "--platform":
            platform_id = next(it, None)
        elif arg in profile_input.OPTIONS:
            if profile_named is not None:
                print("wz-package: REFUSED -- a build is of one profile: "
                      f"{' '.join(profile_named)} and {arg} are both given", file=sys.stderr)
                return 2
            profile_named = (arg, next(it, ""))
        elif arg == "--artifact":
            artifact_ids.append(next(it, ""))
        elif arg == "--out":
            out = next(it, None)
        elif arg == "--cargo-profile":
            cargo_profile = next(it, "")
        elif arg == "--capability":
            capabilities.append(next(it, ""))
        elif arg == "--node":
            node_id = next(it, None)
        elif arg == "--node-file":
            node_file = pathlib.Path(next(it, ""))
        elif arg == "--first-link":
            first_link = pathlib.Path(next(it, "")).resolve()
        elif arg == "--run-text":
            run_text_list = pathlib.Path(next(it, "")).resolve()
        elif arg == "--run-text-record":
            run_text_record = pathlib.Path(next(it, "")).resolve()
        elif arg == "--profile-record":
            profile_record = pathlib.Path(next(it, "")).resolve()
        else:
            print(f"wz-package: unknown argument {arg}", file=sys.stderr)
            return 2
    if not platform_id or not artifact_ids or not out or cargo_profile not in ("release", "debug"):
        print(__doc__.split("\n\n")[0], file=sys.stderr)
        return 2
    layout = Layout(first_link, run_text_list, run_text_record)
    if printing:
        try:
            if profile_record is not None:
                raise Refusal("a build by a record is not printed: its configuration is a file the build writes")
            commands = planned_commands(decl, platform_id, artifact_ids, cargo_profile, profile_named, node_id,
                                        node_file, capabilities, layout)
        except Refusal as err:
            print(f"wz-package: REFUSED -- {err}", file=sys.stderr)
            return 2
        for command in commands:
            print(json.dumps(command, separators=(",", ":")))
        return 0
    try:
        return package(decl, platform_id, artifact_ids, pathlib.Path(out), cargo_profile, profile_named, node_id,
                       node_file, capabilities, layout, profile_record)
    except Refusal as err:
        print(f"wz-package: REFUSED -- {err}", file=sys.stderr)
        return 2
    except (RuntimeError, elf_facts.ElfError) as err:
        print(f"wz-package: FAIL -- {err}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
