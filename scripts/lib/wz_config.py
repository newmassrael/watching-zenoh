#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3398 (no register item) -- the build configuration of wz is declared once; this derives from it.

It carries the capability declaration of R3398 and the limit declaration of R3403 (no register
item), both now one file, the one declaration every derived file of the build configuration is
generated from.

## What this is

`deploy/wz-config.toml` declares every switch a build can turn, once, and everything else is
generated from it: the capabilities of the C ABI builds (their Kconfig symbol, the ABIs that export
them, what they imply, zenoh-pico's own switch for them) and the limits an image states for
itself (their Kconfig symbol, default and help). This tool is everything that derives from it:

    --emit kconfig-root           print deploy/Kconfig, the root of the host configuration
    --emit kconfig-axes           print deploy/Kconfig.axes, the axes no one image owns (written
                                  only while the declaration has one)
    --emit kconfig-capabilities   print deploy/Kconfig.capabilities
    --emit kconfig-limits         print deploy/Kconfig.limits
    --emit rust-limits            print crates/wz-session-core/src/caps_generated.rs
    --emit rust-limit-bindings    print crates/wz-session-core/src/caps_binding_generated.rs, where
                                  each limit is bound
    --emit kconfig-policies       print deploy/Kconfig.policies (written only while the declaration
                                  has a policy)
    --emit rust-policies          print crates/wz-session-core/src/policy_generated.rs
    --emit config-schema          print deploy/wz-config.schema.json, the JSON Schema of the
                                  run-time document: the policies and limits a stage after the
                                  build decides
    --emit rust-feature-bits      print crates/wz-session-core/src/feature_bits_generated.rs
    --emit rust-conformance-items print crates/wz-conformance-build/src/items_generated.rs, the
                                  questions a build script answers for its conformance digest
    --emit statement-vectors      print the builds and the statement digest of each, which the
                                  build script's test runs this for and must reproduce; written
                                  into no file (docs/design/generated-output-at-build.md)
    --emit defconfig:ORIGINAL     print configs/<ORIGINAL>_defconfig, an upstream original's own
                                  default build in wz's switches (zenoh, zenoh-c, zenoh-pico)
    --emit image-kconfig:IMAGE    print the axes of a declared image as Kconfig choices
                                  (<dir>/Kconfig.axes)
    --emit image-cmake:IMAGE      print the CMake that maps those choices to the image crate's
                                  features (<dir>/wz_axes.cmake), and the policies the image reads
                                  to the cargo environment that states them
    --emit image-policies:IMAGE   print the policies an image reads as Kconfig (<dir>/Kconfig.policies,
                                  written only while the declaration names one for the image)
    --emit lane-forms             print scripts/lib/lane_forms_derived.toml, the forms of builds lanes
                                  make that other files decide: the c ABI's capabilities on its
                                  cooperative engine alone, the facade's domain-* bundles, and
                                  wz's build of each of zenoh-pico's header arms
                                  (scripts/lib/pico_header_arms.toml), from the config.h
                                  zenoh-pico's CMake renders from the arm's options
    --static-key-ids LIST         print the table of key ids a build is made with
                                  (crates/wz-session-core/src/static_key_ids.rs, the
                                  `static-key-ids` capability) from LIST, a JSON object
                                  {"dictionary": [{"id": N, "key": "K"}, ...]}, the shape of a
                                  configuration document's zext/key-ids member: a build that
                                  writes it to a file and names the file's absolute path as
                                  WZ_STATIC_KEY_IDS is built with those keys. --write writes the
                                  tree's two: the table of no list and the module's fixture
    --write                       write every one of them
    --features ABI CONFIG         turn a Kconfig result (or a pico config.h) into the cargo arguments
    --features pico --engine coop CONFIG
                                  the same list on the pico ABI's engine, the cooperative one, with
                                  the provider of a link the header states by its switch alone
                                  (Mbed TLS under `Z_FEATURE_LINK_TLS`)
    --pico-config-h [--engine coop] FEATURES
                                  the reverse: print the zenoh-pico `config.h` of the wz-capi-pico
                                  build of FEATURES (a comma list, empty for none) on the default
                                  features, or with --engine coop on `os-host` alone, rendered
                                  from the pinned config.h.in: every Z_FEATURE_* switch as the
                                  build carries it, every value switch a limit maps to at the
                                  WZ_LIMIT_<ID> the environment states, pico's defaults for the
                                  rest, and every capability of wz's own that no switch states
                                  as `#define ZEXT_FEATURE_<ID> 0|1`, and every limit at the
                                  value the build reads as `#define ZEXT_LIMIT_<ID> <n>`. A C
                                  program compiled against it allocates the structs that build's
                                  library writes, sees the declarations of the doors that build
                                  has, and checks its own counts against the build's as it
                                  compiles
    --build-cargo-args coop [FEATURES]
                                  the cargo words of wz-capi-pico's DEFAULT build on its engine with
                                  FEATURES (a comma list) over its default capabilities: the
                                  library a program compiled against `--pico-config-h FEATURES`
                                  links (a bench against zenoh-pico builds the
                                  preset instead, `--bench-cargo-args`)
    --bench-engine [ENGINE]       the engine a host bench builds the pico ABI on: ENGINE (coop, the
                                  pico ABI's one) when given, else that one
    --bench-cargo-args ENGINE [FEATURES]
                                  the cargo words of a bench's wz-capi-pico build on ENGINE with
                                  FEATURES (a comma list) over zenoh-pico's preset
                                  (configs/zenoh-pico_defconfig, kconfiglib)
    --bench-config-h ENGINE [FEATURES]
                                  the zenoh-pico `config.h` of that build
    --print-preset-features ENGINE [FEATURES]
                                  the features of that build as one comma list, the names
                                  wz-capi-pico itself takes (`cargo test -p wz-capi-pico
                                  --no-default-features --features <list>`); with --original-env
                                  zenoh-pico, the preset's whole build
    --resolve-features ABI PRESET...
                                  merge presets onto the defaults (kconfiglib) and print the cargo
                                  arguments of ABI, on the ABI's engine
    --drop-in-features c HEADER   the cargo arguments of the wz-capi-c build a program compiled
                                  against an installed zenoh-c's zenoh_configure.h links
    --drop-in-forms c             every build of the zenoh-c drop-in a header can select, on its
                                  engine, one a line: a name, a tab, its cargo arguments
    --default-on-engine c ENGINE  the cargo arguments of wz-capi-c's default build on ENGINE (coop,
                                  its one engine, os-host first); with the words of
                                  --drop-in-features, the drop-in on that engine
    --env pico CONFIG             the WZ_LIMIT_<NAME>=<n> environment of the wz-capi-pico build
                                  that states the numbers a pico config.h states for its value
                                  switches (batch sizes, lease, timeouts), each where it differs
                                  from the default, and the WZ_POLICY_<NAME>=<value> of each
                                  policy whose zenoh-pico value is not its default; with the
                                  capabilities the --features mode prints for the same header,
                                  the whole drop-in build
    --original-features ORIGINAL  resolve configs/<ORIGINAL>_defconfig alone and print the cargo
                                  arguments of the ABI that original is built through
    --resolve-build ABI [PRESET...]
                                  the whole build of ABI the presets name, or with none its
                                  original's defconfig: the cargo arguments --resolve-features
                                  prints on the first line, then the lines --resolve-env prints.
                                  Every path that builds a preset or an original reads this
    --resolve-linked-env ABI CRATE FEATURES [PRESET...]
                                  the environment CRATE, built with FEATURES (comma-separated)
                                  and linking the session core for itself, is built in beside
                                  that build: its limits, and each policy as the crate carries it
    --resolve-stand-in-env ABI CRATE FEATURES [PRESET...]
                                  the environment CRATE, built with FEATURES (comma-separated)
                                  and standing in for ABI's original on another engine, is
                                  built in: its limits, and each policy as the crate carries it
    --original-env ORIGINAL       the same defconfig, resolved alone; print what --resolve-env
                                  prints of it. With --original-features, the whole build the
                                  defconfig names: a limit its preset switch sets (the pico
                                  preset's) reaches the build only through this environment
    --resolve-env PRESET...       the same merge; print WZ_LIMIT_<NAME>=<value> for each limit it
                                  sets off its default, WZ_POLICY_<NAME>=<value> for each policy
                                  it sets off upstream's or off the value the build of the presets'
                                  original's ABI runs unstated, and WZ_POLICY_<NAME>_ALLOWS_<VALUE>=off
                                  for each value it leaves out of a policy's domain
    --conformance-statement pico [--engine coop] CONFIG
    --conformance-statement c HEADER
    --resolve-conformance-statement ABI PRESET...
    --original-conformance-statement ORIGINAL
                                  print, as JSON, the conformance statement of the build the
                                  matching cargo-argument modes describe: every capability the ABI
                                  exports with whether the build has it, every layout switch of the
                                  ABI that is not a capability (`arm`), every limit and policy
                                  with its value, and a digest of those values (decision C15). The
                                  `c` form reads an installed zenoh-c's zenoh_configure.h, as
                                  --drop-in-features c does
    --check-presets               every registered profile (configs/profiles) resolves strictly,
                                  and each upstream defconfig resolves to its original's values
    --check-equivalence           the pinned kconfiglib and the copy Zephyr runs give the same
                                  configuration from the defaults and every registered profile
    --check                       hold every derived file, caps.rs and the three manifests to it
    --selftest                    drive the reader, the derivations and the check on what can be wrong

## Presets (re-validated strictly; a registered profile is a versioned contract)

A preset is a defconfig fragment that opens with `# wz-preset: 1`, `# catalog: <version>` and
`# base: <original>` and then lists only what differs from the defaults. It is resolved by the
one pinned interpreter (kconfiglib, scripts/requirements-kconfig.txt, provisioned by
scripts/provision-kconfiglib.sh into the machine's ~/.local/share/kconfiglib/<version>): merged onto the generated Kconfig's
defaults in the order given, strictly. A symbol the tree does not have, a value its type or
range refuses, an assignment its dependencies do not allow and a header of another catalogue
are each an error, not a warning.

## Why a declaration and not three manifests and a Rust row

wz-capi-core, wz-capi-pico and wz-capi-c each spell the same capability graph by hand in
`[features]`. Three hand-kept copies drift: `peer-scouting` implies `scout`, and a manifest that
forgot it would build a listener that cannot answer a Scout and say nothing. The declaration is the one
place the graph is written; `--check` is what makes the manifests follow it. The manifests are
checked, not generated, on purpose: Cargo cannot include a fragment, and each carries, beside the
capability edges, the runtime features that capability turns on, with the measured reason for each.

A limit's name, default and help used to be read off its row in caps.rs. They are declared here
with the capabilities, so one file holds every switch an image or a preset can name; the value the
code reads comes from the generated module, and caps.rs keeps the developer's documentation of each
limit and binds the name the code uses to the generated value.

## The rules `--check` holds

  1. Each generated file equals what `--emit` prints now.
  2. For each ABI crate (pico, c): every capability the declaration gives it is a feature, and
     the capability-to-capability edges of that feature are EXACTLY the declared `implies`
     restricted to the capabilities the crate has; it forwards nothing to `wz-capi-core`: each
     ABI's sessions run on the cooperative engine, which takes nothing from the core, and a line
     naming the core's engine is what `tokio_exit_ratchet.py` refuses.
  3. For the core: the same capabilities are features, their edges are a SUBSET of the declared
     `implies` (the core is the model; it does not repeat an ABI's rule), and the default set
     is the base plus every capability that is on by default.
  4. The default features of each ABI crate are its base plus every capability it has that is
     on by default. A capability is on by default unless declared `default = "off"`, which is
     for a switch the reference library itself leaves off (pico's local delivery, its admin
     space): the drop-in's default exports what the reference build does.
  5. No capability feature exists in a manifest that the declaration does not name.
  6. caps.rs binds every declared limit exactly once, as `pub const <ID>: usize = generated::<ID>;`,
     and binds nothing else to the generated module; no `pub const <NAME>: usize = <number>;`
     there is a bare literal, and none reads `WZ_LIMIT_*` itself: a limit outside the declaration
     could not be stated by an image.
  7. Every capability states the operating-system facilities it may ask for (`os_needs`, an
     empty list when it asks for none beyond the `[os]` base), from the closed vocabulary
     `OS_FACILITIES`: a capability that was never assessed has no entry, and is refused rather
     than read as "needs nothing".
  8. Every `[[platform]]` (`docs/target-build-contract.md` T3) names a triple the pinned rustc
     knows, an `os` equal to that triple's `target_os`, and a `libc` the pair (`target_os`,
     `target_env`) gives: a platform row is declared and checked against the compiler, never
     typed twice. A platform that states what it provides states at least the base, and one that
     does not is UNASSESSED, which the entry of the contract refuses and this check reports.
  9. The enums of crates/wz-session-core/src/policy_binding.rs that the generated policy and
     limit rows name (`Scope`, `Binding`, `Mutability`, `Wire`, `Storage`) have one variant per
     word of the declaration's vocabulary, in its order.
 10. Each capability a limit is read by (`read_by`), and each cargo feature whose code alone
     reads one (`read_by_feature`), is a feature of the crate the limit snapshots are generated
     into (wz-session-core): the limit's generated `READ_FROM_SNAPSHOT` reads that feature there,
     and a crate without it would read the limit in no build.
 11. Each capability a policy turns on (`capability`) has the feature `carries-<capability>` in
     wz-session-core, and the capability's feature of each ABI crate (pico, c) that has it forwards
     it: the policy's generated domain reads it, and allows upstream's value alone without it. So
     does the feature of the same name of each engine crate (`CARRIER_ENGINES`), whose own tests
     of the value could otherwise never select it and would pass on nothing. The core ABI's
     capability features name the capability alone, as its engine runs most of them one way, but
     one forwards it where the core's original runs the policy at a value other than upstream's:
     a build of that original's preset states that value, and its build would refuse it.
 12. The capability features of an ABI crate that forward `wz-session-core/policy-selection` are
     `POLICY_SELECTION_CAPS`, which the Kconfig reads as `WZ_POLICY_RUN_TIME_SELECTION`.
 13. Each original that gives a policy its own value has the feature `original-<original>` in
     wz-session-core, and the crate that stands in for it (`ORIGINAL_STAND_INS`, the one whose
     `STANDS_IN_FOR` names it) turns that feature on on its own dependency on the session core.
 14. No crate the build compiles for the host (a procedural macro, a build script's dependency)
     reaches wz-session-core: the policies and limits it reads from the build's environment reach
     that compilation too, without the image's capabilities, and a carried statement is refused
     there (`host_reach_findings`).
 15. Every tracked manifest that depends on wz-capi-c builds it with an engine (`c_engines`, read
     from the library's own refusal of a build without one): the dependency's line and what the
     package's default, or the feature that turns an optional dependency on, names for it
     (`c_engine_consumer_findings`). A build on its own is judged, as a lane builds it.

## Domains

A policy's domain is the set of its values a stage after the build may select. The build states
it as one `WZ_POLICY_<NAME>_ALLOWS_<VALUE>` per value (`off` leaves the value out, `on` allows
it), from Kconfig through one `default y` bool per value whose prompt hides while the value is the
chosen default, so the default is always allowed. A value the build does not state is allowed on
a target with an operating system in a build where a stage after it selects a policy (a door,
a document; `wz-session-core`'s `policy-selection` feature), and otherwise only when it is the
default: a value no stage can select is code no session reaches. The one exception is the own
value of the original a build serves (`original-<original>`): its domain keeps it beside the
default unless the build states the policy or that value's allowance, so the ABI's sessions open
at it in a build that keeps only its defaults (`Domain::keeping`). The value `package` of a policy
(`PACKAGE_VALUE`) follows the opposite rule: no unset name allows it, whatever the target and
whatever `WZ_POLICY_DOMAINS` states (`Domain::only_if_asked`), its Kconfig bool is off by default,
and a build that allows it and links no package's crate that states the policy's `package_item`
does not compile.
`WZ_POLICY_DOMAINS` (`full` or `defaults`) forces either rule, and `--resolve-env` states `on`
for an allowance a fragment assigns so that a configuration means the same on both. The generated
module refuses, in a constant, a build whose domain leaves out its default, and so does
`--resolve-env`.

Usage:
    wz_config.py --check | --selftest | --write | --check-presets
    wz_config.py --emit kconfig-root | kconfig-capabilities | kconfig-limits | rust-limits
                         | rust-limit-bindings | kconfig-policies | rust-policies
                         | config-schema | rust-feature-bits
    wz_config.py --resolve-features pico|c|core PRESET...
    wz_config.py --resolve-env PRESET...
    wz_config.py --original-env zenoh-pico|zenoh-c|zenoh
    wz_config.py --resolve-build pico|c|core [PRESET...]
    wz_config.py --conformance-statement pico [--engine coop] CONFIG
    wz_config.py --conformance-statement c HEADER
    wz_config.py --resolve-conformance-statement pico|c|core PRESET...
    wz_config.py --original-conformance-statement zenoh-pico|zenoh-c|zenoh
    wz_config.py --pico-config-h [--engine coop] FEATURES
    wz_config.py --pico-arm-options ARM
        the CMake options of a header arm of zenoh-pico (scripts/lib/pico_header_arms.toml),
        one `-D<NAME>=<value>` a line: what scripts/build-zenoh-pico-cli.sh configures it with
    wz_config.py --pico-arm-features ARM HEADER
        the features of wz's pico C library (wz-capi-pico-lib) of the arm, read from the
        config.h HEADER its CMake wrote: the list its row of lane_forms_derived.toml must say
    wz_config.py --print-preset-features coop [FEATURES]
    wz_config.py --build-cargo-args coop [FEATURES]
    wz_config.py --features pico|c|core CONFIG
        CONFIG is a Kconfig `.config` (CONFIG_WZ_CAP_X=y) or a pico header of
        `#define Z_FEATURE_X 0|1` and `#define ZEXT_FEATURE_X 0|1` lines; a capability the
        file does not mention is OFF.
"""

from __future__ import annotations

import functools
import hashlib
import importlib
import importlib.util
import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import textwrap
from collections.abc import Callable
from typing import NamedTuple

# The siblings this module imports where it needs them.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

ROOT = pathlib.Path(__file__).resolve().parents[2]
DECL =ROOT / "deploy" / "wz-config.toml"
KCONFIG_ROOT = ROOT / "deploy" / "Kconfig"
KCONFIG_AXES = ROOT / "deploy" / "Kconfig.axes"
KCONFIG_CAPS = ROOT / "deploy" / "Kconfig.capabilities"
CONFIGS = ROOT / "configs"
PROFILES = CONFIGS / "profiles"
# The Kconfig string by which a configuration names the file of the session profiles its build
# declares (`[[profile]]` rows, crates/wz-session-core/src/profile_table.rs): a path from the
# repository's root, or an absolute one, and empty where the build declares none. `resolved_build`
# hands it to the session core's build as the variable of the same name, which reads a relative
# path from the crate's own directory (`SESSION_PROFILES_CRATE`).
SESSION_PROFILES_SYMBOL = "WZ_SESSION_PROFILES_FILE"
SESSION_PROFILES_CRATE = pathlib.PurePosixPath("crates", "wz-session-core")
# The Kconfig string that names the crate a package hands the build in the place of the slot
# (docs/design/package-extension-points.md, section 2): a directory holding a Cargo.toml, from the
# repository's root or absolute. `resolved_build` turns it into the cargo patch of the slot.
PACKAGE_SLOT_SYMBOL = "WZ_PACKAGE_SLOT"
PACKAGE_SLOT_CRATE = "wz-package-slot"
# The value of a policy that hands its answer to the package's crate a build links, and the key of
# the policy's row that names the item of the package face the answer is (section 3 there).
PACKAGE_VALUE = "package"
PACKAGE_ITEM_KEY = "package_item"
PACKAGE_ITEM_RE = re.compile(r"[A-Z][A-Z0-9]*(_[A-Z0-9]+)*")
# The build fleet's declaration of the tools a machine holds, and the entry of the pinned
# kconfiglib there (`kconfig_tool_prefix`).
BX_TOML = ROOT / "bx.toml"
KCONFIG_TOOL = "kconfiglib"
# The same pin for the repository's hooks, whose PATH a tool named for them heads: an entry whose
# directory there holds no interpreter (scripts/provision-kconfiglib-hooks.sh).
KCONFIG_HOOK_TOOL = "kconfiglib-hooks"
# A job that provisions kconfiglib arms this; where it is set, an absent interpreter is a FAIL
# in every command that needs one, never a SKIP.
KCONFIG_REQUIRED = os.environ.get("WZ_KCONFIG_REQUIRE") == "1"
# The ABI a preset's `# base:` original is built through.
BASE_ABI = {"zenoh-pico": "pico", "zenoh-c": "c", "zenoh": "core"}
KCONFIG_LIMITS = ROOT / "deploy" / "Kconfig.limits"
RUST_LIMITS = ROOT / "crates" / "wz-session-core" / "src" / "caps_generated.rs"
KCONFIG_POLICIES = ROOT / "deploy" / "Kconfig.policies"
RUST_POLICIES = ROOT / "crates" / "wz-session-core" / "src" / "policy_generated.rs"
RUST_LIMIT_BINDINGS = ROOT / "crates" / "wz-session-core" / "src" / "caps_binding_generated.rs"
# The crates below the session core that size storage of their own by a limit (`crate` of a
# `[[limit]]`), each reading it from a module generated into it, as the session core reads every
# limit from `RUST_LIMITS`: the module. No zenoh preset's build reaches such a crate, so its
# limits state no zenoh preset.
LIMIT_CRATES = {
    "wz-quic": ROOT / "crates" / "wz-quic" / "src" / "limits_generated.rs",
}
# The limits a stage after the build may decide, as types and snapshots (`crate::limits`).
RUST_LIMIT_SNAPSHOTS = ROOT / "crates" / "wz-session-core" / "src" / "limits_generated.rs"
# The manifest of the crate the limit snapshots are generated into, where the generated
# `READ_FROM_SNAPSHOT` of a limit read by a capability (`read_by`) reads that capability's feature.
LIMIT_SNAPSHOTS_MANIFEST = RUST_LIMIT_SNAPSHOTS.parents[1] / "Cargo.toml"
# The hand-written types the generated policy and limit rows name (`Domain`, `Bound`, the words
# of where a value is bound); `--check` holds the variants of its enums to the declaration's words.
POLICY_BINDING_RS = ROOT / "crates" / "wz-session-core" / "src" / "policy_binding.rs"
# The hand-written rule an unstated allowance follows in the build, which `policy_defaults_only`
# here mirrors and the selftest holds it to.
POLICY_RS = ROOT / "crates" / "wz-session-core" / "src" / "policy.rs"
# The JSON Schema of the run-time document: what a stage after the build may decide.
CONFIG_SCHEMA = ROOT / "deploy" / "wz-config.schema.json"
RUST_FEATURE_BITS = ROOT / "crates" / "wz-session-core" / "src" / "feature_bits_generated.rs"
# What a build script reads to state its build (decision C15): the questions of a conformance
# statement and where each answer is found, for `wz-conformance-build`.
RUST_CONFORMANCE_ITEMS = ROOT / "crates" / "wz-conformance-build" / "src" / "items_generated.rs"
CAPS_RS =ROOT / "crates" / "wz-session-core" / "src" / "caps.rs"
# The configuration-aware derivation's own spelling of the vocabulary and of `[os] always`
# (docs/target-build-contract.md T9), held to this declaration by `--check`.
OPEN_FACILITIES_RS = ROOT / "crates" / "wz-session-core" / "src" / "facilities.rs"
MANIFESTS = {
    "core": ROOT / "crates" / "wz-capi-core" / "Cargo.toml",
    "pico": ROOT / "crates" / "wz-capi-pico" / "Cargo.toml",
    "c": ROOT / "crates" / "wz-capi-c" / "Cargo.toml",
}
# The pico crate's root, whose `compile_error!`s are the crate's own refusals of a feature list: a
# build on either engine that one of them refuses is refused here by name (`crate_refused`),
# read from the source rather than listed twice.
PICO_LIB_RS = ROOT / "crates" / "wz-capi-pico" / "src" / "lib.rs"
# The engine crates whose features of a capability's name carry that capability's code, which the
# ABI crates' capabilities forward: each forwards the capability's carrier feature as well, so a
# build of the engine alone, its own tests among them, admits the value its code runs.
CARRIER_ENGINES = {"coop": ROOT / "crates" / "wz-capi-coop" / "Cargo.toml"}
ABIS = ("core", "pico", "c")
SCHEMA_VERSION = 1
# rustfmt's default `max_width`; the crates carry no rustfmt.toml.
RUST_MAX_WIDTH = 100
# rustfmt's default `fn_call_width`: a call whose arguments are wider goes one argument a line.
RUST_FN_CALL_WIDTH = 60
# rustfmt's `chain_width`: the widest chain of calls it keeps on one line.
RUST_CHAIN_WIDTH = 60
# rustfmt's default `array_width`: an array literal whose items are wider goes one item a line.
RUST_ARRAY_WIDTH = 60
# rustfmt's default `struct_lit_width`: a struct literal whose body is longer goes one field a line.
RUST_STRUCT_LIT_WIDTH = 18

SPDX = (
    "SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR "
    "LicenseRef-watching-zenoh-Commercial"
)
COPYRIGHT = "SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael"


# ---------------------------------------------------------------------------------------------
# the reader
# ---------------------------------------------------------------------------------------------


# A key of a table header as the reader takes it: bare, or quoted with no escape in it.
TOML_HEADER_KEY = r"[A-Za-z0-9_-]+|'[^'\n]*'|\"[^\"\\\n]*\""


def _header_key(written: str) -> str:
    """The key a header names: a quoted one without its quotes."""
    return written[1:-1] if written[:1] in ("'", '"') else written


_INLINE_KEY = re.compile(r"\s*([A-Za-z0-9_-]+)\s*=\s*")
_INLINE_STRING = re.compile(r'"(?:[^"\\\n]|\\.)*"')
_INLINE_INTEGER = re.compile(r"-?[0-9]+(?![0-9A-Za-z_.:+-])")
_INLINE_BOOLEAN = re.compile(r"(?:true|false)(?![A-Za-z0-9_-])")


def _inline_value(text: str, at: int, number: int) -> tuple[object, int]:
    """The value of `text` that starts at `at` past any blank, of the shapes an inline table holds
    (`read_decl_toml`), and where it ends: a basic string, an integer, a boolean, an inline table
    of bare keys, each once, to such values, or an array of such values, the last comma there or
    not."""
    at = len(text) - len(text[at:].lstrip())
    if text.startswith("{", at):
        table: dict = {}
        at = len(text) - len(text[at + 1:].lstrip())
        if text.startswith("}", at):
            return table, at + 1
        while True:
            key = _INLINE_KEY.match(text, at)
            if key is None:
                raise ValueError(f"line {number}: an inline table's key is bare: {text[at:]!r}")
            if key.group(1) in table:
                raise ValueError(f"line {number}: key `{key.group(1)}` of an inline table is set twice")
            table[key.group(1)], at = _inline_value(text, key.end(), number)
            at = len(text) - len(text[at:].lstrip())
            if text.startswith(",", at):
                at += 1
                continue
            if text.startswith("}", at):
                return table, at + 1
            raise ValueError(f"line {number}: an inline table's entries are parted by commas and it "
                             f"closes on its line: {text[at:]!r}")
    if text.startswith("[", at):
        items: list = []
        at += 1
        while True:
            at = len(text) - len(text[at:].lstrip())
            if text.startswith("]", at):
                return items, at + 1
            item, at = _inline_value(text, at, number)
            items.append(item)
            at = len(text) - len(text[at:].lstrip())
            if text.startswith(",", at):
                at += 1
            elif not text.startswith("]", at):
                raise ValueError(f"line {number}: an array's elements are parted by commas and it "
                                 f"closes on its line: {text[at:]!r}")
    for shape, read in ((_INLINE_STRING, json.loads), (_INLINE_INTEGER, int),
                        (_INLINE_BOOLEAN, lambda word: word == "true")):
        found = shape.match(text, at)
        if found:
            return read(found.group(0)), found.end()
    raise ValueError(f"line {number}: not a string, an integer, a boolean, an inline table or an "
                     f"array: {text[at:]!r}")


def _inline_line(rest: str, number: int) -> object:
    """The value `rest`, the whole of what follows a key's `=` on line `number`: an inline table
    or an array of inline tables (`_inline_value`), nothing after it."""
    value, end = _inline_value(rest, 0, number)
    if rest[end:].strip():
        raise ValueError(f"line {number}: something follows an inline value: {rest[end:].strip()!r}")
    return value


def read_decl_toml(text: str) -> dict:
    """The declaration file's TOML, read without `tomllib`.

    `tomllib` is stdlib from python 3.11 and the hosted floor is 3.10, so importing it died in
    Layer C0 on the first hosted run of the reader this one grew from. The declaration uses one
    small shape and this reads exactly that: `[table]` and `[[array of tables]]` headers, and
    `[array.table]`, a table of the last element of an array of tables opened before it (a
    profile's `[profile.policies]`), or of a table, which it defines when nothing has, as TOML
    does (a cargo configuration's `[target.<triple>]`), and so on for a header of more keys, each
    key before the last a table it defines when nothing has (a cargo configuration's
    `[profile.<name>.package.<crate>]`); a header's key bare, or quoted with no
    escape in it (`[target.'cfg(unix)']`), the quotes not part of it; `key = value` on ONE
    line, the value a string, an integer, a boolean, an array of strings or a non-empty array of
    integers (a limit's `range`), or an inline table of bare keys, each once, to strings, integers,
    booleans, inline tables and arrays of them (a policy's `wire_codes`), or an array of such tables
    (an action's `sources` in bx.toml), each on its line; an
    array of strings that runs over lines, its strings parted by commas, as many to a line as the lines
    hold, the last comma there or not, whether its first string is on the line of its `[` or after it
    (a Cargo.lock's `dependencies`, which `derived_merge.py` reads with this, or bx.toml's
    `[land.merge.<name>] paths`, which `merge_keeps_parents_gate.py` reads); a `'''`
    literal string whose lines run to the closing `'''` (the newline right after the opening
    delimiter is not part of it, as TOML says), or one closed on the line it opens (`'''text'''`,
    with no `'''` inside); a one-line literal string `'...'` with no `'` in it (a regular
    expression of bx.toml, `kconfig_tool_prefix`); `#` comments on lines of their own. Anything else is refused by line
    number rather than skipped, so the file cannot grow a shape this reader silently drops.
    `--selftest` holds it to `tomllib` wherever the interpreter has one.

    It is the repository's one reader of TOML for a script that runs on the floor interpreter:
    a ledger round's descriptor (`round_descriptor.py`) and the cargo configuration files a size
    case names (`capability_cost_gate.read_config_tables`) are read with it too.
    """
    root: dict = {}
    table = root
    lines = text.splitlines()
    number = 0
    while number < len(lines):
        raw = lines[number]
        number += 1
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        header = re.fullmatch(rf"\[\[({TOML_HEADER_KEY})\]\]|\[({TOML_HEADER_KEY})\]", line)
        if header:
            if header.group(1) is not None:
                name = _header_key(header.group(1))
                tables = root.setdefault(name, [])
                if not isinstance(tables, list):
                    raise ValueError(f"line {number}: `[[{name}]]` names a key set before it as "
                                     "no array of tables")
                table = {}
                tables.append(table)
            else:
                name = _header_key(header.group(2))
                table = root.setdefault(name, {})
                if not isinstance(table, dict):
                    raise ValueError(f"line {number}: `[{name}]` names a key set before it as "
                                     "no table")
            continue
        sub = re.fullmatch(rf"\[((?:{TOML_HEADER_KEY})(?:\.(?:{TOML_HEADER_KEY}))+)\]", line)
        if sub:
            keys = [_header_key(key) for key in re.findall(TOML_HEADER_KEY, sub.group(1))]
            owner = root
            for depth, key in enumerate(keys[:-1]):
                node = owner.setdefault(key, {})
                if isinstance(node, list):
                    node = node[-1] if node else None
                if not isinstance(node, dict):
                    raise ValueError(f"line {number}: `[{'.'.join(keys)}]` names a value at "
                                     f"`{'.'.join(keys[:depth + 1])}`, not a table or an array of tables")
                owner = node
            child = keys[-1]
            if child in owner:
                raise ValueError(f"line {number}: `{child}` of `{'.'.join(keys[:-1])}` is set twice")
            table = owner[child] = {}
            continue
        pair = re.fullmatch(r"([A-Za-z0-9_-]+)\s*=\s*(.+)", line)
        if not pair:
            raise ValueError(f"line {number}: not a shape this reader knows: {line!r}")
        key, rest = pair.group(1), pair.group(2)
        if rest == "'''":
            start = number
            body: list[str] = []
            while number < len(lines) and lines[number] != "'''":
                body.append(lines[number])
                number += 1
            if number == len(lines):
                raise ValueError(f"line {start}: a ''' string is never closed")
            number += 1
            value: object = "\n".join(body) + "\n"
        elif re.fullmatch(r"'''(?:(?!''').)*'''", rest):
            value = rest[3:-3]
        elif rest.startswith("'''"):
            raise ValueError(f"line {number}: a ''' string opens a line of its own")
        elif re.fullmatch(r"'[^'\n]*'", rest):
            value = rest[1:-1]
        elif rest.startswith("{") or re.match(r"\[\s*\{", rest):
            # An inline table on one line (a policy's `wire_codes`), or an array of them (bx.toml's
            # `sources` of an action).
            value = _inline_line(rest, number)
        else:
            try:
                value = json.loads(rest)
            except ValueError:
                if not rest.startswith("["):
                    raise ValueError(
                        f"line {number}: value is not a one-line string, integer, boolean or array"
                    ) from None
                value, number = _string_array_lines(lines, number, rest[1:])
            # `true` and `false` are spelled alike in TOML and JSON; a bool is an int to Python, so it
            # is named first and on purpose.
            if not (
                isinstance(value, (bool, str, int))
                or (isinstance(value, list) and all(isinstance(x, str) for x in value))
                or (isinstance(value, list) and value
                    and all(isinstance(x, int) and not isinstance(x, bool) for x in value))
            ):
                raise ValueError(f"line {number}: value is not a string, integer, boolean, string "
                                 "array or integer array")
        if key in table:
            raise ValueError(f"line {number}: key `{key}` is set twice")
        table[key] = value
    return root


_ARRAY_STRING = re.compile(r'\s*("(?:[^"\\\n]|\\.)*")\s*(,?)')


def _string_array_lines(lines: list[str], opened: int, first: str) -> tuple[list[str], int]:
    """The strings of the array whose `[` opens on line `opened` (1-based), `first` being what
    follows the `[` there, and the line of the `]` that closes it: strings parted by commas, as
    many to a line as the lines hold, the last comma there or not."""
    items: list[str] = []
    parted = True
    for number in range(opened, len(lines) + 1):
        text = (first if number == opened else lines[number - 1]).strip()
        at = 0
        while at < len(text):
            if text[at] == "]":
                if text[at + 1:].strip():
                    raise ValueError(f"line {number}: something follows the `]` that closes an array: "
                                     f"{text[at + 1:].strip()!r}")
                return items, number
            m = _ARRAY_STRING.match(text, at)
            if m is None:
                raise ValueError(f"line {number}: an element of an array that runs over lines is a "
                                 f"string: {text[at:]!r}")
            if not parted:
                raise ValueError(f"line {number}: no comma parts this element from the one before it")
            item = json.loads(m.group(1))
            if not isinstance(item, str):
                raise ValueError(f"line {number}: an element of an array that runs over lines is a string")
            items.append(item)
            parted = m.group(2) == ","
            at = m.end()
            while at < len(text) and text[at].isspace():
                at += 1
    raise ValueError(f"line {opened}: an array that runs over lines is never closed")


class DeclarationRefused(ValueError):
    """A declaration this reader's rules refuse, the findings in its words: what the declaration
    says, not a fault of the reader, so a reader of many commits can tell the two apart."""


#: Set in a process that reads a declaration another reader judges (an older commit's, judged by
#: that commit's own reader): `load_decl` reads it as it stands there, in every call of this process
#: and of what it starts, the ones the code it calls makes included.
UNJUDGED_ENV = "WZ_DECL_JUDGED_ELSEWHERE"


def load_decl(path: pathlib.Path = DECL, *, validate: bool | None = None) -> dict:
    """The declaration at `path`, validated (`decl_of`), or with `validate` false read as it
    stands (`decl_shape`); `validate` None validates unless `UNJUDGED_ENV` is set."""
    data = read_decl_toml(path.read_text(encoding="utf-8"))
    if validate is None:
        validate = not os.environ.get(UNJUDGED_ENV)
    return decl_of(data) if validate else decl_shape(data)


def decl_of(data: dict, sources: dict[str, str] | None = None) -> dict:
    """A read declaration, validated, in the shape the derivations take; `sources` as
    `validate_decl` takes them. One the rules refuse is `DeclarationRefused`."""
    problems = validate_decl(data, sources)
    if problems:
        raise DeclarationRefused("; ".join(problems))
    return decl_shape(data)


def decl_shape(data: dict) -> dict:
    """A read declaration in the shape the derivations take, not judged by this reader's rules: a
    reader of an older commit's declaration reads it so, and leaves whether it holds to that
    commit's own reader. A key a rule added since requires is read as absent, which is what the
    declaration meant before the rule: a section it lacks declares none, and a policy with no
    `original_default` runs its `default` in every original."""
    caps = {c["id"]: c for c in data["capability"]}
    os_ = data.get("os", {})
    return {
        "catalog_version": data["catalog_version"],
        "base": data["base"],
        "caps": caps,
        "order": [c["id"] for c in data["capability"]],
        "limits": list(data["limit"]),
        "policies": list(data.get("policy", [])),
        "profiles": list(data.get("profile", [])),
        "facts": list(data.get("protocol_fact", [])),
        "policy_images": list(data.get("policy_image", [])),
        "images": [i["id"] for i in data.get("image", [])],
        "image_dirs": {i["id"]: i["dir"] for i in data.get("image", [])},
        "axes": list(data.get("axis", [])),
        "options": list(data.get("axis_option", [])),
        "rules": list(data.get("cargo_rule", [])),
        "switches": list(data.get("upstream_switch", [])),
        "os_base": list(os_.get("base", [])),
        "os_always": list(os_.get("always", [])),
        "platforms": list(data.get("platform", [])),
        "artifacts": list(data.get("artifact", [])),
        "roles": list(data.get("role", [])),
        "assessed_packages": list(data.get("assessed_package", [])),
        "package_features": list(data.get("package_feature", [])),
        "parity": list(data.get("parity", [])),
    }


def validate_decl(data: dict, sources: dict[str, str] | None = None) -> list[str]:
    """What is wrong with a read declaration. `sources`: the lib.rs of each ABI crate, by ABI, the
    code a capability that rides on others is held to (`rider_findings`); None reads the tree's."""
    out: list[str] = []
    if data.get("schema_version") != SCHEMA_VERSION:
        out.append(f"schema_version is {data.get('schema_version')!r}, this reader is {SCHEMA_VERSION}")
    if not isinstance(data.get("catalog_version"), int):
        out.append("catalog_version is not an integer")
    for kind in ("base", "capability", "limit", "os", "platform", "artifact", "role", "assessed_package",
                 "package_feature", "parity"):
        if kind not in data:
            out.append(f"the declaration has no `{kind}`")
    if out:
        return out
    out += validate_os(data)
    out += validate_assessed_packages(data)
    out += validate_package_features(data)
    out += validate_parity(data)
    out += validate_caps(data, sources)
    out += upstream_default_findings(data)
    out += validate_platforms(data)
    out += validate_artifacts(data)
    out += validate_limits(data["limit"])
    policy_problems = validate_policies(data.get("policy", []), data["catalog_version"])
    out += policy_problems
    out += validate_profiles(data.get("profile", []), data.get("policy", []))
    out += validate_facts(data.get("protocol_fact", []))
    out += validate_images(data)
    out += validate_policy_images(data)
    carrier_problems = validate_policy_capabilities(data)
    out += carrier_problems
    if not policy_problems and not carrier_problems:
        out += kconfig_policy_findings(data)
    out += validate_switches(data)
    out += validate_limit_presets(data)
    out += validate_limit_zenoh_presets(data)
    out += validate_limit_no_os(data)
    out += validate_limit_crates(data)
    out += validate_limit_derivations(data)
    out += validate_limit_default_from(data)
    out += validate_limit_openings(data)
    out += validate_limit_layers(data)
    out += validate_open_counts(data)
    out += validate_limit_readers(data)
    symbols = [c["kconfig"] for c in data["capability"]] + [l["kconfig"] for l in data["limit"]]
    for pol in data.get("policy", []):
        symbols += policy_symbols(pol)
    if any("capability" in pol for pol in data.get("policy", [])):
        symbols.append(POLICY_RUN_TIME_SELECTION)
    symbols += [a["kconfig"] for a in data.get("axis", [])]
    symbols += [o["kconfig"] for o in data.get("axis_option", [])]
    if len(symbols) != len(set(symbols)):
        out.append("a Kconfig symbol is declared twice")
    return out


IMAGE_KEYS = {"id", "dir"}
AXIS_KEYS = {"id", "image", "kconfig", "prompt", "default", "help"}
OPTION_KEYS = {"id", "axis", "kconfig", "prompt", "requires", "implies", "upstream_on", "features",
               "help"}
RULE_KEYS = {"image", "when", "features", "defaults"}


def is_global(axis: dict) -> bool:
    """An axis no one image owns (`family`, `role` ...): it has no `image` and lives in the host
    tree's deploy/Kconfig.axes, which an image's tree may source as well."""
    return "image" not in axis


def validate_images(data: dict) -> list[str]:
    """The images, the axes, the axes' options and the cargo rules hold together.

    A rule may only name the options of its own image's axes and of the global axes: what it adds
    to a crate's build is then decided by choices this file declares, never by a symbol of the
    image's own Kconfig. An option's `implies` names capabilities it selects, and only a global
    axis's option may have one: an image's own axes are in a tree that carries no capability
    symbols, while a tree that sources the global axes sources the capabilities with them (held
    by `--check`).
    """
    out: list[str] = []
    sections = (("image", IMAGE_KEYS), ("axis", AXIS_KEYS), ("axis_option", OPTION_KEYS),
                ("cargo_rule", RULE_KEYS))
    for kind, keys in sections:
        for entry in data.get(kind, []):
            unknown = set(entry) - keys
            if unknown:
                out.append(f"a {kind} has keys this reader does not know: {sorted(unknown)}")
    images = [i.get("id") for i in data.get("image", [])]
    if len(images) != len(set(images)):
        out.append("an image id is declared twice")
    axes = {}
    for axis in data.get("axis", []):
        if not is_global(axis) and axis.get("image") not in images:
            out.append(f"axis {axis.get('id')!r} names image {axis.get('image')!r}, which is not declared")
        if axis.get("id") in axes:
            out.append(f"axis {axis.get('id')!r} is declared twice")
        axes[axis.get("id")] = axis
    options: dict[str, list[dict]] = {a: [] for a in axes}
    for option in data.get("axis_option", []):
        if option.get("axis") not in axes:
            out.append(f"option {option.get('id')!r} names axis {option.get('axis')!r}, which is not declared")
            continue
        options[option["axis"]].append(option)
        # `features`: the cargo features a build that chooses the option names: on the engine axis
        # in the place of its ABI base's engine feature (`engine_features`), on any other global
        # axis beside its list (`axis_option_features`).
        named = option.get("features")
        if named is not None and (not isinstance(named, list)
                                  or not all(isinstance(f, str) and f for f in named)):
            out.append(f"option {option.get('id')!r}: `features` is not an array of feature names")
        if named is not None and not is_global(axes[option["axis"]]):
            out.append(f"option {option.get('id')!r} of the image axis {option['axis']!r} names "
                       f"features; only a global axis's option can")
        implied = option.get("implies")
        if implied is None:
            continue
        if not isinstance(implied, list):
            out.append(f"option {option.get('id')!r}: `implies` is not an array of capability ids")
            continue
        if not is_global(axes[option["axis"]]):
            out.append(f"option {option.get('id')!r} of the image axis {option['axis']!r} implies "
                       f"capabilities; only a global axis's option can")
        caps = {c.get("id") for c in data.get("capability", [])}
        for cid in implied:
            if cid not in caps:
                out.append(f"option {option.get('id')!r} implies `{cid}`, which is no capability")
    for aid, axis in axes.items():
        # An option's `upstream_on` names the originals whose own default build is that choice.
        # Only a global axis has them (an image is no original), and an axis that states it for
        # one original states it for every one, once.
        named = [(o["id"], f) for o in options[aid] for f in o.get("upstream_on", [])]
        if named and not is_global(axis):
            out.append(f"axis {aid!r} is an image's; only a global axis's options name originals")
        if named:
            stated = sorted(f for _, f in named)
            if stated != sorted(BASE_ABI):
                out.append(f"axis {aid!r} names the originals {stated}; each of "
                           f"{sorted(BASE_ABI)} is named by exactly one of its options")
        ids = [o["id"] for o in options[aid]]
        if len(ids) < 2:
            out.append(f"axis {aid!r} has {len(ids)} option(s); a choice needs two")
        if len(ids) != len(set(ids)):
            out.append(f"axis {aid!r} declares an option twice")
        if axis.get("default") not in ids:
            out.append(f"axis {aid!r} defaults to {axis.get('default')!r}, which is not one of its options")
    for rule in data.get("cargo_rule", []):
        image = rule.get("image")
        if image not in images:
            out.append(f"a cargo rule names image {image!r}, which is not declared")
            continue
        own = {o["kconfig"] for aid, axis in axes.items()
               if is_global(axis) or axis.get("image") == image for o in options[aid]}
        when = rule.get("when") or []
        if not when:
            out.append(f"a cargo rule of {image!r} names no option in `when`")
        for symbol in when:
            if symbol not in own:
                out.append(f"a cargo rule of {image!r} names {symbol}, which is no option of its "
                           f"axes or of a global axis")
        if not rule.get("features") and rule.get("defaults") != "off":
            out.append(f"a cargo rule of {image!r} when {when} adds nothing")
        if rule.get("defaults", "off") != "off":
            out.append(f"a cargo rule of {image!r} says defaults = {rule.get('defaults')!r}; only \"off\" is a value")
    return out


POLICY_IMAGE_KEYS = {"policy", "image", "requires"}
REQUIRES_RE = re.compile(r"(\s*(!|&&|\|\||\(|\)|[A-Z][A-Z0-9_]*))+\s*")
SYMBOL_RE = re.compile(r"[A-Z][A-Z0-9_]*")


def validate_policy_images(data: dict) -> list[str]:
    """Which policies an image reads (`[[policy_image]]`), and when.

    A policy is a field of the session policy of a build, and an image's build gives it a value
    only if the code that reads it is in the image and is run by it. That is a fact about the
    image, so the image names it: a policy no row names is not in the image's Kconfig tree, and a
    deployer who asks for it gets Zephyr's own refusal of an undefined symbol, where a symbol that
    changed nothing would be taken for a setting. `requires` is a Kconfig expression over the
    options of the image's axes and the global axes, as a cargo rule's `when` is, and holds the
    policy to the profiles that run its code.
    """
    out: list[str] = []
    rows = data.get("policy_image", [])
    for row in rows:
        unknown = set(row) - POLICY_IMAGE_KEYS
        if unknown:
            out.append(f"a policy_image has keys this reader does not know: {sorted(unknown)}")
    policies = {p.get("id") for p in data.get("policy", [])}
    images = {i.get("id") for i in data.get("image", [])}
    axes = {a.get("id"): a for a in data.get("axis", [])}
    seen: set[tuple] = set()
    for row in rows:
        policy, image = row.get("policy"), row.get("image")
        if policy not in policies:
            out.append(f"a policy_image names policy {policy!r}, which is not declared")
        if image not in images:
            out.append(f"a policy_image names image {image!r}, which is not declared")
            continue
        if (policy, image) in seen:
            out.append(f"policy {policy!r} is named twice for image {image!r}")
        seen.add((policy, image))
        requires = row.get("requires")
        if requires is None:
            continue
        if not isinstance(requires, str) or REQUIRES_RE.fullmatch(requires) is None:
            out.append(f"policy {policy!r} of {image!r}: `requires` is not a Kconfig expression "
                       f"over option symbols ({requires!r})")
            continue
        own = {o["kconfig"] for o in data.get("axis_option", [])
               if o.get("axis") in axes
               and ("image" not in axes[o["axis"]] or axes[o["axis"]].get("image") == image)}
        for symbol in SYMBOL_RE.findall(requires):
            if symbol not in own:
                out.append(f"policy {policy!r} of {image!r} requires {symbol}, which is no option "
                           f"of the image's axes or of a global axis")
    return out


def brought_by_problems(pid: str, pol: dict, data: dict) -> list[str]:
    """What keeps a policy's `brought_by` from naming the capabilities whose switch of zenoh-pico
    turns its behaviour on in every session: it is a list, of a carried policy, and each capability
    it names is declared, implies the policy's own capability (a build with it carries the code)
    and is the capability a `maps` switch of zenoh-pico is anchored to (the header states it)."""
    if "brought_by" not in pol:
        return []
    brought = pol["brought_by"]
    if not isinstance(brought, list) or not brought:
        return [f"policy `{pid}`: `brought_by` is a non-empty array of capabilities"]
    cid = pol.get("capability")
    if cid is None:
        return [f"policy `{pid}`: only a policy that turns on a capability's code is brought by another"]
    implies = {c.get("id"): c.get("implies", []) for c in data.get("capability", [])}
    switched = {str(row.get("anchor", "")).removeprefix(PICO_DROP_IN) for row in data.get("upstream_switch", [])
                if row.get("original") == "zenoh-pico" and row.get("class") == "maps"}
    out: list[str] = []
    for by in brought:
        if by not in implies:
            out.append(f"policy `{pid}`: `brought_by` names {by!r}, which is no declared capability")
            continue
        reach, todo = set(), [by]
        while todo:
            here = todo.pop()
            if here not in reach:
                reach.add(here)
                todo += implies.get(here, [])
        if cid not in reach:
            out.append(f"policy `{pid}`: {by!r} does not imply {cid!r}, so a build with it may lack "
                       "the code the policy turns on")
        if by not in switched:
            out.append(f"policy `{pid}`: {by!r} is anchored to no switch of zenoh-pico a header states")
    return out


def validate_policy_capabilities(data: dict) -> list[str]:
    """A policy that turns on the behaviour a capability's code carries (`capability`), and a
    policy whose value in an original's own build is not its `default` (`original_default`).

    A carried policy, a bool or a choice, has its first value (`off`, or a choice's first) as the
    value of a build without the code. One bool policy turns on one capability: it is the
    capability's switch, which a header or a build that selects nothing after it reads from the
    capability alone. Choices may share one, whose code is then the other values of each. It is
    read from the host tree, where its Kconfig depends on the capability's symbol; an image's own `Kconfig.policies` has no capability symbol, so an image
    does not name one (`[[policy_image]]`). An original's own value is one of the policy's values
    and not its `default`, which would state it twice; a carried policy is `on` in an original's
    own build only where the capability reaches that original's ABI, so its build can carry it.
    """
    out: list[str] = []
    caps = {c.get("id") for c in data.get("capability", [])}
    cap_abis = {c.get("id"): c.get("abis", []) for c in data.get("capability", [])}
    carried: dict[str, dict] = {}
    for pol in data.get("policy", []):
        pid = pol.get("id", "?")
        if "capability" in pol:
            cid = pol["capability"]
            if cid not in caps:
                out.append(f"policy `{pid}`: `capability` is {cid!r}, which names no declared "
                           "capability")
            first = carried.setdefault(cid, pol)
            if first is not pol and "bool" in (first.get("kind"), pol.get("kind")):
                out.append(f"policy `{pid}`: capability {cid!r} is turned on by policy "
                           f"`{first.get('id', '?')}` already, and only choices share one")
        own_problems = original_default_problems(pid, pol, cap_abis)
        out += own_problems
        if not own_problems and pol.get("kind") in POLICY_KINDS:
            out += note_original_value_problems(pid, pol)
        out += brought_by_problems(pid, pol, data)
    carrying = {pol.get("id") for pol in data.get("policy", []) if "capability" in pol}
    for row in data.get("policy_image", []):
        if row.get("policy") in carrying:
            out.append(f"policy {row['policy']!r} of {row.get('image')!r}: it turns on what a "
                       "capability carries, and an image's own Kconfig.policies has no capability "
                       "symbol to depend on")
    return out


def provider_findings(cap: dict, caps: dict) -> list[str]:
    """What is wrong with a capability's `provided_by`: the capabilities that bring what it names
    and turn it on, so it has no code of its own and is never on without one of them (Kconfig's
    `depends on`). Each is declared and implies it, and it is off by default, since only a provider
    turns it on."""
    cid, providers = cap["id"], cap["provided_by"]
    if (not isinstance(providers, list) or not providers
            or not all(isinstance(p, str) for p in providers) or len(set(providers)) != len(providers)):
        return [f"{cid}: provided_by is not a list of distinct capability ids"]
    out: list[str] = []
    for provider in providers:
        if provider not in caps:
            out.append(f"{cid} is provided by `{provider}`, which is not declared")
        elif cid not in caps[provider]["implies"]:
            out.append(f"{cid} is provided by `{provider}`, which does not imply it")
    if cap.get("default", "on") != "off":
        out.append(f"{cid} is on only through a provider, so it is off by default")
    return out


# The cfg a capability that rides on others (`rides_on_any`) gates its code under in an ABI crate's
# lib.rs: all(feature = "<it>", any(feature = "<host>", ...)), the hosts the declaration states.
RIDER_CFG_RE = re.compile(r'#\[cfg\(all\(\s*feature\s*=\s*"([a-z0-9-]+)"\s*,\s*any\(([^()]*)\)\s*,?\s*\)\)\]')
FEATURE_NAME_RE = re.compile(r'feature\s*=\s*"([a-z0-9-]+)"')


def abi_lib_sources(abis: list[str]) -> dict[str, str]:
    """The lib.rs of each ABI crate of `abis`, by ABI, as the tree holds it."""
    out = {}
    for abi in abis:
        lib = MANIFESTS[abi].parent / "src" / "lib.rs"
        if lib.is_file():
            out[abi] = lib.read_text(encoding="utf-8")
    return out


def rider_findings(cap: dict, caps: dict, sources: dict[str, str]) -> list[str]:
    """What is wrong with a capability's `rides_on_any`: the capabilities beside one of which its
    code is built, so alone it builds nothing (`proto-text`'s doors read a schema only for the
    instance keys' and the message payloads' doors). Each host is declared, is neither the
    capability nor one it implies (it rides on a host, never turns one on), and the hosts are, as a
    set, those of every cfg of the form all(feature = "<it>", any(...)) in the lib.rs of its ABI
    crates (`sources`, by ABI), of which there is at least one."""
    cid, hosts = cap["id"], cap["rides_on_any"]
    if (not isinstance(hosts, list) or not hosts
            or not all(isinstance(h, str) for h in hosts) or len(set(hosts)) != len(hosts)):
        return [f"{cid}: rides_on_any is not a list of distinct capability ids"]
    out: list[str] = []
    implied: set[str] = set()
    todo = list(cap["implies"])
    while todo:
        dep = todo.pop()
        if dep not in implied and dep in caps:
            implied.add(dep)
            todo += caps[dep]["implies"]
    for host in hosts:
        if host not in caps:
            out.append(f"{cid} rides on `{host}`, which is not declared")
        elif host == cid or host in implied:
            out.append(f"{cid} rides on `{host}`, which it is or turns on: a host is one it is built "
                       f"beside, never one it brings")
    gates = [(abi, set(FEATURE_NAME_RE.findall(m.group(2))))
             for abi in cap["abis"] for m in RIDER_CFG_RE.finditer(sources.get(abi, ""))
             if m.group(1) == cid]
    if not gates:
        out.append(f"{cid} rides on {', '.join(hosts)}, and no lib.rs of its ABI crates gates code "
                   f"under all(feature = \"{cid}\", any(...))")
    for abi, named in gates:
        if named != set(hosts):
            out.append(f"{cid}: the {abi} crate's lib.rs builds it beside {', '.join(sorted(named))}, "
                       f"and rides_on_any states {', '.join(hosts)}")
    return out


def validate_caps(data: dict, sources: dict[str, str] | None = None) -> list[str]:
    out: list[str] = []
    caps = {c["id"]: c for c in data["capability"]}
    ids = [c["id"] for c in data["capability"]]
    if len(ids) != len(set(ids)):
        out.append("a capability id is declared twice")
    bits = [c["observation_bit"] for c in data["capability"] if "observation_bit" in c]
    if len(bits) != len(set(bits)):
        out.append("two capabilities have the same observation_bit; a bit of the snapshot's features "
                   "word names one capability")
    for c in data["capability"]:
        for dep in c["implies"]:
            if dep not in caps:
                out.append(f"{c['id']} implies `{dep}`, which is not declared")
        for abi in c["abis"]:
            if abi not in ABIS:
                out.append(f"{c['id']} names the unknown ABI `{abi}`")
        if "core" not in c["abis"]:
            out.append(f"{c['id']} is not in core, and every capability is")
        if not c["kconfig"].startswith("WZ_CAP_"):
            out.append(f"{c['id']}: Kconfig symbol `{c['kconfig']}` is not WZ_CAP_*")
        if c.get("default", "on") not in ("on", "off"):
            out.append(f"{c['id']}: default is `{c['default']}`, which is neither on nor off")
        for abi in c.get("default_off_abis", []):
            if abi == "core" or abi not in c["abis"]:
                out.append(f"{c['id']}: default_off_abis names `{abi}`, which is not an ABI the "
                           "capability is exported by")
        if "provided_by" in c:
            out += provider_findings(c, caps)
        if "rides_on_any" in c:
            out += rider_findings(c, caps, abi_lib_sources(c["abis"]) if sources is None else sources)
        if c.get("default_off_abis") and c.get("default", "on") == "off":
            out.append(f"{c['id']}: default_off_abis is stated for a capability that is off by "
                       "default everywhere")
        if "observation_bit" in c:
            bit = c["observation_bit"]
            if isinstance(bit, bool) or not isinstance(bit, int) or not 0 <= bit <= 63:
                out.append(f"{c['id']}: observation_bit is `{bit}`, which is not a bit of a 64-bit word")
        if "pico_flag" in c:
            out.append(f"{c['id']} names a pico_flag; a capability's pico switches are the "
                       "zenoh-pico `maps` rows to it under the upstream switches")
        for flag in c.get("pico_flags_all", []):
            if not flag.startswith("Z_FEATURE_"):
                out.append(f"{c['id']}: pico switch `{flag}` is not Z_FEATURE_*")
        out += validate_upstream_defaults(c)
        out += validate_os_needs(c, set(data.get("os", {}).get("base", [])))
    # A dependency cycle would make the closure below loop.
    for start in caps:
        seen: set[str] = set()
        stack = [d for d in caps[start]["implies"] if d in caps]
        while stack:
            cur = stack.pop()
            if cur == start:
                out.append(f"{start} implies itself through a cycle")
                break
            if cur not in seen:
                seen.add(cur)
                stack.extend(d for d in caps[cur]["implies"] if d in caps)
    return out


# ─── The operating-system facilities and the platforms (docs/target-build-contract.md T3, T9) ───
#
# A FACILITY is something an artifact may ask of the operating system that not every one gives: a
# kind of socket, threads, a file system, a source of entropy. The vocabulary is closed, so a typo
# is a finding and a facility nobody declared cannot be required. A capability's `os_needs` is the
# set it MAY ask for: an upper bound, so a device that lacks one is told which capability to turn
# off; it does not say that a given configuration uses it (a TLS plane reads certificate files when
# its keys name files, and not when they hold the PEM inline). `[os] base` is what every host
# build asks for whatever its capabilities, and `[os] always` the part of it that every run asks
# for and cannot go on without. A platform's `os_provides` is what its operating system gives; a
# platform that does not state it is UNASSESSED, never read as "provides all".
#
# Each facility with what it means: what the artifact's process asks the operating system to let
# it do. A device provides a facility when an unprivileged process of the artifact may do it there,
# so a facility that needs a privilege includes that privilege.
OS_FACILITIES = {
    "threads": "start more threads of execution in the process (POSIX threads)",
    "sockets-tcp": "open TCP sockets, to dial and to listen",
    "sockets-udp": "open UDP sockets, to send and receive datagrams",
    "multicast": "join an IP multicast group on a UDP socket and send to the group",
    "raw-ethernet": "open a raw link-layer socket on an interface (Linux AF_PACKET), with the "
                    "privilege it needs (CAP_NET_RAW)",
    "unix-sockets": "open Unix domain stream sockets by a file system path",
    "filesystem": "read files by path, and write them for a plane that stores data",
    "entropy": "draw cryptographic random bytes from the operating system (getrandom, /dev/urandom)",
    "wall-clock": "read the calendar time (CLOCK_REALTIME, SystemTime), and the local time zone "
                  "when a local time is asked for (localtime); it is never set, and a wrong reading "
                  "makes certificate validity and timestamps wrong",
    "interface-list": "list the network interfaces and their addresses, or look one up by name or "
                      "index (getifaddrs, if_nametoindex, GetAdaptersAddresses)",
    "name-resolution": "resolve a host name to addresses through the operating system's resolver "
                       "(getaddrinfo): its files (/etc/hosts, nsswitch) and its DNS servers",
}
# What a built file's imports prove (docs/target-build-contract.md T9). A C-library function whose
# every call is a request for one facility is a witness of it in the file's bytes: a file that binds
# it by a relocation (`elf_facts.imported_symbols`) may ask for that facility, whatever the
# declaration says, so the entry refuses a bound that lacks it. A function that serves several
# facilities by its arguments (`socket`, `open`, `clock_gettime`, `setsockopt`) proves none and is
# not listed: it cannot refute a bound, and listing it would refute every bound.
FACILITY_IMPORTS = {
    "pthread_create": "threads",
    "getifaddrs": "interface-list",
    "if_nametoindex": "interface-list",
    "if_indextoname": "interface-list",
    "if_nameindex": "interface-list",
    "getrandom": "entropy",
    "getentropy": "entropy",
    "gettimeofday": "wall-clock",
    "localtime": "wall-clock",
    "localtime_r": "wall-clock",
    "tzset": "wall-clock",
    "mktime": "wall-clock",
    "getaddrinfo": "name-resolution",
    "getnameinfo": "name-resolution",
    "gethostbyname": "name-resolution",
    "gethostbyname_r": "name-resolution",
}
# The functions whose call is a request no facility names: a file that binds one is refused until
# the vocabulary has a word for it, since a consumer could not be told the device needs it.
UNNAMED_IMPORTS = {
    "fork": "starting a process", "vfork": "starting a process", "posix_spawn": "starting a process",
    "posix_spawnp": "starting a process", "execv": "starting a process", "execve": "starting a process",
    "execvp": "starting a process", "system": "starting a process", "popen": "starting a process",
}


def import_findings(imports: list[str], bound: list[str] | None) -> list[str]:
    """What a file's imports refute of its bound: each facility a definite import proves and the
    bound lacks, and each import no facility names. An UNKNOWN bound (`None`) is refuted only by
    the second."""
    out = [f"it imports {name}, a request no facility of the vocabulary names ({what})"
           for name, what in sorted(UNNAMED_IMPORTS.items()) if name in imports]
    if bound is not None:
        out += [f"it imports {name}, so it may ask for {facility}, which its bound lacks"
                for name, facility in sorted(FACILITY_IMPORTS.items())
                if name in imports and facility not in bound]
    return out


# The packages assessed for the facilities their code asks of the operating system
# (`[[assessed_package]]`), declared rather than written here so the set is data the entry and the
# facility oracle read alike. A package's `os_needs` is what its own code may ask for: whatever its
# features when `by_feature` is true, and then each feature of it a build enables has a
# `[[package_feature]]` row for what that feature adds; under any of its features when it is false,
# for a package whose features only forward to others. The core and the codecs take no facility of
# their own (they are `no_std`-capable and are handed time, entropy and a link), and a third-party
# crate's needs are those of the assessed package that pulls it, whose row names the crate.
ASSESSED_PACKAGE_KEYS = {"package", "by_feature", "os_needs", "help"}
PACKAGE_FEATURE_KEYS = {"package", "feature", "os_needs", "help"}
# What a consumer's placing path says it supports (`[[parity]]`), each held to what wz declares for it:
# the capabilities of the graph and the assessed runtime features. A need that names neither is a row
# that holds nothing; one that names a capability or feature wz no longer declares is a finding.
PARITY_KEYS = {"need", "capabilities", "runtime_features", "help"}
PLATFORM_KEYS = {
    "id", "triple", "os", "libc", "network_stack", "std", "toolchain_env_extra",
    "os_provides", "system_assumed", "loader", "bundle_from_sdk", "lane", "support", "sdk_kind", "libc_floor",
    "help",
}
# The two answers to "where does a NEEDED come from" (docs/target-build-contract.md T5). A SONAME in
# `system_assumed` is one every device of the platform's kind has, because a process cannot start
# without it (the C library, the loader, libm) or because the kind is defined by it (the network
# stack's library, which is why the two QNX stacks are two rows). A SONAME in `bundle_from_sdk` is
# one the SDK ships for applications to carry and a device has only when its image's integrator put
# it there: a C++ runtime, or any library a device of the kind was measured without. The entry copies
# such a file from the SDK into the package when an artifact needs it. A name is in at most one list,
# and a platform with no named SDK has nothing to bundle from.
SONAME_RE = re.compile(r"^[A-Za-z0-9_+.-]+\.so(\.[0-9]+)*$")
# The dynamic loader of a platform (`loader`), by the path its executables name as their interpreter
# (PT_INTERP) and the kernel starts: stated by the row and never read off a name's form, which is each
# system's own (`ld-linux-x86-64.so.2`, `linker64`, `ldqnx-64.so.2`). It is stated with
# `system_assumed`, what else a device of the kind has.
LOADER_RE = re.compile(r"^(/[A-Za-z0-9_+-][A-Za-z0-9_+.-]*)+$")
# What identifies the SDK a cross build used (docs/target-build-contract.md T2): the entry knows how
# to read each kind, and a platform that names one the entry cannot read is refused by the entry.
SDK_KINDS = ("android-ndk", "yocto", "qnx-sdp", "gcc-multilib")
PLATFORM_REQUIRED = {"id", "triple", "os", "libc", "std", "lane", "support", "help"}
# What is known of a build for the platform, in words a person reads (docs/target-build-contract.md
# T11). `lane` says the strongest lane that is green; `support` says why it is `none` when it is:
#   untried   no wz build for the platform has been attempted;
#   built     a build has succeeded (by hand or by the entry) and no lane has passed on it;
#   blocked   a build was attempted and does not succeed, for a reason the row's help names;
#   verified  a lane has passed, so `lane` is not `none`.
SUPPORTS = ("untried", "built", "blocked", "verified")
# The strongest lane that is green for the platform, as the catalogue states it
# (`docs/target-build-contract.md` T11): `none` until a lane exists and has passed.
LANES = ("none", "build", "run", "interop")
LIBCS = ("glibc", "bionic", "nto", "msvc")
# The oldest C library a device of the platform runs, in the words its C library is released in: a
# glibc release (`2.35`), and for bionic the API level of the oldest Android. A row that leaves it out
# does not know it, and nothing that needs a newer loader is built for it (`wz_package.py`,
# `packed_relocs_refusal`). A C library that is not listed here states no floor.
LIBC_FLOOR_RE = {"glibc": re.compile(r"^[0-9]+\.[0-9]+$"), "bionic": re.compile(r"^[0-9]+$")}
STD_KINDS = ("prebuilt", "build-std")
NETWORK_STACKS = ("io-sock", "io-pkt")
PLATFORM_ID_RE = re.compile(r"^[a-z0-9]+([-_][a-z0-9]+)*$")
TRIPLE_RE = re.compile(r"^[a-z0-9_]+(-[a-z0-9_.]+)+$")


def facility_findings(who: str, value: object, what: str) -> list[str]:
    """What is wrong with a list that must be facilities of the vocabulary, each once."""
    if not isinstance(value, list):
        return [f"{who}: {what} is not a list"]
    out = [f"{who}: {what} names `{f}`, which is not a facility ({', '.join(OS_FACILITIES)})"
           for f in value if f not in OS_FACILITIES]
    if len(value) != len(set(value)):
        out.append(f"{who}: {what} names a facility twice")
    return out


def validate_os(data: dict) -> list[str]:
    base = data["os"].get("base")
    out = facility_findings("[os]", base, "`base`")
    if isinstance(base, list) and not base:
        out.append("[os]: `base` is empty, and a host build always asks for threads, sockets and entropy")
    always = data["os"].get("always")
    if always is None:
        out.append("[os] has no `always` (the part of the base every run asks for; T9)")
    else:
        out += facility_findings("[os]", always, "`always`")
        if isinstance(always, list) and isinstance(base, list):
            out += [f"[os]: `always` names `{f}`, which is not in `base`" for f in always if f not in base]
    extra = set(data["os"]) - {"base", "always"}
    if extra:
        out.append(f"[os] has the unknown key(s) {', '.join(sorted(extra))}")
    return out


def validate_os_needs(cap: dict, base: set[str]) -> list[str]:
    needs = cap.get("os_needs")
    if needs is None:
        return [f"{cap['id']} has no os_needs (an empty list says it asks for nothing beyond the base)"]
    out = facility_findings(cap["id"], needs, "os_needs")
    if isinstance(needs, list):
        out += [f"{cap['id']}: os_needs names `{f}`, which is in the [os] base already"
                for f in needs if f in base]
    return out


def validate_platforms(data: dict) -> list[str]:
    out: list[str] = []
    base = set(data["os"].get("base", []))
    platforms = data["platform"]
    ids = [p.get("id") for p in platforms]
    triples = [p.get("triple") for p in platforms]
    if len(ids) != len(set(ids)):
        out.append("a platform id is declared twice")
    if len(triples) != len(set(triples)):
        out.append("two platforms name the same triple; a triple names one platform")
    for p in platforms:
        who = f"platform {p.get('id')!r}"
        for key in sorted(set(p) - PLATFORM_KEYS):
            out.append(f"{who} has the unknown key `{key}`")
        for key in sorted(PLATFORM_REQUIRED - set(p)):
            out.append(f"{who} has no `{key}`")
        if not isinstance(p.get("id"), str) or not PLATFORM_ID_RE.match(p.get("id", "")):
            out.append(f"{who}: the id is not lower-case words and digits joined by `-` or `_`")
        if not isinstance(p.get("triple"), str) or not TRIPLE_RE.match(p.get("triple", "")):
            out.append(f"{who}: `{p.get('triple')}` is not a target triple")
        if p.get("libc") not in LIBCS:
            out.append(f"{who}: libc is `{p.get('libc')}`, not one of {', '.join(LIBCS)}")
        if p.get("std") not in STD_KINDS:
            out.append(f"{who}: std is `{p.get('std')}`, not one of {', '.join(STD_KINDS)}")
        if p.get("lane") not in LANES:
            out.append(f"{who}: lane is `{p.get('lane')}`, not one of {', '.join(LANES)}")
        if "sdk_kind" in p and p["sdk_kind"] not in SDK_KINDS:
            out.append(f"{who}: sdk_kind is `{p['sdk_kind']}`, not one of {', '.join(SDK_KINDS)}")
        if "libc_floor" in p:
            floor_re = LIBC_FLOOR_RE.get(p.get("libc"))
            if floor_re is None:
                out.append(f"{who}: libc_floor is stated, and a {p.get('libc')} C library states no floor "
                           f"({', '.join(LIBC_FLOOR_RE)} do)")
            elif not isinstance(p["libc_floor"], str) or not floor_re.match(p["libc_floor"]):
                out.append(f"{who}: libc_floor `{p['libc_floor']}` is not a {p['libc']} release "
                           f"({'a release such as 2.35' if p['libc'] == 'glibc' else 'an API level such as 30'})")
        if p.get("support") not in SUPPORTS:
            out.append(f"{who}: support is `{p.get('support')}`, not one of {', '.join(SUPPORTS)}")
        elif (p.get("support") == "verified") != (p.get("lane") not in ("none", None)):
            out.append(f"{who}: support `{p['support']}` and lane `{p.get('lane')}` disagree: a platform is "
                       "`verified` exactly when a lane is green, and `none` says nothing passed")
        if p.get("os") == "nto":
            if p.get("network_stack") not in NETWORK_STACKS:
                out.append(f"{who}: a QNX platform names its network stack ({', '.join(NETWORK_STACKS)})")
        elif "network_stack" in p:
            out.append(f"{who}: only a QNX platform has a network stack")
        for key in ("toolchain_env_extra", "system_assumed"):
            if key in p and (not isinstance(p[key], list) or not p[key]
                             or not all(isinstance(x, str) and x for x in p[key])):
                out.append(f"{who}: `{key}` is not a non-empty list of names (leave it out when unassessed)")
        if "loader" in p and (not isinstance(p["loader"], str) or not LOADER_RE.match(p["loader"])):
            out.append(f"{who}: loader `{p['loader']}` is not the absolute path of a file")
        if ("loader" in p) != ("system_assumed" in p):
            out.append(f"{who}: `loader` and `system_assumed` are stated together: what a device of the kind "
                       "has to start a program, and to load what it needs")
        bundled = p.get("bundle_from_sdk")
        if isinstance(bundled, list) and bundled and all(isinstance(x, str) and x for x in bundled):
            for name in bundled:
                if not SONAME_RE.match(name):
                    out.append(f"{who}: bundle_from_sdk names `{name}`, which is not a full SONAME")
            if len(bundled) != len(set(bundled)):
                out.append(f"{who}: bundle_from_sdk names a library twice")
            if "system_assumed" not in p:
                out.append(f"{who}: bundle_from_sdk is stated and system_assumed is not: what a device may "
                           "lack is judged against what it is assumed to have")
            elif isinstance(p["system_assumed"], list):
                for name in sorted(set(bundled) & set(p["system_assumed"])):
                    out.append(f"{who}: `{name}` is both assumed on the device and bundled from the SDK")
            if "sdk_kind" not in p:
                out.append(f"{who}: bundle_from_sdk is stated and the platform names no sdk_kind to bundle from")
        elif "bundle_from_sdk" in p:
            out.append(f"{who}: `bundle_from_sdk` is not a non-empty list of names (leave it out when nothing "
                       "is bundled)")
        if "os_provides" in p:
            out += facility_findings(who, p["os_provides"], "os_provides")
            if isinstance(p["os_provides"], list):
                for lacking in sorted(base - set(p["os_provides"])):
                    out.append(f"{who} does not provide `{lacking}`, which every host build asks for")
    return out


# ─── The artifacts the entry packages, and the roles each provides (T8) ───────────────────────
#
# An ARTIFACT is a cargo package's one file: a library or an executable, with the stamp family it
# carries (`wz-abi-stamp`) and, for a library, the ABI whose capability graph resolves what the
# build asks of a device. A ROLE is what an artifact provides and how it is reached; it is present
# in a manifest only when its `needs_feature` is on in the build, and an executable's
# `traffic-driver` takes its role words from the facts note the build wrote (`facts_list`), so no
# table of them is kept here.
#
# An executable built from a NODE DECLARATION (`docs/target-build-contract.md` 5b) is an artifact
# whose `input` is `node`: its cargo package is not a member of the crates workspace (`manifest`
# names its own Cargo.toml, `bin` the binary), the declaration picks its features and constants, and
# its `os` lists the operating systems the port under it exists for. A platform outside that list is
# refused by name, with `os_note` as the reason, before anything is built.
# A library whose ABI crate is an rlib is made by a crate of its own: `build_package` is that crate,
# which names the ABI crate's features through its dependency on it (`build_dependency`), and a
# library with no `std` form is built by the profile that does not unwind and its configuration
# (`cargo_profile`, `cargo_config`, a path from the tree's root).
ARTIFACT_KEYS = {"id", "package", "kind", "file", "family", "abi", "help", "input", "manifest", "bin",
                 "os", "os_note", "build_package", "build_dependency", "cargo_profile", "cargo_config"}
ARTIFACT_BUILD_PAIRS = (("build_package", "build_dependency"), ("cargo_profile", "cargo_config"))
ARTIFACT_REQUIRED = {"id", "package", "kind", "file", "family", "help"}
ARTIFACT_KINDS = ("shared-library", "executable")
ARTIFACT_INPUTS = ("node",)
ROLE_IDS = ("pico-library", "zenoh-c-dropin", "session-node", "traffic-driver", "declared-node")
ROLE_KEYS = {"artifact", "id", "needs_feature", "via_argument", "via_kind", "via_key", "facts_list",
             "facts_lists", "help"}
ROLE_ABI = {"pico-library": "pico", "zenoh-c-dropin": "c"}


def validate_artifacts(data: dict) -> list[str]:
    out: list[str] = []
    artifacts = data["artifact"]
    ids = [a.get("id") for a in artifacts]
    if len(ids) != len(set(ids)):
        out.append("an artifact id is declared twice")
    by_id = {a.get("id"): a for a in artifacts}
    for a in artifacts:
        who = f"artifact {a.get('id')!r}"
        for key in sorted(set(a) - ARTIFACT_KEYS):
            out.append(f"{who} has the unknown key `{key}`")
        for key in sorted(ARTIFACT_REQUIRED - set(a)):
            out.append(f"{who} has no `{key}`")
        if a.get("kind") not in ARTIFACT_KINDS:
            out.append(f"{who}: kind is `{a.get('kind')}`, not one of {', '.join(ARTIFACT_KINDS)}")
        if a.get("kind") == "shared-library":
            if a.get("abi") not in ABIS:
                out.append(f"{who}: a library names the ABI whose capabilities it has ({', '.join(ABIS)})")
        elif "abi" in a:
            out.append(f"{who}: only a library has an ABI")
        for pair in ARTIFACT_BUILD_PAIRS:
            stated = [k for k in pair if k in a]
            if stated and len(stated) != len(pair):
                out.append(f"{who}: `{pair[0]}` and `{pair[1]}` are stated together")
            if stated and a.get("kind") != "shared-library":
                out.append(f"{who}: only a library is built by a crate or a profile of its own")
        if "input" in a:
            if a["input"] not in ARTIFACT_INPUTS:
                out.append(f"{who}: input is `{a['input']}`, not one of {', '.join(ARTIFACT_INPUTS)}")
            if a.get("kind") != "executable":
                out.append(f"{who}: only an executable is built from a declaration")
            for key in ("manifest", "bin", "os", "os_note"):
                if key not in a:
                    out.append(f"{who}: an artifact built from a declaration has no `{key}`")
        else:
            for key in ("manifest", "bin"):
                if key in a:
                    out.append(f"{who}: `{key}` belongs to an artifact built from a declaration")
        if "os" in a:
            if not isinstance(a["os"], list) or not a["os"] or not all(isinstance(o, str) for o in a["os"]):
                out.append(f"{who}: os is a non-empty list of operating system names")
            if "os_note" not in a:
                out.append(f"{who}: `os` has no `os_note`, the reason a refused platform is told")
    roles = data["role"]
    seen = set()
    for r in roles:
        who = f"role {r.get('id')!r} of {r.get('artifact')!r}"
        for key in sorted(set(r) - ROLE_KEYS):
            out.append(f"{who} has the unknown key `{key}`")
        if r.get("artifact") not in by_id:
            out.append(f"{who}: the artifact is not declared")
            continue
        if r.get("id") not in ROLE_IDS:
            out.append(f"{who}: `{r.get('id')}` is not one of {', '.join(ROLE_IDS)}")
        if (r.get("artifact"), r.get("id")) in seen:
            out.append(f"{who} is declared twice")
        seen.add((r.get("artifact"), r.get("id")))
        art = by_id[r["artifact"]]
        want = ROLE_ABI.get(r.get("id"))
        if want is not None and art.get("abi") != want:
            out.append(f"{who}: a `{r['id']}` is a library of the {want} ABI")
        if want is None and art.get("kind") != "executable":
            out.append(f"{who}: a `{r.get('id')}` is an executable")
        for key in ("facts_list", "facts_lists"):
            if key in r and art.get("kind") != "executable":
                out.append(f"{who}: only an executable carries a facts note")
        if "facts_list" in r and "facts_lists" in r:
            out.append(f"{who}: `facts_list` and `facts_lists` are two ways to say one thing")
        if "facts_lists" in r and (not isinstance(r["facts_lists"], list) or not r["facts_lists"]):
            out.append(f"{who}: facts_lists is a non-empty list of names")
        if r.get("id") == "declared-node" and art.get("input") != "node":
            out.append(f"{who}: a `declared-node` is the role of an artifact built from a declaration")
    for aid in by_id:
        if not any(r.get("artifact") == aid for r in roles):
            out.append(f"artifact {aid!r} provides no role")
    return out


def validate_assessed_packages(data: dict) -> list[str]:
    out: list[str] = []
    seen = set()
    for p in data["assessed_package"]:
        who = f"assessed_package {p.get('package')!r}"
        for key in sorted(set(p) - ASSESSED_PACKAGE_KEYS):
            out.append(f"{who} has the unknown key `{key}`")
        for key in sorted(ASSESSED_PACKAGE_KEYS - set(p)):
            out.append(f"{who} has no `{key}`")
        if p.get("package") in seen:
            out.append(f"{who} is declared twice")
        seen.add(p.get("package"))
        if "by_feature" in p and not isinstance(p["by_feature"], bool):
            out.append(f"{who}: `by_feature` is not true or false")
        if "os_needs" in p:
            out += facility_findings(who, p["os_needs"], "os_needs")
    return out


def by_feature_packages(decl_or_data: dict) -> set[str]:
    """The assessed packages each of whose features is assessed on its own."""
    rows = decl_or_data.get("assessed_packages", decl_or_data.get("assessed_package", []))
    return {p["package"] for p in rows if p.get("by_feature") is True}


def validate_package_features(data: dict) -> list[str]:
    out: list[str] = []
    seen = set()
    split = by_feature_packages(data)
    for r in data["package_feature"]:
        who = f"package_feature {r.get('package')!r}/{r.get('feature')!r}"
        for key in sorted(set(r) - PACKAGE_FEATURE_KEYS):
            out.append(f"{who} has the unknown key `{key}`")
        for key in sorted(PACKAGE_FEATURE_KEYS - set(r)):
            out.append(f"{who} has no `{key}`")
        if r.get("package") not in split:
            out.append(f"{who}: the package is not one assessed by feature ({', '.join(sorted(split))})")
        if (r.get("package"), r.get("feature")) in seen:
            out.append(f"{who} is declared twice")
        seen.add((r.get("package"), r.get("feature")))
        if "os_needs" in r:
            out += facility_findings(who, r["os_needs"], "os_needs")
    return out


def validate_parity(data: dict) -> list[str]:
    out: list[str] = []
    caps = {c["id"] for c in data["capability"]}
    rows = {(r["package"], r["feature"]) for r in data["package_feature"] if "package" in r and "feature" in r}
    seen = set()
    for r in data["parity"]:
        who = f"parity {r.get('need')!r}"
        for key in sorted(set(r) - PARITY_KEYS):
            out.append(f"{who} has the unknown key `{key}`")
        for key in sorted(PARITY_KEYS - set(r)):
            out.append(f"{who} has no `{key}`")
        if r.get("need") in seen:
            out.append(f"{who} is declared twice")
        seen.add(r.get("need"))
        for key in ("capabilities", "runtime_features"):
            if key in r and (not isinstance(r[key], list) or not all(isinstance(x, str) for x in r[key])):
                out.append(f"{who}: `{key}` is not a list of names")
        if isinstance(r.get("capabilities"), list) and isinstance(r.get("runtime_features"), list):
            if not r["capabilities"] and not r["runtime_features"]:
                out.append(f"{who} names no capability and no runtime feature, so it holds nothing")
            for cid in r["capabilities"]:
                if cid not in caps:
                    out.append(f"{who} names the capability `{cid}`, which is not declared")
            for feature in r["runtime_features"]:
                if ("wz-runtime-tokio", feature) not in rows:
                    out.append(f"{who} names the runtime feature `{feature}`, which has no [[package_feature]] row")
    return out


def package_feature_findings(decl: dict, features_of) -> list[str]:
    """Each assessed feature against the package's real `[features]`: a row for a feature that
    no longer exists is a finding, so an assessment cannot outlive what it assessed.

    `features_of(package)` returns the package's feature names, passed in so a test can drive it.
    """
    out = []
    for r in decl["package_features"]:
        if r["feature"] not in features_of(r["package"]):
            out.append(f"package_feature {r['package']}/{r['feature']} is not a feature of {r['package']}")
    return out


def resolve_package_needs(decl: dict, resolved: dict[str, list[str]],
                          own_package: str) -> tuple[list[str] | None, list[str]]:
    """The facilities an executable's assessed packages may ask for, and the enabled features nobody
    assessed.

    `resolved` maps a package to the features cargo enabled in it, and `own_package` is the
    executable's own package, which is in the build whatever cargo reported. Each assessed package in
    the build adds its `os_needs`; one assessed by feature adds each enabled feature's row too. The
    answer is `None` (UNKNOWN, never a pass) when an enabled feature of such a package has no row;
    otherwise the sorted union with the base. The second value lists the unassessed features as
    `package/feature`, so a reader sees which part of the answer is missing.
    """
    rows = {(r["package"], r["feature"]): r["os_needs"] for r in decl["package_features"]}
    unassessed: list[str] = []
    needs = set(decl["os_base"])
    for assessed in decl["assessed_packages"]:
        package = assessed["package"]
        if package not in resolved and package != own_package:
            continue
        needs |= set(assessed["os_needs"])
        if not assessed["by_feature"]:
            continue
        for feature in sorted(resolved.get(package, [])):
            if feature == "default":
                continue
            if (package, feature) in rows:
                needs |= set(rows[(package, feature)])
            else:
                unassessed.append(f"{package}/{feature}")
    return (None if unassessed else sorted(needs)), unassessed


def os_needs_of(decl: dict, on: set[str]) -> dict[str, list[str]]:
    """Each facility a build with the capabilities `on` may ask for, and who asks.

    The base is asked for by the build itself (`base`), the rest by the capabilities of the
    closure of `on`.
    """
    asks: dict[str, list[str]] = {f: ["base"] for f in decl["os_base"]}
    for cid in sorted(closure(decl["caps"], on)):
        for facility in decl["caps"][cid]["os_needs"]:
            asks.setdefault(facility, []).append(cid)
    return asks


def platform_gaps(decl: dict, platform_id: str, on: set[str]) -> dict[str, list[str]] | None:
    """The facilities a build with `on` may ask for that the platform does not provide.

    `None` when the platform states no `os_provides`: it is unassessed, and nothing can be said
    about a build on it. An empty answer is a platform that gives everything the build may ask.
    """
    platform = next((p for p in decl["platforms"] if p["id"] == platform_id), None)
    if platform is None:
        raise KeyError(f"no platform `{platform_id}` is declared")
    if "os_provides" not in platform:
        return None
    provided = set(platform["os_provides"])
    return {f: who for f, who in os_needs_of(decl, on).items() if f not in provided}


def toolchain_env(platform: dict) -> list[str]:
    """The variables cargo and the C compiler wrapper read for the platform's triple.

    Derived from the triple, so it cannot drift from it; `toolchain_env_extra` adds what the
    platform's SDK needs on top (a QNX SDK's host and target roots).
    """
    words = platform["triple"].replace("-", "_")
    return [f"CC_{words}", f"AR_{words}", f"CARGO_TARGET_{words.upper()}_LINKER",
            *platform.get("toolchain_env_extra", [])]


def libc_of(target_os: str, target_env: str) -> str | None:
    """The libc kind the compiler's own (`target_os`, `target_env`) says, or None when unknown."""
    if target_os == "android":
        return "bionic"
    if target_os == "linux" and target_env == "gnu":
        return "glibc"
    if target_os == "nto":
        return "nto"
    if target_os == "windows" and target_env == "msvc":
        return "msvc"
    return None


def platform_rustc_findings(platforms: list[dict], known: set[str], cfg_of) -> list[str]:
    """What the compiler says against what each platform row declares.

    `known` is the compiler's target list and `cfg_of(triple)` its `target_os` / `target_env`;
    both are passed in so a test can drive a mismatch the installed compiler never produces.
    """
    out: list[str] = []
    for p in platforms:
        who = f"platform {p['id']!r}"
        if p["triple"] not in known:
            out.append(f"{who}: the pinned rustc has no target `{p['triple']}`")
            continue
        cfg = cfg_of(p["triple"])
        if cfg.get("target_os") != p["os"]:
            out.append(f"{who}: os is `{p['os']}` and rustc says target_os is "
                       f"`{cfg.get('target_os')}` for {p['triple']}")
        want = libc_of(cfg.get("target_os", ""), cfg.get("target_env", ""))
        if want is None:
            out.append(f"{who}: rustc's (target_os `{cfg.get('target_os')}`, target_env "
                       f"`{cfg.get('target_env')}`) is a pair this check does not classify")
        elif want != p["libc"]:
            out.append(f"{who}: libc is `{p['libc']}` and rustc's target says `{want}`")
    return out


def rustc_target_list() -> set[str]:
    run = subprocess.run(["rustc", "--print", "target-list"], capture_output=True, text=True, check=False)
    if run.returncode != 0:
        raise ValueError(f"rustc --print target-list failed: {run.stderr.strip()}")
    return set(run.stdout.split())


def rustc_cfg(triple: str) -> dict[str, str]:
    run = subprocess.run(["rustc", "--print", "cfg", "--target", triple],
                         capture_output=True, text=True, check=False)
    if run.returncode != 0:
        raise ValueError(f"rustc --print cfg --target {triple} failed: {run.stderr.strip()}")
    cfg: dict[str, str] = {}
    for line in run.stdout.splitlines():
        match = re.fullmatch(r'(target_os|target_env)="([^"]*)"', line.strip())
        if match:
            cfg[match.group(1)] = match.group(2)
    return cfg


def upstream_families(cap: dict) -> set[str]:
    """The originals a capability is judged against: zenoh-pico where the pico ABI exports it,
    zenoh-c and zenoh where the zenoh-c ABI does. A capability of the pico ABI alone (pico's
    header arms, its admin space) has no counterpart switch in the other two."""
    out: set[str] = set()
    if "pico" in cap.get("abis", []):
        out.add("zenoh-pico")
    if "c" in cap.get("abis", []):
        out |= {"zenoh-c", "zenoh"}
    return out


def upstream_default(cap: dict, family: str) -> bool | None:
    """Whether `family`'s own default build has the capability; None where it is not judged."""
    if family in cap.get("upstream_on", []):
        return True
    if family in cap.get("upstream_off", []):
        return False
    return None


# The ABIs whose build that names nothing is held to their original's own default build
# (`ORIGINAL_OF_ABI`), the pico ABI's zenoh-pico's and the zenoh-c ABI's zenoh-c's: wz's defaults
# are its originals', and an extension of wz's is on only where a build or a document turns it on
# (owner, 2026-12-07). The Kconfig states the pico ABI's defaults
# (`KCONFIG_ABI`), so its global axes are held to zenoh-pico's choices with them.
UPSTREAM_DEFAULT_ABIS = ("pico", "c")


def on_off(value: bool) -> str:
    return "on" if value else "off"


def upstream_default_findings(data: dict) -> list[str]:
    """Where a build that names nothing departs from its original's own default build: a capability
    of an ABI of `UPSTREAM_DEFAULT_ABIS` that such a build has or lacks (`abi_default_caps`, which
    holds a capability a provider brings where the provider is) against what `upstream_on` says of
    that ABI's original, a core default that is not what any ABI exporting the capability has by
    default, and a global axis whose `default` is not the option the Kconfig ABI's original takes."""
    out: list[str] = []
    caps = {cap["id"]: cap for cap in data["capability"]}
    built = {abi: abi_default_caps(caps, abi) for abi in UPSTREAM_DEFAULT_ABIS}
    for cap in data["capability"]:
        for abi in UPSTREAM_DEFAULT_ABIS:
            if abi not in cap["abis"]:
                continue
            original = ORIGINAL_OF_ABI[abi]
            want = upstream_default(cap, original)
            if want is None:
                # Not judged against the original: `validate_upstream_defaults` names that.
                continue
            have = cap["id"] in built[abi]
            if have != want:
                out.append(f"{cap['id']}: a {abi} build that names nothing has it {on_off(have)}, and "
                           f"{original}'s own default build has it {on_off(want)}: a build that names "
                           "nothing is its original's, and an extension is on only where a build or a "
                           "document turns it on")
        exporters = [abi for abi in cap["abis"] if abi != "core"]
        union = any(default_on(cap, abi) for abi in exporters)
        if exporters and default_on(cap, "core") != union:
            out.append(f"{cap['id']}: core's build that names nothing has it {on_off(default_on(cap, 'core'))}, "
                       f"and {'an ABI that exports it has' if union else 'no ABI that exports it has'} it by "
                       "default: core has what any of them has")
    original = kconfig_original()
    for axis in data.get("axis", []):
        if not is_global(axis):
            continue
        own = [o["id"] for o in data.get("axis_option", [])
               if o["axis"] == axis["id"] and original in o.get("upstream_on", [])]
        if own and axis.get("default") not in own:
            out.append(f"axis {axis['id']}: its default is `{axis.get('default')}`, and {original}'s own "
                       f"build takes `{own[0]}`: every default of the Kconfig is the {KCONFIG_ABI} ABI's")
    return out


def kconfig_policy_findings(data: dict) -> list[str]:
    """Each policy, of a declaration whose policies are well formed, that a Kconfig build that
    names nothing runs at another value than the Kconfig's original's own build
    (`kconfig_original`): its capabilities at their Kconfig default (`kconfig_default_on`), as
    `kconfig_policy_default` resolves the policy."""
    out: list[str] = []
    original = kconfig_original()
    caps_on = {cap["id"] for cap in data["capability"] if kconfig_default_on(cap)}
    for pol in data.get("policy", []):
        have, own = kconfig_policy_default(pol, caps_on), own_build_policy_value(pol, original, caps_on)
        if have != own:
            out.append(f"policy {pol['id']}: a Kconfig build that names nothing runs it {have}, and "
                       f"{original}'s own build runs it {own}: every default of the Kconfig is the "
                       f"{KCONFIG_ABI} ABI's")
    return out


def validate_upstream_defaults(cap: dict) -> list[str]:
    out: list[str] = []
    on, off = cap.get("upstream_on", []), cap.get("upstream_off", [])
    for key, value in (("upstream_on", on), ("upstream_off", off)):
        if not isinstance(value, list):
            out.append(f"{cap['id']}: `{key}` is not an array of originals")
            return out
        for family in value:
            if family not in BASE_ABI:
                out.append(f"{cap['id']}: `{key}` names `{family}`, which is none of {sorted(BASE_ABI)}")
    both = set(on) & set(off)
    if both:
        out.append(f"{cap['id']}: {sorted(both)} is in both upstream_on and upstream_off")
    stated, want = set(on) | set(off), upstream_families(cap)
    if stated != want:
        out.append(f"{cap['id']}: its ABIs make it judged against {sorted(want)}, "
                   f"and upstream_on/upstream_off state {sorted(stated)}")
    return out


SWITCH_KEYS = {"original", "switch", "class", "anchor", "note", "macro", "sense", "carries",
               "upstream_absent_on", "absent_reason", "header_unstated", "unstated_reason"}
# The originals whose build switches are rows here; the zenoh crate's cargo features are
# `upstream_feature_census.py`'s.
SWITCH_ORIGINALS = ("zenoh-pico", "zenoh-c")
SWITCH_CLASSES = ("maps", "always", "never", "n/a")
PICO_DROP_IN = "wz-capi-pico/"
# A zenoh-pico switch that carries a VALUE (a batch size, a lease) is not a capability: its `maps`
# row anchors to the limit that states the same number for the pico ABI, as `limit:<ID>`.
LIMIT_ANCHOR = "limit:"
# The pinned zenoh-pico's config template: the value switches are the CMake variables it
# substitutes as `@NAME@`, each into the macro its line defines.
PICO_CONFIG_IN = ROOT / "vendor" / "zenoh-pico" / "include" / "zenoh-pico" / "config.h.in"
PICO_VALUE_RE = re.compile(
    r'^\s*#\s*(?:define|cmakedefine)\s+([A-Z][A-Z0-9_]*)\s+"?@([A-Z][A-Z0-9_]*)@"?\s*$', re.MULTILINE)
# A number a pico `config.h` defines a value macro to: decimal, or hexadecimal as pico writes its
# resolutions.
VALUE_DEFINE_RE = re.compile(r"^\s*#\s*define\s+([A-Z][A-Z0-9_]*)\s+(0[xX][0-9a-fA-F]+|[0-9]+)\s*$")


def pico_value_macros(text: str) -> dict[str, str]:
    """Each value switch of a zenoh-pico `config.h.in` (a CMake variable it substitutes as
    `@NAME@`, other than the `Z_FEATURE_*` switches) to the macro its `config.h` defines with it."""
    return {m.group(2): m.group(1) for m in PICO_VALUE_RE.finditer(text)
            if not m.group(2).startswith("Z_FEATURE_")}


def limit_rows(decl: dict) -> list[tuple[str, str]]:
    """(switch, limit id) of every zenoh-pico `maps` row that anchors to a limit, in row order."""
    return [(s["switch"], s["anchor"][len(LIMIT_ANCHOR):]) for s in decl["switches"]
            if s.get("original") == "zenoh-pico" and s.get("class") == "maps"
            and str(s.get("anchor", "")).startswith(LIMIT_ANCHOR)]


def pico_limit_values(decl: dict, text: str,
                      macros: dict[str, str]) -> tuple[dict[str, int], list[str]]:
    """The value of every declared limit in the build a zenoh-pico `config.h` states, and the
    problems. A limit one of the header's value switches maps to takes the header's number; every
    other limit, and one whose macro the header does not define, is at pico's own, as the drop-in
    built in no environment has it (`built_limit_values`). A macro defined to something that is not
    a number is a problem, never a default."""
    values: dict[str, int] = {}
    stated: dict[str, str] = {}
    for line in text.splitlines():
        if m := VALUE_DEFINE_RE.match(line):
            stated[m.group(1)] = m.group(2)
    problems: list[str] = []
    defined = {d.group(1) for line in text.splitlines()
               if (d := re.match(r"^\s*#\s*define\s+([A-Z][A-Z0-9_]*)\b", line))}
    for switch, lid in limit_rows(decl):
        macro = macros.get(switch)
        if macro is None:
            problems.append(f"`{switch}` maps to limit {lid}, and the pinned config.h.in has no "
                            f"value line for it")
            continue
        if macro not in stated:
            if macro in defined:
                problems.append(f"{macro} is defined to something that is not a number")
            continue
        values[lid] = int(stated[macro], 0)
    return built_limit_values(decl["limits"], values, pico=True), problems


def pico_value_env(decl: dict, text: str, macros: dict[str, str]) -> tuple[list[str], list[str]]:
    """The `WZ_LIMIT_<ID>=<n>` lines a zenoh-pico `config.h` states for the limits its value
    switches map to, each where the header's number differs from the limit's default, and the
    problems (`pico_limit_values`); then the `WZ_POLICY_<NAME>=<value>` of each policy whose
    value in the header's build is not its default (`header_policy_value`): zenoh-pico's own
    (`original_default`), which a header states nothing of and the drop-in runs as zenoh-pico does,
    as the zenoh-pico defconfig chooses it, and `on` for a carried policy whose capability the
    header turns on. The header's capabilities are those its build has, a provided one stated by
    its zenoh-pico switch alone taking its provider (`engine_provided`), as `--features pico
    --engine` builds it: the reference header's `Z_FEATURE_LINK_TLS` is a TLS link over Mbed
    TLS, not a capability asked with no provider."""
    defaults = {lim["id"]: lim["default"] for lim in decl["limits"]}
    values, problems = pico_limit_values(decl, text, macros)
    lines = [f"WZ_LIMIT_{lid}={values[lid]}" for _, lid in limit_rows(decl)
             if values[lid] != defaults[lid]]
    policies = decl.get("policies", [])
    features = (features_for(decl, "pico", engine_provided(decl, read_config(decl, text)))
                if any("capability" in pol for pol in policies) else [])
    lines += [f"{pol['kconfig']}={header_policy_value(pol, features)}"
              for pol in policies if header_policy_value(pol, features) != pol["default"]]
    return lines, problems


def pico_reference_values(decl: dict, limits: dict[str, int]) -> dict[str, int]:
    """zenoh-pico's value switches (`limit_rows`) that a build whose limits are `limits` (limit id to
    value; one not named is at its default) states otherwise than the limit's default, each at the
    build's number: what a zenoh-pico built as the same build is configured with beside the on/off
    switches of `pico_reference`. A limit's default is zenoh-pico's own number
    (`pico_limit_values`), so a build at the defaults asks for none."""
    by_id = {lim["id"]: lim for lim in decl.get("limits", [])}
    out: dict[str, int] = {}
    for switch, lid in limit_rows(decl):
        lim = by_id.get(lid)
        if lim is None:
            continue
        value = limit_opening(lim, limits.get(lid, lim["default"]))
        if value != lim["default"]:
            out[switch] = value
    return out


def pico_unstated_values(values: dict[str, int], header: str, macros: dict[str, str]) -> list[str]:
    """The value switches of `values` a zenoh-pico `config.h` (`header`) does not define at their
    number through the macro `macros` (`pico_value_macros`) gives each; a switch with no macro is
    one of them."""
    stated: dict[str, int] = {}
    for line in header.splitlines():
        if m := VALUE_DEFINE_RE.match(line):
            stated[m.group(1)] = int(m.group(2), 0)
    return sorted(name for name, value in values.items()
                  if name not in macros or stated.get(macros[name]) != value)


def pico_rows_to(switches: list[dict], cid: str) -> list[str]:
    """The zenoh-pico switches a `maps` row anchors to capability `cid`, in row order."""
    return [s["switch"] for s in switches
            if s.get("original") == "zenoh-pico" and s.get("class") == "maps"
            and s.get("anchor") == PICO_DROP_IN + cid]


def pico_switches(decl: dict, cid: str) -> tuple[list[str], str]:
    """The zenoh-pico switches of a capability and how they combine: `any` (on when one of them
    is) or `all`. The `maps` rows to it, combined as it says; or, where no row reaches it, the
    `pico_flags_all` it is on under. Empty for a capability pico has no switch for."""
    cap = decl["caps"][cid]
    mapped = pico_rows_to(decl["switches"], cid)
    if mapped:
        return mapped, cap.get("pico_combine", "any")
    return list(cap.get("pico_flags_all", [])), "all"


def unstated_findings(where: str, row: dict) -> list[str]:
    """What is wrong with a switch row's `header_unstated`: true where no header of wz states the
    switch, on any platform, because the switch declares zenoh-pico's own implementation of a
    plane wz carries as its own (its types and the headers they include), so a wz header has it 0
    and states the capability by its `ZEXT_FEATURE_*` macro (`header_off_switches`).
    `unstated_reason` cites where zenoh-pico's source says what the switch declares, in the
    anchored form the upstream citation gate resolves at the pin. The size reference is not this
    axis: zenoh-pico has the plane where its port does, and is measured with it
    (`upstream_absent_on`). Only a `maps` on/off switch of zenoh-pico to a capability states it:
    a header restates that capability, and a switch no capability answers has nothing to restate."""
    import upstream_citation_anchor_gate as anchors
    if "header_unstated" not in row:
        return [f"{where}: unstated_reason with no header_unstated"] if "unstated_reason" in row else []
    out: list[str] = []
    if row["header_unstated"] is not True:
        out.append(f"{where}: header_unstated is only true")
    if (row.get("original") != "zenoh-pico" or row.get("class") != "maps"
            or not str(row.get("switch", "")).startswith("Z_FEATURE_")
            or str(row.get("anchor", "")).startswith(LIMIT_ANCHOR)):
        out.append(f"{where}: only a `maps` on/off switch of zenoh-pico to a capability states "
                   "header_unstated")
    reason = row.get("unstated_reason")
    if not isinstance(reason, str) or not anchors.PICO_ANCHOR_CITE.search(reason):
        out.append(f"{where}: unstated_reason does not cite zenoh-pico's source in the anchored form "
                   f"(`{anchors.PICO_ROOT}/<path>` @ `<needle>`)")
    return out


def absent_findings(where: str, row: dict, platforms: set[str]) -> list[str]:
    """What is wrong with a switch row's `upstream_absent_on`: the declared platforms (their ids)
    whose port of zenoh-pico has no such switch, so zenoh-pico built for one of them has it off
    whatever is asked (`pico_reference`), and `absent_reason`, which cites where that port says so
    in the anchored form the upstream citation gate resolves at the pin. Only an on/off switch of
    zenoh-pico states it: a value switch has a number on every port, and a zenoh-c row has no
    anchored form of its source here."""
    import upstream_citation_anchor_gate as anchors
    absent = row.get("upstream_absent_on")
    if absent is None:
        return [f"{where}: absent_reason with no upstream_absent_on"] if "absent_reason" in row else []
    out: list[str] = []
    if (not isinstance(absent, list) or not absent or not all(isinstance(p, str) for p in absent)
            or len(set(absent)) != len(absent)):
        return [f"{where}: upstream_absent_on is not a list of distinct platform ids"]
    for platform in absent:
        if platform not in platforms:
            out.append(f"{where}: upstream_absent_on names {platform!r}, which no [[platform]] declares")
    if row.get("original") != "zenoh-pico" or not str(row.get("switch", "")).startswith("Z_FEATURE_"):
        out.append(f"{where}: only an on/off switch of zenoh-pico states upstream_absent_on")
    reason = row.get("absent_reason")
    if not isinstance(reason, str) or not anchors.PICO_ANCHOR_CITE.search(reason):
        out.append(f"{where}: absent_reason does not cite zenoh-pico's source in the anchored form "
                   f"(`{anchors.PICO_ROOT}/<path>` @ `<needle>`)")
    return out


def carried_findings(where: str, row: dict, capabilities: list[dict]) -> list[str]:
    """A row's `carries`: the capabilities the zenoh-c ABI exports that the original builds wherever
    the switch is on, beside the layout the row's macro selects. Only a row that names its macro
    carries any, since the header states nothing else, and each is a capability of the zenoh-c ABI
    that its default build has not: one the default has needs no switch to reach it."""
    carries = row.get("carries")
    if carries is None:
        return []
    if "macro" not in row:
        return [f"{where}: only a row that names its macro carries capabilities"]
    if not isinstance(carries, list) or not carries:
        return [f"{where}: carries is a list of the capabilities the switch builds"]
    caps = {cap.get("id"): cap for cap in capabilities}
    out: list[str] = []
    for cid in carries:
        cap = caps.get(cid)
        if cap is None:
            out.append(f"{where}: carries `{cid}`, which no [[capability]] declares")
        elif "c" not in cap.get("abis", []):
            out.append(f"{where}: carries `{cid}`, which the zenoh-c ABI does not export")
        elif default_on(cap, "c"):
            out.append(f"{where}: carries `{cid}`, which the zenoh-c ABI's default build has already")
    return out


def validate_switches(data: dict) -> list[str]:
    """The rows' shape, and how the capabilities read them. What each anchor names is held by
    `upstream_switch_map.py`, which asks cargo for the drop-ins' features."""
    out: list[str] = []
    seen: set[tuple[str, str]] = set()
    for row in data.get("upstream_switch", []):
        where = f"upstream switch {row.get('original')}/{row.get('switch')}"
        unknown = set(row) - SWITCH_KEYS
        if unknown:
            out.append(f"{where} has keys this reader does not know: {sorted(unknown)}")
        if row.get("original") not in SWITCH_ORIGINALS:
            out.append(f"{where}: original is none of {list(SWITCH_ORIGINALS)}")
        if row.get("class") not in SWITCH_CLASSES:
            out.append(f"{where}: class {row.get('class')!r} is none of {list(SWITCH_CLASSES)}")
        if not str(row.get("note", "")).strip():
            out.append(f"{where} carries no note -- a verdict with no reason is not one")
        if (row.get("class") in ("maps", "always")) != ("anchor" in row):
            out.append(f"{where}: a `maps` or `always` row names an anchor and no other does")
        anchor = str(row.get("anchor", ""))
        if anchor.startswith(LIMIT_ANCHOR):
            if row.get("original") != "zenoh-pico" or row.get("class") != "maps":
                out.append(f"{where}: only a zenoh-pico `maps` row anchors to a limit")
            elif anchor[len(LIMIT_ANCHOR):] not in {lim.get("id") for lim in data.get("limit", [])}:
                out.append(f"{where}: anchors to `{anchor}`, which no [[limit]] declares")
        if "macro" in row and not (row.get("original") == "zenoh-c" and row.get("class") == "maps"
                                   and str(row["macro"]).startswith("Z_FEATURE_")):
            out.append(f"{where}: only a zenoh-c `maps` row names a macro, and it is Z_FEATURE_*")
        if "sense" in row and (row["sense"] != "inverse" or "macro" not in row):
            out.append(f"{where}: sense is only \"inverse\", on a row that names its macro")
        out += carried_findings(where, row, data.get("capability", []))
        out += absent_findings(where, row, {p.get("id") for p in data.get("platform", [])})
        out += unstated_findings(where, row)
        key = (row.get("original"), row.get("switch"))
        if key in seen:
            out.append(f"{where} has two rows -- two answers to one question")
        seen.add(key)
    switches = data.get("upstream_switch", [])
    for cap in data.get("capability", []):
        mapped = pico_rows_to(switches, cap["id"])
        if mapped and "pico_flags_all" in cap:
            out.append(f"{cap['id']}: rows map {mapped} to it, so it names no pico_flags_all")
        combine = cap.get("pico_combine")
        if combine is not None and (combine != "all" or len(mapped) < 2):
            out.append(f"{cap['id']}: pico_combine is only \"all\", for a capability two or more "
                       f"rows map to; {len(mapped)} do")
        if mapped and "pico" not in cap.get("abis", []):
            out.append(f"{cap['id']}: zenoh-pico rows map to it and the pico ABI does not export it")
    return out


# Where a policy or a limit is bound (deploy/wz-config.toml, "Where a value is bound"). The scopes
# are listed widest first, and a limit held at several scopes lists them in this order.
SCOPES = ("runtime", "session", "link", "entity", "message")
BINDINGS = ("build", "open", "live")
# The binding of a policy only the build decides: no profile or document states it, and nothing
# after the build selects it, so its domain is the build's value alone unless the build widens it.
BUILD_BINDING = "build"
MUTABILITIES = ("fixed", "quiescent", "hot")
WIRES = ("none", "timing", "visible", "negotiated")
LIMIT_STORAGES = ("capacity", "quota", "both", "build-constant")
# A number the code runs with that sizes no storage and that only the build decides
# (deploy/wz-config.toml, "Limits"): a constant of the build, as a capacity is, that no snapshot
# holds and no document states, but that sizes nothing, so no reading of what the build reserves
# counts it.
LIMIT_BUILD_CONSTANT = "build-constant"
# The storages only the build decides, which no snapshot holds and no `read` names.
LIMIT_BUILD_ONLY = ("capacity", LIMIT_BUILD_CONSTANT)
# A storage profile that does not read the limit binds it at no stage.
LIMIT_BINDINGS = BINDINGS + ("none",)
# What a limit's value is to the code (deploy/wz-config.toml, "Limits"): a bound, which a build
# with no capacity of it may leave unbounded, or a parameter, inside its declared range.
LIMIT_KINDS = ("bound", "parameter")
# Who makes the table a bound limits grow: the program's own calls, or a peer's messages.
DRIVERS = ("local", "remote")
# What the heap storage profile does with a limit that is `both`: nothing (its growable table
# refuses nothing), size storage by it as the fixed profile does, or refuse past it without
# sizing anything.
LIMIT_ON_HEAP = ("advisory", "capacity", "quota")
# The most a parameter's range may reach: a limit is a `usize`, which is 32 bits on the targets
# with the narrowest word wz builds for.
LIMIT_RANGE_MOST = 4294967295
LIMIT_KEYS = {"id", "kconfig", "default", "help",
              "storage", "scope", "binding_heap", "binding_fixed", "read", "read_by",
              "read_by_feature", "wire",
              "kind", "driven", "range", "most", "on_heap", "zero_unbounded", "upstream",
              "pico", "pico_preset", "zenoh_preset", "crate", "open_count", "process_open_count",
              "derived", "opening", "no_os", "default_from", "layers_owed"}
# Where the machines of a limit's scope read it (deploy/wz-config.toml, "Limits"): from the
# snapshot their creator hands them, or still from the build's value. A statement of a limit read
# from the build would be taken and never read, so a reader of a document refuses it by name.
LIMIT_READS = ("snapshot", "build")
LIMIT_READ_SNAPSHOT = "snapshot"
LIMIT_READ_BUILD = "build"
# A limit read from the snapshot may name the capability whose machines alone read it (`read_by`):
# a build without that capability reads it nowhere, so a reader of a document refuses its statement
# by name there, as for a limit read from the build. The capability's cargo feature, named as the
# capability is, decides it in the crate the snapshots are generated into (`limit_read_rust`). The
# build refuses it there as well: the limit's Kconfig symbol depends on the capability's
# (`limit_reader_symbol`), and the generated module does not compile a value the environment
# states off the limit's default (`rust_unread_assert`).
# A limit whose readers are the code of a cargo feature of that crate, which no capability turns on,
# names the feature instead (`read_by_feature`): the snapshot reads it and the build refuses it as
# for `read_by`, and Kconfig, which has no symbol of the feature to depend on, leaves the refusal
# of a configuration without it to the build.
# A limit's counterpart in upstream zenoh (`[limit.upstream]`): `zenoh`, the key of zenoh's
# configuration that states the same number, or `none`; `cite`, the upstream code that reads the
# key; `reason`, why no key does. The zenoh-pico counterpart is the value switch whose
# `[[upstream_switch]]` row anchors to the limit (`limit_rows`), so it is not stated a second time.
LIMIT_UPSTREAM_KEYS = {"zenoh", "cite", "reason", "zenoh_build"}
# `zenoh_build = "default"`: the upstream key's value in zenoh's example configuration is the
# limit's default in a session core built for a zenoh preset (its feature `ZENOH_LIMITS_FEATURE`),
# so that preset opens upstream's own document. Every other build keeps the declared default. The
# number is read from the file (`zenoh_build_defaults`), never written in the declaration.
LIMIT_ZENOH_BUILD = "default"
# The session core's feature that makes it a zenoh preset's build, and the name under which its
# build script states the feature to a crate that depends on it directly (`links`), which the C
# ABI crates' conformance statements read: Cargo unifies the core's features across a graph, so
# the core's own statement, not the ABI crate's features, says which default was compiled.
SESSION_CORE = "wz-session-core"
ZENOH_LIMITS_FEATURE = "limits-zenoh"
ZENOH_LIMITS_STATED_BY = "DEP_WZ_SESSION_CORE_LIMITS_ZENOH"
# The same for the pico presets (`[limit.pico_preset]`): the `cfg` the session core's build script
# sets where the core serves the pico ABI alone (`original-zenoh-pico` on, no other original's),
# under which each limit with one defaults to it, and the name it states that by.
PICO_LIMITS_CFG = "wz_limits_pico"
PICO_LIMITS_STATED_BY = "DEP_WZ_SESSION_CORE_LIMITS_PICO"
LIMIT_UPSTREAM_NONE = "none"
# The pico preset (`[limit.pico_preset]`) states only a bound zenoh-pico itself has, a constant or a
# structure of its build that no value switch of its own sets: `value`, under the default, and
# `reason`, which cites that bound in zenoh-pico's source in the anchored form
# (`vendor/zenoh-pico/<path>` @ `<needle>`, `validate_limit_presets`). A limit zenoh-pico bounds
# by no count (a list on its heap, what its examples or tests happen to hold) has no preset and
# keeps the build's value: the owner's decision of 2026-12-01, superseding decision Q3 of
# docs/c-abi-engine-and-memory.md. A build that states no value of the limit takes it on either
# route: a session core that serves the pico ABI alone compiles it (`PICO_LIMITS_CFG`), and one
# switch of the generated Kconfig makes every preset the limit's default. The switch is on by
# default, as every default of the Kconfig is zenoh-pico's own build (`limit_presets_by_default`),
# and the defconfig of every other original turns it off, so a build of another preset keeps the
# declared defaults.
LIMIT_PRESET_KEYS = {"value", "derived", "reason"}
# What zenoh-pico bounds a limit by where neither a value switch of its own anchors to it nor a
# preset states another bound (`[limit.pico]`): `bound` is `same` where a constant of its source is
# the limit's default, which `reason` cites, or `none` where it has no such bound, `reason` saying
# what it does instead. A limit that states none of the three is one nobody held to zenoh-pico
# (`pico_statement_findings`).
LIMIT_PICO_KEYS = {"bound", "reason"}
LIMIT_PICO_BOUNDS = ("none", "same")
LIMIT_PRESET_SWITCH = "WZ_LIMITS_ZENOH_PICO"
# The zenoh preset (`[limit.zenoh_preset]`) raises a bound upstream zenoh has none of, where the
# declared default would bind a zenoh preset's program before upstream's does: `value`, over the
# default, and `reason`, which says what it holds and what it costs. It is the limit's default in a
# session core built with `ZENOH_LIMITS_FEATURE`, as a `zenoh_build` value is, so every reader of
# a zenoh preset's defaults (`zenoh_build_defaults`) takes it; every other build keeps the default.
LIMIT_ZENOH_PRESET_KEYS = {"value", "reason"}
# A build for a target with no operating system (`target_os = "none"`, a microcontroller's image)
# defaults a limit to `[limit.no_os]`'s `value` in place of `default`, where the default sizes a
# host's session past what such an image holds: `value`, under the default, and `reason`, which
# says what it holds. The Rust build reads its own target (`no_os_or`), so an image takes it
# however it is built, with no environment of its own; the generated Kconfig makes it the default
# under `LIMIT_NO_OS_SWITCH`, which no host configuration can turn on and the Zephyr images'
# Kconfig does (deploy/zephyr-common/Kconfig.wz). A statement of a build for a platform other than
# the host states it as such a build compiles it (`statement_platform`, as for a policy's domain).
LIMIT_NO_OS_KEYS = {"value", "reason"}
LIMIT_NO_OS_SWITCH = "WZ_LIMITS_NO_OS"
# A limit whose least value follows from others (`[limit.derived]`), in one of two forms: `max_of`,
# the parameters whose widest it holds, or `per`, one limit each unit of which takes `each` of
# this one (the threads of a process, so many for each session it holds); then `plus`, what it
# holds beyond that, and `reason`. The floor is no number a build states: the one resolver
# computes it from the configuration's own values of what it is derived from (`derive_limits`),
# raises an unstated value to it and refuses a stated value under it, and so does the generated Rust
# for a build whose environment no resolver wrote (`rust_raised`, `rust_floor_asserts`). A pico preset of such a limit is its floor at the presets of its sources
# (`derived = true` in place of a `value`), so no preset number is written by hand either.
LIMIT_DERIVED_KEYS = {"max_of", "per", "each", "plus", "reason"}
# A limit whose default is the value another limit takes (`default_from = "<id>"`): its Kconfig
# symbol defaults to the other's, so a configuration that states the other and not this one gets
# the same number, and the generated Rust of a build whose environment states nothing of it takes
# the other's constant. Its declared `default` is the other's, the number every reader of the
# declaration that resolves no configuration reads. Unlike a derivation it is no floor: a value
# under the other's is a configuration's to state. The other always has a value (it is read by no
# one capability or feature alone), takes its default by no other rule, and is compiled into the
# same module, whose constant the Rust names.
# A parameter a peer sees whose build value is the most the build holds memory for rather than the
# value every session runs with (`[limit.opening]`): `value`, the number a session opens at where
# its config states none, and `reason`. The build's value is then the capacity: what the build sizes
# the storage the value reaches by and the most a config may state, so a config raises the session's
# value up to it as well as lowers it, and one past it is refused by name. A build whose value is
# under `value` opens at its own (`limit_opening`), and a zenoh-pico `config.h` states the number a
# session opens at, which is what zenoh-pico's macro means on the wire (`pico_config_values`,
# `pico_reference_values`). A parameter whose upstream key gives a zenoh preset's build its default
# (`upstream.zenoh_build`) opens at that key's value in such a build, upstream's own session value.
LIMIT_OPENING_KEYS = {"value", "reason"}
# A limit a peer sees (`wire` other than `none`) is held in two layers: the build's value bounds
# what the build holds memory for, and a session's value is chosen at its open under it, at
# zenoh-pico's number where nothing states another. `limit_layers` reads which layering the
# declaration gives a limit. One whose build value is still every session's value, or the only value
# there is, states `[limit.layers_owed]` with its `reason`: the register of the limits still owed
# the second layer, which `validate_limit_layers` holds both ways, so a limit that gains its second
# layer leaves the register in the same change.
LIMIT_LAYERS_OWED_KEYS = {"reason"}
# How a limit's value is layered (`limit_layers`): a bound of memory a peer sees nothing of; a build
# bound and an opening under it; a session's value whose build value sizes nothing, so the bound
# is the declared range; or one value the build decides for every session, which is owed.
LIMIT_LAYER_MEMORY = "memory"
LIMIT_LAYER_TWO = "two"
LIMIT_LAYER_SESSION = "session"
LIMIT_LAYER_ONE = "one"
# A session of the pico ABI whose config states no value of a limit opens at the build's bound, its
# Kconfig value (`SessionLimits::BUILD`), and no session default lowers it: no preset table lives in
# code, a build that needs fewer (an MCU image) states fewer in its own Kconfig, and a config only
# lowers what a session opens with (`ZEXT_CONFIG_LIMITS_KEY`). A limit with an opening (above) is
# the one exception: a session opens at the opening, and a config states up to the build's value.
# `open_count = true` marks a bound that counts what a session's open reserves memory for (an
# entity table, the faces, the pending gets): its domain is every count up to the build's value in
# every build, a build that keeps only its defaults included, so a config lowers it in any build
# and the build's value is the bound it is held to, not the one value a session takes. Any other
# limit (a batch size, a protocol's value) keeps the build's value alone where the build keeps only
# its defaults.
# `process_open_count = true` marks a capacity of the process pools the pico ABI reserves once for
# the whole process (the values a program holds apart from any session, `HELD_*`): the build's
# value is the most it reserves memory for, and the config the process opens its first session
# from states the count it reserves, up to that value, after which the pools are fixed. No
# snapshot holds it and a document still refuses it by name, as any capacity: a document states a
# session's or a runtime's limits, and these pools belong to neither.
LIMIT_PRESET_ORIGINAL = "zenoh-pico"
# A key of zenoh's configuration as a path of its members, `transport/link/tx/lease`.
UPSTREAM_KEY_RE = re.compile(r"[a-z0-9_]+(?:/[a-z0-9_]+)*")
# zenoh's example configuration, a byte copy of the pinned upstream's: every key it writes out,
# which is every key a limit may name.
UPSTREAM_DEFAULT_CONFIG = ROOT / "crates" / "wz-zenoh" / "DEFAULT_CONFIG.json5"


def derivation_sources(lim: dict) -> list[str]:
    """The limits a derived limit (`[limit.derived]`) is derived from: its `max_of`, or its one
    `per`."""
    rule = lim["derived"]
    return [rule["per"]] if "per" in rule else list(rule["max_of"])


def derived_floor(lim: dict, value_of) -> int:
    """The least value of a derived limit (`[limit.derived]`) where `value_of` gives each limit it
    is derived from: its `per` times its `each`, or the widest of its `max_of`; plus its
    `plus`."""
    rule = lim["derived"]
    if "per" in rule:
        return value_of(rule["per"]) * rule["each"] + rule["plus"]
    return max(value_of(lid) for lid in rule["max_of"]) + rule["plus"]


def derivation_words(lim: dict, value_of=None) -> str:
    """A derived limit's floor in words: `<per> times <each>` or `the widest of <max_of>`, with
    each source's value where `value_of` gives it, and no `plus`."""
    rule = lim["derived"]

    def named(lid: str) -> str:
        return lid if value_of is None else f"{lid} {value_of(lid)}"

    if "per" in rule:
        return f"{named(rule['per'])} times {rule['each']}"
    return "the widest of " + " and ".join(named(lid) for lid in rule["max_of"])


def limit_presets(limits: list[dict]) -> dict[str, int]:
    """Each limit that states a pico preset (`[limit.pico_preset]`), to the preset's value, in the
    order the limits are declared. A derived preset (`derived = true`) is the limit's floor at the
    pico values of the limits it is derived from: each one's own preset, or its default, which is
    zenoh-pico's number where a value switch anchors to it."""
    by_id = {lim["id"]: lim for lim in limits}

    def pico_value(lid: str) -> int:
        preset = by_id[lid].get("pico_preset")
        return preset["value"] if isinstance(preset, dict) and "value" in preset \
            else by_id[lid]["default"]

    out: dict[str, int] = {}
    for lim in limits:
        preset = lim.get("pico_preset")
        if not isinstance(preset, dict):
            continue
        out[lim["id"]] = derived_floor(lim, pico_value) if preset.get("derived") is True \
            else preset["value"]
    return out


def limit_opening(lim: dict, build: int) -> int:
    """The value a session of a build whose value of `lim` is `build` opens at where its config
    states none: the opening's `value` (`[limit.opening]`), or `build` where that is less, and
    `build` for a limit with no opening."""
    opening = lim.get("opening")
    if not isinstance(opening, dict) or not isinstance(opening.get("value"), int):
        return build
    return min(opening["value"], build)


def validate_limit_default_from(data: dict) -> list[str]:
    """A limit whose default is another's value (`default_from`) names a declared limit, not
    itself, whose own default is no other's, read in every build and compiled beside it; it states
    the other's default as its own, and no other rule of a default (a preset, a derivation, a
    target's default, an opening) beside it. The other's own rules are its value's, which the
    symbol and the constant it follows already hold."""
    out: list[str] = []
    by_id = {lim.get("id"): lim for lim in data["limit"]}
    rules = ("pico_preset", "zenoh_preset", "no_os", "derived", "opening")
    for lim in data["limit"]:
        if "default_from" not in lim:
            continue
        lid = lim.get("id", "?")
        where = f"limit `{lid}`"
        source = lim["default_from"]
        other = by_id.get(source) if isinstance(source, str) else None
        if source == lid:
            out.append(f"{where}: its default is taken from itself")
            continue
        if other is None:
            out.append(f"{where}: its default is taken from `{source}`, which is no declared limit")
            continue
        if "default_from" in other:
            out.append(f"{where}: its default is taken from `{source}`, whose own default is "
                       f"taken from another")
        if "read_by" in other or "read_by_feature" in other:
            out.append(f"{where}: its default is taken from `{source}`, which a build without its "
                       f"reader gives no value")
        if other.get("crate") != lim.get("crate"):
            out.append(f"{where}: its default is taken from `{source}`, which is compiled into "
                       f"another crate")
        for rule in rules:
            if rule in lim:
                out.append(f"{where}: its default is taken from `{source}` and `{rule}` gives "
                           f"it another")
        if lim.get("default") != other.get("default"):
            out.append(f"{where}: its default {lim.get('default')!r} is not {other.get('default')!r}, "
                       f"the default of `{source}` it is taken from")
        # Kconfig clamps a default outside a symbol's range into it, so a value of the other's
        # that this one does not hold would be cut to fit without a word.
        (least, most), (source_least, source_most) = limit_domain(lim), limit_domain(other)
        if not least <= source_least <= source_most <= most:
            out.append(f"{where}: its default is taken from `{source}`, whose values "
                       f"{source_least}..={source_most} are not all within its own {least}..={most}")
    return out


def limit_domain(lim: dict) -> tuple[int, int]:
    """The values a build may state of a limit, as its Kconfig symbol's range holds them: a
    parameter's `range`, a bound's zero to its `most`, or to the most of any limit."""
    rng = lim.get("range")
    if lim.get("kind") == "parameter" and isinstance(rng, list) and len(rng) == 2:
        return rng[0], rng[1]
    most = lim.get("most")
    return 0, most if isinstance(most, int) and not isinstance(most, bool) else LIMIT_RANGE_MOST


def opening_storage_holds(lim: dict) -> bool:
    """Whether a session of every storage profile may be told a value of `lim` under the build's,
    which an opening needs: it sizes no storage (`quota`), or the fixed profile lends its bytes from
    a session's arena at the open (`both`, `binding_fixed = "open"`) and the heap profile reads it
    at the open too."""
    if lim.get("storage") == "quota":
        return True
    return lim.get("storage") == "both" and lim.get("binding_fixed") == "open" \
        and lim.get("binding_heap") == "open"


def validate_limit_openings(data: dict) -> list[str]:
    """A limit's opening (`[limit.opening]`) is a table of `value` and `reason`, on a parameter
    read from the snapshot whose value a session is told at its open under the build's
    (`opening_storage_holds`): its value a number of the parameter's range, which a session opens
    at under a build's larger value."""
    out: list[str] = []
    for lim in data["limit"]:
        if "opening" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        opening = lim["opening"]
        if not isinstance(opening, dict):
            out.append(f"{where}: `opening` is a table of `value` and `reason`")
            continue
        for key in sorted(set(opening) - LIMIT_OPENING_KEYS):
            out.append(f"{where}: `opening.{key}` is not a key an opening has")
        if lim.get("kind") != "parameter" or not opening_storage_holds(lim) \
                or lim.get("read") != LIMIT_READ_SNAPSHOT:
            out.append(f"{where}: an opening is a parameter's read from the snapshot whose storage is "
                       "'quota', or 'both' lent at the open; a bound's value is what a session holds, "
                       "which a config only lowers")
        value = opening.get("value")
        least, most = (lim.get("range") or [1, LIMIT_RANGE_MOST])[:2]
        if not isinstance(value, int) or isinstance(value, bool) or not least <= value <= most:
            out.append(f"{where}: `opening.value` is not a number of its range {least}..={most}")
        reason = opening.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its opening states no reason")
    return out


def limit_layers(lim: dict) -> str:
    """How the declaration layers `lim`'s value (`LIMIT_LAYER_*`): a bound of memory where a peer
    sees nothing of it (`wire = "none"`); two layers where it has an opening, the build's value its
    bound and the opening what a session opens at; a session's value where the build's sizes no
    storage (`quota`) and the machines of its scope read it from the snapshot, so the build's value
    is only the default a session's starts at and its bound is the declared range; and one value
    otherwise, which the build decides and every session runs with, or the only value there is."""
    if lim.get("wire") == "none":
        return LIMIT_LAYER_MEMORY
    if "opening" in lim:
        return LIMIT_LAYER_TWO
    if lim.get("storage") == "quota" and lim.get("read") == LIMIT_READ_SNAPSHOT:
        return LIMIT_LAYER_SESSION
    return LIMIT_LAYER_ONE


def validate_limit_layers(data: dict) -> list[str]:
    """Every limit a peer sees whose build value is still every session's states that it is owed
    its second layer (`[limit.layers_owed]`, a table of one `reason`), and no other limit states it:
    one whose layers the declaration already gives, or a bound of memory a peer sees nothing of."""
    out: list[str] = []
    for lim in data["limit"]:
        where = f"limit `{lim.get('id', '?')}`"
        layered = limit_layers(lim)
        owed = lim.get("layers_owed")
        if owed is None:
            if layered == LIMIT_LAYER_ONE:
                out.append(f"{where}: a peer sees it (`wire` is {lim.get('wire')!r}) and its build value "
                           "is every session's value; give it an opening, or state "
                           "`[limit.layers_owed]` with the reason")
            continue
        if layered != LIMIT_LAYER_ONE:
            out.append(f"{where}: states `layers_owed` but is held as {layered!r}, not owed a layer")
        if not isinstance(owed, dict):
            out.append(f"{where}: `layers_owed` is a table of `reason`")
            continue
        for key in sorted(set(owed) - LIMIT_LAYERS_OWED_KEYS):
            out.append(f"{where}: `layers_owed.{key}` is not a key of what is owed")
        reason = owed.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its `layers_owed` states no reason")
    return out


def validate_limit_derivations(data: dict) -> list[str]:
    """A derived limit (`[limit.derived]`) is derived from limits of the declaration, none of them
    itself or derived, with a non-negative `plus` and a reason, in one of two forms. `max_of` names
    parameters, and the default holds the floor at the most each one's `range` admits, so a build
    that states nothing of it is never under it. `per` names one limit and `each` a positive count
    of this one for each unit of it; the default holds the floor at that limit's default, and each
    default a build takes in place of either holds it too (`per_derivation_problems`)."""
    out: list[str] = []
    by_id = {lim.get("id"): lim for lim in data["limit"]}
    for lim in data["limit"]:
        if "derived" not in lim:
            continue
        lid = lim.get("id", "?")
        where = f"limit `{lid}`"
        rule = lim["derived"]
        if not isinstance(rule, dict):
            out.append(f"{where}: `derived` is a table of `max_of` or `per` and `each`, `plus` and "
                       "`reason`")
            continue
        for key in sorted(set(rule) - LIMIT_DERIVED_KEYS):
            out.append(f"{where}: `derived.{key}` is not a key a derivation has")
        plus = rule.get("plus")
        if not isinstance(plus, int) or isinstance(plus, bool) or plus < 0:
            out.append(f"{where}: `derived.plus` is not a non-negative integer")
            plus = None
        reason = rule.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its derivation states no reason")
        if ("max_of" in rule) == ("per" in rule):
            out.append(f"{where}: a derivation states one of `max_of` and `per`")
            continue
        sources = rule.get("max_of") if "max_of" in rule else [rule.get("per")]
        if not isinstance(sources, list) or not sources \
                or not all(isinstance(s, str) for s in sources):
            out.append(f"{where}: `derived.max_of` is not a list of limit ids" if "max_of" in rule
                       else f"{where}: `derived.per` is not a limit id")
            continue
        known = True
        for source in sources:
            other = by_id.get(source)
            if source == lid:
                out.append(f"{where}: it is derived from itself")
            elif other is None:
                out.append(f"{where}: it is derived from `{source}`, which is no declared limit")
            elif "derived" in other:
                out.append(f"{where}: it is derived from `{source}`, which is derived itself; a "
                           f"floor is read from stated values")
            else:
                continue
            known = False
        if "per" in rule:
            each = rule.get("each")
            if not isinstance(each, int) or isinstance(each, bool) or each < 1:
                out.append(f"{where}: `derived.each` is not a positive integer")
                continue
            if known and plus is not None:
                out += per_derivation_problems(lim, by_id[rule["per"]], each, plus)
            continue
        if "each" in rule:
            out.append(f"{where}: `derived.each` belongs to a derivation `per` a limit")
        most: list[int] = []
        for source in sources:
            other = by_id.get(source)
            if other is None or source == lid or "derived" in other:
                continue
            if other.get("kind") != "parameter" or not isinstance(other.get("range"), list):
                out.append(f"{where}: it is derived from `{source}`, which is no parameter with a "
                           f"`range`, so its floor has no most")
            else:
                most.append(other["range"][-1])
        default = lim.get("default")
        if plus is not None and len(most) == len(sources) and isinstance(default, int) \
                and default < max(most) + plus:
            out.append(f"{where}: its default {default} is under {max(most) + plus}, the floor at "
                       f"the most its `max_of` admit, so a build that states nothing of it could "
                       f"be under its floor")
        if "most" in lim and plus is not None and len(most) == len(sources) \
                and lim["most"] < max(most) + plus:
            out.append(f"{where}: its `most` {lim['most']} is under {max(most) + plus}, the floor "
                       f"at the most its `max_of` admit")
    return out


def per_derivation_problems(lim: dict, source: dict, each: int, plus: int) -> list[str]:
    """What a derivation `per` `source` (`[limit.derived]`) of `lim` breaks: a default under the
    floor at the source's default, and the same of each default a build takes in place of it (a
    zenoh preset's, a target's with no operating system), so a build that states neither is never
    under its floor; and a `most` under the floor at the source's `most`."""
    where = f"limit `{lim.get('id', '?')}`"
    sid = source.get("id")
    out: list[str] = []

    def value(of: dict, table: str) -> object:
        held = of.get(table)
        return held.get("value") if isinstance(held, dict) else None

    base = source.get("default")
    if not isinstance(base, int):
        return out
    for what, own, theirs in (
            ("default", lim.get("default"), base),
            ("zenoh preset", value(lim, "zenoh_preset"), value(source, "zenoh_preset")),
            ("default for no operating system", value(lim, "no_os"), value(source, "no_os"))):
        if not isinstance(theirs, int) and not isinstance(own, int):
            continue
        theirs = theirs if isinstance(theirs, int) else base
        own = own if isinstance(own, int) else lim.get("default")
        if isinstance(own, int) and own < theirs * each + plus:
            out.append(f"{where}: its {what} {own} is under {theirs * each + plus}, the floor at "
                       f"`{sid}` {theirs} ({theirs} times {each}, plus {plus}), so a build that "
                       f"states neither is under its floor")
    if "most" in lim and isinstance(source.get("most"), int) \
            and lim["most"] < source["most"] * each + plus:
        out.append(f"{where}: its `most` {lim['most']} is under {source['most'] * each + plus}, "
                   f"the floor at the most of `{sid}`")
    return out


def validate_limit_presets(data: dict) -> list[str]:
    """A limit's pico preset lowers it to a bound zenoh-pico itself has, a constant or a structure of
    its build: a positive integer the limit admits, under its default, with a reason that cites that
    bound in zenoh-pico's source in the anchored form. A limit zenoh-pico bounds by no count has
    none, and neither has a limit a zenoh-pico value switch anchors to: its default is pico's own
    constant."""
    import upstream_citation_anchor_gate as anchors

    anchored = {str(s["anchor"])[len(LIMIT_ANCHOR):] for s in data.get("upstream_switch", [])
                if s.get("original") == "zenoh-pico" and s.get("class") == "maps"
                and str(s.get("anchor", "")).startswith(LIMIT_ANCHOR)}
    out: list[str] = []
    for lim in data["limit"]:
        if "pico_preset" not in lim:
            continue
        lid = lim.get("id", "?")
        where = f"limit `{lid}`"
        preset = lim["pico_preset"]
        if not isinstance(preset, dict):
            out.append(f"{where}: `pico_preset` is a table of `value` and `reason`")
            continue
        for key in sorted(set(preset) - LIMIT_PRESET_KEYS):
            out.append(f"{where}: `pico_preset.{key}` is not a key a pico preset has")
        for key in limit_pico_preset_beside(lim):
            out.append(f"{where}: it states a pico preset beside `{key}`, which would not take it")
        value = preset.get("value")
        default = lim.get("default")
        if "derived" in preset:
            # The preset is the limit's floor at the presets of what it is derived from.
            if preset["derived"] is not True or "value" in preset:
                out.append(f"{where}: a derived pico preset states `derived = true` and no "
                           f"`value`")
            elif "derived" not in lim:
                out.append(f"{where}: its pico preset is derived, and it has no `[limit.derived]`")
        elif not isinstance(value, int) or isinstance(value, bool) or value < 1:
            out.append(f"{where}: `pico_preset.value` is not a positive integer")
        elif isinstance(default, int) and value >= default:
            out.append(f"{where}: its pico preset {value} is not under its default {default}; a "
                       f"preset only lowers what the default sizes")
        elif lim.get("kind") == "parameter" and isinstance(lim.get("range"), list) \
                and not lim["range"][0] <= value <= lim["range"][-1]:
            out.append(f"{where}: its pico preset {value} is outside its `range` {lim['range']}")
        reason = preset.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its pico preset states no reason")
        elif not anchors.PICO_ANCHOR_CITE.search(reason):
            out.append(f"{where}: its pico preset's reason cites no bound of zenoh-pico's own "
                       f"(`{anchors.PICO_ROOT}/<path>` @ `<needle>`); a limit zenoh-pico bounds "
                       f"by no count has no preset and keeps the build's value")
        if lid in anchored:
            out.append(f"{where}: a zenoh-pico value switch anchors to it, so its default is "
                       f"pico's own constant and it has no preset")
    return out


def limit_pico_problems(lid: str, lim: dict) -> list[str]:
    """What is wrong with a limit's `[limit.pico]` (`LIMIT_PICO_KEYS`): its form, and a `same` that
    cites no line of zenoh-pico. Whether a limit states one is `pico_statement_findings`'."""
    import upstream_citation_anchor_gate as anchors

    if "pico" not in lim:
        return []
    where, stated = f"limit `{lid}`", lim["pico"]
    if not isinstance(stated, dict) or set(stated) != LIMIT_PICO_KEYS:
        return [f"{where}: `pico` is a table of `bound` and `reason`"]
    out: list[str] = []
    if stated["bound"] not in LIMIT_PICO_BOUNDS:
        out.append(f"{where}: `pico.bound` is one of {', '.join(LIMIT_PICO_BOUNDS)}")
    reason = stated["reason"]
    if not isinstance(reason, str) or not reason.strip():
        out.append(f"{where}: its `pico` states no reason")
    elif stated["bound"] == "same" and not anchors.PICO_ANCHOR_CITE.search(reason):
        out.append(f"{where}: its `pico` says zenoh-pico has its default as a bound and cites no line of "
                   f"it (`{anchors.PICO_ROOT}/<path>` @ `<needle>`)")
    return out


def pico_statement_findings(decl: dict) -> list[str]:
    """Each default of the declaration that says nothing of zenoh-pico's, which wz's defaults are
    held to (owner, 2026-12-14): a policy with no value of zenoh-pico's in its `original_default`,
    and a limit that has not exactly one of a zenoh-pico value switch that anchors to it, a
    `pico_preset` and a `pico`. A capability's is `validate_upstream_defaults`', and that zenoh-pico
    has no switch of a capability declared to have none is `upstream_switch_map.py`'s."""
    out = [f"policy `{pol['id']}`: it does not say what zenoh-pico does; state `zenoh-pico` in its "
           f"`[policy.{ORIGINAL_DEFAULT_KEY}]`, the `default` where that is its value"
           for pol in decl["policies"] if "zenoh-pico" not in (pol.get(ORIGINAL_DEFAULT_KEY) or {})]
    anchored = {lid for _, lid in limit_rows(decl)}
    for lim in decl["limits"]:
        stated = [what for what, there in (("a value switch that anchors to it", lim["id"] in anchored),
                                           ("a `pico_preset`", "pico_preset" in lim),
                                           ("a `pico`", "pico" in lim)) if there]
        if not stated:
            out.append(f"limit `{lim['id']}`: it does not say what zenoh-pico bounds it by; state "
                       "`[limit.pico]`, with `none` where zenoh-pico has no such bound")
        elif len(stated) > 1:
            out.append(f"limit `{lim['id']}`: {' and '.join(stated)} each say what zenoh-pico bounds it "
                       "by; state it once")
    return out


def limit_pico_preset_beside(lim: dict) -> list[str]:
    """What `lim` states that gives it another default than the declared one, or leaves it without a
    value in some build, so that a pico preset beside it would have no one place: a build takes
    one value of a limit it states nothing of (`built_limit_values`)."""
    beside = [key for key in ("crate", "zenoh_preset", "no_os", "default_from", "read_by", "read_by_feature")
              if key in lim]
    if isinstance(lim.get("upstream"), dict) and "zenoh_build" in lim["upstream"]:
        beside.append("upstream.zenoh_build")
    return beside


def validate_limit_zenoh_presets(data: dict) -> list[str]:
    """A limit's zenoh preset raises a bound upstream zenoh has none of: a table of `value` and
    `reason`, the value a positive integer over the default, on a limit whose upstream is
    '`LIMIT_UPSTREAM_NONE`' and that takes no `zenoh_build`, which would be a second zenoh value."""
    out: list[str] = []
    for lim in data["limit"]:
        if "zenoh_preset" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        preset = lim["zenoh_preset"]
        if not isinstance(preset, dict):
            out.append(f"{where}: `zenoh_preset` is a table of `value` and `reason`")
            continue
        for key in sorted(set(preset) - LIMIT_ZENOH_PRESET_KEYS):
            out.append(f"{where}: `zenoh_preset.{key}` is not a key a zenoh preset has")
        value = preset.get("value")
        default = lim.get("default")
        if not isinstance(value, int) or isinstance(value, bool) or value < 1:
            out.append(f"{where}: `zenoh_preset.value` is not a positive integer")
        elif isinstance(default, int) and value <= default:
            out.append(f"{where}: its zenoh preset {value} is not over its default {default}; a "
                       f"zenoh preset only raises a bound upstream zenoh has none of")
        elif isinstance(lim.get("most"), int) and value > lim["most"]:
            out.append(f"{where}: its zenoh preset {value} is over its most, {lim['most']}")
        reason = preset.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its zenoh preset states no reason")
        up = lim.get("upstream")
        if not isinstance(up, dict) or up.get("zenoh") != LIMIT_UPSTREAM_NONE:
            out.append(f"{where}: a zenoh preset raises a bound upstream zenoh has none of, and its "
                       f"upstream is not '{LIMIT_UPSTREAM_NONE}'")
        elif "zenoh_build" in up:
            out.append(f"{where}: it states both a zenoh preset and `upstream.zenoh_build`")
    return out


def validate_limit_no_os(data: dict) -> list[str]:
    """A limit's default for a target with no operating system (`[limit.no_os]`) is a table of
    `value` and `reason`, the value a positive integer under the default and inside the limit's
    `range` or `most`. Only the session core's own module and Kconfig read it, so a limit that
    states it has no zenoh value, pico preset, derivation, reader or crate of its own: each of those
    is a default generated elsewhere, which would not take it."""
    out: list[str] = []
    for lim in data["limit"]:
        if "no_os" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        bare = lim["no_os"]
        if not isinstance(bare, dict):
            out.append(f"{where}: `no_os` is a table of `value` and `reason`")
            continue
        for key in sorted(set(bare) - LIMIT_NO_OS_KEYS):
            out.append(f"{where}: `no_os.{key}` is not a key a default for no operating system has")
        value = bare.get("value")
        default = lim.get("default")
        if not isinstance(value, int) or isinstance(value, bool) or value < 1:
            out.append(f"{where}: `no_os.value` is not a positive integer")
        elif isinstance(default, int) and value >= default:
            out.append(f"{where}: its default for no operating system {value} is not under its "
                       f"default {default}; it only lowers what the default sizes")
        elif lim.get("kind") == "parameter" and isinstance(lim.get("range"), list) \
                and not lim["range"][0] <= value <= lim["range"][-1]:
            out.append(f"{where}: its default for no operating system {value} is outside its "
                       f"`range` {lim['range']}")
        reason = bare.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its default for no operating system states no reason")
        up = lim.get("upstream")
        others = [key for key in ("zenoh_preset", "pico_preset", "derived", "read_by",
                                  "read_by_feature", "crate") if key in lim]
        if isinstance(up, dict) and "zenoh_build" in up:
            others.append("upstream.zenoh_build")
        if others:
            named = ", ".join(f"`{key}`" for key in others)
            out.append(f"{where}: it states a default for no operating system beside {named}, "
                       "which would not take it")
    return out


def no_os_defaults(limits: list[dict]) -> dict[str, int]:
    """Each limit with a default for a target with no operating system (`[limit.no_os]`), to that
    value, in the order the limits are declared."""
    return {lim["id"]: lim["no_os"]["value"] for lim in limits
            if isinstance(lim.get("no_os"), dict) and "value" in lim["no_os"]}


def built_limit_values(limits: list[dict], stated: dict[str, int], *, pico: bool = False,
                       zenoh: bool = False, no_os: bool = False) -> dict[str, int]:
    """Each limit's value in a build that states `stated` (limit id to value): that value, else the
    one `caps_generated.rs` compiles where the environment states none. That is zenoh's own in a
    core built for a zenoh preset (`zenoh`), the pico preset's in one that serves the pico ABI
    alone (`pico`), the one for no operating system on such a target (`no_os`), and otherwise the
    declared default, a derived limit's raised to the floor the build's own values make."""
    own: dict[str, int] = {}
    if no_os:
        own |= no_os_defaults(limits)
    if pico:
        own |= limit_presets(limits)
    if zenoh:
        own |= zenoh_build_defaults(limits)
    values = {lim["id"]: stated.get(lim["id"], own.get(lim["id"], lim["default"])) for lim in limits}
    for lim in limits:
        if "derived" in lim and lim["id"] not in stated:
            values[lim["id"]] = max(values[lim["id"]], derived_floor(lim, values.__getitem__))
    return values


def validate_limit_crates(data: dict) -> list[str]:
    """A limit read by a crate below the session core (`crate`) names one of `LIMIT_CRATES`, and
    is a capacity of the build that no snapshot holds: the crate is built before any session, so
    the build's value is the one it has."""
    out: list[str] = []
    for lim in data["limit"]:
        if "crate" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        if lim["crate"] not in LIMIT_CRATES:
            out.append(f"{where}: `crate` is {lim['crate']!r}, not one of {sorted(LIMIT_CRATES)}")
        elif ("zenoh_preset" in lim
              or isinstance(lim.get("upstream"), dict) and "zenoh_build" in lim["upstream"]):
            out.append(f"{where}: {lim['crate']} has no feature a zenoh preset's build turns on, "
                       f"so the limit's zenoh value would be read nowhere")
        if lim.get("storage") not in LIMIT_BUILD_ONLY or "read" in lim or limit_reader_feature(lim):
            out.append(f"{where}: a limit a crate below the session core reads is a capacity or a "
                       f"constant of the build, read from no snapshot")
    return out


def validate_open_counts(data: dict) -> list[str]:
    """A limit that counts what a session's open reserves (`open_count`) is a bound no build fixes
    as a capacity alone, and one that counts what the first open reserves for the process
    (`process_open_count`) is a bound of a runtime's that is a capacity alone."""
    out: list[str] = []
    for lim in data["limit"]:
        if "open_count" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        if lim["open_count"] is not True:
            out.append(f"{where}: `open_count` is `true` or absent")
        elif lim.get("kind") != "bound":
            out.append(f"{where}: only a bound counts what an open reserves (`open_count`)")
        elif lim.get("storage") in LIMIT_BUILD_ONLY:
            out.append(f"{where}: a {lim['storage']} is fixed by the build, so no open counts it")
    for lim in data["limit"]:
        if "process_open_count" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        scope = lim.get("scope")
        widest = scope[0] if isinstance(scope, list) and scope else scope
        if lim["process_open_count"] is not True:
            out.append(f"{where}: `process_open_count` is `true` or absent")
        elif lim.get("kind") != "bound":
            out.append(f"{where}: only a bound counts what the first open reserves "
                       f"(`process_open_count`)")
        elif lim.get("storage") != "capacity":
            out.append(f"{where}: a process pool's count is a capacity no snapshot holds, so a "
                       f"limit a later stage decides is no `process_open_count`")
        elif widest != "runtime":
            out.append(f"{where}: a process pool belongs to no session, so its count is a "
                       f"runtime's (`process_open_count`)")
    return out


def limit_reader_feature(lim: dict) -> str | None:
    """The cargo feature of the limits' crate whose code alone reads `lim`: its capability's
    (`read_by`), or the one it names (`read_by_feature`); None for a limit every build reads."""
    return lim.get("read_by", lim.get("read_by_feature"))


def validate_limit_readers(data: dict) -> list[str]:
    """A limit's `read_by` names a declared capability, its `read_by_feature` a cargo feature no
    capability is, it states one of them at most, and only a limit read from the snapshot states
    either: a limit read from the build, or a capacity alone, is read from no snapshot in any
    build, so no feature decides whether it is."""
    caps = {c.get("id") for c in data["capability"]}
    out: list[str] = []
    for lim in data["limit"]:
        if "read_by" not in lim and "read_by_feature" not in lim:
            continue
        where = f"limit `{lim.get('id', '?')}`"
        if "read_by" in lim and "read_by_feature" in lim:
            out.append(f"{where}: it names its readers once, by their capability (`read_by`) or by "
                       "their feature (`read_by_feature`)")
        if "read_by" in lim:
            cid = lim["read_by"]
            if not isinstance(cid, str) or cid not in caps:
                out.append(f"{where}: `read_by` is {cid!r}, which names no declared capability")
        if "read_by_feature" in lim:
            feature = lim["read_by_feature"]
            if not isinstance(feature, str) or not feature:
                out.append(f"{where}: `read_by_feature` is {feature!r}, which names no feature")
            elif feature in caps:
                out.append(f"{where}: `read_by_feature` is {feature!r}, a declared capability, "
                           "which `read_by` names so its Kconfig symbol refuses it too")
        if lim.get("read") != LIMIT_READ_SNAPSHOT:
            out.append(f"{where}: only a limit read from the snapshot names the capability whose "
                       "machines read it (`read_by`); one read from the build is read from no "
                       "snapshot in any build")
    return out


def stated_one_of(out: list[str], where: str, row: dict, key: str,
                  values: tuple[str, ...]) -> str | None:
    """The row's `key` when it is one of `values`; otherwise None, with the problem in `out`."""
    if key not in row:
        out.append(f"{where}: it states no `{key}`, one of {', '.join(values)}")
        return None
    value = row[key]
    if not isinstance(value, str) or value not in values:
        out.append(f"{where}: `{key}` is {value!r}, one of {', '.join(values)}")
        return None
    return value


def limit_scope_problems(where: str, lim: dict) -> list[str]:
    """A limit's `scope` is one scope, or an array of the scopes it is held at when there are
    several: each once, in the order of SCOPES, so one set has one spelling."""
    if not isinstance(lim.get("scope"), list):
        out: list[str] = []
        stated_one_of(out, where, lim, "scope", SCOPES)
        return out
    scope = lim["scope"]
    canonical = [s for s in SCOPES if s in scope]
    if len(scope) < 2 or any(s not in SCOPES for s in scope) or scope != canonical:
        return [f"{where}: `scope` is {scope!r}; a limit held at more than one scope lists two or "
                f"more of {', '.join(SCOPES)}, each once, in that order"]
    return []


def limit_binding_problems(lid: str, lim: dict) -> list[str]:
    """What a limit sizes or bounds, and the latest stage each storage profile may decide it at.

    A capacity sizes storage, so no profile decides it while running; a quota bounds storage that
    is already there, so no profile fixes it at the build; a limit that is both is the capacity of
    the fixed profile, sized at the build or lent at the open under the build's value, and a quota
    of the heap profile. A limit neither profile reads is no limit.
    """
    where = f"limit `{lid}`"
    out = limit_scope_problems(where, lim)
    storage = stated_one_of(out, where, lim, "storage", LIMIT_STORAGES)
    heap = stated_one_of(out, where, lim, "binding_heap", LIMIT_BINDINGS)
    fixed = stated_one_of(out, where, lim, "binding_fixed", LIMIT_BINDINGS)
    stated_one_of(out, where, lim, "wire", WIRES)
    if heap is None or fixed is None:
        return out
    bindings = (("binding_heap", heap), ("binding_fixed", fixed))
    if heap == fixed == "none":
        out.append(f"{where}: neither storage profile reads it (`binding_heap` and `binding_fixed` "
                   "are both 'none')")
    if storage == "capacity":
        for key, stage in bindings:
            if stage == "live":
                out.append(f"{where}: a `capacity` sizes storage, so it is decided by the open at "
                           f"the latest; its `{key}` is 'live'")
    elif storage == "quota":
        for key, stage in bindings:
            if stage == "build":
                out.append(f"{where}: a `quota` bounds storage that is already there, so it is "
                           f"decided at the open or later; its `{key}` is 'build'")
    elif storage == LIMIT_BUILD_CONSTANT:
        for key, stage in bindings:
            if stage not in ("build", "none"):
                out.append(f"{where}: a `build-constant` sizes nothing and only the build decides "
                           f"it; its `{key}` is {stage!r}")
    elif storage == "both" and (fixed not in ("build", "open") or heap not in ("open", "live")):
        out.append(f"{where}: a limit that is `both` is the capacity of the fixed profile, decided at "
                   f"'build', or at 'open' for storage lent from the session's arena when it opens "
                   f"under the build's value, and a quota of the heap profile, decided at 'open' or "
                   f"'live'; it says `binding_heap` {heap!r} and `binding_fixed` {fixed!r}")
    return out


def limit_read_problems(lid: str, lim: dict) -> list[str]:
    """Where the machines of a limit's scope read it. Every limit a stage after the build may
    decide states it; a capacity alone states none, since only the build sizes it and no snapshot
    holds it."""
    where = f"limit `{lid}`"
    out: list[str] = []
    if lim.get("storage") in LIMIT_BUILD_ONLY:
        if "read" in lim:
            out.append(f"{where}: a {lim['storage']} is read from the build only, so it states no "
                       "`read`")
        return out
    stated_one_of(out, where, lim, "read", LIMIT_READS)
    return out


def limit_kind_problems(lid: str, lim: dict) -> list[str]:
    """What a limit's value is to the code. A bound names who makes its table grow (`driven`); a
    parameter names the range its code runs with (`range`, holding the default). A limit that is
    `both` names what the heap profile does with it (`on_heap`); a parameter is never advisory,
    since a number the code runs with is always read. Only a bound that sizes nothing may read a
    build value of `0` as no bound (`zero_unbounded`)."""
    where = f"limit `{lid}`"
    out: list[str] = []
    kind = stated_one_of(out, where, lim, "kind", LIMIT_KINDS)
    if kind == "bound":
        stated_one_of(out, where, lim, "driven", DRIVERS)
        if "range" in lim:
            out.append(f"{where}: a bound has no `range`; its domain is its capacity")
        most = lim.get("most")
        if most is not None:
            # The largest count the code holds, where it holds the count in a narrower type.
            if not isinstance(most, int) or isinstance(most, bool) \
                    or not 1 <= most <= LIMIT_RANGE_MOST:
                out.append(f"{where}: `most` is the largest count the code holds, an integer in "
                           f"1..={LIMIT_RANGE_MOST}")
            elif isinstance(lim.get("default"), int) and lim["default"] > most:
                out.append(f"{where}: its default {lim['default']} is above its `most` {most}")
    elif "most" in lim:
        out.append(f"{where}: only a bound states `most`; a parameter states its `range`")
    elif kind == "parameter":
        if "driven" in lim:
            out.append(f"{where}: a parameter states no `driven`; it limits no table")
        rng = lim.get("range")
        if (not isinstance(rng, list) or len(rng) != 2
                or not all(isinstance(v, int) and not isinstance(v, bool) for v in rng)):
            out.append(f"{where}: a parameter states its `range` as [least, most]")
        else:
            least, most = rng
            if not 0 <= least <= most <= LIMIT_RANGE_MOST:
                out.append(f"{where}: `range` {rng} is not 0 <= least <= most <= "
                           f"{LIMIT_RANGE_MOST}")
            elif isinstance(lim.get("default"), int) and not least <= lim["default"] <= most:
                out.append(f"{where}: its default {lim['default']} is outside its `range` {rng}")
    storage = lim.get("storage")
    if storage == LIMIT_BUILD_CONSTANT and kind == "bound":
        out.append(f"{where}: a `build-constant` is a number the code runs with, a parameter; a "
                   "bound limits a table, which a `capacity` sizes or a `quota` refuses past")
    if storage == "both":
        on_heap = stated_one_of(out, where, lim, "on_heap", LIMIT_ON_HEAP)
        if on_heap == "advisory" and kind == "parameter":
            out.append(f"{where}: a parameter is read by every profile that holds it, so its "
                       "`on_heap` is not 'advisory'")
    elif "on_heap" in lim:
        out.append(f"{where}: only a limit that is `both` states `on_heap`")
    if "zero_unbounded" in lim:
        if lim["zero_unbounded"] is not True:
            out.append(f"{where}: `zero_unbounded` is stated as true or not at all")
        elif kind != "bound" or storage != "quota":
            out.append(f"{where}: only a bound that sizes no storage (`quota`) reads `0` as no "
                       "bound")
    return out


# One token of a JSON5 text: white space, a comment, a string, a punctuation mark, or a bare word
# (a name, a number, `true`, `false`, `null`).
JSON5_TOKEN = re.compile(
    r"""\s+|//[^\n]*|/\*.*?\*/|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|[{}\[\]:,]|[^\s{}\[\]:,"'/]+""",
    re.DOTALL)
JSON5_PUNCTUATION = frozenset("{}[]:,")


def json5_tokens(text: str) -> list[str]:
    """The tokens of a JSON5 text, without its white space and comments. Raises ValueError at a
    character no token starts with."""
    tokens: list[str] = []
    pos = 0
    while pos < len(text):
        m = JSON5_TOKEN.match(text, pos)
        if m is None:
            raise ValueError(f"offset {pos}: no JSON5 token starts at {text[pos:pos + 20]!r}")
        pos = m.end()
        tok = m.group(0)
        if not (tok[0].isspace() or tok.startswith(("//", "/*"))):
            tokens.append(tok)
    return tokens


def json5_member_paths(text: str) -> frozenset[str]:
    """The path of every member of a JSON5 document's objects, as zenoh's configuration names its
    keys: `a/b` is the member `b` of the object that is the top-level member `a`. A member of an
    object inside an array has no such path and is left out, as is anything inside a comment.
    Raises ValueError on a text that is not one JSON5 object."""
    return frozenset(json5_members(text))


def json5_members(text: str) -> dict[str, str]:
    """Each member's path (`json5_member_paths`) and the first token of its value: the value
    itself where it is a bare word or a string, `{` or `[` where it is an object or an array.
    Raises ValueError on a text that is not one JSON5 object."""
    paths: dict[str, str] = {}
    # Each open container: its kind, the path its members extend (None inside an array), what it
    # expects next, and the key of the member being read.
    stack: list[list] = []
    closed = False
    for tok in json5_tokens(text):
        if closed:
            raise ValueError(f"`{tok}` follows the document's object")
        if not stack:
            if tok != "{":
                raise ValueError(f"the document opens with `{tok}`, not an object")
            stack.append(["object", "", "key", None])
            continue
        top = stack[-1]
        kind, prefix, state, key = top
        if state == "colon":
            if tok != ":":
                raise ValueError(f"member `{key}` is followed by `{tok}`, not `:`")
            top[2] = "value"
            continue
        if state == "next":
            if tok == ",":
                top[2] = "key" if kind == "object" else "value"
            elif tok == ("}" if kind == "object" else "]"):
                stack.pop()
                closed = not stack
            else:
                raise ValueError(f"`{tok}` where a `,` or the end of the {kind} belongs")
            continue
        if state == "key":
            if tok == "}":
                stack.pop()
                closed = not stack
            elif tok in JSON5_PUNCTUATION:
                raise ValueError(f"`{tok}` where the key of a member belongs")
            else:
                top[3] = tok[1:-1] if tok[0] in "\"'" else tok
                top[2] = "colon"
            continue
        if kind == "array" and tok == "]":
            stack.pop()
            closed = not stack
            continue
        if tok in JSON5_PUNCTUATION and tok not in ("{", "["):
            raise ValueError(f"`{tok}` where a value belongs")
        path = None if prefix is None else f"{prefix}{key}"
        if path is not None:
            paths[path] = tok
        top[2] = "next"
        if tok == "{":
            stack.append(["object", None if path is None else f"{path}/", "key", None])
        elif tok == "[":
            stack.append(["array", None, "value", None])
    if stack or not closed:
        raise ValueError("the document's object is never closed")
    return paths


def upstream_config_paths() -> frozenset[str]:
    """The keys of zenoh's example configuration (`UPSTREAM_DEFAULT_CONFIG`). Raises ValueError
    when the file cannot be read as one JSON5 object."""
    return frozenset(upstream_config_members())


@functools.lru_cache(maxsize=None)
def upstream_config_members() -> dict[str, str]:
    """Each key of zenoh's example configuration (`UPSTREAM_DEFAULT_CONFIG`) and the first token
    of its value (`json5_members`). Raises ValueError when the file cannot be read as one JSON5
    object."""
    where = UPSTREAM_DEFAULT_CONFIG.relative_to(ROOT)
    try:
        text = UPSTREAM_DEFAULT_CONFIG.read_text(encoding="utf-8")
    except OSError as e:
        raise ValueError(f"{where} cannot be read ({e})") from e
    try:
        return json5_members(text)
    except ValueError as e:
        raise ValueError(f"{where}: {e}") from e


def limit_upstream_problems(lid: str, lim: dict, config_paths: frozenset[str] | None) -> list[str]:
    """A limit names its counterpart in upstream zenoh: the key of zenoh's configuration that
    states the same number, with at least one citation of the upstream code that reads it, or
    `none` with the reason no key does (and, if it helps, citations of what upstream holds
    instead). A citation is the anchored form `upstream_citation_anchor_gate.py` resolves at the
    pin, of zenoh only: the zenoh-pico side is the value switch whose row anchors to the limit.
    `config_paths` are the keys of zenoh's example configuration; None leaves a key's presence
    unjudged, where the file could not be read (`validate_limits` says so once)."""
    import upstream_citation_anchor_gate as anchors

    where = f"limit `{lid}`"
    up = lim.get("upstream")
    if not isinstance(up, dict):
        return [f"{where}: it states no upstream counterpart (`[limit.upstream]`): the key of "
                f"zenoh's configuration that states the same number, or '{LIMIT_UPSTREAM_NONE}' "
                f"with the reason"]
    out: list[str] = []
    for key in sorted(set(up) - LIMIT_UPSTREAM_KEYS):
        out.append(f"{where}: `upstream.{key}` is not a key an upstream counterpart has")
        if key == "pico":
            out.append(f"{where}: the zenoh-pico side is the value switch whose row anchors to "
                       f"`{LIMIT_ANCHOR}{lid}`, stated there once")
    cites = up.get("cite", [])
    if not isinstance(cites, list) or not all(isinstance(c, str) for c in cites):
        out.append(f"{where}: `upstream.cite` is an array of citations")
        cites = []
    for cite in cites:
        if anchors.PICO_ANCHOR_CITE.search(cite):
            out.append(f"{where}: `upstream.cite` cites zenoh-pico ({cite}); that side is the "
                       f"value switch whose row anchors to `{LIMIT_ANCHOR}{lid}`, stated there once")
        elif not anchors.ANCHOR_CITE.fullmatch(cite):
            out.append(f"{where}: `upstream.cite` holds {cite!r}, which is not one citation of "
                       f"upstream zenoh in the anchored form, a path then @ then a needle, each "
                       f"in backquotes")
    zenoh = up.get("zenoh")
    reason = up.get("reason")
    if not isinstance(zenoh, str) or not UPSTREAM_KEY_RE.fullmatch(zenoh):
        out.append(f"{where}: `upstream.zenoh` is {zenoh!r}; it is the key of zenoh's "
                   f"configuration as a path of its members (as transport/link/tx/lease), or "
                   f"'{LIMIT_UPSTREAM_NONE}'")
    elif zenoh == LIMIT_UPSTREAM_NONE:
        if "zenoh_build" in up:
            out.append(f"{where}: `upstream.zenoh_build` takes the default of the limit's upstream "
                       f"key, and its upstream is '{LIMIT_UPSTREAM_NONE}'")
        if not isinstance(reason, str) or not reason.strip():
            out.append(f"{where}: its upstream is '{LIMIT_UPSTREAM_NONE}' and it says no reason; a "
                       f"limit upstream has no key for states why in `upstream.reason`")
    else:
        if "reason" in up:
            out.append(f"{where}: only an upstream of '{LIMIT_UPSTREAM_NONE}' states a reason; a key "
                       f"is shown by the code that reads it, in `upstream.cite`")
        if not cites:
            out.append(f"{where}: its upstream key `{zenoh}` is shown by no citation of the "
                       f"upstream code that reads it")
        if config_paths is not None and zenoh not in config_paths:
            out.append(f"{where}: its upstream key `{zenoh}` is no key of zenoh's configuration "
                       f"({UPSTREAM_DEFAULT_CONFIG.relative_to(ROOT)})")
    return out


def zenoh_build_value(lim: dict, members: dict[str, str]) -> int | None:
    """zenoh's own value of a limit that states `zenoh_build`: its upstream key's in zenoh's example
    configuration, `members` (`json5_members`); None for a limit that states none. Raises
    ValueError where the configuration states the key as no decimal number."""
    up = lim.get("upstream")
    if not isinstance(up, dict) or "zenoh_build" not in up:
        return None
    key = up.get("zenoh")
    token = members.get(key, "") if isinstance(key, str) else ""
    if not (token.isascii() and token.isdigit()):
        raise ValueError(f"limit `{lim.get('id', '?')}`: zenoh's configuration states `{key}` as "
                         f"{token or 'nothing'}, not a decimal number a zenoh build could take")
    return int(token)


def limit_zenoh_build_problems(lid: str, lim: dict, members: dict[str, str] | None) -> list[str]:
    """A limit that states `zenoh_build` states it as `LIMIT_ZENOH_BUILD`, on a key whose value
    in zenoh's configuration (`members`; None leaves it unjudged) is a number the limit's range
    holds, and is read by every build: a limit one capability alone reads (`read_by`) holds its
    declared default in a build without it (`rust_unread_assert`)."""
    up = lim.get("upstream")
    if not isinstance(up, dict) or "zenoh_build" not in up:
        return []
    where = f"limit `{lid}`"
    if up["zenoh_build"] != LIMIT_ZENOH_BUILD:
        return [f"{where}: `upstream.zenoh_build` is {up['zenoh_build']!r}; it is "
                f"'{LIMIT_ZENOH_BUILD}' or not stated"]
    out: list[str] = []
    if limit_reader_feature(lim):
        out.append(f"{where}: `upstream.zenoh_build` on a limit one feature alone reads "
                   f"(`read_by`, `read_by_feature`), whose build without it holds the declared "
                   f"default")
    if members is None or up.get("zenoh") == LIMIT_UPSTREAM_NONE:
        return out
    try:
        value = zenoh_build_value(lim, members)
    except ValueError as e:
        return out + [str(e)]
    rng = lim.get("range")
    if lim.get("kind") == "parameter" and isinstance(rng, list) and len(rng) == 2:
        if not rng[0] <= value <= rng[1]:
            out.append(f"{where}: zenoh's {value} is outside its range {rng}")
    elif isinstance(lim.get("most"), int) and value > lim["most"]:
        out.append(f"{where}: zenoh's {value} is over its most, {lim['most']}")
    return out


def zenoh_build_defaults(limits: list[dict]) -> dict[str, int]:
    """Each limit whose default a session core built with `ZENOH_LIMITS_FEATURE` takes in place of
    the declared one, in declared order: zenoh's own value of a limit that states `zenoh_build`,
    and the value of a zenoh preset (`[limit.zenoh_preset]`). zenoh's configuration is read only
    where a limit states `zenoh_build`. Raises ValueError where it cannot be read or states no
    number."""
    members: dict[str, str] | None = None
    if any(isinstance(lim.get("upstream"), dict) and "zenoh_build" in lim["upstream"]
           for lim in limits):
        members = upstream_config_members()
    out: dict[str, int] = {}
    for lim in limits:
        value = zenoh_build_value(lim, members) if members is not None else None
        preset = lim.get("zenoh_preset")
        if value is None and isinstance(preset, dict) and isinstance(preset.get("value"), int):
            value = preset["value"]
        if value is not None:
            out[lim["id"]] = value
    return out


def validate_limits(limits: list[dict]) -> list[str]:
    out: list[str] = []
    ids = [l.get("id") for l in limits]
    if len(ids) != len(set(ids)):
        out.append("a limit id is declared twice")
    config_paths: frozenset[str] | None
    members: dict[str, str] | None
    try:
        members = upstream_config_members()
        config_paths = frozenset(members)
    except ValueError as e:
        out.append(f"the upstream keys of the limits cannot be judged: {e}")
        config_paths = None
        members = None
    for lim in limits:
        lid = lim.get("id", "?")
        for key in sorted(set(lim) - LIMIT_KEYS):
            out.append(f"limit `{lid}`: `{key}` is not a key a limit has")
        out += limit_binding_problems(lid, lim)
        out += limit_read_problems(lid, lim)
        out += limit_kind_problems(lid, lim)
        out += limit_upstream_problems(lid, lim, config_paths)
        out += limit_pico_problems(lid, lim)
        out += limit_zenoh_build_problems(lid, lim, members)
        if not re.fullmatch(r"[A-Z][A-Z0-9_]*", str(lid)):
            out.append(f"limit `{lid}`: an id is a Rust constant name, SCREAMING_SNAKE_CASE")
        if lim.get("kconfig") != f"WZ_LIMIT_{lid}":
            out.append(f"limit `{lid}`: its Kconfig symbol is `{lim.get('kconfig')}`, not WZ_LIMIT_{lid}")
        if not isinstance(lim.get("default"), int) or lim["default"] < 0:
            out.append(f"limit `{lid}`: default is not a non-negative integer")
        if not isinstance(lim.get("help"), str) or not lim["help"].strip():
            out.append(f"limit `{lid}`: it has no help")
        elif "\n\n" in lim["help"].strip():
            out.append(f"limit `{lid}`: its help is more than one paragraph")
        elif re.search(r"\[`|crate::", lim["help"]):
            # A deployer reads the help in menuconfig; a Rust path or a rustdoc link is the
            # developer's text, which caps.rs keeps.
            out.append(f"limit `{lid}`: its help names Rust items; it is written for a deployer")
    return out


POLICY_KINDS = ("bool", "choice")
POLICY_ID_RE = re.compile(r"[a-z][a-z0-9]*(-[a-z0-9]+)*")
POLICY_KEYS = {"id", "kind", "kconfig", "choices", "default", "upstream", "since", "help",
               "scope", "binding", "mutability", "boundary", "wire", "wire_codes", "capability",
               "original_default", "brought_by", PACKAGE_ITEM_KEY}


def policy_binding_problems(pid: str, pol: dict) -> list[str]:
    """Where a policy is bound. Only a value decided while running can change, so `mutability`
    is `fixed` exactly when `binding` is not `live`; a `quiescent` change waits for a moment the
    policy names in `boundary`, which no other policy states."""
    out: list[str] = []
    where = f"policy `{pid}`"
    stated_one_of(out, where, pol, "scope", SCOPES)
    binding = stated_one_of(out, where, pol, "binding", BINDINGS)
    mutability = stated_one_of(out, where, pol, "mutability", MUTABILITIES)
    stated_one_of(out, where, pol, "wire", WIRES)
    if binding is not None and mutability is not None:
        if binding == "live" and mutability == "fixed":
            out.append(f"{where}: its `binding` is 'live', so its `mutability` is 'quiescent' or "
                       "'hot', not 'fixed'")
        elif binding != "live" and mutability != "fixed":
            out.append(f"{where}: its `binding` is {binding!r}, decided before it runs, so its "
                       f"`mutability` is 'fixed', not {mutability!r}")
    if mutability == "quiescent":
        boundary = pol.get("boundary")
        if not isinstance(boundary, str) or not boundary.strip():
            out.append(f"{where}: a 'quiescent' policy states its `boundary`, the moment a change "
                       "takes effect")
        elif not all(" " <= c <= "~" for c in boundary):
            # The generated module carries it as a Rust string literal.
            out.append(f"{where}: its `boundary` is one line of printable ASCII")
    elif mutability is not None and "boundary" in pol:
        out.append(f"{where}: `boundary` is stated only by a 'quiescent' policy; its `mutability` "
                   f"is {mutability!r}")
    return out


def snake(name: str) -> str:
    return name.replace("-", "_")


def camel(name: str) -> str:
    return "".join(part.capitalize() for part in name.split("-"))


def policy_symbols(pol: dict) -> list[str]:
    """The Kconfig symbols a policy declares: its own for a bool, and for a choice the choice and
    one option per value; and for either, one allowance per value (`policy_allows_symbol`)."""
    kconfig = pol.get("kconfig")
    if pol.get("kind") == "choice":
        choices = pol.get("choices", [])
        own = [kconfig] + [f"{kconfig}_{snake(c).upper()}" for c in choices]
    else:
        choices = ["off", "on"]
        own = [kconfig]
    return own + [f"{kconfig}_ALLOWS_{snake(str(c)).upper()}" for c in choices]


def policy_allows_symbol(pol: dict, value: str) -> str:
    """The name that says whether a build allows `value` of `pol`, the same in the Kconfig and in
    the environment of the cargo build: `WZ_POLICY_<NAME>_ALLOWS_<VALUE>`."""
    return f"{pol['kconfig']}_ALLOWS_{snake(value).upper()}"


# The variable that forces the rule an unstated allowance follows, whatever the target: `full`
# allows its value, `defaults` keeps the policy's default alone.
POLICY_DOMAINS_ENV = "WZ_POLICY_DOMAINS"
# The feature of `wz-session-core` a build has when a stage after it selects a policy (a door, a
# document, a test); `policy::policy_defaults_only` there reads it beside the target.
POLICY_SELECTION_FEATURE = "policy-selection"
# The capabilities through which a stage after the build selects a policy: each forwards
# `POLICY_SELECTION_FEATURE` (`check_policy_carriers` holds the ABI manifests to this list), and
# the Kconfig symbol `POLICY_RUN_TIME_SELECTION` is whether a configuration has one.
POLICY_SELECTION_CAPS = ("config-policy",)
POLICY_RUN_TIME_SELECTION = "WZ_POLICY_RUN_TIME_SELECTION"
# The feature of `wz-session-core` that says a build carries the code of a capability a policy
# turns on (`capability`): `carries-<capability>`, which the ABI's capability forwards. The
# generated domain of the policy reads it, so a build without the code allows upstream's value
# alone; a feature of its own, because the capability's code is the ABI's, not the session core's.
CARRIER_FEATURE_PREFIX = "carries-"
# The table of a policy that states an original's own value, keyed by the original (`BASE_ABI`):
# zenoh-pico's in every policy, and another's where it is not the policy's `default`. A policy read by more than one ABI is declared at
# one original's behaviour, and each other original's own build (its defconfig, its statement, the
# session an ABI that stands in for it opens, `SessionPolicy::of_original`) has its own.
ORIGINAL_DEFAULT_KEY = "original_default"


# The feature of `wz-session-core` a build has when it serves the ABI that stands in for an
# original (`original-<original>`), which that ABI's crate turns on in every build: the generated
# domain of a policy that original's own build gives another value keeps that value beside the
# build's defaults (`rust_domain_keeping`), so a build that keeps only its defaults still opens
# the ABI's sessions at it (`SessionPolicy::of_original`).
ORIGINAL_FEATURE_PREFIX = "original-"


def original_feature(original: str) -> str:
    """The `wz-session-core` feature of a build that serves the ABI standing in for `original`."""
    return f"{ORIGINAL_FEATURE_PREFIX}{original}"


def carrier_feature(pol: dict) -> str | None:
    """The `wz-session-core` feature a build has when it carries the code `pol` turns on, or None
    for a policy no capability carries."""
    cid = pol.get("capability")
    return f"{CARRIER_FEATURE_PREFIX}{cid}" if cid is not None else None


def original_policy_default(pol: dict, original: str) -> str:
    """The value `original`'s own default build gives `pol`: the policy's `default`, unless the
    policy states that original's own (`ORIGINAL_DEFAULT_KEY`)."""
    return (pol.get(ORIGINAL_DEFAULT_KEY) or {}).get(original, pol["default"])


def own_build_policy_value(pol: dict, original: str, caps_on: set[str]) -> str:
    """The value a build of `original`'s own, whose capabilities on are `caps_on`, runs `pol` at:
    its own value (`original_policy_default`), except a policy carried by a capability the build
    lacks, which has only the value that runs none of its code there (`built_default`), and one
    a capability of the build brings
    (`brought_by`), which the original's switch of that capability turns on in every session. zenoh-pico refuses empty TLS roots, and its default
    build, which has no TLS link, runs no such refusal."""
    cap = pol.get("capability")
    if cap is not None and cap not in caps_on:
        return built_default(pol, False)
    if caps_on & set(pol.get("brought_by", ())):
        return "on"
    return original_policy_default(pol, original)


def header_policy_value(pol: dict, features: list[str]) -> str:
    """The value the pico drop-in built from a zenoh-pico header runs `pol` at, the build's
    `features` read from the header: a carried policy is on where the header turns its
    capability on and nothing in the build selects the policies after it
    (`POLICY_SELECTION_CAPS`), as zenoh-pico built with that switch behaves and as the Kconfig
    resolves the same choices (`policy_kconfig`); every other policy is zenoh-pico's own
    (`original_policy_default`), except a carried one whose capability the header leaves off,
    which a build without its code runs at its default (`own_build_policy_value`)."""
    cap = pol.get("capability")
    if cap is not None and cap in features and not set(POLICY_SELECTION_CAPS) & set(features):
        return "on"
    return own_build_policy_value(pol, "zenoh-pico", set(features))


def policy_defaults_only(env: dict[str, str], no_os: bool, selects: bool = True) -> bool:
    """Whether an allowance `env` does not state keeps only the policy's default: what
    `WZ_POLICY_DOMAINS` states, else whether the build's target has no operating system (`no_os`)
    or nothing in the build selects a policy after it (`not selects`, a build without
    `POLICY_SELECTION_FEATURE`), as `policy_defaults_only` of `wz-session-core` decides it in
    the build."""
    text = env.get(POLICY_DOMAINS_ENV)
    if text is None:
        return no_os or not selects
    if text not in ("full", "defaults"):
        raise ValueError(f"{POLICY_DOMAINS_ENV} is neither `full` nor `defaults` ({text})")
    return text == "defaults"


def policy_domain(pol: dict, env: dict[str, str], no_os: bool = False,
                  selects: bool = True, carried: bool = True,
                  originals: tuple[str, ...] = ()) -> list[str]:
    """The values of `pol` a build whose environment states `env` allows, in the declaration's
    order: one whose `WZ_POLICY_<NAME>_ALLOWS_<VALUE>` is `on` is allowed and `off` leaves it out.
    One it does not state is allowed, except where `policy_defaults_only` holds (a target with no
    operating system, `no_os`, a build where nothing selects a policy, `not selects`, or
    `WZ_POLICY_DOMAINS=defaults`): then only the default is. A policy only the build decides
    (`binding = "build"`) is one nothing selects after the build in any build, so its unstated
    allowances keep its default alone unless `WZ_POLICY_DOMAINS=full`. The value `package` is allowed
    only where its allowance is `on` or it is the default, in every build. A policy that turns on what a
    capability carries (`capability`) allows its first value, the one that runs none of the
    capability's code, alone in a build that does not carry it (`not carried`), and an allowance
    `on` of another value is refused, as
    `Domain::from_stated_carried` refuses it. The own value of each original of `originals`
    (`own_defaults`), the originals whose ABI the build serves, is kept beside them where the
    environment states nothing of the policy and nothing of that value's allowance, and the build
    carries the policy's capability, as `Domain::keeping` keeps it. The
    build's default (its `WZ_POLICY_<NAME>`, else `unstated_build_default`: the own value of the one
    original it serves for a policy only the build decides, so its domain is that value alone, else
    `built_default`) must be one of them; a domain without it is refused here, as the generated
    module's constant refuses it in the build."""
    default = env.get(pol["kconfig"], unstated_build_default(pol, env, carried, originals))
    defaults_only = policy_defaults_only(env, no_os, selects and pol.get("binding") != BUILD_BINDING)
    allowed: list[str] = []
    for value in policy_values(pol):
        name = policy_allows_symbol(pol, value)
        unstated = "off" if (defaults_only or value == PACKAGE_VALUE) and value != default else "on"
        text = env.get(name, unstated)
        if text not in ("on", "off"):
            raise ValueError(f"a WZ_POLICY_*_ALLOWS_* value is neither `on` nor `off` "
                             f"({name}={text})")
        if text == "on":
            allowed.append(value)
    own = own_defaults(pol)
    kept = {own[o] for o in originals if o in own and pol["kconfig"] not in env
            and policy_allows_symbol(pol, own[o]) not in env}
    allowed = [value for value in policy_values(pol) if value in allowed or value in kept]
    if "capability" in pol and not carried:
        codeless = policy_values(pol)[0]
        for value in policy_values(pol)[1:]:
            if env.get(policy_allows_symbol(pol, value)) == "on":
                raise ValueError(f"policy {pol['id']}: {policy_allows_symbol(pol, value)} allows "
                                 f"{value!r}, and the build does not carry capability "
                                 f"{pol['capability']}, whose code it runs")
        allowed = [value for value in allowed if value == codeless]
    if default not in allowed:
        raise ValueError(f"policy {pol['id']}: its default {default!r} is outside the domain the "
                         f"build allows ({', '.join(allowed) or 'no value'})")
    return allowed


FACT_KEYS = {"id", "pico", "c", "holds", "lacks", "help"}
FACT_ABIS = ("pico", "c")


def fact_entry_ok(entry: object) -> bool:
    """A `holds` or `lacks` entry: `<file of this tree> @ <text>`, both halves non-empty."""
    if not isinstance(entry, str) or " @ " not in entry:
        return False
    path, text = entry.split(" @ ", 1)
    return bool(path) and bool(text) and not path.startswith("/")


def validate_facts(facts: list[dict]) -> list[str]:
    """A protocol fact is what a session of an ABI states on the wire that no switch moves
    (deploy/wz-config.toml, "Protocol facts"): a value per ABI that has it, and where this tree
    holds it, as texts that must occur in files of the tree (`holds`) or must not (`lacks`).
    Whether the files still say so is checked by crates/wz-conformance-suite; here only the
    shape."""
    out: list[str] = []
    ids = [f.get("id") for f in facts]
    if len(ids) != len(set(ids)):
        out.append("a protocol fact id is declared twice")
    for fact in facts:
        fid = fact.get("id", "?")
        for key in sorted(set(fact) - FACT_KEYS):
            out.append(f"protocol fact `{fid}`: `{key}` is not a key a protocol fact has")
        if not POLICY_ID_RE.fullmatch(str(fid)):
            out.append(f"protocol fact `{fid}`: an id is lowercase words joined by `-`")
        if not any(abi in fact for abi in FACT_ABIS):
            out.append(f"protocol fact `{fid}`: names a value for no ABI ({', '.join(FACT_ABIS)})")
        for abi in FACT_ABIS:
            if abi in fact and (not isinstance(fact[abi], str) or not fact[abi]):
                out.append(f"protocol fact `{fid}`: its {abi} value is not a non-empty string")
        entries = [e for key in ("holds", "lacks") for e in fact.get(key, [])]
        if not entries:
            out.append(f"protocol fact `{fid}`: names nothing of this tree that holds it "
                       "(`holds`, `lacks`)")
        for entry in entries:
            if not fact_entry_ok(entry):
                out.append(f"protocol fact `{fid}`: {entry!r} is not `<file of this tree> @ <text>`")
        if not isinstance(fact.get("help"), str) or not fact.get("help", "").strip():
            out.append(f"protocol fact `{fid}`: has no help")
    return out


def validate_policies(policies: list[dict], catalog_version: int) -> list[str]:
    """A policy is behaviour upstream does not have, and enters one at a time with its own case:
    it is declared with what each upstream original does, and it defaults to zenoh-pico's own
    value, the core's default (owner, 2026-12-15); an original that runs another value states it
    in `[policy.original_default]`."""
    out: list[str] = []
    ids = [p.get("id") for p in policies]
    if len(ids) != len(set(ids)):
        out.append("a policy id is declared twice")
    for pol in policies:
        pid = pol.get("id", "?")
        for key in sorted(set(pol) - POLICY_KEYS):
            out.append(f"policy `{pid}`: `{key}` is not a key a policy has")
        if not POLICY_ID_RE.fullmatch(str(pid)):
            out.append(f"policy `{pid}`: an id is lowercase words joined by `-`")
            continue
        out += policy_binding_problems(pid, pol)
        kind = pol.get("kind")
        if kind not in POLICY_KINDS:
            out.append(f"policy `{pid}`: kind is {kind!r}, one of {', '.join(POLICY_KINDS)}")
            continue
        if pol.get("kconfig") != f"WZ_POLICY_{snake(pid).upper()}":
            out.append(f"policy `{pid}`: its Kconfig symbol is `{pol.get('kconfig')}`, not "
                       f"WZ_POLICY_{snake(pid).upper()}")
        if kind == "bool":
            if "choices" in pol:
                out.append(f"policy `{pid}`: a bool has no `choices`")
            if "wire_codes" in pol:
                out.append(f"policy `{pid}`: a bool has no `wire_codes`")
        else:
            choices = pol.get("choices")
            if not isinstance(choices, list) or len(choices) < 2:
                out.append(f"policy `{pid}`: a choice has two or more `choices`")
            else:
                if len(choices) != len(set(choices)):
                    out.append(f"policy `{pid}`: a value is listed twice in `choices`")
                for c in choices:
                    if not POLICY_ID_RE.fullmatch(str(c)):
                        out.append(f"policy `{pid}`: the value `{c}` is lowercase words joined by `-`")
                if len({camel(str(c)) for c in choices}) != len(choices):
                    out.append(f"policy `{pid}`: two values name the same Rust variant")
                if pol.get("default") not in choices:
                    out.append(f"policy `{pid}`: default {pol.get('default')!r} is not one of "
                               f"its choices")
                out += wire_code_problems(pid, pol, choices)
        out += package_item_problems(pid, pol)
        if not isinstance(pol.get("upstream"), str) or not pol["upstream"].strip():
            out.append(f"policy `{pid}`: it does not say what upstream does; a behaviour that "
                       "departs from no upstream behaviour is a capability or a defect, not a policy")
        if not isinstance(pol.get("since"), int) or not 1 <= pol["since"] <= catalog_version:
            out.append(f"policy `{pid}`: `since` is the catalogue version in force when it was "
                       f"added, an integer from 1 to {catalog_version}")
        if not isinstance(pol.get("help"), str) or not pol["help"].strip():
            out.append(f"policy `{pid}`: it has no help")
        elif "\n\n" in pol["help"].strip():
            out.append(f"policy `{pid}`: its help is more than one paragraph")
        elif re.search(r"\[`|crate::", pol["help"]):
            out.append(f"policy `{pid}`: its help names Rust items; it is written for a deployer")
    return out


def package_item_problems(pid: str, pol: dict) -> list[str]:
    """A policy with the value `package` names in `package_item` the item of the package face a
    session of that value takes its answer from, and no other policy names one. The value is no
    `default` and no original's own (`original_default`): a build that links no package has no
    answer to run. A capability may carry such a policy: it carries the act wz performs on the
    package's answer, and a build without it keeps the first value alone, `package` among the
    values it leaves out (`policy_domain`)."""
    where = f"policy `{pid}`"
    choices = pol.get("choices")
    offered = isinstance(choices, list) and PACKAGE_VALUE in choices
    if not offered:
        if PACKAGE_ITEM_KEY in pol:
            return [f"{where}: `{PACKAGE_ITEM_KEY}` is stated only by a choice with the value "
                    f"`{PACKAGE_VALUE}`"]
        return []
    out: list[str] = []
    item = pol.get(PACKAGE_ITEM_KEY)
    if not isinstance(item, str) or not PACKAGE_ITEM_RE.fullmatch(item):
        out.append(f"{where}: its value `{PACKAGE_VALUE}` names no item of the package face in "
                   f"`{PACKAGE_ITEM_KEY}` ({item!r})")
    own = pol.get(ORIGINAL_DEFAULT_KEY)
    if pol.get("default") == PACKAGE_VALUE or (isinstance(own, dict) and PACKAGE_VALUE in own.values()):
        out.append(f"{where}: `{PACKAGE_VALUE}` is its default or an original's own value, and a build "
                   "that links no package has no answer to run")
    return out


def wire_code_problems(pid: str, pol: dict, choices: list) -> list[str]:
    """A choice whose values a peer reads as codes on the wire may state them in `wire_codes`,
    one code for each of its choices: its enum then holds each value at its code, so a value
    becomes its wire byte by its discriminant, and a domain finds a value by its place among the
    choices apart from that (`position`). Only a policy a peer sees has codes."""
    if "wire_codes" not in pol:
        return []
    where = f"policy `{pid}`"
    codes = pol["wire_codes"]
    if pol.get("wire") == "none":
        return [f"{where}: `wire_codes` is stated only by a policy a peer sees; its `wire` is "
                "'none'"]
    if not isinstance(codes, dict) or sorted(codes) != sorted(str(c) for c in choices):
        return [f"{where}: `wire_codes` gives each of its choices one code, and nothing else"]
    values = list(codes.values())
    if not all(isinstance(v, int) and not isinstance(v, bool) and 0 <= v <= 255 for v in values):
        return [f"{where}: a wire code is an integer from 0 to 255"]
    if len(set(values)) != len(values):
        return [f"{where}: two of its choices have the same wire code"]
    return []


def original_default_problems(pid: str, pol: dict, cap_abis: dict[str, list]) -> list[str]:
    """What is wrong with a policy's `original_default`: a table of an original (`BASE_ABI`) to
    the value its own build gives the policy, one of the policy's values; zenoh-pico's the
    `default`, which is the core's default (zenoh-pico's is stated in every policy,
    `pico_statement_findings`), and zenoh's or zenoh-c's not the `default`; a value of a carried
    policy other than its first, which a build without the capability runs (`built_default`),
    only for an original whose ABI the capability reaches (`cap_abis`, each capability's
    `abis`)."""
    if ORIGINAL_DEFAULT_KEY not in pol:
        return []
    where = f"policy `{pid}`"
    own = pol[ORIGINAL_DEFAULT_KEY]
    if not isinstance(own, dict) or not own:
        return [f"{where}: `{ORIGINAL_DEFAULT_KEY}` is a table of an original to its own value"]
    values = (["off", "on"] if pol.get("kind") == "bool"
              else [str(c) for c in pol.get("choices", [])])
    out: list[str] = []
    for original, value in sorted(own.items()):
        if original not in BASE_ABI:
            out.append(f"{where}: `{ORIGINAL_DEFAULT_KEY}` names {original!r}, which is no "
                       f"original ({', '.join(BASE_ABI)})")
        elif value not in values:
            out.append(f"{where}: {original}'s value {value!r} is not one of its values")
        elif value == pol.get("default") and original != "zenoh-pico":
            out.append(f"{where}: {original}'s value is its `default`; state it only where "
                       f"{original}'s own build differs")
        elif value != pol.get("default") and original == "zenoh-pico":
            out.append(f"{where}: zenoh-pico's value is {value!r} and its `default` "
                       f"{pol.get('default')!r}; the default is zenoh-pico's own value, and an "
                       "original that runs another states it here")
        elif ("capability" in pol and value != values[0]
              and BASE_ABI[original] not in cap_abis.get(pol["capability"], [])):
            out.append(f"{where}: {original}'s value is {value}, and capability "
                       f"{pol['capability']!r} does not reach its ABI ({BASE_ABI[original]})")
    return out


# A code span of a policy's `upstream` note, and an original named in the note's prose. A name is
# read outside code spans alone, so a citation's path (`zenoh/src/...`) names no original.
_NOTE_SPAN = re.compile(r"`([^`]*)`")
_NOTE_HELD_SPAN = re.compile(r"\x00(\d+)\x00")
_NOTE_ORIGINAL = re.compile(
    rf"(?<![\w/.-])({'|'.join(sorted(map(re.escape, BASE_ABI), key=len, reverse=True))})(?![\w/-])")


def note_original_value_problems(pid: str, pol: dict) -> list[str]:
    """What a policy's `upstream` note says an original runs, against the value its own build
    gives the policy (`original_policy_default`). A sentence of the note that names one of the
    policy's values in a code span says that each original it names outside its code spans runs
    that value; a sentence that names a value other than the `default` names the original that
    runs it, and names one value, so the original it speaks of is plain. An original's behaviour
    is then stated where its defconfig, its statement and its ABI's sessions read it
    (`ORIGINAL_DEFAULT_KEY`), and not in prose alone."""
    note, values = pol.get("upstream"), policy_values(pol)
    if not isinstance(note, str) or pol.get("default") not in values:
        return []
    where = f"policy `{pid}`"
    spans: list[str] = []

    def hold(match: re.Match) -> str:
        spans.append(match.group(1))
        return f"\x00{len(spans) - 1}\x00"

    out: list[str] = []
    for sentence in re.split(r"(?<=\.)\s+", _NOTE_SPAN.sub(hold, note)):
        named = [spans[int(i)] for i in _NOTE_HELD_SPAN.findall(sentence)]
        said = [v for v in values if v in named]
        if not said:
            continue
        if len(said) > 1:
            out.append(f"{where}: one sentence of its upstream note names "
                       f"{' and '.join(f'`{v}`' for v in said)}; a sentence names one value, so "
                       "the original it is said of is plain")
            continue
        value = said[0]
        prose = _NOTE_HELD_SPAN.sub(" ", sentence)
        originals = [o for o in BASE_ABI if o in {m.group(1) for m in _NOTE_ORIGINAL.finditer(prose)}]
        if value != pol["default"] and not originals:
            out.append(f"{where}: its upstream note names `{value}`, which is not its default, and "
                       "no original that runs it; a value other than the default is an original's "
                       f"own, named with it and stated in `[policy.{ORIGINAL_DEFAULT_KEY}]`")
        for original in originals:
            own = original_policy_default(pol, original)
            if own != value:
                out.append(f"{where}: its upstream note says {original} runs `{value}`, and "
                           f"{original}'s own value is `{own}`; state {original}'s own value in "
                           f"`[policy.{ORIGINAL_DEFAULT_KEY}]`")
    return out


PROFILE_KEYS = {"id", "help", "policies"}
# The profile that states every policy at its `default`, zenoh-pico's own value.
STANDARD_PROFILE = "standard"
# The version of the document's format the readers read, and the values of `zext/transport`, the
# first the one a document that states none opens on: `DOCUMENT_VERSION` and `DocumentTransport`
# of crates/wz-session-core/src/policy_document.rs, which refuse any other.
DOCUMENT_VERSION = 1
DOCUMENT_TRANSPORTS = ("system", "application")


def validate_profiles(profiles: list[dict], policies: list[dict]) -> list[str]:
    """A profile is a named set of policy values a run-time document starts from (`zext/profile`):
    each value is one the declaration gives its policy, and no policy the build alone decides is
    in it. Whether the build's domain allows a value is the open's question, not this one. Every
    profile states every policy a document may state, so a document that names one opens the same
    session whatever defaults its build states, and a policy declared later reaches a profile only
    as a value that profile states; `standard` states each at its `default`."""
    out: list[str] = []
    ids = [p.get("id") for p in profiles]
    if len(ids) != len(set(ids)):
        out.append("a profile id is declared twice")
    by_id = {p.get("id"): p for p in policies}
    for prof in profiles:
        name = prof.get("id", "?")
        where = f"profile `{name}`"
        for key in sorted(set(prof) - PROFILE_KEYS):
            out.append(f"{where}: `{key}` is not a key a profile has")
        if not POLICY_ID_RE.fullmatch(str(name)):
            out.append(f"{where}: an id is lowercase words joined by `-`")
        if name in BASE_ABI:
            out.append(f"{where}: `{name}` names the profile of that original, which the build "
                       f"writes from each policy's value in its own build")
        help_text = prof.get("help")
        if not isinstance(help_text, str) or not help_text.strip():
            out.append(f"{where}: it has no help")
        elif "\n\n" in help_text.strip():
            out.append(f"{where}: its help is more than one paragraph")
        elif re.search(r"\[`|crate::", help_text):
            out.append(f"{where}: its help names Rust items; it is written for a deployer")
        stated = prof.get("policies")
        if not isinstance(stated, dict):
            out.append(f"{where}: states its values in a `[profile.policies]` table")
            continue
        for pid, value in stated.items():
            pol = by_id.get(pid)
            if pol is None:
                out.append(f"{where}: `{pid}` is not a declared policy")
                continue
            if pol.get("binding") == "build":
                out.append(f"{where}: `{pid}` is decided by the build alone, so no profile states it")
            if pol.get("kind") == "bool":
                values = ["off", "on"]
            elif isinstance(pol.get("choices"), list):
                values = list(pol["choices"])
            else:
                continue
            if not isinstance(value, str) or value not in values:
                out.append(f"{where}: {value!r} is not a value of `{pid}` ({', '.join(values)})")
        missing = [p.get("id") for p in policies
                   if p.get("binding") != "build" and p.get("id") not in stated]
        if missing:
            out.append(f"{where}: states every policy a document may state, and leaves out "
                       f"{', '.join(str(m) for m in missing)}")
        if name == STANDARD_PROFILE:
            for pid, value in stated.items():
                pol = by_id.get(pid)
                if pol is not None and value != pol.get("default"):
                    out.append(f"{where}: states `{pid}` = {value!r}, and its default, "
                               f"zenoh-pico's own value, is {pol.get('default')!r}")
    return out


# ---------------------------------------------------------------------------------------------
# the capability graph
# ---------------------------------------------------------------------------------------------


def default_on(cap: dict, abi: str) -> bool:
    """Whether a build of `abi` that names nothing has the capability: on unless declared `off`,
    or unless `default_off_abis` names that ABI."""
    if abi in cap.get("default_off_abis", []):
        return False
    return cap.get("default", "on") == "on"


def abi_default_caps(caps: dict, abi: str) -> set[str]:
    """The capabilities a build of `abi` that names nothing has: those on by default there
    (`default_on`) and what they imply. A capability a provider brings is off by default
    (`provider_findings`) and is on there exactly where a provider of it is. A row the
    validation refuses for its keys (`implies` missing, an id not declared) is read as far as it
    goes, so that refusal is the one reported."""
    out = {cid for cid, cap in caps.items() if abi in cap.get("abis", []) and default_on(cap, abi)}
    stack = list(out)
    while stack:
        for dep in caps[stack.pop()].get("implies", []):
            if dep in caps and dep not in out:
                out.add(dep)
                stack.append(dep)
    return out


# The ABI whose default a generated Kconfig file states. A Zephyr or Linux image built from the
# Kconfig tree is a pico ABI node, so the Kconfig default of a capability is the pico ABI's, and
# an original's defconfig is the difference from that same default.
KCONFIG_ABI = "pico"


def kconfig_original() -> str:
    """The original whose own default build every default of the Kconfig is: `KCONFIG_ABI`'s."""
    return ORIGINAL_OF_ABI[KCONFIG_ABI]


def kconfig_default_on(cap: dict) -> bool:
    """The Kconfig default of `cap`: what a `KCONFIG_ABI` build that names nothing has of it, which
    is nothing of a capability that ABI does not export. Another ABI's own default comes with its
    original's defconfig."""
    return KCONFIG_ABI in cap.get("abis", []) and default_on(cap, KCONFIG_ABI)


def closure(caps: dict, on: set[str]) -> set[str]:
    """`on` plus everything it implies, transitively."""
    out = set(on)
    stack = list(on)
    while stack:
        for dep in caps[stack.pop()]["implies"]:
            if dep not in out:
                out.add(dep)
                stack.append(dep)
    return out


CONFIG_RE = re.compile(r"^\s*CONFIG_(WZ_CAP_[A-Z0-9_]+)\s*=\s*y\s*$")
DEFINE_RE = re.compile(r"^\s*#\s*define\s+(Z_FEATURE_[A-Z0-9_]+)\s+([01])\b")
# pico writes one switch, `Z_FEATURE_UNSTABLE_API`, through `#cmakedefine`: a bare `#define`
# when it is on and `/* #undef ... */` when it is off, and its headers test it with `#ifdef`.
BARE_DEFINE_RE = re.compile(r"^\s*#\s*define\s+(Z_FEATURE_[A-Z0-9_]+)\s*(?://.*|/\*.*)?$")
UNDEF_RE = re.compile(r"^\s*/\*\s*#\s*undef\s+(Z_FEATURE_[A-Z0-9_]+)\s*\*/")
# The macro a rendered pico header states a capability of wz's own with, as pico states its own
# switches: `#define ZEXT_FEATURE_<ID> 0|1` (`wz_feature_macro`).
ZEXT_FEATURE_PREFIX = "ZEXT_FEATURE_"
ZEXT_DEFINE_RE = re.compile(r"^\s*#\s*define\s+(ZEXT_FEATURE_[A-Z0-9_]+)\s+([01])\b")
ZEXT_FEATURE_TOKEN_RE = re.compile(r"\bZEXT_FEATURE_[A-Z0-9_]+\b")
# The name a rendered pico header states each limit's value in the build by.
ZEXT_LIMIT_PREFIX = "ZEXT_LIMIT_"
ZEXT_LIMIT_DEFINE_RE = re.compile(r"^\s*#\s*define\s+(ZEXT_LIMIT_[A-Z0-9_]+)\b", re.M)
ZEXT_LIMIT_TOKEN_RE = re.compile(r"\bZEXT_LIMIT_[A-Z0-9_]*[A-Z0-9]\b")

#: wz's test hooks, the doors of `crates/wz-capi-core/include/zext_testing.h` (rule H4 of
#: docs/design/zext-conventions.md): every capability of a test door implies it, and no release has it.
TEST_DOORS = "testing-doors"
#: The profiles of the libraries a release ships and of their like-for-like twins
#: (`pico_windows_package.py` `RELEASE_PROFILES`, `LIKE_PROFILE`, `THREAD_ARMS`).
RELEASE_PICO_PROFILES = ("host-peer-ext-admin", "host-peer-ext-admin-st", "host-peer-admin",
                         "host-peer-admin-st")
#: The profile of the host comparison (one job, a client that asks queries, in four implementations)
#: and the features of the zenoh-c library it is (`comparison_profile_findings`).
COMPARISON_PROFILE = ("host-client-tcp-query", ("os-host", "query"))


#: The capability every secure link provides (its row's `provided_by`): a library whose features
#: have it carries TLS.
SECURE_LINK_CAPABILITY = "tls-empty-roots-refused"


def holds_pico_own_policies(name: str, features: list[str]) -> bool:
    """Whether the pico library of the profile `name`, built with `features`, runs every policy
    it carries at zenoh-pico's own value (`pico_own_policy_findings`): a library a release ships
    or its twin (`RELEASE_PICO_PROFILES`), and every library that carries TLS
    (`SECURE_LINK_CAPABILITY`), whose secure link keeps the safe side zenoh-pico's preset takes."""
    return name in RELEASE_PICO_PROFILES or SECURE_LINK_CAPABILITY in features


def pico_own_policy_findings(decl: dict, kconf, features: list[str]) -> list[str]:
    """Each policy a library of the pico ABI that holds zenoh-pico's own values
    (`holds_pico_own_policies`), configured as `kconf` and built with `features`, carries at
    another value than zenoh-pico's own (`own_build_policy_value`): a session of such a library
    behaves as zenoh-pico's does until the program states otherwise (owner, 2026-12-03), so its
    build runs, and its statement names, zenoh-pico's own value of each, a policy whose code the
    build lacks at its default."""
    have = set(features)
    out: list[str] = []
    for pol in decl["policies"]:
        own = own_build_policy_value(pol, "zenoh-pico", have)
        value = resolved_policy(kconf, pol)
        if value != own:
            out.append(f"policy {pol['id']} is {value} in this library and {own} in "
                       "zenoh-pico's own build")
    return out


def release_test_door_findings(decl: dict, profiles: dict[str, str]) -> list[str]:
    """What would put a test door into a release: `TEST_DOORS` not declared, a capability that
    reaches it (it among them) on in a build that names nothing or in an original's default build,
    which a profile's `# base:` starts from, and a release profile (`profiles`, its name to its
    text) that turns one of them on. A capability reaches it when it is in what that one implies."""
    caps = decl["caps"]
    if TEST_DOORS not in caps:
        return [f"`{TEST_DOORS}`, the capability of wz's test doors, is not declared"]
    reaching = sorted(cid for cid in caps if TEST_DOORS in closure(caps, {cid}))
    out = [f"`{cid}` reaches `{TEST_DOORS}` and is on in a build that names nothing: a test "
           "door is in no default build" for cid in reaching
           if any(default_on(caps[cid], abi) for abi in caps[cid]["abis"])]
    out += [f"`{cid}` reaches `{TEST_DOORS}` and is on in the default build of "
            f"{', '.join(caps[cid]['upstream_on'])}: a test door is in no original's build"
            for cid in reaching if caps[cid].get("upstream_on")]
    symbols = {caps[cid]["kconfig"]: cid for cid in reaching}
    for name, text in sorted(profiles.items()):
        for line in text.splitlines():
            match = CONFIG_RE.match(line)
            if match and match.group(1) in symbols:
                out.append(f"release profile {name} turns on `{symbols[match.group(1)]}`, which "
                           f"reaches `{TEST_DOORS}`: a test door is in no release")
    return out


#: The pico features of a library with `std`: `host-std`, the opt-in that makes the host's library
#: one, and what is built only beside it (the `quic/` link, whose connections are quinn's over the
#: host's sockets in `wz-link-quic`). No library a release ships carries one, as the cooperative
#: library of a release is one without `std` (docs/size/win-budget/std-heap.md, S1).
STD_ONLY_PICO_FEATURES = ("host-std", "transport-link-quic")


def release_std_only_findings(features: dict[str, list[str]], table: dict) -> list[str]:
    """What would put a feature of `STD_ONLY_PICO_FEATURES` into a release: one the crate's feature
    table (`table`) does not have, so the guard names nothing, and a release profile (`features`,
    its name to the pico features its configuration resolves to) whose build turns one on, named
    or reached through another feature (`enabled_features`)."""
    out = [f"`{feat}` is no feature of wz-capi-pico: the guard of the release libraries names a "
           "feature the crate does not have" for feat in STD_ONLY_PICO_FEATURES if feat not in table]
    for name, feats in sorted(features.items()):
        on = enabled_features(table, feats)
        out += [f"release profile {name} builds the pico library with `{feat}`, whose code links "
                "`std`: a release library has none, so the feature is a host build's opt-in"
                for feat in STD_ONLY_PICO_FEATURES if feat in on]
    return out


def pico_flag_states(text: str) -> tuple[set[str], set[str]]:
    """The pico switches a header turns on, and those it states off (`0`, or `#cmakedefine`'s
    `/* #undef */`). A switch it does not mention is in neither."""
    on: set[str] = set()
    off: set[str] = set()
    for line in text.splitlines():
        d = DEFINE_RE.match(line)
        if d:
            (on if d.group(2) == "1" else off).add(d.group(1))
            continue
        b = BARE_DEFINE_RE.match(line)
        if b:
            on.add(b.group(1))
            continue
        u = UNDEF_RE.match(line)
        if u:
            off.add(u.group(1))
    return on, off


ZENOH_C_DROP_IN = "wz-capi-c/"
MACRO_DEFINE_RE = re.compile(r"^\s*#\s*define\s+(Z_FEATURE_[A-Z0-9_]+)\b")


def drop_in_arm(decl: dict, text: str) -> list[str]:
    """The wz-capi-c features that select the ABI arm a program compiled against this installed
    zenoh-c's `zenoh_configure.h` needs, added to the drop-in's default build.

    zenoh-c writes one `#define Z_FEATURE_*` per cargo feature it was built with, and two of
    them move the C types a program allocates (the unstable API and shared memory). The rows that
    name a macro are those; each turns its drop-in feature on when the header states the switch,
    or when it does not where the row's sense is inverse. The arm is selected by ADDITION to the
    default, which sits at the origin of both axes (open-debt item 616, held by
    `zenoh_c_archive_arm.py`): a selection by subtraction would be handed the default back by any
    dependent that enables it. A link or a handshake zenoh-c was built without moves no type, so
    the drop-in keeps its own defaults for them.
    """
    defined = zenoh_c_header_macros(text)
    out: list[str] = []
    for row in decl["switches"]:
        if row.get("original") != "zenoh-c" or "macro" not in row:
            continue
        if (row["macro"] in defined) != (row.get("sense") == "inverse"):
            out.append(row["anchor"].removeprefix(ZENOH_C_DROP_IN))
    return out


def zenoh_c_header_macros(text: str) -> set[str]:
    """The `Z_FEATURE_*` switches an installed zenoh-c's `zenoh_configure.h` states on."""
    return {m.group(1) for line in text.splitlines() if (m := MACRO_DEFINE_RE.match(line))}


def drop_in_capabilities(decl: dict, text: str) -> list[str]:
    """The capabilities the zenoh-c this `zenoh_configure.h` belongs to was built with beyond its
    layout: those a row `carries` whose switch the header states on, in the declaration's order.
    zenoh-c's `unstable` builds the advanced publisher and subscriber with the unstable layout
    (`src/lib.rs` @ `mod advanced_publisher;`, under `#[cfg(feature = "unstable")]`), which the
    drop-in exports only with its `advanced` capability; the arm alone would hand a program
    compiled against that header a library without the doors it names."""
    defined = zenoh_c_header_macros(text)
    out: list[str] = []
    for row in decl["switches"]:
        if row.get("original") == "zenoh-c" and row.get("macro") in defined:
            out += [cid for cid in row.get("carries", []) if cid not in out]
    return out


def drop_in_features(decl: dict, text: str) -> str:
    """The arm (`drop_in_arm`) and the capabilities (`drop_in_capabilities`) a header selects, as
    cargo arguments, each feature qualified by its package so the same words serve a build of
    wz-capi-c alone and one of several packages; empty for the default build."""
    added = drop_in_arm(decl, text) + drop_in_capabilities(decl, text)
    return f"--features {','.join(ZENOH_C_DROP_IN + f for f in added)}" if added else ""


def drop_in_forms(decl: dict, table: dict) -> list[tuple[str, str]]:
    """Every build of the zenoh-c drop-in a program's header can select, on the ABI's engine: for
    each set of the zenoh-c macros a row names, the features `drop_in_arm` and
    `drop_in_capabilities` add for a header that states exactly that set, over the engine's
    default (`default_on_engine`, `table` the manifest's `[features]`). Each as its name, the
    engine and what the header added, and its cargo arguments, once per distinct build: what a lane
    compiles so no combination a header turns on first meets the compiler in an installed
    zenoh-c's build."""
    macros = sorted({row["macro"] for row in decl["switches"]
                     if row.get("original") == "zenoh-c" and "macro" in row})
    out: list[tuple[str, str]] = []
    seen: set[str] = set()
    for engine in C_ENGINES:
        base = default_on_engine(table, engine)
        for subset in range(1 << len(macros)):
            text = "".join(f"#define {m}\n" for i, m in enumerate(macros) if subset >> i & 1)
            added = drop_in_arm(decl, text) + drop_in_capabilities(decl, text)
            args = cargo_args_of(base + [f for f in added if f not in base])
            if args in seen:
                continue
            seen.add(args)
            words = [f.removeprefix("zenoh-c-") for f in added] or ["default"]
            out.append((".".join([engine] + words), args))
    return out


def pico_header_conflicts(decl: dict, abi: str, text: str) -> list[str]:
    """Capabilities a pico header states off that the ones it turns on imply in wz.

    wz's capability graph can need more than pico does for the same switch: the advanced plane
    implies the unstable API, which pico's CMake does not force for the advanced subscription. A
    build that added the implied capability would change the option struct layouts the program
    was compiled against, so the header is refused rather than built differently from its own
    statement."""
    caps = decl["caps"]
    on = read_config(decl, text)
    flags_on, flags_off = pico_flag_states(text)
    wz_stated = wz_feature_states(text)
    out: list[str] = []
    for cid in sorted(closure(caps, on) - on):
        if abi not in caps[cid]["abis"]:
            continue
        macro = wz_feature_macro(cid)
        if macro in wz_stated:
            # A capability its own macro states (one of wz's own, or one whose switch the
            # platform's port has not) is stated off by that macro at 0, whatever its switches.
            flags = [macro] if wz_stated[macro] == 0 else []
        else:
            flags, _ = pico_switches(decl, cid)
            if not (flags and all(f in flags_on | flags_off for f in flags)):
                flags = []
        if flags:
            askers = sorted(x for x in on if cid in closure(caps, {x}) and x != cid)
            out.append(f"the header states {cid} off ({', '.join(flags)}), and {', '.join(askers)}, "
                       f"which it turns on, implies it in wz")
    return out


def read_config(decl: dict, text: str) -> set[str]:
    """The capabilities a `.config` or pico header turns ON. Unmentioned in a `.config` means off.

    A capability's pico switches are the `maps` rows to it (`pico_switches`): it is on when one
    of them is (the advanced plane, which either advanced switch asks for), or when all are where
    it says so (the multicast transport, which pico has only with its group link). One no row
    reaches is on when every switch of its `pico_flags_all` is (the liveliness get exists where
    pico has both the liveliness and the query plane). A capability the header states by its
    `ZEXT_FEATURE_*` macro is as the macro says, whatever its switches: one of wz's own, which no
    switch states, and one whose switch the port of the header's platform has not, which the
    header states at 0 (`wz_own_header_features`). One zenoh-pico has with no switch, which no
    macro states either, is on in a header that states a zenoh-pico switch: the header is of a
    zenoh-pico build, which has it whatever it is configured with (`pico_unswitched_caps`).
    """
    by_kconfig = {c["kconfig"]: cid for cid, c in decl["caps"].items()}
    on: set[str] = set()
    for line in text.splitlines():
        m = CONFIG_RE.match(line)
        if m and m.group(1) in by_kconfig:
            on.add(by_kconfig[m.group(1)])
    flags_on, flags_off = pico_flag_states(text)
    for cid in decl["caps"]:
        flags, combine = pico_switches(decl, cid)
        if flags and (all if combine == "all" else any)(f in flags_on for f in flags):
            on.add(cid)
    if flags_on or flags_off:
        on |= pico_unswitched_caps(decl)
    wz_stated = wz_feature_states(text)
    for cid in decl["caps"]:
        stated = wz_stated.get(wz_feature_macro(cid))
        if stated == 1:
            on.add(cid)
        elif stated == 0:
            on.discard(cid)
    return on


def pico_unswitched_caps(decl: dict) -> set[str]:
    """The capabilities of the pico ABI that zenoh-pico's own build has with no switch to leave
    them out (`upstream_on` names zenoh-pico, `pico_switches` is empty): behaviours of its
    transport, such as the Close its lease task sends, that every zenoh-pico build carries. A
    header zenoh-pico's own build installs states them by nothing and is a build that has them;
    a header of wz's states each by its `ZEXT_FEATURE_*` macro (`wz_own_header_features`)."""
    return {cid for cid in decl["order"]
            if "pico" in decl["caps"][cid]["abis"]
            and upstream_default(decl["caps"][cid], "zenoh-pico") is True
            and not pico_switches(decl, cid)[0]}


def features_for(decl: dict, abi: str, on: set[str]) -> list[str]:
    """The `--features` list of `abi` for the capabilities `on`, implications included.

    A capability a provider brings (`provided_by`) carries no code of its own, so one asked with
    none of its providers is refused by name (C9): a pico header that states its zenoh-pico switch
    alone would otherwise build a library with the switch on and no link behind it, which the
    crate refuses only at its compile (`compile_error!`, the last guard). A capability that rides on others (`rides_on_any`) builds its code only beside one of them, so
    one asked with none of its hosts is refused by name as well: alone it would build a library
    with nothing of it."""
    have = closure(decl["caps"], on)
    for cid in decl["order"]:
        providers = decl["caps"][cid].get("provided_by")
        if cid in have and providers and not set(providers) & have:
            flags, _ = pico_switches(decl, cid)
            asked = " or ".join([*flags, decl["caps"][cid]["kconfig"]])
            ways = "; ".join(f"{p}: {wz_feature_macro(p)} 1 in a pico header, "
                             f"CONFIG_{decl['caps'][p]['kconfig']}=y in a configuration"
                             for p in providers)
            raise PresetError(f"`{cid}` is asked for ({asked}) and nothing provides it: it carries "
                              f"no code of its own, so turn a provider on with it ({ways})")
        hosts = decl["caps"][cid].get("rides_on_any")
        if cid in have and hosts and not set(hosts) & have:
            flags, _ = pico_switches(decl, cid)
            asked = " or ".join([*flags, decl["caps"][cid]["kconfig"]])
            ways = "; ".join(f"{h}: {wz_feature_macro(h)} 1 in a pico header, "
                             f"CONFIG_{decl['caps'][h]['kconfig']}=y in a configuration" for h in hosts)
            raise PresetError(f"`{cid}` is asked for ({asked}) with none of the capabilities it rides "
                              f"on: its code is built only beside one of them, so alone it builds "
                              f"nothing; turn one on with it ({ways})")
    mine = [cid for cid in decl["order"] if abi in decl["caps"][cid]["abis"] and cid in have]
    return list(decl["base"][abi]) + mine


def engine_provided(decl: dict, on: set[str]) -> set[str]:
    """A pico header's capabilities `on`, with the provider of each provided capability
    (`provided_by`) that the header states by its zenoh-pico switch alone: zenoh-pico has one
    channel for such a link (`Z_FEATURE_LINK_TLS` is its TLS over Mbed TLS), and so has the pico
    crate's engine, the cooperative one, whose provider is the one capability `provided_by` names.
    A capability whose provider is already on, or that names more than one, is left as it was,
    for `features_for` to judge."""
    on = set(on)
    have = closure(decl["caps"], on)
    for cid in decl["order"]:
        providers = decl["caps"][cid].get("provided_by")
        if cid not in have or not providers or set(providers) & have:
            continue
        if len(providers) == 1:
            on.add(providers[0])
    return on


def cargo_args(decl: dict, abi: str, on: set[str]) -> str:
    return cargo_args_of(features_for(decl, abi, on))


def original_features(original: str) -> list[str]:
    """The feature list of an upstream original's own default build in wz: its defconfig alone,
    resolved strictly, for the ABI it is built through (`BASE_ABI`). A configuration the
    resolution refuses raises PresetError."""
    decl = load_decl()
    return features_for(decl, BASE_ABI[original], resolved_caps(decl, resolve([], original=original)))


def cargo_args_of(feats: list[str]) -> str:
    """The cargo arguments of a build of exactly `feats`."""
    return "--no-default-features" + (f" --features {','.join(feats)}" if feats else "")


#: The feature of the pico and the zenoh-c base that names their engine, the cooperative one on the
#: host's own calls (docs/c-abi-engine-and-memory.md, E1), each ABI's one engine.
BASE_ENGINE_FEATURE = "os-host"


def engine_features(abi: str, base: list[str], feats: list[str], table: dict) -> list[str]:
    """`feats`, `abi`'s list for the capabilities a configuration turns on over the ABI's `base`,
    on the ABI's engine: for the pico ABI the cooperative one, its list with the base's engine
    feature first (`coop_features`) and refused by name where the crate refuses it at its compile
    (`refuse_by_crate`, over the crate's feature table `table`); another ABI's list as it is."""
    if abi != "pico":
        return feats
    return refuse_by_crate(coop_features(feats), table, [BASE_ENGINE_FEATURE], "cooperative")


def axis_option_features(decl: dict, kconf) -> list[str]:
    """The features the chosen option of each global axis names (its `features` key), in declared
    order, each once: a form the configuration chooses that no capability states,
    such as the moment a session's tables take their memory (`table-memory`). An option `kconf`
    does not choose, or whose symbol it lacks (a tree generated before its axis), names none. They
    are the cooperative engine's features of the pico ABI, which the caller adds only there."""
    out: list[str] = []
    for axis in global_axes(decl):
        for option in decl["options"]:
            if option["axis"] != axis["id"]:
                continue
            sym = kconf.syms.get(option["kconfig"])
            if sym is None or sym.tri_value != 2:
                continue
            out += [f for f in option.get("features", []) if f not in out]
    return out


def default_axis_features(decl: dict) -> list[str]:
    """The features the default option of each global axis names, in declared order: what a pico
    build that names nothing has of the axes, as `axis_option_features` reads a configuration that
    chooses nothing."""
    out: list[str] = []
    for axis in global_axes(decl):
        for option in decl["options"]:
            if option["axis"] == axis["id"] and option["id"] == axis["default"]:
                out += [f for f in option.get("features", []) if f not in out]
    return out


def resolved_features(decl: dict, abi: str, kconf) -> list[str]:
    """The `--features` list of `abi` a resolved configuration gives: its capabilities on the
    ABI's engine (`engine_features`). A pico build also names what the global axes' chosen options
    do (`axis_option_features`)."""
    table = manifest_features(MANIFESTS["pico"]) if abi == "pico" else {}
    feats = engine_features(abi, decl["base"][abi],
                            features_for(decl, abi, resolved_caps(decl, kconf)), table)
    return _with_axis_features(decl, abi, kconf, feats)


def configured_features(decl: dict, abi: str, kconf) -> list[str]:
    """`resolved_features` without the crate's refusals (`refuse_by_crate`), read from the
    declaration and `kconf` alone: what a configuration turns on, for a reader that judges that and
    not whether the crate compiles it, so it asks cargo for no manifest."""
    feats = features_for(decl, abi, resolved_caps(decl, kconf))
    return _with_axis_features(decl, abi, kconf, coop_features(feats) if abi == "pico" else feats)


def _with_axis_features(decl: dict, abi: str, kconf, feats: list[str]) -> list[str]:
    if abi == "pico":
        feats += [f for f in axis_option_features(decl, kconf) if f not in feats]
    return feats


#: The engines of the zenoh-c ABI, by the names a lane and a statement use: the cooperative one
#: alone, whose feature is the base's (`BASE_ENGINE_FEATURE`), as the pico ABI's is.
C_ENGINES = ("coop",)


def default_on_engine(table: dict, engine: str) -> list[str]:
    """The features of the zenoh-c ABI's default build on `engine`, `table` the manifest's
    `[features]`: the engine's feature first and then the rest of the default, in the manifest's
    order (`coop_features`). Raises PresetError for an engine the ABI has not."""
    if engine not in C_ENGINES:
        raise PresetError(f"`{engine}` is no engine of the zenoh-c ABI; one of {', '.join(C_ENGINES)}")
    return coop_features(list(table.get("default", [])))


def coop_features(feats: list[str]) -> list[str]:
    """`feats` (a pico arm's list) on the cooperative engine, the pico ABI's one: the base's engine
    feature (`os-host`) first, then the rest in their order, each once."""
    return [BASE_ENGINE_FEATURE] + [f for f in dict.fromkeys(feats) if f != BASE_ENGINE_FEATURE]


# A Rust comment, or a string literal kept whole so a comment marker inside one is not one.
_RUST_COMMENT_OR_STRING = re.compile(r'//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"', re.S)
_CFG_TOKEN = re.compile(r'"[^"]*"|[A-Za-z_][A-Za-z0-9_]*|[(),=]')
_CFG_ATTR = re.compile(r"#\s*\[\s*cfg\s*\(")
_OTHER_ATTR = re.compile(r"#\s*\[[^\]]*\]\s*")
# Matched in place, as `_OTHER_ATTR` is: a match of the text's rest copies that rest.
_ATTR_CLOSE = re.compile(r"\s*\]\s*")
_COMPILE_ERROR = re.compile(r"compile_error\s*!")


def parse_cfg(text: str) -> tuple:
    """The predicate inside a `cfg(...)`, as a tree: `("all"|"any"|"not", [children])`,
    `("kv", key, value)` or `("flag", name)`. A text that is no predicate is a ValueError."""
    toks = _CFG_TOKEN.findall(text)
    pos = 0

    def take(want: str | None = None) -> str:
        nonlocal pos
        if pos >= len(toks) or (want is not None and toks[pos] != want):
            raise ValueError(f"cfg({text}): expected {want or 'a predicate'} at token {pos}")
        pos += 1
        return toks[pos - 1]

    def pred() -> tuple:
        name = take()
        if name in ("all", "any", "not"):
            take("(")
            kids: list[tuple] = []
            while pos < len(toks) and toks[pos] != ")":
                kids.append(pred())
                if pos < len(toks) and toks[pos] == ",":
                    take(",")
            take(")")
            if name == "not" and len(kids) != 1:
                raise ValueError(f"cfg({text}): not() takes one predicate")
            return (name, kids)
        if pos < len(toks) and toks[pos] == "=":
            take("=")
            return ("kv", name, take().strip('"'))
        return ("flag", name)

    tree = pred()
    if pos != len(toks):
        raise ValueError(f"cfg({text}): text after the predicate")
    return tree


def cfg_holds(tree: tuple, features: set[str]) -> bool | None:
    """Whether `tree` holds for a build of `features`: True or False where the features decide
    it, None where it turns on a predicate a feature list does not fix (the target's system, ...)."""
    kind = tree[0]
    if kind == "kv" and tree[1] == "feature":
        return tree[2] in features
    if kind in ("kv", "flag"):
        return None
    vals = [cfg_holds(kid, features) for kid in tree[1]]
    if kind == "not":
        return None if vals[0] is None else not vals[0]
    if kind == "all":
        return False if False in vals else (None if None in vals else True)
    return True if True in vals else (None if None in vals else False)


def positive_features(tree: tuple, negated: bool = False) -> set[str]:
    """The features `tree` asks to be on: those it names outside an odd number of `not`s."""
    if tree[0] == "kv":
        return {tree[2]} if tree[1] == "feature" and not negated else set()
    if tree[0] == "flag":
        return set()
    return set().union(*(positive_features(kid, negated != (tree[0] == "not")) for kid in tree[1]))


def compile_refusals(text: str) -> list[tuple]:
    """The predicate of every `#[cfg(...)]` of the Rust source `text` whose item is a
    `compile_error!`: the feature lists the crate refuses to build, in source order."""
    masked = _RUST_COMMENT_OR_STRING.sub(
        lambda m: m.group(0) if m.group(0).startswith('"') else " " * len(m.group(0)), text)
    out: list[tuple] = []
    for attr in _CFG_ATTR.finditer(masked):
        depth, i = 1, attr.end()
        while depth and i < len(masked):
            depth += {"(": 1, ")": -1}.get(masked[i], 0)
            i += 1
        rest = _ATTR_CLOSE.match(masked, i)
        if depth or rest is None:
            continue
        j = rest.end()
        while (other := _OTHER_ATTR.match(masked, j)) is not None:
            j = other.end()
        if _COMPILE_ERROR.match(masked, j):
            out.append(parse_cfg(masked[attr.end():i - 1]))
    return out


@functools.cache
def pico_compile_refusals() -> tuple[tuple, ...]:
    """The pico crate's own refusals (`compile_refusals` of `PICO_LIB_RS`), read once."""
    return tuple(compile_refusals(PICO_LIB_RS.read_text(encoding="utf-8")))


def crate_refused(feats: list[str], table: dict, engine: list[str],
                  refusals: tuple[tuple, ...] | None = None) -> list[str]:
    """The features of `feats`, a pico list on the engine whose features are `engine` (`os-host`),
    that the crate refuses at its compile (`refusals`,
    `pico_compile_refusals` when not given), each named once: for every refusal the build's
    features (`table` resolves them) meet whatever the target, the features of the list but the
    engine's that turn on one it asks to be on. A refusal the target decides (a system the crate's
    link opens on alone) is not one a list can be refused."""
    refusals = pico_compile_refusals() if refusals is None else refusals
    have = enabled_features(table, feats)
    out: list[str] = []
    for tree in refusals:
        if cfg_holds(tree, have) is not True:
            continue
        asked = positive_features(tree) & have - set(engine)
        out += [f for f in feats if f not in engine and f not in out
                and enabled_features(table, [f]) & asked]
    return out


def refuse_by_crate(feats: list[str], table: dict, engine: list[str], name: str) -> list[str]:
    """`feats` (a pico list on the engine `name` whose features are `engine`), or a PresetError
    naming what the crate refuses of it (`crate_refused`): a list the compile would refuse is
    refused by name before it."""
    lost = crate_refused(feats, table, engine)
    if lost:
        raise PresetError(f"the pico crate refuses {', '.join(lost)} on the {name} engine "
                          f"({PICO_LIB_RS.relative_to(ROOT)}): turn "
                          f"{'it' if len(lost) == 1 else 'them'} off")
    return feats


def enabled_features(feats: dict, start: list[str]) -> set[str]:
    """The features of one package a build with `start` turns on, as cargo resolves them: each
    feature's entries that name another feature of the same package, transitively. An entry
    that names a dependency (`dep:x`) or a dependency's feature (`x/f`) is not this package's."""
    out: set[str] = set()
    stack = list(start)
    while stack:
        feat = stack.pop()
        if feat in out:
            continue
        if feat not in feats:
            raise KeyError(f"`{feat}` is no feature of this package")
        out.add(feat)
        stack.extend(e for e in feats[feat] if "/" not in e and not e.startswith("dep:"))
    return out


def build_dependencies(package: dict, crates: pathlib.Path) -> dict[str, tuple[str, bool, bool, list[str]]]:
    """The dependencies of `package`'s build graph (its `[dependencies]` and each target's, not its
    dev- or build-dependencies) that are directories of `crates`, as `cargo metadata` describes the
    package, each by its key (the name the package's features call it by): the crate's directory,
    whether it is optional, whether its default features are on, and the features its entry turns
    on. A key that more than one of those tables holds is read over them all, as a build of every
    target would take it: optional only where each entry is, its defaults on where any has them,
    and the features of all."""
    out: dict[str, tuple[str, bool, bool, list[str]]] = {}
    for dep in package["dependencies"]:
        if dep["kind"] is not None or dep.get("path") is None:
            continue
        path = pathlib.Path(dep["path"]).resolve()
        if path.parent != crates:
            continue
        key = dep.get("rename") or dep["name"]
        optional, defaults, feats = dep["optional"], dep["uses_default_features"], list(dep["features"])
        if key in out:
            _, was_optional, had_defaults, had = out[key]
            optional, defaults = optional and was_optional, defaults or had_defaults
            feats = had + [f for f in feats if f not in had]
        out[key] = (path.name, optional, defaults, feats)
    return out


def host_reach_findings(graph: dict[str, set[str]], host_roots: dict[str, str]) -> list[str]:
    """Where a crate compiled for the host reaches the session core: `graph` is each workspace
    crate's dependencies in its build graph (by directory), `host_roots` each crate the build
    compiles for the host with why (a procedural macro, a build script's dependency). The session
    core reads an image's policies and limits from the build's environment (`option_env!`), which
    reaches every compilation of it in the build, the host's too, where none of the image's
    capabilities are: a statement of a carried policy is refused there, so no host compilation may
    hold it. Each finding names the path that reaches it."""
    out: list[str] = []
    for root, why in sorted(host_roots.items()):
        via: dict[str, str | None] = {root: None}
        queue = [root]
        while queue:
            crate = queue.pop(0)
            if crate == SESSION_CORE:
                path, step = [], crate
                while step is not None:
                    path.append(step)
                    step = via[step]
                out.append(f"{root} is compiled for the host ({why}) and reaches {SESSION_CORE} "
                           f"({' -> '.join(reversed(path))}), which reads an image's configuration "
                           "from the build's environment without the image's capabilities there")
                break
            for dep in sorted(graph.get(crate, set())):
                if dep not in via:
                    via[dep] = crate
                    queue.append(dep)
    return out


def host_graph() -> tuple[dict[str, set[str]], dict[str, str]]:
    """The input of `host_reach_findings` read from `cargo metadata`: each workspace crate's build
    graph, and the crates compiled for the host, the procedural macros and every build script's
    workspace dependencies."""
    crates = (ROOT / "crates").resolve()
    graph: dict[str, set[str]] = {}
    roots: dict[str, str] = {}
    for package in workspace_packages():
        name = pathlib.Path(package["manifest_path"]).resolve().parent.name
        graph[name] = {target for target, _, _, _ in build_dependencies(package, crates).values()}
        if any("proc-macro" in target["kind"] for target in package["targets"]):
            roots[name] = "a procedural macro"
        for dep in package["dependencies"]:
            path = dep.get("path")
            if dep["kind"] == "build" and path and pathlib.Path(path).resolve().parent == crates:
                roots.setdefault(pathlib.Path(path).resolve().name, f"a build-dependency of {name}")
    return graph, roots


def workspace_dependencies(crate: str) -> dict[str, tuple[str, bool, bool, list[str]]]:
    """The workspace crates the manifest of `crate` (a directory of `crates/`) depends on in its
    build graph (`build_dependencies`). Cargo is asked, as for the features (`workspace_packages`):
    an entry that spans lines is one the manifests are full of, and a reader of single lines left
    each of them out without a word."""
    crates = (ROOT / "crates").resolve()
    manifest = crates / crate / "Cargo.toml"
    for package in workspace_packages():
        if pathlib.Path(package["manifest_path"]).resolve() == manifest:
            return build_dependencies(package, crates)
    raise KeyError(f"{manifest} is not a package of the crates workspace")


def reached_features(crate: str, start: list[str]) -> set[tuple[str, str]]:
    """Every (crate, feature) of the workspace a build of `crate` with `start` can turn on, read
    from the manifests alone and over-read where Cargo would not go: a weak edge (`x?/f`) is
    followed as if `x` were on. What it leaves out no build turns on, so a pair it does not hold is
    off in every graph that builds `crate` with `start` alone; what a build carries is read by
    `features_turned_on`, which follows Cargo."""
    reached: set[tuple[str, str]] = set()
    entered: set[str] = set()
    stack = [(crate, f) for f in start]

    def enter(of: str, deps: dict, key: str) -> None:
        """The dependency `key` of `of` is on: its line's features and, unless refused, its
        defaults."""
        target, _optional, defaults, feats = deps[key]
        stack.extend((target, f) for f in feats + (["default"] if defaults else []))
        stack.append((target, ""))

    while stack:
        of, feat = stack.pop()
        if (of, feat) in reached:
            continue
        reached.add((of, feat))
        deps = workspace_dependencies(of)
        if of not in entered:
            entered.add(of)
            for key, (_target, optional, _defaults, _feats) in deps.items():
                if not optional:
                    enter(of, deps, key)
        if not feat:
            continue
        table = manifest_features(ROOT / "crates" / of / "Cargo.toml")
        for edge in table.get(feat, []):
            if edge.startswith("dep:"):
                if edge[4:] in deps:
                    enter(of, deps, edge[4:])
            elif "/" in edge:
                key, wanted = edge.split("/", 1)
                key = key.rstrip("?")
                if key in deps:
                    enter(of, deps, key)
                    stack.append((deps[key][0], wanted))
            else:
                stack.append((of, edge))
    return {pair for pair in reached if pair[1]}


def features_turned_on(crate: str, start: list[str],
              deps_of: Callable[[str], dict[str, tuple[str, bool, bool, list[str]]]] | None = None,
              features_of: Callable[[str], dict] | None = None) -> set[tuple[str, str]]:
    """Every (crate, feature) of the workspace a build of `crate` with `start` turns on, as Cargo
    resolves it: a weak edge (`x?/f`) turns `f` on only once `x` is on by an edge of its own, where
    `reached_features` takes it as though it were. What a build is told it carries is read here,
    since both errors stop or change it: a policy stated of code the build lacks leaves its default
    outside the domain, and one left unstated where its code runs runs another value."""
    # Not a default of the parameter: one naming the reader is read where the module is imported, so
    # every importer, and every lane that runs one, would hold the manifests it reads.
    if deps_of is None:
        deps_of = workspace_dependencies
    if features_of is None:
        def features_of(of: str) -> dict:
            return manifest_features(ROOT / "crates" / of / "Cargo.toml")
    on: set[tuple[str, str]] = set()
    deps_on: dict[str, set[str]] = {}
    waiting: dict[tuple[str, str], list[str]] = {}
    stack = [(crate, f) for f in start]

    def enable(of: str, key: str) -> None:
        if key in deps_on[of]:
            return
        deps_on[of].add(key)
        target, _optional, defaults, feats = deps_of(of)[key]
        stack.extend((target, f) for f in feats + (["default"] if defaults else []))
        stack.append((target, ""))
        stack.extend((target, f) for f in waiting.pop((of, key), []))

    while stack:
        of, feat = stack.pop()
        if (of, feat) in on:
            continue
        on.add((of, feat))
        deps = deps_of(of)
        if of not in deps_on:
            deps_on[of] = set()
            for key, (_target, optional, _defaults, _feats) in deps.items():
                if not optional:
                    enable(of, key)
        if not feat:
            continue
        for edge in features_of(of).get(feat, []):
            if edge.startswith("dep:"):
                if edge[4:] in deps:
                    enable(of, edge[4:])
            elif "/" in edge:
                key, wanted = edge.split("/", 1)
                weak = key.endswith("?")
                key = key.rstrip("?")
                if key not in deps:
                    continue
                if weak and key not in deps_on[of]:
                    waiting.setdefault((of, key), []).append(wanted)
                    continue
                enable(of, key)
                stack.append((deps[key][0], wanted))
            else:
                stack.append((of, edge))
    return {pair for pair in on if pair[1]}


#: The cases of the size lane (`capability_cost_gate.py`) whose pico images a session core built for
#: a zenoh preset would move: the release client's form and the crate's default build.
SIZE_LANE_PICO_CASES = ("pico-client-coop-nostd", "pico-default")


def size_lane_zenoh_limits_findings() -> list[str]:
    """Where a pico image of the size lane (`SIZE_LANE_PICO_CASES`), built from its row's features,
    turns on the session core's `ZENOH_LIMITS_FEATURE`: Cargo unifies the core's features over a
    graph, so such an image would hold zenoh's limits and not its own. The row's features are read
    where that lane reads them (`capability_cost_gate.case_features`)."""
    import capability_cost_gate as cost

    by_id = {case.id: case for case in cost.CASES}
    out: list[str] = []
    for case_id in SIZE_LANE_PICO_CASES:
        case = by_id.get(case_id)
        if case is None:
            out.append(f"the size lane has no case {case_id}")
            continue
        if (SESSION_CORE, ZENOH_LIMITS_FEATURE) in reached_features(
                case.package, sorted(cost.case_features(case))):
            out.append(f"the size lane's {case_id} build turns on {SESSION_CORE}'s "
                       f"{ZENOH_LIMITS_FEATURE}, so its image holds zenoh's limits")
    return out


def platform_of_triple(decl: dict, triple: str) -> str:
    """The id of the declared platform whose target is `triple`; a triple no platform names is
    refused, as a reference for a target the declaration does not know cannot say what its port has."""
    for platform in decl["platforms"]:
        if platform["triple"] == triple:
            return platform["id"]
    raise ValueError(f"no [[platform]] of the declaration is the target {triple}")


def absent_switches(decl: dict, platform: str | None) -> set[str]:
    """The zenoh-pico switches the port of `platform` (a declared platform's id) has not
    (`upstream_absent_on`); none with no platform. A platform no `[[platform]]` declares is a
    `ValueError`: what its port has cannot be said."""
    if platform is None:
        return set()
    if platform not in {p["id"] for p in decl["platforms"]}:
        raise ValueError(f"no [[platform]] of the declaration is {platform}")
    return {row["switch"] for row in decl["switches"]
            if row.get("original") == "zenoh-pico" and platform in row.get("upstream_absent_on", [])}


def header_unstated_switches(decl: dict) -> set[str]:
    """The zenoh-pico switches no header of wz states (`header_unstated`, `unstated_findings`)."""
    return {row["switch"] for row in decl["switches"]
            if row.get("original") == "zenoh-pico" and row.get("header_unstated") is True}


def policy_held_switches(decl: dict) -> set[str]:
    """The zenoh-pico switches whose capability is a behaviour a session's policy turns on and
    leaves off by default (a bool `[[policy]]` naming the capability, at `off`): a `maps` on/off
    switch of zenoh-pico to such a capability. zenoh-pico's switch turns the behaviour on for
    every session of a build, where wz's build carries it and a session's policy turns it on at the
    open, so the switch is stated as a session that states nothing has it, 0, and the capability
    by its own `ZEXT_FEATURE_*` macro. A switch that also lays out a struct a program allocates
    is a layout capability's, which no policy turns on (`locality-options-sub` beside
    `local-subscriber`); the header states it, and that capability brings the behaviour on in
    every session of the build (`brought_by`)."""
    held = {p["capability"] for p in decl.get("policies", [])
            if p.get("capability") and p.get("kind") == "bool" and p.get("default") == "off"}
    return {row["switch"] for row in decl["switches"]
            if row.get("original") == "zenoh-pico" and row.get("class") == "maps"
            and row["switch"].startswith("Z_FEATURE_")
            and row["anchor"].removeprefix(PICO_DROP_IN) in held}


def header_off_switches(decl: dict, platform: str | None) -> set[str]:
    """The zenoh-pico switches a header of wz rendered for `platform` states 0 whatever the build
    has, the capability each names stated by its own macro instead: those the platform's port has
    not (`absent_switches`), those no header of wz states (`header_unstated_switches`) and those
    a session's policy turns on (`policy_held_switches`)."""
    return absent_switches(decl, platform) | header_unstated_switches(decl) | policy_held_switches(decl)


def pico_reference(decl: dict, enabled: set[str], triple: str | None = None) -> dict[str, int]:
    """The zenoh-pico build that carries what a wz-capi-pico build with the features `enabled`
    carries: every pico switch the declaration answers, set from that answer.

    `always` is on (wz has the capability in every build, so a reference without it would be
    smaller for a reason that is not the comparison's), `never` is off (wz has no such plane to
    be compared with), and `maps` is on exactly when the build has the row's feature. A switch
    the declaration calls `n/a` is not wz's to set: the reference keeps upstream's default.
    Built for the target `triple`, a switch zenoh-pico's port for that platform has not
    (`upstream_absent_on`) is off whatever the build has, so the reference is one zenoh-pico
    builds there and wz's plane over it is held apart; with no target the switches are the
    declaration's alone, as a header of wz's own states them. A switch a session's policy turns on
    (`policy_held_switches`) is off, as a session that states nothing has it: the code a build
    carries for it is held apart as the behaviour it is, as a behaviour no switch names is.
    This is the denominator a size ratio is taken against, derived and never written by hand:
    a hand-written one is how the ratios of rounds 3393 to 3395 came to rest on a build nobody
    recorded."""
    return pico_switch_values(decl, enabled, None if triple is None else platform_of_triple(decl, triple))


def pico_switch_values(decl: dict, enabled: set[str], platform: str | None) -> dict[str, int]:
    """Every `Z_FEATURE_*` switch of zenoh-pico as a build with the features `enabled` states it
    on `platform` (a declared platform's id; none for the declaration's answer alone): the
    reference's switches (`pico_reference`), and the header's (`pico_config_values`) before the
    switches no wz header states. A switch the platform's port has not (`absent_switches`) is 0
    whatever the build has, and so is one a session's policy turns on (`policy_held_switches`)."""
    absent = absent_switches(decl, platform) | policy_held_switches(decl)
    out: dict[str, int] = {}
    for row in decl["switches"]:
        if row.get("original") != "zenoh-pico":
            continue
        # A value switch is not on or off: the build's number is the limit a `maps` value row
        # anchors to, which `pico_reference_values` reads from the build's limits.
        if not row["switch"].startswith("Z_FEATURE_"):
            continue
        cls = row["class"]
        if row["switch"] in absent:
            out[row["switch"]] = 0
        elif cls == "always":
            out[row["switch"]] = 1
        elif cls == "never":
            out[row["switch"]] = 0
        elif cls == "maps":
            out[row["switch"]] = int(row["anchor"].removeprefix(PICO_DROP_IN) in enabled)
    return out


PICO_SOURCE = ROOT / "vendor" / "zenoh-pico"


def pico_build_features(engine: str, asked: list[str], table: dict) -> set[str]:
    """The wz-capi-pico features a build turns on, as cargo resolves them: `default` is the default
    features and `asked` (`cargo build -p wz-capi-pico --features ...`), and `coop` is the base's
    engine feature and `asked` alone (`--no-default-features --features os-host,...`). A name the
    package lacks is a `KeyError`."""
    asked = [f for f in asked if f]
    if engine == "default":
        return enabled_features(table, ["default"] + asked)
    return enabled_features(table, [BASE_ENGINE_FEATURE] + asked)


def build_named_features(engine: str, asked: list[str], table: dict) -> list[str]:
    """The features a cargo build of wz-capi-pico names, without the default features, for the
    crate's DEFAULT build on `engine` (`PICO_ENGINES`) and `asked` over it, `table` the crate's
    feature table: the default list with the base's engine feature first (`coop_features`), as
    the package's profile resolves its own, and `asked`. It is the library the default header arm
    (`--pico-config-h`) describes, so a program compiled against that header links it; a bench
    against zenoh-pico builds the preset instead (`preset_named_features`). A list the crate
    refuses is refused by name (`refuse_by_crate`)."""
    asked = [f for f in asked if f]
    engine_stdlib(engine)
    named = coop_features(list(table["default"]) + asked)
    return refuse_by_crate(named, table, [BASE_ENGINE_FEATURE], "cooperative")


def build_cargo_args(engine: str, asked: list[str], table: dict) -> str:
    """The cargo words of the default build of the C library on `engine` (`build_named_features`),
    `-p wz-capi-pico-lib`, each feature named through its dependency on the ABI crate (`abi`), so the
    same words build it beside another package (`-p zenoh-pico-sys -p wz-capi-pico-lib`)."""
    named = [f"{PICO_ARTIFACT_DEP}/{f}" for f in build_named_features(engine, asked, table)]
    words = ["--no-default-features"]
    if named:
        words.append("--features " + ",".join(named))
    return " ".join(words)


# -- the engine a host bench measures -------------------------------------------------------------------
#
# The host benches (`scripts/pico-compare.sh`, `scripts/host-bench/perf_matrix.py`) build arm W, the wz
# library of the pico API, on the engine the package for a host ships on unless told another: a table
# filled from a build of the other engine says nothing of what ships. These are the one place a bench
# learns it from.

#: The profile the pico C ABI package for a host is built from (`pico_windows_package.py`).
PACKAGE_PICO_PROFILE = PROFILES / "host-peer-ext-admin.conf"
#: The engines a pico build runs its sessions on, by the names a bench and a statement use: the
#: cooperative one alone. A bench records the engine it measured, so a run of another engine read
#: back from an older table is told apart from what ships.
PICO_ENGINES = ("coop",)
#: The standard library the pico library a bench builds links, which its engine decides: the cooperative
#: engine's library on a host is built without `std` (`os-host`, the `capi-nostd` profile;
#: docs/size/win-budget/std-heap.md, S1: a C library has no `std` form). A run records it beside the engine
#: (`scripts/host-bench/perf_matrix.py`), so a table read from another form is not judged against it.
PICO_STDLIBS = ("std", "nostd")
#: The crate a C program of the pico ABI links (`wz-capi-pico` is an rlib), and the name its manifest
#: gives its dependency on the ABI crate, through which a build names the ABI's features.
PICO_ARTIFACT = "wz-capi-pico-lib"
PICO_ARTIFACT_DEP = "abi"
PICO_ENGINE_STDLIB = {"coop": "nostd"}


def bench_engine(stated: str) -> str:
    """The engine a host bench builds the pico ABI on: `stated` when the caller names one, else the
    pico ABI's (`statement_engine`). A name that is no engine of the pico ABI is refused."""
    if stated:
        if stated not in PICO_ENGINES:
            raise PresetError(f"`{stated}` is no engine of the pico ABI; one of {', '.join(PICO_ENGINES)}")
        return stated
    return statement_engine("pico")


def engine_stdlib(engine: str, stated: str | None = None) -> str:
    """The standard library the pico library on `engine` links. `stated`, when the caller names one,
    must be it: a library on the cooperative engine with `std` is no form the crate builds, and is
    refused by name rather than measured as another."""
    if engine not in PICO_ENGINES:
        raise PresetError(f"`{engine}` is no engine of the pico ABI; one of {', '.join(PICO_ENGINES)}")
    if stated is not None and stated not in PICO_STDLIBS:
        raise PresetError(f"`{stated}` is no standard library a pico build is made with; one of "
                          f"{', '.join(PICO_STDLIBS)}")
    have = PICO_ENGINE_STDLIB[engine]
    if stated is not None and stated != have:
        raise PresetError(f"the {engine} engine's library is built {have}, not {stated}: the "
                          "cooperative engine's library has no form with `std`")
    return have


# -- the build a bench compares with zenoh-pico ---------------------------------------------------------
#
# A bench that reads wz's pico library against zenoh-pico (the perf matrix, its instruction counts, the
# parity matrix) builds arm W as zenoh-pico's preset in wz: configs/zenoh-pico_defconfig, generated from the
# declaration's upstream_on and upstream_off, so the two arms carry the same capabilities and a ratio does
# not charge wz for the planes pico's own build leaves out. The crate's default features are the Kconfig
# defaults, which turn on planes pico's default build does not have (advanced, connectivity, the config
# policy, the conformance digest, ...): a ratio read from them is no comparison of like with like.

#: The original whose preset a bench against zenoh-pico builds arm W as.
PICO_BENCH_ORIGINAL = "zenoh-pico"


def pico_bench_configuration():
    """The preset of `PICO_BENCH_ORIGINAL` resolved: its ABI's configuration with no preset, its
    defconfig alone (`configuration_of`). Needs kconfiglib; without it PresetError says so."""
    return configuration_of(BASE_ABI[PICO_BENCH_ORIGINAL], [])


def preset_named_features(engine: str, asked: list[str], table: dict, stdlib: str | None = None,
                          decl: dict | None = None, kconf=None) -> list[str]:
    """The features a bench's cargo build of wz-capi-pico names, without the default features, for
    zenoh-pico's preset on `engine` (`PICO_ENGINES`) and `asked` over it, `table` the crate's feature
    table: the capabilities the preset turns on (`kconf`, `pico_bench_configuration` when not given)
    on the engine (`engine_features`) with the preset's forms (`axis_option_features`), as its library
    is built (`resolved_features`), then `asked`. `stdlib`, when given, is checked against the
    engine's (`engine_stdlib`). A list the crate refuses is refused by name (`refuse_by_crate`)."""
    asked = [f for f in asked if f]
    engine_stdlib(engine, stdlib)
    decl = load_decl() if decl is None else decl
    kconf = pico_bench_configuration() if kconf is None else kconf
    abi = BASE_ABI[PICO_BENCH_ORIGINAL]
    named = engine_features(abi, decl["base"][abi], features_for(decl, abi, resolved_caps(decl, kconf)),
                            table)
    named += [f for f in axis_option_features(decl, kconf) if f not in named]
    named += [f for f in asked if f not in named]
    return refuse_by_crate(named, table, [BASE_ENGINE_FEATURE], "cooperative")


def preset_features(engine: str, asked: list[str], table: dict, stdlib: str | None = None,
                    decl: dict | None = None, kconf=None) -> set[str]:
    """The wz-capi-pico features that build turns on, as cargo resolves them: what the reference
    zenoh-pico (`pico_reference`) and the header a probe compiles against are derived from."""
    return enabled_features(table, preset_named_features(engine, asked, table, stdlib, decl, kconf))


def preset_feature_list(engine: str, asked: list[str], table: dict, decl: dict | None = None, kconf=None) -> str:
    """The features of zenoh-pico's preset on `engine` and `asked` over it (`preset_named_features`), as
    the comma list a cargo command of wz-capi-pico itself names after `--no-default-features --features`:
    the build a test of the crate reads the preset's arena, places and stack in, the one the bench's
    library (`bench_cargo_args`) is built as."""
    return ",".join(preset_named_features(engine, asked, table, None, decl, kconf))


def bench_cargo_args(engine: str, asked: list[str], table: dict, decl: dict | None = None, kconf=None) -> str:
    """The cargo words of a bench's build of the C library, `-p wz-capi-pico-lib`, for zenoh-pico's preset on
    `engine` and `asked` over it (`preset_named_features`), each feature named through its dependency on the
    ABI crate (`abi`), so the same words build it beside another package (`-p zenoh-pico-sys -p
    wz-capi-pico-lib`)."""
    named = [f"{PICO_ARTIFACT_DEP}/{f}" for f in preset_named_features(engine, asked, table, None, decl, kconf)]
    words = ["--no-default-features"]
    if named:
        words.append("--features " + ",".join(named))
    return " ".join(words)


def pico_config_values(decl: dict, enabled: set[str], defaults: dict[str, str],
                       env: dict[str, str], platform: str | None = None) -> dict[str, str]:
    """The CMake variables zenoh-pico's `config.h.in` is rendered with for a wz-capi-pico build of
    the features `enabled` on `platform`: pico's own defaults (`defaults`), every `Z_FEATURE_*`
    switch as the build carries it there (`pico_switch_values`) and 0 where no wz header states
    it (`header_unstated_switches`), and each value switch a limit maps to at the number the
    build reads from `env` (`WZ_LIMIT_<ID>`), where it states one."""
    values = dict(defaults)
    values.update({switch: str(on) for switch, on in pico_switch_values(decl, enabled, platform).items()})
    values.update({switch: "0" for switch in header_unstated_switches(decl)})
    by_id = {lim["id"]: lim for lim in decl.get("limits", [])}
    for switch, lid in limit_rows(decl):
        stated = env.get(f"WZ_LIMIT_{lid}")
        if stated is None:
            continue
        lim = by_id.get(lid)
        if lim is not None and "opening" in lim:
            # Stated at the number a session opens at, which is what zenoh-pico's macro is on the
            # wire; the build's value is the capacity behind it.
            try:
                stated = str(limit_opening(lim, int(stated, 0)))
            except ValueError:
                pass
        values[switch] = stated
    return values


def render_pico_config(template: str, values: dict[str, str]) -> str:
    """`template` (zenoh-pico's `config.h.in`) rendered with `values` as CMake's `configure_file`
    renders it (`upstream_switch_map.render_config`, the rendering `drop_in_header_gate.py` reads
    the upstream header with). A `@NAME@` outside a `#cmakedefine` with no value is a `ValueError`:
    it would define a macro to nothing, which a program's arithmetic on it reads as an error far
    from here, or not at all. A `#cmakedefine` without one is CMake's `#undef`."""
    # Imported here: the switch map imports this module.
    import upstream_switch_map as usm

    plain = "\n".join(line for line in template.splitlines()
                      if not re.match(r"\s*#cmakedefine\b", line))
    missing = sorted(set(re.findall(r"@(\w+)@", plain)) - set(values))
    if missing:
        raise ValueError(f"no value for {', '.join(missing)} in the pico config template")
    return usm.render_config(template, values)


def pico_config_header(decl: dict, enabled: set[str], env: dict[str, str],
                       source: pathlib.Path = PICO_SOURCE, platform: str | None = None) -> str:
    """The `zenoh-pico/config.h` of a wz-capi-pico build of the features `enabled`: the header a C
    program compiled against that build's library must see, so that every struct it allocates has
    the size the library writes. The vendored pico's own build installs the header of pico's
    DEFAULT configuration (no unstable API, no advanced plane, no connectivity events), which is
    not the arm of wz's default build. This is the reverse of `--features pico CONFIG`.

    Rendered for `platform` (a declared platform's id), a switch zenoh-pico's port for it has not
    is 0, as zenoh-pico's own header there states it: at 1 the program would compile the port's
    absent plane. A switch that declares zenoh-pico's own implementation of a plane wz carries as
    its own is 0 on every platform (`header_unstated`: the tls/ link's, whose stream wz has not).
    The capability such a switch names is stated by its own `ZEXT_FEATURE_*` macro
    (`wz_own_header_features`), so the header still reads back as the build (`read_config`).
    Every limit's value in the build is stated beside them (`with_wz_limits`).
    With no platform the switches are the declaration's, less those no wz header states."""
    import upstream_switch_map as usm

    template = (source / "include" / "zenoh-pico" / "config.h.in").read_text(encoding="utf-8")
    defaults = usm.cmake_defaults(usm.pico_cmake_text(source))
    rendered = render_pico_config(template, pico_config_values(decl, enabled, defaults, env, platform))
    return with_wz_limits(decl, env, with_wz_features(decl, enabled, rendered, platform))


#: The CMake options of zenoh-pico's header arms, one set an arm (scripts/build-zenoh-pico-cli.sh
#: configures each arm with its own, `--pico-arm-options`), the facts of the platform the arms are
#: configured on, and the secure channel a build of an arm takes in place of the header's: what
#: the forms of wz's builds of the arms are derived from (`lane_forms_derived`).
PICO_HEADER_ARMS = ROOT / "scripts" / "lib" / "pico_header_arms.toml"
#: The forms of the builds lanes make that other files decide (`--emit lane-forms`), read beside
#: scripts/lib/lane_forms.toml (`row_table.FORMS_TABLES`).
LANE_FORMS_DERIVED = ROOT / "scripts" / "lib" / "lane_forms_derived.toml"
#: The facade's manifest, whose `domain-*` features are bundles a lane builds one by one.
WZ_MANIFEST = ROOT / "crates" / "wz" / "Cargo.toml"
#: The text of zenoh-pico where its switches are defined, read through to the `configure_file` that
#: renders `config.h` (`cmake_configure`).
PICO_FEATURE_CONFIG = ("cmake", "feature_config.cmake")


class PicoArms(NamedTuple):
    """The arms `scripts/lib/pico_header_arms.toml` declares (`pico_header_arms`)."""
    #: arm -> {CMake variable: value}, what the arm is configured with
    options: dict[str, dict[str, str]]
    #: arm -> what it is
    about: dict[str, str]
    #: CMake variable -> value: what the platform profile the arms are configured on sets
    facts: dict[str, str]
    #: arm -> the feature its build takes in place of the header's `tls-mbedtls`
    channel: dict[str, str]


_CMAKE_NAME = re.compile(r"[A-Z][A-Z0-9_]*")


def pico_header_arms(text: str) -> PicoArms:
    """The arms of a table of header arms: `"arm <arm>" = "<what>"` with a row `"arm <arm>
    <VARIABLE>" = "<value>"` for each CMake option, `"configure <VARIABLE>" = "<value>"` for what the
    platform profile sets, and `"tls <arm>" = "<feature>"`. Any other row, an option or a fact that
    is no CMake name or has no value, and a channel of no arm are a `ValueError`."""
    import row_table

    table = row_table.parse(text)
    arms = row_table.grouped(table, "arm")
    facts: dict[str, str] = {}
    channel: dict[str, str] = {}
    for row in table.rows:
        words = row.key.split(" ")
        if words[0] == "arm":
            continue
        if len(words) == 2 and words[0] == "configure" and _CMAKE_NAME.fullmatch(words[1]) and row.value:
            facts[words[1]] = row.value
        elif len(words) == 2 and words[0] == "tls" and words[1] in arms and row.value:
            channel[words[1]] = row.value
        else:
            raise ValueError(f"the row {row.key!r} is no arm, option, platform fact or channel of an arm")
    for arm, (_what, options) in arms.items():
        if not re.fullmatch(r"[a-z][a-z0-9-]*", arm):
            raise ValueError(f"the arm {arm!r} is no name of a build directory's suffix")
        for name, value in options.items():
            if not _CMAKE_NAME.fullmatch(name) or not value:
                raise ValueError(f"the option {name!r} of the arm {arm!r} is no CMake name with a value")
    return PicoArms({arm: dict(options) for arm, (_, options) in arms.items()},
                    {arm: what for arm, (what, _) in arms.items()}, facts, channel)


class CMakeRefused(ValueError):
    """A configure that stops (`message(FATAL_ERROR ...)`), or a CMake text `cmake_configure` does
    not run as CMake would: a command, an operator or a variable it is not given."""


_CMAKE_COMMAND = re.compile(r"([A-Za-z_]\w*)[ \t]*\(")
_CMAKE_ARG = re.compile(r'"((?:[^"\\]|\\.)*)"|(\()|(\))|([^\s()"#]+)')
_CMAKE_TRUE = {"1", "ON", "YES", "TRUE", "Y"}
#: The operators of `if()` that `cmake_configure` does not evaluate: one met is refused by name.
_CMAKE_UNREAD_OPERATORS = {
    "DEFINED", "EXISTS", "COMMAND", "POLICY", "TARGET", "TEST", "IS_DIRECTORY", "IS_SYMLINK",
    "IS_ABSOLUTE", "IS_READABLE", "IS_WRITABLE", "IS_EXECUTABLE", "MATCHES", "LESS", "GREATER",
    "LESS_EQUAL", "GREATER_EQUAL", "STRLESS", "STRGREATER", "STRLESS_EQUAL", "STRGREATER_EQUAL",
    "VERSION_LESS", "VERSION_GREATER", "VERSION_EQUAL", "VERSION_LESS_EQUAL",
    "VERSION_GREATER_EQUAL", "IN_LIST", "PATH_EQUAL", "IS_NEWER_THAN",
}


def cmake_commands(text: str) -> list[tuple[str, list[tuple[str, bool]], int]]:
    """Each command of a CMake text in order: its name in lower case, its arguments (each its
    text and whether it was quoted, a parenthesis of a condition an argument of its own) and its
    line. A bracket comment or argument, or text that is no command, is `CMakeRefused`."""
    out: list[tuple[str, list[tuple[str, bool]], int]] = []
    i = 0
    while i < len(text):
        if text[i].isspace():
            i += 1
            continue
        line = text.count("\n", 0, i) + 1
        if text[i] == "#":
            if text.startswith("#[", i):
                raise CMakeRefused(f"line {line}: a bracket comment, which this reader does not read")
            end = text.find("\n", i)
            i = len(text) if end < 0 else end
            continue
        command = _CMAKE_COMMAND.match(text, i)
        if command is None:
            raise CMakeRefused(f"line {line}: no command")
        i, depth, args = command.end(), 1, []
        while depth:
            while i < len(text) and text[i].isspace():
                i += 1
            if i >= len(text):
                raise CMakeRefused(f"line {line}: the command {command.group(1)} does not end")
            if text[i] == "#":
                end = text.find("\n", i)
                i = len(text) if end < 0 else end
                continue
            if text.startswith("[[", i) or text.startswith("[=", i):
                raise CMakeRefused(f"line {line}: a bracket argument, which this reader does not read")
            arg = _CMAKE_ARG.match(text, i)
            if arg is None:
                raise CMakeRefused(f"line {line}: an argument this reader cannot split")
            i = arg.end()
            if arg.group(2):
                depth += 1
                args.append(("(", False))
            elif arg.group(3):
                depth -= 1
                if depth:
                    args.append((")", False))
            elif arg.group(1) is not None:
                args.append((re.sub(r"\\(.)", r"\1", arg.group(1)), True))
            else:
                args.append((arg.group(4), False))
        out.append((command.group(1).lower(), args, line))
    return out


def cmake_configure(text: str, options: dict[str, str], facts: dict[str, str]) -> dict[str, str]:
    """The variables a configure of `text` (zenoh-pico's switch configuration) holds where it
    renders `config.h` (its `configure_file` of `config.h.in`), given the cache entries
    `options` (`-D`) and the variables `facts` the configure has set before `text`.

    As CMake runs it: a `set(<name> <value> CACHE ...)` sets an entry the cache does not hold
    yet, and with `FORCE` any; `option()` likewise; a plain `set` binds a variable, which
    hides the cache entry of its name; `if`/`elseif`/`else`/`endif` run the branch their
    condition takes, a condition read with `NOT`, `AND`, `OR`, parentheses, `STREQUAL` and
    `EQUAL`; `message(FATAL_ERROR ...)` in a branch taken stops the configure. A name a
    condition reads that neither the cache nor a variable holds, any other operator or command,
    and a text with no such `configure_file` are `CMakeRefused`: each is a place where what
    this function says and what CMake writes could part without a word."""
    import upstream_switch_map as usm

    cache = dict(options)
    variables = dict(facts)

    def value(name: str) -> str | None:
        return variables[name] if name in variables else cache.get(name)

    def expand(word: str, line: int) -> str:
        def one(m: re.Match) -> str:
            got = value(m.group(1))
            if got is None:
                raise CMakeRefused(f"line {line}: `${{{m.group(1)}}}` names a variable the configure is not given")
            return got
        return re.sub(r"\$\{(\w+)\}", one, word)

    def truth(word: str, quoted: bool, line: int) -> bool:
        text = expand(word, line)
        upper = text.upper()
        if upper in _CMAKE_TRUE or (not quoted and re.fullmatch(r"-?[0-9]+(?:\.[0-9]*)?", text)
                                    and float(text) != 0):
            return True
        if upper in usm.CMAKE_FALSE or upper.endswith("-NOTFOUND"):
            return False
        if quoted:
            # A quoted string that is no constant is false, whatever variable it spells.
            return False
        held = value(text)
        if held is None:
            raise CMakeRefused(f"line {line}: the condition reads {text}, which the configure is not given")
        return not (held.upper() in usm.CMAKE_FALSE or held.upper().endswith("-NOTFOUND"))

    def operand(word: str, quoted: bool, line: int) -> str:
        text = expand(word, line)
        if quoted or value(text) is None:
            if not quoted and _CMAKE_NAME.fullmatch(text):
                raise CMakeRefused(f"line {line}: the condition reads {text}, which the configure is not given")
            return text
        return value(text) or ""

    def condition(args: list[tuple[str, bool]], line: int) -> bool:
        at = 0

        def peek() -> str | None:
            return args[at][0] if at < len(args) and not args[at][1] else None

        def take() -> tuple[str, bool]:
            nonlocal at
            if at >= len(args):
                raise CMakeRefused(f"line {line}: the condition ends early")
            at += 1
            return args[at - 1]

        def either() -> bool:
            got = both()
            while peek() == "OR":
                take()
                right = both()
                got = got or right
            return got

        def both() -> bool:
            got = negated()
            while peek() == "AND":
                take()
                right = negated()
                got = got and right
            return got

        def negated() -> bool:
            if peek() == "NOT":
                take()
                return not negated()
            return compared()

        def compared() -> bool:
            if peek() == "(":
                take()
                got = either()
                if peek() != ")":
                    raise CMakeRefused(f"line {line}: a parenthesis of the condition is not closed")
                take()
                return got
            word, quoted = take()
            if not quoted and word in _CMAKE_UNREAD_OPERATORS:
                raise CMakeRefused(f"line {line}: the condition uses {word}, which this reader does not evaluate")
            op = peek()
            if op in _CMAKE_UNREAD_OPERATORS:
                raise CMakeRefused(f"line {line}: the condition uses {op}, which this reader does not evaluate")
            if op in ("STREQUAL", "EQUAL"):
                take()
                left, right = operand(word, quoted, line), operand(*take(), line)
                if op == "STREQUAL":
                    return left == right
                try:
                    return int(left) == int(right)
                except ValueError:
                    raise CMakeRefused(f"line {line}: EQUAL of {left!r} and {right!r}, which are no numbers") from None
            return truth(word, quoted, line)

        got = either()
        if at != len(args):
            raise CMakeRefused(f"line {line}: the condition has words after its end")
        return got

    active = True
    # Each open `if`: whether its enclosing branch runs, and whether one of its branches was taken.
    stack: list[list[bool]] = []
    for name, args, line in cmake_commands(text):
        if name == "if":
            taken = active and condition(args, line)
            stack.append([active, taken])
            active = taken
            continue
        if name in ("elseif", "else", "endif") and not stack:
            raise CMakeRefused(f"line {line}: {name} of no if")
        if name == "elseif":
            outer, done = stack[-1]
            active = outer and not done and condition(args, line)
            stack[-1][1] = done or active
            continue
        if name == "else":
            outer, done = stack[-1]
            active = outer and not done
            stack[-1][1] = True
            continue
        if name == "endif":
            active = stack.pop()[0]
            continue
        if not active:
            continue
        if name == "configure_file":
            if not args or not args[0][0].endswith("config.h.in"):
                raise CMakeRefused(f"line {line}: a configure_file of another file than config.h.in")
            if stack:
                raise CMakeRefused(f"line {line}: config.h is rendered inside an if")
            return {**cache, **variables}
        words = [expand(word, line) for word, _ in args]
        if name == "set":
            plain = [word for word, quoted in args]
            if not words or "PARENT_SCOPE" in plain:
                raise CMakeRefused(f"line {line}: a set this reader does not run")
            if "CACHE" in plain[1:]:
                at = plain.index("CACHE", 1)
                if words[0] not in cache or "FORCE" in plain[at + 2:]:
                    cache[words[0]] = ";".join(words[1:at])
            else:
                variables[words[0]] = ";".join(words[1:])
        elif name == "option":
            if len(words) < 2:
                raise CMakeRefused(f"line {line}: an option with no help text")
            cache.setdefault(words[0], words[2] if len(words) > 2 else "OFF")
        elif name == "message":
            if args and not args[0][1] and args[0][0] in ("FATAL_ERROR", "SEND_ERROR"):
                raise CMakeRefused(f"line {line}: the configure stops: {' '.join(words[1:])}")
        else:
            raise CMakeRefused(f"line {line}: {name}() is a command this reader does not run")
    raise CMakeRefused("no configure_file renders config.h.in")


def pico_arm_header(arms: PicoArms, arm: str, source: pathlib.Path = PICO_SOURCE) -> str:
    """The `config.h` zenoh-pico's CMake renders for the arm `arm` of `arms` (`cmake_configure`
    of its switch configuration, then `config.h.in` rendered as `configure_file` renders it)."""
    config = source.joinpath(*PICO_FEATURE_CONFIG)
    template = source / "include" / "zenoh-pico" / "config.h.in"
    if not config.is_file() or not template.is_file():
        raise ValueError(f"no zenoh-pico switch configuration under {source}: the submodule is not checked out")
    values = cmake_configure(config.read_text(encoding="utf-8"), arms.options[arm], arms.facts)
    return render_pico_config(template.read_text(encoding="utf-8"), values)


def pico_header_cargo_features(decl: dict, text: str) -> list[str]:
    """The features of the pico ABI crate's build on the cooperative engine of a pico header
    `text` (`--features pico --engine coop`), the provider of a link the header states by its
    switch alone."""
    table = manifest_features(MANIFESTS["pico"])
    stated = features_for(decl, "pico", engine_provided(decl, read_config(decl, text)))
    return engine_features("pico", decl["base"]["pico"], stated, table)


def pico_arm_lib_features(decl: dict, text: str, channel: str | None) -> str:
    """The feature list of wz's pico C library (`wz-capi-pico-lib`, which forwards each as
    `abi/<feature>`) built from the pico header `text`: `pico_header_cargo_features`, with
    `channel` in the place of the header's Mbed TLS one where the arm declares one. A header the
    pico ABI refuses is a `ValueError`."""
    conflicts = pico_header_conflicts(decl, "pico", text)
    if conflicts:
        raise ValueError("; ".join(conflicts))
    feats = pico_header_cargo_features(decl, text)
    if channel:
        feats = [channel if feature == "tls-mbedtls" else feature for feature in feats]
    return ",".join(f"abi/{feature}" for feature in feats)


def lane_forms_derived(decl: dict, arms_text: str, source: pathlib.Path = PICO_SOURCE
                       ) -> dict[str, tuple[tuple[str, ...], str, dict[str, str]]]:
    """The sets of `--emit lane-forms`, by name: the comment of each, what it is, and its forms;
    a set that would hold no form is not one."""
    import z8_upstream_suite

    bundles = sorted(feature for feature in manifest_features(WZ_MANIFEST) if feature.startswith("domain-"))
    arms = pico_header_arms(arms_text)
    sets = {
        "pico-header-arms": (
            ("# wz's pico C library of each header arm of zenoh-pico: the features the config.h",
             "# zenoh-pico's CMake renders from the arm's options (scripts/lib/pico_header_arms.toml)",
             "# states, as `wz-capi-pico-lib` forwards them. The lane that builds one holds the",
             "# header its CMake wrote to this row."),
            "wz's pico C library of each header arm of zenoh-pico",
            {arm: pico_arm_lib_features(decl, pico_arm_header(arms, arm, source), arms.channel.get(arm))
             for arm in sorted(arms.options)}),
        "wz-domain-bundles": (
            ("# Each `domain-*` bundle of the facade (crates/wz/Cargo.toml), checked alone (C1cn).",),
            "each domain bundle of the facade",
            {bundle: bundle for bundle in bundles}),
        "zenoh-examples": (
            ("# The family's zenoh (crates/wz-zenoh/Cargo.toml) as the cooperative arm of the Rust examples",
             "# builds it (`z8_upstream_suite.examples_zenoh_features`), compiled under the environment",
             "# `--resolve-stand-in-env` gives that build (C1cn)."),
            "the family's zenoh as the Rust examples build it on an engine its default does not name",
            {"coop": ",".join(z8_upstream_suite.examples_zenoh_features("coop"))}),
    }
    # A set with no form is left out, not written empty: a lane that reads it fails on a set the
    # tables do not hold (`row_table.forms`), where an empty one would build nothing and pass.
    return {name: held for name, held in sets.items() if held[2]}


def emit_lane_forms(decl: dict) -> str:
    """scripts/lib/lane_forms_derived.toml: `lane_forms_derived` as a table of lane forms
    (`row_table`), in the form `row_table.parse` reads."""
    import row_table

    header = (
        "# GENERATED by scripts/lib/wz_config.py --write (--emit lane-forms). Do not edit:",
        "# `wz_config.py --check` fails when this file is stale. The forms of builds lanes make",
        "# that other files decide, read beside scripts/lib/lane_forms.toml, in its form: from",
        "# deploy/wz-config.toml, crates/wz/Cargo.toml, crates/wz-zenoh/Cargo.toml,",
        "# scripts/lib/pico_header_arms.toml and the zenoh-pico submodule's CMake and config.h.in.",
    )
    rows = []
    for name, (comments, what, members) in lane_forms_derived(
            decl, PICO_HEADER_ARMS.read_text(encoding="utf-8")).items():
        rows.append(row_table.Row(f"forms {name}", what, comments))
        rows.extend(row_table.Row(f"forms {name} {member}", value) for member, value in members.items())
    text = row_table.render(row_table.Table(header, tuple(sorted(rows, key=lambda row: row.key))))
    row_table.forms(row_table.parse(text), "pico-header-arms")
    return text


def pico_header_features(decl: dict, platform: str | None = None) -> set[str]:
    """The wz-capi-pico capabilities a pico header rendered for `platform` states by a zenoh-pico
    `Z_FEATURE_*` switch: those a `maps` row reaches, less those with a switch the header states
    at 0 whatever the build has (`header_off_switches`). A capability no switch states is stated
    by its own `ZEXT_FEATURE_*` macro instead (`wz_own_header_features`)."""
    absent = header_off_switches(decl, platform)
    reached = {row["anchor"].removeprefix(PICO_DROP_IN) for row in decl["switches"]
               if row.get("original") == "zenoh-pico" and row.get("class") == "maps"
               and row["switch"].startswith("Z_FEATURE_")
               and row["anchor"].removeprefix(PICO_DROP_IN) in decl["caps"]}
    return {cid for cid in reached if not set(pico_switches(decl, cid)[0]) & absent}


def wz_feature_macro(cid: str) -> str:
    """The macro a pico header states capability `cid` with: `ZEXT_FEATURE_` and the id in capitals,
    each `-` a `_` (`message-payload`: `ZEXT_FEATURE_MESSAGE_PAYLOAD`)."""
    return ZEXT_FEATURE_PREFIX + cid.upper().replace("-", "_")


def wz_own_header_features(decl: dict, platform: str | None = None) -> list[str]:
    """The wz-capi-pico capabilities no zenoh-pico switch states in a header rendered for
    `platform`, in the declaration's order: no `maps` row reaches them and they name no
    `pico_flags_all`, or a switch of theirs is one the header states at 0 whatever the build has
    (`header_off_switches`). A C program compiled against a build's header learns whether the
    build has one from its `ZEXT_FEATURE_*` macro, as it learns the others from pico's
    `Z_FEATURE_*` switches."""
    stated = pico_header_features(decl, platform)
    absent = header_off_switches(decl, platform)

    def by_switches(cid: str) -> bool:
        flags_all = decl["caps"][cid].get("pico_flags_all")
        return cid in stated or bool(flags_all) and not set(flags_all) & absent

    return [cid for cid in decl["order"] if "pico" in decl["caps"][cid]["abis"] and not by_switches(cid)]


def wz_feature_states(text: str) -> dict[str, int]:
    """Each `ZEXT_FEATURE_*` macro a header defines to 0 or 1, and that value."""
    return {m.group(1): int(m.group(2)) for line in text.splitlines() if (m := ZEXT_DEFINE_RE.match(line))}


def inside_guard(rendered: str, block: list[str]) -> str:
    """`rendered` (a pico `config.h`) with the lines `block` inside its include guard: before the
    header's last `#endif`, then a blank line. A header with no `#endif` is a `ValueError`: the
    template changed shape, and a block after its guard would be read again on every include."""
    lines = rendered.splitlines(keepends=True)
    last = max((i for i, line in enumerate(lines) if re.match(r"\s*#\s*endif\b", line)), default=None)
    if last is None:
        raise ValueError("the pico config template has no #endif to state wz's capabilities before")
    return "".join(lines[:last] + block + ["\n"] + lines[last:])


def with_wz_features(decl: dict, enabled: set[str], rendered: str, platform: str | None = None) -> str:
    """`rendered` (a pico `config.h`, for `platform`) with every capability of
    `wz_own_header_features` there stated as the build of the features `enabled` carries it,
    `#define ZEXT_FEATURE_<ID> 0|1` as pico states its own switches, inside the include guard
    (`inside_guard`)."""
    block = ["/* The capabilities of this library that no Z_FEATURE_* switch states, each 1\n",
             " * when this build has it, as the build's conformance statement states them. */\n"]
    absent = sorted(absent_switches(decl, platform))
    if absent:
        block += [f"/* zenoh-pico's port for {platform} has not {', '.join(absent)}: each is 0 above,\n",
                  " * and a capability of this library one of them names is stated here. */\n"]
    unstated = sorted(header_unstated_switches(decl) - set(absent))
    if unstated:
        block += [f"/* {', '.join(unstated)} declare zenoh-pico's own implementation of a plane this\n",
                  " * library carries as its own: each is 0 above, and the capability it names is\n",
                  " * stated here. */\n"]
    block += [f"#define {wz_feature_macro(cid)} {int(cid in enabled)}\n"
              for cid in wz_own_header_features(decl, platform)]
    return inside_guard(rendered, block)


def limit_build_values(decl: dict, env: dict[str, str]) -> dict[str, int]:
    """Each limit's value in a cargo build of the pico ABI run in `env`, as the build reads it
    (`caps_generated.rs`): the `WZ_LIMIT_<ID>` the environment states, else what that build takes
    with none stated (`built_limit_values`).
    A stated value that is not decimal digits, or that 64 bits do not hold, is a `ValueError`, as
    the build refuses it when it compiles: a header states no number its library was not built
    with."""
    values: dict[str, int] = {}
    for lim in decl["limits"]:
        text = env.get(lim["kconfig"])
        if text is None:
            continue
        if text.isascii() and text.isdigit() and int(text) < 1 << 64:
            values[lim["id"]] = int(text)
        else:
            raise ValueError(f"a WZ_LIMIT_* value is not a 64-bit decimal number "
                             f"({lim['kconfig']}={text})")
    return built_limit_values(decl["limits"], values, pico=True)


def with_wz_limits(decl: dict, env: dict[str, str], rendered: str) -> str:
    """`rendered` (a pico `config.h`) with the value of every limit in a build run in `env`,
    `#define ZEXT_LIMIT_<ID> <n>` (`limit_build_values`), inside the include guard. A program
    compiled against the header checks what it asks of the library against these as it compiles
    (`wz_node.py --emit-c` writes such checks)."""
    values = limit_build_values(decl, env)
    block = ["/* The value of each limit in this build. A config can lower one a session reads when the\n",
             " * session opens and never raises it, and a limit no config states is this value. A program\n",
             " * checks its own counts against them when it compiles:\n",
             " * _Static_assert(4 <= ZEXT_LIMIT_MAX_SUBSCRIPTIONS, \"four subscribers\"). */\n"]
    for lim in decl["limits"]:
        value = values[lim["id"]]
        # Past `long long`, C gives an unsuffixed decimal no type.
        text = str(value) if value < 1 << 63 else f"{value}ULL"
        unbounded = " /* 0: no bound */" if lim.get("zero_unbounded") else ""
        block.append(f"#define {ZEXT_LIMIT_PREFIX}{lim['id']} {text}{unbounded}\n")
    return inside_guard(rendered, block)


def check_wz_limit_uses(decl: dict, headers: dict[str, str]) -> list[str]:
    """Each `ZEXT_LIMIT_*` name a header of the C ABIs (`headers`, its path to its text) uses that
    neither a rendered pico header nor one of `headers` defines: a limit nobody defines stops every
    program that checks against it from compiling."""
    known = {ZEXT_LIMIT_PREFIX + lim["id"] for lim in decl["limits"]}
    known |= {name for text in headers.values() for name in ZEXT_LIMIT_DEFINE_RE.findall(text)}
    return [f"{path} uses {name}, which no rendered pico header defines"
            for path, text in sorted(headers.items())
            for name in sorted(set(ZEXT_LIMIT_TOKEN_RE.findall(text)) - known)]


# The slots a session numbers its links by (`wz_session_core::link_restriction`, `LinkSlot`): one
# range for each kind of row a link comes from, as wide as the build's limit on those rows, the
# kinds in this order from slot 0. The engines read the limits as `caps`, and `link_slot` reads
# the same limits, so a generator that names a link by its slot reads it here and nowhere else.
LINK_SLOTS = 64
LINK_SLOT_ROWS = (("dial", "MAX_STATIC_CONNECT"), ("listen", "MAX_ADMIN_LOCATORS"),
                  ("multicast", "MAX_SESSION_GROUPS"))
LINK_SLOT_SOURCE = ROOT / "crates" / "wz-session-core" / "src" / "link_restriction.rs"


def link_slot(values: dict[str, int], role: str, row: int) -> int | None:
    """The slot the engines number the link from row `row` of `role`'s rows by (`dial`, the
    connect list; `listen`, the listen list; `multicast`, the session's groups), in a build whose
    limits are `values` (`limit_build_values`, or a composition's resolved limits): connect row
    `r` is `r`, listen row `n` is `MAX_STATIC_CONNECT + n`, group `k` is
    `MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS + k`. `None` for a row past its kind's limit, whose
    link no slot names. A `ValueError` for a role that is none of these, and for limits whose rows
    need more than `LINK_SLOTS` slots, which the build holding them refuses as it compiles."""
    if role not in dict(LINK_SLOT_ROWS):
        raise ValueError(f"{role!r} is no role a link slot is numbered by")
    base, slot = 0, None
    for kind, limit in LINK_SLOT_ROWS:
        width = values[limit]
        if kind == role and 0 <= row < width:
            slot = base + row
        base += width
    if base > LINK_SLOTS:
        raise ValueError(f"{' + '.join(limit for _, limit in LINK_SLOT_ROWS)} is {base}, "
                         f"past the {LINK_SLOTS} link slots")
    return slot


def link_slot_source_problems(text: str) -> list[str]:
    """Why the session core's numbering (`text`, `LINK_SLOT_SOURCE`) is not the one `link_slot`
    reads: another count of slots, or a range whose end is not the sum of the limits of its kind
    and the kinds before it, in `LINK_SLOT_ROWS`'s order."""
    problems = []
    if f"pub const LINK_SLOTS: u8 = {LINK_SLOTS};" not in text:
        problems.append(f"LINK_SLOTS is not {LINK_SLOTS}")
    for n, end in enumerate(("LISTENER_BASE", "GROUP_BASE", "GROUP_END")):
        found = re.search(rf"const {end}: u8 =\s*slot_bound\(([^;]*)\);", text)
        named = re.findall(r"caps::([A-Z_]+)", found.group(1)) if found else []
        if named != [limit for _, limit in LINK_SLOT_ROWS[:n + 1]]:
            problems.append(f"{end} is not the end of {' + '.join(l for _, l in LINK_SLOT_ROWS[:n + 1])}")
    return problems


def check_wz_feature_uses(decl: dict, headers: dict[str, str]) -> list[str]:
    """Each `ZEXT_FEATURE_*` name a header of the C ABIs (`headers`, its path to its text) tests
    that no rendered pico header defines: a test of a macro nobody defines hides its declarations
    in every build, which a program reads as a door the library has not."""
    known = {wz_feature_macro(cid)
             for platform in [None, *(p["id"] for p in decl["platforms"])]
             for cid in wz_own_header_features(decl, platform)}
    out: list[str] = []
    for path, text in sorted(headers.items()):
        for name in sorted(set(ZEXT_FEATURE_TOKEN_RE.findall(text)) - known):
            out.append(f"{path} tests {name}, which no rendered pico header defines")
    return out


# ---------------------------------------------------------------------------------------------
# the derived files
# ---------------------------------------------------------------------------------------------


def generated_header(comment: str, emit: str) -> list[str]:
    return [
        f"{comment} {SPDX}",
        f"{comment} {COPYRIGHT}",
        comment,
        f"{comment} GENERATED from deploy/wz-config.toml by scripts/lib/wz_config.py --emit {emit}.",
        f"{comment} Do not edit: `wz_config.py --check` fails when this file is stale.",
    ]


def emit_kconfig_capabilities(decl: dict) -> str:
    lines = generated_header("#", "kconfig-capabilities") + [
        "",
        'menu "wz C ABI capabilities"',
        "",
    ]
    caps = decl["caps"]
    for cid in decl["order"]:
        cap = caps[cid]
        lines.append(f"config {cap['kconfig']}")
        lines.append(f'\tbool "{cid}"')
        lines.append("\tdefault y" if kconfig_default_on(cap) else "\tdefault n")
        if cap.get("provided_by"):
            lines.append("\tdepends on " + " || ".join(caps[p]["kconfig"] for p in cap["provided_by"]))
        if cap.get("rides_on_any"):
            lines.append("\tdepends on " + " || ".join(caps[h]["kconfig"] for h in cap["rides_on_any"]))
        for dep in cap["implies"]:
            lines.append(f"\tselect {caps[dep]['kconfig']}")
        lines.append("\thelp")
        lines.append(f"\t  {cap['help']}")
        flags, combine = pico_switches(decl, cid)
        if len(flags) == 1:
            lines.append(f"\t  zenoh-pico's switch for it: {flags[0]}.")
        elif flags and combine == "all":
            lines.append(f"\t  zenoh-pico has it when all of these are on: {', '.join(flags)}.")
        elif flags:
            lines.append(f"\t  zenoh-pico's switches for it, either of which asks for it: "
                         f"{', '.join(flags)}.")
        lines.append(f"\t  Exported by: {', '.join(a for a in cap['abis'] if a != 'core')}.")
        lines.append("")
    lines.append("endmenu")
    return "\n".join(lines) + "\n"


def limit_reader_symbol(decl: dict, lim: dict) -> str | None:
    """The Kconfig symbol of the capability whose machines alone read `lim` (`read_by`), which the
    limit's own symbol depends on; None for a limit every build that has it reads."""
    if "read_by" not in lim:
        return None
    return decl["caps"][lim["read_by"]]["kconfig"]


def limit_presets_by_default() -> bool:
    """Whether a Kconfig build that states nothing holds the limits zenoh-pico bounds itself at
    its own bound: it does, as every default of the Kconfig is zenoh-pico's own build
    (`kconfig_original`)."""
    return kconfig_original() == LIMIT_PRESET_ORIGINAL


def emit_kconfig_limits(decl: dict) -> str:
    out = generated_header("#", "kconfig-limits") + [
        "",
        'menu "wz limits"',
        "",
        'comment "Each limit sizes a table of every session of the image; a build states its own."',
        "",
    ]
    presets = limit_presets(decl["limits"])
    if presets:
        out += [
            f"config {LIMIT_PRESET_SWITCH}",
            '\tbool "The limits zenoh-pico bounds itself, at its own bound"',
        ] + (["\tdefault y"] if limit_presets_by_default() else []) + [
            "\thelp",
            "\t  Each limit zenoh-pico bounds by a constant or a structure of its own build that",
            "\t  no value switch sets (the peers a listener holds, the links accepted at once,",
            "\t  its one receive and one write buffer) defaults to that bound instead of the",
            "\t  value that sizes a host's session; each preset's reason cites the bound in",
            "\t  zenoh-pico's source. A limit zenoh-pico bounds by no count, a list on its heap,",
            "\t  keeps the build's value. On by default, as zenoh-pico's own build is; the zenoh",
            "\t  and zenoh-c defconfigs turn it off. A limit an image states is its own either way.",
            "",
        ]
    bare = no_os_defaults(decl["limits"])
    if bare:
        out += [
            f"config {LIMIT_NO_OS_SWITCH}",
            "\tbool",
            "\thelp",
            "\t  The image's Rust target has no operating system (target_os \"none\"), as a",
            "\t  microcontroller image's library has: each limit declared with a default for",
            "\t  such a target takes it here, as the Rust build itself does when no value is",
            "\t  stated. It has no prompt: an image's own Kconfig turns it on (the Zephyr",
            "\t  images', deploy/zephyr-common/Kconfig.wz), and a host's configuration cannot.",
            "\t  A limit an image states is its own either way.",
            "",
        ]
    for lim in decl["limits"]:
        out.append(f"config {lim['kconfig']}")
        out.append(f'\tint "{lim["id"]}"')
        reader = limit_reader_symbol(decl, lim)
        if reader is not None:
            # A configuration without the capability reads the limit nowhere, so there the symbol
            # has no value: an assignment is refused, and the build's environment states none.
            out.append(f"\tdepends on {reader}")
        if lim["kind"] == "parameter":
            # The range the code runs with, so menuconfig refuses what the build would.
            out.append(f"\trange {lim['range'][0]} {lim['range'][1]}")
        elif "most" in lim:
            out.append(f"\trange 0 {lim['most']}")
        if lim["id"] in presets:
            # Kconfig takes the first default whose condition holds.
            out.append(f"\tdefault {presets[lim['id']]} if {LIMIT_PRESET_SWITCH}")
        if lim["id"] in bare:
            out.append(f"\tdefault {bare[lim['id']]} if {LIMIT_NO_OS_SWITCH}")
        source = default_source(decl, lim)
        out.append(f"\tdefault {source['kconfig'] if source else lim['default']}")
        out.append("\thelp")
        for line in lim["help"].strip().splitlines():
            out.append(f"\t  {line}" if line else "\t")
        if "derived" in lim:
            out += ["\t"] + [f"\t  {line}" for line in derived_help(lim)]
        if source:
            out += ["\t", f"\t  Its default is the value {source['id']} takes."]
        out.append("")
    out.append("endmenu")
    return "\n".join(out) + "\n"


def rust_const(name: str, value: str, visibility: str = "pub(super) ") -> list[str]:
    """`<visibility>const <name>: usize = <value>;` laid out as rustfmt lays it out."""
    one = f"{visibility}const {name}: usize = {value};"
    if len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"{visibility}const {name}: usize =", f"    {value};"]


def rust_limit_const(name: str, kconfig: str, default: object) -> list[str]:
    """One limit's const as rustfmt lays it out: on one line when it fits, else after the `=`, and
    one argument a line when the arguments of `limit(..)` are themselves wider than rustfmt keeps
    a call (a long limit name is what makes them so)."""
    args = f'option_env!("{kconfig}"), {default}'
    value = f"limit({args})"
    if len(f"pub(super) const {name}: usize = {value};") > RUST_MAX_WIDTH and len(args) > RUST_FN_CALL_WIDTH:
        return [
            f"pub(super) const {name}: usize = limit(",
            f'    option_env!("{kconfig}"),',
            f"    {default},",
            ");",
        ]
    return rust_const(name, value)


def rust_unread_assert(lim: dict, feature: str) -> list[str]:
    """For a limit only the code of one feature reads (`read_by`, `read_by_feature`), the refusal
    a capability's Kconfig symbol's `depends on` gives, made by the compiler for a build whose
    environment no Kconfig wrote, and the only one for a feature no capability is: in a build of
    the limits' crate without `feature`, a value off the declared default does not compile. The default passes: Zephyr's CMake hands the cargo build every limit symbol
    its Kconfig has a value for, a default among them, and a limit stated at its default is
    nothing stated (`statement_vectors`), the value such a build reads."""
    lid = lim["id"]
    return [
        f"// Read by {feature} alone: a build without it states no value but the default.",
        f'#[cfg(not(feature = "{feature}"))]',
        "const _: () = assert!(",
        f"    {lid} == {lim['default']},",
        f'    "{lid} is stated for a build without {feature}, which reads it nowhere"',
        ");",
    ]


def default_source(decl: dict, lim: dict) -> dict | None:
    """The limit whose value `lim` takes as its default (`default_from`), or `None`."""
    source = lim.get("default_from")
    if source is None:
        return None
    return next(other for other in decl["limits"] if other["id"] == source)


def derived_help(lim: dict) -> list[str]:
    """The lines of a derived limit's help that state its floor, as the resolver holds it."""
    rule = lim["derived"]
    words = (f"At least {derivation_words(lim)} plus {rule['plus']}: the "
             f"resolver raises a value nothing states to it and refuses a value stated under it.")
    return textwrap.wrap(words, width=80, break_long_words=False, break_on_hyphens=False)


def rust_floor_asserts(lim: dict) -> list[str]:
    """For a derived limit, the floor the resolver holds (`derive_limits`), made by the compiler for
    a build whose environment no resolver wrote: a value under its `per` times its `each`, or
    under any of its `max_of`, plus its `plus`, does not compile."""
    lid, plus = lim["id"], lim["derived"]["plus"]
    if "per" in lim["derived"]:
        per, each = lim["derived"]["per"], lim["derived"]["each"]
        floor = f"{per}.saturating_mul({each}).saturating_add({plus})"
        if len(floor) > RUST_CHAIN_WIDTH:
            raise ValueError(f"{lid}: `{floor}` is wider than rustfmt keeps a chain on a line")
        return [
            f"// At least {per} times {each}, plus {plus}.",
            "const _: () = assert!(",
            f"    {lid} >= {floor},",
            f'    "{lid} is under {per} times {each}, plus {plus}, the least it holds"',
            ");",
        ]
    out = [f"// At least the widest of {' and '.join(lim['derived']['max_of'])}, plus {plus}."]
    for source in lim["derived"]["max_of"]:
        out += [
            "const _: () = assert!(",
            f"    {lid} >= {source}.saturating_add({plus}),",
            f'    "{lid} is stated under {source} plus {plus}, the least it holds"',
            ");",
        ]
    return out


def rust_raised_fn() -> list[str]:
    """The step a derived limit's unstated value is raised by, once for each of its sources."""
    return [
        "/// `value`, raised to `each` of `of` and `plus` more: what a derived limit the build states no",
        "/// value of holds at the least.",
        "const fn raised(value: usize, of: usize, each: usize, plus: usize) -> usize {",
        "    let least = of.saturating_mul(each).saturating_add(plus);",
        "    if value < least {",
        "        least",
        "    } else {",
        "        value",
        "    }",
        "}",
        "",
    ]


def rust_raised(lim: dict, default: object) -> list[str]:
    """`<ID>_UNSTATED`, the value of a derived limit the build states none of: `default`, raised to the
    floor the build's values of its sources make, as the resolver raises it (`derive_limits`)."""
    rule = lim["derived"]
    steps = [f"raised(value, {source}, {rule.get('each', 1)}, {rule['plus']})"
             for source in derivation_sources(lim)]
    return ([f"const {lim['id']}_UNSTATED: usize = {{", f"    let value = {default};"]
            + [f"    let value = {step};" for step in steps[:-1]]
            + [f"    {steps[-1]}", "};"])


def rust_pico_or() -> list[str]:
    """The default a limit with a pico preset is compiled with: the preset's value where the session
    core serves the pico ABI alone (`PICO_LIMITS_CFG`), else the declared default."""
    return [
        "/// The default of a limit zenoh-pico bounds itself (`pico_preset`): that bound in a session core",
        "/// that serves the pico ABI alone, as its Kconfig defaults to it, else the declared `own`.",
        "const fn pico_or(pico: usize, own: usize) -> usize {",
        f"    if cfg!({PICO_LIMITS_CFG}) {{",
        "        pico",
        "    } else {",
        "        own",
        "    }",
        "}",
        "",
    ]


def rust_zenoh_or() -> list[str]:
    """The default a limit that states `zenoh_build` or a zenoh preset is compiled with: the zenoh
    preset's value where the session core is built with `ZENOH_LIMITS_FEATURE`, else the declared
    default."""
    return [
        "/// The default of a limit in a zenoh preset's build (`zenoh_build`, `zenoh_preset`):",
        f"/// `zenoh` in a session core built with `{ZENOH_LIMITS_FEATURE}`, else the declared `own`.",
        "const fn zenoh_or(zenoh: usize, own: usize) -> usize {",
        f'    if cfg!(feature = "{ZENOH_LIMITS_FEATURE}") {{',
        "        zenoh",
        "    } else {",
        "        own",
        "    }",
        "}",
        "",
    ]


def rust_no_os_or() -> list[str]:
    """The default a limit with `[limit.no_os]` is compiled with: that value on a target with no
    operating system, else the declared default."""
    return [
        "/// The default of a limit in a build for a target with no operating system (`no_os`): `no_os`",
        "/// on such a target, a microcontroller's image however it is built, else the declared `own`.",
        "const fn no_os_or(no_os: usize, own: usize) -> usize {",
        '    if cfg!(target_os = "none") {',
        "        no_os",
        "    } else {",
        "        own",
        "    }",
        "}",
        "",
    ]


def rust_zenoh_build_note(lim: dict) -> list[str]:
    """What a limit that states `zenoh_build` holds, beside its const: the feature, the key whose
    value it takes, and what Cargo's unification of the core's features does to a graph that holds
    the pico ABI beside the zenoh-c ABI's cooperative engine."""
    return [
        f"// A session core built with `{ZENOH_LIMITS_FEATURE}` (the zenoh-c ABI's `os-host`) takes "
        "zenoh's own",
        f"// `{lim['upstream']['zenoh']}`. Cargo unifies the core's features over one graph: a graph "
        "that",
        "// holds the pico ABI beside the zenoh-c ABI's `os-host` builds the pico ABI at that value too.",
    ]


def rust_zenoh_preset_note(lim: dict) -> list[str]:
    """What a limit with a zenoh preset holds, beside its const: the feature it takes the preset's
    value under."""
    return [
        f"// A zenoh preset's build (`{ZENOH_LIMITS_FEATURE}`, the zenoh-c ABI's `os-host`) takes "
        "its",
        "// `zenoh_preset` value: upstream has no such bound.",
    ]


def emit_rust_crate_limits(decl: dict, crate: str) -> str:
    """The module a crate below the session core reads the limits it sizes storage by from
    (`crate` of a `[[limit]]`): the same value the session core's `caps_generated.rs` compiles,
    the crate's own `limit` reading the build's environment. No zenoh preset's build reaches
    such a crate (`validate_limit_crates`), so each limit is read at its declared default."""
    own = [lim for lim in decl["limits"] if lim.get("crate") == crate]
    out = generated_header("//", f"rust-limits:{crate}") + [
        "",
        "//! The value of each limit this crate sizes storage by, as its code reads it: the number the",
        "//! build's environment states as `WZ_LIMIT_<NAME>`, or the declared default when it states",
        "//! none. The session core reads the same declaration (`caps.rs`).",
        "",
        "use super::limit;",
        "",
    ]
    for lim in own:
        default: object = lim["default"]
        if "default_from" in lim:
            default = lim["default_from"]
        out += rust_limit_const(lim["id"], lim["kconfig"], default)
    return "\n".join(out) + "\n"


def emit_rust_limits(decl: dict) -> str:
    zenoh = zenoh_build_defaults(decl["limits"])
    out = generated_header("//", "rust-limits") + [
        "",
        "//! The value of each limit as the code reads it: the number the build's environment states",
        "//! as `WZ_LIMIT_<NAME>`, or the declared default when it states none. The names the code uses",
        "//! are bound to these in `caps.rs`, beside the documentation of each.",
        "",
        "use super::limit;",
        "",
    ]
    bare = no_os_defaults(decl["limits"])
    presets = limit_presets(decl["limits"])
    if zenoh:
        out += rust_zenoh_or()
    if presets:
        out += rust_pico_or()
    if bare:
        out += rust_no_os_or()
    if any("derived" in lim for lim in decl["limits"]):
        out += rust_raised_fn()
    for lim in decl["limits"]:
        default: object = lim["default"]
        if lim["id"] in zenoh:
            out += rust_zenoh_preset_note(lim) if "zenoh_preset" in lim \
                else rust_zenoh_build_note(lim)
            default = f"zenoh_or({zenoh[lim['id']]}, {lim['default']})"
        elif lim["id"] in bare:
            default = f"no_os_or({bare[lim['id']]}, {lim['default']})"
        elif lim["id"] in presets:
            default = f"pico_or({presets[lim['id']]}, {lim['default']})"
        elif "default_from" in lim:
            default = lim["default_from"]
        if "derived" in lim:
            out += rust_raised(lim, default)
            default = f"{lim['id']}_UNSTATED"
        out += rust_limit_const(lim["id"], lim["kconfig"], default)
        reader = limit_reader_feature(lim)
        if reader:
            out += rust_unread_assert(lim, reader)
        if "derived" in lim:
            out += rust_floor_asserts(lim)
    return "\n".join(out) + "\n"


def limit_scopes(lim: dict) -> list[str]:
    """The scopes that each hold one value of `lim`, widest first: its `scope`, a word or a list."""
    return list(lim["scope"]) if isinstance(lim["scope"], list) else [lim["scope"]]


def rust_stage(stage: str) -> str:
    """A storage profile's binding of a limit as an `Option<Binding>`: `none` is a profile that
    does not read the limit."""
    return "None" if stage == "none" else f"Some(Binding::{camel(stage)})"


def emit_rust_limit_bindings(decl: dict) -> str:
    """The module `caps.rs` includes as `caps::binding`: one `LimitBinding` constant per limit,
    named as the limit is, stating what it does to storage, its scopes, the latest stage each
    storage profile decides it at and what a peer sees of it. Metadata only: no value moves."""
    out = generated_header("//", "rust-limit-bindings") + [
        "",
        "//! Where each limit is bound, as the declaration states it: what the limit does to storage, the",
        "//! scopes that each hold one value, the latest stage each storage profile decides it at, and what",
        "//! a peer sees of it. The limit's value is the constant of the same name in `crate::caps`.",
    ]
    if decl["limits"]:
        names = ["Binding", "LimitBinding", "LimitKind", "Scope", "Storage", "Wire"]
        if any(lim["kind"] == "bound" for lim in decl["limits"]):
            names.insert(1, "Driven")
        line = "use crate::policy_binding::{" + ", ".join(names) + "};"
        if len(line) <= RUST_MAX_WIDTH:
            out += ["", line]
        else:
            out += ["", "use crate::policy_binding::{",
                    "    " + ", ".join(names) + ",", "};"]
    for lim in decl["limits"]:
        scopes = [f"Scope::{camel(s)}" for s in limit_scopes(lim)]
        if len(", ".join(scopes)) <= RUST_ARRAY_WIDTH:
            scope = [f"    scope: &[{', '.join(scopes)}],"]
        else:
            scope = ["    scope: &["] + [f"        {s}," for s in scopes] + ["    ],"]
        if lim["kind"] == "bound":
            held = f"Some((0, {lim['most']}))" if "most" in lim else "None"
            kind = ["    kind: LimitKind::Bound,",
                    f"    driven: Some(Driven::{camel(lim['driven'])}),",
                    f"    range: {held},"]
        else:
            least, most = lim["range"]
            kind = ["    kind: LimitKind::Parameter,", "    driven: None,",
                    f"    range: Some(({least}, {most})),"]
        out += ["", f"/// Where [`super::{lim['id']}`] is bound.",
                f"pub const {lim['id']}: LimitBinding = LimitBinding {{"] + kind + [
                f"    storage: Storage::{camel(lim['storage'])},"] + scope + [
                f"    binding_heap: {rust_stage(lim['binding_heap'])},",
                f"    binding_fixed: {rust_stage(lim['binding_fixed'])},",
                f"    wire: Wire::{camel(lim['wire'])},",
                "};"]
    return "\n".join(out) + "\n"


def open_limits(decl: dict) -> list[dict]:
    """The limits a stage after the build may decide: every limit that is not a capacity alone or
    a constant of the build. A capacity sizes storage only the build can size, and a build constant
    is a number only the build decides, so each stays a constant of `caps` and a document that
    states one is refused by name."""
    return [lim for lim in decl["limits"] if lim["storage"] not in LIMIT_BUILD_ONLY]


def is_runtime_limit(lim: dict) -> bool:
    """Whether the snapshot of the node or runtime holds `lim` (its widest scope is `runtime`)
    rather than the snapshot of a session, whose links and entities take the session's value."""
    return limit_scopes(lim)[0] == "runtime"


def limit_capacity_rust(lim: dict) -> str:
    """`CAPACITY` of a limit's `LimitSpec`: the storage the build sized by it. A limit that is
    `both` sizes the fixed profile's storage, and the heap's too where `on_heap` is `capacity`; a
    limit that sizes nothing (`quota`) has none in any build. A limit that is `both` and bound at
    the open (`binding_fixed = "open"`) whose open reserves memory by it, a parameter or a bound
    that counts what an open reserves (`open_count`), sizes the rows or bytes a session's arena
    lends it under the build's value, which an engine that lends from an arena does whatever the
    policy of the session core's own tables, so its capacity is `lent_capacity`: no table of that
    engine refuses past it by its storage, and only the domain keeps a document, or a preset laid
    out when the build is compiled, from stating more than the arena lends."""
    value = f"caps::{lim['id']}"
    if "opening" in lim and lim["storage"] == "quota":
        return f"Some({value})"
    if lim["storage"] == "quota":
        return "None"
    if lim["on_heap"] == "capacity":
        return f"Some({value})"
    lent_at_open = lim["kind"] == "parameter" or lim.get("open_count") is True
    if lent_at_open and lim["binding_fixed"] == "open":
        return f"lent_capacity({value})"
    return f"fixed_capacity({value})"


def limit_default_rust(lim: dict, zenoh: int | None = None) -> str:
    """`DEFAULT` of a limit's `LimitSpec`: what the code admits or runs with when no stage after
    the build states a value, which is what the build runs with today. A parameter's is the
    build's value, or its opening under it (`[limit.opening]`), which is `zenoh`, the value a zenoh
    preset's build defaults it to (`zenoh_build_defaults`), in such a build. A bound's is its capacity where the build sized storage by it; elsewhere the
    build's value, where the code refuses past it (`quota`, or `on_heap = "quota"`), with `0`
    read as no bound where the limit says so, and no bound where the heap's growable table
    refuses nothing (`on_heap = "advisory"`)."""
    value = f"caps::{lim['id']}"
    if "opening" in lim:
        opening = lim["opening"]["value"]
        if zenoh is not None:
            opening = f"zenoh_or({zenoh}, {opening})"
        return f"crate::limit_binding::opening_value({opening}, {value})"
    if lim["kind"] == "parameter":
        return value
    if lim["storage"] == "quota":
        zero = "true" if lim.get("zero_unbounded") else "false"
        return f"Quota::from_build({value}, {zero})"
    # Where the heap sizes storage by it or refuses past it, both profiles run with the build's
    # value, which is the fixed profile's capacity too.
    if lim["on_heap"] != "advisory":
        return f"Quota::at_most({value})"
    return "Quota::of_build(Self::CAPACITY, Quota::UNBOUNDED)"


def limit_read_rust(lim: dict) -> str:
    """`READ_FROM_SNAPSHOT` of a limit's `LimitSpec`: whether the machines of its scope read it
    from the snapshot in this build. A limit read from the build is read from none. One read from
    the snapshot by the machines of a capability alone (`read_by`) is read where the limits' crate
    is built with that capability's feature, a crate's features being named after the
    capabilities, and in no other build, which refuses its statement by name; one read by the code
    of a feature no capability is (`read_by_feature`), likewise with that feature."""
    if lim["read"] != LIMIT_READ_SNAPSHOT:
        return "false"
    feature = limit_reader_feature(lim)
    if feature:
        return f'cfg!(feature = "{feature}")'
    return "true"


def rust_assoc_const(name: str, ty: str, value: str) -> list[str]:
    """`const <name>: <ty> = <value>;` in an impl, broken after the `=` when it does not fit."""
    one = f"    const {name}: {ty} = {value};"
    if len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"    const {name}: {ty} =", f"        {value};"]


def limit_spec_rust(lim: dict, zenoh: int | None = None) -> list[str]:
    """One limit's type and its `LimitSpec`, and the `Limited` alias a snapshot holds it in;
    `zenoh` is the value a zenoh preset's build defaults it to, where it has one."""
    name, lid = camel_limit(lim["id"]), lim["id"]
    bound = lim["kind"] == "bound"
    ty = "Quota" if bound else "usize"
    driven = f"Some(Driven::{camel(lim['driven'])})" if bound else "None"
    out = rust_doc(f"`{lid}`: {first_sentence(lim['help'])}", "")
    if "derived" in lim:
        out = derived_least_rust(lim) + out
    out += ["#[derive(Clone, Copy, Debug, PartialEq, Eq)]", f"pub struct {name};", "",
            f"impl LimitSpec for {name} {{", f"    type Value = {ty};",
            f"    const LIMIT: &'static str = {rust_word(lid)};",
            f"    const DRIVEN: Option<Driven> = {driven};"]
    out += rust_assoc_const("READ_FROM_SNAPSHOT", "bool", limit_read_rust(lim))
    out += rust_assoc_const("CAPACITY", "Option<usize>", limit_capacity_rust(lim))
    if bound and lim.get("open_count") is True and "most" in lim:
        domain = (f"LimitDomain::of_count_within(Self::CAPACITY, {lim['most']}, Self::DEFAULT, "
                  "UNSELECTED)")
    elif bound and lim.get("open_count") is True:
        domain = "LimitDomain::of_count(Self::CAPACITY, Self::DEFAULT, UNSELECTED)"
    elif bound and "most" in lim:
        domain = (f"LimitDomain::of_bound_within(Self::CAPACITY, {lim['most']}, Self::DEFAULT, "
                  "DEFAULTS_ONLY)")
    elif bound:
        domain = "LimitDomain::of_bound(Self::CAPACITY, Self::DEFAULT, DEFAULTS_ONLY)"
    else:
        least, most = lim["range"]
        domain = (f"LimitDomain::of_parameter({least}, {most}, Self::CAPACITY, Self::DEFAULT, "
                  "DEFAULTS_ONLY)")
    if "derived" in lim:
        # The floor the resolver holds a statement of the build to (`derive_limits`), held to a
        # statement of a session as well: one under it is outside the domain. Laid out as rustfmt
        # lays out a chain whose first link fills the line.
        out += [f"    const DOMAIN: LimitDomain = {domain}", f"        .at_least({lid}_LEAST);"]
    else:
        out += rust_assoc_const("DOMAIN", "LimitDomain", domain)
    out += rust_assoc_const("DEFAULT", ty, limit_default_rust(lim, zenoh))
    out += ["}", ""]
    # An associated constant is evaluated only where it is used, so the domain's own refusal of a
    # build value outside it is forced here, for every build, whether or not a reader names it.
    out += [f"const _: LimitDomain = {name}::DOMAIN;", ""]
    alias = f"pub type {name}Held = Limited<{name}, {{ {name}::HELD }}>;"
    if len(alias) > RUST_MAX_WIDTH:
        alias_lines = [f"pub type {name}Held =", f"    Limited<{name}, {{ {name}::HELD }}>;"]
    else:
        alias_lines = [alias]
    held = [f"/// How `{lid}` is held: in no byte when its domain is one value."]
    if bound:
        held.append("/// A table the bound limits keeps it so, and asks it [`Limited::admits`].")
    return out + held + alias_lines


def derived_least_rust(lim: dict) -> list[str]:
    """The floor of a derived limit (`[limit.derived]`) as the build's values make it, the const
    its domain is held to (`LimitDomain::at_least`)."""
    rule = lim["derived"]
    if "per" in rule:
        doc = textwrap.wrap(f"The least `{lim['id']}` holds: `{rule['per']}` times {rule['each']}, plus "
                            f"{rule['plus']}.", width=RUST_MAX_WIDTH - 4, break_long_words=False,
                            break_on_hyphens=False)
        value = f"caps::{rule['per']}.saturating_mul({rule['each']}).saturating_add({rule['plus']})"
        if len(value) > RUST_CHAIN_WIDTH:
            raise ValueError(f"{lim['id']}: `{value}` is wider than rustfmt keeps a chain on a line")
        return [f"/// {line}" for line in doc] + rust_const(f"{lim['id']}_LEAST", value,
                                                             visibility="") + [""]
    named = " and ".join(f"`{source}`" for source in rule["max_of"])
    doc = textwrap.wrap(f"The least `{lim['id']}` holds: the widest of {named}, plus {rule['plus']}.",
                        width=RUST_MAX_WIDTH - 4, break_long_words=False, break_on_hyphens=False)
    return ([f"/// {line}" for line in doc]
            + [f"const {lim['id']}_LEAST: usize = crate::limit_binding::widest_plus(", "    &["]
            + [f"        caps::{source}," for source in rule["max_of"]]
            + ["    ],", f"    {rule['plus']},", ");", ""])


def camel_limit(lid: str) -> str:
    """The type of a limit, from its SCREAMING_SNAKE_CASE id: `MAX_SUBSCRIPTIONS` is
    `MaxSubscriptions`."""
    return "".join(part.capitalize() for part in lid.lower().split("_"))


def limit_snapshot_rust(snapshot: str, lims: list[dict], what: str) -> list[str]:
    """The snapshot `snapshot` of `lims`: one array of words, a word for each limit whose domain
    is more than one value, so two snapshots compare as one slice; its build defaults, an accessor
    and a `select_*` per limit, the `LimitField` impl that states which word keeps each limit,
    and the table a reader that names a limit by its id dispatches on, which its `Debug` reads
    the limits' names from."""
    table = {"SessionLimits": "SESSION_LIMITS", "RuntimeLimits": "RUNTIME_LIMITS"}[snapshot]
    prefix = table[:-len('LIMITS')]
    count = f"{prefix}LIMIT_COUNT"
    words = f"{prefix}LIMIT_WORDS"

    def keep(receiver: str, arg: str) -> str:
        """`<receiver>.keep(<arg>);` at a body's indent: one line, which rustfmt keeps so only
        while the argument is within its call width and the line within its width."""
        line = f"        {receiver}.keep({arg});"
        if len(arg) > RUST_FN_CALL_WIDTH or len(line) > RUST_MAX_WIDTH:
            raise ValueError(f"{snapshot}: `{line.strip()}` is wider than rustfmt keeps on a line")
        return line

    out = rust_doc(f"The value of every limit {what}, as one snapshot: what a creator resolved and "
                   "hands the machines of its scope. A machine reads a limit through the accessor of "
                   "its field, never from the build. Each value lies inside the build's domain of "
                   "its limit, and a limit whose domain is one value reads as that value whatever "
                   "was selected ([`Limited::get`]).", "")
    out += ["///"] + rust_doc("The values lie in one array of words, a word for each limit whose "
                              "domain is more than one value ([`LimitField::WORD`]) and none for "
                              "the rest, so two snapshots compare as one slice.", "")
    out += ["#[derive(Clone, Copy, PartialEq, Eq)]", "#[non_exhaustive]", "#[repr(transparent)]",
            f"pub struct {snapshot} {{", f"    words: [usize; {words}],", "}", ""]
    out += [f"/// How many words [`{snapshot}`] keeps its values in."]
    if lims:
        last = camel_limit(lims[-1]["id"])
        out.append(f"const {words}: usize = word_after::<{last}, {snapshot}>();")
    else:
        out.append(f"const {words}: usize = 0;")
    out += ["", f"impl {snapshot} {{",
            "    /// The build defaults: each limit's value as the build states it ([`LimitSpec::DEFAULT`]).",
            "    pub const fn from_build() -> Self {"]
    if lims:
        out += ["        let mut limits = Self {", f"            words: [0; {words}],", "        };"]
        out += [keep("limits", f"&{camel_limit(lim['id'])}Held::build_default()") for lim in lims]
        out.append("        limits")
    else:
        out += ["        Self {", f"            words: [0; {words}],", "        }"]
    out += ["    }", "",
            "    /// The build defaults, evaluated when the build is compiled: one value every creator",
            "    /// copies, so no caller carries a store per field of its own.",
            "    pub const BUILD: Self = Self::from_build();",
            "",
            "    /// The build defaults ([`Self::BUILD`]): the snapshot a creator starts from. A machine",
            "    /// does not call it; it reads the snapshot its creator handed it.",
            "    pub const fn defaults() -> Self {",
            "        Self::BUILD",
            "    }"]
    if lims:
        out += ["",
                "    /// The limit `L` as the snapshot's words keep it ([`LimitField::WORD`]).",
                "    const fn limit<L: LimitField<Self>, const HELD: usize>(&self) -> Limited<L, HELD> {",
                "        Limited::in_words(&self.words, L::WORD)",
                "    }",
                "",
                "    /// Keeps `held` in the snapshot's words, in the word of its limit.",
                "    const fn keep<L: LimitField<Self>, const HELD: usize>(&mut self, held: &Limited<L, HELD>) {",
                "        held.keep_in(&mut self.words, L::WORD);",
                "    }"]
    for lim in lims:
        field = lim["id"].lower()
        ty = "Quota" if lim["kind"] == "bound" else "usize"
        out += ["", f"    /// `{lim['id']}` as this snapshot holds it.",
                f"    pub const fn {field}(&self) -> {ty} {{", f"        self.{field}_held().get()", "    }"]
        name = camel_limit(lim["id"])
        if lim["kind"] == "bound":
            out += ["", f"    /// `{lim['id']}` as the snapshot keeps it, for the table the bound limits to keep",
                    "    /// and ask ([`Limited::admits`]): in no byte where the build allows one value."]
        else:
            out += ["", f"    /// `{lim['id']}` as the snapshot keeps it, for a machine that keeps the value beside",
                    "    /// its own state: in no byte where the build allows one value."]
        held = f"    pub const fn {field}_held(&self) -> {name}Held {{"
        if len(held) <= RUST_MAX_WIDTH:
            out.append(held)
        else:
            out += [f"    pub const fn {field}_held(", "        &self,", f"    ) -> {name}Held {{"]
        out += ["        self.limit()", "    }"]
        out += ["", f"    /// Selects `{lim['id']}`, when the build's domain holds `value`."]
        one = f"    pub fn select_{field}(&mut self, value: {ty}) -> Result<(), OutsideLimitDomain> {{"
        if len(one) <= RUST_MAX_WIDTH:
            out.append(one)
        else:
            out += [f"    pub fn select_{field}(", "        &mut self,", f"        value: {ty},",
                    "    ) -> Result<(), OutsideLimitDomain> {"]
        out += [keep("self", f"&{name}Held::select(value)?"), "        Ok(())", "    }"]
    out += ["}", "", f"impl Default for {snapshot} {{", "    fn default() -> Self {",
            "        Self::BUILD", "    }", "}", "",
            f"impl core::fmt::Debug for {snapshot} {{",
            "    /// Each limit by its id, with the value the snapshot holds.",
            "    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {",
            f"        LimitEntry::fmt_snapshot(&{table}, \"{snapshot}\", self, f)",
            "    }", "}"]
    # A word's index, not a function per limit: every entry of the table selects and reads through
    # the one body of `LimitEntry`, so the table links nothing per limit. Each limit's word follows
    # those of the limit before it, so a limit the build fixes takes none.
    previous = None
    for lim in lims:
        name = camel_limit(lim["id"])
        out += ["", f"// SAFETY: `{snapshot}` is transparent over its words, and this limit's word follows",
                f"// those of the limit before it, inside `{words}`.",
                f"unsafe impl LimitField<{snapshot}> for {name} {{"]
        word = "0" if previous is None else f"word_after::<{previous}, {snapshot}>()"
        out += rust_assoc_const("WORD", "usize", word)
        out.append("}")
        previous = name
    out += ["", f"/// How many limits [`{snapshot}`] holds: the length of [`{table}`].",
            f"pub const {count}: usize = {len(lims)};", ""]
    # The ids as a constant, not a static: the text a row of the table finds its id in is joined
    # from them when the build is compiled, so the table's rows hold no pointer.
    out += rust_doc(f"The id of every limit of [`{snapshot}`], in the order of [`{table}`]: the text "
                    "each row of the table finds its id in is joined from them when the build is "
                    "compiled, so no row holds a pointer to its id.", "")
    out += rust_static_array(f"pub const {prefix}LIMIT_IDS: [&str; {count}] =",
                             [rust_word(lim["id"]) for lim in lims])
    out += ["", f"/// Every limit of [`{snapshot}`] as a reader that names it by its id sees it, in the order of",
            "/// its words."]
    rows = [f"LimitEntry::of::<{camel_limit(lim['id'])}>()" for lim in lims]
    return out + rust_static_array(f"pub static {table}: [LimitEntry<{snapshot}>; {count}] =", rows)


def emit_rust_limit_snapshots(decl: dict) -> str:
    """The module `limits.rs` includes: one type per limit a stage after the build may decide
    (`open_limits`), implementing `LimitSpec` (its kind, who makes it grow, its capacity in this
    build, its domain and the build's value), and the two snapshots that hold one value of each:
    `RuntimeLimits` for a limit whose widest scope is the runtime, `SessionLimits` for the rest.
    Each type states whether the machines of its scope read it from the snapshot
    (`READ_FROM_SNAPSHOT`, the limit's `read`, and the feature of the capability its `read_by`
    names where it names one); the build defaults are what the build runs with, so nothing a
    build does changes."""
    lims = open_limits(decl)
    runtime = [lim for lim in lims if is_runtime_limit(lim)]
    session = [lim for lim in lims if not is_runtime_limit(lim)]
    out = generated_header("//", "rust-limit-snapshots") + [
        "",
        "//! The limits a stage after the build may decide, as the code will read them: each is a field of",
        "//! [`SessionLimits`] or of [`RuntimeLimits`], the snapshots a creator hands its machines. Their",
        "//! build defaults are what the build runs with today ([`LimitSpec::DEFAULT`]), so a snapshot",
        "//! that starts from them changes nothing; a test names another value with the field's",
        "//! `select_*`.",
        "//!",
        "//! Each limit's type implements [`LimitSpec`]: its capacity in this build, the domain the build",
        "//! allows (the build's value alone where `DEFAULTS_ONLY`), and the build's value, which the",
        "//! domain must hold: a constant after each type evaluates its domain, so a build that states a",
        "//! value outside it does not compile. A field holds no byte for a limit whose domain is one value.",
        "",
        "use wz_codecs::packed_names::{packed_len, PackedNames};",
        "",
        "use crate::caps;",
        "use crate::limit_binding::{",
        "    limit_defaults_only, word_after, LimitDomain, LimitEntry, LimitField, LimitSpec, Limited,",
        "    OutsideLimitDomain, Quota,",
        "};",
        "use crate::policy_binding::Driven;",
        "",
        "/// Whether a limit's domain keeps only the build's value: what `WZ_LIMIT_DOMAINS` states, else",
        "/// whether the target has no operating system or nothing after the build states a limit.",
        'const DEFAULTS_ONLY: bool = limit_defaults_only(option_env!("WZ_LIMIT_DOMAINS"));',
        "",
    ]
    if any(lim.get("open_count") is True for lim in lims):
        out += [
            "/// Whether a count the open reserves memory for keeps only the build's value as well: nothing",
            "/// after the build states a limit.",
            'const UNSELECTED: bool = crate::limit_binding::limits_unselected(option_env!("WZ_LIMIT_DOMAINS"));',
            "",
        ]
    out += [
        "/// The capacity of a limit the fixed storage profile sizes storage by and the heap profile",
        "/// does not: `value` where the build's tables are fixed in size, none where they grow.",
        "const fn fixed_capacity(value: usize) -> Option<usize> {",
        "    if crate::bounded::ENFORCES_CAPACITY {",
        "        Some(value)",
        "    } else {",
        "        None",
        "    }",
        "}",
    ]
    if any(limit_capacity_rust(lim).startswith("lent_capacity(") for lim in lims):
        out += [
            "",
            "/// The capacity of a limit whose rows or bytes a session's arena lends when it opens, under the",
            "/// build's value: `value` where the build's tables are fixed in size or its engine lends from",
            "/// an arena (`limits-lent-at-open`), so a stage after the build only lowers it; none where the",
            "/// heap sizes the storage from the session's own value.",
            "const fn lent_capacity(value: usize) -> Option<usize> {",
            "    if crate::bounded::ENFORCES_CAPACITY || crate::limit_binding::LIMITS_LENT_AT_OPEN {",
            "        Some(value)",
            "    } else {",
            "        None",
            "    }",
            "}",
        ]
    # A zenoh preset's build opens a parameter with an opening at upstream's own value of it.
    zenoh = {lid: value for lid, value in zenoh_build_defaults(lims).items()
             if any(lim["id"] == lid and "opening" in lim for lim in lims)}
    if zenoh:
        out += [""] + rust_zenoh_or()[:-1]
    for lim in lims:
        out += [""] + limit_spec_rust(lim, zenoh.get(lim["id"]))
    out += [""] + limit_snapshot_rust("SessionLimits", session, "a session holds")
    out += [""] + limit_snapshot_rust("RuntimeLimits", runtime, "a node or runtime holds")
    out += [""] + capacity_limits_rust(decl)
    return "\n".join(out) + "\n"


def capacity_limits_rust(decl: dict) -> list[str]:
    """`CAPACITY_LIMITS`: the id of every limit that is a capacity alone, and
    `BUILD_CONSTANT_LIMITS`, of every constant of the build (together the limits `open_limits`
    leaves out), so a reader that names a limit by its id tells a limit only the build decides from
    one the build does not have, and refuses each by its own reason, while a reading of what the
    build reserves counts the capacities alone; and `PROCESS_OPEN_COUNTS`, those capacities whose
    count the first open's config states (`process_open_count`)."""
    capacities = [lim for lim in decl["limits"] if lim["storage"] == "capacity"]
    ids = [rust_word(lim["id"]) for lim in capacities]
    constants = [rust_word(lim["id"]) for lim in decl["limits"]
                 if lim["storage"] == LIMIT_BUILD_CONSTANT]
    counted = [rust_word(lim["id"]) for lim in capacities
               if lim.get("process_open_count") is True]
    return [
        "/// Every limit that is a capacity alone, by its id: the build sizes storage by it, so neither",
        "/// snapshot holds it and a document that states it is refused by name. The build's value is",
        "/// the storage itself, except for those in [`PROCESS_OPEN_COUNTS`], whose build value is the",
        "/// most the process reserves.",
    ] + packed_names_rust("CAPACITY_LIMITS", "CAPACITY_LIMIT_IDS", ids) + [
        "",
        "/// Every limit that is a constant of the build, by its id: a number the code runs with that",
        "/// sizes no storage and only the build decides, so neither snapshot holds it, a document that",
        "/// states it is refused by name, and no reading of what the build reserves counts it.",
    ] + packed_names_rust("BUILD_CONSTANT_LIMITS", "BUILD_CONSTANT_LIMIT_IDS", constants) + [
        "",
        "/// The capacities of the process pools whose count the config of the process's first open",
        "/// states, each up to the build's value, after which the pools are fixed: the build's value is",
        "/// the most the process reserves, and the first open's config the count it does reserve.",
    ] + rust_static_array(f"pub static PROCESS_OPEN_COUNTS: [&str; {len(counted)}] =", counted)


def packed_names_rust(name: str, list_name: str, items: list[str]) -> list[str]:
    """The `static` `name`, the Rust words `items` packed (`wz_codecs::packed_names`), after its
    doc comment, and the list `list_name` it is made of: a table a shared library reads in place,
    which a table of the words' addresses is not, its loader relocating that in every process."""
    head = f"pub static {name}: PackedNames<{len(items)}, {{ packed_len(&{list_name}) }}> ="
    tail = f"PackedNames::new({list_name});"
    one = f"{head} {tail}"
    static = [one] if len(one) <= RUST_MAX_WIDTH else [head, f"    {tail}"]
    return static + ["", f"/// The words [`{name}`] packs, in its order."] + rust_static_array(
        f"const {list_name}: [&str; {len(items)}] =", items)


def first_sentence(text: str) -> str:
    """The first sentence of a help, on one line: up to the first full stop that a space or the
    end follows, so the stops inside an address or a number do not end it."""
    flat = " ".join(text.split())
    match = re.search(r"\.(?=\s|$)", flat)
    return flat[: match.end()] if match else flat


def schema_annotations(row: dict, keys: tuple[str, ...]) -> dict:
    """Where a policy or a limit is bound, as `x-zext-<key>` annotations of its schema."""
    return {f"x-zext-{key.replace('_', '-')}": row[key] for key in keys if key in row}


def emit_config_schema(decl: dict) -> str:
    """The JSON Schema (draft 2020-12) of the run-time document: under `zext`, `policies` holds each
    policy a stage after the build decides (its `binding` is not `build`), as the enum of its
    values, and `limits` each limit that is not a capacity alone (`open_limits`) and that the
    build's machines read from a statement (`read = "snapshot"`; one read from the build would be
    refused by name at the open, so it is no member a document may state): a bound as an
    integer of at least 1 or `"unbounded"`, a parameter as an integer in its range with the
    declared default. Each carries its help's first sentence and where it is bound (`x-zext-*`). The build may narrow a policy's values further (its domain), which a
    document is checked against when it is applied, not here. `profile` is the enum of the
    declared profiles' ids, present only where the declaration states one. `key-ids` is the shape
    of the key ids every node shares, present where the declaration has `key-wire-form`, and
    `link-sets` the sets of links the entities of the closed key set name by number, where it
    has `entity-link-restriction`.
    `version` is the version of the format the readers read, and `transport` what the links of a
    session open on, both in every schema. `owned-address` is the node's own IPv4 address, which
    a zid the `address-ports` value of `zid-derivation` derives is headed by."""
    policies = {}
    for pol in decl["policies"]:
        if pol["binding"] == "build":
            continue
        policies[pol["id"]] = {
            "description": first_sentence(pol["help"]),
            "enum": policy_values(pol),
            "default": pol["default"],
            **schema_annotations(pol, ("scope", "binding", "mutability", "boundary", "wire")),
        }
    limits = {}
    for lim in open_limits(decl):
        if lim.get("read") != LIMIT_READ_SNAPSHOT:
            continue
        if lim["kind"] == "bound":
            # A stated bound admits at least one: `0` would refuse everything, and no bound is
            # stated as the word. A build with a capacity narrows it further (its domain).
            count = {"type": "integer", "minimum": 1}
            if "most" in lim:
                count["maximum"] = lim["most"]
            value = {"oneOf": [count, {"const": "unbounded"}]}
        else:
            value = {"type": "integer", "minimum": lim["range"][0], "maximum": lim["range"][1],
                     "default": lim["default"]}
        limits[lim["id"]] = {
            "description": first_sentence(lim["help"]),
            **value,
            **schema_annotations(lim, ("kind", "driven", "storage", "scope", "binding_heap",
                                       "binding_fixed", "wire")),
        }
    members: dict = {
        "version": {
            "description": ("The version of the document's format; this build reads version "
                            f"{DOCUMENT_VERSION} and refuses any other."),
            "const": DOCUMENT_VERSION,
        },
    }
    profiles = decl.get("profiles", [])
    if profiles:
        members["profile"] = {
            "description": ("The profile the document starts from: a named set of policy values "
                            "the build declares, which the document's own policies override. "
                            "The profile of an original, named by its id, opens a session that "
                            "behaves as that original where the build holds it."),
            "enum": [prof["id"] for prof in profiles] + list(BASE_ABI),
        }
    members["policies"] = {"type": "object", "properties": policies, "additionalProperties": False}
    members["limits"] = {"type": "object", "properties": limits, "additionalProperties": False}
    # `zext/key-ids`, read by a build with the `shared-key-ids` capability: its forms are the values
    # of `key-wire-form`, and how many entries a dictionary may have is the session's
    # MAX_SHARED_KEY_IDS, which the document's own `limits` may state, so the schema states no
    # bound of its own.
    forms = next((policy_values(pol) for pol in decl["policies"] if pol["id"] == "key-wire-form"),
                 None)
    if forms is not None:
        members["key-ids"] = {
            "description": ("The key ids every node of a deployment shares (the shared-key-ids "
                            "capability): a dictionary of key expressions by id, and the "
                            "key-wire form of an endpoint stated apart from the session's."),
            "type": "object",
            "properties": {
                "dictionary": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {"type": "integer", "minimum": 1, "maximum": 65535},
                            "key": {"type": "string", "minLength": 1},
                        },
                        "required": ["id", "key"],
                        "additionalProperties": False,
                    },
                },
                "links": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "locator": {"type": "string", "minLength": 1},
                            "form": {"enum": forms},
                        },
                        "required": ["locator", "form"],
                        "additionalProperties": False,
                    },
                },
            },
            "additionalProperties": False,
        }
    # `zext/link-sets`, read by the pico ABI's document door in a build with the
    # `entity-link-table` capability: the sets `zext_config_set_link_sets` is lent, numbered from 1
    # in the list's order, each the slots of a set, which the reader judges as that door does (a
    # slot below 64, each once; at most 255 sets). With `named-link-sets` a set may name group rows
    # by their ids beside its slots, or in their place, and bear a name no other set bears; each
    # under the rule of a link's name (`LinkName`, at most 31 bytes).
    link_name = {"type": "string", "pattern": "^[A-Za-z][A-Za-z0-9_-]*$", "maxLength": 31}
    if any(pol["id"] == "entity-link-restriction" for pol in decl["policies"]):
        members["link-sets"] = {
            "description": ("The sets of links the entities of the closed key set name by number, "
                            "from 1 in the list's order: an entity declared with none takes the "
                            "set its own row names (the entity-link-table capability of the pico "
                            "ABI)."),
            "type": "array",
            "maxItems": 255,
            "items": {
                "type": "object",
                "properties": {
                    "links": {
                        "type": "array",
                        "items": {"type": "integer", "minimum": 0, "maximum": 63},
                        "uniqueItems": True,
                    },
                    "groups": {
                        "description": ("The ids of the group rows whose groups the set names "
                                        "(the named-link-sets capability of the pico ABI)."),
                        "type": "array",
                        "items": link_name,
                        "uniqueItems": True,
                    },
                    "name": dict(link_name, description=(
                        "The set's own name, which the document and the program composing it "
                        "read (the named-link-sets capability of the pico ABI).")),
                },
                "anyOf": [
                    {"required": ["links"], "properties": {"links": {"minItems": 1}}},
                    {"required": ["groups"], "properties": {"groups": {"minItems": 1}}},
                ],
                "additionalProperties": False,
            },
        }
    # `zext/e2e`, read by the pico ABI's document door in a build with the `config-e2e` capability:
    # the node the program runs as and the deployment's message catalog, which the door reads by the
    # catalog's own rules, so the schema states the catalog's shape no further than an object.
    members["e2e"] = {
        "description": ("End-to-end protection of the node's messages: the node the program runs "
                        "as, and the message catalog of its deployment, by which each session "
                        "protects what it puts on a protected message the node publishes and "
                        "judges what it receives on one it subscribes to (the config-e2e "
                        "capability of the pico ABI)."),
        "type": "object",
        "properties": {
            "node": {"type": "string", "minLength": 1},
            "catalog": {"type": "object"},
        },
        "required": ["node", "catalog"],
        "additionalProperties": False,
    }
    # `zext/owned-address`, read by every build: the reader refuses text that is no IPv4 address of
    # a node (the unspecified, a multicast and the broadcast address), which `format` does not say.
    members["owned-address"] = {
        "description": ("The node's own IPv4 address, dotted, which heads the zid "
                        "zid-derivation = address-ports derives in place of the address of a "
                        "listener, so that a node that only dials derives one."),
        "type": "string",
        "format": "ipv4",
    }
    members["transport"] = {
        "description": ("What the links of the session open on: the system's sockets, or the "
                         "transport the program hands the open, which then refuses to open "
                         "without it."),
        "enum": list(DOCUMENT_TRANSPORTS),
        "default": DOCUMENT_TRANSPORTS[0],
    }
    doc = {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        # Shipped in the library's package, so its prose names no file of this repository and
        # not the implementation: the generated banner of the repository's other outputs is not it.
        "$comment": ("Generated from the build's declaration of its policies and limits. Do not "
                     "edit: the generator's check fails when this file is stale."),
        "title": "Run-time configuration",
        "description": ("The policies and limits a document may state when a node opens or while "
                        "it runs. A policy the build fixes, a limit only the build sizes, and a "
                        "limit no machine of the build reads from a statement are not here."),
        "type": "object",
        "properties": {
            "zext": {
                "type": "object",
                "properties": members,
                "additionalProperties": False,
            },
        },
    }
    return json.dumps(doc, indent=2, ensure_ascii=True) + "\n"


def rust_word(text: str) -> str:
    """A string literal of a word the declaration names: an id, an ABI, an environment name or a
    policy value. Such a word needs no escaping, and one that would is refused here rather than
    escaped differently from the JSON the statement digests."""
    if not re.fullmatch(r"[A-Za-z0-9_.:-]+", text):
        raise ValueError(f"{text!r} is not a declaration word")
    return f'"{text}"'


def _refuses_word(text: str) -> bool:
    """Whether `rust_word` refuses `text` (the selftest's probe of the refusal)."""
    try:
        rust_word(text)
    except ValueError:
        return True
    return False


def _refuses_toml(text: str) -> bool:
    """Whether `read_decl_toml` refuses `text` (the selftest's probe of the refusal)."""
    try:
        read_decl_toml(text)
    except ValueError:
        return True
    return False


def _refuses_env(decl: dict, env: dict[str, str]) -> bool:
    """Whether `env_statement` refuses `env` (the selftest's probe of the refusal)."""
    try:
        env_statement(decl, "pico", [], env, {})
    except ValueError:
        return True
    return False


def _refuses_domain(pol: dict, env: dict[str, str]) -> bool:
    """Whether `policy_domain` refuses `env` for `pol` (the selftest's probe of the refusal)."""
    try:
        policy_domain(pol, env)
    except ValueError:
        return True
    return False


def _refuses_uncarried(pol: dict, env: dict[str, str]) -> bool:
    """Whether `policy_domain` refuses `env` for `pol` in a build without its capability."""
    try:
        policy_domain(pol, env, carried=False)
    except ValueError:
        return True
    return False


def _refuses_env_of(decl: dict, features: list[str], env: dict[str, str]) -> bool:
    """Whether `env_statement` refuses `env` for a pico build with `features`."""
    try:
        env_statement(decl, "pico", features, env, {})
    except ValueError:
        return True
    return False


def _refuses_text(text: str) -> bool:
    """Whether `rust_text` refuses `text` (the selftest's probe of the refusal)."""
    try:
        rust_text(text)
    except ValueError:
        return True
    return False


class RustWords(str):
    """A `&[<word>, ...]` slice literal that also keeps its items, so a layout that puts it on a
    line of its own can break it one item a line where rustfmt would."""

    items: list[str]

    def __new__(cls, items: list[str]) -> "RustWords":
        out = super().__new__(cls, "&[" + ", ".join(items) + "]")
        out.items = items
        return out


def rust_tuple_rows(rows: list[list[str]]) -> list[str]:
    """Array rows of tuples, each laid out as rustfmt lays it out: on one line when its elements
    fit the call width, else one element a line, and an element that is a slice of words
    ([`RustWords`]) one item a line when it does not fit rustfmt's array width or the line."""
    out: list[str] = []
    for parts in rows:
        inner = ", ".join(parts)
        if len(inner) <= RUST_FN_CALL_WIDTH and len(f"    ({inner}),") <= RUST_MAX_WIDTH:
            out.append(f"    ({inner}),")
            continue
        out.append("    (")
        for p in parts:
            if isinstance(p, RustWords) and (len(", ".join(p.items)) > RUST_ARRAY_WIDTH
                                              or len(f"        {p},") > RUST_MAX_WIDTH):
                out += ["        &["] + [f"            {item}," for item in p.items] + ["        ],"]
            else:
                out.append(f"        {p},")
        out.append("    ),")
    return out


def rust_word_list(words: list[str]) -> RustWords:
    return RustWords([rust_word(w) for w in words])


def emit_rust_conformance_items(decl: dict) -> str:
    """The questions a conformance statement answers (decision C15), for a build script: each
    capability with the ABIs that export it, each limit with the environment name its value is
    stated by and its default, and each policy with its environment name, the values it may take
    and upstream's. `wz-conformance-build` reads the answers of the build it runs in and digests
    them as `statement_digest` does."""
    out = generated_header("//", "rust-conformance-items") + [
        "",
        "//! The questions a conformance statement answers (a build states what it is, from",
        "//! the configuration it was built with), in the declaration's order, and where a",
        "//! build script finds each answer.",
        "",
        "/// `format` of the statement.",
        f"pub const FORMAT: &str = {rust_word(STATEMENT_FORMAT)};",
        "/// `format_version` of the statement.",
        f"pub const FORMAT_VERSION: u32 = {STATEMENT_FORMAT_VERSION};",
        "/// The declaration's `catalog_version`.",
        f"pub const CATALOG_VERSION: u32 = {decl['catalog_version']};",
        "",
        "/// The features that build a library for a platform other than a host, each with its word.",
        # One line, as rustfmt lays out a short array; the list is one row per platform.
        "pub const PLATFORM_FEATURES: &[(&str, &str)] = &["
        + ", ".join(f"({rust_word(feature)}, {rust_word(platform)})"
                    for feature, platform in STATEMENT_PLATFORM_FEATURES)
        + "];",
        "",
        "/// Each capability and the ABIs that export it: its cargo feature in those crates has its id.",
        "pub const CAPABILITIES: &[(&str, &[&str])] = &[",
    ]
    out += rust_tuple_rows([[rust_word(cid), rust_word_list(list(decl["caps"][cid]["abis"]))]
                            for cid in decl["order"]])
    arm: dict[str, list[str]] = {}
    for abi in ABIS:
        for switch in arm_switches(decl, abi):
            arm.setdefault(switch, []).append(abi)
    out += [
        "];",
        "",
        "/// Each layout switch that is not a capability (`wz_config.arm_switches`) and the ABIs whose",
        "/// crate has it as a feature: it selects the arm of the C types a program allocates.",
        "pub const ARM: &[(&str, &[&str])] = &[",
    ]
    out += rust_tuple_rows([[rust_word(switch), rust_word_list(abis)] for switch, abis in arm.items()])
    out += [
        "];",
        "",
        "/// Each limit, the environment name a build states it by, and its default.",
        "pub const LIMITS: &[(&str, &str, u64)] = &[",
    ]
    out += rust_tuple_rows([[rust_word(lim["id"]), rust_word(lim["kconfig"]), str(lim["default"])]
                            for lim in decl["limits"]])
    by_id = {lim["id"]: lim for lim in decl["limits"]}
    out += [
        "];",
        "",
        "/// The name the session core states by whether it was built for a zenoh preset (`1`) or",
        f"/// not (`0`): its feature `{ZENOH_LIMITS_FEATURE}`, as a crate that depends on it directly reads it.",
        f"pub const ZENOH_LIMITS_STATED_BY: &str = {rust_word(ZENOH_LIMITS_STATED_BY)};",
        "/// Each limit whose default is zenoh's own in a session core built for a zenoh preset: its",
        "/// environment name and that value.",
    ]
    out += rust_const_rows("pub const ZENOH_LIMITS: &[(&str, u64)] =",
                           [[rust_word(by_id[lid]["kconfig"]), str(value)]
                            for lid, value in zenoh_build_defaults(decl["limits"]).items()])
    out += [
        "",
        "/// The name the session core states by whether it serves the pico ABI alone (`1`) or not (`0`),",
        "/// as a crate that depends on it directly reads it.",
        f"pub const PICO_LIMITS_STATED_BY: &str = {rust_word(PICO_LIMITS_STATED_BY)};",
        "/// Each limit zenoh-pico bounds itself, whose default is that bound in such a core: its",
        "/// environment name and that value.",
    ]
    out += rust_const_rows("pub const PICO_LIMITS: &[(&str, u64)] =",
                           [[rust_word(by_id[lid]["kconfig"]), str(value)]
                            for lid, value in limit_presets(decl["limits"]).items()])
    out += [
        "",
        "/// Each limit derived from others, the environment names of those, and the `each` and `plus` of",
        "/// its floor: with none stated it is at least the widest of them times `each`, plus `plus`.",
    ]
    out += rust_const_rows("pub const LIMIT_FLOORS: &[(&str, &[&str], u64, u64)] =",
                           [[rust_word(lim["kconfig"]),
                             rust_word_list([by_id[lid]["kconfig"] for lid in derivation_sources(lim)]),
                             str(lim["derived"].get("each", 1)), str(lim["derived"]["plus"])]
                            for lim in decl["limits"] if "derived" in lim])
    out += [
        "",
        "/// Each limit whose default is its own in a build for a platform with no operating system,",
        "/// as the session core compiles it on such a target: its environment name and that value.",
    ]
    out += rust_const_rows("pub const NO_OS_LIMITS: &[(&str, u64)] =",
                           [[rust_word(by_id[lid]["kconfig"]), str(value)]
                            for lid, value in no_os_defaults(decl["limits"]).items()])
    out += [
        "",
        "/// Each policy, the environment name a build states it by, the values it may take (`off`",
        "/// and `on` for a bool), and its declared default, zenoh-pico's own value.",
        "pub const POLICIES: &[(&str, &str, &[&str], &str)] = &[",
    ]
    out += rust_tuple_rows([
        [rust_word(pol["id"]), rust_word(pol["kconfig"]), rust_word_list(policy_values(pol)),
         rust_word(pol["default"])]
        for pol in decl["policies"]])
    out += ["];"]
    carried = [[rust_word(pol["kconfig"]), rust_word(pol["capability"])]
               for pol in decl["policies"] if "capability" in pol]
    out += [
        "",
        "/// Each policy that turns on what a capability's code carries: its environment name and the",
        "/// capability. A build without that capability's feature runs its first value alone.",
    ]
    if carried:
        out += ["pub const CARRIED: &[(&str, &str)] = &["] + rust_tuple_rows(carried) + ["];"]
    else:
        out.append("pub const CARRIED: &[(&str, &str)] = &[];")
    out += ["",
            "/// Each ABI and the original it stands in for, whose own value of a policy its sessions",
            "/// open at where the build states none and its domain holds it."]
    out += rust_const_rows("pub const ORIGINALS: &[(&str, &str)] =",
                           [[rust_word(abi), rust_word(original)]
                            for original, abi in BASE_ABI.items()])
    out += ["",
            "/// Each policy whose value in an original's own build is not its declared default: its",
            "/// environment name, the original and that value."]
    out += rust_const_rows("pub const ORIGINAL_DEFAULTS: &[(&str, &str, &str)] =",
                           [[rust_word(pol["kconfig"]), rust_word(original), rust_word(value)]
                            for pol in decl["policies"]
                            for original, value in own_defaults(pol).items()])
    out += ["",
            "/// The variable that forces the rule an allowance the build does not state follows.",
            f"pub const POLICY_DOMAINS_ENV: &str = {rust_word(POLICY_DOMAINS_ENV)};"]
    return "\n".join(out) + "\n"


# Draws per ABI of the vectors' random part. They are seeded by a fixed word, so the file is
# the same on every machine and `--check` can hold it.
STATEMENT_VECTOR_RANDOM = 8
STATEMENT_VECTOR_SEED = "wz-conformance-statement-vectors"


def vector_draws(seed: str):
    """An endless stream of 64-bit draws: SHA-256 of the seed and a counter. It does not use
    `random`, whose stream a new Python version is free to change, which would make a
    regenerated file differ for no change of the declaration."""
    counter = 0
    while True:
        yield int.from_bytes(hashlib.sha256(f"{seed}:{counter}".encode()).digest()[:8], "big")
        counter += 1


def statement_vectors(decl: dict) -> list[dict]:
    """Builds and the digest `env_statement` gives each, for the two writers of a statement's
    digest to agree on across the declaration's whole domain, not on one fixture (decision C15).
    Each vector names an ABI, the cargo features on, and the `WZ_LIMIT_*` and `WZ_POLICY_*` the
    environment states.
    - Per ABI: nothing stated; every name of the ABI on; every name of every ABI on (the other
      ABIs' names count for nothing); every limit and policy stated at its default (equal to
      nothing stated); each capability and layout switch on alone.
    - Each limit one above its default (one below, for a parameter at the top of its range), and
      one bound at the largest value read. Each policy at each value other than its default,
      and a policy that turns on what a capability carries at each value that runs that code.
      Reading these does not depend on the ABI, so the ABIs take turns, among those whose build
      does not already run the value with nothing stated; a policy that turns on
      what a capability carries (`capability`) takes the turns of the ABIs that have it, in a
      build with that capability on, and the same value without it is a refused vector.
    - Seeded random builds: each name, limit and policy stated with probability one half. A
      parameter is drawn inside its declared range, as a build that states one outside it does
      not compile; a bound, which has no range, from 32 bits; a carried policy from its values
      when the draw turned its capability on and as its first value otherwise, as a build
      without the code allows no other.
    """
    out: list[dict] = []

    def add(case: str, abi: str, features: list[str], env: dict[str, str]) -> None:
        digest = env_statement(decl, abi, features, env, {})["digest"]
        out.append({"case": case, "abi": abi, "features": features, "env": env, "digest": digest})

    def refuse(case: str, abi: str, features: list[str], env: dict[str, str], words: str) -> None:
        """A build the declaration refuses: it has no digest, and both readers refuse it. The
        refusal is the one `words` names, so a vector refused for another reason is not taken
        for it."""
        try:
            env_statement(decl, abi, features, env, {})
        except ValueError as exc:
            if words not in str(exc):
                raise PresetError(f"{abi} {case}: refused for another reason: {exc}") from exc
            out.append({"case": case, "abi": abi, "features": features, "env": env,
                        "refused": True})
            return
        raise PresetError(f"{abi} {case}: the build is stated where it should be refused")

    def names(abi: str) -> list[str]:
        return arm_switches(decl, abi) + [cid for cid in decl["order"]
                                          if abi in decl["caps"][cid]["abis"]]

    every = sorted({name for abi in ABIS for name in names(abi)})
    for abi in ABIS:
        # The value each limit and policy has in this build when nothing is stated
        # (`built_limit_values`, `unstated_policy_value`): a policy's is its engine's, else its
        # original's own, else its default.
        unstated = built_limit_values(decl["limits"], {}, pico=abi == "pico")
        defaults = {**{lim["kconfig"]: str(unstated[lim["id"]]) for lim in decl["limits"]},
                    **{pol["kconfig"]: unstated_policy_value(pol, abi, [], {})
                       for pol in decl["policies"]}}
        add("nothing stated", abi, [], {})
        add("every name of the ABI on", abi, names(abi), {})
        add("every name of every ABI on", abi, every, {})
        add("every limit and policy stated at its default", abi, [], defaults)
        for name in names(abi):
            add(f"{name} alone", abi, [name], {})
    # The platform, read from the crates' features by the same rule on both sides
    # (`statement_platform`): the pico crate's platform.
    add("the zephyr platform", "pico", ["os-zephyr"], {})
    # The session core's statement that it was built for a zenoh preset, which the ABI crate's
    # build script reads beside its own features: the zenoh-c ABI, and the pico ABI in a graph
    # that holds both; each limit stated over it keeps what is stated.
    add("a session core built for a zenoh preset", "c", [BASE_ENGINE_FEATURE],
        {ZENOH_LIMITS_STATED_BY: "1"})
    add("a session core built for a zenoh preset, in a graph with the pico ABI", "pico",
        ["os-host"], {ZENOH_LIMITS_STATED_BY: "1"})
    # The session core's statement that it does not serve the pico ABI alone, in a graph that holds
    # another original's: no limit is at its pico preset there. A derived limit with none stated
    # holds what its sources make it hold.
    add("a session core that serves another original's ABI beside the pico one", "pico", ["os-host"],
        {PICO_LIMITS_STATED_BY: "0"})
    by_id = {lim["id"]: lim for lim in decl["limits"]}
    for lim in decl["limits"]:
        if "derived" in lim:
            source = by_id[derivation_sources(lim)[-1]]
            add(f"{source['id']} stated at its most, under {lim['id']} unstated", "pico", ["os-host"],
                {source["kconfig"]: str(source["range"][1])})
    for lid, zenoh_value in zenoh_build_defaults(decl["limits"]).items():
        add(f"{lid} stated under zenoh's in a zenoh preset's build", "c", [],
            {ZENOH_LIMITS_STATED_BY: "1", by_id[lid]["kconfig"]: str(zenoh_value - 1)})
    refuse("a session core's statement in no word of it", "c", [], {ZENOH_LIMITS_STATED_BY: "2"},
           "neither `0` nor `1`")
    refuse("a session core's statement of whom it serves in no word of it", "pico", [],
           {PICO_LIMITS_STATED_BY: "2"}, "neither `0` nor `1`")
    for i, lim in enumerate(decl["limits"]):
        if lim["kind"] == "parameter" and lim["default"] == lim["range"][1]:
            add(f"{lim['id']} one below its default", ABIS[i % len(ABIS)], [],
                {lim["kconfig"]: str(lim["default"] - 1)})
            continue
        add(f"{lim['id']} one above its default", ABIS[i % len(ABIS)], [],
            {lim["kconfig"]: str(lim["default"] + 1)})
    first = next(lim for lim in decl["limits"] if lim["kind"] == "bound")
    add(f"{first['id']} at the largest value read", "pico", [], {first["kconfig"]: str((1 << 64) - 1)})
    turn = 0
    for pol in decl["policies"]:
        cid = pol.get("capability")
        for value in policy_values(pol):
            # A value that runs a capability's code is read with the capability and refused
            # without it whatever the default; the first value of a carried policy runs none.
            runs_code = cid is not None and value != policy_values(pol)[0]
            if value == pol["default"] and not runs_code:
                continue
            features = [] if cid is None else [cid]
            # Read on an ABI where stating the value moves the build: one that already runs it
            # unstated (its original's own value, or the capability's where nothing selects a
            # policy after the build) states the build `nothing stated` or `{cid} alone` has.
            # Where every ABI with the capability runs the value with nothing stated, the
            # vector states the build of the capability alone, its twin by that rule.
            reaching = [abi for abi in ABIS if cid is None or abi in decl["caps"][cid]["abis"]]
            abis = [abi for abi in reaching
                    if unstated_policy_value(pol, abi, features, {}) != value] or reaching
            abi = abis[turn % len(abis)]
            turn += 1
            if cid is None:
                add(f"{pol['id']} {value}", abi, [], {pol["kconfig"]: value})
                continue
            add(f"{pol['id']} {value} with {cid}", abi, [cid], {pol["kconfig"]: value})
            if runs_code:
                refuse(f"{pol['id']} {value} without {cid}", abi, [], {pol["kconfig"]: value},
                       f"turns on what capability {cid} carries")
    draw = vector_draws(STATEMENT_VECTOR_SEED)
    for abi in ABIS:
        for n in range(STATEMENT_VECTOR_RANDOM):
            features = [name for name in names(abi) if next(draw) % 2]
            env: dict[str, str] = {}
            for lim in decl["limits"]:
                if next(draw) % 2:
                    if lim["kind"] == "parameter":
                        least, most = lim["range"]
                        value = least + next(draw) % (most - least + 1)
                    else:
                        value = next(draw) % (1 << 32)
                    env[lim["kconfig"]] = str(value)
            for pol in decl["policies"]:
                if next(draw) % 2:
                    values = policy_values(pol)
                    cid = pol.get("capability")
                    if cid is not None and cid not in features:
                        values = values[:1]
                    env[pol["kconfig"]] = values[next(draw) % len(values)]
            add(f"random {n}", abi, features, env)
    return out


def emit_statement_vectors(decl: dict) -> str:
    """`statement_vectors` as the JSON the build script's test reads from `--emit`: one vector a
    line, so a difference reads as the lines it moves."""
    head = {
        "generated": "Printed from deploy/wz-config.toml by scripts/lib/wz_config.py --emit "
                     "statement-vectors, for the test that runs it; written into no file.",
        "about": "Builds of the C ABI crates and the conformance digest wz_config.py states for "
                 "each, from the configuration each was built with. wz-conformance-build's test "
                 "computes each from the same features and environment and must give the same.",
    }
    lines = ["{"]
    for key, value in head.items():
        lines.append(f"  {json.dumps(key)}: {json.dumps(value, ensure_ascii=True)},")
    lines.append('  "vectors": [')
    vectors = [json.dumps(v, sort_keys=True, separators=(", ", ": "), ensure_ascii=True)
               for v in statement_vectors(decl)]
    lines += [f"    {v}," for v in vectors[:-1]] + [f"    {vectors[-1]}"]
    lines += ["  ]", "}"]
    return "\n".join(lines) + "\n"


def emit_rust_feature_bits(decl: dict) -> str:
    """The `features` word of a resource snapshot: one bit for each capability that declares an
    `observation_bit`, in bit order. The names the code uses are bound to these in
    `resource_snapshot::feature_bits`, beside the documentation of each."""
    named = sorted(
        ((cap["observation_bit"], cid) for cid, cap in decl["caps"].items() if "observation_bit" in cap)
    )
    out = generated_header("//", "rust-feature-bits") + [
        "",
        "//! The bit each capability has in the `features` word of a resource snapshot, as the",
        "//! declaration assigns it (`observation_bit`). A bit is assigned once and never moved or reused.",
        "",
    ]
    names = [(cid.upper().replace("-", "_"), cid, bit) for bit, cid in named]
    for const, _cid, bit in names:
        out.append(f"pub(super) const {const}: u64 = 1 << {bit};")
    out += ["", f"pub(super) const NAMES: [(u64, &str); {len(names)}] = ["]
    out += [f'    ({const}, "{cid}"),' for const, cid, _bit in names]
    out.append("];")
    # The word of the instruments a crate was built with, written once for every crate. A crate
    # lists no feature by hand: `cfg!` needs a literal, so a list written in each crate drifts from
    # the crate's `[features]` without anything failing, and the generated macro lists the declared
    # capabilities, which a crate's features are named after. A crate with none of a capability's
    # feature reads that bit as off, which is what it is.
    out += [
        "",
        "/// The `features` word of the instruments the CALLING crate was built with: the bit of each",
        "/// capability whose cargo feature is on in that crate (`cfg!` is read where the macro is",
        "/// expanded). The list is the declaration's, so a crate states no list of its own.",
        "#[macro_export]",
        "macro_rules! built_feature_bits {",
        "    () => {{",
        "        // A crate that has no such feature reads it as off; the lint that asks for a feature",
        "        // to be declared is for a typo, and each name here is the declaration's.",
        "        let mut word = 0u64;",
    ]
    for const, cid, _bit in names:
        var = cid.replace("-", "_")
        out += [
            "        #[allow(unexpected_cfgs)]",
            f'        let {var} = cfg!(feature = "{cid}");',
            f"        if {var} {{",
            f"            word |= $crate::resource_snapshot::feature_bits::{const};",
            "        }",
        ]
    out += ["        word", "    }};", "}"]
    return "\n".join(out) + "\n"


def policy_kconfig(pol: dict, requires: str | None = None, carrier: str | None = None,
                   brought: tuple[str, ...] = ()) -> list[str]:
    """One policy as Kconfig, followed by a blank line. A bool policy is a `bool` symbol and a
    choice a Kconfig `choice` with one option per value, each defaulting to the value of the
    original the Kconfig is the default build of (`kconfig_original`), as every capability's
    default is. Each help ends with what upstream does. With `requires` the symbol (the choice,
    for a choice) `depends on` it, so a profile that does not run the policy's code has no symbol
    to set. A bool that turns on what a capability carries also `depends on` that capability's
    symbol (`carrier`). Where the original's own value is `on` it defaults to `y` wherever the
    symbol is there, as a build that carries the code runs it; otherwise it defaults to `y` where
    no stage after the build selects a policy (`POLICY_RUN_TIME_SELECTION`): there the
    configuration that selects the capability is the one decision, and elsewhere a document or a
    door turns the behaviour on. Before that, it defaults to `y` wherever a capability that
    brings it (`brought`, their symbols) is on: that capability states the switch of zenoh-pico
    that turns the behaviour on in every session."""
    help_text = pol["help"].strip().splitlines() + wrap_prose(
        f"Upstream: {pol['upstream'].strip()}", 78)
    depends = [f"\tdepends on {requires}"] if requires else []
    if carrier is not None:
        depends.append(f"\tdepends on {carrier}")
    if pol["kind"] == "bool":
        own = original_policy_default(pol, kconfig_original())
        if carrier is not None and own != "on":
            default = [f"\tdefault y if {symbol}" for symbol in brought]
            default.append(f"\tdefault y if !{POLICY_RUN_TIME_SELECTION}")
        else:
            default = [f"\tdefault {'y' if own == 'on' else 'n'}"]
        out = [f"config {pol['kconfig']}", f'\tbool "{pol["id"]}"', *default] + depends + ["\thelp"]
        return out + help_lines("\n".join(help_text)) + [""]
    default = f"{pol['kconfig']}_{snake(original_policy_default(pol, kconfig_original())).upper()}"
    out = [f"choice {pol['kconfig']}", f'\tprompt "{pol["id"]}"', f"\tdefault {default}"] + depends + ["\thelp"]
    out += help_lines("\n".join(help_text))
    for value in pol["choices"]:
        out += ["", f"config {pol['kconfig']}_{snake(value).upper()}", f'\tbool "{value}"']
    return out + ["", "endchoice", ""]


def policy_domain_kconfig(pol: dict, carrier: str | None = None) -> list[str]:
    """One bool per value of `pol`, each `default y` and followed by a blank line: turning one off
    leaves the value out of the domain a stage after the build may select from
    (`WZ_POLICY_<NAME>_ALLOWS_<VALUE>`). A value's prompt shows only while the value is not the
    policy's chosen default, so the default is always allowed: the strict merge refuses an
    assignment the symbol does not take, as it refuses any other. Of a policy that turns on what a
    capability carries, every value but the first `depends on` the capability's symbol
    (`carrier`): a build without the code allows the value that runs none of it alone. Of a policy only the build
    decides (`BUILD_BINDING`), each allowance defaults to whether its value is the chosen one, as
    `policy_domain` keeps that policy's default alone: nothing after the build selects another. Where
    such a policy is carried and its carrier is off, no value of a choice is chosen (the choice
    depends on the carrier), so the codeless value's allowance defaults on there too: the domain of a
    build without the code is that value alone, never empty. The allowance of `package` defaults to
    whether it is the chosen value in every policy: a configuration that links a package asks for it."""
    out: list[str] = []
    codeless = policy_values(pol)[0]
    build_only = pol.get("binding") == BUILD_BINDING
    for value in policy_values(pol):
        if pol["kind"] == "bool":
            chosen = f"!{pol['kconfig']}" if value == "off" else pol["kconfig"]
        else:
            chosen = f"{pol['kconfig']}_{snake(value).upper()}"
        other = chosen[1:] if chosen.startswith("!") else f"!{chosen}"
        depends = [f"\tdepends on {carrier}"] if carrier is not None and value != codeless else []
        if value == PACKAGE_VALUE:
            default = f"\tdefault y if {chosen}"
            told = [f"\t  Whether a session may take `{value}`: the answer of the package's crate the build",
                    f"\t  links ({PACKAGE_SLOT_SYMBOL}, the item {pol[PACKAGE_ITEM_KEY]}). Off unless this is set here: a",
                    "\t  build that allows it and links no crate that states the item does not compile."]
        elif build_only:
            default = f"\tdefault y if {chosen}"
            if carrier is not None and value == codeless:
                default += f" || !{carrier}"
            told = [f"\t  Whether `{value}` is allowed beside the chosen value. Nothing after the build",
                    "\t  selects this policy, so only the chosen value is allowed unless this is set here."]
        else:
            default = "\tdefault y"
            told = [f"\t  Whether `{value}` stays selectable after the build; the chosen default always does.",
                    "\t  A target with no operating system, or a build where nothing selects a policy after it,",
                    "\t  keeps only the default unless this is set here."]
        out += [f"config {policy_allows_symbol(pol, value)}",
                f'\tbool "{pol["id"]} allows {value}" if {other}',
                default] + depends + ["\thelp"] + told + [""]
    return out


def emit_kconfig_policies(decl: dict) -> str:
    """Every policy of the declaration, for the host tree, each followed by its domain."""
    out = generated_header("#", "kconfig-policies") + [
        "",
        'menu "wz policies"',
        "",
        'comment "Each policy is behaviour beyond upstream; the default of every one is zenoh-pico\'s own."',
        "",
    ]
    if any("capability" in pol for pol in decl["policies"]):
        out += policy_selection_kconfig(decl)
    for pol in decl["policies"]:
        carrier = policy_carrier_symbol(decl, pol)
        brought = tuple(decl["caps"][cid]["kconfig"] for cid in pol.get("brought_by", ()))
        out += policy_kconfig(pol, carrier=carrier, brought=brought) + policy_domain_kconfig(pol, carrier)
    out.append("endmenu")
    return "\n".join(out) + "\n"


def policy_carrier_symbol(decl: dict, pol: dict) -> str | None:
    """The Kconfig symbol of the capability whose code `pol` turns on, or None."""
    cid = pol.get("capability")
    return decl["caps"][cid]["kconfig"] if cid is not None else None


def policy_selection_kconfig(decl: dict) -> list[str]:
    """`POLICY_RUN_TIME_SELECTION`, followed by a blank line: whether the configuration has a
    capability through which a stage after the build selects a policy (`POLICY_SELECTION_CAPS`)."""
    doors = [decl["caps"][cid]["kconfig"] for cid in POLICY_SELECTION_CAPS if cid in decl["caps"]]
    return [f"config {POLICY_RUN_TIME_SELECTION}",
            f"\tdef_bool {' || '.join(doors) or 'n'}",
            "\thelp",
            "\t  Whether a stage after the build selects a policy (a document, a config door). A",
            "\t  policy that turns on what a capability carries defaults to on where none does, so",
            "\t  the configuration that selects the capability selects its behaviour; elsewhere it",
            "\t  defaults to its declared default until a stage turns it on.",
            ""]


def image_policy_rows(decl: dict, image: str) -> list[tuple[dict, str | None]]:
    """The policies `image` reads, in the declaration's order, each with the expression that holds
    it to the profiles that run its code (`[[policy_image]]`)."""
    rows = {r["policy"]: r.get("requires") for r in decl.get("policy_images", []) if r["image"] == image}
    return [(pol, rows[pol["id"]]) for pol in decl.get("policies", []) if pol["id"] in rows]


def emit_image_policies(decl: dict, image: str) -> str:
    """The policies of `image` as Kconfig: only those its build reads (`[[policy_image]]`), each
    depending on what holds it to the profiles that run its code."""
    out = generated_header("#", f"image-policies:{image}") + [
        "",
        'menu "wz policies"',
        "",
        'comment "Each policy is behaviour beyond upstream; the default of every one is zenoh-pico\'s own."',
        'comment "Only the policies this image\'s code reads are here."',
        "",
    ]
    for pol, requires in image_policy_rows(decl, image):
        out += policy_kconfig(pol, requires)
    out.append("endmenu")
    return "\n".join(out) + "\n"


#: Stands in for a space inside a code span while the text is wrapped, so that the span is one
#: word to `textwrap`; a private-use character, which no declaration writes.
_SPAN_SPACE = chr(0xE000)


def wrap_prose(text: str, width: int, initial_indent: str = "",
               subsequent_indent: str = "") -> list[str]:
    """`text` wrapped to `width`, broken only at the spaces between words: never inside a
    backtick code span, never after a hyphen, never inside a word longer than the line, which
    overflows instead. A span quotes something exactly -- a path, an identifier, a needle a
    citation gate looks for whole -- and a line break inside it makes it another string."""
    if _SPAN_SPACE in text:
        raise ValueError(f"wrap_prose: the text already carries U+E000: {text[:60]!r}")
    parts = text.split("`")
    closed = len(parts) % 2 == 1
    held = "`".join(
        p.replace(" ", _SPAN_SPACE) if i % 2 and (closed or i < len(parts) - 1) else p
        for i, p in enumerate(parts))
    lines = textwrap.wrap(held, width=width, initial_indent=initial_indent,
                          subsequent_indent=subsequent_indent,
                          break_on_hyphens=False, break_long_words=False)
    return [line.replace(_SPAN_SPACE, " ") for line in lines]


def rust_doc(text: str, indent: str) -> list[str]:
    return wrap_prose(text, 92, f"{indent}/// ", f"{indent}/// ")


def emit_rust_policies(decl: dict) -> str:
    """The module `policy.rs` includes: one enum per choice policy, and `SessionPolicy`, the
    snapshot of every policy's value a creator hands a machine. Each field is the policy's value
    bound inside the build's domain, read through an accessor and set through a `select_*` that
    refuses a value outside it; `SessionPolicy::defaults` is what the build's environment
    (`WZ_POLICY_<NAME>`) states, or the declared default when it states nothing. `POLICIES` holds
    the row a reader that names a policy by its id dispatches on, and `PROFILES` the declared
    profiles (`[[profile]]`). Laid out so rustfmt leaves it alone: every call fits on a line, a
    struct literal is one line only when rustfmt would make it one, and a signature is one line
    only when it fits the width."""
    pols = decl["policies"]
    choices = [p for p in pols if p["kind"] == "choice"]
    bools = [p for p in pols if p["kind"] == "bool"]
    out = generated_header("//", "rust-policies") + [
        "",
        "//! The policies of a build as the code reads them: each is a field of [`SessionPolicy`], the",
        "//! snapshot a creator hands each machine. Its build defaults ([`SessionPolicy::defaults`]) are",
        "//! the values the build's environment states as `WZ_POLICY_<NAME>`, or the declared default,",
        "//! zenoh-pico's own value, where it states none, and a test names another value with the",
        "//! field's `select_*`.",
        "//!",
        "//! A reader that names a policy by its id, as the open-stage document does, dispatches on the",
        "//! policy's row of [`POLICIES`]; [`PROFILES`] holds the named sets of policy values a document",
        "//! starts from: those the declaration states (`[[profile]]`), the profile of each original the",
        "//! build can behave as, and those the build declares (`crate::profile_table`).",
    ]
    if pols:
        out += [
            "//!",
            "//! Each policy's value type, an `Off` and `On` enum of its own for a bool policy, implements",
            "//! [`PolicyValue`]: the domain the build allows (`WZ_POLICY_<NAME>_ALLOWS_<VALUE>`, an unset name",
            "//! taking the rule of `DEFAULTS_ONLY`), the build's default, which the domain must hold, and",
            "//! where the policy is bound. A field of [`SessionPolicy`] holds no byte for a policy whose domain",
            "//! is one value.",
        ]
    out.append("")
    build_only = any(p["binding"] == BUILD_BINDING for p in pols)
    helpers = ((["build_policy_defaults_only"] if build_only else [])
               + (["policy_bool"] if bools else []) + (["policy_choice"] if choices else [])
               + (["policy_defaults_only"] if pols else []))
    if len(helpers) == 1:
        out += [f"use super::{helpers[0]};", ""]
    elif helpers:
        out += ["use super::{" + ", ".join(helpers) + "};", ""]
    profiles = decl.get("profiles", [])
    # The type `POLICIES` holds is named whether or not a policy is declared, and `Statement` only
    # where a profile states a value. A group of its own, so rustfmt keeps it after the `super`
    # import as written.
    if pols:
        out += ["use crate::policy_binding::{",
                "    default_is_allowed, field_held, Binding, Bound, Domain, FieldAt, HeldAt, Mutability,",
                "    OutsideDomain, PolicyEntry, PolicyField, PolicyValue, Scope, Wire,",
                "};"]
    else:
        out.append("use crate::policy_binding::PolicyEntry;")
    # The profile of each original states every policy a document may state, as a profile of the
    # declaration does.
    if any(prof["policies"] for prof in profiles) or any(p["binding"] != BUILD_BINDING for p in pols):
        out += ["use crate::policy_document::{PolicySet, Profile, Statement};"]
    else:
        out += ["use crate::policy_document::{PolicySet, Profile};"]
    out += ["use crate::profile_table::{",
            "    departure, held_count, joined, OriginalProfile, OwnValue, BUILD_PROFILES,",
            "};", ""]
    if pols:
        # A word the build states and a policy does not take is `None`; the constant assertion
        # refuses the build, and the value it would have had is never read.
        out += [f"/// What `{POLICY_DOMAINS_ENV}` states: whether an allowance the build does not state keeps",
                "/// only the build default, else whether the target has no operating system or nothing in",
                f"/// the build selects a policy after it (no `{POLICY_SELECTION_FEATURE}`); `None` for a word",
                "/// that is neither `full` nor `defaults`.",
                f'const STATED_DOMAINS: Option<bool> = policy_defaults_only(option_env!("{POLICY_DOMAINS_ENV}"));',
                "",
                "/// Whether an allowance the build does not state keeps only the build default.",
                "const DEFAULTS_ONLY: bool = match STATED_DOMAINS {",
                "    Some(defaults_only) => defaults_only,",
                "    None => false,",
                "};",
                ""]
        if build_only:
            out += ["/// [`DEFAULTS_ONLY`] of a policy only the build decides, which nothing after the build",
                    f"/// selects: the build default alone, unless `{POLICY_DOMAINS_ENV}` states `full`.",
                    "const BUILD_DEFAULTS_ONLY: bool = "
                    f'build_policy_defaults_only(option_env!("{POLICY_DOMAINS_ENV}"));',
                    ""]
        out += rust_refusal("STATED_DOMAINS.is_some()",
                            f"{POLICY_DOMAINS_ENV} is neither `full` nor `defaults`") + [""]
    for pol in choices:
        name = camel(pol["id"])
        values = pol["choices"]
        out += rust_doc(f"`{pol['id']}`: {pol['help'].strip()}".replace("\n", " "), "")
        out += rust_doc(f"Upstream: {pol['upstream'].strip()}", "")
        codes = pol.get("wire_codes")
        out += ["#[derive(Clone, Copy, Debug, PartialEq, Eq)]"]
        if codes is not None:
            out.append("#[repr(u8)]")
        out.append(f"pub enum {name} {{")
        for value in values:
            code = "" if codes is None else f" = {codes[value]}"
            out += [f"    /// `{value}`.", f"    {camel(value)}{code},"]
        out += ["}", "", f"impl {name} {{"]
        out += ["    /// The value as the declaration, the Kconfig and the environment spell it.",
                "    pub const fn id(self) -> &'static str {", "        match self {"]
        out += [f'            Self::{camel(v)} => "{v}",' for v in values]
        out += ["        }", "    }", ""]
        if codes is not None:
            out += ["    /// The value's place among the values (`PolicyValue::ALL`), the bit a domain keeps",
                    "    /// for it: apart from the discriminant, which is the value's code on the wire.",
                    "    pub const fn position(self) -> usize {", "        match self {"]
            out += [f"            Self::{camel(v)} => {i}," for i, v in enumerate(values)]
            out += ["        }", "    }", ""]
        out += rust_static_array(f"const CHOICES: [&str; {len(values)}] =",
                                 [f'"{v}"' for v in values], "    ")
        out += rust_static_array(f"const ALL: [Self; {len(values)}] =",
                                 [f"Self::{camel(v)}" for v in values], "    ")
        out += ["",
                "    const fn stated() -> Option<Self> {",
                f'        let stated = option_env!("{pol["kconfig"]}");']
        out += rust_tail_call("policy_choice",
                              ["stated", "&Self::CHOICES", "&Self::ALL", f"Self::{camel(pol['default'])}"],
                              "        ")
        out += ["    }", "}", "",
                f"impl Default for {name} {{", BUILD_DEFAULT_DOC, "    fn default() -> Self {",
                "        Self::DEFAULT", "    }", "}", ""]
    out += original_rust(pols)
    out += ["/// The value of every policy, as one snapshot: what a creator resolved and handed the machines of"]
    if pols:
        out += ["/// its scope. A machine reads a policy only through the accessor of its field, never from the",
                "/// build. Each value lies inside the build's domain of its policy ([`PolicyValue::DOMAIN`]), and a",
                "/// policy whose domain is one value reads as that value whatever was selected ([`Bound::get`])."]
    else:
        out.append("/// its scope. This build declares no policy.")
    out += ["#[derive(Clone, Copy, Debug, PartialEq, Eq)]", "#[non_exhaustive]"]
    if pols:
        out.append("pub struct SessionPolicy {")
        for pol in pols:
            out += rust_doc(f"`{pol['id']}`. Upstream: {pol['upstream'].strip()}", "    ")
            out.append(f"    {snake(pol['id'])}: {camel(pol['id'])}Bound,")
        out.append("}")
    else:
        out.append("pub struct SessionPolicy {}")
    out += ["", "impl SessionPolicy {",
            "    /// The build defaults: each policy's value as the build's environment states it",
            "    /// (`WZ_POLICY_<NAME>`), else its declared default.",
            "    pub const fn from_build() -> Self {"]
    inits = [f"{snake(p['id'])}: Bound::build_default()" for p in pols]
    if len(", ".join(inits)) <= RUST_STRUCT_LIT_WIDTH:
        out.append(f"        Self {{ {', '.join(inits)} }}" if inits else "        Self {}")
    else:
        out += ["        Self {"] + [f"            {init}," for init in inits] + ["        }"]
    out += ["    }", "",
            "    /// The build defaults ([`Self::from_build`]): the snapshot a creator starts from. A machine",
            "    /// does not call it; it reads the snapshot its creator handed it.",
            "    pub const fn defaults() -> Self {",
            "        Self::from_build()",
            "    }"]
    out += session_of_original_rust(pols)
    for pol in pols:
        out += policy_accessors_rust(pol)
    out += ["}", "", "impl Default for SessionPolicy {", "    fn default() -> Self {",
            "        Self::from_build()", "    }", "}"]
    for pol in pols:
        out += [""] + policy_value_rust(pol)
    out += [""] + policy_table_rust(pols) + statable_names_rust(pols) + profiles_rust(pols, profiles)
    return "\n".join(out) + "\n"


def original_rust(pols: list[dict]) -> list[str]:
    """`Original`, the originals an ABI stands in for (`BASE_ABI`); `ORIGINAL_DEFAULTS`, each
    policy's value in an original's own build where it is not its declared default
    (`ORIGINAL_DEFAULT_KEY`); and `original_default`, which reads it; followed by a blank line."""
    out = ["/// An upstream implementation an ABI stands in for: the sessions that ABI opens start from",
           "/// that implementation's own behaviour ([`SessionPolicy::of_original`]).",
           "#[derive(Clone, Copy, Debug, PartialEq, Eq)]", "pub enum Original {"]
    for original in BASE_ABI:
        out += [f"    /// `{original}`.", f"    {camel(original)},"]
    out += ["}", "", "impl Original {", "    /// The original as the declaration names it.",
            "    pub const fn id(self) -> &'static str {", "        match self {"]
    out += [f"            Self::{camel(original)} => {rust_word(original)}," for original in BASE_ABI]
    out += ["        }", "    }", "}", ""]
    out += served_alone_rust(pols)
    out += ["/// Each policy whose value in an original's own build is not its declared default: the",
            "/// policy, the original and that value."]
    rows = [[rust_word(pol["id"]), f"Original::{camel(original)}", rust_word(value)]
            for pol in pols for original, value in own_defaults(pol).items()]
    out += rust_const_rows("pub const ORIGINAL_DEFAULTS: &[(&str, Original, &str)] =", rows)
    out += ["",
            "/// The value `original`'s own build gives the policy named `policy` where it is not the",
            "/// policy's declared default; `None` where it is, or where no policy is so named.",
            "pub fn original_default(policy: &str, original: Original) -> Option<&'static str> {",
            "    ORIGINAL_DEFAULTS",
            "        .iter()",
            "        .find(|(id, of, _)| *id == policy && *of == original)",
            "        .map(|(_, _, value)| *value)",
            "}", ""]
    return out


def served_alone_rust(pols: list[dict]) -> list[str]:
    """`SERVED_ALONE`, the original whose ABI the build serves alone (its `original_feature` the only
    one on), at whose own value a policy only the build decides is built (`builds_at_own`),
    followed by a blank line; nothing where no policy is so built."""
    if not any(builds_at_own(pol) for pol in pols):
        return []
    out = ["/// The original whose ABI the build serves alone, its `original-*` feature the only one on: a",
           "/// policy only the build decides is built at that original's own value there.",
           "const SERVED_ALONE: Option<Original> = match ("]
    out += [f"    cfg!(feature = {rust_word(original_feature(original))})," for original in BASE_ABI]
    out.append(") {")
    for original in BASE_ABI:
        alone = ", ".join("true" if other == original else "false" for other in BASE_ABI)
        out.append(f"    ({alone}) => Some(Original::{camel(original)}),")
    return out + ["    _ => None,", "};", ""]


def rust_const_rows(head: str, rows: list[list[str]]) -> list[str]:
    """`<head> &[<rows>];`, a slice of tuples, as rustfmt lays it out: on one line when it fits; else
    the slice alone on the next line when its rows fit rustfmt's array width; else one row a line
    (`rust_tuple_rows`), a single row's tuple opened on the line of the slice."""
    inner = ", ".join(f"({', '.join(row)})" for row in rows)
    one = f"{head} &[{inner}];"
    if len(inner) <= RUST_ARRAY_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    if len(inner) <= RUST_ARRAY_WIDTH and len(f"    &[{inner}];") <= RUST_MAX_WIDTH:
        return [head, f"    &[{inner}];"]
    if len(rows) == 1:
        # One row past a line: rustfmt opens the tuple where the slice opens.
        opened, *elements, _ = (line[4:] for line in rust_tuple_rows(rows))
        return [f"{head} &[{opened}"] + elements + [")];"]
    return [f"{head} &["] + rust_tuple_rows(rows) + ["];"]


def builds_at_own(pol: dict) -> bool:
    """Whether a build that serves one original's ABI alone builds `pol` at that original's own
    value where it states nothing of it: a policy only the build decides (`binding = "build"`), which
    a build runs at one value, that some original gives a value of its own (`own_defaults`)."""
    return pol.get("binding") == BUILD_BINDING and bool(own_defaults(pol))


def unstated_build_default(pol: dict, env: dict[str, str], carried: bool,
                           originals: tuple[str, ...]) -> str:
    """The default of `pol` in a build whose environment `env` states no value of it: the own value
    of the original whose ABI the build serves alone (`originals` is that one), where `pol` is one
    such a build is built at (`builds_at_own`), the build carries it and its environment states
    nothing of that value's allowance, as the domain keeps it (`Domain::keeping`); else
    `built_default`. The generated `unstated` reads it so in the build."""
    if builds_at_own(pol) and carried and len(originals) == 1:
        own = own_defaults(pol).get(originals[0])
        if own is not None and policy_allows_symbol(pol, own) not in env:
            return own
    return built_default(pol, carried)


def built_default(pol: dict, carried: bool) -> str:
    """The value a build runs `pol` at where nothing states one: its `default`, except a policy
    that turns on what a capability carries in a build without the capability (`not carried`),
    which folds to its first value, the one that runs none of that code. There the policy has no
    behaviour, so its domain is that value alone and a default outside it is no fault of the
    build (owner, 2026-12-15); the generated `stated` of a bool policy reads it so."""
    if "capability" in pol and not carried:
        return policy_values(pol)[0]
    return pol["default"]


def own_defaults(pol: dict) -> dict[str, str]:
    """The originals whose own build gives `pol` a value other than its declared default, and that
    value (`ORIGINAL_DEFAULT_KEY`), in the order of `BASE_ABI`."""
    own = pol.get(ORIGINAL_DEFAULT_KEY) or {}
    return {original: own[original] for original in BASE_ABI
            if own.get(original, pol["default"]) != pol["default"]}


def rust_of_original_init(field: str, name: str) -> list[str]:
    """`<field>: Bound::inside(<name>::of_original(original)),`, a field of the struct literal
    `SessionPolicy::of_original` returns, as rustfmt lays it out: on one line when the call's
    argument fits the call width and the line fits; else the inner call's argument alone on the
    next line when that call's head fits the call width and its line leaves room for the two
    closing parentheses; else the argument alone on the next line. A field none of those holds
    is refused: rustfmt would then move the value after the `:` or nest the call again, which
    this generator does not lay out."""
    indent = "            "
    arg = f"{name}::of_original(original)"
    one = f"{indent}{field}: Bound::inside({arg}),"
    if len(arg) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    callee = f"{name}::of_original("
    head = f"{indent}{field}: Bound::inside({callee}"
    if len(callee) <= RUST_FN_CALL_WIDTH and len(head) + len("))") <= RUST_MAX_WIDTH:
        return [head, f"{indent}    original,", f"{indent})),"]
    opened, alone = f"{indent}{field}: Bound::inside(", f"{indent}    {arg},"
    if len(opened) <= RUST_MAX_WIDTH and len(alone) <= RUST_MAX_WIDTH:
        return [opened, alone, f"{indent}),"]
    raise ValueError(f"`{field}` is wider than the layouts of SessionPolicy::of_original")


def _refuses_of_original_init(field: str, name: str) -> bool:
    """Whether `rust_of_original_init` refuses `field` (the selftest's probe of the refusal)."""
    try:
        rust_of_original_init(field, name)
    except ValueError:
        return True
    return False


def session_of_original_rust(pols: list[dict]) -> list[str]:
    """`SessionPolicy::of_original`: the snapshot an ABI that stands in for an original opens its
    sessions from; preceded by a blank line."""
    out = ["",
           "    /// The snapshot an ABI that stands in for `original` opens its sessions from: each policy",
           "    /// at that original's own value where it has one the build's domain holds and the build's",
           "    /// environment states none (the policy's `of_original`), else the build default.",
           "    pub const fn of_original(original: Original) -> Self {"]
    owned = [pol for pol in pols if own_defaults(pol)]
    if not owned:
        out += ["        let _ = original;", "        Self::from_build()", "    }"]
    else:
        inits = [line for pol in owned
                 for line in rust_of_original_init(snake(pol["id"]), camel(pol["id"]))]
        out += ["        Self {"] + inits + ["            ..Self::from_build()", "        }", "    }"]
    return out + session_original_values_rust(owned)


def session_original_values_rust(owned: list[dict]) -> list[str]:
    """`SessionPolicy::select_original_values`, a test's walk of the policies `owned` (each one an
    original's own build gives a value of its own, the fields `SessionPolicy::of_original` reads
    an original's value of), selecting each at the value its pick gives it; preceded by a blank
    line. Generated from the rows `of_original` is, so a row that gains an original's value is
    walked with no list of a test's to extend."""
    out = ["",
           "    /// Selects each policy an original's own build gives a value of its own (`ORIGINAL_DEFAULTS`),",
           "    /// the policies [`Self::of_original`] opens at that value, at the value `pick` gives it: a",
           "    /// test's road to the snapshot of an original other than `of_original`'s, over the same",
           "    /// rows of the declaration. `Err` names the first policy whose value the build's domain",
           "    /// does not hold.",
           "    #[cfg(test)]",
           "    pub(crate) fn select_original_values(",
           "        &mut self,",
           "        pick: &mut impl super::OriginalPick,",
           "    ) -> Result<(), &'static str> {"]
    if not owned:
        out.append("        let _ = pick;")
    for pol in owned:
        out += rust_original_value_select(snake(pol["id"]), camel(pol["id"]))
    return out + ["        Ok(())", "    }"]


def rust_original_value_select(field: str, name: str) -> list[str]:
    """`pick.select(self, Self::select_<field>, <name>::STATED)?;`, a step of
    `SessionPolicy::select_original_values`, as rustfmt lays it out: on one line when its
    arguments fit the call width and the line fits; else each argument on a line of its own."""
    indent = "        "
    args = ["self", f"Self::select_{field}", f"{name}::STATED"]
    one = f"{indent}pick.select({', '.join(args)})?;"
    if len(", ".join(args)) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"{indent}pick.select("] + [f"{indent}    {arg}," for arg in args] + [f"{indent})?;"]


def policy_of_original_rust(pol: dict) -> list[str]:
    """The `of_original` of a policy an original's own build gives another value than its
    declared default: that value where the build's domain holds it and the build's environment
    states none, else the build default; followed by a blank line. Nothing for another policy."""
    own = own_defaults(pol)
    if not own:
        return []
    name, index = camel(pol["id"]), rust_value_index(pol)
    held = f"own {index}" if index.startswith("as ") else f"own{index}"
    out = [f"impl {name} {{",
           f"    /// Whether the build's environment states `{pol['id']}` (`{pol['kconfig']}`), which",
           "    /// then holds over every original's own value.",
           f"    pub const STATED: bool = option_env!({rust_word(pol['kconfig'])}).is_some();",
           "",
           "    /// The value a session of an ABI that stands in for `original` opens at: what the",
           "    /// build's environment states, else that original's own where the build's domain",
           "    /// holds it, else the build default.",
           "    pub const fn of_original(original: Original) -> Self {",
           "        let own = match original {"]
    out += [f"            Original::{camel(original)} => Self::{camel(value)},"
            for original, value in own.items()]
    if len(own) < len(BASE_ABI):
        out.append("            _ => Self::DEFAULT,")
    out += ["        };",
            f"        if !Self::STATED && Self::DOMAIN.contains_index({held}) {{",
            "            own",
            "        } else {",
            "            Self::DEFAULT",
            "        }",
            "    }",
            ""]
    out += own_allowance_stated_rust(pol, own)
    if builds_at_own(pol):
        out += [""] + unstated_rust(pol, own)
    return out + ["}", ""]


def unstated_rust(pol: dict, own: dict[str, str]) -> list[str]:
    """`unstated` of a policy a build that serves one original alone is built at
    (`builds_at_own`): the value the build runs where its environment states none, that original's
    own where the build carries the policy and states nothing of the value's allowance, so its
    domain is that value alone, else upstream's; as `unstated_build_default` reads it."""
    upstream = pol["default"]
    out = ["    /// The value the build runs where its environment states no value of the policy: the own",
           "    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states",
           "    /// nothing of that value's allowance, as a policy only the build decides is built at one",
           "    /// value; else the declared default.",
           "    const fn unstated() -> Self {",
           "        let Some(original) = SERVED_ALONE else {",
           f"            return Self::{camel(upstream)};",
           "        };",
           "        let own = match original {"]
    out += [f"            Original::{camel(original)} => Self::{camel(value)},"
            for original, value in own.items()]
    if len(own) < len(BASE_ABI):
        out.append(f"            _ => Self::{camel(upstream)},")
    out.append("        };")
    carrier = carrier_feature(pol)
    if carrier is None:
        out.append("        if Self::own_allowance_stated(original) {")
    else:
        out += [f"        let carried = cfg!(feature = {rust_word(carrier)});",
                "        if !carried || Self::own_allowance_stated(original) {"]
    return out + [f"            Self::{camel(upstream)}", "        } else {", "            own",
                  "        }", "    }"]


def own_allowance_stated_rust(pol: dict, own: dict[str, str]) -> list[str]:
    """`own_allowance_stated`: whether the build's environment states the allowance of `original`'s
    own value (`policy_allows_symbol`), which then decides alone whether the domain holds it, so an
    ABI's crate can tell a build that narrowed the domain from one that lost its original's value
    without reading a `WZ_POLICY_*` itself. As rustfmt lays a match arm out: on its line when it
    fits, else its body in a block."""
    out = ["    /// Whether the build's environment states the allowance of `original`'s own value, which",
           "    /// then decides alone whether the domain holds it.",
           "    pub const fn own_allowance_stated(original: Original) -> bool {",
           "        let stated = match original {"]
    for original, value in own.items():
        head = f"            Original::{camel(original)} => "
        body = f"option_env!({rust_word(policy_allows_symbol(pol, value))})"
        if len(f"{head}{body},") <= RUST_MAX_WIDTH:
            out.append(f"{head}{body},")
        else:
            out += [f"{head}{{", f"                {body}", "            }"]
    if len(own) < len(BASE_ABI):
        out.append("            _ => None,")
    return out + ["        };", "        stated.is_some()", "    }"]


def rust_static_array(head: str, items: list[str], indent: str = "") -> list[str]:
    """`<head> [<items>];` at the depth `indent` gives (the top level when it is empty), as rustfmt
    lays it out: on one line when the items fit its array width and the line fits, else one item a
    line."""
    inner = ", ".join(items)
    one = f"{indent}{head} [{inner}];"
    if len(inner) <= RUST_ARRAY_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    # Past the line but within the array width: rustfmt moves the array to a line of its own.
    alone = f"{indent}    [{inner}];"
    if len(inner) <= RUST_ARRAY_WIDTH and len(alone) <= RUST_MAX_WIDTH:
        return [f"{indent}{head}", alone]
    return [f"{indent}{head} ["] + [f"{indent}    {item}," for item in items] + [f"{indent}];"]


def policy_field_rust(pol: dict) -> list[str]:
    """How a reader that names `pol` by its id reaches its field of `SessionPolicy`: the
    `PolicyField` impl of its value type, through the field's `select_*` and its `Bound`;
    preceded by a blank line."""
    name, field = camel(pol["id"]), snake(pol["id"])
    return ["", *carried_cfg(pol), f"impl PolicyField for {name} {{",
            f"    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::{name});", "",
            "    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {",
            f"        policy.select_{field}(value)", "    }", "",
            "    fn held_in(policy: &SessionPolicy) -> Self {",
            f"        policy.{field}.get()", "    }", "}"]


def match_arm_rust(indent: str, pattern: str, body: str) -> list[str]:
    """The arm `<pattern> => <body>,` at the depth `indent` gives, as rustfmt lays it out: on one
    line when it fits, else its body in a block of its own."""
    one = f"{indent}{pattern} => {body},"
    if len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"{indent}{pattern} => {{", f"{indent}    {body}", f"{indent}}}"]


def snapshot_field_rust(pols: list[dict]) -> list[str]:
    """`SnapshotField`, the field of the snapshot each policy of the build selects into, in the
    order of `POLICIES`, and the readers a row reaches its field and its names through: a row
    names its field rather than holding the addresses of its readers, so the table holds no
    address a shared library's loader relocates. A policy the build does not carry has no field
    (`carried_cfg`). Followed by a blank line."""
    out = ["/// The field of [`SessionPolicy`] each policy of the build selects into, in the order of",
           "/// [`POLICIES`]: what a row of the table reaches the field and the policy's names through."]
    if not pols:
        return out + ["#[derive(Clone, Copy, Debug, PartialEq, Eq)]", "pub enum SnapshotField {}", "",
                      "impl SnapshotField {",
                      "    pub(crate) const fn names(self) -> &'static str {", "        match self {}",
                      "    }", "",
                      "    pub(crate) const fn held_at(self) -> HeldAt {",
                      "        match self {}", "    }", "}", ""]
    out += ["#[derive(Clone, Copy, Debug, PartialEq, Eq)]", "pub enum SnapshotField {"]
    for pol in pols:
        out += [f"    {line}" for line in carried_cfg(pol)] + [f"    {camel(pol['id'])},"]
    out += ["}", "", "impl SnapshotField {",
            "    /// The policy's id, then each value's after a NUL.",
            "    pub(crate) const fn names(self) -> &'static str {", "        match self {"]

    def arms(body) -> list[str]:
        lines: list[str] = []
        for pol in pols:
            name = camel(pol["id"])
            lines += [f"            {line}" for line in carried_cfg(pol)]
            lines += match_arm_rust("            ", f"Self::{name}", body(name))
        return lines

    out += arms(lambda name: f"{name}::NAMES")
    out += ["        }", "    }", "",
            "    /// Where the snapshot holds the policy's value: the field's row of `HELD_AT`.",
            "    pub(crate) fn held_at(self) -> HeldAt {",
            "        HELD_AT.get(self as usize).copied().unwrap_or(HeldAt::NONE)",
            "    }", "}", "",
            "/// Where the snapshot holds each policy's value, in the order of [`SnapshotField`]: a row of",
            "/// numbers made when the build is compiled, which the one reader and writer of every policy's",
            "/// field reads. A table, not a match over the fields: the arms of a match are constants the",
            "/// compiler specializes that reader and writer into, a body of code for each policy."]
    head = "static HELD_AT: [HeldAt; POLICY_COUNT] ="
    rows = [(pol, f"field_held!({camel(pol['id'])}, {snake(pol['id'])})") for pol in pols]
    if not any(carried_cfg(pol) for pol in pols):
        return out + rust_static_array(head, [row for _, row in rows]) + [""]
    out.append(f"{head} [")
    for pol, row in rows:
        out += [f"    {line}" for line in carried_cfg(pol)] + [f"    {row},"]
    return out + ["];", ""]


def carried_cfg(pol: dict) -> list[str]:
    """The `#[cfg]` line that leaves out a row or a statement of `pol` where the build does not carry
    the capability the policy turns on (`carrier_feature`); none for a policy no capability carries."""
    feature = carrier_feature(pol)
    return [f'#[cfg(feature = "{feature}")]'] if feature is not None else []


def policy_table_rust(pols: list[dict]) -> list[str]:
    """`POLICY_COUNT` and `POLICIES`, the row of every policy a reader that names it by its id
    dispatches on, in the order of the fields of `SessionPolicy`. A policy whose capability the
    build does not carry has no row (`carried_cfg`): no reader of the build names it, as its
    domain is upstream's value alone, so the build links neither its row nor the accessors the row
    points at. `CARRIED` holds, for each such policy, whether the build carries it, which the
    count reads."""
    carried = [pol for pol in pols if carrier_feature(pol) is not None]
    out = []
    if carried:
        out += ["/// Whether the build carries the capability of each policy one turns on, in the order of",
                "/// [`POLICIES`]: a policy it does not carry has no row there."]
        out += rust_static_array(f"const CARRIED: [bool; {len(carried)}] =",
                                 [f'cfg!(feature = "{carrier_feature(pol)}")' for pol in carried])
        out += ["",
                "/// How many of `flags` are set.",
                "const fn count_set(flags: &[bool]) -> usize {",
                "    let mut count: usize = 0;",
                "    let mut rest = flags;",
                "    while let [flag, tail @ ..] = rest {",
                "        if *flag {",
                "            // At most `flags.len()`, so the sum never meets the bound.",
                "            count = count.saturating_add(1);",
                "        }",
                "        rest = tail;",
                "    }",
                "    count",
                "}",
                ""]
    count = (f"{len(pols) - len(carried)} + count_set(&CARRIED)" if carried else f"{len(pols)}")
    out += snapshot_field_rust(pols)
    out += ["/// How many policies the build has: those the declaration states, but one whose capability the",
            "/// build does not carry. The length of [`POLICIES`] and of every table kept per policy.",
            f"pub const POLICY_COUNT: usize = {count};", "",
            "/// Every policy of the build as a reader that names it by its id sees it, in the order of the",
            "/// fields of [`SessionPolicy`]."]
    head = "pub static POLICIES: [PolicyEntry; POLICY_COUNT] ="
    if not carried:
        rows = [f"PolicyEntry::of::<{camel(pol['id'])}>()" for pol in pols]
        return out + rust_static_array(head, rows)
    out.append(f"{head} [")
    for pol in pols:
        out += [f"    {line}" for line in carried_cfg(pol)]
        out.append(f"    PolicyEntry::of::<{camel(pol['id'])}>(),")
    return out + ["];"]


def statable_names_rust(pols: list[dict]) -> list[str]:
    """`STATABLE_POLICY_NAMES`, preceded by a blank line: the names of every policy a profile or a
    document may state (all but those only the build decides), whether the build carries its
    capability or not, as its value type keeps them. A profile the build declares states a policy
    of another build against it (`[profile.when-built]`, `profile_table::check_when_built`): the
    value type is declared in every build, so a name it holds is one some build has. A constant
    the build reads as it compiles, so no image holds it."""
    statable = [pol for pol in pols if pol["binding"] != BUILD_BINDING]
    return ["",
            "/// The names of every policy a profile or a document may state, whether or not the build",
            "/// carries its capability: its id, then each of its values after a NUL, as its value type",
            "/// keeps them (`NAMES`). What a profile the build declares may state for a build that has the",
            "/// policy (`crate::profile_table::check_when_built`); read as the build compiles."
            ] + rust_static_array(f"pub const STATABLE_POLICY_NAMES: [&str; {len(statable)}] =",
                                  [f"{camel(pol['id'])}::NAMES" for pol in statable])


def rust_statement(pid: str, value: str) -> list[str]:
    """One statement of a profile's table, `Statement::new(<policy>, <value>),`, as rustfmt lays
    the call out: on one line when its arguments fit the call width and the line fits, else one
    argument a line."""
    policy, word = rust_word(pid), rust_word(value)
    args = f"{policy}, {word}"
    one = f"        Statement::new({args}),"
    if len(args) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    return ["        Statement::new(", f"            {policy},", f"            {word},", "        ),"]


def profile_const(prof: dict) -> str:
    return f"PROFILE_{snake(prof['id']).upper()}"


def profiles_rust(pols: list[dict], profiles: list[dict]) -> list[str]:
    """Each profile as a constant, its statements in the order of the declaration's policies held
    as the set the build evaluates (`PolicySet::declared`), each set's count asserted against the
    statements so a policy or value the build does not have refuses it; and `PROFILES`, every one
    of them; each preceded by a blank line."""
    out: list[str] = []
    carried = [pol["id"] for pol in pols if carrier_feature(pol) is not None]
    for prof in profiles:
        stated = prof["policies"]
        stated_carried = [pol for pol in pols if pol["id"] in stated and pol["id"] in carried]
        count = str(sum(1 for pol in pols if pol["id"] in stated) - len(stated_carried))
        flags: list[str] = []
        if stated_carried:
            # A statement of a policy the build does not carry has no row to be held by, and is
            # left out with the row (`policy_table_rust`), so the count reads the same flags.
            if [pol["id"] for pol in stated_carried] == carried:
                count += " + count_set(&CARRIED)"
            else:
                name = f"{profile_const(prof)}_CARRIED"
                flags = [""] + rust_doc(f"Whether the build carries each policy of a capability the profile "
                                        f"`{prof['id']}` states.", "") + rust_static_array(
                    f"const {name}: [bool; {len(stated_carried)}] =",
                    [f'cfg!(feature = "{carrier_feature(pol)}")' for pol in stated_carried])
                count += f" + count_set(&{name})"
        lines = [line for pol in pols if pol["id"] in stated
                 for line in ([f"        {cfg}" for cfg in carried_cfg(pol)]
                              + rust_statement(pol["id"], stated[pol["id"]]))]
        out += flags
        out += [""] + rust_doc(f"The profile `{prof['id']}`: {' '.join(prof['help'].split())}", "")
        out += [f"const {profile_const(prof)}: Profile = Profile {{",
                f"    id: {rust_word(prof['id'])},"]
        if lines:
            out += ["    statements: PolicySet::declared(&["] + lines + ["    ]),"]
        else:
            out += ["    statements: PolicySet::new(),"]
        out.append("};")
        if lines:
            out += ["",
                    "// The set holds a statement only when the build has its policy and value, once.",
                    f"const _: () = assert!({profile_const(prof)}.statements.len() == {count});"]
    out += ["", "/// Every profile the declaration states, which a document names by its id (`zext/profile`)."]
    head = f"pub const DECLARED_PROFILES: [Profile; {len(profiles)}] ="
    out += rust_static_array(head, [profile_const(prof) for prof in profiles])
    out += original_profiles_rust(pols)
    return out + ["",
                  "/// How many profiles the build holds: those the declaration states, the profile of each",
                  "/// original the build holds, and those the build declares.",
                  "pub const PROFILE_COUNT: usize =",
                  "    DECLARED_PROFILES.len() + held_count(&ORIGINAL_PROFILES) + BUILD_PROFILES.len();",
                  "",
                  "/// Every profile the build holds, which a document names by its id (`zext/profile`):",
                  "/// those the declaration states, the profile of each original the build holds",
                  "/// ([`ORIGINAL_PROFILES`]), and those the build declares (`crate::profile_table`).",
                  "pub static PROFILES: [Profile; PROFILE_COUNT] =",
                  "    joined(&DECLARED_PROFILES, &ORIGINAL_PROFILES, &BUILD_PROFILES);"]


def original_profile_const(original: str) -> str:
    return f"PROFILE_OF_{snake(original).upper()}"


def own_values_const(original: str) -> str:
    return f"OWN_{snake(original).upper()}"


def rust_call_items(name: str, args: list[str]) -> list[str]:
    """`<name>(<args>),`, an item of an array one item a line, as rustfmt lays the call out: on one
    line when its arguments fit the call width and the line fits, else one argument a line."""
    joined_args = ", ".join(args)
    one = f"    {name}({joined_args}),"
    if len(joined_args) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"    {name}("] + [f"        {arg}," for arg in args] + ["    ),"]


def build_place_rust(pol: dict) -> str:
    """The place of the build's default of `pol` among its values, as a constant: its value type
    exists in every build, whether or not the build carries the policy."""
    index = rust_value_index(pol)
    default = f"<{camel(pol['id'])} as PolicyValue>::DEFAULT"
    return f"{default} {index}" if index.startswith("as ") else f"{default}{index}"


def original_profiles_rust(pols: list[dict]) -> list[str]:
    """The profile of each original (`BASE_ABI`), named by its id, which states every policy a
    document may state at that original's own value (`original_policy_default`); and every policy's
    value in each original's own build beside the build's default of it (`OWN_*`), which the build
    compiles into whether it holds each profile, and why not where it does not
    (`ORIGINAL_PROFILES`, `departure`); each preceded by a blank line. Only a held profile
    is linked, as a row of `PROFILES`."""
    out: list[str] = []
    stated = [pol for pol in pols if pol["binding"] != BUILD_BINDING]
    for original in BASE_ABI:
        own = [(pol, original_policy_default(pol, original)) for pol in pols]
        out += ["", *rust_doc(f"The value `{original}`'s own build gives each policy, and the place "
                              f"of this build's default among the policy's values.", "")]
        head = f"const {own_values_const(original)}: [OwnValue; {len(own)}] ="
        items = [rust_call_items("OwnValue::new", [rust_word(pol["id"]), rust_word(value),
                                                  build_place_rust(pol)])
                 for pol, value in own]
        if all(len(item) == 1 for item in items):
            out += rust_static_array(head, [item[0].strip().removesuffix(",") for item in items])
        else:
            out += [f"{head} ["] + [line for item in items for line in item] + ["];"]
        lines = [line for pol, value in own if pol in stated for line in rust_statement(pol["id"], value)]
        out += ["", *rust_doc(f"The profile `{original}`: every policy a document may state at "
                              f"`{original}`'s own value, so a session opened under it behaves as "
                              f"`{original}` whatever the build's defaults are.", ""),
                f"const {original_profile_const(original)}: Profile = Profile {{",
                f"    id: {rust_word(original)},"]
        if lines:
            out += ["    statements: PolicySet::declared(&["] + lines + ["    ]),"]
        else:
            out += ["    statements: PolicySet::new(),"]
        out.append("};")
    out += ["", "/// The profile of each original, and why the build leaves it out where it does: the first",
            "/// policy whose value in that original's own build this build cannot give a session.",
            f"pub const ORIGINAL_PROFILES: [OriginalProfile; {len(BASE_ABI)}] = ["]
    for original in BASE_ABI:
        out += ["    OriginalProfile {",
                f"        original: Original::{camel(original)},",
                f"        profile: {original_profile_const(original)},",
                f"        departure: departure(&{own_values_const(original)}),",
                "    },"]
    return out + ["];"]


# The doc of a policy value type's `Default`: the value of the build, which only the build
# defaults of `SessionPolicy` stand for.
BUILD_DEFAULT_DOC = "    /// The build default; a machine reads the value of the snapshot it is handed instead."


def policy_accessors_rust(pol: dict) -> list[str]:
    """The accessor of one policy's field of `SessionPolicy`, which reads it through `Bound::get`
    (a `bool` for a bool policy), and its `select_*`, which refuses a value outside the build's
    domain; each preceded by a blank line. The `select_*` signature is on one line when it fits
    rustfmt's width, and one parameter a line otherwise, as the formatter lays it out."""
    field, name, pid = snake(pol["id"]), camel(pol["id"]), pol["id"]
    if pol["kind"] == "bool":
        out = ["", f"    /// `{pid}` as this snapshot holds it: `true` for `on`.",
               f"    pub const fn {field}(&self) -> bool {{", f"        self.{field}.get().is_on()", "    }"]
    else:
        out = ["", f"    /// `{pid}` as this snapshot holds it.",
               f"    pub const fn {field}(&self) -> {name} {{", f"        self.{field}.get()", "    }"]
    out += ["", f"    /// Selects `{pid}`, when the build's domain holds `value`."]
    one = f"    pub fn select_{field}(&mut self, value: {name}) -> Result<(), OutsideDomain<{name}>> {{"
    if len(one) <= RUST_MAX_WIDTH:
        out.append(one)
    else:
        out += [f"    pub fn select_{field}(", "        &mut self,", f"        value: {name},",
                f"    ) -> Result<(), OutsideDomain<{name}>> {{"]
    return out + [f"        self.{field} = Bound::select(value)?;", "        Ok(())", "    }"]


def rust_text(text: str) -> str:
    """A Rust string literal of a line of declaration prose (a policy's `boundary`): printable
    ASCII, which `policy_binding_problems` holds it to, with `\\` and `"` escaped."""
    if not all(" " <= c <= "~" for c in text):
        raise ValueError(f"{text!r} is not one line of printable ASCII")
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def rust_const_slice(name: str, ty: str, items: list[str]) -> list[str]:
    """`const <name>: <ty> = &[<items>];` in an impl, laid out as rustfmt lays it out: on one line
    when the items fit its array width and the line fits, else one item a line."""
    inner = ", ".join(items)
    one = f"    const {name}: {ty} = &[{inner}];"
    if len(inner) <= RUST_ARRAY_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"    const {name}: {ty} = &["] + [f"        {item}," for item in items] + ["    ];"]


def rust_domain_entry(word: str) -> list[str]:
    """One entry of the array a `Domain::from_stated` is given, `option_env!(<word>),`, as rustfmt
    lays it out: on one line when the line fits its width (measured: a single literal argument is
    not held to the call width), else the macro's argument on a line of its own."""
    one = f"            option_env!({word}),"
    if len(one) <= RUST_MAX_WIDTH:
        return [one]
    return ["            option_env!(", f"                {word}", "            ),"]


def rust_bound_alias(pol: dict) -> list[str]:
    """The type a field of `SessionPolicy` holds `pol` in, `Bound` with the store length the
    build's domain gives it (`PolicyValue::HELD`), followed by a blank line: on one line when it
    fits, else broken after the `=` (measured, as rustfmt lays out a type alias)."""
    name = camel(pol["id"])
    target = f"Bound<{name}, {{ {name}::HELD }}>;"
    one = f"type {name}Bound = {target}"
    lines = [one] if len(one) <= RUST_MAX_WIDTH else [f"type {name}Bound =", f"    {target}"]
    return [f"/// How `{pol['id']}` is held: in no byte when its domain is one value."] + lines + [""]


def rust_boundary(text: str) -> list[str]:
    """`const BOUNDARY: Option<&'static str> = Some(<text>);` as rustfmt lays it out: on one line
    when it fits; after the `=` when only the call's argument fits rustfmt's call width; else
    the argument on a line of its own, with the comma rustfmt adds to a function's arguments."""
    head = "    const BOUNDARY: Option<&'static str> ="
    one = f"{head} Some({text});"
    if len(text) > RUST_FN_CALL_WIDTH:
        return [f"{head} Some(", f"        {text},", "    );"]
    if len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [head, f"        Some({text});"]


def rust_tail_call(name: str, args: list[str], indent: str) -> list[str]:
    """`<name>(<args>)` as the tail expression of a block at the depth `indent` gives, as rustfmt
    lays a call out: on one line when its arguments fit the call width and the line fits, else one
    argument a line."""
    inner = ", ".join(args)
    one = f"{indent}{name}({inner})"
    if len(inner) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    return [f"{indent}{name}("] + [f"{indent}    {arg}," for arg in args] + [f"{indent})"]


def rust_refusal(check: str, message: str) -> list[str]:
    """`const _: () = assert!(<check>, "<message>");` at the top level, as rustfmt lays it out: on
    one line when both fit the call width and the line fits, else one a line. The constant that
    refuses a build, evaluated whether or not anything reads what it checks."""
    inner = f'{check}, "{message}"'
    one = f"const _: () = assert!({inner});"
    if len(inner) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        return [one]
    return ["const _: () = assert!(", f"    {check},", f'    "{message}"', ");"]


#: What the build is told when it states a word a policy does not take, by the policy's kind.
STATED_REFUSALS = {
    "bool": "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`",
    "choice": "a WZ_POLICY_* value is not one of its policy's choices",
}


def rust_stated_assert(pol: dict) -> list[str]:
    """The constant that refuses a build whose `WZ_POLICY_<NAME>` is a word the policy does not
    take: its `stated()` is then `None`, and `DEFAULT` falls back to the declared default only so
    that it is a total expression."""
    return rust_refusal(f"{camel(pol['id'])}::stated().is_some()", STATED_REFUSALS[pol["kind"]])


def rust_default_assert(name: str, pid: str, index: str = "as usize") -> list[str]:
    """The constant that refuses a build whose domain of `pid` leaves out its default, laid out as
    rustfmt lays it out (the message is short enough for any id a line holds). `index` is how a
    value is turned into its place among the values (`rust_value_index`)."""
    arg = f"{name}::DEFAULT {index}" if index.startswith("as ") else f"{name}::DEFAULT{index}"
    one = f"    default_is_allowed::<{name}>({arg}),"
    if len(arg) <= RUST_FN_CALL_WIDTH and len(one) <= RUST_MAX_WIDTH:
        check = [one]
    else:
        check = [f"    default_is_allowed::<{name}>(", f"        {arg},", "    ),"]
    return (["const _: () = assert!("] + check
            + [f'    "the default of {pid} is outside its WZ_POLICY_*_ALLOWS_*"', ");"])


def bool_value_rust(pol: dict) -> list[str]:
    """The value type of a bool policy, `Off` and `On`, with the conversions to and from the
    `bool` the accessor of `SessionPolicy` reads; followed by a blank line. Its `stated` reads an
    unstated policy as its `default`, folded to `off` where the build lacks the capability whose
    code the policy turns on (`built_default`)."""
    name = camel(pol["id"])
    carrier = carrier_feature(pol)
    if pol["default"] != "on":
        unstated = "false"
    elif carrier is None:
        unstated = "true"
    else:
        unstated = f"cfg!(feature = {rust_word(carrier)})"
    out = rust_doc(f"`{pol['id']}` as a value; [`SessionPolicy`] reads it as a `bool`.", "")
    out += ["#[derive(Clone, Copy, Debug, PartialEq, Eq)]", f"pub enum {name} {{",
            "    /// `off`.", "    Off,", "    /// `on`.", "    On,", "}", "",
            f"impl {name} {{",
            "    /// The value as the declaration, the Kconfig and the environment spell it.",
            "    pub const fn id(self) -> &'static str {", "        match self {",
            '            Self::Off => "off",', '            Self::On => "on",', "        }", "    }", "",
            "    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.",
            "    pub const fn is_on(self) -> bool {", "        matches!(self, Self::On)", "    }", "",
            "    const fn from_bool(on: bool) -> Self {", "        if on {", "            Self::On",
            "        } else {", "            Self::Off", "        }", "    }", "",
            "    const fn stated() -> Option<bool> {",
            f'        let stated = option_env!("{pol["kconfig"]}");',
            f"        policy_bool(stated, {unstated})", "    }", "}", "",
            f"impl From<bool> for {name} {{", "    fn from(on: bool) -> Self {",
            "        Self::from_bool(on)", "    }", "}", "",
            f"impl From<{name}> for bool {{", f"    fn from(value: {name}) -> Self {{",
            "        value.is_on()", "    }", "}", "",
            f"impl Default for {name} {{", BUILD_DEFAULT_DOC, "    fn default() -> Self {",
            "        Self::DEFAULT", "    }", "}", ""]
    return out


def policy_value_rust(pol: dict) -> list[str]:
    """One policy's `PolicyValue` impl, after its value type when it is a bool policy (a choice's
    enum is the one above): its values, the domain the build's environment allows, the build's
    default and where it is bound; the constant that refuses a build whose domain leaves out its
    default; and its `PolicyField` impl."""
    name = camel(pol["id"])
    values = policy_values(pol)
    if pol["kind"] == "bool":
        stated_arm = "Some(on) => Self::from_bool(on),"
    else:
        stated_arm = "Some(value) => value,"
    upstream = pol["default"]
    index = rust_value_index(pol)
    default_index = f"Self::DEFAULT {index}" if index.startswith("as ") else f"Self::DEFAULT{index}"
    self_index = f"self {index}" if index.startswith("as ") else f"self{index}"
    out = bool_value_rust(pol) if pol["kind"] == "bool" else []
    out += rust_bound_alias(pol)
    out += [f"impl PolicyValue for {name} {{",
            f"    const POLICY: &'static str = {rust_word(pol['id'])};"]
    out += rust_const_slice("ALL", "&'static [Self]", [f"Self::{camel(v)}" for v in values])
    out += rust_const_slice("IDS", "&'static [&'static str]", [rust_word(v) for v in values])
    out += rust_policy_names(pol["id"], values)
    carrier = carrier_feature(pol)
    constructor = "from_stated" if carrier is None else "from_stated_carried"
    defaults_only = "BUILD_DEFAULTS_ONLY" if pol["binding"] == BUILD_BINDING else "DEFAULTS_ONLY"
    out += [f"    const DOMAIN: Domain<Self> = Domain::{constructor}(", "        &["]
    for value in values:
        out += rust_domain_entry(rust_word(policy_allows_symbol(pol, value)))
    out += ["        ],",
            f"        {default_index},",
            f"        {defaults_only},"]
    if carrier is not None:
        out.append(f"        cfg!(feature = {rust_word(carrier)}),")
    out.append("    )")
    out += rust_domain_keeping(pol, index, carrier)
    out += rust_domain_package(pol, index)
    out[-1] += ";"
    out.append("    const DEFAULT: Self = match Self::stated() {")
    if builds_at_own(pol):
        # `stated` reads an unstated policy as its default: a build that serves one original alone
        # is built at that original's own value instead (`unstated`).
        out.append("        Some(_) if !Self::STATED => Self::unstated(),")
    out += [f"        {stated_arm}",
            f"        None => Self::{camel(upstream)},",
            "    };"]
    out += [f"    const SCOPE: Scope = Scope::{camel(pol['scope'])};",
            f"    const BINDING: Binding = Binding::{camel(pol['binding'])};",
            f"    const MUTABILITY: Mutability = Mutability::{camel(pol['mutability'])};",
            f"    const WIRE: Wire = Wire::{camel(pol['wire'])};"]
    if "boundary" in pol:
        out += rust_boundary(rust_text(pol["boundary"]))
    else:
        out.append("    const BOUNDARY: Option<&'static str> = None;")
    out += ["", "    fn index(self) -> usize {", f"        {self_index}", "    }", "}", ""]
    if carrier is not None:
        # The domain the build states, before its carrier is read: what a test of the carrier
        # holds `DOMAIN` to, so that it reads no `WZ_POLICY_*` of its own.
        out += [f"impl {name} {{",
                f"    /// The domain the build states of `{pol['id']}`, read as though it carried",
                f"    /// `{carrier}`: [`PolicyValue::DOMAIN`] where it does; where it does not,",
                "    /// that domain is the first value, which runs none of that code, alone.",
                "    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(",
                "        &["]
        for value in values:
            out += rust_domain_entry(rust_word(policy_allows_symbol(pol, value)))
        out += ["        ],",
                f"        {default_index},",
                f"        {defaults_only},",
                "    )"]
        out += rust_domain_package(pol, index)
        out[-1] += ";"
        out += ["}", ""]
    out += policy_of_original_rust(pol)
    return (out + rust_stated_assert(pol) + [""] + rust_default_assert(name, pol["id"], index)
            + rust_package_assert(pol, index)
            + policy_field_rust(pol))


def rust_domain_keeping(pol: dict, index: str, carrier: str | None) -> list[str]:
    """The `.keeping(..)` of a policy's domain for each original whose own build gives it another
    value than its declared default (`own_defaults`), as rustfmt lays the chain out: that value is
    kept beside the build's defaults where the build serves the original's ABI (its
    `original_feature`), states nothing of the policy, leaves the value's allowance unstated and,
    for a policy a capability carries, carries it. Nothing for another policy."""
    out: list[str] = []
    for original, value in own_defaults(pol).items():
        at = f"Self::{camel(value)} {index}" if index.startswith("as ") else f"Self::{camel(value)}{index}"
        terms = ["!Self::STATED", f"cfg!(feature = {rust_word(original_feature(original))})"]
        if carrier is not None:
            terms.append(f"cfg!(feature = {rust_word(carrier)})")
        out += ["    .keeping("]
        out += [line[4:] for line in rust_domain_entry(rust_word(policy_allows_symbol(pol, value)))]
        out += [f"        {at},"]
        kept = " && ".join(terms)
        if len(f"        {kept},") <= RUST_MAX_WIDTH:
            out.append(f"        {kept},")
        else:
            out.append(f"        {terms[0]}")
            out += [f"            && {term}" for term in terms[1:-1]]
            out.append(f"            && {terms[-1]},")
        out.append("    )")
    return out


def rust_policy_names(pid: str, values: list[str]) -> list[str]:
    """`const NAMES`, the policy's id and then each of its values after a NUL, the text its row
    of the table keeps its names in; as rustfmt lays it out: on one line when it fits, else the
    literal on a line of its own."""
    literal = '"' + "\\0".join(rust_word(word)[1:-1] for word in [pid, *values]) + '"'
    one = f"    const NAMES: &'static str = {literal};"
    if len(one) <= RUST_MAX_WIDTH:
        return [one]
    return ["    const NAMES: &'static str =", f"        {literal};"]


def rust_domain_package(pol: dict, index: str) -> list[str]:
    """The `.only_if_asked(..)` of a policy's domain with the value `package`, as rustfmt lays the
    chain out. Nothing for another policy."""
    if PACKAGE_ITEM_KEY not in pol:
        return []

    def at(value: str) -> str:
        return f"        Self::{value} {index}," if index.startswith("as ") else f"        Self::{value}{index},"

    return (["    .only_if_asked("]
            + [line[4:] for line in rust_domain_entry(rust_word(policy_allows_symbol(pol, PACKAGE_VALUE)))]
            + [at(camel(PACKAGE_VALUE)), at("DEFAULT"), "    )"])


def rust_package_assert(pol: dict, index: str) -> list[str]:
    """The constant that refuses a build whose domain of `pol` holds `package` and whose slot states
    no item for it, followed by nothing; preceded by a blank line. Nothing for another policy."""
    if PACKAGE_ITEM_KEY not in pol:
        return []
    name, item = camel(pol["id"]), pol[PACKAGE_ITEM_KEY]
    value = f"{name}::{camel(PACKAGE_VALUE)}"
    at = f"{value} {index}" if index.startswith("as ") else f"{value}{index}"
    return ["", "const _: () = assert!(",
            f"    crate::policy_binding::package_answers::<{name}>(",
            f"        {at},",
            f"        <wz_package_slot::Selected as wz_package_face::Package>::{item}.is_some(),",
            "    ),",
            f'    "{pol["id"]} allows `{PACKAGE_VALUE}`, and the package crate of this build states no {item}"',
            ");"]


def rust_value_index(pol: dict) -> str:
    """How a value of `pol` becomes its place among the values, the bit its domain keeps: the
    discriminant (`as usize`) of an enum declared in that order, and `.position()` of one whose
    discriminants are the values' wire codes (`wire_codes`)."""
    return ".position()" if pol.get("wire_codes") is not None else "as usize"


def global_axes(decl: dict) -> list[dict]:
    return [a for a in decl["axes"] if is_global(a)]


def emit_kconfig_root(decl: dict) -> str:
    """The root of the host build configuration: every generated menu, read by kconfiglib."""
    out = generated_header("#", "kconfig-root") + [
        "",
        'mainmenu "wz build configuration"',
        "",
    ]
    if global_axes(decl):
        out.append('rsource "Kconfig.axes"')
    out += [
        'rsource "Kconfig.capabilities"',
        'rsource "Kconfig.limits"',
    ]
    if decl["policies"]:
        out.append('rsource "Kconfig.policies"')
    out += [
        "",
        f"config {SESSION_PROFILES_SYMBOL}",
        '\tstring "The file of the session profiles the build declares"',
        '\tdefault ""',
        "\thelp",
        "\t  The [[profile]] rows a session opened under one of their names takes its policies and",
        "\t  limits from (zext_config_set_profile, a document's zext/profile): a path from the",
        "\t  repository's root, or an absolute one, of a file or of a directory whose files of",
        "\t  profiles, each whose name ends in .toml, are read in the byte order of their names.",
        "\t  Empty, the build declares none. A row that states a value the build's domain leaves",
        "\t  out, and a profile two files declare, fail the build by name.",
        "",
        f"config {PACKAGE_SLOT_SYMBOL}",
        '\tstring "The crate a package hands the build in the place of the slot"',
        '\tdefault ""',
        "\thelp",
        "\t  The directory of a package's crate that implements the face of wz-package-face and takes",
        "\t  the place of wz-package-slot: a path from the repository's root, or an absolute one. Empty,",
        "\t  the build links no package and every point is the preset's.",
    ]
    return "\n".join(out) + "\n"


def help_lines(text: str) -> list[str]:
    return [f"\t  {line}" if line else "\t" for line in text.strip().splitlines()]


def axes_kconfig(decl: dict, axes: list[dict]) -> list[str]:
    """`axes` as Kconfig choices: each option `depends on` what it requires and `select`s the
    capabilities it implies."""
    out: list[str] = []
    for axis in axes:
        members = [o for o in decl["options"] if o["axis"] == axis["id"]]
        default = next(o["kconfig"] for o in members if o["id"] == axis["default"])
        out += ["", f"choice {axis['kconfig']}", f'\tprompt "{axis["prompt"]}"', f"\tdefault {default}"]
        if axis.get("help"):
            out += ["\thelp"] + help_lines(axis["help"])
        for option in members:
            out += ["", f"config {option['kconfig']}", f'\tbool "{option["prompt"]}"']
            if option.get("requires"):
                out.append(f"\tdepends on {option['requires']}")
            for cid in option.get("implies", []):
                out.append(f"\tselect {decl['caps'][cid]['kconfig']}")
            if option.get("help"):
                out += ["\thelp"] + help_lines(option["help"])
        out += ["", "endchoice"]
    return out


def emit_kconfig_axes(decl: dict) -> str:
    """The global axes. Their options select capability symbols, so a tree that sources this file
    sources deploy/Kconfig.capabilities too."""
    out = generated_header("#", "kconfig-axes") + [
        "#",
        "# The axes no one image owns. An option selects the capabilities it implies, so a",
        "# Kconfig tree that sources this file sources Kconfig.capabilities as well.",
    ]
    return "\n".join(out + axes_kconfig(decl, global_axes(decl))) + "\n"


def emit_image_kconfig(decl: dict, image: str) -> str:
    """The axes of `image` as Kconfig choices, each option `depends on` what it requires."""
    out = generated_header("#", f"image-kconfig:{image}")
    axes = [a for a in decl["axes"] if a.get("image") == image]
    return "\n".join(out + axes_kconfig(decl, axes)) + "\n"


def emit_image_cmake(decl: dict, image: str) -> str:
    """What the crate of `image` is built with for the selected options: `wz_axes_features` and
    `wz_axes_no_default_features`, for the image's CMake to hand to `wz_zephyr_rust_app`."""
    out = generated_header("#", f"image-cmake:{image}") + [
        "",
        "set(wz_axes_features \"\")",
        "set(wz_axes_no_default_features \"\")",
    ]
    for rule in (r for r in decl["rules"] if r["image"] == image):
        condition = " AND ".join(f"CONFIG_{symbol}" for symbol in rule["when"])
        out.append(f"if({condition})")
        if rule.get("features"):
            out.append(f"  list(APPEND wz_axes_features {' '.join(rule['features'])})")
        if rule.get("defaults") == "off":
            out.append("  set(wz_axes_no_default_features NO_DEFAULT_FEATURES)")
        out.append("endif()")
    out += policy_env_cmake(decl, image)
    return "\n".join(out) + "\n"


def image_unstated_policy_value(pol: dict) -> str:
    """The value an image's build runs `pol` at where its environment states none: the build
    default, zenoh-pico's own. An image opens its sessions from the build's defaults
    (`SessionPolicy::defaults`, the `resolve_policy` of its crate) and stands in for no
    original, so its domain keeps no original's own value (`unstated_policy_value`)."""
    return pol["default"]


def image_policy_env(decl: dict, image: str) -> list[tuple[dict, str]]:
    """Each policy of `image` with each value its environment states when the image's Kconfig
    selects that value (`policy_env_value` over `image_unstated_policy_value`), in the
    declaration's order."""
    return [(pol, value) for pol, _ in image_policy_rows(decl, image) for value in policy_values(pol)
            if policy_env_value(pol, value, image_unstated_policy_value(pol)) is not None]


def image_route_findings(decl: dict, image: str, told: list[tuple[dict, str]]) -> list[str]:
    """Where a value the Kconfig of `image` selects for a policy it reads is not the value its
    build runs, given `told`, the values its environment states (`image_policy_env`): a value
    the environment does not state runs at `image_unstated_policy_value`."""
    stated = {(pol["id"], value) for pol, value in told}
    out: list[str] = []
    for pol, _ in image_policy_rows(decl, image):
        for value in policy_values(pol):
            built = value if (pol["id"], value) in stated else image_unstated_policy_value(pol)
            if built != value:
                out.append(f"image {image}: policy {pol['id']} is {value} in its configuration and "
                           f"{built} in the build its environment gives")
    return out


def policy_env_cmake(decl: dict, image: str) -> list[str]:
    """`wz_axes_policy_env`: the `WZ_POLICY_<NAME>=<value>` of every value of a policy of `image`
    its environment states (`image_policy_env`), for the image's CMake to hand to
    `wz_zephyr_rust_app` as cargo environment, where `SessionPolicy` reads it. The default
    of a build that runs it unstated states nothing, so an image that sets no policy builds as it
    did. A symbol the build's Kconfig does not have (its `depends on` does not hold) is not set in
    CMake, so its condition is false."""
    rows = dict((pol["id"], requires) for pol, requires in image_policy_rows(decl, image))
    if not rows:
        return []
    out = ["", 'set(wz_axes_policy_env "")']
    for pol, value in image_policy_env(decl, image):
        if pol["kind"] == "choice":
            condition = f"CONFIG_{pol['kconfig']}_{snake(value).upper()}"
        elif value == "on":
            condition = f"CONFIG_{pol['kconfig']}"
        elif rows[pol["id"]] is None:
            # Zephyr's CMake leaves a bool that is off unset, as it leaves one its `depends on`
            # hides; a policy the image reads with no `requires` is never hidden, so unset is off.
            condition = f"NOT CONFIG_{pol['kconfig']}"
        else:
            raise ValueError(f"policy {pol['id']}: an image's CMake cannot state its {value} "
                             "under a symbol its `requires` may hide")
        out += [f"if({condition})",
                f"  list(APPEND wz_axes_policy_env {pol['kconfig']}={value})", "endif()"]
    return out


def defconfig_path(original: str) -> pathlib.Path:
    return CONFIGS / f"{original}_defconfig"


def original_choices(decl: dict, original: str) -> list[dict]:
    """The options of the global axes that are `original`'s own default build's choice."""
    return [o for a in global_axes(decl) for o in decl["options"]
            if o["axis"] == a["id"] and original in o.get("upstream_on", [])]


def original_values(decl: dict, original: str) -> dict[str, bool]:
    """Every capability `original` is judged for, to whether its own default build has it."""
    return {cid: upstream_default(cap, original) for cid, cap in decl["caps"].items()
            if original in upstream_families(cap)}


def policy_kconfig_line(pol: dict, value: str) -> str:
    """The defconfig line that chooses `value` of `pol`: a bool's own symbol, a choice's symbol of
    that value."""
    if pol["kind"] == "bool":
        return f"CONFIG_{pol['kconfig']}={'y' if value == 'on' else 'n'}"
    return f"CONFIG_{pol['kconfig']}_{snake(value).upper()}=y"


def emit_defconfig(decl: dict, original: str) -> str:
    """`original`'s own default build in wz's switches: its choices on the global axes, and every
    capability it is judged for whose value differs from the Kconfig default."""
    out = generated_header("#", f"defconfig:{original}") + [
        "#",
        f"# {original}'s own default build in wz's switches (from upstream_on and upstream_off):",
        "# its choice on each global axis, and every capability it is judged for whose value",
        "# differs from the Kconfig default. A capability its ABIs do not reach keeps the default.",
        f"# A preset whose `# base:` is {original} is merged onto this file.",
        f"# catalog: {decl['catalog_version']}",
        f"# original: {original}",
    ]
    for option in original_choices(decl, original):
        out.append(f"CONFIG_{option['kconfig']}=y")
    values = original_values(decl, original)
    for cid in decl["order"]:
        # A capability a provider brings is the Kconfig's `select` of its providers, so the
        # defconfig names the providers alone: a line of its own would pin it where a preset
        # merged after turns every provider off, and the strict merge refuses that line.
        if decl["caps"][cid].get("provided_by"):
            continue
        if cid in values and values[cid] != kconfig_default_on(decl["caps"][cid]):
            out.append(f"CONFIG_{decl['caps'][cid]['kconfig']}={'y' if values[cid] else 'n'}")
    holds_presets = original == LIMIT_PRESET_ORIGINAL
    if limit_presets(decl.get("limits", [])) and holds_presets != limit_presets_by_default():
        out += [
            f"# The limits {LIMIT_PRESET_ORIGINAL} bounds itself, "
            f"{'at its own bound' if holds_presets else f'at the bound {original} declares'}.",
            f"CONFIG_{LIMIT_PRESET_SWITCH}={'y' if holds_presets else 'n'}",
        ]
    caps_on = {cid for cid, cap in decl["caps"].items()
               if values.get(cid, kconfig_default_on(cap))}
    own = [pol for pol in decl.get("policies", [])
           if own_build_policy_value(pol, original, caps_on) != kconfig_policy_default(pol, caps_on)]
    if own:
        out.append(f"# The policies whose behaviour in {original}'s own build is not the value the")
        out.append("# Kconfig gives them with nothing assigned.")
        out += [policy_kconfig_line(pol, own_build_policy_value(pol, original, caps_on))
                for pol in own]
    return "\n".join(out) + "\n"


def kconfig_policy_default(pol: dict, caps_on: set[str]) -> str:
    """The value the Kconfig gives `pol` when nothing assigns it, in a configuration whose
    capabilities on are `caps_on` (`policy_kconfig`): a bool carried by a capability is off where
    that capability is not, and on where it is and the Kconfig's original's own value is on, or
    either a capability that brings it (`brought_by`) is too or nothing selects a policy after
    the build (`POLICY_SELECTION_CAPS`); off elsewhere; any other policy is the Kconfig's original's own (`kconfig_original`). A defconfig states a policy exactly where its
    original's own value differs from this, so the value a capability turns on follows the
    capability, and a capability its original's ABI does not reach still has that original's value
    of the policy it carries."""
    cap = pol.get("capability")
    if pol["kind"] != "bool" or cap is None:
        return original_policy_default(pol, kconfig_original())
    if cap in caps_on and original_policy_default(pol, kconfig_original()) == "on":
        return "on"
    if cap in caps_on and caps_on & set(pol.get("brought_by", ())):
        return "on"
    if cap in caps_on and not set(POLICY_SELECTION_CAPS) & caps_on:
        return "on"
    return "off"


# ---- Key ids compiled into the build (`static-key-ids`) -----------------------------------------

STATIC_KEY_IDS_DIR = ROOT / "crates" / "wz-session-core" / "src" / "static_key_ids"
# The table of a build that names no list, and the fixture the module's tests read with its list.
STATIC_KEY_IDS_NONE = STATIC_KEY_IDS_DIR / "none_generated.rs"
STATIC_KEY_IDS_FIXTURE_LIST = STATIC_KEY_IDS_DIR / "fixture.json"
STATIC_KEY_IDS_FIXTURE = STATIC_KEY_IDS_DIR / "fixture_generated.rs"
# How many keys share a bucket on average: the displacement search is short at this load, and the
# table keeps one pair of displacements for every this many keys.
STATIC_KEY_BUCKET_LOAD = 4
# How many seeds are tried, and how many displacement pairs for one bucket under one seed, before
# the next seed: a list no seed places in that many tries is refused rather than searched for ever.
STATIC_KEY_SEEDS = 256
STATIC_KEY_TRIES = 1 << 16
STATIC_KEY_MASK = (1 << 64) - 1
STATIC_KEY_FNV_OFFSET = 0xcbf29ce484222325
STATIC_KEY_FNV_PRIME = 0x00000100000001b3
STATIC_KEY_SECOND = 0x9e3779b97f4a7c15


def _static_key_mix(word: int) -> int:
    """MurmurHash3's 64-bit finaliser (`fmix64`), as `mix` in `static_key_ids.rs`."""
    word ^= word >> 33
    word = (word * 0xff51afd7ed558ccd) & STATIC_KEY_MASK
    word ^= word >> 33
    word = (word * 0xc4ceb9fe1a85ec53) & STATIC_KEY_MASK
    return word ^ (word >> 33)


def static_key_hash(seed: int, data: bytes) -> tuple[int, int, int]:
    """The bucket, the first place and the step a key or an id is placed by: `hash` in
    crates/wz-session-core/src/static_key_ids.rs, which a test there holds to this one's values."""
    fnv = STATIC_KEY_FNV_OFFSET ^ seed
    for byte in data:
        fnv ^= byte
        fnv = (fnv * STATIC_KEY_FNV_PRIME) & STATIC_KEY_MASK
    first = _static_key_mix(fnv)
    second = _static_key_mix(first ^ STATIC_KEY_SECOND)
    return first >> 32, first & 0xffffffff, second & 0xffffffff


def static_key_places(seed: int, items: list[bytes]) -> tuple[list[tuple[int, int]], list[int]] | None:
    """Place `items` by "hash, displace, and compress" under `seed`: the displacements of each
    bucket and, for each place, the index of the item placed there; `None` when a bucket finds no
    displacement within `STATIC_KEY_TRIES`. A bucket is placed largest first, at the first pair
    `(d1, d2)` that puts each of its items at `(first + d1 * step + d2) % len`, a place no item holds
    and no other item of the bucket shares."""
    count = len(items)
    if count == 0:
        return [], []
    buckets_len = -(-count // STATIC_KEY_BUCKET_LOAD)
    hashed = [static_key_hash(seed, item) for item in items]
    buckets: list[list[int]] = [[] for _ in range(buckets_len)]
    for at, (bucket, _, _) in enumerate(hashed):
        buckets[bucket % buckets_len].append(at)
    displacements = [(0, 0)] * buckets_len
    placed: list[int | None] = [None] * count
    for bucket in sorted(range(buckets_len), key=lambda b: (-len(buckets[b]), b)):
        members = buckets[bucket]
        if not members:
            continue
        for tried in range(min(count * count, STATIC_KEY_TRIES)):
            d1, d2 = divmod(tried, count)
            places = [(hashed[m][1] + d1 * hashed[m][2] + d2) % count for m in members]
            if len(set(places)) == len(places) and all(placed[p] is None for p in places):
                for member, at in zip(members, places):
                    placed[at] = member
                displacements[bucket] = (d1, d2)
                break
        else:
            return None
    return displacements, [at for at in placed if at is not None]


def static_key_fault(text: str) -> str | None:
    """Why `text` is not a canonical key expression, the word `KeyexprFault::word` gives, or
    `None` for one: `validate_keyexpr` in crates/wz-session-core/src/keyexpr_canon.rs, check for
    check, without the place of the fault."""
    data = text.encode("utf-8")

    def at(i: int) -> int | None:
        return data[i] if i < len(data) else None

    chunk_start = 0
    i = 0
    while i < len(data):
        byte = data[i]
        if byte == ord("/"):
            if i == chunk_start:
                return "empty_chunk"
            i += 1
            chunk_start = i
        elif byte == ord("*"):
            if i != chunk_start:
                return "star_in_chunk"
            after = at(i + 1)
            if after is None:
                break
            if after == ord("/"):
                i += 2
                chunk_start = i
            elif after == ord("*"):
                third = at(i + 2)
                if third is None:
                    break
                if third == ord("/") and at(i + 3) == ord("*"):
                    fourth, fifth = at(i + 4), at(i + 5)
                    if fourth in (None, ord("/")):
                        return "single_star_after_double_star"
                    if fourth == ord("*") and fifth in (None, ord("/")):
                        return "double_star_after_double_star"
                    return "star_in_chunk"
                if third == ord("/"):
                    i += 3
                    chunk_start = i
                else:
                    return "star_in_chunk"
            else:
                return "star_in_chunk"
        elif byte == ord("$"):
            if at(i + 1) != ord("*"):
                return "unbound_dollar"
            after = at(i + 2)
            if after == ord("$"):
                return "dollar_after_dollar"
            if after in (ord("/"), None) and i == chunk_start:
                return "lone_dollar_star"
            if after is None:
                break
            i += 2
        elif byte in (ord("#"), ord("?")):
            return "sharp_or_question_mark"
        else:
            i += 1
    if chunk_start == len(data):
        return "empty_chunk"
    return None


def read_static_key_list(text: str, where: str) -> list[tuple[int, str]]:
    """The entries of a list of key ids, `{"dictionary": [{"id": <n>, "key": "<key>"}, ...]}`, the
    shape of a configuration document's `zext/key-ids` member written as JSON. Refused, as
    `KeyIds::new` refuses a dictionary, for an id of 0 or past 65535, an id or a key named twice, a
    key that is not a canonical key expression, and anything but those members."""
    try:
        document = json.loads(text)
    except json.JSONDecodeError as exc:
        raise ValueError(f"{where}: not JSON ({exc})") from None
    if not isinstance(document, dict) or set(document) != {"dictionary"}:
        raise ValueError(f"{where}: a list of key ids is an object of one member, `dictionary`")
    listed = document["dictionary"]
    if not isinstance(listed, list):
        raise ValueError(f"{where}: `dictionary` is a list")
    entries: list[tuple[int, str]] = []
    ids: set[int] = set()
    keys: set[str] = set()
    for at, entry in enumerate(listed):
        if not isinstance(entry, dict) or set(entry) != {"id", "key"}:
            raise ValueError(f"{where}: entry {at} is an object of `id` and `key`")
        ident, key = entry["id"], entry["key"]
        if isinstance(ident, bool) or not isinstance(ident, int) or not 1 <= ident <= 0xffff:
            raise ValueError(f"{where}: entry {at} names id {ident!r}, which is not 1 to 65535")
        if not isinstance(key, str):
            raise ValueError(f"{where}: entry {at} names a key that is not text")
        fault = static_key_fault(key)
        if fault is not None:
            raise ValueError(f"{where}: entry {at}, {key!r}, is not a canonical key expression ({fault})")
        if ident in ids:
            raise ValueError(f"{where}: id {ident} is named twice")
        if key in keys:
            raise ValueError(f"{where}: the key {key!r} is named twice")
        ids.add(ident)
        keys.add(key)
        entries.append((ident, key))
    return entries


def static_key_table(entries: list[tuple[int, str]]) -> tuple[int, list, list, list, list]:
    """The table of `entries`: the seed, the keys' displacements, the entries in the order of
    their keys' places, the ids' displacements and, for each place of an id, its entry's place.
    The first seed that places both lists is taken, so one list makes one table."""
    for seed in range(STATIC_KEY_SEEDS):
        keyed = static_key_places(seed, [key.encode("utf-8") for _, key in entries])
        if keyed is None:
            continue
        key_buckets, key_order = keyed
        ordered = [entries[at] for at in key_order]
        by_id = static_key_places(seed, [ident.to_bytes(2, "little") for ident, _ in ordered])
        if by_id is None:
            continue
        id_buckets, id_order = by_id
        return seed, key_buckets, ordered, id_buckets, id_order
    raise ValueError(f"no seed of {STATIC_KEY_SEEDS} places these {len(entries)} keys apart")


def _rust_text(text: str) -> str:
    """`text` as a Rust string literal."""
    out = []
    for ch in text:
        if ch in "\\\"":
            out.append("\\" + ch)
        elif " " <= ch <= "~":
            out.append(ch)
        else:
            out.append(f"\\u{{{ord(ch):x}}}")
    return '"' + "".join(out) + '"'


def emit_static_key_ids(entries: list[tuple[int, str]], source: str | None) -> str:
    """The Rust table of `entries` (`static_key_ids.rs`'s `StaticKeyTable`), read from `source`, or
    the table of no key with none."""
    seed, key_buckets, ordered, id_buckets, id_order = static_key_table(entries)
    of = f"`{source}`" if source else "no list"
    lines = [
        f"// {SPDX}",
        f"// {COPYRIGHT}",
        "//",
        "// GENERATED by scripts/lib/wz_config.py --static-key-ids. Do not edit: a table of the tree",
        "// is held to its list by `wz_config.py --check`.",
        "",
        f"/// The key ids of {of},",
        f"/// {len(entries)} {'entry' if len(entries) == 1 else 'entries'} placed by their hash (`crate::static_key_ids`).",
        "// Laid out one row a line, as the generator writes it, and not as rustfmt would pack it.",
        "#[rustfmt::skip]",
        "pub(super) const TABLE: super::StaticKeyTable = super::StaticKeyTable {",
        f"    seed: {seed},",
    ]

    def pairs(name: str, rows: list[tuple[int, int]]) -> None:
        if not rows:
            lines.append(f"    {name}: &[],")
            return
        lines.append(f"    {name}: &[")
        lines.extend(f"        [{d1}, {d2}]," for d1, d2 in rows)
        lines.append("    ],")

    pairs("key_buckets", key_buckets)
    if ordered:
        lines.append("    entries: &[")
        lines.extend(f"        ({ident}, {_rust_text(key)})," for ident, key in ordered)
        lines.append("    ],")
    else:
        lines.append("    entries: &[],")
    pairs("id_buckets", id_buckets)
    if id_order:
        lines.append("    by_id: &[")
        lines.extend(f"        {at}," for at in id_order)
        lines.append("    ],")
    else:
        lines.append("    by_id: &[],")
    lines.append("};")
    return "\n".join(lines) + "\n"


def static_key_files() -> dict[str, tuple[pathlib.Path, str]]:
    """The tables of the tree: the build's when it names no list, and the module's fixture."""
    fixture = read_static_key_list(STATIC_KEY_IDS_FIXTURE_LIST.read_text(encoding="utf-8"),
                                   str(STATIC_KEY_IDS_FIXTURE_LIST.relative_to(ROOT)))
    return {
        "static-key-ids:none": (STATIC_KEY_IDS_NONE, emit_static_key_ids([], None)),
        "static-key-ids:fixture": (STATIC_KEY_IDS_FIXTURE, emit_static_key_ids(
            fixture, str(STATIC_KEY_IDS_FIXTURE_LIST.relative_to(ROOT)))),
    }


GENERATED = {
    "kconfig-root": (KCONFIG_ROOT, emit_kconfig_root),
    "kconfig-capabilities": (KCONFIG_CAPS, emit_kconfig_capabilities),
    "kconfig-limits": (KCONFIG_LIMITS, emit_kconfig_limits),
    "rust-limits": (RUST_LIMITS, emit_rust_limits),
    "rust-limit-bindings": (RUST_LIMIT_BINDINGS, emit_rust_limit_bindings),
    "rust-limit-snapshots": (RUST_LIMIT_SNAPSHOTS, emit_rust_limit_snapshots),
    "rust-policies": (RUST_POLICIES, emit_rust_policies),
    "config-schema": (CONFIG_SCHEMA, emit_config_schema),
    "rust-feature-bits": (RUST_FEATURE_BITS, emit_rust_feature_bits),
    "rust-conformance-items": (RUST_CONFORMANCE_ITEMS, emit_rust_conformance_items),
}

# What `--emit` prints and nothing writes: an output whose one reader makes it when it runs, so
# that no tree holds a copy two branches could meet in (docs/design/generated-output-at-build.md).
# The statement vectors are the test of wz-conformance-build's oracle, a function of the whole
# declaration that every change of it moves on every line.
EMITTED = {
    "statement-vectors": emit_statement_vectors,
}


def generated_files(decl: dict, tree: bool = True) -> dict[str, tuple[pathlib.Path, str]]:
    """Every derived file, by the `--emit` kind that prints it: the host files and, for each
    declared image, its axes' Kconfig and the CMake that maps them to cargo. With `tree`, also
    the files derived from the tree's other files beside the declaration (`lane-forms`), which a
    declaration other than the tree's own does not derive.
    """
    out = {kind: (path, emit(decl)) for kind, (path, emit) in GENERATED.items()}
    if tree:
        out["lane-forms"] = (LANE_FORMS_DERIVED, emit_lane_forms(decl))
        out.update(static_key_files())
    if global_axes(decl):
        out["kconfig-axes"] = (KCONFIG_AXES, emit_kconfig_axes(decl))
    if decl["policies"]:
        out["kconfig-policies"] = (KCONFIG_POLICIES, emit_kconfig_policies(decl))
    for crate, path in LIMIT_CRATES.items():
        out[f"rust-limits:{crate}"] = (path, emit_rust_crate_limits(decl, crate))
    for original in BASE_ABI:
        out[f"defconfig:{original}"] = (defconfig_path(original), emit_defconfig(decl, original))
    for image in decl["images"]:
        base = ROOT / decl["image_dirs"][image]
        out[f"image-kconfig:{image}"] = (base / "Kconfig.axes", emit_image_kconfig(decl, image))
        out[f"image-cmake:{image}"] = (base / "wz_axes.cmake", emit_image_cmake(decl, image))
        if image_policy_rows(decl, image):
            out[f"image-policies:{image}"] = (base / "Kconfig.policies", emit_image_policies(decl, image))
    return out


RSOURCE_RE = re.compile(r'^\s*rsource\s+"([^"]+)"', re.MULTILINE)


def check_image_sources(image: str, text: str, has_policies: bool = False) -> list[str]:
    """An image's Kconfig that sources the global axes sources the capabilities too: an option of a
    global axis selects capability symbols, and Zephyr refuses a select of a symbol the tree does
    not define. An image that reads policies sources its own `Kconfig.policies` and never the host
    tree's `../Kconfig.policies`, which names every policy and so offers the ones the image's code
    does not read."""
    sourced = set(RSOURCE_RE.findall(text))
    out = []
    if "../Kconfig.axes" in sourced and "../Kconfig.capabilities" not in sourced:
        out.append(f"{image}: its Kconfig sources ../Kconfig.axes but not ../Kconfig.capabilities, "
                   "whose symbols the global axes select")
    if "../Kconfig.policies" in sourced:
        out.append(f"{image}: its Kconfig sources ../Kconfig.policies, which names every policy; "
                   "an image's policies are its own Kconfig.policies (`[[policy_image]]`)")
    if has_policies and "Kconfig.policies" not in sourced:
        out.append(f"{image}: it reads policies (`[[policy_image]]`) but its Kconfig does not source "
                   "its own Kconfig.policies")
    return out


# ---------------------------------------------------------------------------------------------
# caps.rs and the manifests
# ---------------------------------------------------------------------------------------------

BINDING_RE = re.compile(
    r"^pub const (?P<name>[A-Z0-9_]+): usize =\s*generated::(?P<target>[A-Z0-9_]+);", re.MULTILINE
)
BARE_RE = re.compile(r"^pub const (?P<name>[A-Z0-9_]+): usize =\s*\d+;", re.MULTILINE)
STATED_RE = re.compile(r'option_env!\("WZ_LIMIT_')


def check_open_facilities_rs(decl: dict, text: str) -> list[str]:
    """The Rust derivation's `FACILITIES` is `OS_FACILITIES`, in order, and its `ENGINE` is
    `[os] always`: a word added here and not there would be a facility one side can name and the
    other cannot."""
    out = []
    for name, want in (("FACILITIES", list(OS_FACILITIES)), ("ENGINE", list(decl["os_always"]))):
        match = re.search(rf"const {name}: \[&str; (\d+)\] = \[(.*?)\];", text, re.S)
        if match is None:
            out.append(f"{OPEN_FACILITIES_RS.name}: no `const {name}: [&str; N]`")
            continue
        got = re.findall(r'"([^"]*)"', match.group(2))
        if int(match.group(1)) != len(got):
            out.append(f"{OPEN_FACILITIES_RS.name}: {name} declares {match.group(1)} items and lists {len(got)}")
        if (sorted(got) if name == "ENGINE" else got) != (sorted(want) if name == "ENGINE" else want):
            out.append(f"{OPEN_FACILITIES_RS.name}: {name} is {got}, the declaration's is {want}")
    return out


def check_caps_rs(decl: dict, text: str) -> list[str]:
    out: list[str] = []
    declared = [l["id"] for l in decl["limits"]]
    bound: dict[str, int] = {}
    for m in BINDING_RE.finditer(text):
        if m.group("name") != m.group("target"):
            out.append(f"caps.rs binds {m.group('name')} to generated::{m.group('target')}, "
                       "another limit's value")
        bound[m.group("target")] = bound.get(m.group("target"), 0) + 1
    for lid in declared:
        if bound.get(lid, 0) != 1:
            out.append(f"caps.rs binds the declared limit {lid} {bound.get(lid, 0)} times, not once")
    for name in sorted(set(bound) - set(declared)):
        out.append(f"caps.rs binds generated::{name}, which the declaration does not name")
    for m in BARE_RE.finditer(text):
        out.append(f"caps.rs: {m.group('name')} is a bare literal; it cannot be stated by an image")
    # The module documentation names the form a limit is read by; only code that reads one counts.
    code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
    if STATED_RE.search(code):
        out.append("caps.rs reads a WZ_LIMIT_* itself; a limit's value comes from the generated module")
    return out


# The hand-written enums the generated rows name, each with the declaration's words it spells.
BINDING_ENUMS = (("Scope", SCOPES), ("Binding", BINDINGS), ("Mutability", MUTABILITIES),
                 ("Wire", WIRES), ("Storage", LIMIT_STORAGES), ("LimitKind", LIMIT_KINDS),
                 ("Driven", DRIVERS))


def check_policy_binding_rs(text: str) -> list[str]:
    """Each enum of `policy_binding.rs` that a generated row names has one variant per word of
    the declaration's vocabulary, in its order: a word added to the declaration and not there
    would be a row that names a variant the crate does not have."""
    out: list[str] = []
    for name, words in BINDING_ENUMS:
        match = re.search(rf"^pub enum {name} \{{\n(.*?)^\}}", text, re.S | re.M)
        if match is None:
            out.append(f"{POLICY_BINDING_RS.name}: no `pub enum {name}`")
            continue
        got = re.findall(r"^    ([A-Z][A-Za-z0-9]*),$", match.group(1), re.M)
        want = [camel(w) for w in words]
        if got != want:
            out.append(f"{POLICY_BINDING_RS.name}: {name} has the variants {got}, the "
                       f"declaration's words are {want}")
    return out


CRATES_ROOT = ROOT / "crates"
POLICY_READ_RE = re.compile(r'\b(?:option_env|env)!\s*\(\s*"WZ_POLICY_')


def check_policy_reads(crates: pathlib.Path) -> list[str]:
    """A policy's value is read in one place, the generated module. A crate that reads a
    `WZ_POLICY_*` itself would decide a policy where the declaration cannot see it."""
    out: list[str] = []
    generated = RUST_POLICIES.name
    for base, dirs, files in os.walk(crates):
        dirs[:] = [d for d in dirs if d not in ("target", ".git", "node_modules")]
        for name in files:
            if not name.endswith(".rs") or name == generated:
                continue
            path = pathlib.Path(base) / name
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                if not line.lstrip().startswith("//") and POLICY_READ_RE.search(line):
                    out.append(f"{path.relative_to(crates.parent)}:{number} reads a WZ_POLICY_* "
                               f"itself; a policy's value comes from {generated}")
    return out


@functools.cache
def workspace_packages() -> tuple[dict, ...]:
    """Every package of the crates workspace, as `cargo metadata` describes it.

    Cargo is asked rather than the manifest text parsed: the manifests carry multi-line arrays
    and tables with comments between the entries, which is not worth a hand-rolled reader, and
    cargo is the reader that decides what a feature and a dependency mean.
    """
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
        cwd=ROOT / "crates",
        capture_output=True,
        # Cargo writes UTF-8 whatever the host's code page; a Windows host whose locale is CP949
        # read it as that and lost the whole output.
        encoding="utf-8",
    )
    if proc.returncode != 0:
        raise OSError(f"`cargo metadata` failed, so the manifests have no input: {proc.stderr.strip()}")
    return tuple(json.loads(proc.stdout)["packages"])


@functools.cache
def workspace_features() -> dict:
    """Every workspace package's `[features]` table, keyed by manifest path (`workspace_packages`)."""
    return {
        pathlib.Path(p["manifest_path"]).resolve(): p["features"]
        for p in workspace_packages()
    }


def manifest_features(path: pathlib.Path) -> dict:
    feats = workspace_features().get(path.resolve())
    if feats is None:
        raise KeyError(f"{path} is not a package of the crates workspace")
    return feats


@functools.cache
def manifest_package(manifest: pathlib.Path) -> dict:
    """The package `manifest` names, as `cargo metadata --no-deps` describes it, which may be a
    workspace of its own (an image under `deploy/`): asked of cargo, as [`workspace_features`]
    does, for the same reason."""
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline",
         "--manifest-path", str(manifest)],
        capture_output=True,
        encoding="utf-8",
    )
    if proc.returncode != 0:
        raise OSError(f"`cargo metadata` of {manifest} failed: {proc.stderr.strip()}")
    wanted = manifest.resolve()
    for package in json.loads(proc.stdout)["packages"]:
        if pathlib.Path(package["manifest_path"]).resolve() == wanted:
            return package
    raise KeyError(f"{manifest} names no package of its workspace")


def package_features(manifest: pathlib.Path) -> dict:
    """The `[features]` table of the package `manifest` names (`manifest_package`)."""
    return manifest_package(manifest)["features"]


# The C library's source, whose refusal of a build without an engine names the engines it has.
C_LIB_RS = ROOT / "crates" / "wz-capi-c" / "src" / "lib.rs"
C_ENGINE_REFUSAL_RE = re.compile(
    r'#\[cfg\(not\(([^()]*)\)\)\]\s*compile_error!\(\s*"wz-capi-c: a build needs the engine')
# A manifest line that depends on the C library, under its own name or renamed to it.
C_DEPENDENCY_RE = re.compile(r'^\s*wz-capi-c\s*=|package\s*=\s*"wz-capi-c"', re.M)


def c_engines(lib_rs: str) -> set[str]:
    """The features of `wz-capi-c` that each give a build its engine, read from the library's own
    refusal of a build that names none (`src/lib.rs`), so no list here can drift from it."""
    found = C_ENGINE_REFUSAL_RE.search(lib_rs)
    if found is None:
        raise KeyError(f"{C_LIB_RS.relative_to(ROOT)} refuses no build without an engine")
    return set(FEATURE_NAME_RE.findall(found.group(1)))


def c_engine_consumer_findings(where: str, package: dict, c_feats: dict, engines: set[str]) -> list[str]:
    """Where `package` (its manifest at `where`) builds `wz-capi-c` with no engine, which the
    library refuses at compile time: a dependency that is always on takes its line's features and
    those the package's default turns on for it; one that is optional takes, for each feature of the
    package that turns it on, that feature's. A build of the package on its own is the one judged:
    a feature another crate of a workspace would unify in is no part of it."""
    out: list[str] = []
    own = package["features"]
    for dep in package["dependencies"]:
        if dep["name"] != "wz-capi-c":
            continue
        key = dep.get("rename") or dep["name"]
        line = list(dep["features"]) + (["default"] if dep["uses_default_features"] else [])

        def asked(start: list[str]) -> list[str]:
            reached = enabled_features(own, start) if start else set()
            return [entry.split("/", 1)[1] for feat in sorted(reached) for entry in own[feat]
                    if entry.split("/", 1)[0].rstrip("?") == key and "/" in entry]

        if dep["optional"]:
            builds = {feat: asked([feat]) for feat in sorted(own)
                      if any(entry == f"dep:{key}" or entry.startswith(f"{key}/") for entry in own[feat])}
        else:
            builds = {"its default": asked(["default"] if "default" in own else [])}
        for how, named in builds.items():
            if not enabled_features(c_feats, line + named) & engines:
                via = how if how == "its default" else f"feature `{how}`"
                out.append(f"{where}: {package['name']} builds wz-capi-c by {via} with no engine "
                           f"({' or '.join(sorted(engines))}), which the library refuses")
    return out


def c_consumers() -> dict[str, dict]:
    """Every tracked manifest but the library's own that depends on `wz-capi-c`, by its path from
    the root, with its package (`manifest_package`)."""
    proc = subprocess.run(["git", "ls-files", "-z", "--", "*Cargo.toml"], cwd=ROOT,
                          capture_output=True, encoding="utf-8", check=True)
    own = MANIFESTS["c"].relative_to(ROOT).as_posix()
    out: dict[str, dict] = {}
    for rel in sorted(p for p in proc.stdout.split("\0") if p and p != own):
        path = ROOT / rel
        if path.is_file() and C_DEPENDENCY_RE.search(path.read_text(encoding="utf-8")):
            out[rel] = manifest_package(path)
    return out


def check_manifest(decl: dict, abi: str, feats: dict) -> list[str]:
    """The capability features of `abi`'s manifest (`feats`) against the declaration, rules 2 to 5."""
    out: list[str] = []
    caps = decl["caps"]
    mine = {cid for cid, c in caps.items() if abi in c["abis"]}
    for cid in sorted(mine):
        if cid not in feats:
            out.append(f"{abi}: capability `{cid}` is declared but is no feature")
            continue
        edges = {x for x in feats[cid] if x in caps}
        declared = set(caps[cid]["implies"]) & mine
        if abi == "core":
            if not edges <= set(caps[cid]["implies"]):
                out.append(f"core: `{cid}` implies {sorted(edges - set(caps[cid]['implies']))}, "
                           f"which the declaration does not")
        elif edges != declared:
            out.append(f"{abi}: `{cid}` implies {sorted(edges)}, declared {sorted(declared)}")
        # An ABI's sessions run on the cooperative engine (`statement_engine`), which takes nothing
        # from the core: a forward to it (`wz-capi-core?/<cid>`) names the tokio engine and hands
        # a build of the ABI nothing it runs.
        forwards = {f"wz-capi-core/{cid}", f"wz-capi-core?/{cid}"} & set(feats[cid])
        if abi != "core" and statement_engine(abi) == "coop" and forwards:
            out.append(f"{abi}: `{cid}` forwards {sorted(forwards)[0]}, and the ABI's sessions run "
                       "on the cooperative engine, which takes nothing from the core")
    others = set(caps) - mine
    for cid in sorted(others & set(feats)):
        out.append(f"{abi}: has a feature `{cid}` the declaration does not give this ABI")
    default = set(feats.get("default", []))
    defaults = {cid for cid in mine if default_on(caps[cid], abi)}
    want = set(decl["base"][abi]) | defaults
    if abi == "pico":
        want |= set(default_axis_features(decl))
    if default != want:
        out.append(f"{abi}: default is {sorted(default)}, expected {sorted(want)}")
    return out


def check_policy_carriers(decl: dict, core_feats: dict, abi_feats: dict[str, dict],
                          engine_feats: dict[str, dict] | None = None,
                          original_feats: dict[str, dict] | None = None) -> list[str]:
    """The features that say what a build carries and selects, against the manifests:
    `core_feats`, the `[features]` of the crate the policies are generated into
    (wz-session-core), `abi_feats`, each ABI crate's by its ABI, and `engine_feats`, each
    engine crate's by its engine (`CARRIER_ENGINES`).

    Each capability a policy turns on (`capability`) has its carrier feature in the session core
    (`carrier_feature`), and the capability's feature of each ABI crate that has it forwards that
    feature: the generated domain reads it, and a build whose ABI does not forward it allows only
    upstream's value, so neither the configuration nor a document could turn the behaviour on. The
    feature of the capability's name of each engine crate that has one carries its code and
    forwards it too: an engine built alone, as its own tests build it, would otherwise allow only
    upstream's value, and a test of the other value would find nothing to select. A capability
    feature of an ABI crate forwards `wz-session-core/policy-selection` exactly when it is one of
    `POLICY_SELECTION_CAPS`, which the Kconfig reads as the stage after the build.

    `original_feats` are the features of each ABI crate whose capability features may name the
    capability alone (the core's, whose engine runs most of them one way whatever is named), by
    its ABI: there a capability's feature forwards the carrier where the ABI's original
    (`ORIGINAL_OF_ABI`) runs the policy at a value other than upstream's, as a build of that
    original's preset states the value (`unstated_policy_value` reads the capability's name as
    carrying it) and a build that does not carry it allows its first value alone."""
    crate = LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)
    out: list[str] = []
    for pol in decl["policies"]:
        feature = carrier_feature(pol)
        if feature is None:
            continue
        if feature not in core_feats:
            out.append(f"policy `{pol['id']}`: it turns on what `{pol['capability']}` carries, and "
                       f"`{feature}` is no feature of {crate}")
        for abi, feats in sorted(abi_feats.items()):
            if pol["capability"] in feats and f"wz-session-core/{feature}" not in feats[pol["capability"]]:
                out.append(f"{abi}: `{pol['capability']}` does not forward wz-session-core/{feature}, "
                           f"so policy `{pol['id']}` could not be turned on")
        for engine, feats in sorted((engine_feats or {}).items()):
            if pol["capability"] in feats and f"wz-session-core/{feature}" not in feats[pol["capability"]]:
                out.append(f"{engine} engine: `{pol['capability']}` carries the capability's code and "
                           f"does not forward wz-session-core/{feature}, so no build of the engine "
                           f"alone turns policy `{pol['id']}` on and its tests of that value select "
                           f"nothing")
        for abi, feats in sorted((original_feats or {}).items()):
            original = ORIGINAL_OF_ABI[abi]
            own = original_policy_default(pol, original)
            if (own != pol["default"] and own != policy_values(pol)[0] and pol["capability"] in feats
                    and f"wz-session-core/{feature}" not in feats[pol["capability"]]):
                out.append(f"{abi}: `{pol['capability']}` does not forward wz-session-core/{feature}, "
                           f"and {original} runs policy `{pol['id']}` at {own}, so a build of "
                           f"{original}'s preset states a value its build refuses")
    selection = f"wz-session-core/{POLICY_SELECTION_FEATURE}"
    for abi, feats in sorted(abi_feats.items()):
        forwarding = {cid for cid in decl["caps"] if selection in feats.get(cid, [])}
        read = set(POLICY_SELECTION_CAPS) & set(feats) & set(decl["caps"])
        if forwarding != read:
            out.append(f"{abi}: the capabilities that forward {selection} are {sorted(forwarding)}, "
                       f"and the Kconfig reads {sorted(read)} as the stage after the build "
                       f"({POLICY_RUN_TIME_SELECTION})")
    return out


# The crate of the ABI that stands in for each original (`BASE_ABI`): the one whose `STANDS_IN_FOR`
# names it, which opens that original's sessions and so turns on the original's feature
# (`original_feature`) on its own dependency on the session core.
ORIGINAL_STAND_INS = {"zenoh-pico": "wz-capi-pico", "zenoh-c": "wz-capi-c", "zenoh": "wz-zenoh"}
STANDS_IN_FOR_RE = re.compile(r"\bSTANDS_IN_FOR\s*:[^=]*=\s*(?:[\w:]*::)?Original::(\w+)")


def stand_in_of(crate: str) -> tuple[str | None, list[str] | None]:
    """What `crate`'s sources say it stands in for (the variant of `Original` its `STANDS_IN_FOR`
    names, None without one) and the features its own dependency on the session core turns on
    (None without one)."""
    named = None
    for path in sorted((ROOT / "crates" / crate / "src").rglob("*.rs")):
        found = STANDS_IN_FOR_RE.search(path.read_text(encoding="utf-8"))
        if found is not None:
            named = found.group(1)
            break
    dep = workspace_dependencies(crate).get(SESSION_CORE)
    return named, (dep[3] if dep is not None else None)


def check_original_features(decl: dict, core_feats: dict,
                            stand_ins: dict[str, tuple[str | None, list[str] | None]]) -> list[str]:
    """Each original whose own build gives a policy another value than its declared default
    (`own_defaults`), against `core_feats`, the `[features]` of the crate the policies are
    generated into, and `stand_ins`, what each crate of `ORIGINAL_STAND_INS` stands in for and
    turns on of the session core (`stand_in_of`): the session core declares the original's
    feature (`original_feature`), whose generated domains keep that value, and the crate that
    stands in for the original turns it on on its own dependency line, so every build of it has
    it. Without it a build that keeps only its defaults would open the crate's sessions at the
    declared default, not at its original's own."""
    crate = LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)
    out: list[str] = []
    originals = [o for o in BASE_ABI if any(o in own_defaults(pol) for pol in decl["policies"])]
    for original in originals:
        feature = original_feature(original)
        if feature not in core_feats:
            out.append(f"{original}'s own build gives a policy its own value, and `{feature}` is no "
                       f"feature of {crate}, so no domain keeps it")
        stand_in = ORIGINAL_STAND_INS[original]
        named, feats = stand_ins.get(stand_in, (None, None))
        if named != camel(original):
            out.append(f"{stand_in} stands in for {original} by ORIGINAL_STAND_INS, and its sources "
                       f"declare no STANDS_IN_FOR of Original::{camel(original)}")
        if feats is None or feature not in feats:
            out.append(f"{stand_in}: its own dependency on {SESSION_CORE} does not turn on "
                       f"`{feature}`, so a build of it that keeps only its defaults opens its "
                       f"sessions at the declared default of each policy {original} gives its own value")
    return out


def check_limit_reader_features(decl: dict, feats: dict) -> list[str]:
    """Each feature a limit is read by (`read_by`, `read_by_feature`) against `feats`, the
    `[features]` of the crate the limit snapshots are generated into: the generated
    `READ_FROM_SNAPSHOT` reads the feature there, and a crate without it would read the limit in no
    build and refuse every statement of it."""
    crate = LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)
    return [f"limit `{lim['id']}`: it is read by `{feature}`, which is no feature of "
            f"{crate}, so no build would read the limit"
            for lim in decl["limits"]
            for feature in [limit_reader_feature(lim)] if feature and feature not in feats]


# ---------------------------------------------------------------------------------------------
# presets: resolved by the pinned Kconfig interpreter
# ---------------------------------------------------------------------------------------------


class PresetError(ValueError):
    """A preset that cannot be resolved as written: refused, never resolved in part (C9)."""


#: The platform of bx.toml this tree's runs are (bx RFC 0002, section 7): every lane is a Linux run.
BX_PLATFORM = "linux"


def bx_tools(doc: dict) -> dict:
    """The tool tables of a read bx.toml, by name: the Linux platform's (`[platform.linux.tools.<name>]`) in the
    form of platform tables, the top level's (`[tools.<name>]`) in the shorthand, which is that one platform."""
    if "platform" in doc:
        return ((doc.get("platform") or {}).get(BX_PLATFORM) or {}).get("tools") or {}
    return doc.get("tools") or {}


def tool_table_text(text: str, name: str) -> str | None:
    """The lines of bx.toml's text that are the tool `name`'s table, its header to the next one (`bx_tools`'s
    place in either form), or None when the file declares no such tool."""
    lines = text.splitlines()
    for header in (f"[platform.{BX_PLATFORM}.tools.{name}]", f"[tools.{name}]"):
        if header in lines:
            start = lines.index(header)
            end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("[")), len(lines))
            return "\n".join(lines[start:end])
    return None


def tool_entry(text: str, name: str) -> dict | None:
    """The tool `name`'s table of bx.toml's text (`tool_table_text`), read with `read_decl_toml`, or None when
    the file declares no such tool. Only the table's own lines are read: the rest of the file has shapes this
    reader refuses, and no other table bears on the tool."""
    table = tool_table_text(text, name)
    return None if table is None else bx_tools(read_decl_toml(table))[name]


def tool_prefix(entry: dict, read: Callable[[str], str]) -> pathlib.Path:
    """Where bx's tool store keeps a tool on every machine that holds it: the entry's
    `prefix_link` at the version its `version_pattern` reads in its `version_file` (each line of
    it, as bx reads it), the home directory expanded. `read` gives a file of the tree by its path.
    ValueError for an entry that names no place, or a version file that holds no version."""
    try:
        link, source, pattern = entry["prefix_link"], entry["version_file"], entry["version_pattern"]
    except KeyError as err:
        raise ValueError(f"bx.toml: the tool entry names no {err}, so its place cannot be read") from None
    found = re.search(pattern, read(source), re.MULTILINE)
    if found is None:
        raise ValueError(f"bx.toml: {source} holds no version {pattern!r} reads")
    return pathlib.Path(link.replace("{version}", found.group(1))).expanduser()


def kconfig_tool_prefix(tool: str = KCONFIG_TOOL) -> pathlib.Path | None:
    """The venv of the pinned kconfiglib in bx's tool store (`[tools.kconfiglib]` of bx.toml):
    bx places a run whose command names a script of the entry's `needed_by` only on a machine
    that holds it, and this is where such a run finds it; `KCONFIG_HOOK_TOOL` is where a git hook or
    a merge driver of the landing queue's integrator does. None in a tree without bx.toml or the
    entry."""
    if not BX_TOML.is_file():
        return None
    entry = tool_entry(BX_TOML.read_text(encoding="utf-8"), tool)
    if entry is None:
        return None
    return tool_prefix(entry, lambda path: (ROOT / path).read_text(encoding="utf-8"))


def venv_sites(venv: pathlib.Path) -> list[pathlib.Path]:
    """Where the virtual environment `venv` keeps its modules: lib/python*/site-packages on Linux and
    macOS, Lib/site-packages on Windows; none where no environment is there."""
    return sorted(venv.glob("lib/python*/site-packages")) + sorted(venv.glob("Lib/site-packages"))


def kconfiglib_module():
    """The pinned kconfiglib, from the interpreter or a venv of the machine (`kconfig_tool_prefix`,
    the runs' and then the hooks'); None if none holds it.

    scripts/provision-kconfiglib.sh installs it there, at the version and hashes
    scripts/requirements-kconfig.txt pins, for every checkout of the machine; bx-provision runs
    the same script for `[tools.kconfiglib]`. kconfiglib is pure Python, so a venv's site-packages
    (`venv_sites`) serves the interpreter that runs this tool.
    """
    try:
        return importlib.import_module("kconfiglib")
    except ImportError:
        pass
    for venv in filter(None, (kconfig_tool_prefix(tool) for tool in (KCONFIG_TOOL, KCONFIG_HOOK_TOOL))):
        for site in venv_sites(venv):
            sys.path.insert(0, str(site))
            try:
                return importlib.import_module("kconfiglib")
            except ImportError:
                sys.path.remove(str(site))
    return None


PRESET_HEADER_RE = re.compile(r"^#\s*(wz-preset|catalog|base):\s*(\S+)\s*$")


def preset_header(text: str) -> dict:
    """The `# wz-preset:`, `# catalog:` and `# base:` lines a preset opens with."""
    header: dict = {}
    for line in text.splitlines():
        m = PRESET_HEADER_RE.match(line)
        if m:
            header[m.group(1)] = m.group(2)
    return header


def check_preset_header(decl: dict, name: str, text: str) -> list[str]:
    out: list[str] = []
    header = preset_header(text)
    if header.get("wz-preset") != "1":
        out.append(f"{name}: no `# wz-preset: 1` line")
    if header.get("catalog") != str(decl["catalog_version"]):
        out.append(f"{name}: written for catalogue {header.get('catalog')!r}, the declaration is "
                   f"catalogue {decl['catalog_version']}")
    if header.get("base") not in BASE_ABI:
        out.append(f"{name}: base {header.get('base')!r} is none of {sorted(BASE_ABI)}")
    return out


def zephyr_kconfiglib_module():
    """The kconfiglib Zephyr's build runs (`$ZEPHYR_BASE/scripts/kconfig/kconfiglib.py`), loaded
    by its path under a name of its own so it never stands in for the pinned one; None if there
    is no Zephyr tree. The tree is `WZ_ZEPHYR_BASE`, then `ZEPHYR_BASE`, then the workspace the
    Zephyr lanes use (`~/zephyrproject/zephyr`)."""
    base = os.environ.get("WZ_ZEPHYR_BASE") or os.environ.get("ZEPHYR_BASE")
    path = (pathlib.Path(base) if base else pathlib.Path.home() / "zephyrproject" / "zephyr")
    path = path / "scripts" / "kconfig" / "kconfiglib.py"
    if not path.is_file():
        return None
    spec = importlib.util.spec_from_file_location("zephyr_kconfiglib", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def resolve(fragments: list[pathlib.Path], kconfiglib=None, original: str | None = None):
    """The configuration the generated Kconfig gives when `fragments` are merged in order onto
    its defaults, a later fragment overriding an earlier one, read by `kconfiglib` (the pinned
    interpreter when not given).

    The merge starts from the original the presets name in their `# base:` line: its generated
    defconfig is merged first, before any preset, so a preset says only how it differs from that
    original. Presets of two originals are one build of neither and are
    refused. `original` merges that original's defconfig with no preset (`fragments` empty).

    Strict (C9): a symbol the tree does not have, a value outside a symbol's type or range and an
    assignment its dependencies do not allow are each refused with kconfiglib's own words,
    never dropped; so is a fragment whose header names another catalogue.
    """
    kconfiglib = kconfiglib or kconfiglib_module()
    if kconfiglib is None:
        raise PresetError("kconfiglib is not installed: run scripts/provision-kconfiglib.sh")
    decl = load_decl()
    problems: list[str] = []
    bases: set[str] = set()
    for frag in fragments:
        text = frag.read_text(encoding="utf-8")
        problems += check_preset_header(decl, frag.name, text)
        bases.add(preset_header(text).get("base"))
    if len(bases) > 1:
        problems.append(f"the presets name {sorted(map(str, bases))} as their base; one build has "
                        "one original")
    if problems:
        raise PresetError("; ".join(problems))
    if fragments:
        original = bases.pop()
    if original is not None:
        fragments = [defconfig_path(original)] + list(fragments)
    kconf = kconfiglib.Kconfig(str(KCONFIG_ROOT), warn_to_stderr=False)
    # The interpreter's settings while fragments are merged are Zephyr's
    # (zephyr/scripts/kconfig/kconfig.py): an assignment to a symbol the tree does not have is
    # reported, and a later fragment overriding an earlier one is the merge, not a mistake.
    kconf.warn_assign_undef = True
    kconf.warn_assign_override = False
    kconf.warn_assign_redun = False
    for frag in fragments:
        kconf.load_config(str(frag), replace=False)
    problems = [w.strip() for w in kconf.warnings]
    # And Zephyr's two checks after the merge, here errors: a symbol with no prompt cannot be
    # assigned, and an assigned value must be the value the symbol got (a `select`, a
    # dependency or a range can each keep it from taking).
    for sym in kconf.unique_defined_syms:
        if sym.user_value is None or sym.choice:
            continue
        if not any(node.prompt for node in sym.nodes):
            problems.append(f"{sym.name} is assigned but has no prompt; it is not user-configurable")
            continue
        wanted = (kconfiglib.TRI_TO_STR[sym.user_value]
                  if sym.type in (kconfiglib.BOOL, kconfiglib.TRISTATE) else sym.user_value)
        if wanted != sym.str_value:
            problems.append(f"{sym.name} was assigned the value '{wanted}' but got the value "
                            f"'{sym.str_value}'")
    if problems:
        raise PresetError("; ".join(problems))
    problems = derive_limits(decl, kconf)
    if problems:
        raise PresetError("; ".join(problems))
    return kconf


def derive_limits(decl: dict, kconf) -> list[str]:
    """Hold each derived limit (`[limit.derived]`) of a merged configuration to its floor, read from
    the values the configuration gives what it is derived from: a value a fragment states under
    the floor is a problem, and a value nothing states is raised to the floor. Kconfig has no
    arithmetic, so its default of the limit is the floor at the defaults (and under the pico preset
    switch, at the presets) of what it is derived from, and this is where a configuration that
    states those otherwise gets the limit they make. A limit whose symbol has no value (its
    `read_by` capability is off) is read nowhere and is left alone."""
    by_id = {lim["id"]: lim for lim in decl["limits"]}
    problems: list[str] = []
    for lim in decl["limits"]:
        if "derived" not in lim:
            continue
        sym = kconf.syms[lim["kconfig"]]
        if not sym.str_value:
            continue
        floor = derived_floor(lim, lambda lid: resolved_limit(kconf, by_id[lid]))
        value = int(sym.str_value)
        if value >= floor:
            continue
        sources = derivation_words(lim, lambda lid: resolved_limit(kconf, by_id[lid]))
        if sym.user_value is not None:
            problems.append(f"{sym.name} is stated as {value}, under {floor}, the least it holds: "
                            f"{sources}, plus {lim['derived']['plus']}")
        elif not sym.set_value(str(floor)) or sym.str_value != str(floor):
            problems.append(f"{sym.name} cannot take {floor}, the least it holds ({sources}, plus "
                            f"{lim['derived']['plus']})")
    return problems


def resolved_caps(decl: dict, kconf) -> set[str]:
    return {cid for cid, cap in decl["caps"].items() if kconf.syms[cap["kconfig"]].tri_value == 2}


def resolved_limit(kconf, lim: dict) -> int:
    """The value a resolved configuration gives `lim`. The symbol of a limit read by a capability
    the configuration turns off (`read_by`) has no value, its `depends on` not holding, and the
    limit is the declared default, what its build reads with nothing stated."""
    text = kconf.syms[lim["kconfig"]].str_value
    return int(text) if text else lim["default"]


def resolved_limit_env(decl: dict, kconf) -> list[str]:
    """`WZ_LIMIT_<NAME>=<value>` for every limit the configuration sets off its default, and for
    every limit with a pico preset, whose default is not one in every build the configuration
    names (`built_limit_values`); a limit whose symbol the configuration gives no value states
    nothing."""
    out: list[str] = []
    for lim in decl["limits"]:
        value = resolved_limit(kconf, lim)
        if value != lim["default"] or "pico_preset" in lim:
            out.append(f"{lim['kconfig']}={value}")
    return out


def resolved_policy(kconf, pol: dict) -> str:
    """The value a configuration gives a policy: `on` or `off` for a bool, the chosen value's id
    for a choice. A policy whose `depends on` does not hold (a capability it turns on that the
    configuration lacks) has no value set and is its first, upstream's: a bool's `off`, a
    choice's first, as a build without the code has it alone."""
    if pol["kind"] == "bool":
        return "on" if kconf.syms[pol["kconfig"]].tri_value == 2 else "off"
    for value in pol["choices"]:
        if kconf.syms[f"{pol['kconfig']}_{snake(value).upper()}"].tri_value == 2:
            return value
    choice = kconf.named_choices.get(pol["kconfig"])
    if choice is not None and choice.visibility == 0:
        return policy_values(pol)[0]
    raise PresetError(f"policy {pol['id']} has no value chosen")


def resolved_policy_domain(kconf, pol: dict) -> list[str]:
    """The values of `pol` a configuration leaves selectable after the build: those whose
    allowance (`policy_domain_kconfig`) is `y`."""
    return [value for value in policy_values(pol)
            if kconf.syms[policy_allows_symbol(pol, value)].tri_value == 2]


def policy_env_value(pol: dict, value: str, unstated: str) -> str | None:
    """What the environment of a build states of `pol` for a configuration that gives it `value`,
    where the build runs it at `unstated` when its environment states none: nothing where both
    are the policy's `default`, so a configuration that sets no policy builds as it did, and the
    value itself otherwise, also where it is the default, so the build runs the
    configuration's value whatever it would run unstated. The one rule of every route from a
    configuration to a build's environment (`resolved_policy_env`, `policy_env_cmake`)."""
    return None if value == pol["default"] == unstated else value


def resolved_policy_env(decl: dict, kconf, abi: str, features: list[str]) -> list[str]:
    """`WZ_POLICY_<NAME>=<value>` for every policy the configuration sets off its default or off the
    value the build of `abi` with `features` runs it at where its environment states none
    (`unstated_policy_value`: its original's own value, which a carried policy keeps where the
    build has the capability; `policy_env_value`), each followed by `WZ_POLICY_<NAME>_ALLOWS_<VALUE>=off` for every
    value the configuration leaves out of its domain and `=on` for every other value a fragment
    assigns its allowance, so a configuration that narrows nothing states no allowance. The value
    reaches the build whenever the build would run another one unstated, so the library states
    the configuration's value, as the statement the configuration gives does
    (`statement_route_findings`). An assigned `on` is what keeps a value
    on a target with no operating system, or in a build where nothing selects a policy, where an
    unstated allowance keeps the default alone (`policy_defaults_only`); the default's own
    allowance has no prompt and is never assigned. A
    domain without the policy's value is refused, as the build would refuse it on either target."""
    return policy_env(
        decl, kconf,
        lambda pol: kconf.syms[policy_carrier_symbol(decl, pol)].tri_value == 2,
        lambda pol, allows: unstated_policy_value(pol, abi, features, allows))


def policy_env(decl: dict, kconf, carries: Callable[[dict], bool],
               unstated: Callable[[dict, dict[str, str]], str]) -> list[str]:
    """The policy environment of one build of a configuration (`resolved_policy_env`,
    `linked_policy_env`): for each policy the build carries (`carries`, asked only of a policy
    a capability carries), its value by `policy_env_value` over the value the build runs it at
    unstated (`unstated`, given the policy and the allowances stated of it), and its allowances.
    A policy the build does not carry is not stated: the build has only its first value, and
    a statement of any other would be refused there, so the value and the allowances of a policy
    reach a build by one rule, over what that build carries."""
    out: list[str] = []
    for pol in decl["policies"]:
        value = resolved_policy(kconf, pol)
        if "capability" in pol and not carries(pol):
            continue
        allows: dict[str, str] = {}
        domain = resolved_policy_domain(kconf, pol)
        for v in policy_values(pol):
            symbol = policy_allows_symbol(pol, v)
            if v not in domain:
                # No build allows `package` unasked, so a configuration that leaves it out states
                # nothing of it.
                if v != PACKAGE_VALUE:
                    allows[symbol] = "off"
            elif v != value and kconf.syms[symbol].user_value == 2:
                allows[symbol] = "on"
        # What the build runs unstated is asked only of the default: another is stated whatever it
        # would be, and its allowances may leave the default out, where a build that stated no
        # value would be refused.
        unstated_value = unstated(pol, allows) if value == pol["default"] else value
        try:
            stated = policy_env_value(pol, value, unstated_value)
        except ValueError as exc:
            raise PresetError(str(exc)) from exc
        env = {} if stated is None else {pol["kconfig"]: stated}
        env.update(allows)
        try:
            policy_domain(pol, env)
            policy_domain(pol, env, no_os=True)
        except ValueError as exc:
            raise PresetError(str(exc)) from exc
        out += [f"{name}={text}" for name, text in env.items()]
    return out


def linked_session_core(crate: str, features: list[str]) -> set[str]:
    """The capabilities whose code the session core carries in a build of `crate` with `features`
    and no defaults, which links the session core for itself (the split form's additional library):
    each whose `carries-<id>` that build turns on, as Cargo resolves it (`features_turned_on`): one it does
    not carry is stated nothing, and one whose code runs is never left unstated. A build that
    reaches an original's feature
    (`original_feature`) opens at that original's values, which no rule of a linked build states,
    and is refused."""
    # The crate itself is entered with no feature, so its fixed dependencies count with none named.
    reached = {feature for of, feature in features_turned_on(crate, ["", *features]) if of == SESSION_CORE}
    originals = sorted(f for f in reached if f.startswith(ORIGINAL_FEATURE_PREFIX))
    if originals:
        raise ValueError(f"{crate} turns on {', '.join(originals)} of {SESSION_CORE}: a crate that "
                         "links the session core beside a library stands in for no original")
    return {f.removeprefix(CARRIER_FEATURE_PREFIX) for f in reached if f.startswith(CARRIER_FEATURE_PREFIX)}


def linked_policy_env(decl: dict, kconf, carries: set[str]) -> list[str]:
    """The policy environment of a crate built beside a configuration's library that links the
    session core for itself, carrying the capabilities `carries` (`linked_session_core`): each
    policy at the configuration's value, by the rule of the library's own build (`policy_env`),
    over what that crate carries and the value it runs unstated, the build default, as it stands in
    for no original. So the two builds run every policy both carry at one value, and the crate is
    told nothing of a policy whose code it has not."""
    return policy_env(decl, kconf, lambda pol: pol["capability"] in carries,
                      lambda pol, _allows: pol["default"])


def linked_route_findings(decl: dict, kconf, carries: set[str], env: dict[str, str]) -> list[str]:
    """Where the environment `env` of a crate that links the session core for itself, carrying
    `carries`, would not build or would run a policy it carries at another value than the
    configuration's (`linked_policy_env` writes the one that does neither): a value or an
    allowance of a policy it does not carry other than its first value, which its build refuses, a
    domain without the value its build runs, and a value other than the configuration's."""
    out: list[str] = []
    for pol in decl["policies"]:
        names = {pol["kconfig"]} | {policy_allows_symbol(pol, v) for v in policy_values(pol)}
        own = {k: v for k, v in env.items() if k in names}
        carried = "capability" not in pol or pol["capability"] in carries
        built = own.get(pol["kconfig"], built_default(pol, carried))
        try:
            policy_domain(pol, own, carried=carried)
        except ValueError as exc:
            out.append(str(exc))
            continue
        if not carried and built != policy_values(pol)[0]:
            out.append(f"policy {pol['id']} is {built} in a build without capability {pol['capability']}")
        elif carried and built != resolved_policy(kconf, pol):
            out.append(f"policy {pol['id']} is {resolved_policy(kconf, pol)} in the configuration and "
                       f"{built} in the build of a crate that links the session core for itself")
    return out


def linked_build_env(decl: dict, kconf, crate: str, features: list[str]) -> list[str]:
    """The environment `crate`, built with `features` and linking the session core for itself, is
    built in beside the configuration `kconf`: the configuration's limits, and each policy as that
    crate's own session core carries it (`linked_session_core`, `linked_policy_env`). A test of a
    crate under a library's configuration takes this and not the library's own environment, which
    states the values of the capabilities the library carries and which a build without their code
    refuses. Held as the split form's additional library is (`linked_route_findings`)."""
    try:
        carries = linked_session_core(crate, features)
    except (KeyError, ValueError) as exc:
        raise PresetError(str(exc)) from exc
    env = resolved_limit_env(decl, kconf) + linked_policy_env(decl, kconf, carries)
    findings = linked_route_findings(decl, kconf, carries, env_of_lines(env))
    if findings:
        raise PresetError(f"{crate}: " + "; ".join(findings))
    return env


# The original whose default build an ABI's build is when it names no preset.
ORIGINAL_OF_ABI = {abi: original for original, abi in BASE_ABI.items()}


def stand_in_session_core(crate: str, features: list[str], original: str) -> set[str]:
    """The capabilities whose code the session core carries in a build of `crate` with `features`
    and no defaults that stands in for `original` (turns on its `original-<original>` of the
    session core), as Cargo resolves that build (`features_turned_on`). A build that does not turn that
    feature on stands in for no such original, and is refused."""
    reached = {feature for of, feature in features_turned_on(crate, ["", *features]) if of == SESSION_CORE}
    if ORIGINAL_FEATURE_PREFIX + original not in reached:
        raise ValueError(f"{crate} with {features or 'no feature'} does not turn on "
                         f"{ORIGINAL_FEATURE_PREFIX}{original} of {SESSION_CORE}: it stands in for no "
                         f"{original}")
    return {f.removeprefix(CARRIER_FEATURE_PREFIX) for f in reached if f.startswith(CARRIER_FEATURE_PREFIX)}


def stand_in_build_env(decl: dict, kconf, abi: str, crate: str, features: list[str]) -> list[str]:
    """The environment `crate`, built with `features` and standing in for the original of `abi`
    on an engine other than the ABI's own build, is built in under the configuration `kconf`: the
    configuration's limits, and each policy that crate's session core carries
    (`stand_in_session_core`) by the rule of the ABI's own build (`policy_env`), over the value
    the crate runs it at unstated, its original's own where it carries the capability
    (`unstated_policy_value`). The ABI's own environment states the value of every capability the
    ABI's build carries, which a build without that code refuses; such a crate is told nothing of a
    policy whose code it has not, and runs its first value, the one it has."""
    try:
        carries = stand_in_session_core(crate, features, ORIGINAL_OF_ABI[abi])
    except (KeyError, ValueError) as exc:
        raise PresetError(str(exc)) from exc
    return carried_build_env(decl, kconf, abi, carries)


def carried_build_env(decl: dict, kconf, abi: str, carries: set[str]) -> list[str]:
    """The environment of a build standing in for the original of `abi` under `kconf` whose session
    core carries the capabilities `carries` (`stand_in_build_env`, given what it carries)."""
    have = sorted(carries)
    return resolved_limit_env(decl, kconf) + policy_env(
        decl, kconf, lambda pol: pol["capability"] in carries,
        lambda pol, allows: unstated_policy_value(pol, abi, have, allows))


def stand_in_domain_findings(decl: dict, abi: str, carries: set[str], env: dict[str, str]) -> list[str]:
    """Where a build standing in for the original of `abi`, whose session core carries the
    capabilities `carries`, stops in the environment `env`: a policy whose default there falls
    outside the domain that build allows, or whose value or allowance is stated of code the build
    does not carry (`policy_domain`, as `default_is_allowed` of the generated module refuses it at
    compile time). The build says this only by failing to compile, after a lane has spent a build
    on it; this says it of the environment alone."""
    have = set(carries)
    no_os = statement_platform(abi, have) != "host"
    selects = statement_selects(abi, have)
    findings: list[str] = []
    for pol in decl["policies"]:
        carried = pol.get("capability") is None or pol["capability"] in have
        try:
            policy_domain(pol, env, no_os, selects, carried, (ORIGINAL_OF_ABI[abi],))
        except ValueError as exc:
            findings.append(str(exc))
    return findings


def stand_in_builds() -> list[tuple[str, str, list[str]]]:
    """The builds a lane resolves with `--resolve-stand-in-env`, as (ABI, crate, features): the
    family's zenoh of the cooperative arm of pico-compare.sh's Rust examples (`parity_stand_in_env`),
    with the features its examples package builds (`z8_upstream_suite.examples_zenoh_features`)."""
    import z8_upstream_suite

    return [("core", "wz-zenoh", z8_upstream_suite.examples_zenoh_features("coop"))]


def stand_in_build_findings(decl: dict) -> list[str]:
    """Of each build of `stand_in_builds`, under its original's own configuration, what
    `stand_in_domain_findings` finds of the environment `stand_in_build_env` gives it, judged
    against what that build carries as Cargo resolves it."""
    findings: list[str] = []
    for abi, crate, features in stand_in_builds():
        name = f"{crate} with {','.join(features)}"
        try:
            carries = stand_in_session_core(crate, features, ORIGINAL_OF_ABI[abi])
            env = env_of_lines(stand_in_build_env(decl, configuration_of(abi, []), abi, crate, features))
        except (PresetError, KeyError, ValueError) as exc:
            findings.append(f"{name}: {exc}")
            continue
        findings += [f"{name}: {finding}" for finding in stand_in_domain_findings(decl, abi, carries, env)]
    return findings


def comparison_profile_findings(decl: dict, profile: pathlib.Path | None = None) -> list[str]:
    """Where the host comparison's profile (`COMPARISON_PROFILE`, or a copy of it at `profile`) is not
    the one build every figure measured with it is of. It is written as its difference from
    zenoh-c's defconfig, so a capability that defconfig turns on joins the build unless the profile
    turns it off."""
    name, want = COMPARISON_PROFILE
    try:
        have = features_for(decl, BASE_ABI["zenoh-c"],
                            resolved_caps(decl, resolve([profile or PROFILES / f"{name}.conf"])))
    except PresetError as exc:
        return [f"{name}: {exc}"]
    return ([f"{name}: builds `{feat}`, which the build it measures has not: turn its capability off there"
             for feat in have if feat not in want]
            + [f"{name}: builds no `{feat}`, which the build it measures has" for feat in want if feat not in have])


def session_profiles_env(value: str) -> list[str]:
    """The environment that hands the session core's build the session profiles a configuration
    names (`SESSION_PROFILES_SYMBOL`, `value`): a file of them, or a directory whose files of them
    are each file in it whose name ends in `.toml`, which the build reads in the byte order of the
    names. None where it names none, an absolute path as it is, and a path from the repository's
    root as one from the crate's own directory, which is how its build script reads it, on
    whichever machine the tree is built. A relative path that leaves the repository, one that is
    no file or directory, and a directory that holds no file of profiles are refused, so a build
    never declares profiles from anything other than what its configuration names."""
    if not value:
        return []
    if pathlib.PurePosixPath(value).is_absolute() or pathlib.PureWindowsPath(value).is_absolute():
        named, found = value, pathlib.Path(value)
    else:
        relative = pathlib.PurePosixPath(value)
        found = ROOT / relative
        # Where the path lands, not how it is spelled: a step up that comes back stays inside.
        if not found.resolve().is_relative_to(ROOT.resolve()):
            raise PresetError(f"{SESSION_PROFILES_SYMBOL} names `{value}`, which leaves the repository")
        named = str(pathlib.PurePosixPath(*[".."] * len(SESSION_PROFILES_CRATE.parts), relative))
    if found.is_dir():
        if not any(entry.is_file() and entry.name.endswith(".toml") for entry in found.iterdir()):
            raise PresetError(f"{SESSION_PROFILES_SYMBOL} names `{value}`, a directory that holds no "
                              "`.toml` file of profiles")
    elif not found.is_file():
        raise PresetError(f"{SESSION_PROFILES_SYMBOL} names `{value}`, which is no file or directory")
    return [f"{SESSION_PROFILES_SYMBOL}={named}"]


def package_slot_args(value: str) -> list[str]:
    """The cargo arguments that put the package's crate a configuration names (`PACKAGE_SLOT_SYMBOL`,
    `value`) in the place of the slot: none where it names none, else the patch of the slot's path
    source, which cargo names by its `file://` URL (docs/design/package-extension-points.md,
    section 2). Both places are this tree's on this machine, so the arguments are for a cargo run
    here. A relative path that leaves the repository, or a directory that holds no Cargo.toml, is
    refused."""
    if not value:
        return []
    if pathlib.PurePosixPath(value).is_absolute() or pathlib.PureWindowsPath(value).is_absolute():
        found = pathlib.Path(value)
    else:
        if ".." in pathlib.PurePosixPath(value).parts:
            raise PresetError(f"{PACKAGE_SLOT_SYMBOL} names `{value}`, which leaves the repository")
        found = ROOT / value
    if not (found / "Cargo.toml").is_file():
        raise PresetError(f"{PACKAGE_SLOT_SYMBOL} names `{value}`, which holds no Cargo.toml")
    slot = (ROOT / "crates" / PACKAGE_SLOT_CRATE).as_uri()
    return ["--config", f'patch."{slot}".{PACKAGE_SLOT_CRATE}.path="{found.as_posix()}"']


def resolved_package_slot(kconf) -> str:
    """The package's crate a resolved configuration names: empty where it names none, or where its
    tree has no such symbol (an image's own Kconfig)."""
    sym = kconf.syms.get(PACKAGE_SLOT_SYMBOL)
    return sym.str_value if sym is not None else ""


def resolved_session_profiles(kconf) -> str:
    """The file of session profiles a resolved configuration names: empty where it names none, or
    where its tree has no such symbol (an image's own Kconfig)."""
    sym = kconf.syms.get(SESSION_PROFILES_SYMBOL)
    return sym.str_value if sym is not None else ""


def resolved_build(decl: dict, abi: str, kconf) -> tuple[list[str], list[str]]:
    """The whole build a resolved configuration names for `abi`: the cargo arguments of its
    capabilities on the engine it chose, and the `WZ_LIMIT_` and `WZ_POLICY_` environment cargo
    runs under, with the file of the session profiles it declares (`session_profiles_env`). The
    one place a configuration becomes a build: the limits, the policies and the profiles reach the
    code only through the environment (`option_env!`, the session core's build script), so a path
    that took the arguments alone would build the configuration's capabilities at the host defaults
    of every build constant."""
    features = resolved_features(decl, abi, kconf)
    return (cargo_args_of(features).split() + package_slot_args(resolved_package_slot(kconf)),
            resolved_limit_env(decl, kconf) + resolved_policy_env(decl, kconf, abi, features)
            + session_profiles_env(resolved_session_profiles(kconf)))


def configuration_of(abi: str, presets: list[pathlib.Path]):
    """The resolved configuration of the build of `abi` the presets name, or with none of its
    original's defconfig alone: a build that names no preset is the ABI's own preset, never the
    host defaults of its limits. A caller that needs the feature list as well as the build reads
    it from this same configuration (`resolved_features`)."""
    return resolve(presets) if presets else resolve([], original=ORIGINAL_OF_ABI[abi])


def with_capabilities(decl: dict, kconf, turn_on: list[str]):
    """`kconf` with each capability of `turn_on` turned on, as a line `CONFIG_<symbol>=y` merged
    after every preset would turn it on: what it selects comes with it. A capability the declaration
    does not have, or one the configuration's dependencies keep off, is refused, never dropped (C9)."""
    problems: list[str] = []
    for cid in turn_on:
        cap = decl["caps"].get(cid)
        if cap is None:
            problems.append(f"`{cid}` is no capability of the declaration")
            continue
        sym = kconf.syms[cap["kconfig"]]
        sym.set_value(2)
        if sym.tri_value != 2:
            problems.append(f"{cap['kconfig']} was turned on but got the value '{sym.str_value}'")
    if problems:
        raise PresetError("; ".join(problems))
    return kconf


def build_of(decl: dict, abi: str, presets: list[pathlib.Path],
             turn_on: list[str] | None = None) -> tuple[list[str], list[str]]:
    """The build of `abi` the presets name (`resolved_build` of `configuration_of`), with the
    capabilities of `turn_on` turned on over it (`with_capabilities`)."""
    return resolved_build(decl, abi, with_capabilities(decl, configuration_of(abi, presets), turn_on or []))


# The conformance statement of one build, in the
# sense of an implementation conformance statement (ISO/IEC 9646-7): what the build exports and
# the value of every limit and policy it was built with, in the declaration's vocabulary, so
# that whoever tests the build reads what it is from the build's own configuration instead of
# from a hand-kept copy that can disagree with it.
STATEMENT_FORMAT = "conformance-statement"
# 2 (2026-11-07): `arm`, the layout switches that are not capabilities, joined the identity; a
# version-1 digest could not tell two zenoh-c drop-ins of different type layouts apart.
# 3 (2026-11-14): `engine` and `platform` joined the identity; a version-2 digest could not tell
# a pico build on the tokio engine from one on the cooperative engine, or a host library from a
# Zephyr one, when their capabilities were the same, and those builds run differently.
# 4 (2026-12-04): the format took a neutral name, since a consumer's package ships the statement and
# no shipped file names the core; a version-3 statement's format word was the core's.
STATEMENT_FORMAT_VERSION = 4

# The features that build a library for a platform other than a host, each with the platform's
# word in the statement; a build that names none is a host's.
STATEMENT_PLATFORM_FEATURES = (("os-zephyr", "zephyr"),)


def statement_engine(abi: str, have: set[str] | frozenset[str] = frozenset()) -> str:
    """The engine a build of `abi` runs its sessions on: each C ABI's one engine, the cooperative
    one (docs/capi-pico-on-coop-engine.md, docs/design/tokio-engine-exit.md T5), whatever its
    features `have`; the tokio one for the core."""
    if abi in ("pico", "c"):
        return "coop"
    return "tokio"


def statement_platform(abi: str, have: set[str]) -> str:
    """The platform a build of `abi` with the features `have` is a library for."""
    if abi == "pico":
        for feature, platform in STATEMENT_PLATFORM_FEATURES:
            if feature in have:
                return platform
    return "host"


def arm_switches(decl: dict, abi: str) -> list[str]:
    """The features of `abi`'s crate that select which arm of its C type layouts the library is,
    and are not capabilities: the zenoh-c rows that a header macro selects (`drop_in_arm`). They
    change the size of the types a program allocates, so a build is not stated without them.
    Every layout switch of the pico ABI is a capability (`multi-thread`, `unstable-api`, the
    local planes, `admin-space`), so its list is empty, and so is the core's."""
    if abi != "c":
        return []
    return [row["anchor"].removeprefix(ZENOH_C_DROP_IN) for row in decl["switches"]
            if row.get("original") == "zenoh-c" and "macro" in row]


def conformance_statement(decl: dict, abi: str, features: list[str], limits: dict[str, int],
                          policies: dict[str, str], derived_from: dict) -> dict:
    """The conformance statement of a build of `abi` whose cargo features are `features`.

    A capability is supported when its feature is in the list, so a list that a later step has
    changed (the cooperative engine's, which leaves out what it does not carry) states
    what that build has, not what its configuration asked for. Every capability the ABI exports
    is listed, supported or not, every layout switch of the ABI (`arm_switches`) on or off,
    every limit with its value and every policy with its value: a statement that left out what
    is off could not be told from one that never asked.

    `digest` identifies the build by what it states: the ABI, the catalogue and every value, and
    nothing of where they were read from, so two routes to the same build give the same digest
    and a build that differs in one value gives another.
    """
    have = set(features)
    body = {
        "format": STATEMENT_FORMAT,
        "format_version": STATEMENT_FORMAT_VERSION,
        "catalog_version": decl["catalog_version"],
        "abi": abi,
        "engine": statement_engine(abi, have),
        "platform": statement_platform(abi, have),
        "arm": [{"id": switch, "on": switch in have} for switch in arm_switches(decl, abi)],
        "capabilities": [{"id": cid, "supported": cid in have} for cid in decl["order"]
                         if abi in decl["caps"][cid]["abis"]],
        "limits": [{"id": lim["id"], "value": limits[lim["id"]], "default": lim["default"]}
                   for lim in decl["limits"]],
        # What the original's own build with this build's capabilities runs: its own value, or
        # the default of a policy whose capability the build lacks (`own_build_policy_value`).
        "policies": [{"id": pol["id"], "value": policies[pol["id"]],
                      "upstream": own_build_policy_value(pol, ORIGINAL_OF_ABI[abi], have)}
                     for pol in decl["policies"]],
    }
    # The ABI's protocol facts: fixed by the ABI and the catalogue version, which the digest
    # already covers, so they are stated beside the body and left out of what is hashed.
    facts = [{"id": f["id"], "value": f[abi]} for f in decl.get("facts", []) if abi in f]
    return {**body, "facts": facts, "derived_from": derived_from,
            "digest": statement_digest(body)}


def policy_values(pol: dict) -> list[str]:
    """The values a policy may take: its choices, or `off` and `on` for a bool."""
    return list(pol["choices"]) if pol["kind"] == "choice" else ["off", "on"]


def statement_selects(abi: str, have: set[str]) -> bool:
    """Whether a build of `abi` with the features `have` selects a policy after it (the session
    core's `POLICY_SELECTION_FEATURE`): every build of the zenoh-c ABI and the core, whose sessions
    open from a zenoh document on either engine (the open plan, which takes the session core's
    defaults), and a pico build with a capability among `POLICY_SELECTION_CAPS`."""
    return abi != "pico" or bool(set(POLICY_SELECTION_CAPS) & have)


def unstated_policy_value(pol: dict, abi: str, features: list[str], env: dict[str, str]) -> str:
    """The value a build of `abi` with `features` runs `pol` at where its environment `env`
    states none: the own value of the original the ABI stands in for (`original_policy_default`)
    where the build's domain holds it (`policy_domain`), which keeps it in every build of the
    ABI unless its allowance leaves it out or the build lacks its capability, as its sessions open
    at it (`SessionPolicy::of_original`); else the declared default, folded to the first value
    where the build lacks the policy's capability (`built_default`)."""
    have = set(features)
    carried = pol.get("capability") is None or pol["capability"] in have
    if not carried:
        return built_default(pol, carried)
    own = original_policy_default(pol, ORIGINAL_OF_ABI[abi])
    if own == pol["default"]:
        return own
    no_os = statement_platform(abi, have) != "host"
    domain = policy_domain(pol, {k: v for k, v in env.items() if k != pol["kconfig"]}, no_os,
                           statement_selects(abi, have), carried, (ORIGINAL_OF_ABI[abi],))
    return own if own in domain else pol["default"]


def env_statement(decl: dict, abi: str, features: list[str], env: dict[str, str],
                  derived_from: dict) -> dict:
    """The conformance statement of a cargo build of `abi` with `features` on, run in an
    environment that states `env`: each limit by its `WZ_LIMIT_*` there and each policy by its
    `WZ_POLICY_*`, else the limit's default and the value the build runs a policy at unstated
    (`unstated_policy_value`). It is the build `wz-conformance-build` states from inside the build
    script, and it refuses what that refuses:
    a limit that is not decimal digits or exceeds 64 bits and a policy value outside its choices;
    and, as the session core's build refuses it, a value other than the first of a policy whose
    capability the build does not have. It also refuses a name the declaration does not read. Both sides would ignore such a name, so
    a case built to state it would state nothing. A policy's allowance
    (`WZ_POLICY_<NAME>_ALLOWS_<VALUE>`, which `resolved_policy_env` writes) is read: it decides
    whether the build's domain keeps its original's own value."""
    limits = {lim["kconfig"]: lim for lim in decl["limits"]}
    policies = {pol["kconfig"]: pol for pol in decl["policies"]}
    allowances = {policy_allows_symbol(pol, value) for pol in decl["policies"] for value in policy_values(pol)}
    core = {ZENOH_LIMITS_STATED_BY: "0", PICO_LIMITS_STATED_BY: "1" if abi == "pico" else "0"}
    # The file of the session profiles the build declares is read by the session core's build and
    # states no limit or policy of the build itself: a session takes a profile's values only when it
    # names the profile at its open.
    unknown = sorted(set(env) - limits.keys() - policies.keys() - allowances - core.keys()
                     - {SESSION_PROFILES_SYMBOL})
    if unknown:
        raise ValueError(f"{', '.join(unknown)}: not a limit or policy the declaration reads")
    for name, text in env.items():
        if name in core:
            if text not in ("0", "1"):
                raise ValueError(f"{name} is neither `0` nor `1` ({text})")
            core[name] = text
            continue
        if name in allowances and text not in ("on", "off"):
            raise ValueError(f"a WZ_POLICY_*_ALLOWS_* value is neither `on` nor `off` ({name}={text})")
        if name in limits and not (text.isascii() and text.isdigit() and int(text) < 1 << 64):
            raise ValueError(f"a WZ_LIMIT_* value is not a 64-bit decimal number ({name}={text})")
        if name in policies and text not in policy_values(policies[name]):
            raise ValueError(f"a WZ_POLICY_* value is not one of its policy's choices ({name}={text}; "
                             f"{policy_values(policies[name])})")
        carried = policies.get(name, {}).get("capability")
        if carried is not None and carried not in features and text != policy_values(policies[name])[0]:
            raise ValueError(f"{name}={text} turns on what capability {carried} carries, which the "
                             "build does not have")
    # A platform other than the host is a target with no operating system, as for a policy's domain.
    return conformance_statement(
        decl, abi, features,
        built_limit_values(decl["limits"],
                           {lim["id"]: int(env[lim["kconfig"]]) for lim in decl["limits"]
                            if lim["kconfig"] in env},
                           pico=core[PICO_LIMITS_STATED_BY] == "1",
                           zenoh=core[ZENOH_LIMITS_STATED_BY] == "1",
                           no_os=statement_platform(abi, set(features)) != "host"),
        {pol["id"]: (env[pol["kconfig"]] if pol["kconfig"] in env
                     else unstated_policy_value(pol, abi, features, env))
         for pol in decl["policies"]},
        derived_from)


def statement_digest(body: dict) -> str:
    """SHA-256 over the canonical JSON of what a statement says the build is: its format, ABI,
    catalogue, each layout switch's state, and each capability's support and each limit's and
    policy's value. The defaults beside the values are the catalogue's, which `catalog_version`
    already names."""
    identity = {
        "format": body["format"],
        "format_version": body["format_version"],
        "catalog_version": body["catalog_version"],
        "abi": body["abi"],
        "engine": body["engine"],
        "platform": body["platform"],
        "arm": [[a["id"], a["on"]] for a in body["arm"]],
        "capabilities": [[c["id"], c["supported"]] for c in body["capabilities"]],
        "limits": [[x["id"], x["value"]] for x in body["limits"]],
        "policies": [[p["id"], p["value"]] for p in body["policies"]],
    }
    canonical = json.dumps(identity, sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    return "sha256:" + hashlib.sha256(canonical.encode("ascii")).hexdigest()


# What a size row of a library is held to (`pico_host_ceiling.BUILD_DIGEST`): not the statement's
# `digest`, which names every capability, limit and policy of the catalogue, so that an entry the
# catalogue gains off moves it, but what the build compiles: its ABI, engine and platform, the layout
# switches and capabilities on, each limit at another value than the catalogue's default and each
# policy at another value than the original's own build of the same capabilities runs (the
# statement's `upstream`). An entry the catalogue gains off, at its default or at the original's own
# value leaves it as it was; one turned on, or set to another value, is another build.
BUILD_DIGEST_FORMAT = "build-inputs"
BUILD_DIGEST_FORMAT_VERSION = 1


def build_digest(statement: dict) -> str:
    """SHA-256 over the canonical JSON of what the build `statement` states compiles (above)."""
    identity = {
        "format": BUILD_DIGEST_FORMAT,
        "format_version": BUILD_DIGEST_FORMAT_VERSION,
        "abi": statement["abi"],
        "engine": statement["engine"],
        "platform": statement["platform"],
        "arm": sorted(a["id"] for a in statement["arm"] if a["on"]),
        "capabilities": sorted(c["id"] for c in statement["capabilities"] if c["supported"]),
        "limits": sorted([x["id"], x["value"]] for x in statement["limits"] if x["value"] != x["default"]),
        "policies": sorted([p["id"], p["value"]] for p in statement["policies"]
                           if p["value"] != p["upstream"]),
    }
    canonical = json.dumps(identity, sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    return "sha256:" + hashlib.sha256(canonical.encode("ascii")).hexdigest()


def resolved_statement(decl: dict, abi: str, kconf, derived_from: dict) -> dict:
    """The conformance statement of the `abi` build a resolved configuration gives."""
    return conformance_statement(
        decl, abi, resolved_features(decl, abi, kconf),
        {lim["id"]: resolved_limit(kconf, lim) for lim in decl["limits"]},
        {pol["id"]: resolved_policy(kconf, pol) for pol in decl["policies"]},
        derived_from)


def env_of_lines(lines: list[str]) -> dict[str, str]:
    """`NAME=value` lines (`resolved_build`'s environment) as a mapping."""
    return dict(line.split("=", 1) for line in lines)


def statement_route_findings(decl: dict, abi: str, features: list[str], kconf,
                             env: dict[str, str]) -> list[str]:
    """Where the statement a configuration gives of the build of `abi` with `features` (its
    resolved limits and policies, as `resolved_statement` writes them into a package) and the
    statement that build gives itself from the environment `env` the configuration hands it
    (`env_statement`, as `wz-conformance-build` states it inside the build script and the
    library answers it) disagree: a limit or a policy each route gives another value. A package
    whose statement is the first and whose library answers the second is refused by its own
    check, so every configuration that becomes a build has one statement."""
    stated = conformance_statement(decl, abi, features,
                                   {lim["id"]: resolved_limit(kconf, lim) for lim in decl["limits"]},
                                   {pol["id"]: resolved_policy(kconf, pol) for pol in decl["policies"]},
                                   {})
    try:
        built = env_statement(decl, abi, features, env, {})
    except ValueError as exc:
        return [f"the build's environment is refused: {exc}"]
    out: list[str] = []
    for kind in ("limits", "policies"):
        for mine, theirs in zip(stated[kind], built[kind]):
            if mine["value"] != theirs["value"]:
                out.append(f"{kind[:-1] if kind == 'limits' else 'policy'} {mine['id']} is "
                           f"{mine['value']} in the configuration's statement and {theirs['value']} "
                           "in the one its build gives itself")
    return out


def zenoh_c_header_statement(decl: dict, text: str, name: str) -> dict:
    """The conformance statement of the zenoh-c drop-in a program compiled against an installed
    zenoh-c's `zenoh_configure.h` links: `wz-capi-c`'s default build with the arm and the
    capabilities the header selects added (`drop_in_arm`, `drop_in_capabilities`, the build
    `--drop-in-features c` describes). A link or a
    handshake zenoh-c was built without moves no type, so the drop-in keeps its own defaults for
    them and the statement says so; the header states no limit and no policy, so each is the
    catalogue's default and upstream's."""
    default = {cid for cid, cap in decl["caps"].items() if default_on(cap, "c")}
    on = default | set(drop_in_capabilities(decl, text))
    return conformance_statement(
        decl, "c", features_for(decl, "c", on) + drop_in_arm(decl, text),
        {lim["id"]: lim["default"] for lim in decl["limits"]},
        {pol["id"]: pol["default"] for pol in decl["policies"]},
        {"kind": "zenoh-c-header", "inputs": [name]})


def pico_header_statement(decl: dict, text: str, macros: dict[str, str],
                          name: str) -> tuple[dict | None, list[str]]:
    """The conformance statement of the pico drop-in a zenoh-pico `config.h` gives (the build the
    `--features pico` and `--env pico` modes describe together), and the problems.

    The header states no policy, so every policy is the one zenoh-pico built from it runs
    (`header_policy_value`), which `--env pico` states where it is not the policy's default, and
    so the build runs.
    A Kconfig result is refused: this reads the header's own switches, and a `.config` states
    its numbers through symbols this mode does not read."""
    if any(CONFIG_RE.match(line) or re.match(r"^\s*#\s*CONFIG_WZ_", line)
           for line in text.splitlines()):
        return None, [f"{name} is a Kconfig result; the statement of a build given by presets is "
                      "--resolve-conformance-statement's"]
    problems = pico_header_conflicts(decl, "pico", text)
    limits, value_problems = pico_limit_values(decl, text, macros)
    problems += value_problems
    if problems:
        return None, problems
    chosen = features_for(decl, "pico", read_config(decl, text))
    features = coop_features(chosen)
    derived = {"kind": "pico-header", "inputs": [name],
               "engine": statement_engine("pico")}
    return conformance_statement(decl, "pico", features, limits,
                                 {pol["id"]: header_policy_value(pol, chosen)
                                  for pol in decl["policies"]},
                                 derived), []


def print_statement(doc: dict) -> None:
    sys.stdout.write(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")


def cmd_check_presets() -> int:
    """Every registered profile resolves, strictly, on the pinned interpreter.

    Without kconfiglib the presets cannot be read, and that is a SKIP said out loud, unless the
    job that provisions it arms the requirement (WZ_KCONFIG_REQUIRE=1), where it is a FAIL.
    """
    if kconfiglib_module() is None:
        if KCONFIG_REQUIRED:
            print("  wz-config presets FAIL: kconfiglib is absent, but WZ_KCONFIG_REQUIRE=1 says "
                  "this job provisions it (scripts/provision-kconfiglib.sh)", file=sys.stderr)
            return 1
        print("  wz-config presets SKIP: kconfiglib is absent (scripts/provision-kconfiglib.sh)")
        return 0
    profiles = sorted(PROFILES.glob("*.conf"))
    if not profiles:
        print(f"  wz-config presets FAIL: no profile under {PROFILES.relative_to(ROOT)}",
              file=sys.stderr)
        return 1
    decl = load_decl()
    bad = 0
    # The pico features each release profile resolves to, for the guard of what a release carries.
    released: dict[str, list[str]] = {}
    for profile in profiles:
        try:
            kconf = resolve([profile])
        except PresetError as exc:
            print(f"  wz-config presets FAIL: {profile.name}: {exc}", file=sys.stderr)
            bad += 1
            continue
        abi = BASE_ABI[preset_header(profile.read_text(encoding="utf-8"))["base"]]
        try:
            feats = resolved_features(decl, abi, kconf)
        except PresetError as exc:
            print(f"  wz-config presets FAIL: {profile.name}: {exc}", file=sys.stderr)
            bad += 1
            continue
        if abi == "pico" and profile.stem in RELEASE_PICO_PROFILES:
            released[profile.stem] = feats
        if abi == "pico" and holds_pico_own_policies(profile.stem, feats):
            for finding in pico_own_policy_findings(decl, kconf, feats):
                print(f"  wz-config presets FAIL: {profile.name}: {finding}", file=sys.stderr)
                bad += 1
        routes = statement_route_findings(decl, abi, feats, kconf,
                                          env_of_lines(resolved_build(decl, abi, kconf)[1]))
        for finding in routes:
            print(f"  wz-config presets FAIL: {profile.name}: {finding}", file=sys.stderr)
        bad += bool(routes)
        print(f"  wz-config presets: {profile.name} -> {abi}: {cargo_args_of(feats)}")
    for finding in release_std_only_findings(released, manifest_features(MANIFESTS["pico"])):
        print(f"  wz-config presets FAIL: {finding}", file=sys.stderr)
        bad += 1
    for original in BASE_ABI:
        try:
            kconf = resolve([], original=original)
        except PresetError as exc:
            print(f"  wz-config presets FAIL: {defconfig_path(original).name}: {exc}", file=sys.stderr)
            bad += 1
            continue
        abi = BASE_ABI[original]
        differences = original_differences(decl, original, kconf) + statement_route_findings(
            decl, abi, resolved_features(decl, abi, kconf), kconf,
            env_of_lines(resolved_build(decl, abi, kconf)[1]))
        for difference in differences:
            print(f"  wz-config presets FAIL: {defconfig_path(original).name}: {difference}",
                  file=sys.stderr)
        bad += bool(differences)
        if not differences:
            print(f"  wz-config presets: {defconfig_path(original).name} reproduces {original}: "
                  f"{len(original_values(decl, original))} capabilities, "
                  f"{', '.join(o['id'] for o in original_choices(decl, original))}")
    defaults = default_build_findings(decl)
    for finding in defaults:
        print(f"  wz-config presets FAIL: {finding}", file=sys.stderr)
    bad += len(defaults)
    if not defaults:
        print(f"  wz-config presets: the cargo default of the {' and '.join(UPSTREAM_DEFAULT_ABIS)} "
              f"ABIs builds what its original's defconfig builds, and the Kconfig's defaults alone "
              f"are {kconfig_original()}'s")
    return 1 if bad else 0


def original_differences(decl: dict, original: str, kconf) -> list[str]:
    """Where the resolved defconfig of `original` is not that original's own default build: a
    capability it is judged for with another value, or a global choice not taken."""
    out: list[str] = []
    have = resolved_caps(decl, kconf)
    for cid, want in sorted(original_values(decl, original).items()):
        if (cid in have) != want:
            out.append(f"{cid} resolves {'on' if cid in have else 'off'}, and {original}'s own "
                       f"default build has it {'on' if want else 'off'}")
    for option in original_choices(decl, original):
        if kconf.syms[option["kconfig"]].tri_value != 2:
            out.append(f"{option['kconfig']} is not the choice taken, and it is {original}'s")
    holds_presets = original == LIMIT_PRESET_ORIGINAL
    if limit_presets(decl.get("limits", [])) \
            and (kconf.syms[LIMIT_PRESET_SWITCH].tri_value == 2) != holds_presets:
        held = ("the limits it bounds itself at its own bound" if holds_presets
                else "the declared defaults")
        out.append(f"{LIMIT_PRESET_SWITCH} is {'off' if holds_presets else 'on'}, and {original}'s "
                   f"own build holds {held}")
    # C2: an original's own build departs from itself nowhere: each policy is at its own value.
    for pol in decl["policies"]:
        value = resolved_policy(kconf, pol)
        own = own_build_policy_value(pol, original, have)
        if value != own:
            out.append(f"policy {pol['id']} resolves {value}, and {original}'s own build has "
                       f"its own value, {own}")
    return out


def default_build_findings(decl: dict, tables: dict[str, dict] | None = None) -> list[str]:
    """Where the two routes to a build that names nothing disagree, for each ABI of
    `UPSTREAM_DEFAULT_ABIS`: the crate's cargo default (`tables`, each ABI crate's `[features]`, read
    from its manifest when not given) against its original's defconfig resolved on the Kconfig tree,
    and, for the Kconfig's ABI, that defconfig against the tree's defaults alone. Each is compared as
    the conformance statement of its build says it: the features both turn on in the crate, and every
    policy and limit the build runs. Needs the pinned kconfiglib."""
    out: list[str] = []
    for abi in UPSTREAM_DEFAULT_ABIS:
        original = ORIGINAL_OF_ABI[abi]
        table = (tables or {}).get(abi) or manifest_features(MANIFESTS[abi])
        kconf = resolve([], original=original)
        args, env_lines = resolved_build(decl, abi, kconf)
        named = args[args.index("--features") + 1].split(",") if "--features" in args else []
        via_kconfig = enabled_features(table, named)
        via_cargo = enabled_features(table, list(table.get("default", [])))
        where = f"the {abi} ABI's cargo default and {defconfig_path(original).name}"
        for feature in sorted(via_cargo - via_kconfig):
            out.append(f"{where}: the cargo default turns `{feature}` on and the defconfig does not")
        for feature in sorted(via_kconfig - via_cargo):
            out.append(f"{where}: the defconfig turns `{feature}` on and the cargo default does not")
        env = dict(line.split("=", 1) for line in env_lines)
        cargo = env_statement(decl, abi, sorted(via_cargo), {}, {"kind": "cargo-default"})
        kconfig = env_statement(decl, abi, sorted(via_kconfig), env, {"kind": "defconfig"})
        for mine, theirs in zip(cargo["policies"], kconfig["policies"]):
            if mine["value"] != theirs["value"]:
                out.append(f"{where}: policy {mine['id']} runs {mine['value']} in the cargo default "
                           f"and {theirs['value']} from the defconfig")
        for mine, theirs in zip(cargo["limits"], kconfig["limits"]):
            if mine["value"] != theirs["value"]:
                out.append(f"{where}: limit {mine['id']} is {mine['value']} in the cargo default and "
                           f"{theirs['value']} from the defconfig")
    plain = resolved_build(decl, KCONFIG_ABI, resolve([]))
    own = resolved_build(decl, KCONFIG_ABI, resolve([], original=kconfig_original()))
    if plain != own:
        out.append(f"the Kconfig tree's defaults alone build {' '.join(plain[0])} with "
                   f"{' '.join(plain[1]) or 'nothing stated'}, and {defconfig_path(kconfig_original()).name} "
                   f"builds {' '.join(own[0])} with {' '.join(own[1]) or 'nothing stated'}: every default "
                   f"of the Kconfig is {kconfig_original()}'s own")
    return out


def configuration(kconf) -> dict[str, str]:
    """Every symbol of a resolved tree and the value it got, the whole of what a `.config` says."""
    return {sym.name: sym.str_value for sym in kconf.unique_defined_syms}


def configuration_diff(pinned: dict[str, str], zephyr: dict[str, str]) -> list[str]:
    out = []
    for name in sorted(set(pinned) | set(zephyr)):
        if pinned.get(name) != zephyr.get(name):
            out.append(f"{name} is {pinned.get(name)!r} by the pinned kconfiglib and "
                       f"{zephyr.get(name)!r} by Zephyr's")
    return out


def cmd_check_equivalence() -> int:
    """The pinned kconfiglib and the copy Zephyr's build runs give the same configuration from
    the same tree and inputs (decision C11): the defaults alone, and every registered profile.

    Each interpreter that is absent is a SKIP said out loud, unless the job arms it
    (WZ_KCONFIG_REQUIRE=1 for the pinned one, WZ_ZEPHYR_KCONFIG_REQUIRE=1 for Zephyr's), where
    it is a FAIL.
    """
    pinned, zephyr = kconfiglib_module(), zephyr_kconfiglib_module()
    zephyr_required = os.environ.get("WZ_ZEPHYR_KCONFIG_REQUIRE") == "1"
    if pinned is None or zephyr is None:
        missing = "the pinned kconfiglib" if pinned is None else "Zephyr's kconfiglib"
        if (pinned is None and KCONFIG_REQUIRED) or (zephyr is None and zephyr_required):
            print(f"  wz-config equivalence FAIL: {missing} is absent and this job is armed to "
                  f"provide it", file=sys.stderr)
            return 1
        print(f"  wz-config equivalence SKIP: {missing} is absent")
        return 0
    inputs: list[tuple[str, list[pathlib.Path], str | None]] = [("the defaults", [], None)]
    inputs += [(defconfig_path(o).name, [], o) for o in BASE_ABI]
    inputs += [(p.name, [p], None) for p in sorted(PROFILES.glob("*.conf"))]
    bad = 0
    for label, fragments, original in inputs:
        try:
            a = configuration(resolve(fragments, pinned, original))
            b = configuration(resolve(fragments, zephyr, original))
        except PresetError as exc:
            print(f"  wz-config equivalence FAIL: {label}: {exc}", file=sys.stderr)
            bad += 1
            continue
        for difference in configuration_diff(a, b):
            print(f"  wz-config equivalence FAIL: {label}: {difference}", file=sys.stderr)
            bad += 1
    if bad:
        return 1
    print(f"  wz-config equivalence: {len(inputs)} input(s), the pinned kconfiglib "
          f"{'.'.join(map(str, pinned.VERSION))} and Zephyr's {'.'.join(map(str, zephyr.VERSION))} "
          f"give the same configuration")
    return 0


# ---------------------------------------------------------------------------------------------
# the commands
# ---------------------------------------------------------------------------------------------


def cmd_check() -> int:
    try:
        decl = load_decl()
    except (ValueError, KeyError, OSError) as exc:
        print(f"  wz-config FAIL: {DECL.name}: {exc}", file=sys.stderr)
        return 1
    findings: list[str] = []
    try:
        files = generated_files(decl)
    except (ValueError, KeyError, OSError) as exc:
        print(f"  wz-config FAIL: a derived file cannot be derived: {exc}", file=sys.stderr)
        return 1
    for kind, (path, text) in files.items():
        rel = path.relative_to(ROOT)
        if not path.is_file():
            findings.append(f"{rel} is missing (--emit {kind} prints it)")
        elif path.read_text(encoding="utf-8") != text:
            findings.append(f"{rel} is stale: the landing derives it ([actions.wz-config-write] of bx.toml); "
                            "--write writes it here to build before then")
    if "kconfig-axes" not in files and KCONFIG_AXES.exists():
        findings.append(f"{KCONFIG_AXES.relative_to(ROOT)} exists, but the declaration has no "
                        "global axis: remove it")
    if "kconfig-policies" not in files and KCONFIG_POLICIES.exists():
        findings.append(f"{KCONFIG_POLICIES.relative_to(ROOT)} exists, but the declaration has no "
                        "policy: remove it")
    findings += pico_statement_findings(decl)
    findings += check_policy_reads(CRATES_ROOT)
    for image in decl["images"]:
        findings += image_route_findings(decl, image, image_policy_env(decl, image))
        kconfig = ROOT / decl["image_dirs"][image] / "Kconfig"
        if kconfig.is_file():
            findings += check_image_sources(image, kconfig.read_text(encoding="utf-8"),
                                            bool(image_policy_rows(decl, image)))
        own_policies = ROOT / decl["image_dirs"][image] / "Kconfig.policies"
        if f"image-policies:{image}" not in files and own_policies.exists():
            findings.append(f"{own_policies.relative_to(ROOT)} exists, but the declaration names no "
                            f"policy for image {image}: remove it")
    findings += check_caps_rs(decl, CAPS_RS.read_text(encoding="utf-8"))
    findings += check_policy_binding_rs(POLICY_BINDING_RS.read_text(encoding="utf-8"))
    findings += check_open_facilities_rs(decl, OPEN_FACILITIES_RS.read_text(encoding="utf-8"))
    c_headers = {str(p.relative_to(ROOT)): p.read_text(encoding="utf-8")
                 for p in sorted(CRATES_ROOT.glob("*/include/**/*.h"))}
    findings += check_wz_feature_uses(decl, c_headers)
    findings += check_wz_limit_uses(decl, c_headers)
    release_profiles = {name: PROFILES / f"{name}.conf" for name in RELEASE_PICO_PROFILES}
    findings += [f"{path.relative_to(ROOT)}, a release profile, is missing"
                 for path in release_profiles.values() if not path.is_file()]
    findings += release_test_door_findings(
        decl, {name: path.read_text(encoding="utf-8")
               for name, path in release_profiles.items() if path.is_file()})
    for abi, path in MANIFESTS.items():
        try:
            feats = manifest_features(path)
        except (KeyError, OSError) as exc:
            print(f"  wz-config FAIL: {abi}: {exc}", file=sys.stderr)
            return 1
        findings += check_manifest(decl, abi, feats)
    try:
        c_engine_set = c_engines(C_LIB_RS.read_text(encoding="utf-8"))
        c_table = manifest_features(MANIFESTS["c"])
        for rel, package in c_consumers().items():
            findings += c_engine_consumer_findings(rel, package, c_table, c_engine_set)
    except (KeyError, OSError, subprocess.CalledProcessError) as exc:
        print(f"  wz-config FAIL: the C library's consumers: {exc}", file=sys.stderr)
        return 1
    try:
        core_feats = manifest_features(LIMIT_SNAPSHOTS_MANIFEST)
        findings += check_limit_reader_features(decl, core_feats)
        findings += check_policy_carriers(
            decl, core_feats,
            {abi: manifest_features(path) for abi, path in MANIFESTS.items() if abi != "core"},
            {engine: manifest_features(path) for engine, path in CARRIER_ENGINES.items()},
            {"core": manifest_features(MANIFESTS["core"])})
        findings += host_reach_findings(*host_graph())
        findings += check_original_features(
            decl, core_feats, {crate: stand_in_of(crate) for crate in ORIGINAL_STAND_INS.values()})
    except (KeyError, OSError) as exc:
        findings.append(f"{LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)}: {exc}")
    # The platform rows against the compiler that builds for them. A compiler that is absent is a
    # finding and not a skip: a gate that cannot reach its input must not report green.
    for assessed in decl["assessed_packages"]:
        package = assessed["package"]
        try:
            manifest_names = set(manifest_features(ROOT / "crates" / package / "Cargo.toml"))
        except (KeyError, OSError) as exc:
            findings.append(f"{package}: {exc}")
            continue
        findings += package_feature_findings(
            {"package_features": [r for r in decl["package_features"] if r["package"] == package]},
            lambda _p, names=manifest_names: names)
    findings += package_fixture_findings(decl)
    # The environment a stand-in build is given comes from its original's configuration, and the
    # comparison profile is one, both read on the pinned interpreter; without it that is said, as
    # --check-presets says it.
    stand_ins_judged = kconfiglib_module() is not None
    if stand_ins_judged:
        findings += [f"a stand-in build: {finding}" for finding in stand_in_build_findings(decl)]
        findings += comparison_profile_findings(decl)
    elif KCONFIG_REQUIRED:
        findings.append("kconfiglib is absent, but WZ_KCONFIG_REQUIRE=1 says this job provisions it, "
                        "so the stand-in builds' environments cannot be judged")
    else:
        print("  wz-config: the stand-in builds and the comparison profile SKIP, kconfiglib is absent (scripts/provision-kconfiglib.sh)")
    if shutil.which("rustc") is None:
        findings.append("rustc is absent, so the platform triples cannot be checked against it")
    else:
        try:
            findings += platform_rustc_findings(decl["platforms"], rustc_target_list(), rustc_cfg)
        except ValueError as exc:
            findings.append(str(exc))
    for finding in findings:
        print(f"  wz-config FAIL: {finding}", file=sys.stderr)
    if findings:
        return 1
    n_global = len(global_axes(decl))
    unassessed = [p["id"] for p in decl["platforms"] if "os_provides" not in p]
    print(f"  wz-config: {len(decl['order'])} capabilities, {len(decl['limits'])} limits, "
          f"{len(decl['policies'])} policies, {n_global} global and {len(decl['axes']) - n_global} image axes, {len(files)} "
          f"generated files current, caps.rs bound, {len(MANIFESTS)} manifests agree, "
          f"{len(decl['platforms'])} platforms agree with rustc")
    if unassessed:
        print(f"  wz-config: platforms with no os_provides (unassessed, refused by the entry): "
              f"{', '.join(unassessed)}")
    if stand_ins_judged:
        print(f"  wz-config: {len(stand_in_builds())} stand-in build(s) keep every policy's default in "
              f"the domain they carry")
    return 0


def package_fixture_findings(decl: dict, root: pathlib.Path | None = None) -> list[str]:
    """What is wrong with the package fixtures (`wz_package.py`'s corpus, at `root` or the tracked
    one). Each synthetic package's `config.h` states the declaration's limits and switches, so the
    corpus is derived from the declaration as the generated files are, and the one check and the one
    write that follow a change of the declaration judge and write it with them."""
    import wz_package  # it reads this module at its import, so it is read where it is used
    return [f"package fixtures: {finding}"
            for finding in wz_package.fixture_findings(decl, root or wz_package.FIXTURES)]


def write_package_fixtures(decl: dict, root: pathlib.Path | None = None) -> None:
    """Write the package fixtures at `root` or the tracked corpus (`package_fixture_findings`)."""
    import wz_package
    wz_package.write_fixtures(decl, root or wz_package.FIXTURES)


def cmd_write() -> int:
    decl = load_decl()
    try:
        files = generated_files(decl)
    except (ValueError, KeyError, OSError) as exc:
        print(f"  wz-config FAIL: a derived file cannot be derived, so none is written: {exc}", file=sys.stderr)
        return 1
    for path, text in files.values():
        # The landing runs this in a copy that holds the inputs alone, where a generated file's
        # directory may hold nothing else and so is not there.
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        print(f"  wz-config: wrote {path.relative_to(ROOT)}")
    try:
        write_package_fixtures(decl)
    except (ValueError, KeyError, OSError) as exc:
        print(f"  wz-config FAIL: the package fixtures cannot be derived: {exc}", file=sys.stderr)
        return 1
    return 0


SAMPLE = """\
schema_version = 1
catalog_version = 3

[base]
core = []
pico = ["p"]
c = []

[os]
base = ["threads", "sockets-tcp", "entropy"]
always = ["threads", "entropy"]

[[capability]]
id = "a"
kconfig = "WZ_CAP_A"
abis = ["core", "pico"]
upstream_on = ["zenoh-pico"]
implies = []
os_needs = ["sockets-udp"]
help = "A."

[[platform]]
id = "linux-x"
triple = "x86_64-unknown-linux-gnu"
os = "linux"
libc = "glibc"
std = "prebuilt"
lane = "none"
support = "built"
os_provides = ["threads", "sockets-tcp", "sockets-udp", "entropy"]
help = "A sample platform."

[[assessed_package]]
package = "wz-runtime-tokio"
by_feature = true
os_needs = []
help = "A sample package, assessed by feature."

[[assessed_package]]
package = "wz-app"
by_feature = false
os_needs = ["wall-clock"]
help = "A sample package, assessed whole."

[[package_feature]]
package = "wz-runtime-tokio"
feature = "f1"
os_needs = ["sockets-udp"]
help = "A sample feature."

[[parity]]
need = "sample-need"
capabilities = ["a"]
runtime_features = ["f1"]
help = "A sample need."

[[artifact]]
id = "lib-a"
package = "pkg-a"
kind = "shared-library"
file = "pkg_a"
family = "fam-a"
abi = "pico"
help = "A sample library."

[[role]]
artifact = "lib-a"
id = "pico-library"
help = "A sample role."

[[limit]]
id = "MAX_A"
kconfig = "WZ_LIMIT_MAX_A"
default = 4
kind = "bound"
driven = "remote"
on_heap = "advisory"
storage = "both"
scope = "session"
binding_heap = "open"
binding_fixed = "build"
read = "snapshot"
wire = "none"
help = '''
A table.
'''

[limit.upstream]
zenoh = "none"
reason = "A sample table upstream has no key for."
"""


IMAGE_SAMPLE = """\

[[image]]
id = "img"
dir = "deploy/img"

[[axis]]
id = "side"
image = "img"
kconfig = "WZ_SIDE"
prompt = "Side"
default = "l"

[[axis_option]]
id = "l"
axis = "side"
kconfig = "WZ_SIDE_L"
prompt = "Left"

[[axis_option]]
id = "r"
axis = "side"
kconfig = "WZ_SIDE_R"
prompt = "Right"
requires = "WZ_SOMETHING"

[[cargo_rule]]
image = "img"
when = ["WZ_SIDE_R"]
features = ["right"]
defaults = "off"
"""


GLOBAL_SAMPLE = """\

[[capability]]
id = "b"
kconfig = "WZ_CAP_B"
abis = ["core"]
default = "off"
implies = []
os_needs = []
help = "B."

[[axis]]
id = "mode"
kconfig = "WZ_MODE"
prompt = "Mode"
default = "c"

[[axis_option]]
id = "c"
axis = "mode"
kconfig = "WZ_MODE_C"
prompt = "Client"

[[axis_option]]
id = "p"
axis = "mode"
kconfig = "WZ_MODE_P"
prompt = "Peer"
implies = ["b"]

[[cargo_rule]]
image = "img"
when = ["WZ_MODE_P", "WZ_SIDE_L"]
features = ["peer-left"]
"""


POLICY_SAMPLE = """\

[[policy]]
id = "wire-mode"
kind = "choice"
kconfig = "WZ_POLICY_WIRE_MODE"
choices = ["os-default", "on", "off"]
default = "os-default"
upstream = "Leaves the operating system's own setting."
scope = "link"
binding = "live"
mutability = "quiescent"
boundary = "the next time the link opens"
wire = "visible"
since = 3
help = '''
How the wire is set.
'''

[[policy]]
id = "eager-flush"
kind = "bool"
kconfig = "WZ_POLICY_EAGER_FLUSH"
default = "off"
upstream = "Flushes on the batch boundary."
scope = "session"
binding = "open"
mutability = "fixed"
wire = "timing"
since = 3
help = '''
Flush early.
'''
"""


# Two profiles over POLICY_SAMPLE; the standard one lists its values out of the declaration's
# order, which the generated table does not follow.
PROFILE_SAMPLE = """\

[[profile]]
id = "standard"
help = '''
Every policy at upstream's behaviour.
'''

[profile.policies]
eager-flush = "off"
wire-mode = "os-default"

[[profile]]
id = "quiet"
help = '''
Flush early, wire off.
'''

[profile.policies]
eager-flush = "on"
wire-mode = "off"
"""


def _profile_counts(stated: dict) -> tuple[str, int, str | None]:
    """For a profile stating `stated` of the policies `x` (capability `a`), `y` (`b`) and `z`
    (none): the count its assert reads, how many statements carry a `#[cfg]`, and the flag of a
    table of its own, if it has one."""
    pols = [dict(pol, binding="open", kind="bool", default="off")
            for pol in ({"id": "x", "capability": "a"}, {"id": "y", "capability": "b"}, {"id": "z"})]
    text = profiles_rust(pols, [{"id": "p", "help": "h", "policies": stated}])
    asserted = next(line for line in text if "statements.len() ==" in line)
    flag = next((line for line in text if "_CARRIED: [bool" in line), None)
    gated = sum(1 for line in text if line.startswith('        #[cfg(feature = "carries-'))
    return asserted.split(" == ")[1].removesuffix(");"), gated, flag


def cmd_selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  wz-config selftest FAIL: {name}", file=sys.stderr)

    decl = load_decl()
    caps = decl["caps"]
    # The table of key ids a build is made with: the hash is the one `static_key_ids.rs` computes
    # (its test `the_hash_is_the_generators` holds the same two values), a list is placed one key
    # a place, and a list the dictionary's rules refuse is refused.
    expect("the key ids' hash is static_key_ids.rs's",
           static_key_hash(0, b"") == (4023394144, 3130599718, 2423860035)
           and static_key_hash(7, b"lab/rig/alpha") == (3499249851, 2714204131, 3612330526))
    listed = [(10 + 7 * n, f"k/{n}/v") for n in range(97)]
    seed, key_buckets, ordered, id_buckets, id_order = static_key_table(listed)

    def placed(buckets: list, data: bytes, count: int) -> int:
        bucket, first, step = static_key_hash(seed, data)
        d1, d2 = buckets[bucket % len(buckets)]
        return (first + d1 * step + d2) % count

    expect("each key of a list is at the place its hash names, one key a place",
           sorted(ordered) == sorted(listed)
           and all(placed(key_buckets, key.encode(), len(listed)) == at
                   for at, (_, key) in enumerate(ordered)))
    expect("each id of a list names its key's place",
           sorted(id_order) == list(range(len(listed)))
           and all(ordered[id_order[placed(id_buckets, ident.to_bytes(2, "little"), len(listed))]][0]
                   == ident for ident, _ in listed))
    expect("a list of no key is a table of nothing", static_key_table([]) == (0, [], [], [], []))
    expect("a key expression's faults are validate_keyexpr's",
           [static_key_fault(t) for t in ("a/b", "a/*/**", "a/$*b", "**", "a//b", "a/", "a/**/*",
                                          "a/**/**", "$*", "a$*$b", "a#", "a$", "a*")]
           == [None, None, None, None, "empty_chunk", "empty_chunk", "single_star_after_double_star",
               "double_star_after_double_star", "lone_dollar_star", "dollar_after_dollar",
               "sharp_or_question_mark", "unbound_dollar", "star_in_chunk"])

    def refused(text: str) -> bool:
        try:
            read_static_key_list(text, "list")
        except ValueError:
            return True
        return False

    expect("a list in the shape of zext/key-ids is read",
           read_static_key_list('{"dictionary": [{"id": 3, "key": "a/b"}]}', "list") == [(3, "a/b")])
    expect("a list the dictionary's rules refuse is refused",
           all(refused(text) for text in (
               '{"dictionary": [{"id": 0, "key": "a"}]}',
               '{"dictionary": [{"id": 65536, "key": "a"}]}',
               '{"dictionary": [{"id": 1, "key": "a"}, {"id": 1, "key": "b"}]}',
               '{"dictionary": [{"id": 1, "key": "a"}, {"id": 2, "key": "a"}]}',
               '{"dictionary": [{"id": 1, "key": "a//b"}]}',
               '{"dictionary": [{"id": true, "key": "a"}]}',
               '{"dictionary": [{"id": 1, "key": "a", "more": 1}]}',
               '{"dictionary": [], "links": []}',
               '[]')))
    # The capability graph and its derivations.
    expect("the peer role stands without scouting, as zenoh-pico's two switches do",
           closure(caps, {"peer"}) == {"peer"}
           and closure(caps, {"scout"}) == {"scout", "link-udp"}
           and closure(caps, {"gossip"}) == {"gossip", "peer"})
    expect("a peer found by scouting is the role and the scout, which zenoh-pico's is not",
           closure(caps, {"peer-scouting"}) == {"peer-scouting", "peer", "scout", "link-udp"}
           and original_values(decl, "zenoh-c")["peer-scouting"] is True
           and "peer-scouting" not in original_values(decl, "zenoh-pico")
           and all(original_values(decl, "zenoh-pico")[cid] for cid in ("peer", "scout")))
    expect("an ABI lists only the capabilities it has",
           "timestamping" not in features_for(decl, "pico", {"advanced"})
           and "timestamping" in features_for(decl, "c", {"advanced"}))
    expect("advanced pulls liveliness and queryable in pico",
           {"liveliness", "queryable"} <= set(features_for(decl, "pico", {"advanced"})))
    expect("nothing on is the base alone", features_for(decl, "pico", set()) == decl["base"]["pico"])
    expect("a .config reads y and ignores n and comments",
           read_config(decl, "CONFIG_WZ_CAP_QUERY=y\n# CONFIG_WZ_CAP_PEER is not set\n"
                             "CONFIG_WZ_CAP_GROUP=n\nCONFIG_OTHER=y\n") == {"query"})
    unswitched = pico_unswitched_caps(decl)
    expect("a pico header reads 1 and not 0",
           read_config(decl, "#define Z_FEATURE_QUERY 1\n#define Z_FEATURE_QUERYABLE 0\n")
           == {"query"} | unswitched)
    expect("a behaviour zenoh-pico has with no switch is one, and on in a header of its build",
           "lease-expiry-close" in unswitched and "query" not in unswitched
           and unswitched <= read_config(decl, "/* #undef Z_FEATURE_QUERY */\n"))
    expect("a header's macro states a switchless behaviour off, and a .config leaves it off unnamed",
           not unswitched & read_config(decl, "#define Z_FEATURE_QUERY 1\n" + "".join(
               f"#define {wz_feature_macro(cid)} 0\n" for cid in unswitched))
           and read_config(decl, "CONFIG_WZ_CAP_QUERY=y\n") == {"query"})
    # The wrap of generated docs and Kconfig help: a code span is one word whatever spaces it
    # holds, and a hyphenated word is not broken after its hyphen. The control is textwrap's
    # own wrap of the same text, which breaks both.
    prose = ("one two three `a-b/c-d.c` @ `ret = f(a, b == c);` and-a-hyphenated-word four "
             "`left open")
    whole = ["`a-b/c-d.c`", "`ret = f(a, b == c);`", "and-a-hyphenated-word"]
    wrapped = wrap_prose(prose, 20, "/// ", "/// ")
    expect("a wrap keeps each code span and hyphenated word on one line, and loses no text",
           all(any(w in line for line in wrapped) for w in whole)
           and " ".join(line[len("/// "):] for line in wrapped) == prose)
    expect("textwrap alone breaks the spans the wrap keeps (the control)",
           not all(any(w in line for line in textwrap.wrap(prose, 20)) for w in whole))
    try:
        wrap_prose("a " + chr(0xE000) + " b", 10)
        refused = False
    except ValueError:
        refused = True
    expect("a text carrying the span placeholder is refused, not restored wrongly", refused)
    expect("an off-by-default capability is `default n` in the Kconfig and reachable by its switch",
           "config WZ_CAP_ADMIN_SPACE\n\tbool \"admin-space\"\n\tdefault n"
           in emit_kconfig_capabilities(decl)
           and "admin-space" in read_config(decl, "#define Z_FEATURE_ADMIN_SPACE 1\n"))
    expect("a capability of several pico switches is on only when all of them are",
           "liveliness-get" in read_config(
               decl, "#define Z_FEATURE_LIVELINESS 1\n#define Z_FEATURE_QUERY 1\n")
           and "liveliness-get" not in read_config(
               decl, "#define Z_FEATURE_LIVELINESS 1\n#define Z_FEATURE_QUERY 0\n"))
    expect("either advanced switch asks for the advanced plane",
           "advanced" in read_config(decl, "#define Z_FEATURE_ADVANCED_SUBSCRIPTION 1\n")
           and "advanced" in read_config(decl, "#define Z_FEATURE_ADVANCED_PUBLICATION 1\n"))
    expect("an installed zenoh-c's arm and what its switches carry are added to the drop-in's "
           "default, each axis by its macro",
           drop_in_features(decl, "#define Z_FEATURE_UNSTABLE_API\n#define Z_FEATURE_SHARED_MEMORY\n")
           == "--features wz-capi-c/zenoh-c-shared-memory,wz-capi-c/advanced"
           and drop_in_features(decl, "#define Z_FEATURE_UNSTABLE_API\n") == "--features wz-capi-c/advanced"
           and drop_in_arm(decl, "#define Z_FEATURE_UNSTABLE_API\n") == []
           and drop_in_arm(decl, "#define Z_FEATURE_TRANSPORT_TCP\n") == ["zenoh-c-no-unstable-api"]
           and drop_in_capabilities(decl, "#define Z_FEATURE_TRANSPORT_TCP\n") == []
           and drop_in_arm(decl, "// #define Z_FEATURE_UNSTABLE_API\n#define Z_FEATURE_SHARED_MEMORY\n")
           == ["zenoh-c-shared-memory", "zenoh-c-no-unstable-api"])
    forms_decl = {"switches": [
        {"original": "zenoh-c", "macro": "Z_FEATURE_U", "sense": "inverse",
         "anchor": ZENOH_C_DROP_IN + "no-u", "carries": ["x"]},
        {"original": "zenoh-c", "macro": "Z_FEATURE_S", "anchor": ZENOH_C_DROP_IN + "s"},
    ]}
    forms_table = {"default": ["os-host", "a"], "a": [], "os-host": [],
                   "no-u": [], "s": [], "x": []}
    forms = dict(drop_in_forms(forms_decl, forms_table))
    expect("the drop-in's forms are every set of the macros' states on the ABI's engine, each the "
           "arm and what the switches carry over the engine's default",
           len(forms) == 4
           and forms["coop.x"] == "--no-default-features --features os-host,a,x"
           and forms["coop.no-u.s"] == "--no-default-features --features os-host,a,no-u,s"
           and forms["coop.s.x"] == "--no-default-features --features os-host,a,s,x")
    sub_only = "#define Z_FEATURE_ADVANCED_PUBLICATION 0\n#define Z_FEATURE_ADVANCED_SUBSCRIPTION 1\n"
    expect("a header that asks for the advanced plane with the unstable API stated off is refused",
           any("unstable-api" in c for c in pico_header_conflicts(
               decl, "pico", sub_only + "/* #undef Z_FEATURE_UNSTABLE_API */\n")))
    expect("the same header with the unstable API on, or silent on it, is not",
           pico_header_conflicts(decl, "pico", sub_only + "#define Z_FEATURE_UNSTABLE_API\n") == []
           and pico_header_conflicts(decl, "pico", sub_only) == [])
    expect("a header reads a 0 and an #undef as stated off and a bare define as on",
           pico_flag_states("#define Z_FEATURE_A 0\n/* #undef Z_FEATURE_B */\n#define Z_FEATURE_C\n")
           == ({"Z_FEATURE_C"}, {"Z_FEATURE_A", "Z_FEATURE_B"}))
    template = ('#cmakedefine ZP_SYSTEM_PLATFORM_HEADER "@ZP_SYSTEM_PLATFORM_HEADER@"\n'
                "#define Z_BATCH_MULTICAST_SIZE @BATCH_MULTICAST_SIZE@\n"
                "#define Z_TRANSPORT_LEASE @Z_TRANSPORT_LEASE@\n"
                "#define Z_FEATURE_QUERY @Z_FEATURE_QUERY@\n#define Z_SN_RESOLUTION 0x02\n")
    expect("a config template's value switches are its @NAME@ lines other than Z_FEATURE_*",
           pico_value_macros(template) == {"ZP_SYSTEM_PLATFORM_HEADER": "ZP_SYSTEM_PLATFORM_HEADER",
                                           "BATCH_MULTICAST_SIZE": "Z_BATCH_MULTICAST_SIZE",
                                           "Z_TRANSPORT_LEASE": "Z_TRANSPORT_LEASE"})
    value_decl = {"limits": [{"id": "MCAST", "default": 2048}, {"id": "LEASE", "default": 10000}],
                  "switches": [{"original": "zenoh-pico", "switch": "BATCH_MULTICAST_SIZE",
                                "class": "maps", "anchor": "limit:MCAST"},
                               {"original": "zenoh-pico", "switch": "Z_TRANSPORT_LEASE",
                                "class": "maps", "anchor": "limit:LEASE"},
                               {"original": "zenoh-pico", "switch": "Z_FEATURE_QUERY",
                                "class": "maps", "anchor": "wz-capi-pico/query"}]}
    macros = pico_value_macros(template)
    expect("a header's value differing from the limit's default becomes its WZ_LIMIT line",
           pico_value_env(value_decl, "#define Z_BATCH_MULTICAST_SIZE 1024\n"
                                      "#define Z_TRANSPORT_LEASE 10000\n", macros)
           == (["WZ_LIMIT_MCAST=1024"], []))
    expect("a hexadecimal value reads as its number and a header silent on a switch states nothing",
           pico_value_env(value_decl, "#define Z_BATCH_MULTICAST_SIZE 0x400\n", macros)
           == (["WZ_LIMIT_MCAST=1024"], []))
    own_pico = dict(value_decl, policies=[{"id": "p-mode", "kconfig": "WZ_POLICY_P_MODE",
                                            "kind": "choice", "choices": ["a", "b"],
                                            "default": "a",
                                            "original_default": {"zenoh-pico": "b"}},
                                           {"id": "p-flag", "kconfig": "WZ_POLICY_P_FLAG",
                                            "kind": "bool", "default": "off"}])
    expect("a header's build states each policy whose zenoh-pico value is not its default",
           pico_value_env(own_pico, "#define Z_BATCH_MULTICAST_SIZE 1024\n", macros)
           == (["WZ_LIMIT_MCAST=1024", "WZ_POLICY_P_MODE=b"], []))
    expect("a value macro defined to something that is not a number is a problem, not a default",
           pico_value_env(value_decl, "#define Z_TRANSPORT_LEASE LEASE_MS\n", macros)[1] != [])
    expect("a value row whose switch the template does not carry is a problem",
           pico_value_env(value_decl, "", {})[1] != [])
    expect("a build whose limit differs from its default asks zenoh-pico for that number, and a "
           "build at its defaults, or silent on a limit, asks for none",
           pico_reference_values(value_decl, {"MCAST": 8192, "LEASE": 10000}) == {"BATCH_MULTICAST_SIZE": 8192}
           and pico_reference_values(value_decl, {}) == {}
           and pico_reference_values({"switches": value_decl["switches"]}, {"MCAST": 8192}) == {})
    expect("a value a header defines at its number through its macro is stated, and one defined "
           "otherwise, not at all or with no macro is not",
           pico_unstated_values({"BATCH_MULTICAST_SIZE": 8192, "Z_TRANSPORT_LEASE": 10000},
                                "#define Z_BATCH_MULTICAST_SIZE 0x2000\n#define Z_TRANSPORT_LEASE 9000\n",
                                macros) == ["Z_TRANSPORT_LEASE"]
           and pico_unstated_values({"BATCH_MULTICAST_SIZE": 8192}, "", macros) == ["BATCH_MULTICAST_SIZE"]
           and pico_unstated_values({"FRAG_MAX_SIZE": 1}, "#define Z_FRAG_MAX_SIZE 1\n", macros)
           == ["FRAG_MAX_SIZE"])
    expect("only a zenoh-pico maps row anchors to a limit, and only to a declared one",
           validate_switches({"limit": [{"id": "MCAST"}], "upstream_switch": [
               {"original": "zenoh-pico", "switch": "BATCH_MULTICAST_SIZE", "class": "maps",
                "anchor": "limit:MCAST", "note": "x"}]}) == []
           and validate_switches({"limit": [], "upstream_switch": [
               {"original": "zenoh-pico", "switch": "BATCH_MULTICAST_SIZE", "class": "maps",
                "anchor": "limit:MCAST", "note": "x"}]}) != []
           and validate_switches({"limit": [{"id": "MCAST"}], "upstream_switch": [
               {"original": "zenoh-c", "switch": "batch", "class": "maps",
                "anchor": "limit:MCAST", "note": "x"}]}) != [])
    expect("a value switch is no switch of the pico reference build",
           all(s.startswith("Z_FEATURE_") for s in pico_reference(decl, set())))
    expect("the multicast transport needs both of its switches",
           "multicast-transport" not in read_config(decl, "#define Z_FEATURE_MULTICAST_TRANSPORT 1\n")
           and "multicast-transport" in read_config(
               decl, "#define Z_FEATURE_MULTICAST_TRANSPORT 1\n#define Z_FEATURE_LINK_UDP_MULTICAST 1\n"))
    expect("a capability's pico switches are the maps rows to it",
           pico_switches(decl, "query") == (["Z_FEATURE_QUERY"], "any")
           and pico_switches(decl, "liveliness-get")
           == (["Z_FEATURE_LIVELINESS", "Z_FEATURE_QUERY"], "all")
           and pico_switches(decl, "gossip") == ([], "all"))
    expect("a bare #define is on and a #cmakedefine's #undef is off",
           read_config(decl, "#define Z_FEATURE_UNSTABLE_API\n") == {"unstable-api"} | unswitched
           and read_config(decl, "/* #undef Z_FEATURE_UNSTABLE_API */\n") == unswitched)
    expect("advanced and connectivity pull the unstable API in pico",
           "unstable-api" in features_for(decl, "pico", {"advanced"})
           and "unstable-api" in features_for(decl, "pico", {"connectivity"}))
    feats = {"default": ["a"], "a": ["b", "dep:x", "y/z"], "b": [], "c": []}
    expect("a build's features are cargo's closure within the package",
           enabled_features(feats, ["default"]) == {"default", "a", "b"}
           and enabled_features(feats, []) == set())
    try:
        enabled_features(feats, ["nope"])
        expect("a feature the package lacks is refused", False)
    except KeyError:
        pass
    bare = pico_reference(decl, set())
    expect("the reference has every always switch on, every never one off, a maps one as built",
           bare["Z_FEATURE_PUBLICATION"] == 1 and bare["Z_FEATURE_INTEREST"] == 1
           and bare["Z_FEATURE_LINK_BLUETOOTH"] == 0 and bare["Z_FEATURE_QUERY"] == 0
           and pico_reference(decl, {"query"})["Z_FEATURE_QUERY"] == 1)
    expect("an n/a switch is left at upstream's default", "Z_FEATURE_BATCH_TX_MUTEX" not in bare)
    built = set(features_for(decl, "pico", {"peer"}))
    header = "".join(f"#define {s} {v}\n" for s, v in pico_reference(decl, built).items())
    expect("the reference reads back as the build it was derived from, with zenoh-pico's own",
           read_config(decl, header) == closure(decl["caps"], {"peer"}) | unswitched)
    # --pico-config-h: a value outside a #cmakedefine with nothing to render is refused; a
    # #cmakedefine without one is CMake's #undef; a limit the environment states is the value.
    try:
        render_pico_config("#define A @A@\n", {})
        expect("a template value with no value is refused", False)
    except ValueError:
        pass
    expect("a #cmakedefine with no value renders as its #undef",
           render_pico_config('#cmakedefine P "@P@"\n#define A @A@\n', {"A": "1"})
           == '/* #undef P */\n#define A 1\n')
    # The capabilities of wz's own: a macro each, stated in the guard as pico states its switches,
    # read back, held against the capabilities it implies, and the only ones a header may test.
    own = wz_own_header_features(decl)
    expect("a capability's macro is its id in capitals",
           wz_feature_macro("message-payload") == "ZEXT_FEATURE_MESSAGE_PAYLOAD")
    expect("a capability of wz's own is one no pico switch states",
           "message-payload" in own and "query" not in own and "liveliness-get" not in own
           and not set(own) & pico_header_features(decl)
           and all("pico" in caps[cid]["abis"] for cid in own))
    guarded = with_wz_features(decl, {"message-catalog"}, "#ifndef G\n#define G\n#endif /* G */\n")
    expect("the capabilities of wz's own are stated inside the guard, each as the build has it",
           "#define ZEXT_FEATURE_MESSAGE_CATALOG 1\n" in guarded
           and "#define ZEXT_FEATURE_MESSAGE_PAYLOAD 0\n" in guarded
           and guarded.endswith("#endif /* G */\n")
           and len(wz_feature_states(guarded)) == len(own))
    try:
        with_wz_features(decl, set(), "#define A 1\n")
        expect("a template with no #endif is refused", False)
    except ValueError:
        pass
    expect("a header reads a wz capability at 1 and not at 0",
           read_config(decl, "#define ZEXT_FEATURE_MESSAGE_CATALOG 1\n#define ZEXT_FEATURE_MESSAGE_PAYLOAD 0\n")
           == {"message-catalog"})
    expect("a header that states a wz capability off under one it implies it from is refused",
           pico_header_conflicts(decl, "pico", "#define ZEXT_FEATURE_MESSAGE_PAYLOAD 1\n"
                                               "#define ZEXT_FEATURE_MESSAGE_CATALOG 0\n") != []
           and pico_header_conflicts(decl, "pico", "#define ZEXT_FEATURE_MESSAGE_PAYLOAD 1\n"
                                                   "#define ZEXT_FEATURE_MESSAGE_CATALOG 1\n") == [])
    expect("a header of the C ABIs tests only a macro a rendered header defines",
           check_wz_feature_uses(decl, {"a.h": "#if ZEXT_FEATURE_MESSAGE_PAYLOAD == 1\n"}) == []
           and len(check_wz_feature_uses(decl, {"a.h": "#if defined(ZEXT_FEATURE_NO_SUCH_THING)\n"})) == 1)
    lim0 = decl["limits"][0]
    with_limits = with_wz_limits(decl, {lim0["kconfig"]: str(lim0["default"] + 1)},
                                 "#ifndef G\n#define G\n#endif /* G */\n")
    built = built_limit_values(decl["limits"], {}, pico=True)
    expect("every limit is stated inside the guard, at the value its build reads",
           f"#define ZEXT_LIMIT_{lim0['id']} {lim0['default'] + 1}\n" in with_limits
           and all(f"#define ZEXT_LIMIT_{lim['id']} {built[lim['id']]}" in with_limits
                   for lim in decl["limits"][1:])
           and with_limits.endswith("#endif /* G */\n"))
    expect("a limit whose 0 is no bound says so beside its value",
           all((f"#define ZEXT_LIMIT_{lim['id']} {built[lim['id']]} /* 0: no bound */\n" in with_limits)
               == bool(lim.get("zero_unbounded")) for lim in decl["limits"][1:]))
    expect("a limit past long long is written with the suffix that gives it a type",
           f"#define ZEXT_LIMIT_{lim0['id']} {1 << 63}ULL\n"
           in with_wz_limits(decl, {lim0["kconfig"]: str(1 << 63)}, "#endif\n"))
    for refused in ("0x10", "", "-1", "1e3", " 7", str(1 << 64)):
        try:
            limit_build_values(decl, {lim0["kconfig"]: refused})
            expect(f"a limit stated as {refused!r} is refused", False)
        except ValueError:
            pass
    expect("a header of the C ABIs uses only a limit a header defines",
           check_wz_limit_uses(decl, {"a.h": f"#if ZEXT_LIMIT_{lim0['id']} > 1\n/* ZEXT_LIMIT_<ID> */\n",
                                      "b.h": "#define ZEXT_LIMIT_OWN_BYTES 4\nchar a[ZEXT_LIMIT_OWN_BYTES];\n"}) == []
           and len(check_wz_limit_uses(decl, {"a.h": "#if ZEXT_LIMIT_NO_SUCH_LIMIT\n"})) == 1)
    # A link's slot is its row's, in the range of its kind the build's limits size, as the session
    # core numbers it; a row past its limit has none, and limits past the slots are refused.
    dials, ports, groups = (built[limit] for _, limit in LINK_SLOT_ROWS)
    expect("a connect row is its own slot, a listen row and a group past the kinds before them",
           [link_slot(built, "dial", r) for r in (0, dials - 1)] == [0, dials - 1]
           and link_slot(built, "listen", 0) == dials and link_slot(built, "listen", ports - 1) == dials + ports - 1
           and link_slot(built, "multicast", 0) == dials + ports
           and link_slot(built, "multicast", groups - 1) == dials + ports + groups - 1)
    expect("a row past its kind's limit names no slot",
           [link_slot(built, role, values_row) for role, values_row in
            (("dial", dials), ("listen", ports), ("multicast", groups), ("dial", -1))] == [None] * 4)
    expect("a kind's slots move with the limit of a kind before it",
           link_slot({**built, "MAX_STATIC_CONNECT": dials + 2}, "listen", 0) == dials + 2
           and link_slot({**built, "MAX_ADMIN_LOCATORS": ports + 1}, "multicast", 0) == dials + ports + 1
           and link_slot({**built, "MAX_ADMIN_LOCATORS": ports + 1}, "dial", 0) == 0)
    for refused_values, refused_role in (({**built, "MAX_STATIC_CONNECT": LINK_SLOTS}, "dial"),
                                         (built, "router")):
        try:
            link_slot(refused_values, refused_role, 0)
            expect(f"link slots of {refused_role} past the slots or of no role are refused", False)
        except ValueError:
            pass
    expect("the session core numbers its links as link_slot reads them",
           link_slot_source_problems(LINK_SLOT_SOURCE.read_text(encoding="utf-8")) == [])
    expect("a core whose ranges are summed in another order is told apart",
           len(link_slot_source_problems(LINK_SLOT_SOURCE.read_text(encoding="utf-8")
                                         .replace("caps::MAX_STATIC_CONNECT);", "caps::MAX_ADMIN_LOCATORS);", 1))) == 1)
    # The test doors stay out of every release: a release profile that turns on the test capability,
    # or one that reaches it, is refused, as is a reaching capability on by default or in an
    # original's build, and a declaration without the test capability.
    test_kconfig = decl["caps"][TEST_DOORS]["kconfig"]
    hold_kconfig = decl["caps"]["transmit-hold"]["kconfig"]
    expect("a release profile of every capability but the test doors passes",
           release_test_door_findings(decl, {"r": "CONFIG_WZ_CAP_PEER=y\n"
                                                  f"# CONFIG_{test_kconfig} is not set\n"}) == [])
    expect("a release profile that turns on the test doors, or a door that implies them, is refused",
           len(release_test_door_findings(decl, {"r": f"CONFIG_{test_kconfig}=y\n"})) == 1
           and "transmit-hold" in " ".join(release_test_door_findings(
               decl, {"r": f"CONFIG_{hold_kconfig}=y\n"})))
    on_default = dict(decl, caps={**decl["caps"], "transmit-hold": dict(decl["caps"]["transmit-hold"],
                                                                         default="on")})
    on_upstream = dict(decl, caps={**decl["caps"], "transmit-hold": dict(decl["caps"]["transmit-hold"],
                                                                          upstream_on=["zenoh-pico"])})
    expect("a capability that reaches the test doors on by default or in an original's build is refused",
           "default build" in " ".join(release_test_door_findings(on_default, {}))
           and "zenoh-pico" in " ".join(release_test_door_findings(on_upstream, {})))
    expect("a declaration without the test doors is refused",
           "not declared" in " ".join(release_test_door_findings(
               dict(decl, caps={k: v for k, v in decl["caps"].items() if k != TEST_DOORS}), {})))
    # The links whose code links `std` stay out of every release: a release profile that names one,
    # or a feature that reaches one, is refused, as is a guard naming a feature the crate lost.
    std_table = {"default": ["a"], "a": [], "b": ["transport-link-quic"], "host-std": [],
                 "transport-link-quic": ["dep:wz-link-quic"]}
    expect("a release profile of no std-only feature passes, and the guard names the crate's own",
           release_std_only_findings({"r": ["a"]}, std_table) == []
           and release_std_only_findings({}, manifest_features(MANIFESTS["pico"])) == [])
    expect("a release profile that names a std-only feature, or reaches one, is refused",
           len(release_std_only_findings({"r": ["a", "transport-link-quic"]}, std_table)) == 1
           and len(release_std_only_findings({"r": ["host-std"]}, std_table)) == 1
           and "release profile r" in " ".join(release_std_only_findings({"r": ["b"]}, std_table)))
    expect("a guard naming a feature the crate does not have is refused",
           "no feature" in " ".join(release_std_only_findings({}, {"default": []})))
    # A switch the port of a platform has not: the header rendered for that platform states it 0,
    # as zenoh-pico's own header there does (at 1 a program compiles the port's absent plane, as the
    # Windows release's header once did with the TLS stream's Mbed TLS includes), states the
    # capability it names by its own macro, and reads back as the build; with no platform the
    # switch is the declaration's answer. A platform nobody declared is refused.
    absent_rows = [(row["switch"], row["anchor"].removeprefix(PICO_DROP_IN), platform)
                   for row in decl["switches"]
                   if row.get("original") == "zenoh-pico" and row.get("class") == "maps"
                   and row["switch"].startswith("Z_FEATURE_")
                   and row["anchor"].removeprefix(PICO_DROP_IN) in caps
                   for platform in row.get("upstream_absent_on", [])]
    expect("the tls/ switch is one zenoh-pico's Windows ports have not",
           {("Z_FEATURE_LINK_TLS", "link-tls", "windows-x86_64-msvc"),
            ("Z_FEATURE_LINK_TLS", "link-tls", "windows-x86-msvc")} <= set(absent_rows))
    for switch, cid, platform in absent_rows:
        try:
            built = closure(caps, {cid})
            there = pico_config_header(decl, built, {}, platform=platform)
            bare = pico_config_header(decl, built, {})
        except (OSError, ValueError) as exc:
            expect(f"the header of {cid} renders for {platform} ({exc})", False)
            continue
        expect(f"the header for {platform} states {switch} 0 and {cid} by its macro, and reads it back",
               f"#define {switch} 0\n" in there
               and wz_feature_states(there).get(wz_feature_macro(cid)) == 1
               and cid in read_config(decl, there)
               and cid not in pico_header_features(decl, platform)
               and cid in wz_own_header_features(decl, platform))
        if switch not in header_unstated_switches(decl):
            expect(f"the header with no platform states {switch} as the build and {cid} by it alone",
                   f"#define {switch} 1\n" in bare and wz_feature_macro(cid) not in wz_feature_states(bare)
                   and cid in read_config(decl, bare))
    # What that 0 says is so: the memory of matched keys is the subscriber table's and registry's of
    # wz-session-core, which the pico library and its engine hold none of.
    holders = re.compile(r"\bSubscriber(Table|Registry)\b")
    expect("no source of the pico library or its engine names a table that keeps matched keys",
           not any(holders.search(path.read_text(encoding="utf-8"))
                   for crate in ("wz-capi-pico", "wz-capi-coop")
                   for path in (ROOT / "crates" / crate / "src").rglob("*.rs"))
           and holders.search((ROOT / "crates/wz-session-core/src/pubsub.rs").read_text(encoding="utf-8")) is not None)
    # A switch no wz header states (`header_unstated`): 0 in the header of every platform and of
    # none, its capability stated by its own macro and read back, while the size reference keeps
    # the switch on wherever zenoh-pico's port has it. The tls/ link's is one: at 1 a program
    # compiles zenoh-pico's TLS stream and its Mbed TLS 3 headers, which no wz build carries.
    unstated = header_unstated_switches(decl)
    expect("the tls/ switch is one no wz header states", "Z_FEATURE_LINK_TLS" in unstated)
    for row in decl["switches"]:
        if row.get("original") != "zenoh-pico" or row["switch"] not in unstated:
            continue
        switch, cid = row["switch"], row["anchor"].removeprefix(PICO_DROP_IN)
        built = closure(caps, {cid})
        for platform in [None, *(p["id"] for p in decl["platforms"])]:
            try:
                header = pico_config_header(decl, built, {}, platform=platform)
            except (OSError, ValueError) as exc:
                expect(f"the header of {cid} renders for {platform or 'no platform'} ({exc})", False)
                continue
            expect(f"the header for {platform or 'no platform'} states {switch} 0 and {cid} by its macro",
                   f"#define {switch} 0\n" in header
                   and wz_feature_states(header).get(wz_feature_macro(cid)) == 1
                   and cid in read_config(decl, header)
                   and cid in wz_own_header_features(decl, platform))
        expect(f"the size reference keeps {switch} where zenoh-pico's port has it",
               all(pico_reference(decl, built, p["triple"])[switch] == 1
                   for p in decl["platforms"] if p["id"] not in row.get("upstream_absent_on", [])))
    # A switch whose capability a session's policy turns on (`policy_held_switches`): 0 in every
    # header and in the size reference whatever the build carries, the capability stated by its own
    # macro and read back, as a session that states nothing behaves. The local delivery switches lay
    # out option structs, so they are their layout capabilities' and no policy holds them.
    held = policy_held_switches(decl)
    expect("the multicast declarations switch is the one a session's policy holds",
           held == {"Z_FEATURE_MULTICAST_DECLARATIONS"})
    expect("the local delivery switches are the locality fields' layout",
           pico_rows_to(decl["switches"], "locality-options-sub") == ["Z_FEATURE_LOCAL_SUBSCRIBER"]
           and pico_rows_to(decl["switches"], "locality-options-query") == ["Z_FEATURE_LOCAL_QUERYABLE"]
           and not pico_rows_to(decl["switches"], "local-subscriber")
           and not pico_rows_to(decl["switches"], "local-queryable"))
    for row in decl["switches"]:
        if row.get("original") != "zenoh-pico" or row["switch"] not in held:
            continue
        switch, cid = row["switch"], row["anchor"].removeprefix(PICO_DROP_IN)
        built = closure(caps, {cid})
        for platform in [None, *(p["id"] for p in decl["platforms"])]:
            try:
                header = pico_config_header(decl, built, {}, platform=platform)
            except (OSError, ValueError) as exc:
                expect(f"the header of {cid} renders for {platform or 'no platform'} ({exc})", False)
                continue
            expect(f"the header for {platform or 'no platform'} states {switch} at its policy's default "
                   f"and {cid} by its macro",
                   f"#define {switch} 0\n" in header
                   and wz_feature_states(header).get(wz_feature_macro(cid)) == 1
                   and cid in read_config(decl, header)
                   and cid in wz_own_header_features(decl, platform)
                   and cid not in pico_header_features(decl, platform))
        expect(f"the size reference states {switch} as a session that states nothing has it",
               pico_reference(decl, built)[switch] == 0
               and all(pico_reference(decl, built, p["triple"])[switch] == 0 for p in decl["platforms"]))
    on_by_default = {**decl, "policies": [{**p, "default": "on"} if p.get("capability") == "multicast-declarations"
                                          else p for p in decl["policies"]]}
    expect("a behaviour a session has by default is stated by its switch",
           "Z_FEATURE_MULTICAST_DECLARATIONS" not in policy_held_switches(on_by_default)
           and pico_reference(on_by_default, closure(caps, {"multicast-declarations"}))[
               "Z_FEATURE_MULTICAST_DECLARATIONS"] == 1)
    try:
        absent_switches(decl, "no-such-platform")
        expect("a header for a platform nobody declared is refused", False)
    except ValueError:
        pass
    expect("a capability's macro states it whatever its switch says",
           "query" not in read_config(decl, "#define Z_FEATURE_QUERY 1\n#define ZEXT_FEATURE_QUERY 0\n")
           and "query" in read_config(decl, "#define Z_FEATURE_QUERY 0\n#define ZEXT_FEATURE_QUERY 1\n"))
    stated_limits = limit_rows(decl)
    if stated_limits:
        switch0, lid0 = stated_limits[0]
        expect("a limit the environment states is its value switch's value",
               pico_config_values(decl, set(), {switch0: "1"}, {f"WZ_LIMIT_{lid0}": "7"})[switch0] == "7"
               and pico_config_values(decl, set(), {switch0: "1"}, {})[switch0] == "1")
    # The round trip, on the pinned template and the real manifest: the header of a build reads
    # back, through `--features pico`, as a build with the
    # same header-stated capabilities, and the build's arm switches are what it was built with.
    pico_table = manifest_features(MANIFESTS["pico"])
    header_caps = pico_header_features(decl)
    for engine, asked in (("default", []), ("default", ["app-transport", "e2e-sender", "locality-options-sub"]),
                          ("coop", ["peer", "multicast-declarations", "local-queryable"]),
                          ("coop", ["query", "queryable"]), ("coop", ["peer", "multi-thread", "liveliness"])):
        label = f"{engine} {','.join(asked) or 'defaults'}"
        enabled = pico_build_features(engine, asked, pico_table)
        try:
            rendered = pico_config_header(decl, enabled, {})
        except (OSError, ValueError) as exc:
            expect(f"the header of the {label} build renders ({exc})", False)
            continue
        expect(f"the header of the {label} build states no capability against another",
               pico_header_conflicts(decl, "pico", rendered) == [])
        back = coop_features(features_for(decl, "pico", read_config(decl, rendered)))
        expect(f"the header of the {label} build reads back as that build",
               enabled_features(pico_table, back) & header_caps == enabled & header_caps)
        expect(f"the header of the {label} build states each capability of wz's own as it has it",
               wz_feature_states(rendered) == {wz_feature_macro(cid): int(cid in enabled) for cid in own})
        flags_on, flags_off = pico_flag_states(rendered)
        expect(f"the header of the {label} build states its threading arm and the unstable API",
               ("Z_FEATURE_MULTI_THREAD" in flags_on) == ("multi-thread" in enabled)
               and ("Z_FEATURE_UNSTABLE_API" in flags_on) == ("unstable-api" in enabled)
               and "Z_FEATURE_UNSTABLE_API" in flags_on | flags_off)
        expect(f"the header of the {label} build states no receive cache, as zenoh-pico's default",
               "Z_FEATURE_RX_CACHE" in flags_off)
        if engine == "default" and not asked:
            # The default build is zenoh-pico's own default arm, which has neither
            # (`vendor/zenoh-pico/cmake/feature_config.cmake` @
            # `set(Z_FEATURE_UNSTABLE_API 0 CACHE STRING "Toggle unstable Zenoh-C API")`).
            expect("the default build's header has neither the unstable API nor the advanced plane, "
                   "as zenoh-pico's default arm",
                   {"Z_FEATURE_UNSTABLE_API", "Z_FEATURE_ADVANCED_PUBLICATION"} <= flags_off)
    try:
        pico_build_features("coop", ["no-such-feature"], pico_table)
        expect("a feature the pico crate lacks is refused", False)
    except KeyError:
        pass
    # A build of no capability names its ABI's base alone, the ABI's one engine among it.
    expect("cargo args of nothing name the ABI's base, its engine",
           cargo_args(decl, "c", set()) == "--no-default-features --features os-host")
    expect("a build with the router node runs on the ABI's one engine, named first",
           features_for(decl, "c", {"router-node"})[0] == "os-host"
           and features_for(decl, "pico", set()) == ["os-host"])
    expect("cargo args name the base then the closure",
           cargo_args(decl, "pico", {"peer", "scout"}).endswith("os-host,link-udp,scout,peer")
           and cargo_args(decl, "pico", {"peer"}).endswith("os-host,peer"))
    # A global axis's chosen option names its features beside the list: the moment a session's
    # tables take their memory is a form no capability states (table-memory).
    class ChosenSym:
        def __init__(self, chosen: bool):
            self.tri_value = 2 if chosen else 0

    class Chosen:
        def __init__(self, on: set[str]):
            self.syms = {name: ChosenSym(name in on) for name in (
                "WZ_TABLE_MEMORY_AT_OPEN", "WZ_TABLE_MEMORY_ON_USE")}

    expect("the chosen table-memory option names its features, an unchosen one none, and a tree "
           "without the axis's symbols none",
           axis_option_features(decl, Chosen({"WZ_TABLE_MEMORY_ON_USE"})) == ["tables-on-use"]
           and axis_option_features(decl, Chosen({"WZ_TABLE_MEMORY_AT_OPEN"})) == []
           and axis_option_features(decl, type("NoAxis", (), {"syms": {}})()) == [])
    expect("an option's features are an array of names, on a global axis only",
           any("features" in p for p in validate_images(
               {"axis": [{"id": "form"}], "axis_option": [{"id": "t", "axis": "form",
                                                            "features": "x"}]}))
           and any("features" in p for p in validate_images(
               {"image": [{"id": "i", "dir": "d"}], "axis": [{"id": "a", "image": "i"}],
                "axis_option": [{"id": "t", "axis": "a", "features": ["x"]}]}))
           and not [p for p in validate_images(
               {"axis": [{"id": "form"}], "axis_option": [{"id": "t", "axis": "form",
                                                            "features": ["x"]}]})
               if "features" in p])
    kconfig = emit_kconfig_capabilities(decl)
    def selected(symbol: str) -> set[str]:
        entry = kconfig.split(f"\nconfig {symbol}\n", 1)[1].split("\nconfig ", 1)[0]
        return set(re.findall(r"^\tselect (\w+)$", entry, re.M))

    expect("the peer role selects no scout in the Kconfig, and what finds and is found by one both",
           "WZ_CAP_SCOUT" not in selected("WZ_CAP_PEER")
           and {"WZ_CAP_PEER", "WZ_CAP_SCOUT"} <= selected("WZ_CAP_PEER_SCOUTING"))
    expect("every capability has a config entry",
           all(f"config {c['kconfig']}\n" in kconfig for c in caps.values()))
    # The manifest check must be able to fail: a manifest that loses an edge, or gains a feature.
    good = manifest_features(MANIFESTS["pico"])
    expect("the shipped pico manifest passes", check_manifest(decl, "pico", good) == [])
    # The cooperative list is the arm's with its engine named first, each feature once: the raw
    # Ethernet group and the multicast group it implies stay, and so does gossip.
    arm = features_for(decl, "pico", {"peer", "query", "raweth-transport", "gossip"})
    coop = coop_features(arm)
    expect("the cooperative list names its engine first, each feature once",
           coop[0] == "os-host" and len(coop) == len(set(coop))
           and coop_features(["peer", "os-host", "peer"]) == ["os-host", "peer"])
    expect("the cooperative list keeps the arm",
           {"link-udp", "peer", "query", "multicast-transport", "raweth-transport",
            "gossip"} <= set(coop))
    base = decl["base"]["pico"]
    shared = features_for(decl, "pico", {"peer", "query"})
    expect("the base is the cooperative engine on the host's own calls, and names no std",
           base == ["os-host"] and BASE_ENGINE_FEATURE == "os-host")
    expect("the pico ABI's engine is the cooperative list, and another ABI's list is its own",
           engine_features("pico", base, shared, good) == coop_features(shared)
           and engine_features("c", decl["base"]["c"], features_for(decl, "c", set()), {})
           == features_for(decl, "c", set()))

    def refusal(abi: str, feats: list[str], table: dict = good) -> str:
        try:
            engine_features(abi, decl["base"][abi], feats, table)
        except PresetError as exc:
            return str(exc)
        return ""

    expect("the shipped table refuses none of the arm",
           refusal("pico", arm) == "")
    expect("the cargo arguments of a list are the list's",
           cargo_args_of(["os-host", "peer"]) == "--no-default-features --features os-host,peer"
           and cargo_args_of([]) == "--no-default-features")

    def refusal_text(call) -> str:
        try:
            call()
        except PresetError as exc:
            return str(exc)
        return ""

    # What the pico crate refuses on an engine is read from its own `compile_error!`s: a
    # refusal the feature list decides is one, a refusal the target decides is not, a commented one
    # and a cfg of another item are none.
    told = compile_refusals(
        '// #[cfg(feature = "commented")]\n// compile_error!("no");\n'
        '#[cfg(all(feature = "a", not(feature = "os-host")))]\ncompile_error!("a // b");\n'
        '#[cfg(feature = "b")]\nfn b() {}\n'
        '#[cfg(all(feature = "c", target_os = "linux"))]\n#[rustfmt::skip]\ncompile_error!("c");\n')
    expect("a crate's refusals are the cfgs of its compile_error!s, comments and other items not",
           told == [("all", [("kv", "feature", "a"), ("not", [("kv", "feature", "os-host")])]),
                    ("all", [("kv", "feature", "c"), ("kv", "target_os", "linux")])])
    expect("a list is refused what its features decide, not what its target does",
           crate_refused(["b", "a", "c"], {"b": [], "a": [], "c": []}, ["b"], tuple(told)) == ["a"]
           and crate_refused(["b", "c"], {"b": [], "c": []}, ["b"], tuple(told)) == []
           and crate_refused(["os-host", "a"], {"os-host": [], "a": []}, ["os-host"], tuple(told)) == [])
    # The shipped crate: each feature alone on its engine, and what its source refuses there
    # (`link-tls` with no secure channel under it, and the TLS material policies with no TLS link).
    # Turned red by a refusal the generator misses or one it makes up.
    alone_coop = {f for f in good if f != "default"
                  and crate_refused([BASE_ENGINE_FEATURE, f], good, [BASE_ENGINE_FEATURE])}
    expect("the engine is refused what the pico crate's source refuses it, and no more",
           alone_coop == {"transport-link-quic", "link-tls", "os-zephyr", "pinning-lock",
                          "tls-material-at-link", "tls-empty-roots-refused"})
    expect("a feature the crate refuses on the cooperative engine is refused by name there, and "
           "built with what it asks for",
           "transport-link-quic"
           in refusal_text(lambda: build_named_features("coop", ["transport-link-quic"], good))
           and build_named_features("coop", ["host-std", "transport-link-quic"], good)[-1]
           == "transport-link-quic")

    # The host benches' engine: named, it is taken as named and anything else is refused; unnamed, it
    # is the pico ABI's, the cooperative one.
    expect("a bench takes the engine it is told and refuses a name that is no engine",
           bench_engine("coop") == "coop" and bench_engine("") == "coop"
           and "tokio" in refusal_text(lambda: bench_engine("tokio"))
           and "fast" in refusal_text(lambda: bench_engine("fast")))
    expect("the default build is the cooperative engine's",
           pico_build_features("default", [], good) == enabled_features(good, ["default"])
           and "os-host" in pico_build_features("default", [], good))
    on_coop = enabled_features(good, build_named_features("coop", [], good))
    expect("the default build is the crate's default capabilities on its engine",
           "os-host" in on_coop
           and set(coop_features(list(good["default"]))) <= on_coop
           and build_cargo_args("coop", [], good).startswith(
               "--no-default-features --features abi/os-host,")
           and build_cargo_args("coop", ["app-transport"], good).endswith(",abi/app-transport"))
    expect("a capability asked of the default build is built, and an engine that is none refused",
           "gossip" in build_named_features("coop", ["gossip"], good)
           and "tokio" in refusal_text(lambda: build_named_features("tokio", [], good))
           and "fast" in refusal_text(lambda: build_named_features("fast", [], good)))
    expect("the pico C library takes the ABI crate by the dependency its features are named through",
           f'{PICO_ARTIFACT_DEP} = {{ package = "wz-capi-pico"'
           in (ROOT / "crates" / PICO_ARTIFACT / "Cargo.toml").read_text(encoding="utf-8"))
    # The standard library is the engine's: the cooperative engine's library has no std form, so a
    # bench that names one is refused by name.
    expect("the engine's library has the one standard library its engine decides",
           engine_stdlib("coop") == "nostd" and engine_stdlib("coop", "nostd") == "nostd")
    expect("a form the crate does not build, or a standard library that is none, is refused by name",
           "cooperative" in refusal_text(lambda: engine_stdlib("coop", "std"))
           and "tokio" in refusal_text(lambda: engine_stdlib("tokio"))
           and "alloc" in refusal_text(lambda: engine_stdlib("coop", "alloc"))
           and "fast" in refusal_text(lambda: engine_stdlib("fast")))
    # The C library has no std form (S1): the crate has no `std` feature and none of its features
    # names one.
    expect("the manifest has no std feature, and no feature names one",
           "std" not in good and not {name for name, feats in good.items() if "std" in feats})
    expect("the preset's feature list refuses an engine that is none before it resolves the preset",
           "fast" in refusal_text(lambda: preset_feature_list("fast", [], good)))

    if kconfiglib_module() is not None:
        # A bench against zenoh-pico builds pico's preset: the list parity's arm W is built from, on the
        # engine the bench names, without the planes pico's own default build does not have.
        preset = pico_bench_configuration()
        on_preset = preset_named_features("coop", [], good, "nostd", decl, preset)
        expect("a bench against zenoh-pico builds the preset parity builds, on the cooperative engine",
               on_preset == resolved_features(decl, "pico", configuration_of("pico", []))
               and on_preset[0] == BASE_ENGINE_FEATURE
               and {"peer", "multicast-transport", "scout", "query", "queryable", "liveliness",
                    "multi-thread"} <= set(on_preset))
        expect("zenoh-pico's preset leaves out the planes pico's default build does not have",
               not {"advanced", "connectivity", "unstable-api", "config-policy", "conformance-digest",
                    "device-requires"} & preset_features("coop", [], good, None, decl, preset))
        expect("a capability asked over the preset is built, and an engine that is none refused",
               preset_named_features("coop", ["app-transport"], good, None, decl, preset)[-1] == "app-transport"
               and "unstable-api" in preset_features("coop", ["app-transport"], good, None, decl, preset)
               and preset_named_features("coop", ["gossip"], good, None, decl, preset)[-1] == "gossip"
               and "tokio" in refusal_text(
                   lambda: preset_named_features("tokio", [], good, None, decl, preset)))
        expect("the reference of the preset is pico's default build on the switches wz answers",
               {k: v for k, v in pico_reference(decl, preset_features("coop", [], good, None, decl, preset)).items()
                if k in ("Z_FEATURE_ADVANCED_PUBLICATION", "Z_FEATURE_CONNECTIVITY", "Z_FEATURE_UNSTABLE_API",
                         "Z_FEATURE_UNICAST_PEER", "Z_FEATURE_LIVELINESS")}
               == {"Z_FEATURE_ADVANCED_PUBLICATION": 0, "Z_FEATURE_CONNECTIVITY": 0,
                   "Z_FEATURE_UNSTABLE_API": 0, "Z_FEATURE_UNICAST_PEER": 1, "Z_FEATURE_LIVELINESS": 1})
        # Layer E's default arm is zenoh-pico configured with no switch, and wz's build of it is the
        # build zenoh-pico's defconfig resolves to: the header that configuration installs reads so.
        import upstream_switch_map as usm
        own = usm.render_config(
            (PICO_SOURCE / "include" / "zenoh-pico" / "config.h.in").read_text(encoding="utf-8"),
            usm.cmake_defaults(usm.pico_cmake_text(PICO_SOURCE)))
        expect("zenoh-pico's own default header reads as the build its defconfig resolves to",
               engine_features("pico", decl["base"]["pico"],
                               features_for(decl, "pico", engine_provided(decl, read_config(decl, own))),
                               manifest_features(MANIFESTS["pico"]))
               == original_features("zenoh-pico"))
        # Red if the switch configuration is read other than CMake runs it: a cache entry given
        # (`-D`) that a later default overrides, a FORCE in a branch not taken that is applied, one
        # in a branch taken that is not, or an `elseif`/`else` that runs beside the branch taken.
        cm = ('set(A 1 CACHE STRING "a")\nset(B 0 CACHE STRING "b")\nset(C 1 CACHE STRING "c")\n'
              'if(A AND NOT B)\n  set(C 0 CACHE STRING "c" FORCE)\nendif()\n'
              'if(L STREQUAL "x")\n  set(D 1 CACHE STRING "d" FORCE)\nelseif(B)\n  set(D 2 CACHE STRING "d" FORCE)\n'
              'else()\n  set(D 3 CACHE STRING "d" FORCE)\nendif()\n'
              'configure_file(${X}/zenoh-pico/config.h.in ${Y}/config.h @ONLY)\nset(A 9 CACHE STRING "a" FORCE)\n')
        got_cm = {k: v for k, v in cmake_configure(cm, {}, {"L": "y"}).items() if k != "L"}
        expect("a configure runs its defaults, its FORCEs in the branches taken, and stops at config.h",
               got_cm == {"A": "1", "B": "0", "C": "0", "D": "3"})
        got_given = cmake_configure(cm, {"A": "0", "B": "1"}, {"L": "x"})
        expect("an option given on the command line holds over a default, and a FORCE it disarms is not run",
               (got_given["A"], got_given["B"], got_given["C"], got_given["D"]) == ("0", "1", "1", "1"))
        # Red if a configure that stops, a name the configure is not given, or a command or an
        # operator this reader does not run is read as anything but a refusal.
        for what, text, facts in (
                ("a FATAL_ERROR in a branch taken", 'set(A 1 CACHE STRING "a")\nif(A)\n  message(FATAL_ERROR "no")\n'
                 'endif()\nconfigure_file(config.h.in o)\n', {}),
                ("a name no one sets", 'if(NOPE)\nendif()\nconfigure_file(config.h.in o)\n', {}),
                ("a command not run", 'include(other)\nconfigure_file(config.h.in o)\n', {}),
                ("an operator not evaluated", 'if(DEFINED A)\nendif()\nconfigure_file(config.h.in o)\n', {}),
                ("no rendering of config.h", 'set(A 1 CACHE STRING "a")\n', {})):
            try:
                cmake_configure(text, {}, facts)
                refused = ""
            except CMakeRefused as exc:
                refused = str(exc)
            expect(f"{what} is refused", bool(refused))
        arms_text = PICO_HEADER_ARMS.read_text(encoding="utf-8")
        arms = pico_header_arms(arms_text)
        # Red if the configure of no option gives another header than zenoh-pico's defaults, which
        # the reader of pico's own default build above reads.
        bare = arms._replace(options={**arms.options, "bare": {}})
        expect("an arm of no option renders zenoh-pico's own default header", pico_arm_header(bare, "bare") == own)
        derived = lane_forms_derived(decl, arms_text)["pico-header-arms"][2]
        # Red if an arm's form is not what its options make: the reference build's channel is the
        # host's in the place of Mbed TLS, the single-threaded arm has no thread, the default arm no
        # unstable API.
        expect("each arm's form is the features its options' header states",
               "abi/transport-link-tls" in derived["reference"].split(",")
               and "abi/tls-mbedtls" not in derived["reference"].split(",")
               and "abi/tls-mbedtls" in derived["local"].split(",")
               and "abi/multi-thread" not in derived["st"].split(",")
               and "abi/multi-thread" in derived["reference"].split(",")
               and "abi/unstable-api" not in derived["default"].split(",")
               and set(derived) == set(arms.options))
        # Red if a switch a FORCE of zenoh-pico's turns back off is read as the option asked it.
        forced = arms._replace(options={**arms.options, "forced": {"Z_FEATURE_CONNECTIVITY": "1"}})
        expect("an option zenoh-pico's configuration forces off renders off",
               "#define Z_FEATURE_CONNECTIVITY 0" in pico_arm_header(forced, "forced").splitlines())
        for what, text in (("a row of no kind", arms_text + '"other x" = "y"\n'),
                           ("an option that is no CMake name", arms_text.replace('"arm st Z_FEATURE_MULTI_THREAD"',
                                                                               '"arm st z_multi"')),
                           ("a channel of no arm", arms_text.replace('"tls reference"', '"tls zz"'))):
            try:
                pico_header_arms(text)
                bad_arms = ""
            except ValueError as exc:
                bad_arms = str(exc)
            # Red if a declaration a lane would read wrong is taken.
            expect(f"{what} in the declaration of the arms is refused", bool(bad_arms))
        # Red if a set with no form is written, which a lane would read as nothing to build.
        expect("a derived set with no form is left out",
               "pico-header-arms" not in lane_forms_derived(decl, "\n"))
        import row_table

        emitted = row_table.parse(emit_lane_forms(decl))
        # Red if the derived file is not a table of lane forms that holds every derived set.
        expect("the derived forms are a table of lane forms with each set",
               set(row_table.grouped(emitted, "forms"))
               == {"pico-header-arms", "wz-domain-bundles", "zenoh-examples"})
        # Red if the row C1cn builds names other features than the build its environment is
        # resolved and judged for (`stand_in_builds`).
        expect("the form of the family's zenoh on the cooperative engine is the stand-in build judged here",
               [("core", "wz-zenoh", row_table.form(emitted, "zenoh-examples", "coop").split(","))]
               == stand_in_builds())
        # Every bench of the pico library builds that preset: the cargo words the rtt, thr, nodrop,
        # profile and tids modes and the batch arm build from name its list and nothing else.
        expect("a bench's cargo words name the preset's features on its engine, and what is asked over them",
               bench_cargo_args("coop", [], good, decl, preset)
               == "--no-default-features --features " + ",".join(f"{PICO_ARTIFACT_DEP}/{f}" for f in on_preset)
               and bench_cargo_args("coop", ["app-transport"], good, decl, preset).endswith(",abi/app-transport")
               and "abi/advanced" not in bench_cargo_args("coop", [], good, decl, preset).split(","))
        # A test of the crate itself reads the preset's arena and stack in the build the bench's library is
        # made as: the same list, named on wz-capi-pico rather than through its dependency.
        expect("the preset's feature list is the bench's build, named on the ABI crate itself",
               preset_feature_list("coop", [], good, decl, preset) == ",".join(on_preset)
               and bench_cargo_args("coop", [], good, decl, preset)
               == "--no-default-features --features " + ",".join(
                   f"{PICO_ARTIFACT_DEP}/{f}" for f in preset_feature_list("coop", [], good, decl, preset).split(","))
               and preset_feature_list("coop", ["app-transport"], good, decl, preset).endswith(",app-transport")
               and "advanced" not in preset_feature_list("coop", [], good, decl, preset).split(","))
        # The zenoh-pico preset's tables take their memory on use, as zenoh-pico allocates; the
        # release library and its like-for-like twin keep the open's (D12).
        expect("zenoh-pico's preset takes its tables' memory on use and the release profiles at the open",
               "tables-on-use" in on_preset
               and "tables-on-use" not in resolved_features(decl, "pico", resolve([PACKAGE_PICO_PROFILE]))
               and "tables-on-use" not in resolved_features(
                   decl, "pico", resolve([PROFILES / "host-peer.conf"])))
        expect("a bench's form is the one its engine builds, and a standard library of the other is refused",
               preset_named_features("coop", [], good, "nostd", decl, preset)
               == preset_named_features("coop", [], good, None, decl, preset)
               and "cooperative" in refusal_text(lambda: preset_named_features("coop", [], good, "std", decl, preset))
               and "alloc" in refusal_text(
                   lambda: preset_named_features("coop", [], good, "alloc", decl, preset)))
    # The conformance statement (decision C15) states the build the feature list makes, every
    # capability of the ABI on or off, every limit and policy, and a digest of only those values.
    defaults = {lim["id"]: lim["default"] for lim in decl["limits"]}
    upstream = {pol["id"]: pol["default"] for pol in decl["policies"]}
    stated = conformance_statement(decl, "pico", arm, defaults, upstream, {"kind": "test"})
    pico_caps = [cid for cid in decl["order"] if "pico" in caps[cid]["abis"]]
    expect("a statement lists every capability of its ABI, the off ones too, in declared order",
           [c["id"] for c in stated["capabilities"]] == pico_caps
           and {c["id"] for c in stated["capabilities"] if c["supported"]} == set(arm) & set(pico_caps)
           and any(not c["supported"] for c in stated["capabilities"]))
    expect("a statement lists every limit and every policy with its value",
           [x["id"] for x in stated["limits"]] == [lim["id"] for lim in decl["limits"]]
           and [p["id"] for p in stated["policies"]] == [pol["id"] for pol in decl["policies"]])
    moved = dict(decl, facts=[dict(f, pico="moved") for f in decl.get("facts", []) if "pico" in f])
    expect("a statement lists its ABI's protocol facts, and they are outside the digest",
           [f["id"] for f in stated["facts"]] == [f["id"] for f in decl.get("facts", []) if "pico" in f]
           and conformance_statement(moved, "pico", arm, defaults, upstream, {"kind": "test"})["digest"]
           == stated["digest"])
    expect("a protocol fact without a value, or without a file that holds it, is refused",
           len(validate_facts([{"id": "x", "help": "h"}])) == 2
           and len(validate_facts([{"id": "x", "pico": "1", "holds": ["a/b"], "help": "h"}])) == 1
           and len(validate_facts([{"id": "x", "pico": "1", "lacks": ["/a @ t"], "help": "h"}])) == 1
           and not validate_facts([{"id": "x", "pico": "1", "holds": ["a/b @ n"],
                                    "lacks": ["a/c @ m"], "help": "h"}]))
    expect("the digest does not depend on where the values were read from",
           conformance_statement(decl, "pico", arm, defaults, upstream, {"kind": "other"})["digest"]
           == stated["digest"] and stated["digest"].startswith("sha256:"))
    one_off = dict(defaults)
    one_off[decl["limits"][0]["id"]] += 1
    flipped = dict(upstream)
    if decl["policies"]:
        pol0 = decl["policies"][0]
        flipped[pol0["id"]] = next(v for v in pol0.get("choices", ["on", "off"]) if v != pol0["default"])
    expect("a build that differs in one limit, one policy or one capability has another digest",
           conformance_statement(decl, "pico", arm, one_off, upstream, {})["digest"] != stated["digest"]
           and (not decl["policies"] or conformance_statement(
               decl, "pico", arm, defaults, flipped, {})["digest"] != stated["digest"])
           and conformance_statement(decl, "pico", arm[:-1], defaults, upstream, {})["digest"]
           != stated["digest"])
    # The build script's digest form (wz-conformance-build, `the_fixture_has_the_canonical_form_
    # and_digest_wz_config_gives_it`) asserts this same value of this same fixture: the two
    # writers of the canonical form cannot drift apart unseen.
    fixture = {"format": STATEMENT_FORMAT, "format_version": 1, "catalog_version": 7, "abi": "pico",
               "engine": "tokio", "platform": "host",
               "arm": [{"id": "x-arm", "on": True}],
               "capabilities": [{"id": "a-cap", "supported": True}, {"id": "b-cap", "supported": False}],
               "limits": [{"id": "L_ONE", "value": 256}, {"id": "L_TWO", "value": 0}],
               "policies": [{"id": "p-one", "value": "on"}, {"id": "p-two", "value": "os-default"}]}
    expect("the build script's digest form gives the fixture the digest this one does",
           statement_digest(fixture)
           == "sha256:dfa69c02112cb5a58e9a3218eda38afcf07323ca53c4941b3d2c338fefe5e740")
    # A size row is held to what the build compiles (`build_digest`), so the catalogue gaining a
    # capability off, a limit at its default or a policy at the original's own value leaves it.
    gained = {**stated,
              "capabilities": stated["capabilities"] + [{"id": "selftest-cap", "supported": False}],
              "limits": stated["limits"] + [{"id": "SELFTEST_LIMIT", "value": 7, "default": 7}],
              "policies": stated["policies"] + [{"id": "selftest-policy", "value": "a", "upstream": "a"}]}
    expect("a statement whose catalogue gained an entry off, at its default or at the original's "
           "own value is another statement of the same build",
           statement_digest(gained) != stated["digest"] and build_digest(gained) == build_digest(stated))
    turned = [
        {**gained, "capabilities": stated["capabilities"] + [{"id": "selftest-cap", "supported": True}]},
        {**gained, "limits": stated["limits"] + [{"id": "SELFTEST_LIMIT", "value": 8, "default": 7}]},
        {**gained, "policies": stated["policies"] + [{"id": "selftest-policy", "value": "b", "upstream": "a"}]},
        {**gained, "arm": stated["arm"] + [{"id": "selftest-arm", "on": True}]},
        {**gained, "engine": "selftest-engine"},
    ]
    expect("a build with one more capability or layout switch on, a limit off its default, a policy "
           "off the original's own value or another engine is another build",
           len({build_digest(s) for s in turned} | {build_digest(stated)}) == len(turned) + 1)
    expect("the build digest does not follow the order a statement lists its entries in",
           build_digest({**stated, "capabilities": stated["capabilities"][::-1],
                         "limits": stated["limits"][::-1], "policies": stated["policies"][::-1]})
           == build_digest(stated))
    # The rows of deploy/pico_host_ceiling.json hold digests of this form: a change of the form is a
    # lock of every such row again, so the form is pinned on a fixture.
    build_fixture = {"abi": "pico", "engine": "tokio", "platform": "host",
                     "arm": [{"id": "x-arm", "on": True}, {"id": "y-arm", "on": False}],
                     "capabilities": [{"id": "a-cap", "supported": True}, {"id": "b-cap", "supported": False}],
                     "limits": [{"id": "L_ONE", "value": 256, "default": 16},
                                {"id": "L_TWO", "value": 0, "default": 0}],
                     "policies": [{"id": "p-one", "value": "on", "upstream": "off"},
                                  {"id": "p-two", "value": "os-default", "upstream": "os-default"}]}
    expect("the build digest's form gives its fixture the digest the size rows were locked with",
           build_digest(build_fixture)
           == "sha256:522c11b50e0c45aace1a01d5939d4079922253dffcb58d48cba07bc53bf09be4")
    on_coop = conformance_statement(decl, "pico", coop, defaults, upstream, {})
    on_zephyr = conformance_statement(
        decl, "pico", ["os-zephyr"] + [f for f in coop if f != "os-host"], defaults,
        upstream, {})
    expect("a statement names its engine and platform: a pico build is the cooperative engine's "
           "whatever it names, and its platform moves the digest alone",
           stated["engine"] == "coop" and stated["platform"] == "host"
           and on_coop["engine"] == "coop"
           and conformance_statement(decl, "pico", [f for f in coop if f != "os-host"], defaults,
                                     upstream, {})["engine"] == "coop"
           and on_zephyr["engine"] == "coop" and on_zephyr["platform"] == "zephyr"
           and on_zephyr["digest"] != on_coop["digest"]
           and conformance_statement(decl, "c", ["os-zephyr"], defaults,
                                     upstream, {})["platform"] == "host")
    c_coop = env_statement(decl, "c", ["os-host"], {}, {})
    c_router = env_statement(decl, "c", ["os-host", "router-node"], {}, {})
    expect("a zenoh-c build states its one engine, the cooperative one, a router's among them",
           c_coop["engine"] == "coop" and c_router["engine"] == "coop"
           and env_statement(decl, "c", [], {}, {})["engine"] == "coop")
    # The zenoh-c drop-in (decision C15, step 15c): the arm its header selects is in the statement
    # and in the digest, and nothing else of the header is read.
    c_arm = arm_switches(decl, "c")
    shm_row = next(r for r in decl["switches"] if r.get("original") == "zenoh-c"
                   and r.get("macro") == "Z_FEATURE_SHARED_MEMORY")
    plain = zenoh_c_header_statement(decl, "", "zenoh_configure.h")
    shm = zenoh_c_header_statement(decl, "#define Z_FEATURE_SHARED_MEMORY\n", "zenoh_configure.h")
    expect("the zenoh-c ABI states its layout arm and the pico ABI has none",
           c_arm and arm_switches(decl, "pico") == [] and arm_switches(decl, "core") == []
           and [a["id"] for a in plain["arm"]] == c_arm and stated["arm"] == [])
    expect("a zenoh_configure.h that defines shared memory states that arm and another digest",
           {a["id"]: a["on"] for a in shm["arm"]}[shm_row["anchor"].removeprefix(ZENOH_C_DROP_IN)]
           and not {a["id"]: a["on"] for a in plain["arm"]}[
               shm_row["anchor"].removeprefix(ZENOH_C_DROP_IN)]
           and shm["digest"] != plain["digest"]
           and shm["capabilities"] == plain["capabilities"])
    expect("the zenoh-c header's statement is the default build's, its arm added",
           {c["id"] for c in plain["capabilities"] if c["supported"]}
           == set(features_for(decl, "c", {cid for cid, cap in caps.items() if default_on(cap, "c")}))
           & {cid for cid in decl["order"] if "c" in caps[cid]["abis"]}
           and all(x["value"] == x["default"] for x in plain["limits"])
           and plain["derived_from"] == {"kind": "zenoh-c-header", "inputs": ["zenoh_configure.h"]})
    items = emit_rust_conformance_items(decl)
    expect("the build script's questions are every capability, limit and policy of the declaration",
           all(f'("{cid}", ' in items or f'        "{cid}",' in items for cid in decl["order"])
           and all(f'"{lim["kconfig"]}"' in items for lim in decl["limits"])
           and all(f'"{pol["kconfig"]}"' in items for pol in decl["policies"]))
    expect("the build script is told each policy a capability carries, by its environment name",
           "pub const CARRIED: &[(&str, &str)] = &[\n" in items
           and all(f'("{pol["kconfig"]}","{pol["capability"]}"),'
                   in re.sub(r"\s", "", items.split("pub const CARRIED")[1]).replace(",)", ")")
                   for pol in decl["policies"] if "capability" in pol))
    expect("a word that would need escaping is refused, never escaped",
           not _refuses_word("a-cap") and _refuses_word('a"cap') and _refuses_word("a cap"))
    # The vectors the build script's test reproduces (decision C15): the environment is read as the
    # build script reads it, and the file reaches every axis of the declaration.
    lim0, pol0 = decl["limits"][0], decl["policies"][0]
    other0 = next(v for v in policy_values(pol0) if v != pol0["default"])
    from_env = env_statement(decl, "pico", arm, {lim0["kconfig"]: str(lim0["default"] + 1),
                                                pol0["kconfig"]: other0}, {})
    expect("a build's environment states its limits and policies, and stating a default is "
           "stating nothing",
           {x["id"]: x["value"] for x in from_env["limits"]}[lim0["id"]] == lim0["default"] + 1
           and {p["id"]: p["value"] for p in from_env["policies"]}[pol0["id"]] == other0
           and env_statement(decl, "pico", arm, {lim0["kconfig"]: str(lim0["default"])},
                             {})["digest"] == env_statement(decl, "pico", arm, {}, {})["digest"])
    own0 = next(pol for pol in decl["policies"]
                if "zenoh-c" in own_defaults(pol) and carrier_feature(pol) is None)
    expect("a zenoh-c build that states nothing runs zenoh-c's own value of a policy it gives one, "
           "and a pico build its default, zenoh-pico's, though the arm selects no policy",
           {p["id"]: p["value"] for p in env_statement(decl, "c", [], {}, {})["policies"]}[
               own0["id"]] == own_defaults(own0)["zenoh-c"]
           and {p["id"]: p["value"] for p in env_statement(decl, "pico", arm, {}, {})["policies"]}[
               own0["id"]] == own0["default"]
           and not set(arm) & set(POLICY_SELECTION_CAPS))
    expect("an environment the build script would refuse is refused: a misspelt name, a limit "
           "that is not decimal or exceeds 64 bits, a policy outside its choices",
           all(_refuses_env(decl, env) for env in (
               {"WZ_LIMIT_NO_SUCH_LIMIT": "1"}, {lim0["kconfig"]: "0x10"}, {lim0["kconfig"]: ""},
               {lim0["kconfig"]: str(1 << 64)}, {pol0["kconfig"]: "maybe"}))
           and not _refuses_env(decl, {lim0["kconfig"]: str((1 << 64) - 1)}))
    vectors = statement_vectors(decl)
    alone = {(v["abi"], v["features"][0]) for v in vectors
             if v["case"].endswith(" alone") and len(v["features"]) == 1}
    stated_env = {(name, value) for v in vectors for name, value in v["env"].items()}
    expect("the statement vectors reach each capability and layout switch of each ABI, each limit "
           "off its default and each policy value",
           all((abi, name) in alone for abi in ABIS
               for name in arm_switches(decl, abi)
               + [cid for cid in decl["order"] if abi in caps[cid]["abis"]])
           and all(any(name == lim["kconfig"] and value != str(lim["default"])
                       for name, value in stated_env) for lim in decl["limits"])
           and all((pol["kconfig"], value) in stated_env
                   for pol in decl["policies"] for value in policy_values(pol)))
    # Two kinds of case state a build another case already states, on purpose: every limit and
    # policy at its default is the build that states nothing; and every name of every ABI is every
    # name of the ABI (the other ABIs' names count for nothing). They are left out of the count of
    # distinct digests and held to equal their twin instead.
    same_as = {"every limit and policy stated at its default": "nothing stated",
               "every name of every ABI on": "every name of the ABI on"}
    # A vector a build refuses (a carried policy turned on without its capability) states no
    # build, so it has no digest: it is held to its refusal instead, and left out of the digest
    # count.
    refused = [v for v in vectors if v.get("refused")]
    expect("a refused vector has no digest",
           bool(refused) and all("digest" not in v for v in refused))
    carried_pols = [pol for pol in decl["policies"] if "capability" in pol]
    vector_cases = {v["case"]: v for v in vectors}
    # The first value of a carried policy runs none of its capability's code, so a build without
    # the capability takes it, whatever the default: only a value that runs the code is refused
    # without the capability, and a default that runs it is read with it all the same.
    expect("a carried policy's value other than its default, and one that runs its capability's "
           "code, is a build with its capability, and a value that runs the code a refused vector "
           "without it",
           all("digest" in vector_cases[f"{pol['id']} {value} with {pol['capability']}"]
               and vector_cases[f"{pol['id']} {value} with {pol['capability']}"]["features"]
               == [pol["capability"]]
               and (value == policy_values(pol)[0]
                    or vector_cases[f"{pol['id']} {value} without {pol['capability']}"].get("refused"))
               for pol in carried_pols for value in policy_values(pol)
               if value != pol["default"] or value != policy_values(pol)[0]))
    expect("no stated vector turns a carried policy on without its capability",
           not any(v["env"].get(pol["kconfig"], built_default(pol, False)) != policy_values(pol)[0]
                   and pol["capability"] not in v["features"]
                   for v in vectors if not v.get("refused") for pol in carried_pols))
    plain_pols = [pol for pol in decl["policies"] if "capability" not in pol]
    expect("a policy's other value is read on an ABI that does not run it with nothing stated",
           all(unstated_policy_value(pol, vector_cases[f"{pol['id']} {value}"]["abi"], [], {})
               != value
               for pol in plain_pols for value in policy_values(pol) if value != pol["default"]
               if any(unstated_policy_value(pol, abi, [], {}) != value for abi in ABIS)))
    vectors = [v for v in vectors if not v.get("refused")]
    by_case = {(v["abi"], v["case"]): v["digest"] for v in vectors}
    twins = [(abi, case, twin) for (abi, case) in by_case for c, twin in same_as.items()
             if case == c]
    # And a fourth: a carried policy's value stated with its capability, on an ABI where nothing
    # selects a policy after the build, is the build of the capability alone, which runs that
    # value unstated (`unstated_policy_value`); the vectors read it there only where no ABI with
    # the capability selects the policy.
    carried_twins = [(v["abi"], v["case"], f"{pol['capability']} alone")
                     for pol in carried_pols
                     for value in policy_values(pol) if value != pol["default"]
                     for v in vectors if v["case"] == f"{pol['id']} {value} with {pol['capability']}"
                     and unstated_policy_value(pol, v["abi"], [pol["capability"]], {}) == value]
    twin_cases = set(same_as) | {case for _, case, _ in carried_twins}
    expect("the statement vectors are the same on every run and every digest is distinct where "
           "the build differs",
           emit_statement_vectors(decl) == emit_statement_vectors(decl)
           and len({v["digest"] for v in vectors if v["case"] not in twin_cases})
           == len(vectors) - len(twins) - len(carried_twins))
    expect("each vector that states a build another states has that build's digest",
           len(twins) == 2 * len(ABIS)
           and all(by_case[(abi, case)] == by_case[(abi, twin)]
                   for abi, case, twin in twins + carried_twins))
    expect("the zephyr platform states a build of its own",
           by_case[("pico", "nothing stated")] != by_case[("pico", "the zephyr platform")])
    expect("a statement's digest does not count the catalogue's defaults beside the values",
           statement_digest({**stated, "limits": [{**x, "default": 0} for x in stated["limits"]]})
           == stated["digest"])
    rows = limit_rows(decl)
    identity_macros = {switch: switch for switch, _ in rows}
    if rows:
        switch0, lid0 = rows[0]
        from_header, problems = pico_header_statement(
            decl, f"#define {switch0} {defaults[lid0] + 1}\n#define Z_FEATURE_QUERY 1\n",
            identity_macros, "config.h")
        expect("a pico header's statement takes the header's numbers and switches, and upstream's "
               "policies",
               problems == [] and from_header is not None
               and {x["id"]: x["value"] for x in from_header["limits"]}[lid0] == defaults[lid0] + 1
               and {c["id"]: c["supported"] for c in from_header["capabilities"]}["query"]
               and all(p["value"] == p["upstream"] for p in from_header["policies"])
               and from_header["derived_from"] == {"kind": "pico-header", "inputs": ["config.h"],
                                                   "engine": "coop"})
        switched = next((pol for pol in decl["policies"] if "capability" in pol
                         and pico_switches(decl, pol["capability"])[0]), None)
        expect("a carried policy has a capability zenoh-pico switches", switched is not None)
        if switched is not None:
            turned_on = "".join(f"#define {flag} 1\n"
                                for flag in pico_switches(decl, switched["capability"])[0])
            on_header, on_problems = pico_header_statement(decl, turned_on, identity_macros,
                                                           "config.h")
            on_env, env_problems = pico_value_env(decl, turned_on, identity_macros)
            off_env, _ = pico_value_env(decl, "#define Z_FEATURE_QUERY 1\n", identity_macros)
            expect("a pico header that turns a carried capability on runs its policy on, as "
                   "zenoh-pico built with the switch behaves, in its statement and its build's "
                   "environment; one that leaves it off states nothing of it",
                   on_problems == [] and env_problems == [] and on_header is not None
                   and {p["id"]: p["value"] for p in on_header["policies"]}[switched["id"]] == "on"
                   and f"{switched['kconfig']}=on" in on_env
                   and not any(line.startswith(f"{switched['kconfig']}=") for line in off_env))
    provided_cap = next((cid for cid in decl["order"]
                         if len(decl["caps"][cid].get("provided_by", [])) == 1
                         and pico_switches(decl, cid)[0]), None)
    expect("a capability a zenoh-pico switch states has one provider", provided_cap is not None)
    if provided_cap is not None:
        switch_alone = "".join(f"#define {flag} 1\n" for flag in pico_switches(decl, provided_cap)[0])
        provider = decl["caps"][provided_cap]["provided_by"][0]
        with_provider = switch_alone + f"#define {wz_feature_macro(provider)} 1\n"
        expect("a pico header that states a provided capability by its zenoh-pico switch alone "
               "has the environment of its build, which takes the capability's one provider",
               pico_value_env(decl, switch_alone, identity_macros)
               == pico_value_env(decl, with_provider, identity_macros)
               and pico_value_env(decl, switch_alone, identity_macros)[1] == [])
    carried_bool = {"capability": "a", "kind": "bool", "default": "off"}
    expect("a header's carried policy is on with its capability, and upstream's where the build "
           "selects the policies after it or lacks the capability",
           header_policy_value(carried_bool, ["a"]) == "on"
           and header_policy_value(carried_bool, ["a", *POLICY_SELECTION_CAPS]) == "off"
           and header_policy_value(carried_bool, []) == "off"
           and header_policy_value({"kind": "choice", "choices": ["x", "y"], "default": "x",
                                    "original_default": {"zenoh-pico": "y"}}, ["a"]) == "y")
    owned_bool = {**carried_bool, "original_default": {"zenoh-pico": "on"}}
    expect("a header's carried policy with zenoh-pico's own value on runs it where the build has "
           "the capability, and its default where the header leaves the capability off",
           header_policy_value(owned_bool, ["a", *POLICY_SELECTION_CAPS]) == "on"
           and header_policy_value(owned_bool, [*POLICY_SELECTION_CAPS]) == "off"
           and header_policy_value(owned_bool, []) == "off")
    expect("a Kconfig result is not read as a pico header",
           pico_header_statement(decl, "CONFIG_WZ_CAP_QUERY=y\n", identity_macros, ".config")[0]
           is None)
    lost = dict(good)
    lost["gossip"] = [x for x in good["gossip"] if x != "peer"]
    expect("a manifest that forgets gossip -> peer is a finding",
           any("gossip" in f for f in check_manifest(decl, "pico", lost)))
    coupled = dict(good)
    coupled["peer"] = [*good["peer"], "scout"]
    expect("a manifest whose peer brings the scout back is a finding",
           any("peer" in f for f in check_manifest(decl, "pico", coupled)))
    extra = dict(good)
    extra["group"] = ["wz-capi-core/group"]
    expect("a feature the ABI does not have is a finding",
           any("group" in f for f in check_manifest(decl, "pico", extra)))
    expect("the pico default names what the default option of each global axis names, and a "
           "default without it is a finding",
           default_axis_features(decl) == ["tables-on-use"]
           and "tables-on-use" in good["default"]
           and any("default is" in f for f in check_manifest(
               decl, "pico", {**good, "default": [x for x in good["default"] if x != "tables-on-use"]})))
    c_good = manifest_features(MANIFESTS["c"])
    fwd = dict(c_good)
    fwd["query"] = c_good["query"] + ["wz-capi-core?/query"]
    expect("an ABI on the cooperative engine forwards nothing to the core: the shipped c manifest "
           "names no forward, and one that forwards a capability is a finding",
           check_manifest(decl, "c", c_good) == []
           and check_manifest(decl, "c", fwd)
           == ["c: `query` forwards wz-capi-core?/query, and the ABI's sessions run on the "
               "cooperative engine, which takes nothing from the core"])
    toy = {"default": ["a", "os-host", "b"], "os-host": [], "a": [], "b": []}
    expect("the zenoh-c ABI's default on its engine names os-host first and the rest of the "
           "default in order",
           default_on_engine(toy, "coop") == ["os-host", "a", "b"])
    try:
        default_on_engine(toy, "tokio")
        refused_engine = False
    except PresetError:
        refused_engine = True
    expect("an engine the zenoh-c ABI has not is refused, the tokio one among them", refused_engine)
    c_coop = default_on_engine(c_good, "coop")
    expect("the zenoh-c ABI's default on its engine names os-host first and the default's roles "
           "beside it, the router among them",
           c_coop[0] == "os-host" and len(c_coop) == len(set(c_coop))
           and {"peer", "query", "queryable", "liveliness", "router-node"} <= set(c_coop))
    toy_c = {"default": ["x"], "x": [], "os-host": [], "bundle": ["os-host"]}
    engines = {"os-host"}

    def consumer(dep: dict, features: dict) -> dict:
        return {"name": "user", "features": features, "dependencies": [
            {"name": "wz-capi-c", "rename": None, "features": [], "uses_default_features": False,
             "optional": False, **dep}]}

    expect("a consumer that builds the C library with no engine is found, by its line or by the "
           "feature that turns an optional dependency on",
           c_engine_consumer_findings("u/Cargo.toml", consumer({"features": ["x"]}, {}), toy_c, engines)
           == ["u/Cargo.toml: user builds wz-capi-c by its default with no engine (os-host), "
               "which the library refuses"]
           and c_engine_consumer_findings(
               "u/Cargo.toml", consumer({"optional": True}, {"c": ["dep:wz-capi-c", "wz-capi-c/x"]}),
               toy_c, engines)
           == ["u/Cargo.toml: user builds wz-capi-c by feature `c` with no engine (os-host), "
               "which the library refuses"])
    expect("an engine named on the line, through a library feature that implies one, by the "
           "consumer's default, or by the feature that turns the dependency on is enough",
           not c_engine_consumer_findings("u", consumer({"features": ["os-host"]}, {}), toy_c, engines)
           and not c_engine_consumer_findings("u", consumer({"features": ["bundle"]}, {}), toy_c, engines)
           and not c_engine_consumer_findings(
               "u", consumer({}, {"default": ["e"], "e": ["wz-capi-c/os-host"]}), toy_c, engines)
           and not c_engine_consumer_findings(
               "u", consumer({"optional": True, "rename": "capi"},
                             {"c": ["dep:capi", "d"], "d": ["capi?/os-host"]}), toy_c, engines))
    expect("the C library's engines are read from its refusal of a build without one, and every "
           "tracked consumer of it names one",
           c_engines(C_LIB_RS.read_text(encoding="utf-8")) == {"os-host"}
           and "crates/wz-fuzz/Cargo.toml" in c_consumers()
           and [f for rel, package in c_consumers().items()
                for f in c_engine_consumer_findings(rel, package, c_good,
                                                    c_engines(C_LIB_RS.read_text(encoding="utf-8")))] == [])
    # The Kconfig path reaches the very builds the size gate grades: a config whose only
    # capability is the pico ABI's tcp/ link derives the features of `pico-client`, one that
    # selects nothing those of `capic-client`, whose zenoh-c opens tcp/ in every build, and one
    # that adds `peer` those of `pico-peer` and `capic-peer`. Were the two to part, the budget
    # would grade a build nobody can ask for.
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import capability_cost_gate as cost

    graded = {c.id: c for c in cost.CASES}

    def derived(abi: str, on: set[str]) -> set[str]:
        return set(features_for(decl, abi, on))

    def graded_features(case_id: str) -> set[str]:
        return {f for f in (cost.feature_list(graded[case_id]) or "").split(",") if f}

    expect("the tcp/ link alone is the graded pico-client",
           derived("pico", {"link-tcp"}) == graded_features("pico-client"))
    expect("an empty selection is the graded capic-client",
           derived("c", set()) == graded_features("capic-client"))
    expect("the tcp/ link, peer and scout are the graded pico-peer",
           derived("pico", {"link-tcp", "peer", "scout"}) >= graded_features("pico-peer") >= {"peer", "scout"})
    expect("peer-scouting is the graded capic-peer",
           derived("c", {"peer-scouting"}) >= {"peer", "scout", "link-udp"}
           and graded_features("capic-peer") == {"os-host", "peer-scouting"})
    # The limits and their derivations.
    sample = read_decl_toml(SAMPLE)
    expect("a sample declaration validates", validate_decl(sample) == [])
    sdecl = {"limits": sample["limit"]}
    expect("a ''' help keeps its lines and drops the newline after the opener",
           sample["limit"][0]["help"] == "A table.\n")
    expect("a limit is an int in the Kconfig with its default and help",
           "config WZ_LIMIT_MAX_A\n\tint \"MAX_A\"\n\tdefault 4\n\thelp\n\t  A table.\n"
           in emit_kconfig_limits(sdecl))
    expect("a limit's value reads its environment, then its default",
           'pub(super) const MAX_A: usize = limit(option_env!("WZ_LIMIT_MAX_A"), 4);'
           in emit_rust_limits(sdecl))
    expect("a declaration with no pico preset has no preset switch",
           LIMIT_PRESET_SWITCH not in emit_kconfig_limits(sdecl))
    preset_limit = {**sample["limit"][0], "pico_preset": {"value": 2, "reason": "two at once"}}
    preset_kconfig = emit_kconfig_limits({"limits": [preset_limit]})
    expect("a pico preset is the limit's first default, under the switch it declares",
           f"config {LIMIT_PRESET_SWITCH}\n\tbool " in preset_kconfig
           and f"\tdefault 2 if {LIMIT_PRESET_SWITCH}\n\tdefault 4\n" in preset_kconfig)
    expect("the preset switch is on by default, as zenoh-pico's own build",
           f"config {LIMIT_PRESET_SWITCH}\n\tbool \"The limits zenoh-pico bounds itself, at its "
           f"own bound\"\n\tdefault y\n" in preset_kconfig)
    expect("every other original's defconfig turns the preset switch off, and zenoh-pico's "
           "states nothing of it",
           f"\nCONFIG_{LIMIT_PRESET_SWITCH}=n\n"
           in emit_defconfig({**decl_of(sample), "limits": [preset_limit]}, "zenoh")
           and LIMIT_PRESET_SWITCH
           not in emit_defconfig({**decl_of(sample), "limits": [preset_limit]}, "zenoh-pico"))

    def preset_problems(preset: object) -> list[str]:
        return validate_limit_presets(
            {"limit": [{**sample["limit"][0], "pico_preset": preset}], "upstream_switch": []})

    pico_bound = "ten peers (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_LISTEN_MAX_CONNECTION_NB 10`)"
    expect("a pico preset under the default whose reason cites zenoh-pico's own bound is held",
           preset_problems({"value": 2, "reason": pico_bound}) == [])
    expect("a pico preset whose reason cites no bound of zenoh-pico's own is refused",
           any("cites no bound of zenoh-pico's own" in p
               for p in preset_problems({"value": 2, "reason": "what its examples hold at once"})))
    expect("a pico preset not under the default is refused",
           any("not under its default" in p for p in preset_problems({"value": 4, "reason": "r"})))
    expect("a pico preset without a reason is refused",
           any("no reason" in p for p in preset_problems({"value": 2})))
    def count_problems(**lim: object) -> list[str]:
        return validate_open_counts({"limit": [{**sample["limit"][0], "open_count": True, **lim}]})

    expect("a bound an open counts is held", count_problems() == [])
    expect("an open count that is not a bound is refused",
           any("only a bound" in p for p in count_problems(kind="parameter")))
    expect("an open count that is not true is refused",
           any("`open_count` is `true` or absent" in p for p in count_problems(open_count=False)))
    counted = decl_of({**sample, "limit": [{**sample["limit"][0], "open_count": True}]})
    expect("an open count's domain is every count up to the build's value, and that value alone "
           "in a build nothing after which states a limit",
           "LimitDomain::of_count(Self::CAPACITY, Self::DEFAULT, UNSELECTED)"
           in emit_rust_limit_snapshots(counted)
           and "const UNSELECTED: bool" in emit_rust_limit_snapshots(counted)
           and "of_count(" not in emit_rust_limit_snapshots(decl_of(sample))
           and "UNSELECTED" not in emit_rust_limit_snapshots(decl_of(sample)))

    def process_count_problems(**lim: object) -> list[str]:
        return validate_open_counts({"limit": [{**sample["limit"][0], "storage": "capacity",
                                                "scope": "runtime", "process_open_count": True,
                                                **lim}]})

    expect("a runtime's capacity the first open counts is held",
           process_count_problems() == [])
    expect("a process open count of a limit a later stage decides is refused",
           any("a capacity no snapshot holds" in p for p in process_count_problems(storage="both")))
    expect("a process open count of a session's limit is refused",
           any("its count is a runtime's" in p for p in process_count_problems(scope="session")))
    expect("a process open count that is not a bound is refused",
           any("only a bound counts what the first open" in p
               for p in process_count_problems(kind="parameter")))
    expect("a process open count that is not true is refused",
           any("`process_open_count` is `true` or absent" in p
               for p in process_count_problems(process_open_count=False)))
    expect("no snapshot of the pico preset is generated: a session opens at the build's values",
           "PICO_PRESET" not in emit_rust_limit_snapshots(
               decl_of({**sample, "limit": [{**sample["limit"][0],
                                             "pico_preset": {"value": 2, "reason": pico_bound}}]})))
    expect("a pico preset of a limit a pico value switch anchors to is refused",
           any("anchors to it" in p for p in validate_limit_presets({
               "limit": [{**sample["limit"][0], "pico_preset": {"value": 2, "reason": "r"}}],
               "upstream_switch": [{"original": "zenoh-pico", "class": "maps",
                                    "anchor": f"{LIMIT_ANCHOR}{sample['limit'][0]['id']}"}]})))
    # A derived limit: its floor is the widest of two parameters plus two, and its pico preset is
    # that floor at their presets, written by no hand.
    base_limit = sample["limit"][0]
    batch_a = {**base_limit, "id": "BATCH_A", "kconfig": "WZ_LIMIT_BATCH_A", "kind": "parameter",
               "range": [1, 100], "default": 20, "pico_preset": {"value": 8, "reason": pico_bound}}
    batch_b = {**base_limit, "id": "BATCH_B", "kconfig": "WZ_LIMIT_BATCH_B", "kind": "parameter",
               "range": [1, 100], "default": 10}
    queue = {**base_limit, "id": "QUEUE", "kconfig": "WZ_LIMIT_QUEUE", "default": 1000,
             "derived": {"max_of": ["BATCH_A", "BATCH_B"], "plus": 2, "reason": "one batch whole"},
             "pico_preset": {"derived": True, "reason": pico_bound}}
    derived_limits = [batch_a, batch_b, queue]
    expect("a derived pico preset is its floor at the presets of what it is derived from",
           limit_presets(derived_limits)["QUEUE"] == 12)
    derived_kconfig = emit_kconfig_limits({"limits": derived_limits})
    expect("a derived limit's Kconfig defaults to that floor under the preset switch and states "
           "its floor in its help",
           f"config WZ_LIMIT_QUEUE\n\tint \"QUEUE\"\n\tdefault 12 if {LIMIT_PRESET_SWITCH}\n"
           "\tdefault 1000\n" in derived_kconfig
           and "At least the widest of BATCH_A and BATCH_B plus 2" in derived_kconfig)
    derived_rust = emit_rust_limits({"limits": derived_limits})
    expect("a limit with a pico preset is compiled at it in a core that serves the pico ABI alone, "
           "and a derived one is raised to the floor of each of its sources",
           'limit(option_env!("WZ_LIMIT_BATCH_A"), pico_or(8, 20))' in derived_rust
           and f"    if cfg!({PICO_LIMITS_CFG}) {{\n        pico\n" in derived_rust
           and "const QUEUE_UNSTATED: usize = {\n    let value = pico_or(12, 1000);\n"
           "    let value = raised(value, BATCH_A, 1, 2);\n    raised(value, BATCH_B, 1, 2)\n};\n"
           in derived_rust
           and "pico_or" not in emit_rust_limits(sdecl) and "raised" not in emit_rust_limits(sdecl))
    expect("a build's values take the preset in the pico ABI's alone, keep what it states, and "
           "raise a derived one with none stated",
           built_limit_values(derived_limits, {}) == {"BATCH_A": 20, "BATCH_B": 10, "QUEUE": 1000}
           and built_limit_values(derived_limits, {}, pico=True)
           == {"BATCH_A": 8, "BATCH_B": 10, "QUEUE": 12}
           and built_limit_values(derived_limits, {"BATCH_B": 90}, pico=True)["QUEUE"] == 92
           and built_limit_values(derived_limits, {"BATCH_B": 90, "QUEUE": 40}, pico=True)["QUEUE"] == 40)
    expect("a pico preset beside another default of the limit is refused",
           all(any(f"beside `{key}`" in p for p in validate_limit_presets(
               {"limit": [{**batch_a, **other}], "upstream_switch": []}))
               for key, other in (("no_os", {"no_os": {"value": 2, "reason": "r"}}),
                                  ("read_by", {"read_by": "query"}),
                                  ("upstream.zenoh_build", {"upstream": {"zenoh_build": "default"}}))))
    expect("a derived limit under any of what it is derived from plus its plus does not compile",
           all(f"const _: () = assert!(\n    QUEUE >= {s}.saturating_add(2),\n" in derived_rust
               for s in ("BATCH_A", "BATCH_B"))
           and "assert!" not in emit_rust_limits({"limits": [batch_a, batch_b]}))
    derived_spec = "\n".join(limit_spec_rust(queue))
    expect("a derived limit's domain refuses a statement under the floor the build's values of "
           "what it is derived from make",
           "const QUEUE_LEAST: usize = crate::limit_binding::widest_plus(\n    &[\n"
           "        caps::BATCH_A,\n        caps::BATCH_B,\n    ],\n    2,\n);\n" in derived_spec
           and "    const DOMAIN: LimitDomain = LimitDomain::of_bound(Self::CAPACITY, "
           "Self::DEFAULT, DEFAULTS_ONLY)\n        .at_least(QUEUE_LEAST);\n" in derived_spec
           and "_LEAST" not in "\n".join(limit_spec_rust(batch_a)))

    def derivation_problems(**rule: object) -> list[str]:
        return validate_limit_derivations({"limit": [batch_a, batch_b, {
            **queue, "derived": {**queue["derived"], **rule}}]})

    expect("a derivation of parameters with a default over the most floor is held",
           derivation_problems() == [] and validate_limit_presets(
               {"limit": derived_limits, "upstream_switch": []}) == [])
    for words, rule in (("which is no declared limit", {"max_of": ["NO_SUCH"]}),
                        ("derived from itself", {"max_of": ["QUEUE"]}),
                        ("not a non-negative integer", {"plus": -1}),
                        ("states no reason", {"reason": " "}),
                        ("not a key a derivation has", {"min": 1})):
        expect(f"a derivation whose {next(iter(rule))} is wrong is refused ({words})",
               any(words in p for p in derivation_problems(**rule)))
    expect("a derivation from a limit that is derived itself is refused",
           any("derived itself" in p for p in validate_limit_derivations({"limit": [
               batch_a, batch_b, queue,
               {**queue, "id": "TWICE", "derived": {**queue["derived"], "max_of": ["QUEUE"]}}]})))
    expect("a derivation from a bound, which has no range, is refused",
           any("no parameter with a `range`" in p for p in validate_limit_derivations({"limit": [
               {**batch_a, "kind": "bound"}, batch_b, queue]})))
    expect("a derived limit whose default is under the floor at the most its sources admit is "
           "refused",
           any("is under 102" in p for p in validate_limit_derivations({"limit": [
               batch_a, batch_b, {**queue, "default": 50}]})))
    expect("a derived pico preset of a limit with no derivation is refused, and so is one with a "
           "value beside it",
           any("no `[limit.derived]`" in p for p in validate_limit_presets({"limit": [
               {key: value for key, value in queue.items() if key != "derived"}],
               "upstream_switch": []}))
           and any("no `value`" in p for p in validate_limit_presets({"limit": [
               {**queue, "pico_preset": {"derived": True, "value": 12, "reason": pico_bound}}],
               "upstream_switch": []})))
    # A limit derived per another: so many of it for each of that one, and some beside them.
    held = {**base_limit, "id": "HELD", "kconfig": "WZ_LIMIT_HELD", "default": 4}
    pool = {**base_limit, "id": "POOL", "kconfig": "WZ_LIMIT_POOL", "default": 24,
            "derived": {"per": "HELD", "each": 2, "plus": 16, "reason": "two threads a session"}}
    per_limits = [held, pool]
    # Red if the floor of a derivation per a limit is read as the widest of a list.
    expect("a limit derived per another holds that one times its each, plus its plus",
           derived_floor(pool, {"HELD": 10}.__getitem__) == 36
           and derivation_sources(pool) == ["HELD"]
           and derivation_sources(queue) == ["BATCH_A", "BATCH_B"]
           and derivation_words(pool, {"HELD": 10}.__getitem__) == "HELD 10 times 2")
    per_rust = emit_rust_limits({"limits": per_limits})
    # Red if the assert is left out, or a build stating the source past its default is read alike.
    expect("a limit derived per another under that one times its each, plus its plus, does not "
           "compile where stated, and its default is the declared one raised to that",
           "const _: () = assert!(\n    POOL >= HELD.saturating_mul(2).saturating_add(16),\n"
           in per_rust
           and "const POOL_UNSTATED: usize = {\n    let value = 24;\n    raised(value, HELD, 2, 16)\n};\n"
           'pub(super) const POOL: usize = limit(option_env!("WZ_LIMIT_POOL"), POOL_UNSTATED);' in per_rust)
    expect("a limit derived per another states its floor in its Kconfig help",
           "At least HELD times 2 plus 16" in emit_kconfig_limits({"limits": per_limits}))
    expect("its domain's least is the floor at the build's value of what it is derived per",
           "const POOL_LEAST: usize = caps::HELD.saturating_mul(2).saturating_add(16);\n"
           in "\n".join(limit_spec_rust(pool)))

    def per_problems(source: dict | None = None, **change: object) -> list[str]:
        rule = {**pool["derived"], **change.pop("rule", {})}
        return validate_limit_derivations({"limit": [source or held, {**pool, **change,
                                                                       "derived": rule}]})

    expect("a derivation per a limit with its default at the floor is held",
           per_problems() == [] and per_problems(default=30) == [])
    for words, source, change in (
            ("its default 20 is under 24", None, {"default": 20}),
            ("not a positive integer", None, {"rule": {"each": 0}}),
            ("which is no declared limit", None, {"rule": {"per": "NO_SUCH"}}),
            ("derived from itself", None, {"rule": {"per": "POOL"}}),
            ("states one of `max_of` and `per`", None, {"rule": {"max_of": ["HELD"]}}),
            ("its zenoh preset 20 is under 24", None,
             {"zenoh_preset": {"value": 20, "reason": "r"}}),
            ("its zenoh preset 24 is under 216", {**held, "zenoh_preset": {"value": 100}},
             {"zenoh_preset": {"value": 24, "reason": "r"}}),
            ("its default for no operating system 24 is under 36",
             {**held, "no_os": {"value": 10, "reason": "r"}}, {}),
            ("its `most` 30 is under 216", {**held, "most": 100}, {"most": 30})):
        expect(f"a derivation per a limit that breaks its floor is refused ({words})",
               any(words in p for p in per_problems(source, **change)))
    expect("an `each` beside a `max_of` is refused",
           any("belongs to a derivation `per` a limit" in p for p in derivation_problems(each=2)))
    record = {**base_limit, "id": "RECORD", "kconfig": "WZ_LIMIT_RECORD", "default": 10,
              "default_from": "BATCH_B"}
    followed = [batch_a, batch_b, record]
    followed_kconfig = emit_kconfig_limits({"limits": followed})
    expect("a limit whose default is another's defaults to the other's symbol and says so in its help",
           "config WZ_LIMIT_RECORD\n\tint \"RECORD\"\n\tdefault WZ_LIMIT_BATCH_B\n" in followed_kconfig
           and "Its default is the value BATCH_B takes." in followed_kconfig)
    expect("a limit whose default is another's takes the other's constant where nothing states it",
           'pub(super) const RECORD: usize = limit(option_env!("WZ_LIMIT_RECORD"), BATCH_B);'
           in emit_rust_limits({"limits": followed}))
    expect("a default taken from a declared limit read in every build, at its default, is held",
           validate_limit_default_from({"limit": followed}) == []
           and validate_limit_default_from({"limit": [batch_b, {**record, "most": 100}]}) == [])
    for words, lims in (("taken from itself", [batch_b, {**record, "default_from": "RECORD"}]),
                        ("no declared limit", [batch_b, {**record, "default_from": "NO_SUCH"}]),
                        ("is not 10", [batch_b, {**record, "default": 11}]),
                        ("taken from another", [batch_b, {**record, "id": "TWICE"},
                                                {**record, "default_from": "TWICE"}]),
                        ("gives it another", [batch_b, {**record, "derived": queue["derived"]}]),
                        ("gives no value", [{**batch_b, "read_by": "scout"}, record]),
                        ("another crate", [{**batch_b, "crate": "wz-quic"}, record]),
                        ("not all within its own 0..=50", [batch_b, {**record, "most": 50}])):
        expect(f"a default taken from another limit is refused where it is {words}",
               any(words in p for p in validate_limit_default_from({"limit": lims})))
    # A floor and a taken default are two rules of one default, so a limit states one of them,
    # whichever form its derivation takes. Red if the refusal reads only the `max_of` form.
    expect("a default taken from another limit beside a derivation per a limit is refused",
           any("`derived` gives it another" in p for p in validate_limit_default_from({"limit": [
               batch_b, held, {**record, "derived": pool["derived"]}]})))
    group = {"id": "GROUP", "kind": "parameter", "storage": "quota", "read": LIMIT_READ_SNAPSHOT,
             "range": [1, 65535], "default": 2048, "opening": {"value": 2048, "reason": "every member states it"}}
    expect("an opening is the lesser of its value and the build's, and a limit with none opens at the "
           "build's", limit_opening(group, 8192) == 2048 and limit_opening(group, 1024) == 1024
           and limit_opening(batch_a, 8192) == 8192)
    expect("an opening on a snapshot parameter of a quota, in its range and with a reason, is held",
           validate_limit_openings({"limit": [group, batch_a]}) == [])
    for words, lim in (("is a table", {**group, "opening": 2048}),
                       ("not a key an opening has", {**group, "opening": {**group["opening"], "most": 1}}),
                       ("a parameter's read from the snapshot", {**group, "kind": "bound"}),
                       ("a parameter's read from the snapshot", {**group, "storage": "arena"}),
                       ("not a number of its range", {**group, "opening": {**group["opening"], "value": 70000}}),
                       ("not a number of its range", {**group, "opening": {**group["opening"], "value": True}}),
                       ("states no reason", {**group, "opening": {**group["opening"], "reason": " "}})):
        expect(f"an opening that {words} is refused", any(words in p for p in validate_limit_openings(
            {"limit": [lim]})))
    expect("a limit with an opening has the build's value as its capacity and opens at the lesser of it "
           "and the opening", limit_capacity_rust(group) == "Some(caps::GROUP)"
           and limit_default_rust(group) == "crate::limit_binding::opening_value(2048, caps::GROUP)")
    group_decl = {"limits": [group], "switches": [{"original": "zenoh-pico", "switch": "BATCH_MULTICAST_SIZE",
                                                   "class": "maps", "anchor": "limit:GROUP"}]}
    expect("zenoh-pico is asked for a limit's opening, not the capacity under it, and for a build's value "
           "under the opening", pico_reference_values(group_decl, {"GROUP": 8192}) == {}
           and pico_reference_values(group_decl, {"GROUP": 1024}) == {"BATCH_MULTICAST_SIZE": 1024})
    expect("a header states a limit's opening under a larger build value, the build's under a smaller, and "
           "a statement that is not a number as written",
           pico_config_values(group_decl, set(), {}, {"WZ_LIMIT_GROUP": "8192"})["BATCH_MULTICAST_SIZE"] == "2048"
           and pico_config_values(group_decl, set(), {}, {"WZ_LIMIT_GROUP": "0x400"})["BATCH_MULTICAST_SIZE"]
           == "1024"
           and pico_config_values(group_decl, set(), {}, {"WZ_LIMIT_GROUP": "N"})["BATCH_MULTICAST_SIZE"] == "N")
    # A batch a peer reads in each session's handshake, whose bytes the fixed profile lends from the
    # session's arena at the open: the build's value its bound, the opening what a session opens at.
    lent_batch = {"id": "LENT", "kind": "parameter", "storage": "both", "on_heap": "quota",
                  "binding_heap": "open", "binding_fixed": "open", "read": LIMIT_READ_SNAPSHOT,
                  "range": [1, 65535], "default": 2048, "wire": "negotiated",
                  "help": "The batch a session advertises.",
                  "opening": {"value": 2048, "reason": "both sides take the smaller"}}
    expect("an opening on a parameter lent at the open is held, and one the fixed profile decides at "
           "the build, or the heap profile does not read at the open, is refused",
           validate_limit_openings({"limit": [lent_batch]}) == []
           and all(any("a parameter's read from the snapshot" in p for p in validate_limit_openings(
               {"limit": [{**lent_batch, key: "build"}]})) for key in ("binding_fixed", "binding_heap")))
    expect("a lent parameter with an opening keeps the capacity its arena lends under the build's "
           "value, and opens at the lesser of the opening and the build's value",
           limit_capacity_rust(lent_batch) == "lent_capacity(caps::LENT)"
           and limit_default_rust(lent_batch) == "crate::limit_binding::opening_value(2048, caps::LENT)")
    expect("a zenoh preset's build opens a parameter with an opening at the value its upstream key "
           "gives that build",
           limit_default_rust(lent_batch, 65535)
           == "crate::limit_binding::opening_value(zenoh_or(65535, 2048), caps::LENT)"
           and "opening_value(zenoh_or(65535, 2048), caps::LENT)" in "\n".join(limit_spec_rust(lent_batch, 65535)))
    shipped_snapshots = emit_rust_limit_snapshots(load_decl())
    expect("the unicast batch opens at zenoh-pico's CMake default under the build's bound, and at "
           "upstream's batch_size in a zenoh preset's build, whose choice the module defines once",
           "opening_value(zenoh_or(65535, 2048), caps::PICO_UNICAST_BATCH_BYTES);" in shipped_snapshots
           and "const CAPACITY: Option<usize> = lent_capacity(caps::PICO_UNICAST_BATCH_BYTES);"
           in shipped_snapshots
           and shipped_snapshots.count("const fn zenoh_or(") == 1)
    seen = {"id": "SEEN", "kind": "parameter", "storage": "capacity", "wire": "visible",
            "range": [1, 8], "default": 4}
    owed_seen = {**seen, "layers_owed": {"reason": "no session reads it apart from the build"}}
    expect("a limit's layers are read from its wire, its opening, and whether its build value sizes "
           "anything a session reads apart",
           limit_layers({**seen, "wire": "none"}) == LIMIT_LAYER_MEMORY
           and limit_layers(lent_batch) == LIMIT_LAYER_TWO
           and limit_layers({**seen, "storage": "quota", "read": LIMIT_READ_SNAPSHOT}) == LIMIT_LAYER_SESSION
           and limit_layers({**seen, "storage": "quota", "read": LIMIT_READ_BUILD}) == LIMIT_LAYER_ONE
           and limit_layers(seen) == LIMIT_LAYER_ONE)
    expect("a limit owed its second layer that states so with a reason is held",
           validate_limit_layers({"limit": [owed_seen, lent_batch, {**seen, "wire": "none"}]}) == [])
    for words, lims in (("give it an opening", [seen]),
                        ("not owed a layer", [{**lent_batch, "layers_owed": owed_seen["layers_owed"]}]),
                        ("not owed a layer", [{**owed_seen, "wire": "none"}]),
                        ("not owed a layer", [{**owed_seen, "storage": "quota", "read": LIMIT_READ_SNAPSHOT}]),
                        ("a table of `reason`", [{**owed_seen, "layers_owed": "later"}]),
                        ("not a key of what is owed", [{**owed_seen, "layers_owed": {
                            **owed_seen["layers_owed"], "by": "x"}}]),
                        ("states no reason", [{**owed_seen, "layers_owed": {"reason": " "}}])):
        expect(f"the register of layers owed refuses a limit where it is {words!r}",
               any(words in p for p in validate_limit_layers({"limit": lims})))
    shipped_layers = {lim["id"]: limit_layers(lim) for lim in read_decl_toml(DECL.read_text())["limit"]}
    expect("the shipped batches are held in two layers, the fragment ceiling is memory a peer sees "
           "nothing of, and the lease a session's value",
           shipped_layers["PICO_UNICAST_BATCH_BYTES"] == LIMIT_LAYER_TWO
           and shipped_layers["PICO_MULTICAST_BATCH_BYTES"] == LIMIT_LAYER_TWO
           and shipped_layers["PICO_FRAG_MAX_BYTES"] == LIMIT_LAYER_MEMORY
           and shipped_layers["PICO_LEASE_MS"] == LIMIT_LAYER_SESSION)
    long_name = "MAX_" + "X" * 80
    expect("a value line past rustfmt's width breaks after `=` as rustfmt does",
           rust_const(long_name, "limit(1)") == [f"pub(super) const {long_name}: usize =", "    limit(1);"])
    wide_name = "DECLARATION_SYNC_FINAL_TIMEOUT_MS"
    expect("arguments wider than rustfmt keeps a call go one a line, as rustfmt lays them out",
           rust_limit_const(wide_name, f"WZ_LIMIT_{wide_name}", 1000) == [
               f"pub(super) const {wide_name}: usize = limit(",
               f'    option_env!("WZ_LIMIT_{wide_name}"),',
               "    1000,",
               ");"])
    expect("a short limit stays on one line",
           rust_limit_const("MAX_A", "WZ_LIMIT_MAX_A", 4)
           == ['pub(super) const MAX_A: usize = limit(option_env!("WZ_LIMIT_MAX_A"), 4);'])
    bound = "pub const MAX_A: usize = generated::MAX_A;\n"
    expect("one binding per limit is clean", check_caps_rs(sdecl, bound) == [])
    expect("a missing binding is a finding", any("0 times" in f for f in check_caps_rs(sdecl, "")))
    expect("a binding twice is a finding",
           any("2 times" in f for f in check_caps_rs(sdecl, bound + bound)))
    expect("a binding to another limit's value is a finding",
           any("another" in f for f in check_caps_rs(
               sdecl, "pub const MAX_A: usize = generated::MAX_B;\n")))
    expect("a bare literal is a finding",
           any("bare literal" in f for f in check_caps_rs(sdecl, bound + "pub const MAX_D: usize = 3;\n")))
    # The policies and their derivations.
    with_policy = SAMPLE + POLICY_SAMPLE
    expect("a sample policy declaration validates", validate_decl(read_decl_toml(with_policy)) == [])
    pdecl = decl_of(read_decl_toml(with_policy))

    def policy_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(with_policy.replace(old, new))))

    expect("a bool policy may default on, and a default other than zenoh-pico's own value is refused",
           validate_decl(read_decl_toml(with_policy.replace(
               'default = "off"\nupstream = "Flushes', 'default = "on"\nupstream = "Flushes'))) == []
           and policy_refused('help = \'\'\'\nFlush early.\n\'\'\'\n',
                              'help = \'\'\'\nFlush early.\n\'\'\'\n'
                              '\n[policy.original_default]\nzenoh-pico = "on"\n',
                              "the default is zenoh-pico's own value"))
    expect("a choice whose default is not a choice is refused",
           policy_refused('default = "os-default"', 'default = "other"', "not one of its choices"))
    expect("a policy whose Kconfig symbol is not derived from its id is refused",
           policy_refused('kconfig = "WZ_POLICY_EAGER_FLUSH"', 'kconfig = "WZ_POLICY_X"', "not WZ_POLICY_EAGER_FLUSH"))
    expect("a policy that says nothing of upstream is refused",
           policy_refused('upstream = "Flushes on the batch boundary."', 'upstream = " "',
                          "does not say what upstream does"))
    expect("a policy id that is not lowercase words is refused",
           policy_refused('id = "eager-flush"', 'id = "Eager_Flush"', "lowercase words"))
    expect("a key a policy does not have is refused",
           policy_refused('since = 3\nhelp = \'\'\'\nFlush early.', 'since = 3\nspare = 1\nhelp = \'\'\'\nFlush early.',
                          "`spare` is not a key"))
    expect("a `since` past the catalogue is refused",
           policy_refused('since = 3\nhelp = \'\'\'\nFlush early.', 'since = 9\nhelp = \'\'\'\nFlush early.',
                          "`since`"))
    expect("a choice listing a value twice is refused",
           policy_refused('["os-default", "on", "off"]', '["os-default", "on", "on"]', "listed twice"))
    expect("a policy declared twice is refused",
           any("declared twice" in p for p in validate_decl(read_decl_toml(with_policy + POLICY_SAMPLE))))
    # Where a policy is bound.
    quiescent = 'mutability = "quiescent"\nboundary = "the next time the link opens"\n'
    expect("a policy that states no `wire` is refused",
           policy_refused('wire = "timing"\n', "", "states no `wire`"))
    expect("a policy that states no `binding` is refused",
           policy_refused('binding = "open"\n', "", "states no `binding`"))
    expect("a policy scope outside the scopes is refused",
           policy_refused('scope = "session"\nbinding', 'scope = "galaxy"\nbinding',
                          "policy `eager-flush`: `scope` is 'galaxy', one of runtime"))
    expect("a policy binding outside the stages is refused",
           policy_refused('binding = "open"', 'binding = "later"', "`binding` is 'later', one of build"))
    expect("a policy wire outside its set is refused",
           policy_refused('wire = "timing"', 'wire = "loud"', "`wire` is 'loud', one of none"))
    expect("a policy decided at the open that changes while running is refused",
           policy_refused('mutability = "fixed"', 'mutability = "hot"', "so its `mutability` is 'fixed'"))
    expect("a policy decided at the build that waits for a boundary is refused",
           policy_refused('binding = "open"\nmutability = "fixed"\n',
                          'binding = "build"\n' + quiescent, "so its `mutability` is 'fixed'"))
    expect("a live policy that is fixed is refused",
           policy_refused(quiescent, 'mutability = "fixed"\n', "not 'fixed'"))
    expect("a boundary on a policy that is not quiescent is refused",
           policy_refused('mutability = "fixed"\n', 'mutability = "fixed"\nboundary = "never"\n',
                          "only by a 'quiescent' policy"))
    expect("a boundary on a hot policy is refused",
           policy_refused(quiescent, 'mutability = "hot"\nboundary = "never"\n',
                          "only by a 'quiescent' policy"))
    expect("a quiescent policy without its boundary is refused",
           policy_refused('boundary = "the next time the link opens"\n', "", "states its `boundary`"))
    expect("a live policy that changes at once, with no boundary, validates",
           validate_decl(read_decl_toml(with_policy.replace(quiescent, 'mutability = "hot"\n'))) == [])
    # A policy that turns on what a capability's code carries (`capability`).
    carried_bare = with_policy.replace('kconfig = "WZ_POLICY_EAGER_FLUSH"\n',
                                       'kconfig = "WZ_POLICY_EAGER_FLUSH"\ncapability = "a"\n')
    expect("a carried policy a Kconfig build that names nothing runs on, where zenoh-pico's own "
           "build runs it off, is refused",
           any("policy eager-flush: a Kconfig build that names nothing runs it on" in p
               for p in validate_decl(read_decl_toml(carried_bare))))
    # zenoh-pico's own build has capability `a`, so it runs the policy that capability carries,
    # which is then its default; zenoh's runs it off.
    carried_text = carried_bare.replace(
        'default = "off"\nupstream = "Flushes', 'default = "on"\nupstream = "Flushes') + (
        '\n[policy.original_default]\nzenoh-pico = "on"\nzenoh = "off"\n')
    expect("a bool policy that turns on a declared capability's code validates",
           validate_decl(read_decl_toml(carried_text)) == [])
    expect("a policy that turns on a capability the declaration does not have is refused",
           any("`capability` is 'zz', which names no declared capability" in p
               for p in validate_decl(read_decl_toml(carried_text.replace('capability = "a"',
                                                                          'capability = "zz"')))))
    # A choice carried by a capability folds as a bool does: a build without the code has its
    # first value alone, one with it the values its environment allows.
    choice_text = with_policy.replace('kconfig = "WZ_POLICY_WIRE_MODE"\n',
                                      'kconfig = "WZ_POLICY_WIRE_MODE"\ncapability = "a"\n')
    expect("a choice policy that turns on a declared capability's code validates",
           validate_decl(read_decl_toml(choice_text)) == [])
    chdecl_raw = read_decl_toml(choice_text)
    chdecl = decl_of(chdecl_raw)
    chpol = next(p for p in chdecl["policies"] if p["id"] == "wire-mode")
    expect("a carried choice allows its first value alone in a build without the code, and every "
           "value in one with it",
           policy_domain(chpol, {}, carried=False) == ["os-default"]
           and policy_domain(chpol, {}, carried=True) == ["os-default", "on", "off"])
    expect("a carried choice's domain reads the carrier feature of the session core",
           '        cfg!(feature = "carries-a"),\n' in emit_rust_policies(chdecl)
           and "Domain::from_stated_carried(" in emit_rust_policies(chdecl))
    expect("a carried choice depends on its capability, and so does each allowance but its first",
           "\tdefault WZ_POLICY_WIRE_MODE_OS_DEFAULT\n\tdepends on WZ_CAP_A\n\thelp\n"
           in emit_kconfig_policies(chdecl)
           and "config WZ_POLICY_WIRE_MODE_ALLOWS_ON\n\tbool \"wire-mode allows on\" if "
               "!WZ_POLICY_WIRE_MODE_ON\n\tdefault y\n\tdepends on WZ_CAP_A\n\thelp\n"
               in emit_kconfig_policies(chdecl)
           and "config WZ_POLICY_WIRE_MODE_ALLOWS_OS_DEFAULT\n\tbool \"wire-mode allows os-default\" "
               "if !WZ_POLICY_WIRE_MODE_OS_DEFAULT\n\tdefault y\n\thelp\n" in emit_kconfig_policies(chdecl))
    expect("a statement of a build without a choice's capability refuses every value but its first",
           _refuses_env_of(chdecl, [], {"WZ_POLICY_WIRE_MODE": "on"})
           and not _refuses_env_of(chdecl, [], {"WZ_POLICY_WIRE_MODE": "os-default"})
           and not _refuses_env_of(chdecl, ["a"], {"WZ_POLICY_WIRE_MODE": "on"}))
    second_carried = carried_text + """
[[policy]]
id = "eager-close"
kind = "bool"
kconfig = "WZ_POLICY_EAGER_CLOSE"
capability = "a"
default = "off"
upstream = "Closes on the batch boundary."
scope = "session"
binding = "open"
mutability = "fixed"
wire = "timing"
since = 3
help = '''
Close early.
'''
"""
    expect("a second policy on a bool's capability is refused, the bool first or last",
           any("policy `eager-close`: capability 'a' is turned on by policy `eager-flush` already" in p
               for p in validate_decl(read_decl_toml(second_carried)))
           and any("capability 'a' is turned on by policy" in p for p in validate_policy_capabilities(
               {"capability": chdecl_raw["capability"],
                "policy": [chpol, {**chpol, "id": "wire-flag", "kind": "bool"}]})))
    expect("two choices share a capability, each with its first value alone without it",
           validate_policy_capabilities(
               {"capability": chdecl_raw["capability"], "policy": [chpol, {**chpol, "id": "wire-turn"}]}) == [])
    expect("the run-time selection symbol is declared once, beside the policies' own",
           any("declared twice" in p for p in validate_decl(read_decl_toml(carried_text.replace(
               'id = "wire-mode"\nkind = "choice"\nkconfig = "WZ_POLICY_WIRE_MODE"',
               'id = "run-time-selection"\nkind = "choice"\nkconfig = "WZ_POLICY_RUN_TIME_SELECTION"')))))
    cpdecl = decl_of(read_decl_toml(carried_text))
    ckpolicies = emit_kconfig_policies(cpdecl)
    eager = next(p for p in cpdecl["policies"] if p["id"] == "eager-flush")
    off_eager = {**eager, "default": "off", ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off"}}
    expect("a carried policy depends on its capability; one that defaults on is on wherever the "
           "capability is, one that defaults off where nothing selects a policy after the build",
           "config WZ_POLICY_EAGER_FLUSH\n\tbool \"eager-flush\"\n"
           "\tdefault y\n\tdepends on WZ_CAP_A\n\thelp\n" in ckpolicies
           and "config WZ_POLICY_RUN_TIME_SELECTION\n\tdef_bool n\n" in ckpolicies
           and "\tdefault y if !WZ_POLICY_RUN_TIME_SELECTION\n\tdepends on WZ_CAP_A\n\thelp\n"
           in "\n".join(policy_kconfig(off_eager, carrier="WZ_CAP_A"))
           and kconfig_policy_default(eager, {"a", "config-policy"}) == "on"
           and kconfig_policy_default(eager, set()) == "off"
           and kconfig_policy_default(off_eager, {"a", "config-policy"}) == "off"
           and kconfig_policy_default(off_eager, {"a"}) == "on")
    expect("a carried policy that defaults on folds to its first value in a build without its "
           "capability, which states it and refuses none of it",
           built_default(eager, False) == "off" and built_default(eager, True) == "on"
           and built_default(off_eager, False) == "off"
           and unstated_policy_value(eager, "pico", [], {}) == "off"
           and unstated_policy_value(eager, "pico", ["a"], {}) == "on"
           and policy_domain(eager, {}, carried=False) == ["off"]
           and own_build_policy_value(eager, "zenoh-pico", set()) == "off")
    expect("of a carried policy, the allowance of every value but the first depends on the capability",
           "config WZ_POLICY_EAGER_FLUSH_ALLOWS_ON\n\tbool \"eager-flush allows on\" if "
           "!WZ_POLICY_EAGER_FLUSH\n\tdefault y\n\tdepends on WZ_CAP_A\n\thelp\n" in ckpolicies
           and "config WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF\n\tbool \"eager-flush allows off\" if "
               "WZ_POLICY_EAGER_FLUSH\n\tdefault y\n\thelp\n" in ckpolicies)
    expect("the capability through which a stage selects a policy is the run-time selection",
           "config WZ_POLICY_RUN_TIME_SELECTION\n\tdef_bool WZ_CAP_CONFIG_POLICY\n" in emit_kconfig_policies(
               dict(cpdecl, caps=dict(cpdecl["caps"], **{"config-policy": {"kconfig": "WZ_CAP_CONFIG_POLICY"}}))))
    expect("a declaration whose policies no capability carries has no run-time selection symbol",
           POLICY_RUN_TIME_SELECTION not in emit_kconfig_policies(pdecl)
           and "default y if" not in emit_kconfig_policies(pdecl))
    crust = emit_rust_policies(cpdecl)
    expect("a carried policy's domain reads the carrier feature of the session core",
           "    const DOMAIN: Domain<Self> = Domain::from_stated_carried(\n" in crust
           and '        DEFAULTS_ONLY,\n        cfg!(feature = "carries-a"),\n    )\n    .keeping(\n' in crust
           and '        !Self::STATED && cfg!(feature = "original-zenoh") && cfg!(feature = "carries-a"),\n'
               in crust
           and '        policy_bool(stated, cfg!(feature = "carries-a"))\n' in crust
           and "        policy_bool(stated, false)\n" in emit_rust_policies(pdecl)
           and "from_stated_carried" not in emit_rust_policies(pdecl)
           and carrier_feature({"capability": "a"}) == "carries-a" and carrier_feature({}) is None)
    cpols = cpdecl["policies"]
    uncarried = sum(1 for p in cpols if carrier_feature(p) is None)
    expect("a carried policy's row and statements are the build's only where it carries the policy",
           '    #[cfg(feature = "carries-a")]\n    PolicyEntry::of::<EagerFlush>(),\n' in crust
           and f"pub const POLICY_COUNT: usize = {uncarried} + count_set(&CARRIED);\n" in crust
           and "count_set" not in emit_rust_policies(pdecl)
           and _profile_counts({"x": "on", "y": "off", "z": "off"}) == (
               "1 + count_set(&CARRIED)", 2, None)
           and _profile_counts({"x": "on", "z": "off"}) == (
               "1 + count_set(&PROFILE_P_CARRIED)", 1,
               'const PROFILE_P_CARRIED: [bool; 1] = [cfg!(feature = "carries-a")];'))
    expect("every policy a profile may state is named whether or not the build carries it, and "
           "none only the build decides",
           "pub const STATABLE_POLICY_NAMES: [&str; 2] = [WireMode::NAMES, EagerFlush::NAMES];\n"
           in crust
           and statable_names_rust([{"id": "wire-mode", "binding": BUILD_BINDING},
                                    {"id": "eager-flush", "binding": "open"}])[-1]
           == "pub const STATABLE_POLICY_NAMES: [&str; 1] = [EagerFlush::NAMES];")
    expect("a statement of a build without a policy's capability refuses its other value",
           _refuses_env_of(cpdecl, [], {"WZ_POLICY_EAGER_FLUSH": "on"})
           and not _refuses_env_of(cpdecl, [], {"WZ_POLICY_EAGER_FLUSH": "off"})
           and not _refuses_env_of(cpdecl, ["a"], {"WZ_POLICY_EAGER_FLUSH": "on"}))
    # An original's own value of a policy where it is not the policy's default (`original_default`).
    def with_own(text: str, pid: str, own: dict) -> dict:
        raw = read_decl_toml(text)
        next(p for p in raw["policy"] if p["id"] == pid)[ORIGINAL_DEFAULT_KEY] = own
        return raw

    def own_refused(pid: str, own: dict, words: str, text: str = with_policy) -> bool:
        return any(words in p for p in validate_decl(with_own(text, pid, own)))

    expect("a choice that states zenoh-c's own value validates",
           validate_decl(with_own(with_policy, "wire-mode", {"zenoh-c": "off"})) == [])
    expect("an original's own value that is the policy's default is refused",
           own_refused("wire-mode", {"zenoh-c": "os-default"}, "zenoh-c's value is its `default`"))
    expect("zenoh-pico's own value is stated where it is the default too, and gives no original a value "
           "of its own",
           validate_decl(with_own(with_policy, "wire-mode", {"zenoh-pico": "os-default"})) == []
           and own_defaults({"default": "os-default", ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "os-default"}}) == {}
           and own_defaults({"default": "os-default", ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off"}})
           == {"zenoh-pico": "off"})
    # Every default says what zenoh-pico's is.
    declared = load_decl()

    def said_of_pico(**change: list) -> list[str]:
        return pico_statement_findings({**declared, **change})

    def without(rows: list[dict], key: str, at: int) -> list[dict]:
        return [{k: v for k, v in row.items() if i != at or k != key} for i, row in enumerate(rows)]

    pols, lims = declared["policies"], declared["limits"]
    bounded = next(i for i, lim in enumerate(lims) if "pico" in lim)
    preset_at = next(i for i, lim in enumerate(lims) if "pico_preset" in lim)
    anchored_at = next(i for i, lim in enumerate(lims) if lim["id"] in {lid for _, lid in limit_rows(declared)})
    none_said = {"bound": "none", "reason": "zenoh-pico has none."}
    expect("every policy and limit of the declaration says what zenoh-pico's is", said_of_pico() == [])
    expect("a new policy that says nothing of zenoh-pico is a finding",
           any(f.startswith(f"policy `{pols[0]['id']}`") for f in
               said_of_pico(policies=without(pols, ORIGINAL_DEFAULT_KEY, 0)))
           and len(said_of_pico(policies=[{**pols[0], ORIGINAL_DEFAULT_KEY: {"zenoh": "on"}}])) == 1)
    expect("a new limit that says nothing of zenoh-pico is a finding",
           any(f.startswith(f"limit `{lims[bounded]['id']}`: it does not say") for f in
               said_of_pico(limits=without(lims, "pico", bounded)))
           and any(f.startswith(f"limit `{lims[preset_at]['id']}`: it does not say") for f in
                   said_of_pico(limits=without(lims, "pico_preset", preset_at))))
    expect("a limit that says it twice is a finding",
           all(any(f.startswith(f"limit `{lims[at]['id']}`: ") and f.endswith("state it once") for f in
                   said_of_pico(limits=[{**lim, "pico": none_said} if i == at else lim
                                        for i, lim in enumerate(lims)]))
               for at in (preset_at, anchored_at)))
    expect("a limit's `pico` has its bound and a reason, and cites the line where it is zenoh-pico's",
           limit_pico_problems("L", {"pico": none_said}) == []
           and limit_pico_problems("L", {}) == []
           and limit_pico_problems("L", {"pico": {"bound": "same", "reason": "`vendor/zenoh-pico/a.h` @ `#define A 1`"}}) == []
           and all(limit_pico_problems("L", {"pico": stated}) != [] for stated in (
               "none", {"bound": "none"}, {**none_said, "value": 1}, {**none_said, "bound": "most"},
               {**none_said, "reason": " "}, {**none_said, "bound": "same"})))
    expect("an original's own value that is no value of the policy is refused",
           own_refused("wire-mode", {"zenoh-pico": "loud"},
                       "zenoh-pico's value 'loud' is not one of its values"))
    expect("a table that names no original is refused",
           own_refused("wire-mode", {"zenoh-rs": "off"}, "names 'zenoh-rs', which is no original"))
    expect("an `original_default` that is not a table is refused",
           own_refused("wire-mode", "off", "is a table of an original to its own value"))
    expect("a bool states an original's own value, read from its subtable",
           validate_decl(read_decl_toml(
               with_policy + '\n[policy.original_default]\nzenoh = "on"\n')) == []
           and next(p for p in decl_of(read_decl_toml(
               with_policy + '\n[policy.original_default]\nzenoh = "on"\n'))["policies"]
               if p["id"] == "eager-flush")[ORIGINAL_DEFAULT_KEY] == {"zenoh": "on"})
    # An upstream note that names a value an original runs (`original_default`).
    def noted(note: str) -> str:
        return with_policy.replace('upstream = "Leaves the operating system\'s own setting."',
                                   f"upstream = {json.dumps(note)}")

    picooff = noted("Leaves the operating system's own setting: `os-default`. zenoh-c turns it "
                    "off (`src/put.rs` @ `z_put`): `off`.")
    expect("a note that says an original runs another value than the default, which its "
           "`original_default` does not state, is refused",
           own_refused("wire-mode", {"zenoh": "on"}, "says zenoh-c runs `off`", picooff)
           and any("says zenoh-c runs `off`, and zenoh-c's own value is `os-default`" in p
                   for p in validate_decl(read_decl_toml(picooff))))
    try:
        decl_of(read_decl_toml(picooff))
        refused_words = ""
    except DeclarationRefused as err:
        refused_words = str(err)
    unjudged = next(p for p in decl_shape(read_decl_toml(picooff))["policies"] if p["id"] == "wire-mode")
    expect("a declaration the rules refuse is DeclarationRefused; read unjudged, it says what it said "
           "before the rule: an original that states no own value runs the default",
           "says zenoh-c runs `off`" in refused_words
           and original_policy_default(unjudged, "zenoh-c") == "os-default")
    import tempfile

    held_unjudged = os.environ.pop(UNJUDGED_ENV, None)
    with tempfile.TemporaryDirectory(prefix="wz-config-selftest-") as tmp:
        noted_path = pathlib.Path(tmp) / "wz-config.toml"
        noted_path.write_text(picooff, encoding="utf-8")
        try:
            load_decl(noted_path)
            judged_by_default = "held"
        except DeclarationRefused:
            judged_by_default = "refused"
        os.environ[UNJUDGED_ENV] = "1"
        read_there: list[str] = []
        try:
            read_there = [p["id"] for p in load_decl(noted_path)["policies"]]
            judged_when_asked = "held"
            load_decl(noted_path, validate=True)
        except DeclarationRefused:
            judged_when_asked = "refused"
        finally:
            del os.environ[UNJUDGED_ENV]
            if held_unjudged is not None:
                os.environ[UNJUDGED_ENV] = held_unjudged
    expect("a process another reader judges the declaration for reads it as it stands, unless asked",
           (judged_by_default, judged_when_asked) == ("refused", "refused") and "wire-mode" in read_there)
    expect("a note whose original runs the value its `original_default` states validates",
           validate_decl(with_own(picooff, "wire-mode", {"zenoh-c": "off"})) == [])
    expect("a note that says an original runs a value its `original_default` contradicts is refused",
           own_refused("wire-mode", {"zenoh-c": "on"},
                       "says zenoh-c runs `off`, and zenoh-c's own value is `on`", picooff))
    expect("a note that names a value other than the default and no original that runs it is refused",
           any("names `off`, which is not its default, and no original that runs it" in p
               for p in validate_decl(read_decl_toml(noted("A node may turn it: `off`.")))))
    expect("a note that says an original runs the default, where that original states another "
           "value, is refused",
           own_refused("wire-mode", {"zenoh-c": "on"},
                       "says zenoh-c runs `os-default`, and zenoh-c's own value is `on`",
                       noted("zenoh-c leaves the operating system's setting: `os-default`.")))
    expect("a sentence of a note that names two values of its policy is refused",
           any("one sentence of its upstream note names `os-default` and `off`" in p
               for p in validate_decl(with_own(
                   noted("zenoh-c runs `os-default` here and `off` there."),
                   "wire-mode", {"zenoh-c": "off"}))))
    expect("an original named inside a code span, a citation's path, is not read as the original "
           "a sentence speaks of",
           validate_decl(with_own(noted("Leaves it (`zenoh/src/net/runtime/adminspace.rs` @ `diffs.push(`): "
                                        "`os-default`."),
                                  "wire-mode", {"zenoh": "off"})) == [])
    held = next(p for p in decl["policies"] if p["id"] == "held-publish-drop")
    expect("held-publish-drop runs every-face in zenoh-pico's own build and held-faces in zenoh's "
           "and zenoh-c's, as its upstream note says",
           original_policy_default(held, "zenoh-pico") == "every-face"
           and original_policy_default(held, "zenoh") == "held-faces"
           and original_policy_default(held, "zenoh-c") == "held-faces"
           and "\nCONFIG_WZ_POLICY_HELD_PUBLISH_DROP_HELD_FACES=y\n" in emit_defconfig(decl, "zenoh")
           and "\nCONFIG_WZ_POLICY_HELD_PUBLISH_DROP_HELD_FACES=y\n" in emit_defconfig(decl, "zenoh-c")
           and "HELD_PUBLISH_DROP" not in emit_defconfig(decl, "zenoh-pico"))
    odecl = decl_of(with_own(with_policy, "wire-mode", {"zenoh": "off", "zenoh-c": "off"}))
    omode = next(p for p in odecl["policies"] if p["id"] == "wire-mode")
    expect("an original's own value of a policy is the policy's default unless it states its own",
           original_policy_default(omode, "zenoh-pico") == "os-default"
           and original_policy_default(omode, "zenoh") == "off"
           and original_policy_default(omode, "zenoh-c") == "off")
    expect("the Kconfig defaults a policy to zenoh-pico's own value, its default, so zenoh-pico's "
           "defconfig states nothing of it and every other original's states its own",
           "choice WZ_POLICY_WIRE_MODE\n\tprompt \"wire-mode\"\n\tdefault WZ_POLICY_WIRE_MODE_OS_DEFAULT\n"
           in emit_kconfig_policies(odecl)
           and "WZ_POLICY" not in emit_defconfig(odecl, "zenoh-pico")
           and "\nCONFIG_WZ_POLICY_WIRE_MODE_OFF=y\n" in emit_defconfig(odecl, "zenoh")
           and "\nCONFIG_WZ_POLICY_WIRE_MODE_OFF=y\n" in emit_defconfig(odecl, "zenoh-c")
           and "WZ_POLICY" not in emit_defconfig(pdecl, "zenoh-pico"))
    bdecl = decl_of(with_own(with_policy, "eager-flush", {"zenoh": "on", "zenoh-c": "on"}))
    expect("a bool's own value in an original's defconfig is its own symbol, y for on",
           "\nCONFIG_WZ_POLICY_EAGER_FLUSH=y\n" in emit_defconfig(bdecl, "zenoh")
           and "\nCONFIG_WZ_POLICY_EAGER_FLUSH=y\n" in emit_defconfig(bdecl, "zenoh-c")
           and "WZ_POLICY_EAGER_FLUSH" not in emit_defconfig(bdecl, "zenoh-pico"))
    kbool = {"id": "k", "kind": "bool", "default": "off", "capability": "a"}
    expect("a defconfig reads a policy's value with nothing assigned as the Kconfig gives it: a "
           "carried bool on with its capability where nothing selects a policy after the build",
           kconfig_policy_default(kbool, {"a"}) == "on"
           and kconfig_policy_default(kbool, {"a", POLICY_SELECTION_CAPS[0]}) == "off"
           and kconfig_policy_default(kbool, set()) == "off"
           and kconfig_policy_default({**kbool, "capability": None}, {"a"}) == "off"
           and kconfig_policy_default(omode, set()) == "os-default" == omode["default"])
    owned = {**kbool, "default": "on", ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "on", "zenoh": "off"}}
    expect("an original's own build runs a carried policy at its own value only where the build has "
           "the capability, and at its first value, which runs none of the code, where it lacks it",
           own_build_policy_value(owned, "zenoh-pico", {"a"}) == "on"
           and own_build_policy_value(owned, "zenoh", {"a"}) == "off"
           and own_build_policy_value(owned, "zenoh-pico", set()) == "off"
           and own_build_policy_value({**owned, "capability": None}, "zenoh-pico", set()) == "on")
    brought = {**kbool, "brought_by": ["l"]}
    expect("a carried bool a capability of the build brings is on in an original's own build and with "
           "nothing assigned, also where a policy is selected after the build, and off without it",
           own_build_policy_value(brought, "zenoh-pico", {"a", "l"}) == "on"
           and own_build_policy_value(brought, "zenoh-pico", {"a"}) == "off"
           and own_build_policy_value(brought, "zenoh-pico", {"l"}) == "off"
           and kconfig_policy_default(brought, {"a", "l", POLICY_SELECTION_CAPS[0]}) == "on"
           and kconfig_policy_default(brought, {"a", POLICY_SELECTION_CAPS[0]}) == "off"
           and header_policy_value(brought, ["a", "l", *POLICY_SELECTION_CAPS]) == "on")
    expect("the Kconfig of a brought policy defaults it on with each capability that brings it, before "
           "the rule of a build where nothing selects a policy after it",
           policy_kconfig({**brought, "kconfig": "WZ_POLICY_K", "help": "h", "upstream": "u"}, carrier="WZ_CAP_A",
                          brought=("WZ_CAP_L",))[2:4]
           == ["\tdefault y if WZ_CAP_L", f"\tdefault y if !{POLICY_RUN_TIME_SELECTION}"])
    brought_data = {"capability": [{"id": "a"}, {"id": "l", "implies": ["m"]}, {"id": "m", "implies": ["a"]},
                                   {"id": "x"}],
                    "upstream_switch": [{"original": "zenoh-pico", "switch": "Z_FEATURE_L", "class": "maps",
                                         "anchor": f"{PICO_DROP_IN}l"},
                                        {"original": "zenoh-pico", "switch": "Z_FEATURE_X", "class": "maps",
                                         "anchor": f"{PICO_DROP_IN}x"}]}
    expect("a policy is brought by a declared capability that implies its own and that a switch of "
           "zenoh-pico is anchored to, and by nothing else",
           brought_by_problems("k", brought, brought_data) == []
           and brought_by_problems("k", {**kbool}, brought_data) == []
           and len(brought_by_problems("k", {**brought, "brought_by": ["x"]}, brought_data)) == 1
           and len(brought_by_problems("k", {**brought, "brought_by": ["m"]}, brought_data)) == 1
           and len(brought_by_problems("k", {**brought, "brought_by": ["none"]}, brought_data)) == 1
           and len(brought_by_problems("k", {**brought, "brought_by": []}, brought_data)) == 1
           and len(brought_by_problems("k", {**brought, "capability": None}, brought_data)) == 1)
    expect("a carried policy is on in an original's own build where its capability reaches that "
           "original's ABI, and refused where it does not",
           validate_decl(read_decl_toml(carried_text)) == []
           and original_default_problems(
               "eager-flush", {**off_eager, ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off", "zenoh": "on"}},
               {"a": ["core", "pico"]}) == []
           and any("zenoh-c's value is on, and capability 'a' does not reach its ABI (c)" in p
                   for p in original_default_problems(
                       "eager-flush", {**off_eager, ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off",
                                                                           "zenoh-c": "on"}},
                       {"a": ["core", "pico"]})))
    # A choice's value past its first is run only by a build with the capability, as `on` is.
    carried_choice = {"kind": "choice", "choices": ["every", "asked"], "default": "every",
                      "capability": "a"}
    expect("a carried choice's value past its first is an original's own only where its "
           "capability reaches that original's ABI",
           original_default_problems(
               "demand", {**carried_choice, ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "every",
                                                                   "zenoh": "asked"}},
               {"a": ["core", "pico"]}) == []
           and any("zenoh-c's value is asked, and capability 'a' does not reach its ABI (c)" in p
                   for p in original_default_problems(
                       "demand", {**carried_choice, ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "every",
                                                                           "zenoh-c": "asked"}},
                       {"a": ["core", "pico"]})))
    orust = emit_rust_policies(odecl)
    brust = emit_rust_policies(bdecl)
    expect("the originals are one enum, and each policy's own value in an original's build is a row "
           "the session core reads",
           "pub enum Original {\n    /// `zenoh-pico`.\n    ZenohPico,\n    /// `zenoh-c`.\n    ZenohC,\n"
           "    /// `zenoh`.\n    Zenoh,\n}\n" in orust
           and 'pub const ORIGINAL_DEFAULTS: &[(&str, Original, &str)] = &[\n'
               '    ("wire-mode", Original::ZenohC, "off"),\n'
               '    ("wire-mode", Original::Zenoh, "off"),\n];\n' in orust
           and "pub const ORIGINAL_DEFAULTS: &[(&str, Original, &str)] = &[];\n"
               in emit_rust_policies(pdecl))
    expect("a policy with an original's own value opens at it where the build states none and its "
           "domain holds it; every other original takes the build default",
           "impl WireMode {\n" in orust
           and "    pub const fn of_original(original: Original) -> Self {\n"
               "        let own = match original {\n"
               "            Original::ZenohC => Self::Off,\n"
               "            Original::Zenoh => Self::Off,\n"
               "            _ => Self::DEFAULT,\n"
               "        };\n"
               "        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {\n"
               "            own\n" in orust
           and '    pub const STATED: bool = option_env!("WZ_POLICY_WIRE_MODE").is_some();\n' in orust
           and "            Original::Zenoh => Self::On,\n" in brust
           and "            Original::ZenohC => Self::On,\n" in brust
           and "of_original(original: Original) -> Self {\n        let own" not in emit_rust_policies(pdecl))
    expect("a session of an original starts each policy with an own value from it, and every other "
           "from the build; a test's walk selects the same policies, and none where none has one",
           "            wire_mode: Bound::inside(WireMode::of_original(original)),\n" in orust
           and "            ..Self::from_build()\n        }\n" in orust
           and "eager_flush: Bound::inside" not in orust
           and "        pick.select(self, Self::select_wire_mode, WireMode::STATED)?;\n" in orust
           and "Self::select_eager_flush" not in orust
           and "        let _ = pick;\n        Ok(())\n" in emit_rust_policies(pdecl)
           and "    pub const fn of_original(original: Original) -> Self {\n"
               "        let _ = original;\n        Self::from_build()\n" in emit_rust_policies(pdecl))
    expect("a field of an original's session is laid out as rustfmt lays it out: one line, the "
           "inner argument alone past the line or the call width, or the argument alone; and "
           "refused past those",
           rust_of_original_init("wire_mode", "WireMode")
           == ["            wire_mode: Bound::inside(WireMode::of_original(original)),"]
           and rust_of_original_init("querier_matching_includes", "QuerierMatchingIncludes")
           == ["            querier_matching_includes: Bound::inside("
               "QuerierMatchingIncludes::of_original(",
               "                original,", "            )),"]
           and rust_of_original_init("b", "B" * 42)
           == ["            b: Bound::inside(" + "B" * 42 + "::of_original(",
               "                original,", "            )),"]
           and rust_of_original_init("f" * 20, "N" * 37)
           == ["            " + "f" * 20 + ": Bound::inside(",
               "                " + "N" * 37 + "::of_original(original),", "            ),"]
           and _refuses_of_original_init("f" * 74, "N" * 5)
           and _refuses_of_original_init("f", "N" * 61))

    def mode_of(abi: str, features: list[str], env: dict[str, str]) -> str:
        statement = env_statement(odecl, abi, features, env, {})
        return next(p["value"] for p in statement["policies"] if p["id"] == "wire-mode")

    expect("a build that states nothing runs its original's own value, a build whose domains keep "
           "the defaults alone included; one that states the policy or the value's allowance does not",
           mode_of("c", [], {}) == "off"
           and mode_of("core", [], {}) == "off"
           and mode_of("pico", ["os-host", *POLICY_SELECTION_CAPS], {}) == "os-default"
           and mode_of("pico", ["os-host"], {}) == "os-default"
           and mode_of("c", [], {"WZ_POLICY_WIRE_MODE": "os-default"}) == "os-default"
           and unstated_policy_value(omode, "c", [], {POLICY_DOMAINS_ENV: "defaults"}) == "off"
           and unstated_policy_value(omode, "c", [],
                                     {POLICY_DOMAINS_ENV: "defaults",
                                      "WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "on"}) == "off"
           and unstated_policy_value(omode, "c", [],
                                     {"WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "off"}) == "os-default")
    expect("a domain keeps an original's own value where the build serves that original and states "
           "neither the policy nor the value's allowance; a policy no original gives its own keeps "
           "nothing",
           "        DEFAULTS_ONLY,\n    )\n    .keeping(\n"
           '        option_env!("WZ_POLICY_WIRE_MODE_ALLOWS_OFF"),\n' in orust
           and '        !Self::STATED && cfg!(feature = "original-zenoh-c"),\n    )\n    .keeping(\n' in orust
           and '        !Self::STATED && cfg!(feature = "original-zenoh"),\n    );\n' in orust
           and 'cfg!(feature = "original-zenoh-c"),\n    )\n    .keeping(\n' in brust
           and '        !Self::STATED && cfg!(feature = "original-zenoh"),\n    );\n' in brust
           and ".keeping(" not in emit_rust_policies(pdecl))
    expect("whether a build states the allowance of an original's own value is read where the "
           "policies are, so an ABI's crate need not read a WZ_POLICY_* itself",
           "    pub const fn own_allowance_stated(original: Original) -> bool {\n"
           "        let stated = match original {\n"
           '            Original::ZenohC => option_env!("WZ_POLICY_WIRE_MODE_ALLOWS_OFF"),\n'
           '            Original::Zenoh => option_env!("WZ_POLICY_WIRE_MODE_ALLOWS_OFF"),\n'
           "            _ => None,\n        };\n        stated.is_some()\n    }\n}\n" in orust
           and '            Original::ZenohC => option_env!("WZ_POLICY_EAGER_FLUSH_ALLOWS_ON"),\n'
               in brust
           and "own_allowance_stated" not in emit_rust_policies(pdecl))
    sample_feats = {f: [] for f in (original_feature(o) for o in BASE_ABI)}
    stood_in = {crate: (camel(original), [original_feature(original)])
                for original, crate in ORIGINAL_STAND_INS.items()}
    expect("each original an own value is given has its feature in the session core and on the "
           "dependency of the crate that stands in for it",
           check_original_features(bdecl, sample_feats, stood_in) == []
           and check_original_features(pdecl, {}, {}) == []
           and any("original-zenoh-c` is no feature" in f
                   for f in check_original_features(bdecl, {}, stood_in))
           and any("wz-capi-c: its own dependency" in f
                   for f in check_original_features(bdecl, sample_feats,
                                                    {**stood_in, "wz-capi-c": ("ZenohC", ["alloc"])}))
           and any("declare no STANDS_IN_FOR of Original::Zenoh\n" in f + "\n"
                   for f in check_original_features(bdecl, sample_feats,
                                                    {**stood_in, "wz-zenoh": (None, ["original-zenoh"])})))
    expect("the statement's items name each ABI's original and each original's own value",
           'pub const ORIGINALS: &[(&str, &str)] =\n    &[("pico", "zenoh-pico"), ("c", "zenoh-c"), '
           '("core", "zenoh")];\n' in emit_rust_conformance_items(odecl)
           and 'pub const ORIGINAL_DEFAULTS: &[(&str, &str, &str)] = &[\n'
               '    ("WZ_POLICY_WIRE_MODE", "zenoh-c", "off"),\n'
               '    ("WZ_POLICY_WIRE_MODE", "zenoh", "off"),\n];\n'
               in emit_rust_conformance_items(odecl))
    kpolicies = emit_kconfig_policies(pdecl)
    expect("a choice policy is a Kconfig choice that defaults to upstream's value",
           "choice WZ_POLICY_WIRE_MODE\n\tprompt \"wire-mode\"\n\tdefault WZ_POLICY_WIRE_MODE_OS_DEFAULT" in kpolicies
           and "config WZ_POLICY_WIRE_MODE_OFF\n\tbool \"off\"" in kpolicies)
    expect("a bool policy defaults to n, and its help ends with what upstream does",
           "config WZ_POLICY_EAGER_FLUSH\n\tbool \"eager-flush\"\n\tdefault n" in kpolicies
           and "\t  Upstream: Flushes on the batch boundary.\n" in kpolicies)
    rpolicies = emit_rust_policies(pdecl)
    # A choice whose values are codes on the wire holds each value at its code.
    choices_line = 'choices = ["os-default", "on", "off"]'
    coded = with_policy.replace(choices_line,
                                choices_line + "\nwire_codes = { os-default = 2, on = 0, off = 1 }")

    def coded_refused(codes: str, words: str, text: str = with_policy) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(
            text.replace(choices_line, choices_line + "\nwire_codes = " + codes))))

    expect("a choice that states a wire code for each of its choices validates",
           validate_decl(read_decl_toml(coded)) == [])
    expect("wire codes that leave out a choice are refused",
           coded_refused("{ os-default = 2, on = 0 }", "each of its choices one code"))
    expect("wire codes that name a value the policy does not have are refused",
           coded_refused("{ os-default = 2, on = 0, off = 1, loud = 3 }",
                         "each of its choices one code"))
    expect("two choices on one wire code are refused",
           coded_refused("{ os-default = 1, on = 0, off = 1 }", "the same wire code"))
    expect("a wire code past a byte is refused",
           coded_refused("{ os-default = 256, on = 0, off = 1 }", "from 0 to 255"))
    expect("wire codes on a policy no peer sees are refused",
           coded_refused("{ os-default = 2, on = 0, off = 1 }", "its `wire` is 'none'",
                         with_policy.replace('wire = "visible"', 'wire = "none"')))
    expect("wire codes on a bool are refused",
           policy_refused('kconfig = "WZ_POLICY_EAGER_FLUSH"',
                          'kconfig = "WZ_POLICY_EAGER_FLUSH"\nwire_codes = { off = 0, on = 1 }',
                          "a bool has no `wire_codes`"))
    rcoded = emit_rust_policies(decl_of(read_decl_toml(coded)))
    expect("the discriminant of a coded value is its wire code, and its place in the domain is apart",
           "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n#[repr(u8)]\npub enum WireMode {\n"
           "    /// `os-default`.\n    OsDefault = 2,\n    /// `on`.\n    On = 0,\n" in rcoded
           and "    pub const fn position(self) -> usize {\n        match self {\n"
               "            Self::OsDefault => 0,\n            Self::On => 1,\n"
               "            Self::Off => 2,\n" in rcoded
           and "        Self::DEFAULT.position(),\n        DEFAULTS_ONLY,\n" in rcoded
           and "    fn index(self) -> usize {\n        self.position()\n    }\n" in rcoded
           and "    default_is_allowed::<WireMode>(WireMode::DEFAULT.position()),\n" in rcoded
           and "WireMode::DEFAULT as usize" not in rcoded and "Self::DEFAULT as usize" in rcoded)
    expect("an enum without wire codes is held at its place, with no second mapping",
           "#[repr(u8)]" not in rpolicies and "fn position" not in rpolicies
           and "    fn index(self) -> usize {\n        self as usize\n    }\n" in rpolicies)
    expect("a choice policy is an enum whose stated word is found, without an index, among its values",
           "pub enum WireMode {" in rpolicies
           and "    const fn stated() -> Option<Self> {\n"
               '        let stated = option_env!("WZ_POLICY_WIRE_MODE");\n'
               "        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::OsDefault)\n    }\n"
               in rpolicies
           and "Self::ALL[" not in rpolicies and "panic!" not in rpolicies)
    expect("a choice enum's Default is the build's value, so a config struct can derive Default",
           "impl Default for WireMode {\n" + BUILD_DEFAULT_DOC + "\n    fn default() -> Self {\n"
           "        Self::DEFAULT\n" in rpolicies)
    expect("a bool policy reads its environment and nothing else",
           "    const fn stated() -> Option<bool> {\n"
           '        let stated = option_env!("WZ_POLICY_EAGER_FLUSH");\n'
           "        policy_bool(stated, false)\n    }\n" in rpolicies
           and "use super::{policy_bool, policy_choice, policy_defaults_only};" in rpolicies)
    expect("the build's value is a total match of what it states, upstream's only past a refusal",
           "    const DEFAULT: Self = match Self::stated() {\n"
           "        Some(value) => value,\n        None => Self::OsDefault,\n    };\n" in rpolicies
           and "    const DEFAULT: Self = match Self::stated() {\n"
               "        Some(on) => Self::from_bool(on),\n        None => Self::Off,\n    };\n"
               in rpolicies)
    expect("a word a policy does not take is refused by a constant of each policy",
           "const _: () = assert!(\n    WireMode::stated().is_some(),\n"
           "    \"a WZ_POLICY_* value is not one of its policy's choices\"\n);\n" in rpolicies
           and "const _: () = assert!(\n    EagerFlush::stated().is_some(),\n"
               "    \"a WZ_POLICY_* value of a bool policy is neither `on` nor `off`\"\n);\n"
               in rpolicies)
    expect("a call that fits stays on its line, and one past the call width goes one argument a line",
           rust_tail_call("f", ["a", "b"], "        ") == ["        f(a, b)"]
           and rust_tail_call("policy_choice", ["stated", "&Self::CHOICES", "&Self::ALL",
                                                "Self::" + "V" * 20], "        ")
           == ["        policy_choice(", "            stated,", "            &Self::CHOICES,",
               "            &Self::ALL,", "            Self::" + "V" * 20 + ",", "        )"])
    expect("a refusal within the call width is one line, and a longer one one argument a line",
           rust_refusal("A.is_some()", "no") == ['const _: () = assert!(A.is_some(), "no");']
           and rust_refusal("A.is_some()", "n" * 60)
           == ["const _: () = assert!(", "    A.is_some(),", '    "' + "n" * 60 + '"', ");"])
    expect("each field of SessionPolicy is private and bound inside the build's domain",
           "    wire_mode: WireModeBound,\n" in rpolicies
           and "    eager_flush: EagerFlushBound,\n" in rpolicies
           and "    pub eager_flush" not in rpolicies and "    pub wire_mode" not in rpolicies)
    expect("a field holds as many values as the domain gives it, none for a one-value domain",
           "type WireModeBound = Bound<WireMode, { WireMode::HELD }>;\n" in rpolicies
           and "type EagerFlushBound = Bound<EagerFlush, { EagerFlush::HELD }>;\n" in rpolicies)
    expect("an unstated allowance takes the rule the build or its target states",
           "const STATED_DOMAINS: Option<bool> = "
           "policy_defaults_only(option_env!(\"WZ_POLICY_DOMAINS\"));\n" in rpolicies
           and "const DEFAULTS_ONLY: bool = match STATED_DOMAINS {\n"
               "    Some(defaults_only) => defaults_only,\n    None => false,\n};\n" in rpolicies
           and "const _: () = assert!(\n    STATED_DOMAINS.is_some(),\n"
               "    \"WZ_POLICY_DOMAINS is neither `full` nor `defaults`\"\n);\n" in rpolicies
           and rpolicies.count("        DEFAULTS_ONLY,\n") == len(pdecl["policies"]))
    expect("a bool policy is read as a `bool` beside a value type of its own",
           "    pub const fn eager_flush(&self) -> bool {\n        self.eager_flush.get().is_on()\n"
           in rpolicies
           and "    pub const fn wire_mode(&self) -> WireMode {\n        self.wire_mode.get()\n" in rpolicies
           and "pub enum EagerFlush {\n    /// `off`.\n    Off,\n" in rpolicies
           and "impl From<bool> for EagerFlush {" in rpolicies
           and "impl From<EagerFlush> for bool {" in rpolicies
           and "pub enum WireMode {" in rpolicies and rpolicies.count("pub enum WireMode {") == 1)
    expect("each policy's value type implements PolicyValue, its domain one allowance per value",
           "impl PolicyValue for WireMode {" in rpolicies
           and "impl PolicyValue for EagerFlush {" in rpolicies
           and "    const ALL: &'static [Self] = &[Self::OsDefault, Self::On, Self::Off];\n" in rpolicies
           and '    const IDS: &\'static [&\'static str] = &["off", "on"];\n' in rpolicies
           and '    const NAMES: &\'static str = "eager-flush\\0off\\0on";\n' in rpolicies
           and rust_policy_names("p" * 60, ["v" * 20, "w" * 20])
           == ["    const NAMES: &'static str =",
               '        "' + "p" * 60 + "\\0" + "v" * 20 + "\\0" + "w" * 20 + '";']
           and "    const DOMAIN: Domain<Self> = Domain::from_stated(\n        &[\n"
               '            option_env!("WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF"),\n'
               '            option_env!("WZ_POLICY_EAGER_FLUSH_ALLOWS_ON"),\n'
               "        ],\n        Self::DEFAULT as usize,\n        DEFAULTS_ONLY,\n    );\n" in rpolicies)
    expect("each policy carries where it is bound, and only a quiescent one a boundary",
           "    const SCOPE: Scope = Scope::Link;\n    const BINDING: Binding = Binding::Live;\n"
           "    const MUTABILITY: Mutability = Mutability::Quiescent;\n"
           "    const WIRE: Wire = Wire::Visible;\n"
           '    const BOUNDARY: Option<&\'static str> = Some("the next time the link opens");\n'
           in rpolicies
           and "    const WIRE: Wire = Wire::Timing;\n"
               "    const BOUNDARY: Option<&'static str> = None;\n" in rpolicies)
    expect("a build whose domain leaves out its default is refused by a constant of each policy",
           "const _: () = assert!(\n"
           "    default_is_allowed::<EagerFlush>(EagerFlush::DEFAULT as usize),\n"
           '    "the default of eager-flush is outside its WZ_POLICY_*_ALLOWS_*"\n'
           ");\n" in rpolicies
           # Per policy, its stated word and its default; once, the domain rule's word.
           and rpolicies.count("const _: () = assert!(") == 2 * len(pdecl["policies"]) + 1)
    expect("a literal past rustfmt's width goes one field a line",
           "        Self {\n            wire_mode: Bound::build_default(),\n"
           "            eager_flush: Bound::build_default(),\n        }\n" in rpolicies)
    expect("the build defaults are the snapshot a creator starts from",
           "    pub const fn defaults() -> Self {\n        Self::from_build()\n    }\n" in rpolicies)
    long_id = "a-bool-policy-whose-name-is-long-enough-to-cross-the-line-width"
    long_decl = {"policies": [dict(p, id=long_id, kconfig="WZ_POLICY_" + long_id.upper().replace("-", "_"))
                              for p in pdecl["policies"] if p["kind"] == "bool"][:1]}
    rlong = emit_rust_policies(long_decl)
    expect("a select past rustfmt's width goes one parameter a line, as the formatter leaves it",
           "    pub fn select_eager_flush(\n        &mut self,\n        value: EagerFlush,\n"
           "    ) -> Result<(), OutsideDomain<EagerFlush>> {\n"
           "        self.eager_flush = Bound::select(value)?;\n        Ok(())\n" in rpolicies)
    expect("a select within the width stays on one line",
           "    pub fn select_wire_mode(&mut self, value: WireMode) -> Result<(), OutsideDomain<WireMode>> {\n"
           in rpolicies)
    expect("an allowance past rustfmt's width breaks inside the macro, and one within it does not",
           "            option_env!(\n"
           '                "WZ_POLICY_A_BOOL_POLICY_WHOSE_NAME_IS_LONG_ENOUGH_TO_CROSS_THE_LINE_WIDTH'
           '_ALLOWS_OFF"\n            ),\n' in rlong
           and rust_domain_entry('"' + "W" * 60 + '"') == ['            option_env!("' + "W" * 60 + '"),'])
    expect("a field type past rustfmt's width breaks after the `=`, as the formatter leaves it",
           "type ABoolPolicyWhoseNameIsLongEnoughToCrossTheLineWidthBound =\n"
           "    Bound<ABoolPolicyWhoseNameIsLongEnoughToCrossTheLineWidth, "
           "{ ABoolPolicyWhoseNameIsLongEnoughToCrossTheLineWidth::HELD }>;\n" in rlong)
    expect("a default check past rustfmt's call width goes one argument a line",
           "    default_is_allowed::<ABoolPolicyWhoseNameIsLongEnoughToCrossTheLineWidth>(\n"
           "        ABoolPolicyWhoseNameIsLongEnoughToCrossTheLineWidth::DEFAULT as usize,\n"
           "    ),\n" in rlong)
    expect("a boundary is laid out as rustfmt lays a call out: one line, after the `=`, or split",
           rust_boundary('"short"') == ["    const BOUNDARY: Option<&'static str> = Some(\"short\");"]
           and rust_boundary('"' + "b" * 52 + '"')
           == ["    const BOUNDARY: Option<&'static str> =", '        Some("' + "b" * 52 + '");']
           and rust_boundary('"' + "c" * 61 + '"')
           == ["    const BOUNDARY: Option<&'static str> = Some(", '        "' + "c" * 61 + '",',
               "    );"])
    expect("a boundary with a quote or a backslash is escaped, and one that is not ASCII refused",
           rust_text('say "now" \\ then') == '"say \\"now\\" \\\\ then"' and _refuses_text("café"))
    nothing = emit_rust_policies({"policies": []})
    expect("no policy is an empty struct, an empty table and no import of a policy's trait",
           "pub struct SessionPolicy {}\n" in nothing and "        Self {}\n" in nothing
           and "use super::" not in nothing and "PolicyValue" not in nothing
           and "PolicyField" not in nothing and "Statement" not in nothing
           and "use crate::policy_binding::PolicyEntry;\nuse crate::policy_document::{PolicySet, Profile};\n"
               in nothing
           and "pub const POLICY_COUNT: usize = 0;\n" in nothing
           and "pub static POLICIES: [PolicyEntry; POLICY_COUNT] = [];\n" in nothing
           and "pub const DECLARED_PROFILES: [Profile; 0] = [];\n" in nothing
           and "pub const STATABLE_POLICY_NAMES: [&str; 0] = [];\n" in nothing
           and "const OWN_ZENOH_C: [OwnValue; 0] = [];\n" in nothing
           and '    id: "zenoh-c",\n    statements: PolicySet::new(),\n};\n' in nothing)
    expect("each policy is reached by its id through its field and has a row of the table",
           "impl PolicyField for WireMode {\n"
           "    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::WireMode);\n\n"
           "    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {\n"
           "        policy.select_wire_mode(value)\n    }\n\n"
           "    fn held_in(policy: &SessionPolicy) -> Self {\n        policy.wire_mode.get()\n    }\n}\n"
           in rpolicies
           and rpolicies.count("impl PolicyField for ") == len(pdecl["policies"])
           and "pub const POLICY_COUNT: usize = 2;\n" in rpolicies
           and "pub static POLICIES: [PolicyEntry; POLICY_COUNT] = [\n"
               "    PolicyEntry::of::<WireMode>(),\n    PolicyEntry::of::<EagerFlush>(),\n];\n"
               in rpolicies)
    expect("each row names its field, which reads its names, and where its value is held as numbers",
           "pub enum SnapshotField {\n    WireMode,\n    EagerFlush,\n}\n" in rpolicies
           and "            Self::WireMode => WireMode::NAMES,\n" in rpolicies
           and "static HELD_AT: [HeldAt; POLICY_COUNT] = [\n    field_held!(WireMode, wire_mode),\n"
               "    field_held!(EagerFlush, eager_flush),\n];\n" in rpolicies
           and "        HELD_AT.get(self as usize).copied().unwrap_or(HeldAt::NONE)\n" in rpolicies
           and "=> field_held!" not in rpolicies
           and "select_at" not in rpolicies and "held_at::<" not in rpolicies
           and "pub enum SnapshotField {}\n" in nothing and "        match self {}\n" in nothing
           and "field_held" not in nothing)
    expect("a policy the build does not carry has no field, no arm and no field reader",
           '    #[cfg(feature = "carries-a")]\n    EagerFlush,\n' in crust
           and '            #[cfg(feature = "carries-a")]\n            Self::EagerFlush => EagerFlush::NAMES,\n'
               in crust
           and '#[cfg(feature = "carries-a")]\nimpl PolicyField for EagerFlush {\n' in crust
           and '    #[cfg(feature = "carries-a")]\n    field_held!(EagerFlush, eager_flush),\n' in crust
           and "#[cfg" not in policy_field_rust({"id": "wire-mode"})[1])
    expect("an arm past the line's width puts its body in a block, as the formatter does",
           match_arm_rust("    ", "Self::A", "b") == ["    Self::A => b,"]
           and match_arm_rust("    ", "Self::A", "c" * 100)
           == ["    Self::A => {", "        " + "c" * 100, "    }"])
    expect("a table of one policy fits a line, as the formatter leaves it",
           "pub static POLICIES: [PolicyEntry; POLICY_COUNT] = [PolicyEntry::of::<EagerFlush>()];\n"
           in emit_rust_policies({"policies": [p for p in pdecl["policies"] if p["kind"] == "bool"]}))
    expect("a declaration without a profile declares none, and each original's profile states "
           "every policy a document may state",
           "pub const DECLARED_PROFILES: [Profile; 0] = [];\n" in rpolicies
           and "use crate::policy_document::{PolicySet, Profile, Statement};\n" in rpolicies
           and all(f'const PROFILE_OF_{snake(o).upper()}: Profile = Profile {{\n    id: "{o}",\n'
                   "    statements: PolicySet::declared(&[\n" in rpolicies for o in BASE_ABI))
    one = emit_rust_policies({"policies": [p for p in pdecl["policies"] if p["kind"] == "bool"]})
    expect("one policy's literal is past rustfmt's struct width and goes one field a line",
           "        Self {\n            eager_flush: Bound::build_default(),\n        }\n" in one
           and "use super::{policy_bool, policy_defaults_only};" in one)
    # Where each limit is bound.
    rbindings = emit_rust_limit_bindings(sdecl)
    expect("each limit is a LimitBinding constant of its own name, in the declaration's words",
           "use crate::policy_binding::{Binding, Driven, LimitBinding, LimitKind, Scope, Storage, Wire};\n"
           in rbindings
           and "/// Where [`super::MAX_A`] is bound.\n"
               "pub const MAX_A: LimitBinding = LimitBinding {\n    kind: LimitKind::Bound,\n"
               "    driven: Some(Driven::Remote),\n    range: None,\n    storage: Storage::Both,\n"
               "    scope: &[Scope::Session],\n    binding_heap: Some(Binding::Open),\n"
               "    binding_fixed: Some(Binding::Build),\n    wire: Wire::None,\n};\n" in rbindings)
    widened = emit_rust_limit_bindings({"limits": [dict(sdecl["limits"][0], scope=["runtime", "link"],
                                                        storage="capacity", binding_heap="none")]})
    expect("a limit held at several scopes lists them, and a profile that does not read it is None",
           "    scope: &[Scope::Runtime, Scope::Link],\n    binding_heap: None,\n" in widened
           and "    storage: Storage::Capacity,\n" in widened)
    expect("no limit is no import", "use crate" not in emit_rust_limit_bindings({"limits": []}))
    # The run-time document's schema: the policies and limits a stage after the build decides.
    schema = json.loads(emit_config_schema(dict(pdecl, limits=sdecl["limits"])))
    spolicies = schema["properties"]["zext"]["properties"]["policies"]["properties"]
    slimits = schema["properties"]["zext"]["properties"]["limits"]["properties"]
    expect("the schema is draft 2020-12 and closed under `zext`",
           schema["$schema"] == "https://json-schema.org/draft/2020-12/schema"
           and schema["properties"]["zext"]["additionalProperties"] is False)
    expect("a policy the open or a running node decides is in the schema with its values and binding",
           list(spolicies) == ["wire-mode", "eager-flush"]
           and spolicies["wire-mode"]["enum"] == ["os-default", "on", "off"]
           and spolicies["wire-mode"]["description"] == "How the wire is set."
           and spolicies["wire-mode"]["x-zext-binding"] == "live"
           and spolicies["wire-mode"]["x-zext-boundary"] == "the next time the link opens"
           and spolicies["eager-flush"]["enum"] == ["off", "on"]
           and "x-zext-boundary" not in spolicies["eager-flush"])
    build_bound = decl_of(read_decl_toml(with_policy.replace(
        'binding = "open"\nmutability = "fixed"\n', 'binding = "build"\nmutability = "fixed"\n')))
    expect("a policy the build fixes is not in the schema",
           list(json.loads(emit_config_schema(build_bound))["properties"]["zext"]["properties"]
                ["policies"]["properties"]) == ["wire-mode"])
    expect("a bound a stage after the build decides is a count of at least 1 or `unbounded`",
           slimits["MAX_A"] == {"description": "A table.",
                                "oneOf": [{"type": "integer", "minimum": 1},
                                          {"const": "unbounded"}],
                                "x-zext-kind": "bound", "x-zext-driven": "remote",
                                "x-zext-storage": "both", "x-zext-scope": "session",
                                "x-zext-binding-heap": "open", "x-zext-binding-fixed": "build",
                                "x-zext-wire": "none"})
    built_only = [dict(sdecl["limits"][0], storage="capacity", binding_heap=stage)
                  for stage in ("open", "none")]
    expect("a capacity alone is not in the schema, whatever stage sizes it",
           json.loads(emit_config_schema({"policies": [], "limits": built_only}))["properties"]["zext"]
           ["properties"]["limits"]["properties"] == {})
    expect("a limit no machine reads from a statement is not in the schema",
           json.loads(emit_config_schema({"policies": [], "limits": [
               dict(sdecl["limits"][0], read=LIMIT_READ_BUILD)]}))["properties"]["zext"]
           ["properties"]["limits"]["properties"] == {})
    expect("a description is the help's first sentence, a stop inside an address not ending it",
           first_sentence("A locator (for example udp/192.168.1.10:7447). A longer one\nis refused.")
           == "A locator (for example udp/192.168.1.10:7447)."
           and first_sentence("No stop at all") == "No stop at all")
    expect("every generated file includes the limit bindings and the schema",
           GENERATED.get("rust-limit-bindings", (None,))[0] == RUST_LIMIT_BINDINGS
           and GENERATED.get("rust-limit-snapshots", (None,))[0] == RUST_LIMIT_SNAPSHOTS
           and GENERATED.get("config-schema", (None,))[0] == CONFIG_SCHEMA)
    # The profiles: named sets of policy values a run-time document starts from.
    with_profile = with_policy + PROFILE_SAMPLE
    expect("a sample profile declaration validates", validate_decl(read_decl_toml(with_profile)) == [])

    def profile_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(with_profile.replace(old, new))))

    expect("a profile that names no declared policy is refused",
           profile_refused('eager-flush = "on"', 'eager-burst = "on"',
                           "profile `quiet`: `eager-burst` is not a declared policy"))
    expect("a profile value that is not one of its policy's is refused",
           profile_refused('eager-flush = "on"', 'eager-flush = "sometimes"',
                           "profile `quiet`: 'sometimes' is not a value of `eager-flush` (off, on)"))
    expect("a profile value that is not a string is refused",
           profile_refused('eager-flush = "on"', "eager-flush = 1",
                           "profile `quiet`: 1 is not a value of `eager-flush`"))
    expect("a profile that states a policy only the build decides is refused",
           profile_refused('binding = "open"\nmutability = "fixed"\n',
                           'binding = "build"\nmutability = "fixed"\n',
                           "profile `quiet`: `eager-flush` is decided by the build alone"))
    expect("the standard profile that leaves out a policy a document may state is refused",
           profile_refused('wire-mode = "os-default"\n', "",
                           "profile `standard`: states every policy a document may state, and "
                           "leaves out wire-mode"))
    expect("any other profile that leaves out a policy a document may state is refused",
           profile_refused('wire-mode = "off"\n', "",
                           "profile `quiet`: states every policy a document may state, and "
                           "leaves out wire-mode"))
    expect("the standard profile that states a policy off its default is refused",
           profile_refused('wire-mode = "os-default"', 'wire-mode = "on"',
                           "profile `standard`: states `wire-mode` = 'on', and its default, "
                           "zenoh-pico's own value, is 'os-default'"))
    expect("the standard profile leaves out a policy only the build decides, and validates",
           validate_decl(read_decl_toml(with_profile.replace(
               'binding = "open"\nmutability = "fixed"\n', 'binding = "build"\nmutability = "fixed"\n')
               .replace('eager-flush = "off"\n', "").replace('eager-flush = "on"\n', ""))) == [])
    expect("a profile declared twice is refused",
           any("a profile id is declared twice" in p
               for p in validate_decl(read_decl_toml(with_profile + PROFILE_SAMPLE))))
    expect("a key a profile does not have is refused",
           profile_refused('id = "quiet"\n', 'id = "quiet"\nspare = 1\n',
                           "profile `quiet`: `spare` is not a key a profile has"))
    expect("a profile with no table of values is refused",
           profile_refused('\n[profile.policies]\neager-flush = "on"\n', "",
                           "profile `quiet`: states its values in a `[profile.policies]` table"))
    expect("a profile id that is not lowercase words is refused",
           profile_refused('id = "quiet"', 'id = "Quiet_One"', "an id is lowercase words"))
    expect("a profile with no help is refused",
           profile_refused("help = '''\nFlush early, wire off.\n'''\n", "", "it has no help"))
    expect("the reader puts a profile's values in the last profile opened",
           [p["policies"] for p in read_decl_toml(PROFILE_SAMPLE)["profile"]]
           == [{"eager-flush": "off", "wire-mode": "os-default"},
               {"eager-flush": "on", "wire-mode": "off"}])
    expect("a `[a.b]` table of a plain table is read as TOML reads it",
           read_decl_toml('[t]\nk = "v"\n[t.u]\nw = 1\n') == {"t": {"k": "v", "u": {"w": 1}}})
    expect("a `[a.b]` table before any `a` defines `a`, as TOML does, and one of a value is refused",
           read_decl_toml('[p.q]\nk = "v"\n') == {"p": {"q": {"k": "v"}}}
           and _refuses_toml('n = 3\n[n.q]\n') and _refuses_toml('n = []\n[n.q]\n'))
    expect("an array of tables over a table, and a table over one, are refused, as TOML refuses them",
           _refuses_toml('[p.q]\n[[p]]\n') and _refuses_toml('[[p]]\n[p]\n')
           and _refuses_toml('[p]\n[[p]]\n') and _refuses_toml('p = 1\n[p]\n'))
    expect("a header key quoted with no escape is read as TOML reads it, its dots its own",
           read_decl_toml("[t.'cfg(a.b = \"c\")']\nk = 1\n[\"u\"]\n")
           == {"t": {'cfg(a.b = "c")': {"k": 1}}, "u": {}}
           and _refuses_toml("[t.'x]\n") and _refuses_toml('[t."a\\"b"]\n'))
    expect("a header of more keys defines each table before its last, as TOML does",
           read_decl_toml('[a.b]\nk = 1\n[a.b.c.d]\nm = "s"\n[a.b.c.e]\n[a.\'x.y\'.z]\n')
           == {"a": {"b": {"k": 1, "c": {"d": {"m": "s"}, "e": {}}}, "x.y": {"z": {}}}}
           and _refuses_toml('[a.b.c]\n[a.b.c]\n') and _refuses_toml('[a]\nb = 1\n[a.b.c]\n'))
    sources = ('[a]\nsources = [{ name = "head", git = "self", at = "p/s", submodules = true }, '
               '{ name = "b", n = -2, tags = ["x", "y"], m = {} },]\n'
               'codes = { put = 1, del = 2 }\nnone = []\n')
    try:
        toml_now = importlib.import_module("tomllib")
    except ImportError:
        toml_now = None
    expect("an inline table of strings, integers, booleans, arrays and tables, an array of them and "
           "the integers of a policy's codes are read as TOML reads them",
           read_decl_toml(sources) == {"a": {
               "sources": [{"name": "head", "git": "self", "at": "p/s", "submodules": True},
                           {"name": "b", "n": -2, "tags": ["x", "y"], "m": {}}],
               "codes": {"put": 1, "del": 2}, "none": []}}
           and (toml_now is None or read_decl_toml(sources) == toml_now.loads(sources)))
    expect("an inline table with a key twice, a quoted key, a trailing comma, a value of another "
           "shape or anything after it is refused, as is an array of tables left open on its line",
           _refuses_toml('t = { a = 1, a = 2 }\n') and _refuses_toml('t = { "a" = 1 }\n')
           and _refuses_toml('t = { a = 1, }\n') and _refuses_toml('t = { a = 1.5 }\n')
           and _refuses_toml('t = { a = 1 } x\n') and _refuses_toml('t = [{ a = 1 },\n]\n'))
    expect("a `[a.b]` table set twice on one element is refused",
           _refuses_toml('[[p]]\n[p.q]\nk = "v"\n[p.q]\n')
           and not _refuses_toml('[[p]]\n[p.q]\nk = "v"\n[[p]]\n[p.q]\nk = "w"\n'))
    profile_decl = decl_of(read_decl_toml(with_profile))
    rprofiles = emit_rust_policies(profile_decl)
    expect("a profile is a constant whose statements follow the declaration's order of policies,"
           " held as the set the build evaluates and asserted to hold each of them",
           "use crate::policy_document::{PolicySet, Profile, Statement};\n" in rprofiles
           and "const PROFILE_STANDARD: Profile = Profile {\n    id: \"standard\",\n"
               "    statements: PolicySet::declared(&[\n"
               "        Statement::new(\"wire-mode\", \"os-default\"),\n"
               "        Statement::new(\"eager-flush\", \"off\"),\n    ]),\n};\n" in rprofiles
           and "const _: () = assert!(PROFILE_STANDARD.statements.len() == 2);\n" in rprofiles
           and "const PROFILE_QUIET: Profile = Profile {\n    id: \"quiet\",\n"
               "    statements: PolicySet::declared(&[\n"
               "        Statement::new(\"wire-mode\", \"off\"),\n"
               "        Statement::new(\"eager-flush\", \"on\"),\n    ]),\n};\n" in rprofiles
           and "const _: () = assert!(PROFILE_QUIET.statements.len() == 2);\n" in rprofiles)
    expect("a profile's doc is its help, and PROFILES holds every profile",
           "/// The profile `quiet`: Flush early, wire off.\nconst PROFILE_QUIET" in rprofiles
           and "pub const DECLARED_PROFILES: [Profile; 2] = [PROFILE_STANDARD, PROFILE_QUIET];\n"
               in rprofiles
           and "pub static PROFILES: [Profile; PROFILE_COUNT] =\n"
               "    joined(&DECLARED_PROFILES, &ORIGINAL_PROFILES, &BUILD_PROFILES);\n" in rprofiles)
    expect("a statement past rustfmt's call width goes one argument a line",
           rust_statement("p" * 50, "v" * 20)
           == ["        Statement::new(", '            "' + "p" * 50 + '",',
               '            "' + "v" * 20 + '",', "        ),"]
           and rust_statement("p", "v") == ['        Statement::new("p", "v"),'])
    empty_profile = emit_rust_policies(dict(pdecl, profiles=[{"id": "none", "help": "None.",
                                                              "policies": {}}]))
    expect("a profile that states nothing has an empty set and no assertion",
           "    id: \"none\",\n    statements: PolicySet::new(),\n};\n" in empty_profile
           and "const _: () = assert!(PROFILE" not in empty_profile)
    expect("a profile may not take the name of an original's",
           profile_refused('id = "quiet"', 'id = "zenoh-c"',
                           "profile `zenoh-c`: `zenoh-c` names the profile of that original"))
    opols = [{"id": "lean", "kind": "bool", "default": "off", "binding": "open",
              ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "on"}},
             {"id": "built", "kind": "choice", "default": "a", "binding": "build",
              ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "b"}},
             {"id": "carried", "kind": "bool", "default": "off", "binding": "open",
              "capability": "c"}]
    orust = "\n".join(original_profiles_rust(opols)) + "\n"
    expect("each original's profile states every policy a document may state at that original's "
           "own value, and the build compiles whether it holds it from every policy's own value",
           'const PROFILE_OF_ZENOH_PICO: Profile = Profile {\n    id: "zenoh-pico",\n'
           '    statements: PolicySet::declared(&[\n        Statement::new("lean", "on"),\n'
           '        Statement::new("carried", "off"),\n    ]),\n};\n' in orust
           and 'Statement::new("built"' not in orust
           and "const OWN_ZENOH_PICO: [OwnValue; 3] = [\n"
               '    OwnValue::new("lean", "on", <Lean as PolicyValue>::DEFAULT as usize),\n'
               '    OwnValue::new("built", "b", <Built as PolicyValue>::DEFAULT as usize),\n'
               '    OwnValue::new("carried", "off", <Carried as PolicyValue>::DEFAULT as usize),\n'
               "];\n" in orust
           and "const OWN_ZENOH_C: [OwnValue; 3] = [\n"
               '    OwnValue::new("lean", "off", <Lean as PolicyValue>::DEFAULT as usize),\n' in orust
           and "#[cfg" not in orust
           and build_place_rust({"id": "coded", "wire_codes": {}}) == "<Coded as PolicyValue>::DEFAULT.position()"
           and "        original: Original::ZenohPico,\n        profile: PROFILE_OF_ZENOH_PICO,\n"
               "        departure: departure(&OWN_ZENOH_PICO),\n" in orust)
    expect("an item of a table past rustfmt's call width goes one argument a line",
           rust_call_items("f", ['"' + "p" * 50 + '"', '"v"', "true"])
           == ["    f(", '        "' + "p" * 50 + '",', '        "v",', "        true,", "    ),"]
           and rust_call_items("f", ['"p"', "true"]) == ['    f("p", true),'])
    pschema = json.loads(emit_config_schema(dict(profile_decl, limits=sdecl["limits"])))
    expect("the schema names the profiles a document may start from, before its policies",
           list(pschema["properties"]["zext"]["properties"])
           == ["version", "profile", "policies", "limits", "e2e", "owned-address", "transport"]
           and pschema["properties"]["zext"]["properties"]["profile"]["enum"]
           == ["standard", "quiet", "zenoh-pico", "zenoh-c", "zenoh"])
    expect("the schema names the node's own address as a dotted IPv4 string",
           pschema["properties"]["zext"]["properties"]["owned-address"]["format"] == "ipv4"
           and pschema["properties"]["zext"]["properties"]["owned-address"]["type"] == "string")
    expect("a declaration without a profile has no `profile` in the schema",
           "profile" not in schema["properties"]["zext"]["properties"])
    # The domain a build allows each policy.
    weager = next(p for p in pdecl["policies"] if p["id"] == "eager-flush")
    wmode = next(p for p in pdecl["policies"] if p["id"] == "wire-mode")
    expect("an allowance the build does not name allows its value",
           policy_domain(weager, {}) == ["off", "on"]
           and policy_domain(wmode, {}) == ["os-default", "on", "off"])
    expect("an allowance `off` leaves its value out and `on` keeps it",
           policy_domain(wmode, {"WZ_POLICY_WIRE_MODE_ALLOWS_ON": "off",
                                 "WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "on"}) == ["os-default", "off"])
    expect("a domain that leaves out upstream's default is refused",
           _refuses_domain(weager, {"WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF": "off"}))
    expect("a domain is held to the build's stated default, not upstream's",
           _refuses_domain(weager, {"WZ_POLICY_EAGER_FLUSH": "on",
                                    "WZ_POLICY_EAGER_FLUSH_ALLOWS_ON": "off"})
           and policy_domain(weager, {"WZ_POLICY_EAGER_FLUSH": "on",
                                      "WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF": "off"}) == ["on"])
    # The value a package's crate answers.
    ptext = with_policy.replace('choices = ["os-default", "on", "off"]\n',
                                'choices = ["os-default", "package"]\npackage_item = "WIRE_MODE"\n')
    ppdecl = decl_of(read_decl_toml(ptext))
    pmode = next(p for p in ppdecl["policies"] if p["id"] == "wire-mode")
    asks = "WZ_POLICY_WIRE_MODE_ALLOWS_PACKAGE"

    def package_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(ptext.replace(old, new))))

    expect("a choice with the value `package` names its item of the package face, is not at that "
           "value by default, and no other policy names an item",
           validate_decl(read_decl_toml(ptext)) == []
           and package_refused('package_item = "WIRE_MODE"\n', "", "names no item of the package face")
           and package_refused('"WIRE_MODE"\n', '"wire_mode"\n', "names no item of the package face")
           and package_refused('default = "os-default"', 'default = "package"', "has no answer to run")
           and package_refused('upstream = "Flushes', 'package_item = "FLUSH"\nupstream = "Flushes',
                               "is stated only by a choice with the value")
           and package_item_problems("wire-mode", dict(pmode, capability="codec")) == [])
    cmode = dict(pmode, capability="codec")
    expect("a carried policy with the value `package` allows it only where the build carries the "
           "capability and asks for the value",
           policy_domain(cmode, {asks: "on"}) == ["os-default", "package"]
           and policy_domain(cmode, {}) == ["os-default"]
           and policy_domain(cmode, {}, carried=False) == ["os-default"]
           and _refuses_uncarried(cmode, {asks: "on"}))
    expect("no build allows `package` unasked, one that states it or its allowance does",
           policy_domain(pmode, {}) == ["os-default"]
           and policy_domain(pmode, {POLICY_DOMAINS_ENV: "full"}) == ["os-default"]
           and policy_domain(pmode, {asks: "on"}) == ["os-default", "package"]
           and policy_domain(pmode, {asks: "on"}, no_os=True) == ["os-default", "package"]
           and policy_domain(pmode, {"WZ_POLICY_WIRE_MODE": "package"}) == ["os-default", "package"]
           and _refuses_domain(pmode, {"WZ_POLICY_WIRE_MODE": "package", asks: "off"}))
    prust = emit_rust_policies(ppdecl)
    expect("the generated domain leaves `package` out unasked, and a build that allows it with no "
           "package that answers is refused",
           "    .only_if_asked(\n"
           f'        option_env!("{asks}"),\n'
           "        Self::Package as usize,\n        Self::DEFAULT as usize,\n    );\n" in prust
           and "    crate::policy_binding::package_answers::<WireMode>(\n"
               "        WireMode::Package as usize,\n"
               "        <wz_package_slot::Selected as wz_package_face::Package>::WIRE_MODE.is_some(),\n"
               in prust
           and "only_if_asked" not in emit_rust_policies(pdecl)
           and "package_answers" not in emit_rust_policies(pdecl))
    expect("the Kconfig allows `package` by default only where it is the chosen value",
           f'config {asks}\n\tbool "wire-mode allows package" if !WZ_POLICY_WIRE_MODE_PACKAGE\n'
           "\tdefault y if WZ_POLICY_WIRE_MODE_PACKAGE\n" in emit_kconfig_policies(ppdecl))
    # A policy only the build decides: nothing after the build selects it, in any build.
    bmode = dict(wmode, binding=BUILD_BINDING)
    expect("a policy only the build decides keeps its default alone unless the build widens it",
           policy_domain(bmode, {}) == ["os-default"]
           and policy_domain(bmode, {"WZ_POLICY_WIRE_MODE": "off"}) == ["off"]
           and policy_domain(bmode, {"WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "on"}) == ["os-default", "off"]
           and policy_domain(bmode, {POLICY_DOMAINS_ENV: "full"}) == ["os-default", "on", "off"]
           and policy_domain(wmode, {}) == ["os-default", "on", "off"])
    bown = dict(bmode, **{ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off"}})
    expect("a policy only the build decides is built at the own value of the one original whose ABI "
           "the build serves alone, its domain that value alone; a build of two originals, of none, "
           "or one that states the policy or the value's allowance keeps upstream's default",
           policy_domain(bown, {}, originals=("zenoh-pico",)) == ["off"]
           and unstated_build_default(bown, {}, True, ("zenoh-pico",)) == "off"
           and policy_domain(bown, {}, originals=("zenoh-pico", "zenoh-c")) == ["os-default", "off"]
           and policy_domain(bown, {}, originals=("zenoh-c",)) == ["os-default"]
           and policy_domain(bown, {}) == ["os-default"]
           and policy_domain(bown, {"WZ_POLICY_WIRE_MODE": "os-default"},
                             originals=("zenoh-pico",)) == ["os-default"]
           and policy_domain(bown, {"WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "on"},
                             originals=("zenoh-pico",)) == ["os-default", "off"]
           and policy_domain(bown, {"WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "off"},
                             originals=("zenoh-pico",)) == ["os-default"]
           and policy_domain(bown, {POLICY_DOMAINS_ENV: "full"},
                             originals=("zenoh-pico",)) == ["os-default", "on", "off"]
           and unstated_build_default(bown, {}, False, ("zenoh-pico",)) == "os-default"
           and unstated_build_default(dict(wmode, **{ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off"}}),
                                      {}, True, ("zenoh-pico",)) == "os-default")
    brust_own = emit_rust_policies(dict(pdecl, policies=[bown if p["id"] == "wire-mode" else p
                                                         for p in pdecl["policies"]]))
    expect("a policy only the build decides builds at the own value of the original the build "
           "serves alone, read from the session core's original features; nothing else does",
           "const SERVED_ALONE: Option<Original> = match (\n"
           '    cfg!(feature = "original-zenoh-pico"),\n' in brust_own
           and "    (true, false, false) => Some(Original::ZenohPico),\n" in brust_own
           and "    const DEFAULT: Self = match Self::stated() {\n"
               "        Some(_) if !Self::STATED => Self::unstated(),\n"
               "        Some(value) => value,\n" in brust_own
           and "        let own = match original {\n"
               "            Original::ZenohPico => Self::Off,\n"
               "            _ => Self::OsDefault,\n        };\n"
               "        if Self::own_allowance_stated(original) {\n" in brust_own
           and "SERVED_ALONE" not in emit_rust_policies(odecl)
           and "Self::unstated()" not in emit_rust_policies(odecl))
    kbuild = "\n".join(policy_domain_kconfig(bmode) + policy_domain_kconfig(
        dict(weager, binding=BUILD_BINDING)))
    expect("a policy only the build decides allows only its chosen value unless one is set",
           "config WZ_POLICY_WIRE_MODE_ALLOWS_ON\n\tbool \"wire-mode allows on\" if "
           "!WZ_POLICY_WIRE_MODE_ON\n\tdefault y if WZ_POLICY_WIRE_MODE_ON\n" in kbuild
           and "config WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF\n\tbool \"eager-flush allows off\" if "
               "WZ_POLICY_EAGER_FLUSH\n\tdefault y if !WZ_POLICY_EAGER_FLUSH\n" in kbuild
           and "config WZ_POLICY_EAGER_FLUSH_ALLOWS_ON\n\tbool \"eager-flush allows on\" if "
               "!WZ_POLICY_EAGER_FLUSH\n\tdefault y if WZ_POLICY_EAGER_FLUSH\n" in kbuild
           and kbuild.count("only the chosen value is allowed unless this is set here.") == 5
           and "\tdefault y\n" not in kbuild)
    kcarried = "\n".join(policy_domain_kconfig(bmode, "WZ_CAP_A"))
    expect("a carried policy only the build decides allows its codeless value alone where its "
           "carrier is off, where no value of the choice is chosen",
           "config WZ_POLICY_WIRE_MODE_ALLOWS_OS_DEFAULT\n\tbool \"wire-mode allows os-default\" if "
           "!WZ_POLICY_WIRE_MODE_OS_DEFAULT\n\tdefault y if WZ_POLICY_WIRE_MODE_OS_DEFAULT || "
           "!WZ_CAP_A\n\thelp\n" in kcarried
           and "\tdefault y if WZ_POLICY_WIRE_MODE_ON\n\tdepends on WZ_CAP_A\n" in kcarried
           and kcarried.count("|| !WZ_CAP_A") == 1)
    rbuild = emit_rust_policies(
        {**pdecl, "policies": [bmode if q["id"] == "wire-mode" else q for q in pdecl["policies"]]})
    expect("a policy only the build decides reads the build's rule of its unstated allowances",
           "use super::{build_policy_defaults_only, policy_bool, policy_choice, policy_defaults_only};"
           in rbuild
           and 'const BUILD_DEFAULTS_ONLY: bool = build_policy_defaults_only(option_env!("'
               f'{POLICY_DOMAINS_ENV}"));\n' in rbuild
           and rbuild.count("        BUILD_DEFAULTS_ONLY,\n") == 1
           and "BUILD_DEFAULTS_ONLY" not in rpolicies
           and "build_policy_defaults_only" not in rpolicies)
    expect("an allowance that is neither on nor off is refused",
           _refuses_domain(weager, {"WZ_POLICY_EAGER_FLUSH_ALLOWS_ON": "y"}))
    expect("a target with no operating system keeps the default alone where nothing is stated",
           policy_domain(weager, {}, no_os=True) == ["off"]
           and policy_domain(wmode, {}, no_os=True) == ["os-default"]
           and policy_domain(weager, {"WZ_POLICY_EAGER_FLUSH": "on"}, no_os=True) == ["on"])
    expect("a stated allowance wins over the target's rule, so an image may widen a domain",
           policy_domain(wmode, {"WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "on"}, no_os=True)
           == ["os-default", "off"])
    expect("WZ_POLICY_DOMAINS forces either rule, and any other text is refused",
           policy_domain(wmode, {"WZ_POLICY_DOMAINS": "full"}, no_os=True) == ["os-default", "on", "off"]
           and policy_domain(wmode, {"WZ_POLICY_DOMAINS": "defaults"}) == ["os-default"]
           and _refuses_domain(wmode, {"WZ_POLICY_DOMAINS": "all"}))
    expect("a build where nothing selects a policy keeps the default alone where nothing is stated",
           policy_domain(weager, {}, selects=False) == ["off"]
           and policy_domain(wmode, {}, selects=False) == ["os-default"]
           and policy_domain(wmode, {}, no_os=True, selects=False) == ["os-default"]
           and policy_domain(weager, {"WZ_POLICY_EAGER_FLUSH": "on"}, selects=False) == ["on"])
    expect("a stated allowance and WZ_POLICY_DOMAINS win over the rule of a build that selects nothing",
           policy_domain(wmode, {"WZ_POLICY_WIRE_MODE_ALLOWS_OFF": "on"}, selects=False)
           == ["os-default", "off"]
           and policy_domain(wmode, {"WZ_POLICY_DOMAINS": "full"}, selects=False)
           == ["os-default", "on", "off"])
    ceager = dict(weager, capability="a")
    expect("a build without a policy's capability allows upstream's value alone, whatever the rule",
           policy_domain(ceager, {}, carried=False) == ["off"]
           and policy_domain(ceager, {"WZ_POLICY_DOMAINS": "full"}, carried=False) == ["off"]
           and policy_domain(ceager, {}) == ["off", "on"]
           and policy_domain(weager, {}, carried=False) == ["off", "on"])
    expect("a build without a policy's capability refuses an allowance or a default of its other value",
           _refuses_uncarried(ceager, {"WZ_POLICY_EAGER_FLUSH_ALLOWS_ON": "on"})
           and _refuses_uncarried(ceager, {"WZ_POLICY_EAGER_FLUSH": "on"})
           and _refuses_uncarried(ceager, {"WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF": "off"})
           and not _refuses_uncarried(ceager, {"WZ_POLICY_EAGER_FLUSH_ALLOWS_ON": "off"}))
    policy_rs = POLICY_RS.read_text(encoding="utf-8")
    expect("the build decides the unstated rule from its target and from the feature of a door",
           'cfg!(target_os = "none")' in policy_rs
           and f'cfg!(feature = "{POLICY_SELECTION_FEATURE}")' in policy_rs
           and "    no_os || !selects\n" in policy_rs)
    expect("the build keeps a policy only it decides at its default unless `full` is stated",
           "pub const fn build_policy_defaults_only(stated: Option<&str>) -> bool {\n" in policy_rs
           and '        Some(text) => !same(text, "full"),\n        None => true,\n' in policy_rs)
    expect("the generated rule and the Kconfig help name the build that selects nothing",
           f"(no `{POLICY_SELECTION_FEATURE}`)" in rpolicies
           and "or a build where nothing selects a policy after it," in kpolicies)
    pico_doors = re.search(r"^config-policy = \[(.*?)\]$", MANIFESTS["pico"].read_text(encoding="utf-8"),
                           re.MULTILINE | re.DOTALL)
    expect("the pico config doors keep the domains wide, and a pico build without them does not",
           pico_doors is not None
           and f'"wz-session-core/{POLICY_SELECTION_FEATURE}"' in pico_doors.group(1))
    expect("each value of a policy is an allowance: default y, its prompt hidden while it is the default",
           "config WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF\n"
           "\tbool \"eager-flush allows off\" if WZ_POLICY_EAGER_FLUSH\n\tdefault y\n\thelp\n" in kpolicies
           and "config WZ_POLICY_EAGER_FLUSH_ALLOWS_ON\n"
               "\tbool \"eager-flush allows on\" if !WZ_POLICY_EAGER_FLUSH\n\tdefault y\n" in kpolicies
           and "config WZ_POLICY_WIRE_MODE_ALLOWS_OS_DEFAULT\n"
               "\tbool \"wire-mode allows os-default\" if !WZ_POLICY_WIRE_MODE_OS_DEFAULT\n"
               "\tdefault y\n" in kpolicies
           and kpolicies.count("_ALLOWS_") == 5)
    expect("an allowance is a declared symbol, so a value whose allowance names another's option is refused",
           policy_refused('["os-default", "on", "off"]', '["os-default", "allows-on", "on"]',
                          "declared twice"))
    expect("a boundary that is not one line of printable ASCII is refused",
           policy_refused('boundary = "the next time the link opens"',
                          'boundary = "the next time the link opens\\u00e9"', "printable ASCII"))
    binding_rs = POLICY_BINDING_RS.read_text(encoding="utf-8")
    expect("the hand-written enums spell the declaration's words",
           check_policy_binding_rs(binding_rs) == [])
    expect("an enum missing a word of the declaration is a finding",
           any("Mutability has the variants" in f
               for f in check_policy_binding_rs(binding_rs.replace("    Quiescent,\n", "", 1))))
    import tempfile

    with tempfile.TemporaryDirectory() as reads_tmp:
        reads = pathlib.Path(reads_tmp) / "crates"
        reads.mkdir()
        (reads / "a.rs").write_text('const A: bool = policy_bool(option_env!("WZ_POLICY_X"));\n', encoding="utf-8")
        (reads / "b.rs").write_text('// option_env!("WZ_POLICY_X") is how it is read\n', encoding="utf-8")
        (reads / RUST_POLICIES.name).write_text('const A: Option<&str> = option_env!("WZ_POLICY_X");\n',
                                                encoding="utf-8")
        found = check_policy_reads(reads)
        expect("a crate that reads a policy itself is a finding; a comment and the generated module are not",
               len(found) == 1 and found[0].startswith("crates/a.rs:1"))
    expect("a row that reads WZ_LIMIT_* itself is a finding",
           any("itself" in f for f in check_caps_rs(
               sdecl, bound + 'const X: usize = limit(option_env!("WZ_LIMIT_X"), 1);\n')))
    expect("documentation that names the form is not a reading",
           check_caps_rs(sdecl, bound + '//! read as `limit(option_env!("WZ_LIMIT_<NAME>"), d)`\n') == [])
    bad_limit = SAMPLE.replace('kconfig = "WZ_LIMIT_MAX_A"', 'kconfig = "WZ_LIMIT_MAX_B"')
    expect("a limit whose symbol is not its name is refused",
           any("not WZ_LIMIT_MAX_A" in p for p in validate_decl(read_decl_toml(bad_limit))))
    rusty = SAMPLE.replace("A table.\n'''", "A [`crate::x::Table`].\n'''")
    expect("a limit help naming a Rust item is refused",
           any("Rust items" in p for p in validate_decl(read_decl_toml(rusty))))
    two_para = SAMPLE.replace("A table.\n'''", "A table.\n\nMore.\n'''")
    expect("a limit help of two paragraphs is refused",
           any("paragraph" in p for p in validate_decl(read_decl_toml(two_para))))

    # Where a limit is bound: SAMPLE's limit is both a capacity and a quota. A limit that is not
    # `both` states no `on_heap`, so a text that makes it another storage drops that line.
    def limit_text(**stated: str) -> str:
        text = SAMPLE
        for key, value in stated.items():
            text = re.sub(rf"(?m)^{key} = .*$", f"{key} = {value}", text)
        if stated.get("storage", '"both"') != '"both"':
            text = text.replace('on_heap = "advisory"\n', "")
        if stated.get("storage") == '"capacity"':
            text = text.replace('read = "snapshot"\n', "")
        return text

    def limit_refused(text: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(text)))

    expect("a limit that states no `storage` is refused",
           limit_refused(SAMPLE.replace('storage = "both"\n', ""), "limit `MAX_A`: it states no `storage`"))
    expect("a limit that states no `binding_fixed` is refused",
           limit_refused(SAMPLE.replace('binding_fixed = "build"\n', ""), "states no `binding_fixed`"))
    expect("a limit storage outside its set is refused",
           limit_refused(limit_text(storage='"pool"'), "`storage` is 'pool', one of capacity"))
    expect("a limit binding outside the stages is refused",
           limit_refused(limit_text(binding_heap='"later"'), "`binding_heap` is 'later', one of build"))
    expect("a limit wire outside its set is refused",
           limit_refused(limit_text(wire='"loud"'), "`wire` is 'loud', one of none"))
    expect("a limit scope outside the scopes is refused",
           limit_refused(limit_text(scope='"galaxy"'), "`scope` is 'galaxy', one of runtime"))
    expect("a key a limit does not have is refused",
           limit_refused(SAMPLE.replace("default = 4\n", "default = 4\nspare = 1\n"),
                         "`spare` is not a key a limit has"))
    expect("a session default under the build's bound (`pico_open`) is no key a limit has",
           limit_refused(SAMPLE.replace("default = 4\n", "default = 4\npico_open = 1\n"),
                         "`pico_open` is not a key a limit has"))
    expect("a capacity decided while running is refused",
           limit_refused(limit_text(storage='"capacity"', binding_heap='"live"'),
                         "a `capacity` sizes storage, so it is decided by the open at the latest; "
                         "its `binding_heap` is 'live'"))
    expect("a capacity the heap profile decides at the open validates",
           validate_decl(read_decl_toml(limit_text(storage='"capacity"'))) == [])
    expect("a capacity only the fixed profile reads validates",
           validate_decl(read_decl_toml(limit_text(storage='"capacity"', binding_heap='"none"'))) == [])
    expect("a quota fixed at the build is refused",
           limit_refused(limit_text(storage='"quota"'), "its `binding_fixed` is 'build'"))
    expect("a quota decided while running validates",
           validate_decl(read_decl_toml(limit_text(storage='"quota"', binding_heap='"live"',
                                                   binding_fixed='"live"'))) == [])
    expect("a limit that is both, lent at the open by the fixed profile, validates",
           validate_decl(read_decl_toml(limit_text(binding_fixed='"open"'))) == [])
    expect("a limit that is both, decided while running by the fixed profile, is refused",
           limit_refused(limit_text(binding_fixed='"live"'), "a limit that is `both`"))
    expect("a limit that is both, fixed at the build by the heap profile, is refused",
           limit_refused(limit_text(binding_heap='"build"'), "a limit that is `both`"))
    expect("a limit neither storage profile reads is refused",
           limit_refused(limit_text(storage='"quota"', binding_heap='"none"', binding_fixed='"none"'),
                         "neither storage profile reads it"))
    expect("a limit a later stage decides that states no `read` is refused",
           limit_refused(SAMPLE.replace('read = "snapshot"\n', ""), "limit `MAX_A`: it states no `read`"))
    expect("a `read` outside its set is refused",
           limit_refused(limit_text(read='"cache"'), "`read` is 'cache', one of snapshot, build"))
    expect("a capacity alone that states `read` is refused",
           limit_refused(SAMPLE.replace('storage = "both"', 'storage = "capacity"')
                         .replace('on_heap = "advisory"\n', ""),
                         "a capacity is read from the build only, so it states no `read`"))
    expect("a limit held at two scopes validates",
           validate_decl(read_decl_toml(limit_text(scope='["runtime", "link"]'))) == [])
    expect("a scope array out of order is refused",
           limit_refused(limit_text(scope='["link", "runtime"]'), "lists two or more"))
    expect("a scope array of one scope is refused",
           limit_refused(limit_text(scope='["session"]'), "lists two or more"))
    expect("a scope array naming a scope twice is refused",
           limit_refused(limit_text(scope='["runtime", "runtime"]'), "lists two or more"))

    # What a limit's value is to the code: a bound names who makes it grow, a parameter its range.
    # Replaced as text: an artifact of SAMPLE has a `kind` of its own, which `limit_text` would
    # rewrite too.
    parameter = (SAMPLE.replace('kind = "bound"\ndriven = "remote"\n',
                                'kind = "parameter"\nrange = [1, 8]\n')
                 .replace('on_heap = "advisory"', 'on_heap = "capacity"'))
    expect("a parameter with a range holding its default validates",
           validate_decl(read_decl_toml(parameter)) == [])
    expect("a limit that states no `kind` is refused",
           limit_refused(SAMPLE.replace('kind = "bound"\n', ""), "limit `MAX_A`: it states no `kind`"))
    expect("a kind outside its set is refused",
           limit_refused(SAMPLE.replace('kind = "bound"', 'kind = "gauge"'),
                         "`kind` is 'gauge', one of bound, parameter"))
    expect("a bound that states no `driven` is refused",
           limit_refused(SAMPLE.replace('driven = "remote"\n', ""), "states no `driven`"))
    expect("a driver outside its set is refused",
           limit_refused(limit_text(driven='"both"'), "`driven` is 'both', one of local, remote"))
    expect("a bound with a range is refused",
           limit_refused(SAMPLE.replace("default = 4\n", "default = 4\nrange = [1, 8]\n"),
                         "a bound has no `range`"))
    most_bound = SAMPLE.replace("default = 4\n", "default = 4\nmost = 65535\n")
    expect("a bound whose code holds a narrower count states it and validates",
           validate_decl(read_decl_toml(most_bound)) == [])
    expect("a bound's `most` under its default is refused",
           limit_refused(SAMPLE.replace("default = 4\n", "default = 4\nmost = 3\n"),
                         "its default 4 is above its `most` 3"))
    expect("a parameter that states `most` is refused",
           limit_refused(SAMPLE.replace('kind = "bound"\ndriven = "remote"\n',
                                        'kind = "parameter"\nrange = [1, 8]\nmost = 8\n')
                         .replace('on_heap = "advisory"', 'on_heap = "capacity"'),
                         "only a bound states `most`"))
    mdecl = decl_of(read_decl_toml(most_bound))
    expect("a bound's `most` reaches its Kconfig range, its binding row, its schema and its domain",
           "\trange 0 65535\n" in emit_kconfig_limits(mdecl)
           and "    range: Some((0, 65535)),\n" in emit_rust_limit_bindings(mdecl)
           and json.loads(emit_config_schema(mdecl))["properties"]["zext"]["properties"]["limits"]
           ["properties"]["MAX_A"]["oneOf"][0]["maximum"] == 65535
           and "LimitDomain::of_bound_within(Self::CAPACITY, 65535, Self::DEFAULT, DEFAULTS_ONLY)"
           in emit_rust_limit_snapshots(mdecl))
    expect("a parameter that names a driver is refused",
           limit_refused(parameter.replace("range = [1, 8]\n", 'range = [1, 8]\ndriven = "local"\n'),
                         "a parameter states no `driven`"))
    expect("a parameter with no range is refused",
           limit_refused(parameter.replace("range = [1, 8]\n", ""), "states its `range` as [least, most]"))
    expect("a parameter whose range leaves out its default is refused",
           limit_refused(parameter.replace("range = [1, 8]", "range = [5, 8]"),
                         "its default 4 is outside its `range` [5, 8]"))
    expect("a range past what a 32-bit limit holds is refused",
           limit_refused(parameter.replace("range = [1, 8]", "range = [1, 4294967296]"),
                         "is not 0 <= least <= most <= 4294967295"))
    expect("a range of one end is refused",
           limit_refused(parameter.replace("range = [1, 8]", "range = [1]"),
                         "states its `range` as [least, most]"))
    expect("an advisory parameter is refused",
           limit_refused(parameter.replace('on_heap = "capacity"', 'on_heap = "advisory"'),
                         "a parameter is read by every profile that holds it"))
    expect("a limit that is both and states no `on_heap` is refused",
           limit_refused(SAMPLE.replace('on_heap = "advisory"\n', ""), "states no `on_heap`"))
    expect("an `on_heap` outside its set is refused",
           limit_refused(limit_text(on_heap='"spill"'), "`on_heap` is 'spill', one of advisory"))
    expect("an `on_heap` on a limit that is not both is refused",
           limit_refused(limit_text(storage='"quota"', binding_fixed='"live"')
                         .replace("default = 4\n", 'default = 4\non_heap = "quota"\n'),
                         "only a limit that is `both` states `on_heap`"))
    quota_bound = limit_text(storage='"quota"', binding_fixed='"live"')
    expect("a bound that sizes nothing may read 0 as no bound",
           validate_decl(read_decl_toml(quota_bound.replace(
               "default = 4\n", "default = 0\nzero_unbounded = true\n"))) == [])
    expect("0 as no bound on a limit that sizes storage is refused",
           limit_refused(SAMPLE.replace("default = 4\n", "default = 4\nzero_unbounded = true\n"),
                         "only a bound that sizes no storage (`quota`) reads `0` as no bound"))
    expect("`zero_unbounded = false` is refused",
           limit_refused(quota_bound.replace("default = 4\n", "default = 4\nzero_unbounded = false\n"),
                         "`zero_unbounded` is stated as true or not at all"))
    # What a limit is in upstream zenoh: a key of its configuration with the code that reads it, or
    # none with the reason. The citations here are real ones: the citation gate resolves every
    # anchored citation of this file at the pin.
    none_block = '[limit.upstream]\nzenoh = "none"\nreason = "A sample table upstream has no key for."\n'
    lease_cite = 'cite = ["`commons/zenoh-config/src/lib.rs` @ `lease: u64,`"]'
    pico_cite = 'cite = ["`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `Z_TRANSPORT_LEASE`"]'

    def upstream_text(*lines: str) -> str:
        return SAMPLE.replace(none_block, "".join(f"{line}\n" for line in ("[limit.upstream]",) + lines))

    expect("a limit whose upstream is a key, shown by the code that reads it, validates",
           validate_decl(read_decl_toml(upstream_text('zenoh = "transport/link/tx/lease"', lease_cite)))
           == [])
    expect("a limit upstream has no key for, citing what upstream holds instead, validates",
           validate_decl(read_decl_toml(upstream_text('zenoh = "none"', 'reason = "None."', lease_cite)))
           == [])
    expect("a limit that names no upstream counterpart is refused",
           limit_refused(SAMPLE.replace(none_block, ""), "limit `MAX_A`: it states no upstream counterpart"))
    # A zenoh preset's build takes the upstream key's own value as the limit's default, read from
    # zenoh's example configuration and never written in the declaration.
    zenoh_build = 'zenoh_build = "default"'
    lease_text = upstream_text('zenoh = "transport/link/tx/lease"', zenoh_build, lease_cite)
    zenoh_lease = upstream_config_members()["transport/link/tx/lease"]
    expect("zenoh's example configuration states its lease as a number",
           zenoh_lease.isdigit() and int(zenoh_lease) > 4)
    expect("a limit a zenoh build takes its upstream key's value of validates",
           validate_decl(read_decl_toml(lease_text)) == [])
    expect("a zenoh build's value of a limit is its upstream key's in zenoh's configuration",
           zenoh_build_defaults(read_decl_toml(lease_text)["limit"]) == {"MAX_A": int(zenoh_lease)}
           and zenoh_build_defaults(read_decl_toml(SAMPLE)["limit"]) == {})
    expect("`zenoh_build` in a word other than 'default' is refused",
           limit_refused(upstream_text('zenoh = "transport/link/tx/lease"', 'zenoh_build = "zenoh"',
                                       lease_cite), "`upstream.zenoh_build` is 'zenoh'"))
    expect("`zenoh_build` on a limit upstream has no key for is refused",
           limit_refused(upstream_text('zenoh = "none"', 'reason = "None."', zenoh_build),
                         "and its upstream is 'none'"))
    expect("a zenoh build's value outside the limit's range is refused",
           limit_refused(parameter.replace(none_block, "[limit.upstream]\n"
                                           'zenoh = "transport/link/tx/lease"\n'
                                           f"{zenoh_build}\n{lease_cite}\n"),
                         f"zenoh's {zenoh_lease} is outside its range [1, 8]"))
    expect("a key zenoh's configuration states as no number is refused for a zenoh build",
           limit_refused(upstream_text('zenoh = "transport/link/tx"', zenoh_build, lease_cite),
                         "states `transport/link/tx` as {, not a decimal number"))
    zdecl = decl_of(read_decl_toml(lease_text))
    sdecl_plain = decl_of(read_decl_toml(SAMPLE))
    zlimits = emit_rust_limits(zdecl)
    expect("a limit a zenoh build takes is compiled with zenoh's value under the core's feature",
           f'    if cfg!(feature = "{ZENOH_LIMITS_FEATURE}") {{\n        zenoh\n' in zlimits
           and f"zenoh_or({zenoh_lease}, 4)" in zlimits
           and "builds the pico ABI at that value too" in zlimits
           and "zenoh_or" not in emit_rust_limits(sdecl_plain))
    expect("the build script's questions name zenoh's limits and the core's statement of them",
           f'pub const ZENOH_LIMITS: &[(&str, u64)] = &[("WZ_LIMIT_MAX_A", {zenoh_lease})];'
           in emit_rust_conformance_items(zdecl)
           and f'pub const ZENOH_LIMITS_STATED_BY: &str = "{ZENOH_LIMITS_STATED_BY}";'
           in emit_rust_conformance_items(zdecl)
           and "pub const ZENOH_LIMITS: &[(&str, u64)] = &[];" in emit_rust_conformance_items(sdecl_plain))

    def limit_stated(env: dict[str, str]) -> int:
        body = env_statement(zdecl, "pico", [], env, {})
        return next(x["value"] for x in body["limits"] if x["id"] == "MAX_A")

    expect("a build whose core states a zenoh preset takes zenoh's value, else the default",
           limit_stated({ZENOH_LIMITS_STATED_BY: "1"}) == int(zenoh_lease)
           and limit_stated({ZENOH_LIMITS_STATED_BY: "0"}) == 4 and limit_stated({}) == 4)
    expect("a limit stated in a zenoh preset's build keeps what is stated",
           limit_stated({ZENOH_LIMITS_STATED_BY: "1", "WZ_LIMIT_MAX_A": "5"}) == 5)
    try:
        limit_stated({ZENOH_LIMITS_STATED_BY: "2"})
        core_word_refused = False
    except ValueError as exc:
        core_word_refused = "neither `0` nor `1`" in str(exc)
    expect("a core's statement in no word of it is refused", core_word_refused)
    expect("the declaration's zenoh preset opens upstream's own batch and waits upstream's own "
           "interest timeout, each read from its configuration",
           zenoh_build_defaults(load_decl()["limits"])
           == {"DECLARATION_SYNC_FINAL_TIMEOUT_MS": 10000, "PICO_UNICAST_BATCH_BYTES": 65535})
    # A zenoh preset raises a bound upstream zenoh has none of, in a zenoh preset's build alone.
    raised = SAMPLE.replace(none_block, none_block + '\n[limit.zenoh_preset]\nvalue = 9\n'
                            'reason = "Nine hold what upstream holds."\n')
    expect("a zenoh preset over the default validates and is a zenoh preset's default of the limit",
           validate_decl(read_decl_toml(raised)) == []
           and zenoh_build_defaults(read_decl_toml(raised)["limit"]) == {"MAX_A": 9})
    expect("a zenoh preset compiles the limit at its value under the zenoh preset's feature",
           'limit(option_env!("WZ_LIMIT_MAX_A"), zenoh_or(9, 4))'
           in emit_rust_limits({"limits": read_decl_toml(raised)["limit"]}))
    expect("a zenoh preset not over the default is refused",
           limit_refused(raised.replace("value = 9", "value = 4"), "is not over its default 4"))
    expect("a zenoh preset that states no reason is refused",
           limit_refused(raised.replace('reason = "Nine hold what upstream holds."\n', ""),
                         "its zenoh preset states no reason"))
    expect("a zenoh preset of a limit upstream has a key for is refused",
           limit_refused(SAMPLE.replace(none_block, "[limit.upstream]\n"
                                        'zenoh = "transport/link/tx/lease"\n'
                                        f"{lease_cite}\n"
                                        '\n[limit.zenoh_preset]\nvalue = 9\nreason = "r"\n'),
                         "and its upstream is not 'none'"))
    # A build for a target with no operating system takes a lower default of its own.
    bare = SAMPLE.replace(none_block, none_block + '\n[limit.no_os]\nvalue = 2\n'
                          'reason = "Two hold what a microcontroller image holds."\n')
    bdecl = decl_of(read_decl_toml(bare))
    expect("a default for no operating system under the default validates and is that build's",
           validate_decl(read_decl_toml(bare)) == [] and no_os_defaults(bdecl["limits"]) == {"MAX_A": 2})
    expect("it is compiled at its value on a target with no operating system, else the default",
           'limit(option_env!("WZ_LIMIT_MAX_A"), no_os_or(2, 4))' in emit_rust_limits(bdecl)
           and '    if cfg!(target_os = "none") {\n        no_os\n' in emit_rust_limits(bdecl)
           and "no_os_or" not in emit_rust_limits(sdecl_plain))
    expect("Kconfig makes it the default under its switch, which has no prompt",
           f"\tdefault 2 if {LIMIT_NO_OS_SWITCH}\n\tdefault 4\n" in emit_kconfig_limits(bdecl)
           and f"config {LIMIT_NO_OS_SWITCH}\n\tbool\n\thelp\n" in emit_kconfig_limits(bdecl)
           and LIMIT_NO_OS_SWITCH not in emit_kconfig_limits(sdecl_plain))
    expect("the build script's questions name each limit's default for no operating system",
           'pub const NO_OS_LIMITS: &[(&str, u64)] = &[("WZ_LIMIT_MAX_A", 2)];'
           in emit_rust_conformance_items(bdecl)
           and "pub const NO_OS_LIMITS: &[(&str, u64)] = &[];" in emit_rust_conformance_items(sdecl_plain))

    def bare_stated(features: list[str], env: dict[str, str]) -> int:
        body = env_statement(bdecl, "pico", features, env, {})
        return next(x["value"] for x in body["limits"] if x["id"] == "MAX_A")

    expect("a statement of a build for a platform takes the default for no operating system, and "
           "of a host build the declared one; a stated value is kept on either",
           bare_stated(["os-zephyr"], {}) == 2 and bare_stated([], {}) == 4
           and bare_stated(["os-zephyr"], {"WZ_LIMIT_MAX_A": "3"}) == 3)
    expect("a default for no operating system not under the default is refused",
           limit_refused(bare.replace("value = 2", "value = 4"), "is not under its default 4"))
    expect("a default for no operating system that states no reason is refused",
           limit_refused(bare.replace('reason = "Two hold what a microcontroller image holds."\n', ""),
                         "its default for no operating system states no reason"))
    expect("a default for no operating system beside a zenoh preset is refused",
           limit_refused(bare.replace('image holds."\n', 'image holds."\n\n[limit.zenoh_preset]\n'
                                      'value = 9\nreason = "r"\n'), "beside `zenoh_preset`"))
    expect("the declaration's locators default to a microcontroller's length on such a target",
           no_os_defaults(load_decl()["limits"]).get("MAX_LOCATOR_LEN") == 64)
    # A limit a crate below the session core sizes storage by: generated into that crate too.
    held = limit_text(storage='"capacity"')
    expect("CONTROL: the sample limit as a capacity validates", validate_decl(read_decl_toml(held)) == [])
    below = held.replace(none_block, 'crate = "wz-quic"\n' + none_block)
    expect("a limit a crate below the session core reads validates",
           validate_decl(read_decl_toml(below)) == [])
    expect("the crate's module reads it at the declared default, and holds no limit of no crate",
           'limit(option_env!("WZ_LIMIT_MAX_A"), 4)'
           in emit_rust_crate_limits({"limits": read_decl_toml(below)["limit"]}, "wz-quic")
           and "zenoh_or" not in emit_rust_crate_limits({"limits": read_decl_toml(below)["limit"]},
                                                        "wz-quic")
           and "MAX_A" not in emit_rust_crate_limits({"limits": read_decl_toml(held)["limit"]},
                                                     "wz-quic"))
    expect("a limit read by a crate the declaration does not know is refused",
           limit_refused(below.replace('crate = "wz-quic"', 'crate = "wz-other"'),
                         "`crate` is 'wz-other'"))
    expect("a limit of a crate below the session core that states a zenoh preset is refused",
           limit_refused(below.replace(none_block, none_block
                                       + '\n[limit.zenoh_preset]\nvalue = 9\nreason = "r"\n'),
                         "wz-quic has no feature a zenoh preset's build turns on"))
    expect("a limit a crate below the session core reads is a capacity or a constant of the build, "
           "read from no snapshot",
           limit_refused(SAMPLE.replace(none_block, 'crate = "wz-quic"\n' + none_block),
                         "a capacity or a constant of the build, read from no snapshot"))
    expect("no pico image of the size lane builds the core for a zenoh preset",
           size_lane_zenoh_limits_findings() == [])
    # Cargo's resolution of a weak edge (`x?/f`): it turns `f` on only once `x` is on by an edge of
    # its own, in whichever order the two are met; `dep:x` and `x/f` turn `x` on with its defaults
    # where the entry keeps them, and a dependency that is not optional is on with its crate.
    fixture_deps = {"a": {"x": ("x", True, True, []), "y": ("y", True, False, []),
                          "z": ("z", False, False, ["base"])}}
    fixture_feats = {"a": {"weak": ["x?/f"], "strong": ["dep:x"], "named": ["y/g"]},
                     "x": {"default": ["d"], "d": [], "f": []}, "y": {"g": []}, "z": {"base": []}}

    def fixture_on(start: list[str]) -> set[tuple[str, str]]:
        return features_turned_on("a", ["", *start], lambda of: fixture_deps.get(of, {}),
                         lambda of: fixture_feats.get(of, {}))

    expect("a weak edge into a dependency nothing else turns on turns nothing on, and a dependency "
           "that is not optional is on with its crate",
           fixture_on(["weak"]) == {("a", "weak"), ("z", "base")})
    expect("a weak edge turns its feature on once another edge turns the dependency on, met before "
           "or after it, with the dependency's defaults",
           all({("x", "f"), ("x", "default"), ("x", "d")} <= fixture_on(order)
               for order in (["weak", "strong"], ["strong", "weak"])))
    expect("a strong edge turns the dependency on with the feature it names and, where its entry "
           "keeps none, without its defaults",
           ("y", "g") in fixture_on(["named"]) and ("y", "default") not in fixture_on(["named"]))
    coop_examples = features_turned_on("wz-zenoh", ["", "engine-coop", "transport_tcp", "transport_udp"])
    expect("the family's zenoh on the cooperative engine does not carry what only its tokio "
           "engine's crate turns on, through a weak edge of its transports; its default does",
           (SESSION_CORE, CARRIER_FEATURE_PREFIX + "scout-wildcard-ask") not in coop_examples
           and (SESSION_CORE, CARRIER_FEATURE_PREFIX + "tls-material-at-link") not in coop_examples
           and (SESSION_CORE, "original-zenoh") in coop_examples
           and (SESSION_CORE, CARRIER_FEATURE_PREFIX + "scout-wildcard-ask")
           in features_turned_on("wz-zenoh", ["", "default"]))
    coop_core = workspace_dependencies("wz-capi-coop").get(SESSION_CORE)
    expect("a dependency whose entry spans lines is read: the cooperative engine's own on the "
           "session core, with what the entry turns on",
           coop_core is not None and coop_core[:3] == (SESSION_CORE, False, False)
           and "alloc" in coop_core[3])
    crates_dir = (ROOT / "crates").resolve()

    def entry(name: str, at: pathlib.Path | None, **over: object) -> dict:
        return {"name": name, "rename": None, "kind": None, "optional": False,
                "uses_default_features": True, "features": [], "target": None,
                "path": None if at is None else str(at), **over}

    expect("a package's build graph is its own and its targets' dependencies in the workspace, "
           "each by its key, and a key two tables hold is read over both",
           build_dependencies({"dependencies": [
               entry("a", crates_dir / "a", features=["x"]),
               entry("a", crates_dir / "a", target="cfg(unix)", optional=True,
                     uses_default_features=False, features=["y", "x"]),
               entry("b-package", crates_dir / "b-dir", rename="b", optional=True,
                     uses_default_features=False),
               entry("c", crates_dir / "c", kind="dev"),
               entry("d", crates_dir / "d", kind="build"),
               entry("registry", None),
               entry("e", ROOT / "vendor" / "e")]}, crates_dir)
           == {"a": ("a", False, True, ["x", "y"]), "b": ("b-dir", True, False, [])})
    try:
        workspace_dependencies("no-such-crate")
        unknown_crate_refused = False
    except KeyError:
        unknown_crate_refused = True
    expect("a directory that holds no package of the workspace has no dependencies to read",
           unknown_crate_refused)
    expect("the JSON5 reader keeps the first token of each member's value",
           json5_members('{ a: { b: 1 }, c: "x", d: [1] }')
           == {"a": "{", "a/b": "1", "c": '"x"', "d": "["})
    expect("an upstream key zenoh's configuration does not have is refused",
           limit_refused(upstream_text('zenoh = "transport/link/tx/leases"', lease_cite),
                         "its upstream key `transport/link/tx/leases` is no key of zenoh's configuration"))
    expect("an upstream key that is not a path of members is refused",
           limit_refused(upstream_text('zenoh = "transport.link.tx.lease"', lease_cite),
                         "it is the key of zenoh's configuration as a path of its members"))
    expect("an upstream key no citation shows is refused",
           limit_refused(upstream_text('zenoh = "transport/link/tx/lease"'),
                         "its upstream key `transport/link/tx/lease` is shown by no citation"))
    expect("a citation not in the anchored form is refused",
           limit_refused(upstream_text('zenoh = "transport/link/tx/lease"', 'cite = ["the lease of a link"]'),
                         "which is not one citation of upstream zenoh in the anchored form"))
    expect("a citation of zenoh-pico is refused: that side is the value switch's row",
           limit_refused(upstream_text('zenoh = "none"', 'reason = "None."', pico_cite),
                         "`upstream.cite` cites zenoh-pico"))
    expect("a pico side stated in the limit is refused",
           limit_refused(upstream_text('zenoh = "none"', 'reason = "None."', 'pico = "Z_TRANSPORT_LEASE"'),
                         "`upstream.pico` is not a key an upstream counterpart has"))
    expect("an upstream of none that gives no reason is refused",
           limit_refused(upstream_text('zenoh = "none"'), "its upstream is 'none' and it says no reason"))
    expect("a reason beside an upstream key is refused",
           limit_refused(upstream_text('zenoh = "transport/link/tx/lease"', 'reason = "Why."', lease_cite),
                         "only an upstream of 'none' states a reason"))
    expect("the JSON5 reader names each member of an object by its path, and none in an array or a comment",
           json5_member_paths('// a: 1\n{\n  a: { b: 1, "c": [ { d: 2 } ], },\n  /* e: 3 */ f: \'x\',\n}\n')
           == {"a", "a/b", "a/c", "f"})

    def json5_refused(text: str) -> bool:
        try:
            json5_member_paths(text)
        except ValueError:
            return True
        return False

    expect("a text that is not one JSON5 object is refused",
           all(json5_refused(t) for t in ("", "{ a: 1", "{ a 1 }", "{ a: 1 } {", "[1]", "{ a: / }")))
    expect("zenoh's example configuration has the keys the pico limits name",
           {"transport/link/tx/lease", "transport/link/tx/batch_size", "routing/interests/timeout"}
           <= upstream_config_paths())
    # What the generator makes of the kinds: Kconfig ranges, binding rows, the schema, snapshots.
    pdecl = decl_of(read_decl_toml(parameter))
    expect("a parameter's Kconfig states its range",
           "\trange 1 8\n\tdefault 4\n" in emit_kconfig_limits(pdecl))
    expect("a parameter's binding row states its range and no driver",
           "    kind: LimitKind::Parameter,\n    driven: None,\n    range: Some((1, 8)),\n"
           in emit_rust_limit_bindings(pdecl))
    bdecl = decl_of(read_decl_toml(SAMPLE))
    expect("a bound's binding row states its driver",
           "    kind: LimitKind::Bound,\n    driven: Some(Driven::Remote),\n    range: None,\n"
           in emit_rust_limit_bindings(bdecl))
    bound_schema = json.loads(emit_config_schema(bdecl))["properties"]["zext"]["properties"]["limits"]
    expect("a bound's schema takes a count of at least 1 or `unbounded`",
           bound_schema["properties"]["MAX_A"]["oneOf"]
           == [{"type": "integer", "minimum": 1}, {"const": "unbounded"}])
    param_schema = json.loads(emit_config_schema(pdecl))["properties"]["zext"]["properties"]["limits"]
    expect("a parameter's schema is an integer in its range",
           {k: param_schema["properties"]["MAX_A"][k] for k in ("type", "minimum", "maximum")}
           == {"type": "integer", "minimum": 1, "maximum": 8})
    cdecl = decl_of(read_decl_toml(limit_text(storage='"capacity"')))
    expect("a capacity alone is not in the schema and has no snapshot type",
           "MAX_A" not in json.loads(emit_config_schema(cdecl))["properties"]["zext"]["properties"]
           ["limits"]["properties"]
           and "pub struct MaxA;" not in emit_rust_limit_snapshots(cdecl))
    bsnap = emit_rust_limit_snapshots(bdecl)
    expect("a capacity alone is named in CAPACITY_LIMITS, and a limit a later stage decides is not",
           'const CAPACITY_LIMIT_IDS: [&str; 1] = ["MAX_A"];' in emit_rust_limit_snapshots(cdecl)
           and "pub static CAPACITY_LIMITS: PackedNames<1, { packed_len(&CAPACITY_LIMIT_IDS) }>"
           in emit_rust_limit_snapshots(cdecl)
           and "const CAPACITY_LIMIT_IDS: [&str; 0] = [];" in bsnap)

    # A constant of the build: a parameter both profiles fix at the build, read from no snapshot.
    def constant_text(**stated: str) -> str:
        text = parameter.replace('on_heap = "capacity"\n', "").replace('read = "snapshot"\n', "")
        fixed = {"storage": '"build-constant"', "binding_heap": '"build"',
                 "binding_fixed": '"build"', **stated}
        for key, value in fixed.items():
            text = re.sub(rf"(?m)^{key} = .*$", f"{key} = {value}", text)
        return text

    expect("a build constant of a parameter both profiles fix at the build validates",
           validate_decl(read_decl_toml(constant_text())) == [])
    expect("a build constant only one profile reads validates",
           validate_decl(read_decl_toml(constant_text(binding_heap='"none"'))) == [])
    expect("a build constant decided at the open is refused",
           limit_refused(constant_text(binding_heap='"open"'),
                         "a `build-constant` sizes nothing and only the build decides it; its "
                         "`binding_heap` is 'open'"))
    expect("a build constant decided while running is refused",
           limit_refused(constant_text(binding_fixed='"live"'), "its `binding_fixed` is 'live'"))
    expect("a build constant that states where it is read is refused",
           limit_refused(constant_text().replace('storage = "build-constant"\n',
                                                 'storage = "build-constant"\nread = "snapshot"\n'),
                         "a build-constant is read from the build only"))
    expect("a build constant of a bound is refused",
           limit_refused(constant_text().replace('kind = "parameter"\nrange = [1, 8]\n',
                                                 'kind = "bound"\ndriven = "remote"\n'),
                         "a `build-constant` is a number the code runs with, a parameter"))
    kdecl = decl_of(read_decl_toml(constant_text()))
    ksnap = emit_rust_limit_snapshots(kdecl)
    expect("a build constant is no limit a later stage decides: no snapshot type, no schema entry",
           open_limits(kdecl) == [] and "pub struct MaxA;" not in ksnap
           and "MAX_A" not in json.loads(emit_config_schema(kdecl))["properties"]["zext"]
           ["properties"]["limits"]["properties"])
    expect("a build constant is named in BUILD_CONSTANT_LIMITS and is no capacity, so no reading of "
           "what the build reserves counts it",
           'const BUILD_CONSTANT_LIMIT_IDS: [&str; 1] = ["MAX_A"];' in ksnap
           and "pub static BUILD_CONSTANT_LIMITS: PackedNames<1, { packed_len(&BUILD_CONSTANT_LIMIT_IDS) }>"
           in ksnap
           and "const CAPACITY_LIMIT_IDS: [&str; 0] = [];" in ksnap
           and "const BUILD_CONSTANT_LIMIT_IDS: [&str; 0] = [];" in emit_rust_limit_snapshots(cdecl))
    expect("a build constant's binding row names its storage",
           "    storage: Storage::BuildConstant,\n" in emit_rust_limit_bindings(kdecl))
    expect("a crate below the session core may read a build constant",
           not any("below the session core" in p
                   for p in validate_limit_crates({"limit": [dict(kdecl["limits"][0],
                                                                  crate="wz-quic")]})))
    podecl = decl_of(read_decl_toml(
        limit_text(storage='"capacity"', scope='"runtime"')
        .replace('kind = "bound"\n', 'kind = "bound"\nprocess_open_count = true\n', 1)))
    posnap = emit_rust_limit_snapshots(podecl)
    expect("a capacity the first open counts is named in PROCESS_OPEN_COUNTS and stays a capacity",
           'pub static PROCESS_OPEN_COUNTS: [&str; 1] = ["MAX_A"];' in posnap
           and 'const CAPACITY_LIMIT_IDS: [&str; 1] = ["MAX_A"];' in posnap
           and "pub static PROCESS_OPEN_COUNTS: [&str; 0] = [];"
           in emit_rust_limit_snapshots(cdecl))
    expect("a limit read from the snapshot says so in its LimitSpec, and one read from the build",
           "    const READ_FROM_SNAPSHOT: bool = true;\n" in bsnap
           and "    const READ_FROM_SNAPSHOT: bool = false;\n"
           in emit_rust_limit_snapshots(decl_of(read_decl_toml(limit_text(read='"build"')))))
    expect("an advisory bound is sized only on the fixed profile and unbounded on the heap",
           "const CAPACITY: Option<usize> = fixed_capacity(caps::MAX_A);" in bsnap
           and "const DEFAULT: Quota = Quota::of_build(Self::CAPACITY, Quota::UNBOUNDED);" in bsnap)
    expect("a session-scope limit is held by SessionLimits and in its table",
           "    pub const fn max_a_held(&self) -> MaxAHeld {\n        self.limit()\n    }\n" in bsnap
           and "pub const SESSION_LIMIT_COUNT: usize = 1;" in bsnap
           and "pub const RUNTIME_LIMIT_COUNT: usize = 0;" in bsnap)
    rsnap = emit_rust_limit_snapshots(decl_of(read_decl_toml(limit_text(scope='"runtime"'))))
    expect("a runtime-scope limit is a field of RuntimeLimits",
           "pub const RUNTIME_LIMIT_COUNT: usize = 1;" in rsnap)
    expect("each snapshot's ids are a constant in the order of its table, the rows' text joined from",
           'pub const SESSION_LIMIT_IDS: [&str; SESSION_LIMIT_COUNT] = ["MAX_A"];\n' in bsnap
           and "pub const RUNTIME_LIMIT_IDS: [&str; RUNTIME_LIMIT_COUNT] = [];\n" in bsnap
           and 'pub const RUNTIME_LIMIT_IDS: [&str; RUNTIME_LIMIT_COUNT] = ["MAX_A"];\n' in rsnap
           and "pub static SESSION_LIMIT_IDS" not in bsnap)
    expect("a limit's entry reaches its word by the index its LimitField states, not by a function",
           "unsafe impl LimitField<SessionLimits> for MaxA {\n    const WORD: usize = 0;\n}\n" in bsnap
           and "unsafe impl LimitField<RuntimeLimits> for MaxA {\n    const WORD: usize = 0;\n}\n"
           in rsnap
           and "fn select_in(" not in bsnap and "fn held_in(" not in bsnap)
    # A snapshot is one array of words, so its derived comparison is one comparison of the array
    # (a slice compare), not one per limit; its Debug names the limits from its table instead.
    expect("a snapshot keeps its values in one array of words and compares them as one slice",
           "#[derive(Clone, Copy, PartialEq, Eq)]\n#[non_exhaustive]\n#[repr(transparent)]\n"
           "pub struct SessionLimits {\n    words: [usize; SESSION_LIMIT_WORDS],\n}\n" in bsnap
           and "const SESSION_LIMIT_WORDS: usize = word_after::<MaxA, SessionLimits>();\n" in bsnap
           and "const RUNTIME_LIMIT_WORDS: usize = 0;\n" in bsnap
           and "pub struct RuntimeLimits {\n    words: [usize; RUNTIME_LIMIT_WORDS],\n}\n" in bsnap
           and "MaxAHeld,\n" not in bsnap and "offset_of!" not in bsnap
           and "        LimitEntry::fmt_snapshot(&SESSION_LIMITS, \"SessionLimits\", self, f)\n" in bsnap
           and "        limits.keep(&MaxAHeld::build_default());\n" in bsnap
           and "        self.keep(&MaxAHeld::select(value)?);\n" in bsnap)
    csnap = emit_rust_limit_snapshots(decl_of(read_decl_toml(
        SAMPLE.replace('on_heap = "advisory"', 'on_heap = "capacity"'))))
    expect("a bound the heap sizes too has its capacity in every build",
           "const CAPACITY: Option<usize> = Some(caps::MAX_A);" in csnap
           and "const DEFAULT: Quota = Quota::at_most(caps::MAX_A);" in csnap)
    zsnap = emit_rust_limit_snapshots(decl_of(read_decl_toml(quota_bound.replace(
        "default = 4\n", "default = 0\nzero_unbounded = true\n"))))
    expect("a bound that sizes nothing has no capacity and reads 0 as no bound",
           "const CAPACITY: Option<usize> = None;" in zsnap
           and "const DEFAULT: Quota = Quota::from_build(caps::MAX_A, true);" in zsnap)
    psnap = emit_rust_limit_snapshots(pdecl)
    expect("a parameter is held as a usize inside its range",
           "    type Value = usize;" in psnap
           and "LimitDomain::of_parameter(1, 8, Self::CAPACITY, Self::DEFAULT, DEFAULTS_ONLY)"
           in psnap)
    lent_parameter = (parameter.replace('on_heap = "capacity"', 'on_heap = "quota"')
                      .replace('binding_fixed = "build"', 'binding_fixed = "open"'))
    expect("a parameter lent at the open validates",
           validate_decl(read_decl_toml(lent_parameter)) == [])
    lsnap = emit_rust_limit_snapshots(decl_of(read_decl_toml(lent_parameter)))
    expect("a parameter lent at the open is sized where the build lends from an arena, and only it",
           "const CAPACITY: Option<usize> = lent_capacity(caps::MAX_A);" in lsnap
           and "const fn lent_capacity(value: usize) -> Option<usize> {" in lsnap
           and "lent_capacity" not in psnap and "lent_capacity" not in bsnap)
    counted_open = decl_of(read_decl_toml(
        limit_text(binding_fixed='"open"')
        .replace('kind = "bound"\n', 'kind = "bound"\nopen_count = true\n', 1)))
    expect("a bound an open counts is sized where the build lends from an arena, as a lent parameter",
           "const CAPACITY: Option<usize> = lent_capacity(caps::MAX_A);"
           in emit_rust_limit_snapshots(counted_open)
           and "const CAPACITY: Option<usize> = fixed_capacity(caps::MAX_A);"
           in emit_rust_limit_snapshots(decl_of(read_decl_toml(limit_text(binding_fixed='"open"')))))
    shipped = load_decl()
    ranges = {lim["kconfig"]: lim["range"] for lim in shipped["limits"] if lim["kind"] == "parameter"}
    outside = [(v["case"], k, x) for v in statement_vectors(shipped) for k, x in v["env"].items()
               if k in ranges and not ranges[k][0] <= int(x) <= ranges[k][1]]
    expect("every statement vector states a parameter inside its range, as a build can", outside == [])
    shipped_words = re.findall(r"unsafe impl LimitField<SessionLimits> for (\w+) \{\n    const WORD: usize =\s*"
                               r"([^;]+);", emit_rust_limit_snapshots(shipped))
    expect("each limit's word follows the words of the limit before it, the first at the start",
           len(shipped_words) > 1 and shipped_words[0][1] == "0"
           and all(word == f"word_after::<{before}, SessionLimits>()"
                   for (before, _), (_, word) in zip(shipped_words, shipped_words[1:])))
    expect("every limit's domain is evaluated in every build, read or not",
           "}\n\nconst _: LimitDomain = MaxA::DOMAIN;\n" in psnap
           and "}\n\nconst _: LimitDomain = MaxA::DOMAIN;\n" in bsnap)

    # A limit only the machines of one capability read (`read_by`).
    read_by = SAMPLE.replace('read = "snapshot"\n', 'read = "snapshot"\nread_by = "a"\n')
    expect("a limit read from the snapshot by a declared capability's machines validates",
           validate_decl(read_decl_toml(read_by)) == [])
    expect("a limit read by a capability the declaration does not have is refused",
           limit_refused(read_by.replace('read_by = "a"', 'read_by = "zz"'),
                         "limit `MAX_A`: `read_by` is 'zz', which names no declared capability"))
    expect("a limit read from the build that names a capability reading it is refused",
           limit_refused(read_by.replace('read = "snapshot"', 'read = "build"'),
                         "limit `MAX_A`: only a limit read from the snapshot names the capability"))
    expect("a capacity alone that names a capability reading it is refused",
           limit_refused(limit_text(storage='"capacity"').replace('wire = "none"\n',
                                                                  'wire = "none"\nread_by = "a"\n'),
                         "limit `MAX_A`: only a limit read from the snapshot names the capability"))
    by_decl = decl_of(read_decl_toml(read_by))
    by_snap = emit_rust_limit_snapshots(by_decl)
    expect("a limit read by a capability's machines is read from the snapshot in a build of the "
           "limits' crate with that capability's feature, and in no other",
           '    const READ_FROM_SNAPSHOT: bool = cfg!(feature = "a");\n' in by_snap
           and "    const READ_FROM_SNAPSHOT: bool = true;\n" not in by_snap)
    expect("a capability a limit is read by is a feature of the limits' crate, and one the crate "
           "lacks is a finding naming the limit, the capability and the crate",
           check_limit_reader_features(by_decl, {"a": [], "default": ["a"]}) == []
           and check_limit_reader_features(by_decl, {"b": []})
           == [f"limit `MAX_A`: it is read by `a`, which is no feature of "
               f"{LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)}, so no build would read the limit"]
           and check_limit_reader_features(bdecl, {}) == [])
    # A limit only the code of a cargo feature reads, which no capability turns on.
    by_feature = SAMPLE.replace('read = "snapshot"\n', 'read = "snapshot"\nread_by_feature = "codec"\n')
    expect("a limit read from the snapshot by a feature no capability is validates",
           validate_decl(read_decl_toml(by_feature)) == [])
    expect("a limit that names its readers both by capability and by feature is refused",
           limit_refused(by_feature.replace('read_by_feature', 'read_by = "a"\nread_by_feature'),
                         "limit `MAX_A`: it names its readers once"))
    expect("a feature a limit is read by that is a declared capability is refused, so its Kconfig "
           "symbol refuses it too",
           limit_refused(by_feature.replace('"codec"', '"a"'),
                         "limit `MAX_A`: `read_by_feature` is 'a', a declared capability"))
    expect("a limit read from the build that names a feature reading it is refused",
           limit_refused(by_feature.replace('read = "snapshot"', 'read = "build"'),
                         "limit `MAX_A`: only a limit read from the snapshot names the capability"))
    feature_decl = decl_of(read_decl_toml(by_feature))
    feature_snap = emit_rust_limit_snapshots(feature_decl)
    expect("a limit read by a feature's code is read from the snapshot in a build of the limits' "
           "crate with that feature, its value off the default refused without it, and its Kconfig "
           "symbol depends on nothing",
           '    const READ_FROM_SNAPSHOT: bool = cfg!(feature = "codec");\n' in feature_snap
           and '#[cfg(not(feature = "codec"))]' in emit_rust_limits(feature_decl)
           and limit_reader_symbol(feature_decl, feature_decl["limits"][0]) is None)
    expect("a feature a limit is read by that the limits' crate lacks is a finding naming it",
           check_limit_reader_features(feature_decl, {"codec": []}) == []
           and check_limit_reader_features(feature_decl, {})
           == [f"limit `MAX_A`: it is read by `codec`, which is no feature of "
               f"{LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)}, so no build would read the limit"])
    carrier_crate = LIMIT_SNAPSHOTS_MANIFEST.relative_to(ROOT)
    expect("a capability a policy turns on has its carrier feature in the session core, and each "
           "ABI crate that has the capability forwards it",
           check_policy_carriers(cpdecl, {"carries-a": []}, {"pico": {"a": ["wz-session-core/carries-a"]}}) == []
           and check_policy_carriers(cpdecl, {"carries-a": []}, {"c": {}}) == []
           and check_policy_carriers(cpdecl, {}, {})
           == [f"policy `eager-flush`: it turns on what `a` carries, and `carries-a` is no feature "
               f"of {carrier_crate}"]
           and check_policy_carriers(cpdecl, {"carries-a": []}, {"pico": {"a": []}})
           == ["pico: `a` does not forward wz-session-core/carries-a, so policy `eager-flush` could "
               "not be turned on"]
           and check_policy_carriers(pdecl, {}, {"pico": {"a": []}}) == [])
    expect("the feature of a capability's name of an engine crate forwards the capability's carrier "
           "feature, and an engine without such a feature is held to nothing",
           check_policy_carriers(cpdecl, {"carries-a": []}, {},
                                 {"coop": {"a": ["wz-session-core/carries-a"]}}) == []
           and check_policy_carriers(cpdecl, {"carries-a": []}, {}, {"coop": {"b": []}}) == []
           and check_policy_carriers(cpdecl, {"carries-a": []}, {}, {"coop": {"a": []}})
           == ["coop engine: `a` carries the capability's code and does not forward "
               "wz-session-core/carries-a, so no build of the engine alone turns policy "
               "`eager-flush` on and its tests of that value select nothing"])
    odecl = {**cpdecl, "policies": [{**p, "default": "off",
                                      ORIGINAL_DEFAULT_KEY: {"zenoh-pico": "off",
                                                             ORIGINAL_OF_ABI["core"]: "on"}}
                                     if p.get("capability") == "a" else p for p in cpdecl["policies"]]}
    expect("a core capability that names the capability alone forwards its carrier where the core's "
           "original runs the policy at a value other than its default that runs the capability's "
           "code, and is held to nothing where the original runs the first value, which runs none",
           check_policy_carriers(cpdecl, {"carries-a": []}, {}, {}, {"core": {"a": []}}) == []
           and check_policy_carriers(odecl, {"carries-a": []}, {}, {},
                                     {"core": {"a": ["wz-session-core/carries-a"]}}) == []
           and check_policy_carriers(odecl, {"carries-a": []}, {}, {}, {"core": {"b": []}}) == []
           and check_policy_carriers(odecl, {"carries-a": []}, {}, {}, {"core": {"a": []}})
           == [f"core: `a` does not forward wz-session-core/carries-a, and {ORIGINAL_OF_ABI['core']} "
               f"runs policy `eager-flush` at on, so a build of {ORIGINAL_OF_ABI['core']}'s preset "
               "states a value its build refuses"])
    expect("a procedural macro whose dependencies reach the session core is found with its path, "
           "one that reaches only the matcher is not, and the workspace's own host compilations "
           "hold no session core",
           host_reach_findings({"macros": {"keyexpr"}, "keyexpr": {SESSION_CORE}, SESSION_CORE: set()},
                               {"macros": "a procedural macro"})
           == [f"macros is compiled for the host (a procedural macro) and reaches {SESSION_CORE} "
               f"(macros -> keyexpr -> {SESSION_CORE}), which reads an image's configuration from "
               "the build's environment without the image's capabilities there"]
           and host_reach_findings({"macros": {"keyexpr"}, "keyexpr": {"matcher"}, "matcher": set()},
                                   {"macros": "a procedural macro"}) == []
           and host_reach_findings(*host_graph()) == [])
    expect("the cooperative runtime's link tests link the session core without the TLS code, so "
           "their build is told nothing of the TLS policies a library's configuration states",
           "tls-empty-roots-refused" not in linked_session_core("wz-runtime-coop", ["app-link"]))
    expect("the capabilities that forward policy selection are the ones the Kconfig reads as the "
           "stage after the build",
           check_policy_carriers(pdecl, {}, {"pico": {"a": [f"wz-session-core/{POLICY_SELECTION_FEATURE}"]}})
           == [f"pico: the capabilities that forward wz-session-core/{POLICY_SELECTION_FEATURE} are "
               f"['a'], and the Kconfig reads [] as the stage after the build "
               f"({POLICY_RUN_TIME_SELECTION})"]
           and check_policy_carriers(
               shipped, {carrier_feature(p): [] for p in shipped["policies"] if "capability" in p},
               {"pico": {"config-policy": [f"wz-session-core/{POLICY_SELECTION_FEATURE}"],
                         "config-document": ["config-policy"]}}) == [])
    expect("the count of a run of expiries is read where the session core counts the run",
           '    const READ_FROM_SNAPSHOT: bool = cfg!(feature = "tx-expiry-run");\n'
           in emit_rust_limit_snapshots(shipped))
    expect("a limit read by a capability's machines depends on that capability's symbol in the "
           "Kconfig, so a configuration without it has no value of the limit to state, and a limit "
           "every build reads depends on nothing",
           'config WZ_LIMIT_MAX_A\n\tint "MAX_A"\n\tdepends on WZ_CAP_A\n\tdefault 4\n'
           in emit_kconfig_limits(by_decl)
           and "depends on" not in emit_kconfig_limits(bdecl))
    expect("a build of the limits' crate without the capability a limit is read by does not compile "
           "a value of the limit off its default, and a limit every build reads asserts nothing",
           'pub(super) const MAX_A: usize = limit(option_env!("WZ_LIMIT_MAX_A"), 4);\n'
           "// Read by a alone: a build without it states no value but the default.\n"
           '#[cfg(not(feature = "a"))]\n'
           "const _: () = assert!(\n"
           "    MAX_A == 4,\n"
           '    "MAX_A is stated for a build without a, which reads it nowhere"\n'
           ");\n" in emit_rust_limits(by_decl)
           and "assert!" not in emit_rust_limits(bdecl))
    expect("the count of a run of expiries has a value to state only where the run is counted",
           'config WZ_LIMIT_TX_EXPIRY_CLOSE_AFTER\n\tint "TX_EXPIRY_CLOSE_AFTER"\n'
           "\tdepends on WZ_CAP_TX_EXPIRY_RUN\n" in emit_kconfig_limits(shipped)
           and '#[cfg(not(feature = "tx-expiry-run"))]\nconst _: () = assert!(\n'
           "    TX_EXPIRY_CLOSE_AFTER == 0,\n" in emit_rust_limits(shipped))

    class Symbol:
        """The one attribute of a kconfiglib symbol a limit's resolution reads."""

        def __init__(self, text: str) -> None:
            self.str_value = text

    class Resolved:
        """A resolved tree of the one symbol of `MAX_A`."""

        def __init__(self, text: str) -> None:
            self.syms = {"WZ_LIMIT_MAX_A": Symbol(text)}

    by_limit = by_decl["limits"][0]
    expect("a limit whose symbol a configuration gives no value is its default and states nothing "
           "to the build's environment, and one the configuration sets states its value",
           resolved_limit(Resolved(""), by_limit) == 4
           and resolved_limit_env(by_decl, Resolved("")) == []
           and resolved_limit(Resolved("6"), by_limit) == 6
           and resolved_limit_env(by_decl, Resolved("6")) == ["WZ_LIMIT_MAX_A=6"])

    def caps_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(SAMPLE.replace(old, new))))

    expect("a capability that states no default for an original its ABIs reach is refused",
           caps_refused('upstream_on = ["zenoh-pico"]\n', "", "judged against ['zenoh-pico']"))
    expect("a capability stating an original its ABIs do not reach is refused",
           caps_refused('upstream_on = ["zenoh-pico"]', 'upstream_on = ["zenoh-pico", "zenoh-c"]',
                        "judged against"))
    # The bit a capability has in a snapshot's features word.
    expect("an observation_bit past the 64 bits of the word is refused",
           caps_refused('os_needs = ["sockets-udp"]\n', 'os_needs = ["sockets-udp"]\nobservation_bit = 64\n',
                        "not a bit of a 64-bit word"))
    expect("an observation_bit that is not a number is refused",
           caps_refused('os_needs = ["sockets-udp"]\n', 'os_needs = ["sockets-udp"]\nobservation_bit = "zero"\n',
                        "not a bit of a 64-bit word"))
    # A default one ABI overrides.
    expect("default_off_abis naming an ABI the capability is not exported by is refused",
           caps_refused('os_needs = ["sockets-udp"]\n',
                        'os_needs = ["sockets-udp"]\ndefault_off_abis = ["c"]\n',
                        "not an ABI the capability is exported by"))
    expect("default_off_abis turns the default off for the ABI it names and no other",
           not default_on({"default_off_abis": ["pico"]}, "pico")
           and default_on({"default_off_abis": ["pico"]}, "c")
           and default_on({}, "pico") and not default_on({"default": "off"}, "c"))
    long_words = [f"value-number-{n}-of-a-long-policy" for n in range(4)]
    expect("a policy's choices wider than rustfmt's array width go one a line, as rustfmt lays "
           "them, in the policy impl and in the conformance rows",
           rust_static_array("const CHOICES: [&str; 4] =", [rust_word(w) for w in long_words],
                             "    ")[0] == "    const CHOICES: [&str; 4] = ["
           and rust_tuple_rows([[rust_word("p"), rust_word("WZ_POLICY_P"),
                                 rust_word_list(long_words)]])[3] == "        &["
           and rust_static_array("const ALL: [Self; 2] =", ["Self::A", "Self::B"], "    ")
           == ["    const ALL: [Self; 2] = [Self::A, Self::B];"])
    expect("an array within rustfmt's array width that the line has no room for goes to a line of "
           "its own, as rustfmt lays it",
           rust_static_array("pub const DECLARED_PROFILES: [Profile; 3] =",
                             ["PROFILE_STANDARD", "PROFILE_FIXED_KEYS", "PROFILE_EXTENDED"])
           == ["pub const DECLARED_PROFILES: [Profile; 3] =",
               "    [PROFILE_STANDARD, PROFILE_FIXED_KEYS, PROFILE_EXTENDED];"])
    feature_bits = emit_rust_feature_bits(load_decl())
    expect("the features word is the capabilities' observation_bits, in bit order",
           "CLOCK_SOURCE: u64 = 1 << 0;" in feature_bits and "RESOURCE_SNAPSHOT: u64 = 1 << 3;" in feature_bits
           and feature_bits.index("(CLOCK_SOURCE,") < feature_bits.index("(EVENT_RING,")
           < feature_bits.index("(SUPERVISION,") < feature_bits.index("(RESOURCE_SNAPSHOT,"))
    expect("a crate's features word is read from the declaration, one cfg! for each capability, and "
           "the lint for an undeclared feature is allowed at each",
           all(f'cfg!(feature = "{cid}")' in feature_bits for cid in
               ("clock-source", "event-ring", "supervision", "resource-snapshot"))
           and feature_bits.count("#[allow(unexpected_cfgs)]") == 4
           and "macro_rules! built_feature_bits" in feature_bits)
    # The operating-system facilities and the platforms (docs/target-build-contract.md T3, T9).
    expect("a capability that was never assessed for facilities is refused",
           caps_refused('os_needs = ["sockets-udp"]\n', "", "has no os_needs"))
    expect("a facility outside the vocabulary is refused",
           caps_refused('os_needs = ["sockets-udp"]', 'os_needs = ["sockets-udpp"]', "not a facility"))
    expect("a facility named twice is refused",
           caps_refused('os_needs = ["sockets-udp"]', 'os_needs = ["sockets-udp", "sockets-udp"]', "twice"))
    expect("a facility the base already asks for is refused in a capability",
           caps_refused('os_needs = ["sockets-udp"]', 'os_needs = ["threads"]', "in the [os] base already"))
    expect("an assessed capability that asks for nothing validates",
           validate_decl(read_decl_toml(SAMPLE.replace('os_needs = ["sockets-udp"]', "os_needs = []"))) == [])
    expect("an empty [os] base is refused", caps_refused('base = ["threads", "sockets-tcp", "entropy"]',
                                                        "base = []", "`base` is empty"))
    expect("an [os] with no `always` is refused",
           caps_refused('always = ["threads", "entropy"]\n', "", "has no `always`"))
    expect("an `always` facility outside the base is refused",
           caps_refused('always = ["threads", "entropy"]', 'always = ["threads", "wall-clock"]',
                        "`always` names `wall-clock`, which is not in `base`"))
    expect("an `always` facility outside the vocabulary is refused",
           caps_refused('always = ["threads", "entropy"]', 'always = ["threadz"]', "not a facility"))
    expect("every facility of the vocabulary says what it means, in one line",
           all(isinstance(m, str) and m and "\n" not in m for m in OS_FACILITIES.values()))
    words = ", ".join(f'"{f}"' for f in OS_FACILITIES)
    rust = (f"pub const FACILITIES: [&str; {len(OS_FACILITIES)}] = [{words}];\n"
            'const ENGINE: [&str; 2] = ["threads", "entropy"];\n')
    sample_decl = {"os_always": ["threads", "entropy"]}
    expect("the Rust derivation's vocabulary and engine that match the declaration are clean",
           check_open_facilities_rs(sample_decl, rust) == [])
    expect("a Rust vocabulary missing a word is a finding",
           any("FACILITIES is" in f for f in check_open_facilities_rs(
               sample_decl, rust.replace(', "name-resolution"', "").replace(
                   f"[&str; {len(OS_FACILITIES)}]", f"[&str; {len(OS_FACILITIES) - 1}]", 1))))
    expect("a Rust engine that is not [os] always is a finding",
           any("ENGINE is" in f for f in check_open_facilities_rs({"os_always": ["threads"]}, rust)))
    expect("every import a facility is proved by names a facility of the vocabulary",
           set(FACILITY_IMPORTS.values()) <= set(OS_FACILITIES)
           and not set(FACILITY_IMPORTS) & set(UNNAMED_IMPORTS))
    expect("an import refutes a bound that lacks its facility, and not one that has it",
           import_findings(["getaddrinfo", "socket"], ["threads"])
           == ["it imports getaddrinfo, so it may ask for name-resolution, which its bound lacks"]
           and import_findings(["getaddrinfo", "socket"], ["name-resolution"]) == [])
    expect("an import no facility names is refuted whatever the bound, even an unknown one",
           import_findings(["fork"], None)
           == ["it imports fork, a request no facility of the vocabulary names (starting a process)"])
    expect("a platform needs every required key",
           caps_refused('lane = "none"\n', "", "has no `lane`"))
    expect("a platform with an unknown key is refused",
           caps_refused('lane = "none"\n', 'lane = "none"\nextra = "x"\n', "unknown key `extra`"))
    expect("a platform with a libc outside the list is refused",
           caps_refused('libc = "glibc"', 'libc = "musl"', "not one of glibc"))
    expect("a platform with an unknown lane is refused",
           caps_refused('lane = "none"', 'lane = "green"', "lane is `green`"))
    expect("an sdk kind outside the list is refused",
           caps_refused('support = "built"', 'support = "built"\nsdk_kind = "gcc"', "sdk_kind is `gcc`"))
    expect("an sdk kind of the list validates",
           validate_decl(read_decl_toml(SAMPLE.replace('support = "built"', 'support = "built"\nsdk_kind = "android-ndk"'))) == [])
    expect("the host's multilib compiler validates as an sdk kind",
           validate_decl(read_decl_toml(SAMPLE.replace('support = "built"', 'support = "built"\nsdk_kind = "gcc-multilib"'))) == [])
    expect("a glibc floor stated as a release validates",
           validate_decl(read_decl_toml(SAMPLE.replace('support = "built"', 'support = "built"\nlibc_floor = "2.35"'))) == [])
    expect("a glibc floor that is not a release is refused",
           caps_refused('support = "built"', 'support = "built"\nlibc_floor = "2.35.1"', "is not a glibc release")
           and caps_refused('support = "built"', 'support = "built"\nlibc_floor = 2', "is not a glibc release"))
    expect("a floor on a C library that states none is refused",
           any("states no floor" in f for f in validate_decl(read_decl_toml(SAMPLE.replace(
               'libc = "glibc"', 'libc = "msvc"').replace('support = "built"', 'support = "built"\nlibc_floor = "14"'))))
           and caps_refused('support = "built"', 'support = "built"\nlibc_floor = "30"', "is not a glibc release"))
    assumed = 'system_assumed = ["libc.so.6"]\nloader = "/lib/ld-x.so.1"'
    yocto = f'support = "built"\nsdk_kind = "yocto"\n{assumed}'
    expect("a platform that assumes libraries states its loader, and one that states a loader assumes libraries",
           caps_refused('support = "built"', 'support = "built"\nsystem_assumed = ["libc.so.6"]', "stated together")
           and caps_refused('support = "built"', 'support = "built"\nloader = "/lib/ld-x.so.1"', "stated together"))
    for loader in ('"ld-x.so.1"', '"/lib/../ld-x.so.1"', '"/lib/"', "1"):
        expect(f"a loader that is not the absolute path of a file is refused ({loader})",
               caps_refused('support = "built"', yocto.replace('"/lib/ld-x.so.1"', loader), "is not the absolute path"))
    expect("a library bundled from a named SDK validates",
           validate_decl(read_decl_toml(SAMPLE.replace(
               'support = "built"', yocto + '\nbundle_from_sdk = ["libstdc++.so.6"]'))) == [])
    expect("a library both assumed and bundled is refused",
           caps_refused('support = "built"', yocto + '\nbundle_from_sdk = ["libc.so.6"]',
                        "both assumed on the device and bundled"))
    expect("a bundle with no SDK to take it from is refused",
           caps_refused('support = "built"', f'support = "built"\n{assumed}\n'
                        'bundle_from_sdk = ["libstdc++.so.6"]', "names no sdk_kind"))
    expect("a bundle on a platform that assumes nothing is refused",
           caps_refused('support = "built"', 'support = "built"\nsdk_kind = "yocto"\n'
                        'bundle_from_sdk = ["libstdc++.so.6"]', "system_assumed is not"))
    expect("a bundled name that is not a SONAME is refused",
           caps_refused('support = "built"', yocto + '\nbundle_from_sdk = ["c++"]', "not a full SONAME"))
    expect("an empty bundle list is refused",
           caps_refused('support = "built"', yocto + '\nbundle_from_sdk = []', "not a non-empty list"))
    expect("a platform that states no support is refused",
           caps_refused('support = "built"\n', "", "has no `support`"))
    expect("a platform with an unknown support word is refused",
           caps_refused('support = "built"', 'support = "maybe"', "support is `maybe`"))
    expect("a lane that is green on a platform that is not verified is refused",
           caps_refused('lane = "none"', 'lane = "build"', "disagree"))
    expect("a platform called verified with no green lane is refused",
           caps_refused('support = "built"', 'support = "verified"', "disagree"))
    expect("a verified platform with a green lane validates",
           validate_decl(read_decl_toml(SAMPLE.replace('lane = "none"', 'lane = "build"').replace(
               'support = "built"', 'support = "verified"'))) == [])
    expect("untried and blocked are platforms with no green lane and validate",
           all(validate_decl(read_decl_toml(SAMPLE.replace('support = "built"', f'support = "{w}"'))) == []
               for w in ("untried", "blocked")))
    expect("a platform with an unknown std kind is refused",
           caps_refused('std = "prebuilt"', 'std = "nightly"', "std is `nightly`"))
    expect("a network stack on a platform that is not QNX is refused",
           caps_refused('lane = "none"\n', 'lane = "none"\nnetwork_stack = "io-sock"\n',
                        "only a QNX platform has a network stack"))
    qnx = SAMPLE.replace('id = "linux-x"', 'id = "qnx-x"').replace(
        'triple = "x86_64-unknown-linux-gnu"', 'triple = "aarch64-unknown-nto-qnx710"').replace(
        'os = "linux"', 'os = "nto"').replace('libc = "glibc"', 'libc = "nto"').replace(
        'std = "prebuilt"', 'std = "build-std"')
    expect("a QNX platform without a network stack is refused",
           any("names its network stack" in p for p in validate_decl(read_decl_toml(qnx))))
    expect("a QNX platform with a network stack validates",
           validate_decl(read_decl_toml(qnx.replace('lane = "none"\n', 'lane = "none"\nnetwork_stack = "io-pkt"\n'))) == [])
    expect("a platform that states what it provides must provide the base",
           caps_refused('"threads", "sockets-tcp", "sockets-udp", "entropy"]',
                        '"sockets-tcp", "sockets-udp", "entropy"]', "does not provide `threads`"))
    expect("a platform providing a facility outside the vocabulary is refused",
           caps_refused('"sockets-udp", "entropy"]', '"sockets-udp", "entropy", "gpu"]', "not a facility"))
    twice = SAMPLE + SAMPLE[SAMPLE.index("[[platform]]"):]
    expect("a platform declared twice is refused", any("declared twice" in p for p in validate_decl(read_decl_toml(twice))))
    expect("two platforms with one triple are refused",
           any("same triple" in p for p in validate_decl(read_decl_toml(
               SAMPLE + SAMPLE[SAMPLE.index("[[platform]]"):].replace('id = "linux-x"', 'id = "linux-y"')))))
    expect("a platform with no platform at all is refused",
           any("no `platform`" in p for p in validate_decl(read_decl_toml(SAMPLE[: SAMPLE.index("[[platform]]")]
                                                                           + SAMPLE[SAMPLE.index("[[limit]]"):]))))
    pdecl = decl_of(read_decl_toml(SAMPLE))
    asks = os_needs_of(pdecl, {"a"})
    expect("a build asks for the base and what its capabilities ask",
           asks == {"threads": ["base"], "sockets-tcp": ["base"], "entropy": ["base"], "sockets-udp": ["a"]})
    expect("a platform that provides what the build asks leaves no gap",
           platform_gaps(pdecl, "linux-x", {"a"}) == {})
    lacking = decl_of(read_decl_toml(SAMPLE.replace('"threads", "sockets-tcp", "sockets-udp", "entropy"]',
                                                    '"threads", "sockets-tcp", "entropy"]')))
    expect("a platform lacking a facility a capability asks for names the capability",
           platform_gaps(lacking, "linux-x", {"a"}) == {"sockets-udp": ["a"]})
    expect("the same platform has no gap for a build that does not turn that capability on",
           platform_gaps(lacking, "linux-x", set()) == {})
    unassessed = decl_of(read_decl_toml(SAMPLE.replace(
        'os_provides = ["threads", "sockets-tcp", "sockets-udp", "entropy"]\n', "")))
    expect("a platform with no os_provides is unassessed, not empty",
           platform_gaps(unassessed, "linux-x", {"a"}) is None)
    try:
        platform_gaps(pdecl, "nowhere", set())
    except KeyError:
        pass
    else:
        expect("a platform nobody declared raised nothing", False)
    expect("the toolchain variables follow the triple",
           toolchain_env({"triple": "aarch64-linux-android"})
           == ["CC_aarch64_linux_android", "AR_aarch64_linux_android",
               "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"])
    expect("a platform's own SDK variables come after them",
           toolchain_env({"triple": "aarch64-unknown-nto-qnx710_iosock",
                          "toolchain_env_extra": ["QNX_HOST", "QNX_TARGET"]})[3:] == ["QNX_HOST", "QNX_TARGET"]
           and toolchain_env({"triple": "aarch64-unknown-nto-qnx710_iosock"})[0]
           == "CC_aarch64_unknown_nto_qnx710_iosock")
    expect("the compiler's (os, env) pairs give the libc kinds",
           [libc_of("android", ""), libc_of("linux", "gnu"), libc_of("nto", "nto71"), libc_of("linux", "musl")]
           == ["bionic", "glibc", "nto", None])
    row = {"id": "p", "triple": "t-1", "os": "linux", "libc": "glibc"}
    fake = {"t-1": {"target_os": "linux", "target_env": "gnu"}}
    expect("a row the compiler agrees with has no finding",
           platform_rustc_findings([row], {"t-1"}, lambda t: fake[t]) == [])
    expect("a triple the compiler does not know is a finding",
           any("has no target" in f for f in platform_rustc_findings([row], set(), lambda t: fake[t])))
    expect("an os the compiler disagrees with is a finding",
           any("target_os" in f for f in platform_rustc_findings(
               [{**row, "os": "android"}], {"t-1"}, lambda t: fake[t])))
    expect("a libc the compiler disagrees with is a finding",
           any("libc is `bionic`" in f for f in platform_rustc_findings(
               [{**row, "libc": "bionic"}], {"t-1"}, lambda t: fake[t])))
    expect("a pair nobody classified is a finding, not a pass",
           any("does not classify" in f for f in platform_rustc_findings(
               [row], {"t-1"}, lambda t: {"target_os": "linux", "target_env": "musl"})))
    # The assessed runtime features (docs/target-build-contract.md T9).
    expect("a runtime feature of a package nobody assesses is refused",
           caps_refused('package = "wz-runtime-tokio"\nfeature = "f1"', 'package = "tokio"\nfeature = "f1"',
                        "not one assessed by feature"))
    expect("a runtime feature naming a facility outside the vocabulary is refused",
           caps_refused('feature = "f1"\nos_needs = ["sockets-udp"]', 'feature = "f1"\nos_needs = ["gpu"]',
                        "not a facility"))
    expect("a runtime feature with no os_needs is refused",
           caps_refused('os_needs = ["sockets-udp"]\nhelp = "A sample feature."', 'help = "A sample feature."',
                        "has no `os_needs`"))
    expect("a runtime feature declared twice is refused",
           any("declared twice" in p for p in validate_decl(read_decl_toml(
               SAMPLE + SAMPLE[SAMPLE.index("[[package_feature]]"):SAMPLE.index("[[artifact]]")]))))
    expect("a declaration with no package feature is refused",
           any("no `package_feature`" in p for p in validate_decl(read_decl_toml(
               SAMPLE[: SAMPLE.index("[[package_feature]]")] + SAMPLE[SAMPLE.index("[[artifact]]"):]))))
    expect("a declaration with no assessed package is refused",
           any("no `assessed_package`" in p for p in validate_decl(read_decl_toml(
               SAMPLE[: SAMPLE.index("[[assessed_package]]")] + SAMPLE[SAMPLE.index("[[package_feature]]"):]))))
    expect("a feature row of a package assessed whole is refused",
           caps_refused('package = "wz-runtime-tokio"\nfeature = "f1"', 'package = "wz-app"\nfeature = "f1"',
                        "not one assessed by feature"))
    expect("an assessed package declared twice is refused",
           caps_refused('package = "wz-app"', 'package = "wz-runtime-tokio"', "declared twice"))
    expect("an assessed package whose `by_feature` is not a boolean is refused",
           caps_refused("by_feature = false", 'by_feature = "no"', "not true or false"))
    expect("an assessed package with a facility outside the vocabulary is refused",
           caps_refused('os_needs = ["wall-clock"]', 'os_needs = ["calendar"]', "not a facility"))
    # A consumer's placing path held to what wz declares.
    expect("a need naming a capability wz does not declare is refused",
           caps_refused('capabilities = ["a"]\nruntime_features = ["f1"]', 'capabilities = ["zz"]\nruntime_features = ["f1"]',
                        "which is not declared"))
    expect("a need naming a runtime feature nobody assessed is refused",
           caps_refused('capabilities = ["a"]\nruntime_features = ["f1"]', 'capabilities = ["a"]\nruntime_features = ["f9"]',
                        "has no [[package_feature]] row"))
    expect("a need that names nothing holds nothing and is refused",
           caps_refused('capabilities = ["a"]\nruntime_features = ["f1"]', "capabilities = []\nruntime_features = []",
                        "holds nothing"))
    expect("a need with an unknown key is refused",
           caps_refused('need = "sample-need"', 'need = "sample-need"\nwho = "x"', "unknown key `who`"))
    expect("a need declared twice is refused",
           any("declared twice" in p for p in validate_decl(read_decl_toml(
               SAMPLE + SAMPLE[SAMPLE.index("[[parity]]"):SAMPLE.index("[[artifact]]")]))))
    expect("a declaration with no parity row is refused",
           any("no `parity`" in p for p in validate_decl(read_decl_toml(
               SAMPLE[: SAMPLE.index("[[parity]]")] + SAMPLE[SAMPLE.index("[[artifact]]"):]))))
    rdecl = decl_of(read_decl_toml(SAMPLE))
    expect("an assessed feature adds its facilities to the base",
           resolve_package_needs(rdecl, {"wz-runtime-tokio": ["f1"]}, "x")
           == (["entropy", "sockets-tcp", "sockets-udp", "threads"], []))
    expect("an enabled feature nobody assessed makes the answer unknown and is named",
           resolve_package_needs(rdecl, {"wz-runtime-tokio": ["f1", "f2"]}, "x") == (None, ["wz-runtime-tokio/f2"]))
    expect("the default feature is not a facility and is skipped",
           resolve_package_needs(rdecl, {"wz-runtime-tokio": ["default", "f1"]}, "x")[0] is not None)
    expect("a package that is not assessed does not make the answer unknown",
           resolve_package_needs(rdecl, {"tokio": ["rt"], "wz-runtime-tokio": ["f1"]}, "x")[1] == [])
    expect("a package assessed whole adds its facilities whatever its features, and none is unassessed",
           resolve_package_needs(rdecl, {"wz-app": ["anything"]}, "x")
           == (["entropy", "sockets-tcp", "threads", "wall-clock"], []))
    expect("the executable's own package is in the build when cargo names none of its features",
           "wall-clock" in resolve_package_needs(rdecl, {}, "wz-app")[0]
           and "wall-clock" not in resolve_package_needs(rdecl, {}, "x")[0])
    expect("a row for a feature the package lost is a finding",
           any("not a feature of" in f for f in package_feature_findings(rdecl, lambda p: {"other"})))
    expect("a row for a feature the package has is clean",
           package_feature_findings(rdecl, lambda p: {"f1"}) == [])
    # The artifacts and their roles (docs/target-build-contract.md T8).
    expect("a role naming an artifact nobody declared is refused",
           caps_refused('artifact = "lib-a"', 'artifact = "nope"', "the artifact is not declared"))
    expect("an artifact that provides no role is refused",
           caps_refused('artifact = "lib-a"', 'artifact = "nope"', "provides no role"))
    expect("an artifact kind outside the list is refused",
           caps_refused('kind = "shared-library"', 'kind = "static-library"', "not one of shared-library"))
    expect("a library that names no ABI is refused",
           caps_refused('abi = "pico"\n', "", "names the ABI"))
    expect("an artifact with an unknown key is refused",
           caps_refused('family = "fam-a"', 'family = "fam-a"\nextra = "x"', "unknown key `extra`"))
    own_build = 'family = "fam-a"\nbuild_package = "lib-a-c"\nbuild_dependency = "abi"\n' \
                'cargo_profile = "capi-nostd"\ncargo_config = "crates/.cargo/capi-nostd.toml"'
    expect("a library built by a crate and a profile of its own validates",
           validate_decl(read_decl_toml(SAMPLE.replace('family = "fam-a"', own_build))) == [])
    expect("a build package without the dependency it names features through is refused",
           caps_refused('family = "fam-a"', 'family = "fam-a"\nbuild_package = "lib-a-c"',
                        "`build_package` and `build_dependency` are stated together"))
    expect("a profile of its own without its configuration is refused",
           caps_refused('family = "fam-a"', 'family = "fam-a"\ncargo_profile = "capi-nostd"',
                        "`cargo_profile` and `cargo_config` are stated together"))
    expect("a role id outside the vocabulary is refused",
           caps_refused('id = "pico-library"', 'id = "daemon"', "is not one of pico-library"))
    expect("a pico role on a library of another ABI is refused",
           caps_refused('abi = "pico"', 'abi = "c"', "is a library of the pico ABI"))
    expect("a session role on a library is refused",
           caps_refused('id = "pico-library"', 'id = "session-node"', "is an executable"))
    expect("a role declared twice is refused",
           any("declared twice" in p for p in validate_decl(read_decl_toml(
               SAMPLE + SAMPLE[SAMPLE.index("[[role]]"):]))))
    exe = SAMPLE.replace('kind = "shared-library"', 'kind = "executable"').replace(
        'abi = "pico"\n', "").replace('id = "pico-library"', 'id = "session-node"')
    expect("an executable with a session role validates", validate_decl(read_decl_toml(exe)) == [])
    expect("an executable that names an ABI is refused",
           any("only a library has an ABI" in p for p in validate_decl(read_decl_toml(
               exe.replace('family = "fam-a"', 'family = "fam-a"\nabi = "pico"')))))
    expect("an executable built by a profile of its own is refused",
           any("only a library is built by a crate or a profile of its own" in p
               for p in validate_decl(read_decl_toml(exe.replace(
                   'family = "fam-a"', 'family = "fam-a"\ncargo_profile = "p"\ncargo_config = "c"')))))
    expect("a library carrying a facts list is refused",
           caps_refused('artifact = "lib-a"\nid = "pico-library"',
                        'artifact = "lib-a"\nid = "pico-library"\nfacts_list = "x"',
                        "only an executable carries a facts note"))
    expect("a declaration with no artifact is refused",
           any("no `artifact`" in p for p in validate_decl(read_decl_toml(
               SAMPLE[: SAMPLE.index("[[artifact]]")] + SAMPLE[SAMPLE.index("[[limit]]"):]))))
    expect("an original in both upstream_on and upstream_off is refused",
           caps_refused('upstream_on = ["zenoh-pico"]',
                        'upstream_on = ["zenoh-pico"]\nupstream_off = ["zenoh-pico"]', "in both"))
    expect("an unknown original is refused",
           caps_refused('upstream_on = ["zenoh-pico"]', 'upstream_on = ["pico"]', "none of"))
    row = ('\n[[upstream_switch]]\noriginal = "zenoh-pico"\nswitch = "Z_FEATURE_A"\nclass = "maps"\n'
           'anchor = "wz-capi-pico/a"\nnote = "a"\n')
    with_row = SAMPLE + row

    def row_refused(text: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(text)))

    expect("a sample with a switch row validates", validate_decl(read_decl_toml(with_row)) == [])
    expect("a capability naming a pico_flag is refused",
           row_refused(SAMPLE.replace('abis = ["core", "pico"]', 'abis = ["core", "pico"]\npico_flag = "Z_FEATURE_A"'),
                       "names a pico_flag"))
    expect("a pico_flags_all on a capability a row reaches is refused",
           row_refused(with_row.replace('abis = ["core", "pico"]',
                                        'abis = ["core", "pico"]\npico_flags_all = ["Z_FEATURE_B"]'),
                       "names no pico_flags_all"))
    expect("pico_combine on a capability one row reaches is refused",
           row_refused(with_row.replace('abis = ["core", "pico"]', 'abis = ["core", "pico"]\npico_combine = "all"'),
                       "pico_combine"))
    expect("a switch row of an unknown class, or a maps row with no anchor, is refused",
           row_refused(with_row.replace('class = "maps"', 'class = "maybe"'), "class")
           and row_refused(with_row.replace('anchor = "wz-capi-pico/a"\n', ""), "anchor"))
    expect("two rows for one switch are refused", row_refused(with_row + row, "two rows"))
    # A switch the port of a platform has not: the reference built for that target has it off.
    cite = "`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @ `#include <sys/socket.h>`"
    absent = with_row.replace('note = "a"\n', f'note = "a"\nupstream_absent_on = ["linux-x"]\n'
                              f'absent_reason = "{cite}"\n')
    expect("a row absent on a declared platform, its reason in the anchored form, validates",
           validate_decl(read_decl_toml(absent)) == [])
    expect("an absence on an undeclared platform, with no reason, or with a reason in no anchored "
           "form is refused, as is a reason with no absence",
           row_refused(absent.replace('["linux-x"]', '["linux-y"]'), "no [[platform]] declares")
           and row_refused(absent[: absent.index("absent_reason")], "anchored form")
           and row_refused(absent.replace(" @ `#include <sys/socket.h>`", ""), "anchored form")
           and row_refused(absent.replace('upstream_absent_on = ["linux-x"]\n', ""), "no upstream_absent_on"))
    absent_decl = decl_of(read_decl_toml(absent))

    def unknown_target(decl: dict) -> str:
        try:
            pico_reference(decl, {"a"}, "x86_64-pc-windows-msvc")
        except ValueError as exc:
            return str(exc)
        return ""

    expect("the reference for a target whose port has not the switch has it off, with no target as "
           "the build has it, and a target no platform names is refused",
           pico_reference(absent_decl, {"a"}, "x86_64-unknown-linux-gnu")["Z_FEATURE_A"] == 0
           and pico_reference(absent_decl, {"a"})["Z_FEATURE_A"] == 1
           and "no [[platform]]" in unknown_target(absent_decl))
    # A switch no wz header states: true, on a maps on/off row of zenoh-pico, with its reason
    # cited in the anchored form; a reason with no such row is refused.
    ucite = "`vendor/zenoh-pico/include/zenoh-pico/link/transport/tls_stream.h` @ `mbedtls_ssl_context _ssl;`"
    unstated_row = with_row.replace('note = "a"\n', f'note = "a"\nheader_unstated = true\n'
                                    f'unstated_reason = "{ucite}"\n')
    expect("a switch no wz header states, its reason in the anchored form, validates",
           validate_decl(read_decl_toml(unstated_row)) == [])
    expect("header_unstated other than true, with no anchored reason, on a row that is not a maps "
           "row, or a reason with no header_unstated, is refused",
           row_refused(unstated_row.replace("header_unstated = true", "header_unstated = false"),
                       "is only true")
           and row_refused(unstated_row.replace(" @ `mbedtls_ssl_context _ssl;`", ""), "anchored form")
           and row_refused(unstated_row.replace('class = "maps"', 'class = "never"')
                           .replace('anchor = "wz-capi-pico/a"\n', ""), "only a `maps` on/off switch")
           and row_refused(unstated_row.replace("header_unstated = true\n", ""),
                           "unstated_reason with no header_unstated"))
    unstated_decl = decl_of(read_decl_toml(unstated_row))
    expect("a switch no wz header states is 0 in the header's values on every platform, and the "
           "reference keeps it",
           header_off_switches(unstated_decl, None) == {"Z_FEATURE_A"}
           and pico_reference(unstated_decl, {"a"})["Z_FEATURE_A"] == 1
           and "a" in wz_own_header_features(unstated_decl)
           and "a" not in pico_header_features(unstated_decl))
    # A capability a provider brings and turns on, which is never on without one.
    provided = SAMPLE.replace('implies = []\nos_needs = ["sockets-udp"]',
                              'implies = ["b"]\nos_needs = ["sockets-udp"]', 1).replace(
        "[[platform]]", '[[capability]]\nid = "b"\nkconfig = "WZ_CAP_B"\ndefault = "off"\n'
        'abis = ["core", "pico"]\nupstream_on = ["zenoh-pico"]\nimplies = []\nos_needs = []\n'
        'provided_by = ["a"]\nhelp = "B."\n\n[[platform]]', 1)
    expect("a capability provided by one that implies it validates, and Kconfig holds it to its "
           "providers", validate_decl(read_decl_toml(provided)) == []
           and "\tdepends on WZ_CAP_A\n" in emit_kconfig_capabilities(decl_of(read_decl_toml(provided))))
    expect("a provided capability is in a build that names nothing where its provider is: one its "
           "original lacks while a provider on by default brings it is refused",
           row_refused(provided.replace('upstream_on = ["zenoh-pico"]\nimplies = []\nos_needs = []\n'
                                        'provided_by',
                                        'upstream_off = ["zenoh-pico"]\nimplies = []\nos_needs = []\n'
                                        'provided_by', 1),
                       "zenoh-pico's own default build has it off")
           and abi_default_caps(decl_of(read_decl_toml(provided))["caps"], "pico") >= {"a", "b"})
    expect("a provider that does not imply it, one not declared, and a provided capability on by "
           "default are refused",
           row_refused(provided.replace('implies = ["b"]', "implies = []"), "does not imply it")
           and row_refused(provided.replace('provided_by = ["a"]', 'provided_by = ["z"]'), "not declared")
           and row_refused(provided.replace('kconfig = "WZ_CAP_B"\ndefault = "off"', 'kconfig = "WZ_CAP_B"'),
                           "off by default"))
    provided_decl = decl_of(read_decl_toml(provided))

    def provider_refusal(on: set[str]) -> str:
        try:
            features_for(provided_decl, "pico", on)
        except PresetError as exc:
            return str(exc)
        return ""

    expect("a provided capability asked with no provider (a pico header's switch alone) is refused "
           "by name with the provider's macro, and with its provider it is built",
           "nothing provides it" in provider_refusal({"b"}) and "ZEXT_FEATURE_A 1" in provider_refusal({"b"})
           and provider_refusal({"a"}) == "" and features_for(provided_decl, "pico", {"a"})[-2:] == ["a", "b"])
    expect("a provided capability a pico header states alone is provided by its one provider, and "
           "one whose provider is on is left as it was",
           engine_provided(provided_decl, {"b"}) == {"a", "b"}
           and engine_provided(provided_decl, {"a"}) == {"a"}
           and engine_provided(provided_decl, set()) == set())
    # A capability that rides on another: its code is built only beside it, which it never turns on.
    riding = SAMPLE.replace("[[platform]]", '[[capability]]\nid = "b"\nkconfig = "WZ_CAP_B"\n'
                            'default = "off"\nabis = ["core", "pico"]\nupstream_off = ["zenoh-pico"]\n'
                            'implies = []\nos_needs = []\nrides_on_any = ["a"]\nhelp = "B."\n\n[[platform]]', 1)
    riding_caps = {c["id"]: c for c in read_decl_toml(riding)["capability"]}
    gated = '#[cfg(all(\n    feature = "b",\n    any(feature = "a")\n))]\nmod beside_a;\n'
    expect("a capability whose lib.rs gates it beside its hosts, as it states them, validates, and "
           "Kconfig holds it to them",
           rider_findings(riding_caps["b"], riding_caps, {"pico": gated}) == []
           and validate_decl(read_decl_toml(riding), {"pico": gated}) == []
           and "\tdepends on WZ_CAP_A\n" in emit_kconfig_capabilities(
               decl_of(read_decl_toml(riding), {"pico": gated})))
    expect("hosts other than the cfg's, no cfg at all, a host not declared and a host it brings are "
           "refused",
           any("builds it beside z" in f for f in rider_findings(
               riding_caps["b"], riding_caps, {"pico": gated.replace('feature = "a"', 'feature = "z"')}))
           and any("no lib.rs" in f for f in rider_findings(riding_caps["b"], riding_caps, {}))
           and any("no lib.rs" in p for p in validate_decl(read_decl_toml(riding), {"pico": "mod m;\n"}))
           and any("not declared" in f for f in rider_findings(
               {**riding_caps["b"], "rides_on_any": ["z"]}, riding_caps, {"pico": gated}))
           and any("never one it brings" in f for f in rider_findings(
               {**riding_caps["b"], "implies": ["a"]}, riding_caps, {"pico": gated})))
    riding_decl = decl_of(read_decl_toml(riding), {"pico": gated})

    def rider_refusal(on: set[str]) -> str:
        try:
            features_for(riding_decl, "pico", on)
        except PresetError as exc:
            return str(exc)
        return ""

    expect("a capability asked with none of the capabilities it rides on is refused by name with "
           "their macros, and beside one it is built",
           "rides on" in rider_refusal({"b"}) and "ZEXT_FEATURE_A 1" in rider_refusal({"b"})
           and rider_refusal({"a", "b"}) == ""
           and {"a", "b"} <= set(features_for(riding_decl, "pico", {"a", "b"})))
    expect("a macro on a zenoh-pico row, or a sense with no macro, is refused",
           row_refused(with_row.replace('note = "a"', 'note = "a"\nmacro = "Z_FEATURE_A"'), "names a macro")
           and row_refused(with_row.replace('note = "a"', 'note = "a"\nsense = "inverse"'), "sense"))
    carried_caps = [{"id": "x", "abis": ["core", "c"], "default": "off"},
                    {"id": "y", "abis": ["core", "c"]},
                    {"id": "z", "abis": ["core", "pico"], "default": "off"}]
    c_row = {"original": "zenoh-c", "switch": "u", "class": "maps", "anchor": "wz-capi-c/u",
             "macro": "Z_FEATURE_U", "note": "u"}
    no_macro = {k: v for k, v in c_row.items() if k != "macro"}
    expect("a row that names its macro carries capabilities of the zenoh-c ABI its default build "
           "has not, and nothing else is carried",
           carried_findings("r", {**c_row, "carries": ["x"]}, carried_caps) == []
           and carried_findings("r", c_row, carried_caps) == []
           and any("names its macro" in f for f in carried_findings(
               "r", {**no_macro, "carries": ["x"]}, carried_caps))
           and any("no [[capability]]" in f for f in carried_findings(
               "r", {**c_row, "carries": ["w"]}, carried_caps))
           and any("has already" in f for f in carried_findings(
               "r", {**c_row, "carries": ["y"]}, carried_caps))
           and any("does not export" in f for f in carried_findings(
               "r", {**c_row, "carries": ["z"]}, carried_caps))
           and carried_findings("r", {**c_row, "carries": []}, carried_caps) != [])
    carried_decl = {"switches": [{**c_row, "carries": ["x"]},
                                 {**c_row, "switch": "v", "macro": "Z_FEATURE_V", "carries": ["x"]}]}
    expect("a header carries what the rows of the switches it states on carry, once each",
           drop_in_capabilities(carried_decl, "#define Z_FEATURE_U\n#define Z_FEATURE_V\n") == ["x"]
           and drop_in_capabilities(carried_decl, "// #define Z_FEATURE_U\n") == [])
    expect("a pico row to a capability the pico ABI does not export is refused",
           row_refused(with_row.replace('abis = ["core", "pico"]', 'abis = ["core"]')
                       .replace('upstream_on = ["zenoh-pico"]\n', ""), "pico ABI does not export"))
    expect("the shipped declaration judges every capability against exactly its originals",
           all(upstream_default(c, f) is not None for c in caps.values()
               for f in upstream_families(c)))
    # A build that names nothing is its original's own default build (upstream_default_findings).
    expect("a pico capability on by default that zenoh-pico's own build has off is refused",
           any("a: a pico build that names nothing has it on, and zenoh-pico's own default build has "
               "it off" in p for p in validate_decl(read_decl_toml(SAMPLE.replace(
                   'upstream_on = ["zenoh-pico"]', 'upstream_off = ["zenoh-pico"]')))))
    expect("such a capability declared off validates",
           validate_decl(read_decl_toml(SAMPLE.replace(
               'upstream_on = ["zenoh-pico"]', 'upstream_off = ["zenoh-pico"]\ndefault = "off"'))) == [])
    c_only = {"id": "x", "abis": ["core", "c"], "upstream_off": ["zenoh", "zenoh-c"]}
    expect("a zenoh-c ABI capability on by default that zenoh-c's own build has off is refused, and "
           "declared off it is held",
           any("x: a c build that names nothing has it on, and zenoh-c's own default build has it off"
               in p for p in upstream_default_findings({"capability": [c_only]}))
           and upstream_default_findings({"capability": [{**c_only, "default": "off"}]}) == [])
    expect("a core default that no exporting ABI has is refused",
           any("a: core's build that names nothing has it on, and no ABI that exports it has it by "
               "default" in p for p in validate_decl(read_decl_toml(SAMPLE.replace(
                   'upstream_on = ["zenoh-pico"]',
                   'upstream_off = ["zenoh-pico"]\ndefault_off_abis = ["pico"]')))))
    expect("the Kconfig default of a capability is the pico ABI's, and off where that ABI does not "
           "export it",
           kconfig_default_on({"abis": ["core", "pico"]})
           and not kconfig_default_on({"abis": ["core", "pico"], "default": "off"})
           and not kconfig_default_on({"abis": ["core", "c"]})
           and "config WZ_CAP_SCOUT_WILDCARD_ASK\n\tbool \"scout-wildcard-ask\"\n\tdefault n\n"
           in emit_kconfig_capabilities(decl))
    expect("a declaration of another schema is refused",
           any("schema_version" in p for p in validate_decl(read_decl_toml(
               SAMPLE.replace("schema_version = 1", "schema_version = 2")))))

    # Images: the axes as choices, and the cargo rules over their options.
    with_image = SAMPLE + IMAGE_SAMPLE
    image_data = read_decl_toml(with_image)
    expect("a sample image validates", validate_decl(image_data) == [])
    idecl = {"axes": image_data["axis"], "options": image_data["axis_option"],
             "rules": image_data["cargo_rule"]}
    kconfig = emit_image_kconfig(idecl, "img")
    expect("an axis is a choice with its default, and an option depends on what it requires",
           "choice WZ_SIDE\n\tprompt \"Side\"\n\tdefault WZ_SIDE_L\n" in kconfig
           and "config WZ_SIDE_R\n\tbool \"Right\"\n\tdepends on WZ_SOMETHING\n" in kconfig
           and kconfig.rstrip().endswith("endchoice"))
    cmake = emit_image_cmake(idecl, "img")
    expect("a rule is a conjunction of its options that adds its features and turns the defaults off",
           "if(CONFIG_WZ_SIDE_R)\n  list(APPEND wz_axes_features right)\n"
           "  set(wz_axes_no_default_features NO_DEFAULT_FEATURES)\nendif()" in cmake)

    def image_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(with_image.replace(old, new))))

    expect("a rule naming a symbol that is no option of its image's axes is refused",
           image_refused('when = ["WZ_SIDE_R"]', 'when = ["WZ_MAC_X"]', "no option of its axes"))
    expect("an axis defaulting to no option of its own is refused",
           image_refused('default = "l"', 'default = "x"', "not one of its options"))
    expect("an option of an undeclared axis is refused",
           image_refused('axis = "side"\nkconfig = "WZ_SIDE_R"', 'axis = "top"\nkconfig = "WZ_SIDE_R"',
                         "not declared"))
    expect("a key the reader does not know is refused",
           image_refused('dir = "deploy/img"', 'dir = "deploy/img"\nboard = "b"', "does not know"))
    expect("an option symbol declared twice is refused",
           image_refused('kconfig = "WZ_SIDE_R"', 'kconfig = "WZ_SIDE_L"', "declared twice"))

    # Global axes: in the host tree, rsourced by the root, their options selecting capabilities.
    with_global = with_image + GLOBAL_SAMPLE
    expect("a sample global axis validates", validate_decl(read_decl_toml(with_global)) == [])
    gdecl = decl_of(read_decl_toml(with_global))
    axes_kconfig_text = emit_kconfig_axes(gdecl)
    expect("a global axis is a choice whose option selects what it implies",
           "choice WZ_MODE\n\tprompt \"Mode\"\n\tdefault WZ_MODE_C\n" in axes_kconfig_text
           and "config WZ_MODE_P\n\tbool \"Peer\"\n\tselect WZ_CAP_B\n" in axes_kconfig_text
           and "WZ_SIDE" not in axes_kconfig_text)
    expect("an image's Kconfig holds its own axes and no global one",
           "WZ_MODE" not in emit_image_kconfig(gdecl, "img"))
    expect("the root sources the global axes when there are some, and not otherwise",
           'rsource "Kconfig.axes"\nrsource "Kconfig.capabilities"' in emit_kconfig_root(gdecl)
           and "Kconfig.axes" not in emit_kconfig_root(decl_of(read_decl_toml(with_image))))
    expect("a rule may name a global axis's option",
           "if(CONFIG_WZ_MODE_P AND CONFIG_WZ_SIDE_L)\n  list(APPEND wz_axes_features peer-left)"
           in emit_image_cmake(gdecl, "img"))

    def global_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(with_global.replace(old, new))))

    expect("an option implying no capability is refused",
           global_refused('implies = ["b"]', 'implies = ["z"]', "is no capability"))
    expect("an option of an image axis implying a capability is refused",
           global_refused('requires = "WZ_SOMETHING"', 'requires = "WZ_SOMETHING"\nimplies = ["a"]',
                          "only a global axis"))
    expect("an implies that is not an array is refused",
           global_refused('implies = ["b"]', 'implies = "b"', "not an array"))
    named = with_global.replace('prompt = "Client"', 'prompt = "Client"\nupstream_on = ["zenoh-pico"]') \
        .replace('prompt = "Peer"', 'prompt = "Peer"\nupstream_on = ["zenoh", "zenoh-c"]')
    expect("a global axis naming each original once validates", validate_decl(read_decl_toml(named)) == [])
    expect("a global axis whose default is not the option zenoh-pico takes is refused",
           any("axis mode: its default is `p`, and zenoh-pico's own build takes `c`" in p
               for p in validate_decl(read_decl_toml(named.replace('default = "c"', 'default = "p"')))))
    expect("a global axis naming an original twice, or leaving one out, is refused",
           any("exactly one" in p for p in validate_decl(read_decl_toml(
               named.replace('upstream_on = ["zenoh-pico"]', 'upstream_on = ["zenoh-pico", "zenoh"]'))))
           and any("exactly one" in p for p in validate_decl(read_decl_toml(
               named.replace('upstream_on = ["zenoh", "zenoh-c"]', 'upstream_on = ["zenoh"]')))))
    expect("an image axis's option naming an original is refused",
           global_refused('prompt = "Left"', 'prompt = "Left"\nupstream_on = ["zenoh"]', "only a global axis"))
    ndecl = decl_of(read_decl_toml(named))
    expect("an original's defconfig states its choices and what differs from the defaults",
           "\nCONFIG_WZ_MODE_C=y\n" in emit_defconfig(ndecl, "zenoh-pico")
           and "\nCONFIG_WZ_MODE_P=y\n" in emit_defconfig(ndecl, "zenoh")
           and "WZ_CAP_A" not in emit_defconfig(ndecl, "zenoh-pico")
           and "# original: zenoh-pico\n" in emit_defconfig(ndecl, "zenoh-pico"))
    expect("an image Kconfig sourcing the global axes without the capabilities is a finding",
           check_image_sources("img", 'rsource "../Kconfig.axes"\n') != []
           and check_image_sources(
               "img", 'rsource "../Kconfig.capabilities"\nrsource "../Kconfig.axes"\n') == []
           and check_image_sources("img", 'rsource "Kconfig.axes"\n') == [])

    # The policies an image reads: its own Kconfig, the environment that states them, and the
    # refusal of a row that names what the image does not have.
    image_policy = (with_global + POLICY_SAMPLE + """
[[policy_image]]
policy = "eager-flush"
image = "img"

[[policy_image]]
policy = "wire-mode"
image = "img"
requires = "WZ_MODE_P && !WZ_SIDE_R"
""")
    expect("a sample image that reads policies validates",
           validate_decl(read_decl_toml(image_policy)) == [])
    ipdecl = decl_of(read_decl_toml(image_policy))
    ikconfig = emit_image_policies(ipdecl, "img")
    expect("an image's policies are Kconfig, each depending on what holds it to its profile",
           "config WZ_POLICY_EAGER_FLUSH\n\tbool \"eager-flush\"\n\tdefault n\n\thelp\n" in ikconfig
           and "choice WZ_POLICY_WIRE_MODE\n\tprompt \"wire-mode\"\n\tdefault WZ_POLICY_WIRE_MODE_OS_DEFAULT\n"
               "\tdepends on WZ_MODE_P && !WZ_SIDE_R\n\thelp\n" in ikconfig)
    expect("an image's policies state no allowance: an image's CMake states no domain, so every "
           "value stays allowed there",
           "_ALLOWS_" not in ikconfig and "_ALLOWS_" not in emit_image_cmake(ipdecl, "img"))
    expect("a policy no row names is not in the image's Kconfig",
           "WZ_POLICY_WIRE_MODE" not in emit_image_policies(
               decl_of(read_decl_toml(image_policy.replace(
                   '[[policy_image]]\npolicy = "wire-mode"\nimage = "img"\nrequires = "WZ_MODE_P && !WZ_SIDE_R"\n',
                   ""))), "img"))
    icmake = emit_image_cmake(ipdecl, "img")
    expect("a bool policy is stated as on, a choice by each value that is not upstream's, and upstream's is not stated",
           "set(wz_axes_policy_env \"\")\n" in icmake
           and "if(CONFIG_WZ_POLICY_EAGER_FLUSH)\n"
               "  list(APPEND wz_axes_policy_env WZ_POLICY_EAGER_FLUSH=on)\nendif()\n" in icmake
           and "if(CONFIG_WZ_POLICY_WIRE_MODE_ON)\n  list(APPEND wz_axes_policy_env WZ_POLICY_WIRE_MODE=on)\n" in icmake
           and "if(CONFIG_WZ_POLICY_WIRE_MODE_OFF)\n  list(APPEND wz_axes_policy_env WZ_POLICY_WIRE_MODE=off)\n" in icmake
           and "CONFIG_WZ_POLICY_WIRE_MODE_OS_DEFAULT" not in icmake)
    expect("an image's build runs every value its Kconfig selects of a policy it reads",
           image_route_findings(ipdecl, "img", image_policy_env(ipdecl, "img")) == [])
    expect("an image whose environment leaves out a value its Kconfig selects is found",
           image_route_findings(ipdecl, "img", [(pol, value) for pol, value in image_policy_env(ipdecl, "img")
                                                if pol["id"] != "eager-flush"])
           == ["image img: policy eager-flush is on in its configuration and off in the build its "
               "environment gives"])
    expect("an image's environment follows the rule of a configuration's: upstream's value that "
           "the build runs unstated states nothing, every other value is stated",
           policy_env_value({"default": "off"}, "off", "off") is None
           and policy_env_value({"default": "off"}, "on", "off") == "on"
           and policy_env_value({"default": "off"}, "off", "on") == "off"
           and [(pol["id"], value) for pol, value in image_policy_env(ipdecl, "img")]
           == [("wire-mode", "on"), ("wire-mode", "off"), ("eager-flush", "on")])
    expect("an image that reads no policy has no policy environment and no policy Kconfig",
           "wz_axes_policy_env" not in emit_image_cmake(gdecl, "img")
           and "image-policies:img" not in generated_files(gdecl, tree=False))
    expect("an image that reads policies has its Kconfig.policies among the derived files",
           "image-policies:img" in generated_files(ipdecl, tree=False))

    def policy_image_refused(old: str, new: str, words: str) -> bool:
        return any(words in p for p in validate_decl(read_decl_toml(image_policy.replace(old, new))))

    expect("a row naming a policy that is not declared is refused",
           policy_image_refused('policy = "eager-flush"\nimage = "img"', 'policy = "other"\nimage = "img"',
                                "which is not declared"))
    expect("a row naming an image that is not declared is refused",
           policy_image_refused('policy = "eager-flush"\nimage = "img"', 'policy = "eager-flush"\nimage = "nope"',
                                "image 'nope'"))
    expect("a policy named twice for one image is refused",
           any("named twice" in p for p in validate_decl(read_decl_toml(
               image_policy + '\n[[policy_image]]\npolicy = "eager-flush"\nimage = "img"\n'))))
    expect("a requires naming a symbol that is no option of the image or a global axis is refused",
           policy_image_refused('requires = "WZ_MODE_P && !WZ_SIDE_R"', 'requires = "WZ_NOPE"', "no option"))
    expect("a requires that is not an expression is refused",
           policy_image_refused('requires = "WZ_MODE_P && !WZ_SIDE_R"', 'requires = "WZ_MODE_P and"',
                                "not a Kconfig expression"))
    expect("an image that names a policy a capability carries is refused",
           any("it turns on what a capability carries" in p for p in validate_decl(read_decl_toml(
               image_policy.replace('kconfig = "WZ_POLICY_EAGER_FLUSH"\n',
                                    'kconfig = "WZ_POLICY_EAGER_FLUSH"\ncapability = "b"\n')))))
    expect("a key a policy_image does not have is refused",
           policy_image_refused('policy = "eager-flush"\nimage = "img"',
                                'policy = "eager-flush"\nimage = "img"\nnote = "x"', "does not know"))
    expect("an image's Kconfig must source its own policies and never the host's",
           check_image_sources("img", 'rsource "Kconfig.policies"\n', True) == []
           and any("does not source its own" in f for f in check_image_sources("img", "", True))
           and any("names every policy" in f for f in check_image_sources(
               "img", 'rsource "../Kconfig.policies"\nrsource "Kconfig.policies"\n', True)))

    # The reader must refuse what it does not read, and must agree with `tomllib` on the
    # shipped file wherever the interpreter has one (3.11+; the hosted floor does not, which is
    # why the import is by name and not a statement the floor lint reads).
    def refuses(text: str) -> bool:
        try:
            read_decl_toml(text)
        except ValueError:
            return False
        return True

    multi = 'a = [\n  "x",\n "y \\" z"\n]\nb = [\n "w",\n]\nc = [\n]\nd = 1\n'
    expect("a multi-line string array is read, its last comma there or not",
           read_decl_toml(multi) == {"a": ["x", 'y " z'], "b": ["w"], "c": [], "d": 1})
    expect("a multi-line array never closed is refused", not refuses('a = [\n  "x",\n'))
    expect("multi-line elements no comma parts are refused", not refuses('a = [\n "x"\n "y"\n]\n'))
    split = 'a = [\n "x", "y",\n "z"]\nb = ["v",\n     "w",\n]\nc = ["u",]\n'
    expect("an array that runs over lines is read wherever its strings and its `]` fall",
           read_decl_toml(split) == {"a": ["x", "y", "z"], "b": ["v", "w"], "c": ["u"]})
    expect("an integer in a multi-line array is refused", not refuses('a = [\n 1,\n]\n'))
    expect("a comment in a multi-line array is refused", not refuses('a = [\n # c\n "x",\n]\n'))
    expect("what follows the `]` of an array that runs over lines is refused",
           not refuses('a = ["x",\n "y"] "z"\n'))
    expect("a string of an array left open at the end of its line is refused",
           not refuses('a = ["x\n", "y"]\n'))
    bx_text = BX_TOML.read_text(encoding="utf-8") if BX_TOML.is_file() else None
    if bx_text is not None:
        expect("bx.toml is read whole, so every table a script reads of it is read",
               refuses(bx_text))
    expect("an inline table of strings is read (an action's sources)",
           read_decl_toml('a = { b = "c" }\n') == {"a": {"b": "c"}})
    expect("a float is refused", not refuses("a = 1.5\n"))
    expect("an integer array is read (a limit's range)",
           read_decl_toml("a = [1, 2]\n") == {"a": [1, 2]})
    expect("an array mixing integers and strings is refused", not refuses('a = [1, "x"]\n'))
    expect("an array of booleans is refused", not refuses("a = [true, false]\n"))
    expect("an empty array is still a string array", read_decl_toml("a = []\n") == {"a": []})
    expect("a boolean is read as TOML reads it", read_decl_toml("a = true\nb = false\n") == {"a": True, "b": False})
    expect("a JSON null, which TOML has no spelling of, is refused", not refuses("a = null\n"))
    expect("a key set twice is refused", not refuses('a = "x"\na = "y"\n'))
    expect("an unclosed ''' string is refused", not refuses("a = '''\nx\n"))
    expect("a ''' string sharing its opening line is refused", not refuses("a = '''x\n'''\n"))
    one_line = "a = '''why it is'''\nb = '''  '''\n"
    expect("a ''' string closed on its own line is read as TOML reads it",
           read_decl_toml(one_line) == {"a": "why it is", "b": "  "})
    expect("a ''' string that closes twice on its line is refused", not refuses("a = '''x''' '''\n"))
    literal = "a = '^k==([0-9.]+)'\nb = ''\n"
    expect("a one-line literal string is read as TOML reads it",
           read_decl_toml(literal) == {"a": "^k==([0-9.]+)", "b": ""})
    expect("a literal string with a quote inside is refused", not refuses("a = 'x'y'\n"))
    # Red if the tool store's place is read from anything but the entry, or a broken entry is
    # read as no tool.
    fleet = ("[commands.x]\nalone_uncovered = { wait_s = 900 }\n[tools.kconfiglib]\n"
             "version_file = \"req.txt\"\nversion_pattern = '^kconfiglib==([0-9.]+)'\n"
             "prefix_link = \"~/.local/share/kconfiglib/{version}\"\nneeded_by = [\"a.py\"]\n"
             "[tools.zig]\npath = \"z\"\n")
    entry = tool_entry(fleet, "kconfiglib")
    expect("a tool's table is read alone, past shapes the reader refuses elsewhere in the file",
           entry is not None and entry["needed_by"] == ["a.py"] and "path" not in entry)
    expect("a tool the file does not declare is none", tool_entry(fleet, "cmake") is None)
    tabled = ("[platform.linux]\nos = \"linux\"\n" + fleet.replace("[tools.", "[platform.linux.tools.")
              + "[platform.windows.tools.kconfiglib]\nneeded_by = [\"w.py\"]\n")
    expect("a tool of the form of platform tables is the Linux platform's, read as the shorthand's",
           tool_entry(tabled, "kconfiglib") == entry and tool_entry(tabled, "cmake") is None
           and bx_tools(read_decl_toml(tool_table_text(tabled, "zig") or "")) == {"zig": {"path": "z"}})
    expect("the tool tables of a read bx.toml are the shorthand's top level or the Linux platform's",
           bx_tools({"tools": {"a": {}}}) == {"a": {}}
           and bx_tools({"platform": {"linux": {"tools": {"b": {}}}, "windows": {"tools": {"c": {}}}}}) == {"b": {}}
           and bx_tools({"platform": {"windows": {}}}) == {})
    pins = {"req.txt": "# a comment first\nkconfiglib==14.1.0 \\\n"}
    expect("the place is the prefix link at the version the version file pins",
           tool_prefix(entry, pins.__getitem__)
           == pathlib.Path("~/.local/share/kconfiglib/14.1.0").expanduser())

    def unplaced(given: dict, files: dict) -> bool:
        try:
            tool_prefix(given, files.__getitem__)
        except ValueError:
            return True
        return False

    expect("a version file that pins no version is refused, not read as no tool",
           unplaced(entry, {"req.txt": "kconfiglib>=14\n"}))
    expect("an entry without a prefix link is refused",
           unplaced({k: v for k, v in entry.items() if k != "prefix_link"}, pins))
    shipped = kconfig_tool_prefix()
    pinned = re.search(r"^kconfiglib==([0-9.]+)", (ROOT / "scripts" / "requirements-kconfig.txt")
                       .read_text(encoding="utf-8"), re.MULTILINE)
    expect("bx.toml's kconfiglib entry is read, at the version scripts/requirements-kconfig.txt pins",
           shipped is not None and pinned is not None and shipped.name == pinned.group(1))
    expect("a table, a table array, an integer and both string shapes are read",
           read_decl_toml('n = 3\n[t]\nk = "v"\n[[c]]\nx = ["a", "b"]\n[[c]]\nx = []\ny = \'\'\'\nl\n\'\'\'\n')
           == {"n": 3, "t": {"k": "v"}, "c": [{"x": ["a", "b"]}, {"x": [], "y": "l\n"}]})
    try:
        stdlib_toml = importlib.import_module("tomllib")
    except ImportError:
        stdlib_toml = None
    if stdlib_toml is not None:
        text = DECL.read_text(encoding="utf-8")
        expect("the declaration reads the same as tomllib reads it",
               read_decl_toml(text) == stdlib_toml.loads(text))
        expect("a one-line ''' string reads the same as tomllib reads it",
               read_decl_toml(one_line) == stdlib_toml.loads(one_line))
        expect("a multi-line string array reads the same as tomllib reads it",
               read_decl_toml(multi) == stdlib_toml.loads(multi))
        expect("an array that runs over lines reads the same as tomllib reads it",
               read_decl_toml(split) == stdlib_toml.loads(split))
        if bx_text is not None:
            expect("bx.toml reads the same as tomllib reads it",
                   read_decl_toml(bx_text) == stdlib_toml.loads(bx_text))
        expect("a one-line literal string reads the same as tomllib reads it",
               read_decl_toml(literal) == stdlib_toml.loads(literal))
        expect("bx.toml's kconfiglib table reads the same as tomllib reads it",
               tool_entry(BX_TOML.read_text(encoding="utf-8"), KCONFIG_TOOL)
               == bx_tools(stdlib_toml.loads(BX_TOML.read_text(encoding="utf-8")))[KCONFIG_TOOL])
    expect("two interpreters agreeing give no difference",
           configuration_diff({"A": "y", "B": "3"}, {"A": "y", "B": "3"}) == [])
    expect("a value the two interpreters give differently is a difference",
           configuration_diff({"A": "y"}, {"A": "n"})
           == ["A is 'y' by the pinned kconfiglib and 'n' by Zephyr's"])
    expect("a symbol only one interpreter has is a difference",
           configuration_diff({"A": "y"}, {}) == ["A is 'y' by the pinned kconfiglib and None by Zephyr's"])
    cyc = {"capability": [
        {"id": "a", "kconfig": "WZ_CAP_A", "abis": ["core"], "implies": ["b"]},
        {"id": "b", "kconfig": "WZ_CAP_B", "abis": ["core"], "implies": ["a"]}]}
    expect("a dependency cycle is refused", any("cycle" in p for p in validate_caps(cyc)))

    # Presets, on the pinned interpreter. Without it these arms cannot run, and that is said.
    if kconfiglib_module() is None:
        if KCONFIG_REQUIRED:
            expect("kconfiglib is present where WZ_KCONFIG_REQUIRE=1 says this job provisions it",
                   False)
        else:
            print("  wz-config selftest: the preset arms SKIP, kconfiglib is absent "
                  "(scripts/provision-kconfiglib.sh); Layer C0's --check-presets is armed where "
                  "it is not")
    else:
        import tempfile

        head = f"# wz-preset: 1\n# catalog: {decl['catalog_version']}\n# base: zenoh-c\n"

        def preset(dir_: pathlib.Path, name: str, body: str, header: str = head) -> pathlib.Path:
            path = dir_ / name
            path.write_text(header + body, encoding="utf-8")
            return path

        def refused(paths: list[pathlib.Path], words: str) -> bool:
            try:
                resolve(paths)
            except PresetError as exc:
                return words in str(exc)
            return False

        with tempfile.TemporaryDirectory() as tmp:
            d = pathlib.Path(tmp)
            expect("the host comparison preset, a client, is the build it measures",
                   comparison_profile_findings(decl) == [])
            stated = (PROFILES / f"{COMPARISON_PROFILE[0]}.conf").read_text(encoding="utf-8")

            def comparison(name: str, edited: str) -> list[str]:
                return comparison_profile_findings(decl, preset(d, name, edited, ""))

            # A capability zenoh-c's defconfig turns on and the profile does not turn off.
            got = comparison("grown.conf", stated.replace("CONFIG_WZ_CAP_THREAD_NAMES=n\n", ""))
            expect("a capability the comparison preset leaves to zenoh-c's default is named",
                   len(got) == 1 and "builds `thread-names`" in got[0])
            got = comparison("shrunk.conf", stated + "CONFIG_WZ_CAP_QUERY=n\n")
            expect("a capability the comparison preset loses is named",
                   any("builds no `query`" in finding for finding in got))
            expect("a comparison preset that does not resolve is a finding",
                   len(comparison("unread.conf", stated + "CONFIG_WZ_CAP_NO_SUCH=y\n")) == 1)
            expect("a symbol the tree does not have is refused",
                   refused([preset(d, "unknown.conf", "CONFIG_WZ_CAP_NO_SUCH=y\n")], "NO_SUCH"))
            expect("an assignment a select overrides is refused",
                   refused([preset(d, "select.conf", "CONFIG_WZ_CAP_PEER=n\n")], "WZ_CAP_PEER"))
            # A peer that scouts for nothing, of a zenoh-pico build: the two switches are one line
            # apart, and the role stays with everything the preset gives it but the scout.
            silent = resolve([preset(d, "silent.conf", "CONFIG_WZ_CAP_SCOUT=n\n",
                                     head.replace("zenoh-c", "zenoh-pico"))])
            plain = resolved_features(decl, "pico", configuration_of("pico", []))
            expect("a zenoh-pico preset turns its scouting off and keeps its peer and its group",
                   resolved_features(decl, "pico", silent) == [f for f in plain if f != "scout"]
                   and {"peer", "multicast-transport", "link-udp"} <= set(plain))
            expect("zenoh's own peer scouts, so a zenoh-c preset says both lines or is refused",
                   refused([preset(d, "half.conf", "CONFIG_WZ_CAP_SCOUT=n\n",
                                   head.replace("zenoh-pico", "zenoh-c"))], "WZ_CAP_SCOUT")
                   and {"peer"} <= resolved_caps(decl, resolve([preset(
                       d, "both.conf", "CONFIG_WZ_CAP_SCOUT=n\nCONFIG_WZ_CAP_PEER_SCOUTING=n\n",
                       head.replace("zenoh-pico", "zenoh-c"))])) - {"scout"})
            expect("a limit that is not an integer is refused",
                   refused([preset(d, "int.conf", "CONFIG_WZ_LIMIT_MAX_TASKS=many\n")], "MAX_TASKS"))
            expect("a preset of another catalogue is refused",
                   refused([preset(d, "old.conf", "", head.replace(
                       f"catalog: {decl['catalog_version']}", "catalog: 0"))], "catalogue"))
            first = preset(d, "first.conf", "CONFIG_WZ_LIMIT_MAX_TASKS=4\n")
            later = preset(d, "later.conf", "CONFIG_WZ_LIMIT_MAX_TASKS=6\n")
            # A limit with a pico preset is stated at its default too: the pico ABI's build
            # would take the preset with nothing stated.
            bounded = {lim["kconfig"]: str(lim["default"]) for lim in decl["limits"]
                       if "pico_preset" in lim}
            expect("a limit set off its default reaches the environment",
                   env_of_lines(resolved_limit_env(decl, resolve([first])))
                   == {**bounded, "WZ_LIMIT_MAX_TASKS": "4"})
            expect("a later preset overrides an earlier one",
                   env_of_lines(resolved_limit_env(decl, resolve([first, later])))
                   == {**bounded, "WZ_LIMIT_MAX_TASKS": "6"})
            declared = {lim["id"]: lim for lim in decl["limits"]}
            expect("zenoh-pico's defconfig alone gives --original-env every pico preset value "
                   "that differs from its limit's default",
                   {f"{declared[lid]['kconfig']}={value}"
                    for lid, value in limit_presets(decl["limits"]).items()
                    if value != declared[lid]["default"]}
                   <= set(resolved_limit_env(decl, resolve([], original="zenoh-pico"))))
            release = PROFILES / "host-peer-ext-admin.conf"
            release_kconf = resolve([release])
            release_feats = resolved_features(decl, "pico", release_kconf)
            pico_profiles = [p for p in sorted(PROFILES.glob("*.conf"))
                             if BASE_ABI[preset_header(p.read_text(encoding="utf-8"))["base"]] == "pico"]
            holding = {}
            for path in pico_profiles:
                kconf = resolve([path])
                feats = resolved_features(decl, "pico", kconf)
                if holds_pico_own_policies(path.stem, feats):
                    holding[path.stem] = pico_own_policy_findings(decl, kconf, feats)
            expect("every release library and every pico library that carries TLS runs each policy it "
                   "carries at zenoh-pico's own value, and the release's build runs the TLS one at "
                   "its default, which its environment need not state as the build carries its code",
                   set(RELEASE_PICO_PROFILES) < set(holding)
                   and {"host-peer-ext", "host-peer-all", "host-peer-all-st"} <= set(holding)
                   and all(found == [] for found in holding.values())
                   and SECURE_LINK_CAPABILITY in release_feats
                   and decl["caps"][SECURE_LINK_CAPABILITY].get("provided_by")
                   and not any(line.startswith("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED=")
                               for line in resolved_build(decl, "pico", release_kconf)[1]))
            release_env = resolved_build(decl, "pico", release_kconf)[1]
            built_only = [(q, own_defaults(q)["zenoh"]) for q in decl["policies"]
                          if q["binding"] == BUILD_BINDING and "zenoh" in own_defaults(q)]
            expect("the release's build runs each policy only the build decides at its default, "
                   "zenoh-pico's own value, with zenoh's left out, so it holds that value alone",
                   built_only != []
                   and all(f"{policy_allows_symbol(q, own)}=off" in release_env
                           and not any(line.startswith(f"{q['kconfig']}=") for line in release_env)
                           for q, own in built_only))
            unrefusing = preset(d, "unrefusing.conf", release.read_text(encoding="utf-8").replace(
                "CONFIG_WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED=y\n",
                "CONFIG_WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED=n\n"), "")
            unrefusing_kconf = resolve([unrefusing])
            expect("a library that carries TLS and takes a dial's empty roots for the public "
                   "authorities is found, a release's or not",
                   pico_own_policy_findings(decl, unrefusing_kconf, release_feats)
                   == ["policy tls-empty-roots-refused is off in this library and on in "
                       "zenoh-pico's own build"]
                   and holds_pico_own_policies("unrefusing", release_feats)
                   and not holds_pico_own_policies("host-peer", ["peer"]))
            # The library that turns the TLS policy off its default: its environment states it.
            core_policies = {name: text for name, text in env_of_lines(resolved_build(
                decl, "pico", unrefusing_kconf)[1]).items() if name.startswith("WZ_POLICY_")}
            unlinked = env_of_lines(linked_policy_env(decl, unrefusing_kconf, set()))
            linked = env_of_lines(linked_policy_env(decl, unrefusing_kconf, {"tls-empty-roots-refused"}))
            expect("a crate that links the session core for itself is told each policy it carries at the "
                   "configuration's value and nothing of one whose code it has not",
                   core_policies.get("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED") == "off"
                   and "WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED" not in unlinked
                   and linked.get("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED") == "off"
                   and linked_route_findings(decl, unrefusing_kconf, set(), unlinked) == []
                   and linked_route_findings(decl, unrefusing_kconf, {"tls-empty-roots-refused"}, linked)
                   == [])
            expect("a statement of the TLS policy's value that runs its code, given to a crate without "
                   "the TLS code, is found as its build refuses it, and one that leaves out a value the "
                   "crate carries is found",
                   any("tls-empty-roots-refused" in f and "outside the domain" in f
                       for f in linked_route_findings(decl, release_kconf, set(),
                                                      {"WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED": "on"}))
                   and linked_route_findings(decl, unrefusing_kconf, {"tls-empty-roots-refused"},
                                             unlinked)
                   == ["policy tls-empty-roots-refused is off in the configuration and on in the build "
                       "of a crate that links the session core for itself"])
            try:
                linked_session_core("wz-capi-pico", [])
                stands_in = False
            except ValueError as exc:
                stands_in = "original-zenoh-pico" in str(exc)
            expect("a crate's test built under a library's configuration is given the library's limits "
                   "and only the policies its own session core carries, so a value the library states "
                   "of a capability the crate lacks never reaches its build",
                   (lambda env: "WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED" not in env
                    and core_policies.get("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED") == "off"
                    and {k: v for k, v in env.items() if k.startswith("WZ_LIMIT_")}
                    == {k: v for k, v in env_of_lines(resolved_build(decl, "pico", unrefusing_kconf)[1]).items()
                        if k.startswith("WZ_LIMIT_")})(
                       env_of_lines(linked_build_env(decl, unrefusing_kconf, "wz-runtime-coop",
                                                     ["app-link"]))))
            # The mode as Layer C1nh runs it prints what the function gives: a mode the count of modes
            # left out answered with the usage text and failed the lane.
            linked_run = subprocess.run(
                [sys.executable, __file__, "--resolve-linked-env", "pico", "wz-runtime-coop", "app-link",
                 str(release)], capture_output=True, text=True, check=False)
            expect("the linked environment's mode prints what its function gives",
                   (linked_run.returncode, linked_run.stdout)
                   == (0, "".join(f"{line}\n" for line in linked_build_env(
                       decl, release_kconf, "wz-runtime-coop", ["app-link"]))))
            expect("a linked crate carries what its features reach of the session core, and one that "
                   "stands in for an original is refused",
                   linked_session_core("wz-capi-pico-ext", []) == set() and stands_in)
            zenoh_kconf = resolve([], original="zenoh")
            zenoh_env = env_of_lines(resolved_build(decl, "core", zenoh_kconf)[1])
            coop_carries = stand_in_session_core("wz-zenoh", ["engine-coop"], "zenoh")
            coop_env = env_of_lines(stand_in_build_env(decl, zenoh_kconf, "core", "wz-zenoh", ["engine-coop"]))
            policy_names = {pol["kconfig"]: pol for pol in decl["policies"]}
            policy_names.update({policy_allows_symbol(pol, v): pol for pol in decl["policies"]
                                 for v in policy_values(pol)})

            def carried_by_coop(name: str) -> bool:
                pol = policy_names[name]
                return "capability" not in pol or pol["capability"] in coop_carries

            def carried_by_both(name: str) -> bool:
                pol = policy_names[name]
                return carried_by_coop(name) and (
                    "capability" not in pol
                    or zenoh_kconf.syms[policy_carrier_symbol(decl, pol)].tri_value == 2)

            # A policy the crate carries and the preset does not is held to the preset's domain, its
            # upstream value alone, which the ABI's build, without the code, is never told.
            expect("the original's crate on another engine is given the preset's limits and, of its "
                   "policies, the lines of each both builds carry as the ABI's build states them, "
                   "and none of one whose code it has not",
                   {k: v for k, v in coop_env.items() if k.startswith("WZ_LIMIT_")}
                   == {k: v for k, v in zenoh_env.items() if k.startswith("WZ_LIMIT_")}
                   and all(carried_by_coop(k) for k in coop_env if k in policy_names)
                   and {k: v for k, v in zenoh_env.items() if k in policy_names and carried_by_both(k)}
                   == {k: v for k, v in coop_env.items() if k in policy_names and carried_by_both(k)}
                   and all(k != policy_names[k]["kconfig"] and v == "off"
                           and k != policy_allows_symbol(policy_names[k], policy_names[k]["default"])
                           for k, v in coop_env.items() if k in policy_names and not carried_by_both(k)))
            try:
                stand_in_build_env(decl, zenoh_kconf, "core", "wz-runtime-coop", ["app-link"])
                not_standing_in = False
            except PresetError as exc:
                not_standing_in = "original-zenoh" in str(exc)
            expect("a crate that does not turn on the original's feature of the session core stands in "
                   "for no original and is refused", not_standing_in)
            stand_in_run = subprocess.run(
                [sys.executable, __file__, "--resolve-stand-in-env", "core", "wz-zenoh", "engine-coop"],
                capture_output=True, text=True, check=False)
            expect("the stand-in environment's mode prints what its function gives",
                   (stand_in_run.returncode, stand_in_run.stdout)
                   == (0, "".join(f"{line}\n" for line in stand_in_build_env(
                       decl, zenoh_kconf, "core", "wz-zenoh", ["engine-coop"]))))
            # The cooperative arm of pico-compare's Rust examples builds the family's zenoh with its
            # default moved to that engine, transports and all (`parity_stand_in_env`), under this
            # environment. Red when it states a policy of code that build does not carry: Cargo takes
            # no weak edge (`x?/f`) into a crate the build leaves out, and a default stated outside
            # the build's domain stops it (`default_is_allowed` of the generated module).
            import z8_upstream_suite

            examples_coop = z8_upstream_suite.examples_zenoh_features("coop")
            examples_env = env_of_lines(stand_in_build_env(decl, zenoh_kconf, "core", "wz-zenoh", examples_coop))
            expect("the cooperative examples arm is stated no policy whose code its build does not carry",
                   "WZ_POLICY_SCOUT_WILDCARD_ASK" not in examples_env
                   and "WZ_POLICY_TLS_MATERIAL_AT_LINK" not in examples_env)
            examples_carries = stand_in_session_core("wz-zenoh", examples_coop, "zenoh")
            over_read = {f.removeprefix(CARRIER_FEATURE_PREFIX) for of, f in reached_features(
                "wz-zenoh", ["", *examples_coop]) if of == SESSION_CORE and f.startswith(CARRIER_FEATURE_PREFIX)}
            over_findings = stand_in_domain_findings(
                decl, "core", examples_carries,
                env_of_lines(carried_build_env(decl, zenoh_kconf, "core", over_read)))
            expect("an environment read from the over-read graph is found where the build it is given "
                   "stops: each policy it states of code the build lacks, with its default outside",
                   stand_in_domain_findings(decl, "core", examples_carries, examples_env) == []
                   and sorted(f.split(":", 1)[0] for f in over_findings)
                   == ["policy scout-wildcard-ask", "policy tls-material-at-link"]
                   and all("outside the domain" in f for f in over_findings))
            expect("a default its own allowance leaves out is found",
                   any(f.startswith("policy scout-wildcard-ask:") for f in stand_in_domain_findings(
                       decl, "core", examples_carries | {"scout-wildcard-ask"},
                       {**examples_env, "WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_OFF": "off"})))
            expect("every stand-in build a lane resolves keeps each policy's default in its domain",
                   stand_in_build_findings(decl) == [])
            shipped_args, shipped_env = build_of(decl, "pico", [])
            expect("a build of the pico ABI that names no preset is its defconfig's: the "
                   "arguments --resolve-features gives it and every pico preset limit",
                   shipped_args == cargo_args_of(resolved_features(
                       decl, "pico", resolve([], original="zenoh-pico"))).split()
                   and {f"{declared[lid]['kconfig']}={value}"
                        for lid, value in limit_presets(decl["limits"]).items()
                        if value != declared[lid]["default"]} <= set(shipped_env))
            expect("each ABI's cargo default builds what its original's defconfig builds, and the "
                   "Kconfig's defaults alone are zenoh-pico's",
                   default_build_findings(decl) == [])
            pico_table = manifest_features(MANIFESTS["pico"])
            c_table = manifest_features(MANIFESTS["c"])
            wider = {**pico_table, "default": [*pico_table["default"], "advanced"]}
            expect("a cargo default with an extension the defconfig leaves off is named",
                   any("`advanced` on and the defconfig does not" in f
                       for f in default_build_findings(decl, {"pico": wider})))
            narrower = {**c_table, "default": [f for f in c_table["default"] if f != "local-subscriber"]}
            lost = default_build_findings(decl, {"c": narrower})
            expect("a cargo default without what the defconfig turns on is named, with the policy it "
                   "then runs otherwise",
                   any("`local-subscriber` on and the cargo default does not" in f for f in lost)
                   and any("policy local-subscriber" in f for f in lost))
            doors_args, _ = build_of(decl, "pico", [], ["device-requires"])

            def features_of(args: list[str]) -> set[str]:
                return set(args[args.index("--features") + 1].split(",")) if "--features" in args else set()

            expect("a capability turned on over a defconfig adds its features to that build",
                   "device-requires" in features_of(doors_args) - features_of(shipped_args)
                   and features_of(shipped_args) <= features_of(doors_args))
            try:
                build_of(decl, "pico", [], ["no-such-capability"])
                turned = None
            except PresetError as exc:
                turned = str(exc)
            expect(f"a capability the declaration does not have is refused ({turned})",
                   turned is not None and "no capability" in turned)
            carried = None
            for pol in decl["policies"]:
                if pol["kind"] != "bool" or pol["default"] == "on":
                    continue
                try:
                    _, policy_env = build_of(decl, "c", [preset(
                        d, "policy.conf", f"CONFIG_{pol['kconfig']}=y\n")])
                except PresetError:
                    continue
                carried = f"{pol['kconfig']}=on" in policy_env
                break
            expect("a policy a preset turns on reaches the build's environment with its limits",
                   carried is True)
            # The file of the session profiles a configuration names reaches the session core's
            # build as a path from the crate's directory, beside the limits and policies.
            profiles_rel = "configs/session-profiles/zenoh-pico-make.toml"
            profiled = preset(d, "profiled.conf", f'CONFIG_{SESSION_PROFILES_SYMBOL}="{profiles_rel}"\n',
                              f"# wz-preset: 1\n# catalog: {decl['catalog_version']}\n# base: zenoh-pico\n")
            _, profiled_env = build_of(decl, "pico", [profiled])
            expect("a configuration that names a file of session profiles hands the session core's "
                   "build its path from the crate's directory, and one that names none hands nothing",
                   f"{SESSION_PROFILES_SYMBOL}=../../{profiles_rel}" in profiled_env
                   and not any(line.startswith(f"{SESSION_PROFILES_SYMBOL}=") for line in shipped_env))
            profiled_features = resolved_features(decl, "pico", resolve([profiled]))
            expect("the file of session profiles states nothing of the build's own statement",
                   env_statement(decl, "pico", profiled_features, env_of_lines(profiled_env), {})
                   == env_statement(decl, "pico", profiled_features,
                                    env_of_lines([line for line in profiled_env
                                                  if not line.startswith(SESSION_PROFILES_SYMBOL)]), {}))
            expect("an absolute file of session profiles is handed to the build as it is",
                   session_profiles_env(str(ROOT / profiles_rel))
                   == [f"{SESSION_PROFILES_SYMBOL}={ROOT / profiles_rel}"])

            def profiles_refused(value: str) -> bool:
                try:
                    session_profiles_env(value)
                except PresetError as exc:
                    return value in str(exc)
                return False

            expect("a file of session profiles that is not there, or that leaves the repository, is "
                   "refused by name",
                   profiles_refused("configs/session-profiles/no-such.toml")
                   and profiles_refused("../session-profiles.toml"))
            expect("a file of session profiles named by a step up that comes back is taken",
                   not profiles_refused(f"configs/../{profiles_rel}"))
            profiles_dir = str(pathlib.PurePosixPath(profiles_rel).parent)
            expect("a directory of files of session profiles is handed to the build as a file is, and "
                   "one that holds no such file is refused by name",
                   session_profiles_env(profiles_dir)
                   == [f"{SESSION_PROFILES_SYMBOL}=../../{profiles_dir}"]
                   and not any(pathlib.Path(d).glob("*.toml"))
                   and profiles_refused(str(d)))
            slot_rel = "crates/wz-package-slot"
            slotted = preset(d, "slotted.conf", f'CONFIG_{PACKAGE_SLOT_SYMBOL}="{slot_rel}"\n',
                             f"# wz-preset: 1\n# catalog: {decl['catalog_version']}\n# base: zenoh-pico\n")
            slotted_args, slotted_env = build_of(decl, "pico", [slotted])
            unslotted_args, unslotted_env = build_of(decl, "pico", [preset(
                d, "unslotted.conf", "", f"# wz-preset: 1\n# catalog: {decl['catalog_version']}\n# base: zenoh-pico\n")])
            slot_patch = (f'patch."{(ROOT / slot_rel).as_uri()}".{PACKAGE_SLOT_CRATE}.path='
                          f'"{(ROOT / slot_rel).as_posix()}"')
            expect("a configuration that names a package's crate patches the slot with it by an absolute "
                   "path, changing nothing of the environment, and one that names none patches nothing",
                   slotted_args[-2:] == ["--config", slot_patch]
                   and slotted_args[:-2] == unslotted_args and slotted_env == unslotted_env
                   and "--config" not in unslotted_args and "--config" not in shipped_args)
            expect("an absolute package crate is patched in as it is",
                   package_slot_args(str(ROOT / slot_rel)) == ["--config", slot_patch])

            def slot_refused(value: str) -> bool:
                try:
                    package_slot_args(value)
                except PresetError as exc:
                    return value in str(exc)
                return False

            expect("a package crate that holds no Cargo.toml, or that leaves the repository, is refused "
                   "by name", slot_refused("docs") and slot_refused("../package-slot"))
            expect("no registered profile names a package's crate: a package hands its own",
                   all(resolved_package_slot(resolve([path])) == "" for path in sorted(PROFILES.glob("*.conf"))))
            expect("the release library names the session profiles of zenoh-pico's make build, and "
                   "its like-for-like twin, built at the numbers its sessions open at, names none",
                   resolved_session_profiles(resolve([PROFILES / "host-peer-ext-admin.conf"])) == profiles_rel
                   and resolved_session_profiles(resolve([PROFILES / "host-peer-ext-admin-st.conf"]))
                   == profiles_rel
                   and resolved_session_profiles(resolve([PROFILES / "host-peer-admin.conf"])) == "")
            resolved_doc = resolved_statement(decl, "c", resolve([first]),
                                              {"kind": "presets", "inputs": ["first.conf"]})
            expect("a preset's statement states the value its preset gives and the features "
                   "--resolve-features gives",
                   {x["id"]: x["value"] for x in resolved_doc["limits"]}["MAX_TASKS"] == 4
                   and {c["id"] for c in resolved_doc["capabilities"] if c["supported"]}
                   == set(features_for(decl, "c", resolved_caps(decl, resolve([first]))))
                   & {cid for cid in decl["order"] if "c" in caps[cid]["abis"]})
            for original, abi in BASE_ABI.items():
                expect(f"{original}'s own build states every policy at upstream's",
                       all(p["value"] == p["upstream"] for p in resolved_statement(
                           decl, abi, resolve([], original=original), {})["policies"]))
            expect("a preset that changes nothing resolves to its original's own default build",
                   original_differences(decl, "zenoh-c", resolve([preset(d, "empty.conf", "")])) == []
                   and env_of_lines(resolved_limit_env(decl, resolve([preset(d, "empty2.conf", "")])))
                   == bounded)
            expect("a preset that turns on what its original leaves off differs from the original",
                   any("advanced" in x for x in original_differences(
                       decl, "zenoh-c", resolve([preset(d, "adv.conf", "CONFIG_WZ_CAP_ADVANCED=y\n")]))))
            expect("presets of two originals are refused",
                   refused([preset(d, "c.conf", ""),
                            preset(d, "p.conf", "", head.replace("base: zenoh-c", "base: zenoh-pico"))],
                           "one original"))
            expect("each original's defconfig resolves to that original",
                   all(original_differences(decl, o, resolve([], original=o)) == [] for o in BASE_ABI))
            pico_head = head.replace("base: zenoh-c", "base: zenoh-pico")
            expect("a count of a run of expiries stated over zenoh-pico's own build, which counts no "
                   "run, is refused",
                   refused([preset(d, "count.conf", "CONFIG_WZ_LIMIT_TX_EXPIRY_CLOSE_AFTER=3\n",
                                   pico_head)],
                           "WZ_LIMIT_TX_EXPIRY_CLOSE_AFTER was assigned the value '3' but got the "
                           "value ''"))
            pico_own = resolve([], original="zenoh-pico")
            expect("zenoh-pico's own build states no count of a run of expiries to the environment, "
                   "and its statement holds the count's default",
                   not any(e.startswith("WZ_LIMIT_TX_EXPIRY_CLOSE_AFTER=")
                           for e in resolved_limit_env(decl, pico_own))
                   and {x["id"]: x["value"] for x in resolved_statement(
                       decl, "pico", pico_own, {})["limits"]}["TX_EXPIRY_CLOSE_AFTER"] == 0)
            # The program transport's bound is derived from the two batches: zenoh-pico's own
            # build holds one batch of 2,048 and its two length bytes, a build that widens a batch
            # gets the bound that batch needs with nothing stated, and one that states the bound
            # under it is refused.
            queue_env = "WZ_LIMIT_APP_LINK_QUEUE_BYTES"

            def queue_of(kconf) -> int:
                return resolved_limit(kconf, next(lim for lim in decl["limits"]
                                                  if lim["kconfig"] == queue_env))

            wide = "CONFIG_WZ_LIMIT_PICO_UNICAST_BATCH_BYTES=65535\n" \
                   "CONFIG_WZ_LIMIT_PICO_MULTICAST_BATCH_BYTES=8192\n"
            expect("zenoh-pico's own build bounds a program's link by one batch and its length",
                   queue_of(pico_own) == 2050)
            expect("a build that widens the batches and states no bound gets one batch of the "
                   "widest and its length, in its environment",
                   queue_of(resolve([preset(d, "wide.conf", wide, pico_head)])) == 65537
                   and f"{queue_env}=65537" in resolved_limit_env(
                       decl, resolve([preset(d, "wide2.conf", wide, pico_head)])))
            expect("a group's batch alone widened raises the bound to it",
                   queue_of(resolve([preset(
                       d, "group.conf", "CONFIG_WZ_LIMIT_PICO_MULTICAST_BATCH_BYTES=8192\n",
                       pico_head)])) == 8194)
            expect("a bound stated under the batches it carries is refused by name",
                   refused([preset(d, "short.conf", wide + "CONFIG_WZ_LIMIT_APP_LINK_QUEUE_BYTES=2050\n",
                                   pico_head)],
                           "WZ_LIMIT_APP_LINK_QUEUE_BYTES is stated as 2050, under 65537"))
            expect("a bound stated at or over its floor is kept",
                   queue_of(resolve([preset(d, "over.conf", wide
                                            + "CONFIG_WZ_LIMIT_APP_LINK_QUEUE_BYTES=70000\n",
                                            pico_head)])) == 70000)
            expect("the release profile's bound is one batch of its widest and its length",
                   queue_of(resolve([PACKAGE_PICO_PROFILE])) == 65537)
            # The emitted tree of the global sample, read by the interpreter: the default option
            # leaves the off capability off, and the option that implies it turns it on.
            tree = d / "tree"
            tree.mkdir()
            for name, emit in (("Kconfig", emit_kconfig_root), ("Kconfig.axes", emit_kconfig_axes),
                               ("Kconfig.capabilities", emit_kconfig_capabilities),
                               ("Kconfig.limits", emit_kconfig_limits)):
                (tree / name).write_text(emit(gdecl), encoding="utf-8")
            kconf = kconfiglib_module().Kconfig(str(tree / "Kconfig"), warn_to_stderr=False)
            off_by_default = kconf.syms["WZ_CAP_B"].tri_value == 0
            kconf.syms["WZ_MODE_P"].set_value(2)
            expect("the interpreter reads the global axes, and an option turns on what it implies",
                   off_by_default and kconf.syms["WZ_CAP_B"].tri_value == 2
                   and kconf.warnings == [])
            # The same tree with the two sample policies: each resolves to upstream's behaviour
            # until a fragment says otherwise, and only a departure reaches the environment.
            wpdecl = decl_of(read_decl_toml(with_global + POLICY_SAMPLE))
            ptree = d / "ptree"
            ptree.mkdir()
            for name, emit in (("Kconfig", emit_kconfig_root), ("Kconfig.axes", emit_kconfig_axes),
                               ("Kconfig.capabilities", emit_kconfig_capabilities),
                               ("Kconfig.limits", emit_kconfig_limits),
                               ("Kconfig.policies", emit_kconfig_policies)):
                (ptree / name).write_text(emit(wpdecl), encoding="utf-8")

            def policy_tree(*assigned: str):
                frag = d / "policy.conf"
                frag.write_text("".join(f"{a}\n" for a in assigned), encoding="utf-8")
                tree_conf = kconfiglib_module().Kconfig(str(ptree / "Kconfig"), warn_to_stderr=False)
                tree_conf.load_config(str(frag), replace=False)
                return tree_conf

            expect("a policy no fragment names resolves to upstream's behaviour",
                   [resolved_policy(policy_tree(), p) for p in wpdecl["policies"]] == ["os-default", "off"]
                   and resolved_policy_env(wpdecl, policy_tree(), "pico", []) == [])
            departed = policy_tree("CONFIG_WZ_POLICY_WIRE_MODE_OFF=y", "CONFIG_WZ_POLICY_EAGER_FLUSH=y")
            expect("a policy set off upstream's behaviour reaches the environment",
                   resolved_policy_env(wpdecl, departed, "pico", [])
                   == ["WZ_POLICY_WIRE_MODE=off", "WZ_POLICY_EAGER_FLUSH=on"])
            # The domain each policy is left with: every value until a fragment turns an
            # allowance off, and never without the policy's chosen value.
            peager = next(p for p in wpdecl["policies"] if p["id"] == "eager-flush")
            pmode = next(p for p in wpdecl["policies"] if p["id"] == "wire-mode")
            expect("a configuration that narrows nothing allows every value",
                   resolved_policy_domain(policy_tree(), peager) == ["off", "on"]
                   and resolved_policy_domain(policy_tree(), pmode) == ["os-default", "on", "off"])
            narrowed = policy_tree("CONFIG_WZ_POLICY_EAGER_FLUSH_ALLOWS_ON=n",
                                   "CONFIG_WZ_POLICY_WIRE_MODE_ALLOWS_ON=n")
            expect("an allowance turned off leaves the value out and reaches the environment",
                   resolved_policy_domain(narrowed, peager) == ["off"]
                   and resolved_policy_env(wpdecl, narrowed, "pico", [])
                   == ["WZ_POLICY_WIRE_MODE_ALLOWS_ON=off", "WZ_POLICY_EAGER_FLUSH_ALLOWS_ON=off"])
            widened = policy_tree("CONFIG_WZ_POLICY_EAGER_FLUSH_ALLOWS_ON=y")
            expect("an allowance a fragment assigns reaches the environment as on, for a target "
                   "with no operating system",
                   resolved_policy_domain(widened, peager) == ["off", "on"]
                   and resolved_policy_env(wpdecl, widened, "pico", []) == ["WZ_POLICY_EAGER_FLUSH_ALLOWS_ON=on"])
            pinned = policy_tree("CONFIG_WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF=n")
            expect("the chosen default's allowance has no prompt, so turning it off does not take",
                   resolved_policy_domain(pinned, peager) == ["off", "on"]
                   and pinned.syms["WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF"].user_value == 0)
            turned = policy_tree("CONFIG_WZ_POLICY_EAGER_FLUSH=y",
                                 "CONFIG_WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF=n",
                                 "CONFIG_WZ_POLICY_WIRE_MODE_OFF=y",
                                 "CONFIG_WZ_POLICY_WIRE_MODE_ALLOWS_OS_DEFAULT=n")
            expect("a policy turned off upstream's value may leave upstream's value out of its domain",
                   resolved_policy_domain(turned, peager) == ["on"]
                   and resolved_policy_domain(turned, pmode) == ["on", "off"]
                   and resolved_policy_env(wpdecl, turned, "pico", [])
                   == ["WZ_POLICY_WIRE_MODE=off", "WZ_POLICY_WIRE_MODE_ALLOWS_OS_DEFAULT=off",
                       "WZ_POLICY_EAGER_FLUSH=on", "WZ_POLICY_EAGER_FLUSH_ALLOWS_OFF=off"])
            # A policy whose value `package` the configuration asks for, or leaves as it is.
            kdecl = decl_of(read_decl_toml((with_global + POLICY_SAMPLE).replace(
                'choices = ["os-default", "on", "off"]\n',
                'choices = ["os-default", "package"]\npackage_item = "WIRE_MODE"\n')))
            ktree = d / "ktree"
            ktree.mkdir()
            for name, emit in (("Kconfig", emit_kconfig_root), ("Kconfig.axes", emit_kconfig_axes),
                               ("Kconfig.capabilities", emit_kconfig_capabilities),
                               ("Kconfig.limits", emit_kconfig_limits),
                               ("Kconfig.policies", emit_kconfig_policies)):
                (ktree / name).write_text(emit(kdecl), encoding="utf-8")

            def package_env(*assigned: str) -> list[str]:
                frag = d / "package.conf"
                frag.write_text("".join(f"{a}\n" for a in assigned), encoding="utf-8")
                tree_conf = kconfiglib_module().Kconfig(str(ktree / "Kconfig"), warn_to_stderr=False)
                tree_conf.load_config(str(frag), replace=False)
                return resolved_policy_env(kdecl, tree_conf, "pico", [])

            expect("a configuration states `package` to the build only where it asks for it: nothing "
                   "unasked, its allowance where a session may take it, the value where it is chosen",
                   package_env() == []
                   and package_env("CONFIG_WZ_POLICY_WIRE_MODE_ALLOWS_PACKAGE=y")
                   == ["WZ_POLICY_WIRE_MODE_ALLOWS_PACKAGE=on"]
                   and package_env("CONFIG_WZ_POLICY_WIRE_MODE_PACKAGE=y") == ["WZ_POLICY_WIRE_MODE=package"])
            expect("an original's build with a policy on is not that original's",
                   any("policy eager-flush" in x for x in original_differences(wpdecl, "zenoh-c", departed)))
            # A policy that turns on what capability b carries: off, and stated nowhere, while b is
            # off; on by default once the option that implies b is chosen, since nothing in the
            # sample selects a policy after the build; and off again where a fragment says so.
            cwdecl = decl_of(read_decl_toml((with_global + POLICY_SAMPLE).replace(
                'kconfig = "WZ_POLICY_EAGER_FLUSH"\n',
                'kconfig = "WZ_POLICY_EAGER_FLUSH"\ncapability = "b"\n')))
            cwtree = d / "cwtree"
            cwtree.mkdir()
            for name, emit in (("Kconfig", emit_kconfig_root), ("Kconfig.axes", emit_kconfig_axes),
                               ("Kconfig.capabilities", emit_kconfig_capabilities),
                               ("Kconfig.limits", emit_kconfig_limits),
                               ("Kconfig.policies", emit_kconfig_policies)):
                (cwtree / name).write_text(emit(cwdecl), encoding="utf-8")

            def carried_tree(*assigned: str):
                frag = d / "carried.conf"
                frag.write_text("".join(f"{a}\n" for a in assigned), encoding="utf-8")
                tree_conf = kconfiglib_module().Kconfig(str(cwtree / "Kconfig"), warn_to_stderr=False)
                tree_conf.load_config(str(frag), replace=False)
                return tree_conf

            cweager = next(p for p in cwdecl["policies"] if p["id"] == "eager-flush")
            without = carried_tree()
            expect("a carried policy is off, allows upstream's value alone and states nothing while "
                   "its capability is off",
                   resolved_policy(without, cweager) == "off"
                   and resolved_policy_domain(without, cweager) == ["off"]
                   and resolved_policy_env(cwdecl, without, "pico", []) == []
                   and without.warnings == [])
            chosen = carried_tree("CONFIG_WZ_MODE_P=y")
            expect("a carried policy defaults on once its capability is selected where nothing "
                   "selects a policy after the build, and reaches the environment",
                   resolved_policy(chosen, cweager) == "on"
                   and resolved_policy_domain(chosen, cweager) == ["off", "on"]
                   and resolved_policy_env(cwdecl, chosen, "pico", ["b"]) == ["WZ_POLICY_EAGER_FLUSH=on"])
            ccdecl = decl_of(read_decl_toml((with_global + POLICY_SAMPLE).replace(
                'kconfig = "WZ_POLICY_WIRE_MODE"\n',
                'kconfig = "WZ_POLICY_WIRE_MODE"\ncapability = "b"\n')))
            cctree = d / "cctree"
            cctree.mkdir()
            for name, emit in (("Kconfig", emit_kconfig_root), ("Kconfig.axes", emit_kconfig_axes),
                               ("Kconfig.capabilities", emit_kconfig_capabilities),
                               ("Kconfig.limits", emit_kconfig_limits),
                               ("Kconfig.policies", emit_kconfig_policies)):
                (cctree / name).write_text(emit(ccdecl), encoding="utf-8")
            ccwire = next(p for p in ccdecl["policies"] if p["id"] == "wire-mode")

            def choice_tree(*assigned: str):
                frag = d / "choice.conf"
                frag.write_text("".join(f"{a}\n" for a in assigned), encoding="utf-8")
                tree_conf = kconfiglib_module().Kconfig(str(cctree / "Kconfig"), warn_to_stderr=False)
                tree_conf.load_config(str(frag), replace=False)
                return tree_conf

            cchoice_off = choice_tree()
            expect("a carried choice is its first value and allows it alone while its capability is off",
                   resolved_policy(cchoice_off, ccwire) == "os-default"
                   and resolved_policy_domain(cchoice_off, ccwire) == ["os-default"])
            cchoice_on = choice_tree("CONFIG_WZ_MODE_P=y", "CONFIG_WZ_POLICY_WIRE_MODE_ON=y")
            expect("a carried choice takes another value once its capability is selected",
                   resolved_policy(cchoice_on, ccwire) == "on"
                   and resolved_policy_domain(cchoice_on, ccwire) == ["os-default", "on", "off"])
            declined = carried_tree("CONFIG_WZ_MODE_P=y", "CONFIG_WZ_POLICY_EAGER_FLUSH=n")
            expect("a fragment turns a carried policy off over the capability it carries",
                   resolved_policy(declined, cweager) == "off"
                   and resolved_policy_env(cwdecl, declined, "pico", ["b"]) == [])
            # The same policy with zenoh's own value on: a build of the core ABI that carries it
            # runs that value where its environment states none (`Domain::keeping`), so a
            # configuration that turns it off states the off, and the statement the configuration
            # gives is the one the build gives itself.
            owned_raw = read_decl_toml((with_global + POLICY_SAMPLE).replace(
                'kconfig = "WZ_POLICY_EAGER_FLUSH"\n',
                'kconfig = "WZ_POLICY_EAGER_FLUSH"\ncapability = "b"\n'))
            next(p for p in owned_raw["policy"]
                 if p["id"] == "eager-flush")[ORIGINAL_DEFAULT_KEY] = {"zenoh": "on"}
            owndecl = decl_of(owned_raw)
            owntree = d / "owntree"
            owntree.mkdir()
            for name, emit in (("Kconfig", emit_kconfig_root), ("Kconfig.axes", emit_kconfig_axes),
                               ("Kconfig.capabilities", emit_kconfig_capabilities),
                               ("Kconfig.limits", emit_kconfig_limits),
                               ("Kconfig.policies", emit_kconfig_policies)):
                (owntree / name).write_text(emit(owndecl), encoding="utf-8")

            def owned_tree(*assigned: str):
                frag = d / "owned.conf"
                frag.write_text("".join(f"{a}\n" for a in assigned), encoding="utf-8")
                tree_conf = kconfiglib_module().Kconfig(str(owntree / "Kconfig"), warn_to_stderr=False)
                tree_conf.load_config(str(frag), replace=False)
                return tree_conf

            turned_off = owned_tree("CONFIG_WZ_MODE_P=y", "CONFIG_WZ_POLICY_EAGER_FLUSH=n")
            off_env = resolved_policy_env(owndecl, turned_off, "core", ["b"])
            expect("a configuration that turns a carried policy off where the build would run its "
                   "original's own value states the off, and its statement is the build's",
                   off_env == ["WZ_POLICY_EAGER_FLUSH=off"]
                   and statement_route_findings(owndecl, "core", ["b"], turned_off,
                                                env_of_lines(off_env)) == [])
            expect("a build left to run another value than its configuration's is told by name",
                   statement_route_findings(owndecl, "core", ["b"], turned_off, {})
                   == ["policy eager-flush is off in the configuration's statement and on in the "
                       "one its build gives itself"])
            expect("a configuration at the own value states it, and one without the capability "
                   "states nothing",
                   resolved_policy_env(owndecl, owned_tree("CONFIG_WZ_MODE_P=y"), "core", ["b"])
                   == ["WZ_POLICY_EAGER_FLUSH=on"]
                   and resolved_policy_env(owndecl, owned_tree(), "core", []) == [])
    # Red if a mode prints other than its function gives, an engine between a mode and its words is
    # not read, or a run of no mode, two modes, an engine alone or the wrong words is not refused.
    def mode(*words: str) -> tuple[int, str]:
        done = subprocess.run([sys.executable, __file__, *words], capture_output=True, text=True, check=False)
        return done.returncode, done.stdout

    expect("a mode prints what its function gives",
           mode("--build-cargo-args", "coop", "app-transport")
           == (0, build_cargo_args("coop", ["app-transport"], pico_table) + "\n"))
    try:
        coop_header = (0, pico_config_header(decl, pico_build_features("coop", ["query", "queryable"], pico_table),
                                             dict(os.environ)))
    except (OSError, ValueError):
        coop_header = (1, "")
    expect("an engine between a mode and its words is read",
           mode("--pico-config-h", "--engine", "coop", "query,queryable") == coop_header)
    expect("a run of no mode, two modes, an engine alone or the wrong words is refused",
           [mode()[0], mode("--check", "--write")[0], mode("--engine", "coop")[0], mode("--check", "x")[0],
            mode("--emit", "no-such-file")[0], mode("--build-cargo-args")[0],
            mode("--resolve-build", "no-such-abi")[0]] == [2] * 7)
    # Red if an output only printed is written into the tree again, or `--emit` no longer prints it.
    expect("an output `--emit` prints for its reader is written by no `--write`, and is printed",
           not set(EMITTED) & set(generated_files(decl))
           and mode("--emit", "statement-vectors") == (0, emit_statement_vectors(decl))
           and mode("--emit", "statement-vectors", "x")[0] == 2)
    # Red if the check does not see a package fixture that drifted from the declaration, or the
    # write does not make the corpus current.
    import tempfile
    with tempfile.TemporaryDirectory(prefix="wz-config-fixtures-") as fixture_work:
        corpus = pathlib.Path(fixture_work) / "corpus"
        write_package_fixtures(decl, corpus)
        expect("the package fixtures the write makes are current", package_fixture_findings(decl, corpus) == [])
        drifted = next(corpus.glob("synthetic/*/include/zenoh-pico/config.h"))
        drifted.write_text(drifted.read_text(encoding="utf-8") + "#define WZ_DRIFT 1\n", encoding="utf-8")
        expect("a package fixture that drifted from the declaration is a finding of the check",
               any("config.h" in f and f.startswith("package fixtures: ")
                   for f in package_fixture_findings(decl, corpus)))
        write_package_fixtures(decl, corpus)
        expect("the write makes a drifted corpus current again", package_fixture_findings(decl, corpus) == [])
    print(f"  wz-config selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def usage() -> int:
    print(__doc__, file=sys.stderr)
    return 2


#: The modes of a run, each a flag of its own; exactly one is given. `--engine` is no mode: it
#: names the engine of a pico build for the modes that read one.
MODE_FLAGS = (
    "--check", "--selftest", "--write", "--emit", "--features", "--check-presets",
    "--check-equivalence", "--resolve-build", "--resolve-features", "--env", "--drop-in-features",
    "--default-on-engine", "--drop-in-forms", "--original-features", "--original-env", "--resolve-env",
    "--resolve-linked-env", "--resolve-stand-in-env", "--resolve-conformance-statement", "--original-conformance-statement",
    "--conformance-statement", "--bench-engine", "--print-preset-features", "--build-cargo-args",
    "--bench-cargo-args", "--bench-config-h", "--pico-config-h", "--pico-arm-options",
    "--pico-arm-features", "--static-key-ids",
)


def main() -> int:
    # Each mode is a flag of its own and its operands are words, so that a run given one mode
    # reaches that mode's branch of the one chain below alone, and is keyed by what it reads.
    ap = argparse.ArgumentParser(add_help=False)
    # The modes are declared and counted from one table, so a mode the parser takes is one the
    # count of modes reads: a flag declared and left out of the count read as no mode at all.
    for flag in MODE_FLAGS:
        ap.add_argument(flag, action="store_true")
    ap.add_argument("--engine", action="store_true")
    ap.add_argument("words", nargs="*")
    args = ap.parse_intermixed_args()
    w = args.words
    modes = [getattr(args, flag[2:].replace("-", "_")) for flag in MODE_FLAGS]
    # `--engine` names the engine of a pico build and is no mode of its own.
    if sum(modes) != 1 or (args.engine and not (args.features or args.conformance_statement
                                                or args.pico_config_h)):
        return usage()
    if args.check:
        return usage() if w else cmd_check()
    elif args.selftest:
        return usage() if w else cmd_selftest()
    elif args.write:
        return usage() if w else cmd_write()
    elif args.emit:
        if len(w) != 1:
            return usage()
        if w[0] in EMITTED:
            sys.stdout.write(EMITTED[w[0]](load_decl()))
            return 0
        files = generated_files(load_decl())
        if w[0] not in files:
            return usage()
        sys.stdout.write(files[w[0]][1])
        return 0
    elif args.static_key_ids:
        if len(w) != 1:
            return usage()
        try:
            listed = pathlib.Path(w[0])
            sys.stdout.write(emit_static_key_ids(
                read_static_key_list(listed.read_text(encoding="utf-8"), w[0]), listed.name))
        except (OSError, ValueError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.pico_arm_options or args.pico_arm_features:
        if len(w) != (1 if args.pico_arm_options else 2):
            return usage()
        try:
            arms = pico_header_arms(PICO_HEADER_ARMS.read_text(encoding="utf-8"))
            if w[0] not in arms.options:
                raise ValueError(f"{PICO_HEADER_ARMS.relative_to(ROOT)} declares no arm {w[0]!r}")
            if args.pico_arm_options:
                for name, value in sorted(arms.options[w[0]].items()):
                    print(f"-D{name}={value}")
            else:
                print(pico_arm_lib_features(load_decl(), pathlib.Path(w[1]).read_text(encoding="utf-8"),
                                            arms.channel.get(w[0])))
        except (OSError, ValueError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.features:
        if args.engine:
            if len(w) != 3 or w[0] != "pico" or w[1] not in PICO_ENGINES:
                return usage()
            path = w[2]
            decl = load_decl()
            text = pathlib.Path(path).read_text(encoding="utf-8")
            conflicts = pico_header_conflicts(decl, "pico", text)
            for conflict in conflicts:
                print(f"  wz-config FAIL: {path}: {conflict}", file=sys.stderr)
            if conflicts:
                return 1
            print("--no-default-features --features " + ",".join(pico_header_cargo_features(decl, text)))
            return 0
        if len(w) != 2 or w[0] not in ABIS:
            return usage()
        decl = load_decl()
        text = pathlib.Path(w[1]).read_text(encoding="utf-8")
        conflicts = pico_header_conflicts(decl, w[0], text)
        for conflict in conflicts:
            print(f"  wz-config FAIL: {w[1]}: {conflict}", file=sys.stderr)
        if conflicts:
            return 1
        print(cargo_args(decl, w[0], read_config(decl, text)))
        return 0
    elif args.check_presets:
        return usage() if w else cmd_check_presets()
    elif args.check_equivalence:
        return usage() if w else cmd_check_equivalence()
    elif args.resolve_build:
        if not w or w[0] not in ABIS:
            return usage()
        # The whole build in one answer: the cargo arguments on the first line, then one
        # `NAME=value` line for each limit and policy, as `build_of` gives them.
        decl = load_decl()
        try:
            cargo, env = build_of(decl, w[0], [pathlib.Path(p) for p in w[1:]])
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        print(" ".join(cargo))
        for line in env:
            print(line)
        return 0
    elif args.resolve_linked_env:
        if len(w) < 3 or w[0] not in ABIS:
            return usage()
        # The environment of a crate built beside the build --resolve-build names, which links the
        # session core for itself: the build's limits and the policies that crate carries.
        decl = load_decl()
        crate, features = w[1], [f for f in w[2].split(",") if f]
        try:
            kconf = configuration_of(w[0], [pathlib.Path(p) for p in w[3:]])
            env = linked_build_env(decl, kconf, crate, features)
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        for line in env:
            print(line)
        return 0
    elif args.resolve_stand_in_env:
        if len(w) < 3 or w[0] not in ABIS:
            return usage()
        # The environment of the original's crate built on another engine than the ABI's own build,
        # under the build --resolve-build names: its limits and the policies that crate carries.
        decl = load_decl()
        crate, features = w[1], [f for f in w[2].split(",") if f]
        try:
            kconf = configuration_of(w[0], [pathlib.Path(p) for p in w[3:]])
            env = stand_in_build_env(decl, kconf, w[0], crate, features)
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        for line in env:
            print(line)
        return 0
    elif args.resolve_features:
        if len(w) < 2 or w[0] not in ABIS:
            return usage()
        decl = load_decl()
        try:
            kconf = resolve([pathlib.Path(p) for p in w[1:]])
            feats = resolved_features(decl, w[0], kconf)
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        print(cargo_args_of(feats))
        return 0
    elif args.env:
        if len(w) != 2 or w[0] != "pico":
            return usage()
        # The numbers a pico `config.h` states for its value switches, as the environment of the
        # cargo build of the drop-in; the capabilities of the same header are the --features
        # mode's.
        decl = load_decl()
        macros = pico_value_macros(PICO_CONFIG_IN.read_text(encoding="utf-8"))
        lines, problems = pico_value_env(decl, pathlib.Path(w[1]).read_text(encoding="utf-8"), macros)
        for problem in problems:
            print(f"  wz-config FAIL: {w[1]}: {problem}", file=sys.stderr)
        if problems:
            return 1
        for line in lines:
            print(line)
        return 0
    elif args.drop_in_features:
        if len(w) != 2 or w[0] != "c":
            return usage()
        # The canonical rule a consumer that builds the zenoh-c drop-in for its installed
        # zenoh-c calls, rather than keeping a copy of it.
        decl = load_decl()
        print(drop_in_features(decl, pathlib.Path(w[1]).read_text(encoding="utf-8")))
        return 0
    elif args.drop_in_forms:
        if w != ["c"]:
            return usage()
        # Every build a header can select, one a line: its name, a tab, its cargo arguments.
        for name, cargo in drop_in_forms(load_decl(), manifest_features(MANIFESTS["c"])):
            print(f"{name}\t{cargo}")
        return 0
    elif args.default_on_engine:
        if len(w) != 2 or w[0] != "c":
            return usage()
        try:
            print(cargo_args_of(default_on_engine(manifest_features(MANIFESTS["c"]), w[1])))
        except PresetError as e:
            print(f"wz-config: {e}", file=sys.stderr)
            return 1
        return 0
    elif args.original_features:
        if len(w) != 1 or w[0] not in BASE_ABI:
            return usage()
        # An upstream original's own default build: its defconfig alone, resolved strictly, as the
        # cargo arguments of the ABI it is built through. A lane compares this with the build its
        # interop legs link. It never skips: the lane that asks provisions the interpreter.
        try:
            print(cargo_args_of(original_features(w[0])))
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.original_env:
        if len(w) != 1 or w[0] not in BASE_ABI:
            return usage()
        # The half of an original's build that cargo arguments cannot carry: the limits and
        # policies its defconfig sets, as --resolve-env prints a preset's. A build of
        # --original-features alone is the defconfig's capabilities at the host defaults of every
        # build constant, which the defconfig's conformance statement does not describe.
        try:
            _, lines = build_of(load_decl(), BASE_ABI[w[0]], [])
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        for line in lines:
            print(line)
        return 0
    elif args.resolve_env:
        if not w:
            return usage()
        decl = load_decl()
        paths = [pathlib.Path(p) for p in w]
        try:
            kconf = resolve(paths)
            # The build of the ABI the presets' original is built through, which `resolve` holds
            # to one: the values its build runs unstated are that original's own.
            base = preset_header(paths[0].read_text(encoding="utf-8"))["base"]
            _, lines = resolved_build(decl, BASE_ABI[base], kconf)
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        for line in lines:
            print(line)
        return 0
    elif args.resolve_conformance_statement:
        if len(w) < 2 or w[0] not in ABIS:
            return usage()
        # The conformance statement of the build --resolve-features and --resolve-env describe
        # for the same presets. The inputs are named by file name only: a statement travels
        # with the build, and a path of this machine means nothing where it is read.
        decl = load_decl()
        paths = [pathlib.Path(p) for p in w[1:]]
        try:
            kconf = resolve(paths)
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        print_statement(resolved_statement(
            decl, w[0], kconf, {"kind": "presets", "inputs": [p.name for p in paths]}))
        return 0
    elif args.original_conformance_statement:
        if len(w) != 1 or w[0] not in BASE_ABI:
            return usage()
        # An upstream original's own default build, stated through the ABI it is built through.
        decl = load_decl()
        try:
            kconf = resolve([], original=w[0])
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        print_statement(resolved_statement(
            decl, BASE_ABI[w[0]], kconf, {"kind": "original", "inputs": [w[0]]}))
        return 0
    elif args.conformance_statement:
        if w[:1] == ["c"] and len(w) == 2 and not args.engine:
            # The zenoh-c drop-in an installed zenoh_configure.h links: the build of
            # --drop-in-features c for the same header.
            decl = load_decl()
            header = pathlib.Path(w[1])
            print_statement(zenoh_c_header_statement(decl, header.read_text(encoding="utf-8"),
                                                     header.name))
            return 0
        coop = args.engine and w[:2] == ["pico", "coop"] and len(w) == 3
        if not (coop or (w[:1] == ["pico"] and len(w) == 2 and not args.engine)):
            return usage()
        # The pico drop-in a zenoh-pico config.h gives: the build of --features pico (with
        # --engine coop, of the cooperative engine) and --env pico for the same header.
        decl = load_decl()
        header = pathlib.Path(w[-1])
        macros = pico_value_macros(PICO_CONFIG_IN.read_text(encoding="utf-8"))
        doc, problems = pico_header_statement(
            decl, header.read_text(encoding="utf-8"), macros, header.name)
        for problem in problems:
            print(f"  wz-config FAIL: {header}: {problem}", file=sys.stderr)
        if doc is None:
            return 1
        print_statement(doc)
        return 0
    elif args.bench_engine:
        if len(w) > 1:
            return usage()
        try:
            print(bench_engine(w[0] if w else ""))
        except PresetError as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.print_preset_features:
        if len(w) not in (1, 2):
            return usage()
        try:
            print(preset_feature_list(w[0], w[1].split(",") if len(w) == 2 else [],
                                      manifest_features(MANIFESTS["pico"])))
        except KeyError as exc:
            print(f"  wz-config FAIL: {exc.args[0]}", file=sys.stderr)
            return 1
        except (ValueError, OSError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.build_cargo_args:
        if len(w) not in (1, 2):
            return usage()
        try:
            print(build_cargo_args(w[0], w[1].split(",") if len(w) == 2 else [],
                                   manifest_features(MANIFESTS["pico"])))
        except KeyError as exc:
            print(f"  wz-config FAIL: {exc.args[0]}", file=sys.stderr)
            return 1
        except (ValueError, OSError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.bench_cargo_args:
        if len(w) not in (1, 2):
            return usage()
        try:
            print(bench_cargo_args(w[0], w[1].split(",") if len(w) == 2 else [],
                                   manifest_features(MANIFESTS["pico"])))
        except KeyError as exc:
            print(f"  wz-config FAIL: {exc.args[0]}", file=sys.stderr)
            return 1
        except (ValueError, OSError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        return 0
    elif args.bench_config_h:
        if len(w) not in (1, 2):
            return usage()
        try:
            decl = load_decl()
            asked = w[1].split(",") if len(w) == 2 else []
            enabled = preset_features(w[0], asked, manifest_features(MANIFESTS["pico"]), None, decl)
            header = pico_config_header(decl, enabled, dict(os.environ))
        except KeyError as exc:
            print(f"  wz-config FAIL: {exc.args[0]}", file=sys.stderr)
            return 1
        except (ValueError, OSError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        conflicts = pico_header_conflicts(decl, "pico", header)
        for conflict in conflicts:
            print(f"  wz-config FAIL: {w[0]}: {conflict}", file=sys.stderr)
        if conflicts:
            return 1
        sys.stdout.write(header)
        return 0
    else:
        coop_header = args.engine and len(w) == 2 and w[0] == "coop"
        if not (coop_header or (len(w) == 1 and not args.engine)):
            return usage()
        decl = load_decl()
        try:
            enabled = pico_build_features("coop" if coop_header else "default", w[-1].split(","),
                                          manifest_features(MANIFESTS["pico"]))
            header = pico_config_header(decl, enabled, dict(os.environ))
        except KeyError as exc:
            print(f"  wz-config FAIL: {w[-1]}: {exc.args[0]}", file=sys.stderr)
            return 1
        except (ValueError, OSError) as exc:
            print(f"  wz-config FAIL: {exc}", file=sys.stderr)
            return 1
        # The header must read back as the build: a capability a switch of it states off and a
        # capability it states on implies would be a build `--features pico` refuses.
        conflicts = pico_header_conflicts(decl, "pico", header)
        for conflict in conflicts:
            print(f"  wz-config FAIL: {w[-1]}: {conflict}", file=sys.stderr)
        if conflicts:
            return 1
        sys.stdout.write(header)
        return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
