#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y496 (no register item) — the `preset-ap-full` MEMBERSHIP gate (run-ci Layer A5).

`preset-ap-full` is the artifact that answers "does the whole thing build and run
together". Its membership had been maintained by hand, and it drifted four rounds
running -- each time a WHOLE FAMILY, each time found by accident while doing
something else:

  R311y461  routing-token-tables   the router-scope liveliness-token plane
  R311y488  ext-pubsub-*           the entire advanced pub/sub family
  R311y489  adminspace-*           seven of the eight adminspace atoms
  R311y491  router-hat-*           the run-mode's own atom, while carrying its plumbing
  R311y496  storage-mgr-* etc.     the storage manager and every backend

None of those omissions was recorded as a decision anywhere -- not in the preset's
comment, not in the ledger, not in the atoms' inventory reasons. They were not
decisions; they were things nobody had noticed. Four consecutive rounds of the same
shape is a missing gate, not five separate mistakes, so this is the gate.

## What it asserts

1. EVERY inventory atom that is a declared `wz` cargo feature is in the
   `preset-ap-full` closure, unless it is on EXCLUSIONS below.
2. Every EXCLUSIONS entry names a real atom, is genuinely NOT a member (a stale
   exclusion is a lie about the preset), and SATISFIES ITS CATEGORY'S PREDICATE
   against the inventory. That last one is what stops this table from becoming
   the silencing mechanism it exists to replace: an atom cannot be excluded as
   `out-of-scope` unless the inventory says OUT-OF-SCOPE, and the inventory is
   mutated through Mnemosyne's typed primitives with a ledger entry behind it.
3. The `wz-ap-demo` `preset-ap-full` closure covers every non-preset feature that
   manifest declares -- the demo's own "held back" rule, mechanised. A demo key
   whose atom the preset carries may not sit unreachable, and a demo key added
   ahead of its atom fails on assertion 1. A key the preset's binary could not
   reach from argv even with it compiled in is DECLARED in DEMO_HELD_BACK, by a
   category whose predicate is re-read from the manifests on every run, as an
   exclusion is by assertion 2.

## What it does NOT assert

That the preset BUILDS -- Layer C4 does that, and it is the reason a membership
addition cannot be waved through: an atom that does not compose reds C4. And that
a member is EXERCISED: membership is a build claim, proof is Layer A4's axis.
Adding an atom here moves neither A3 nor A4, and saying otherwise would be the
over-claim R311y493 had to correct by appending a round.

Usage:
    python3 scripts/lib/apfull_membership.py            # gate; non-zero on violation
    python3 scripts/lib/apfull_membership.py --report   # print the membership, always 0
    python3 scripts/lib/apfull_membership.py --selftest # the held-back table's judgment
"""

import json
import os
import pathlib
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import inventory_kinds  # noqa: E402

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
WZ_MANIFEST = os.path.join(REPO_ROOT, "crates", "wz", "Cargo.toml")
DEMO_MANIFEST = os.path.join(REPO_ROOT, "crates", "wz-ap-demo", "Cargo.toml")
ZENOH_MANIFEST = os.path.join(REPO_ROOT, "crates", "wz-zenoh", "Cargo.toml")
PRESET = "preset-ap-full"

# ── The exclusion table ───────────────────────────────────────────────────────
#
# Each entry: atom -> (category, why). The category's PREDICATE (below) is
# re-checked against the live inventory on every run, so an entry cannot outlive
# the fact that justifies it.
EXCLUSIONS = {
    # A preset names ONE platform, and this one names `platform-linux`. These are
    # not omissions but the complement of that choice -- they are mutually
    # exclusive with it, not additional to it.
    "platform-bare-metal": ("alt-platform", "this preset is the Linux deploy"),
    "platform-freertos": ("alt-platform", "this preset is the Linux deploy"),
    "platform-macos": ("alt-platform", "this preset is the Linux deploy"),
    "platform-qnx": ("alt-platform", "this preset is the Linux deploy"),
    "platform-windows": ("alt-platform", "this preset is the Linux deploy"),
    "platform-zephyr": ("alt-platform", "this preset is the Linux deploy"),
    # R311y498 — the same shape one layer further out, and it was found the hard
    # way: the two C ABIs SHARE the `z_*` symbol namespace (both export z_open,
    # z_put, z_session_loan, ... with different type layouts), so a binary can
    # offer one or the other and linking both is a duplicate-symbol error. The
    # preset names `api-compat-pico`; `api-compat-c` is its alternative, not an
    # addition. The wz facade turns enabling both into a compile_error, so this
    # exclusion records a constraint the code already enforces.
    "api-compat-c": ("alt-abi", "the zenoh-pico C ABI is wz's, and the two share `z_*`"),
    # The zenoh-pico C ABI runs its sessions on its own cooperative engine, whose lend-only
    # session the tokio runtime this preset runs on refuses in one build graph; the facade refuses
    # the two together, so the C library is built on its own and not in this preset.
    "api-compat-pico": ("own-engine", "its C library runs on its own engine, not on tokio"),
    # Same shape one layer up: the preset names `runtime-tokio`, and an alternate
    # executor is a replacement for it rather than a companion to it.
    "runtime-async-std": ("alt-runtime", "this preset runs on tokio"),
    "runtime-coop": ("alt-runtime", "this preset runs on tokio"),
    "runtime-no-std": ("alt-runtime", "this preset runs on tokio"),
    # Ratified OUT-OF-SCOPE by user decision 2026-07-13 (R311y256): third-party
    # system adapters, not protocol surface. The Durable-storage capability they
    # would demonstrate is carried by `storage-backend-filesystem`, which IS a
    # member as of R311y496.
    "storage-backend-rocksdb": ("out-of-scope", "third-party system adapter"),
    "storage-backend-external-db": ("out-of-scope", "third-party system adapter"),
    # The `unbuilt` CATEGORY is the exclusion an atom lands in when work is
    # scheduled but not done, and every atom that has used it (R311y497's
    # storage-mgr-dynamic-volume-loading, R311y498's api-compat-c) left it the only
    # way it can be left -- by being built.
    # R2678 REMOVED the `session-close-ingress` entry R2676 added one round
    # earlier, and the round trip is this category working rather than churn.
    # R2676 declared the atom with nothing behind it and recorded WHY it was out
    # ("declared for the build, no code gated yet"); R2678 built the seam --
    # `SessionCore::requested_close`, `drive::check_requested_close`,
    # `drive::SessionLifecycleInjector` -- and the entry expired the only way an
    # entry here expires. It is a MEMBER now, and keeping the exclusion would
    # have been the false statement, not the tidy one.
    # R2676 also considered the other route and rejected it, which is worth
    # keeping: making an unbuilt atom a member and declaring it INERT below. The
    # inert declaration exists to NAME the defect of "a flag that is ON while
    # toggling nothing", not to sanction it, so an atom with no code belongs out
    # of the preset with its reason recorded and comes in when the capability
    # does -- which is what happened.
    # R311y498 REMOVED the `api-compat-c` entry that sat here. It was the LAST
    # atom this gate printed as OPEN, and it expired the only way an `unbuilt`
    # exclusion can: by being built (slice 1 — upstream's own z_put.c links and
    # runs against the wz cdylib, Layer C1cc). preset-ap-full carries it beside
    # its zenoh-pico twin. The exclusion table is now entirely alt-platform,
    # alt-runtime and ratified out-of-scope — no OPEN items remain.
    # R311y497 REMOVED the `storage-mgr-dynamic-volume-loading` entry that sat
    # here, and the way it left is the point of this table. R311y256 deprecated
    # that atom as OBVIATED while writing the condition into its own reason -- "if
    # plugin-dynamic-loading is ever built, this returns with it" -- R311y492 fired
    # the condition, and R311y496 returned it to `reserved` with an UNBUILT tag and
    # made this gate PRINT it every run so it could not go quiet a second time.
    # R311y497 BUILT it (wz-volume-abi + a dlopen volume host + a client-selectable
    # volume on the storage-add wire, Layers C1bv/E14), so it is a MEMBER and an
    # exclusion for it would now be false. It was not re-categorised or
    # re-worded: an `unbuilt` exclusion expires by being built, and this is what
    # that expiry looks like.
    # R3483 REMOVED the `api-compat-rust` entry (open-debt item 910) the way the two above
    # left: by being built. R3416 had it here, an UNBUILT reserved feature with nothing behind
    # it, and said it would come in with its first slice; `zenoh-result`, the first crate of
    # the family, is that slice, so the atom is a MEMBER of the preset with the crate behind it.
}


# ── The demo's held-back keys ─────────────────────────────────────────────────
#
# Assertion 3's side of the exclusion table. Each entry: demo key -> (category,
# why). A key is held back from the demo's preset only while the preset's binary
# could not reach what the key compiles in, which the category's predicate reads
# from the manifests on every run: an entry expires with the fact behind it, and
# the key is then a member of the demo's preset.
DEMO_HELD_BACK = {
    # `--coop-engine` runs the demo's sessions on the zenoh API over the
    # cooperative engine. The preset's `api-compat-rust` asks the zenoh crate for
    # its default engine, the tokio one, and a build that selects both runs the
    # tokio engine (`crates/wz-zenoh/build.rs`), where the demo refuses the flag
    # (`coop_demo::tokio_engine_refusal`). In the preset the key would compile
    # the cooperative engine in and leave it unreachable from argv, which is what
    # assertion 3 refuses. The key joins the preset when the preset's zenoh crate
    # stops naming the tokio engine (docs/design/tokio-engine-exit.md, T9).
    "engine-coop": ("alt-engine", "the preset's zenoh crate runs the tokio engine"),
    # The plugins of a library are loaded by the node of the cooperative storage host
    # (`--coop-engine --storage-host`), the one run that reads the key, so the key turns
    # `engine-coop` on and is held back with it, and joins the preset with it.
    "plugin-dynamic-loading": ("alt-engine", "its loader runs in the cooperative run alone"),
}


# ── The INERT-MEMBER declaration (R311y572) ───────────────────────────────────
#
# A member of `preset-ap-full` whose inventory reason is tagged UNBUILT. The flag
# is ON and toggles nothing that exists, so the headline "201 of 213 atoms" counts
# it as covered on the strength of a Cargo.toml line.
#
# This is the OPPOSITE failure to the exclusion table above. That table catches an
# atom the preset LEAVES OUT without saying why; this catches one the preset TAKES
# IN without the capability existing. Both make the same headline wrong, and until
# now only the first had a gate — the debt ledger's §8 carried it as "not a rule
# violation, but `preset-ap-full = everything on` is two flags wrong and no gate
# says so".
#
# EXACT match, both directions:
#   * A THIRD inert member means the preset grew a flag for something unbuilt and
#     the headline silently absorbed it.
#   * FEWER means one was BUILT, and the entry must go — the same expiry rule the
#     `unbuilt` exclusion category has always had. The buffer-pool FSM track
#     (`runtime-zero-copy` first, then `runtime-tokio-uring`) is settled direction
#     and deferred behind zenoh/pico parity, so this is where that deferral is
#     recorded as a measured fact rather than a note.
#
# R311y589 REMOVED `runtime-zero-copy`, and the way it left is the point — the
# same expiry the `unbuilt` exclusion category has always had. The entry named
# a capability that did not exist ("SCE emits 6 pools with a real typestate
# lifecycle and they have 0 callers"); `crates/wz-runtime-tokio/src/zero_copy.rs`
# is now the first of those callers, so the entry would be FALSE rather than
# stale. It was not re-worded or re-categorised: an inert member expires by
# being built, and this is what that looks like.
# R311y589 also removed `runtime-tokio-uring`, so the table is now EMPTY — and
# empty is a state this gate has to keep working in, not a reason to delete it.
# The check that matters most is the one that fires when a THIRD member appears;
# an empty table makes that check strictest, because every inert member is then
# unexpected. Its own entry named the condition for its removal ("needs an
# ARMING FLAG with a hosted hard-fail before it can be a lane"); Layer C1br is
# that flag, probed on both arms, so the entry expired by having its condition
# met rather than by being re-worded.
INERT_MEMBERS = {}


def _predicate_alt_platform(atom, entry):
    return atom.startswith("platform-") and atom != "platform-linux"


def _predicate_alt_runtime(atom, entry):
    return atom.startswith("runtime-") and atom not in (
        "runtime-tokio",
        "runtime-tokio-uring",
        "runtime-zero-copy",
    )


def _predicate_alt_abi(atom, entry):
    """An `api-compat-*` OTHER than wz's own C ABI, the zenoh-pico one.

    Mirrors the alt-platform / alt-runtime predicates: the exclusion is legitimate
    only while the atom really is an alternative to wz's C ABI, so naming an atom
    that is not an `api-compat-*` fails here rather than being taken on trust.
    """
    return atom.startswith("api-compat-") and atom != "api-compat-pico"


def _read_once(read):
    """`read`, called the first time the answer is asked for and not again."""
    held = []

    def once():
        if not held:
            held.append(read())
        return held[0]

    return once


def own_engine(atom, wz_features):
    """An `api-compat-*` whose C library the facade builds on its own engine.

    Its feature turns on the library's `os-host` (the cooperative engine on a
    host), which the tokio runtime this preset runs on refuses in one build graph,
    read from the facade's feature table: an ABI that stops naming its own engine
    stops qualifying, and is then a member or an alternative again.
    """
    edges = wz_features.get(atom, [])
    return atom.startswith("api-compat-") and any(e.endswith("/os-host") for e in edges)


def _predicate_out_of_scope(atom, entry):
    return inventory_kinds.reason_head_tag(entry["reason"]) == "OUT-OF-SCOPE"


def _predicate_unbuilt(atom, entry):
    """The inventory reason's TAG is UNBUILT — its head token, not a word in it.

    R311y800 — this was `"UNBUILT" in entry["reason"].upper()` and redded the
    hosted run on a RETRACTION: R311y799 wrote "as mis-mechanised rather than
    merely unbuilt" into `session-matching`'s reason and the gate read the
    sentence as a tag, declaring a built member inert. Both directions of that
    are damage — a member wrongly called inert stops the push, and a reason that
    happened to spell the word would have been able to make a REAL inert member
    look declared. The two other head-tag consumers never had it; see
    `inventory_kinds.reason_head_tag`, which is now the one definition.
    """
    return inventory_kinds.reason_head_tag(entry["reason"]) == "UNBUILT"


def predicates(features_of):
    """The categories of EXCLUSIONS, each (its predicate over (atom, inventory entry), what it
    requires). `features_of(manifest, package=None)` reads a manifest's `[features]`; the
    facade's is read once, when a predicate first asks for it."""
    wz = _read_once(lambda: features_of(WZ_MANIFEST))
    return {
        "alt-platform": (_predicate_alt_platform, "a `platform-*` other than platform-linux"),
        "alt-runtime": (_predicate_alt_runtime, "a `runtime-*` other than the tokio set"),
        "alt-abi": (_predicate_alt_abi, "an `api-compat-*` other than api-compat-pico"),
        "own-engine": (lambda atom, entry: own_engine(atom, wz()),
                       "an `api-compat-*` whose feature names `os-host`"),
        "out-of-scope": (_predicate_out_of_scope, "an inventory reason tagged OUT-OF-SCOPE"),
        "unbuilt": (_predicate_unbuilt, "an inventory reason tagged UNBUILT"),
    }



def zenoh_features_named(facade_features, wz_features, zenoh_features):
    """The zenoh crate's features that the facade features `facade_features` turn on.

    Each `zenoh/<feature>` edge of the facade's manifest, closed over the zenoh
    crate's own table, so that `zenoh/default` names the engine its `default` lists.
    """
    named = set()
    for feature in facade_features:
        for edge in wz_features.get(feature, []):
            if edge.startswith("zenoh/"):
                named |= closure(zenoh_features, edge.split("/", 1)[1])
    return named


def alt_engine(key, demo_features, wz_features, zenoh_features):
    """Whether demo key `key`, with what it turns on of the demo's own table, names the zenoh
    crate's `engine-coop` while the facade's preset names its `engine-tokio`, over the three
    manifests' feature tables."""
    facade = set()
    for feature in closure(demo_features, key):
        for edge in demo_features.get(feature, []):
            if edge.startswith("wz/"):
                facade |= closure(wz_features, edge.split("/", 1)[1])
    preset = closure(wz_features, PRESET)
    return "engine-coop" in zenoh_features_named(
        facade, wz_features, zenoh_features
    ) and "engine-tokio" in zenoh_features_named(preset, wz_features, zenoh_features)


def demo_predicates(features_of):
    """The categories of DEMO_HELD_BACK, each (its predicate over (demo key, the demo's
    features), what it requires); `features_of` as `predicates` takes it.

    `alt-engine`: a demo key that asks the zenoh crate for the cooperative engine, itself
    or through another key of the demo it turns on, in a preset that asks it for the tokio one. A build with both runs the tokio engine,
    so the preset's binary would carry the cooperative one and refuse the flag that
    runs on it. Read from the three manifests: a key that stops naming the cooperative
    engine, or a preset that stops naming the tokio one, stops qualifying, and the key
    is then a member.
    """
    wz = _read_once(lambda: features_of(WZ_MANIFEST))
    zenoh = _read_once(lambda: features_of(ZENOH_MANIFEST, package="zenoh"))
    return {
        "alt-engine": (
            lambda key, demo_features: alt_engine(key, demo_features, wz(), zenoh()),
            "a demo key that names the zenoh crate's `engine-coop` while the preset names "
            "its `engine-tokio`",
        ),
    }


def cargo_features(manifest, package=None):
    """The package's declared `[features]` table, as cargo resolves it.

    Asks cargo rather than parsing the manifest: a regex over quoted strings
    counts feature names that appear in COMMENTS too, which is exactly how a
    137-member list was once reported as 138 (R311y461).
    """
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--manifest-path", manifest],
        cwd=os.path.join(REPO_ROOT, "crates"),
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        check=True,
    ).stdout
    meta = json.loads(out)
    # A crate that carries upstream's package name is in a directory of another name.
    name = package or os.path.basename(os.path.dirname(manifest))
    pkg = next(p for p in meta["packages"] if p["name"] == name)
    return pkg["features"]


def closure(features, root):
    """The set of THIS package's features that enabling `root` turns on.

    Cross-package edges (`dep/feat`, `dep?/feat`) are skipped: they name another
    package's feature, and this gate is about this manifest's own claims.
    """
    seen, stack = set(), [root]
    while stack:
        f = stack.pop()
        if f in seen:
            continue
        seen.add(f)
        for m in features.get(f, []):
            if "/" in m or "?" in m:
                continue
            stack.append(m)
    return seen


def inventory():
    """atom id -> {status, reason}.

    R311y743 — the atom/preset/debt line is drawn by `inventory_kinds`, the ONE
    definition all four inventory consumers share. It used to be spelled inline
    here and in three other places; conflating the kinds is how R311y315's
    banner reported 219 atoms when the store has 213.
    """
    return {
        aid: {"status": e.get("status"), "reason": (e.get("reason") or "")}
        for aid, e in inventory_kinds.atoms().items()
    }


def demo_held_back(demo_features, declared, predicates):
    """Assertion 3 over the demo's feature table: (the keys its preset does not reach, failures).

    A key the preset does not reach is a failure unless `declared` holds it, and a
    declaration is one unless its key is real, still unreached, and justified by its
    category's predicate in `predicates`.
    """
    failures = []
    demo_members = closure(demo_features, PRESET)
    held_back = sorted(
        k for k in demo_features
        if k not in demo_members and k != "default" and not k.startswith("preset-")
    )
    for k in held_back:
        if k in declared:
            continue
        failures.append(
            f"wz-ap-demo declares `{k}` but `{PRESET}` does not reach it, so the AP-full "
            f"BINARY compiles the capability in and cannot reach it from argv. Either add "
            f"the key to the demo's preset-ap-full, or (if its atom is genuinely absent) "
            f"say so in DEMO_HELD_BACK in scripts/lib/apfull_membership.py, under a category "
            f"whose predicate the manifests support — the demo manifest's own held-back rule "
            f"is what this checks."
        )
    for k, (category, why) in sorted(declared.items()):
        if k not in demo_features:
            failures.append(
                f"DEMO_HELD_BACK names `{k}`, which is no feature of wz-ap-demo "
                f"(renamed or removed?)"
            )
            continue
        if k in demo_members:
            failures.append(
                f"DEMO_HELD_BACK entry `{k}` is STALE: the demo's {PRESET} reaches the key. "
                f"Remove the entry — a key that is not held back is misdescribed by it."
            )
            continue
        predicate, expected = predicates.get(category, (None, None))
        if predicate is None:
            failures.append(f"DEMO_HELD_BACK entry `{k}` has unknown category `{category}`")
            continue
        if not predicate(k, demo_features):
            failures.append(
                f"DEMO_HELD_BACK entry `{k}` claims category `{category}`, which requires "
                f"{expected}, and the manifests no longer say so. Add the key to the demo's "
                f"{PRESET} and remove the entry."
            )
    return held_back, failures


def selftest():
    """`--selftest` — the held-back table's judgment and its predicate, over feature tables
    written here: no cargo and no inventory is read."""
    wz = {
        PRESET: ["api-compat-rust", "routing-peer"],
        "api-compat-rust": ["dep:zenoh", "zenoh/default"],
        "routing-peer": [],
        "zenoh-engine-coop": ["dep:zenoh", "zenoh/engine-coop"],
        "zenoh-unstable": ["zenoh?/unstable"],
    }
    zenoh = {
        "default": ["engine-tokio", "transport_tcp"],
        "engine-tokio": ["dep:wz-runtime-tokio"],
        "engine-coop": ["dep:wz-capi-coop"],
        "transport_tcp": [],
    }
    demo = {
        "default": [PRESET],
        PRESET: ["wz/preset-ap-full", "routing-peer"],
        "routing-peer": ["wz/routing-peer"],
        "engine-coop": ["wz/zenoh-engine-coop", "wz/zenoh-unstable"],
    }
    held_predicates = {
        "alt-engine": (lambda key, features: alt_engine(key, features, wz, zenoh), "alt"),
    }
    declared = {"engine-coop": ("alt-engine", "why")}
    checks = []

    def check(name, ok):
        checks.append((name, ok))

    check("the key names the cooperative engine beside a tokio preset",
          alt_engine("engine-coop", demo, wz, zenoh))
    check("a key that names no engine is not an alternative",
          not alt_engine("routing-peer", demo, wz, zenoh))
    through = dict(demo, loader=["engine-coop"])
    check("a key that turns the cooperative engine's key on is an alternative too",
          alt_engine("loader", through, wz, zenoh))
    coop_preset = dict(wz, **{"api-compat-rust": ["dep:zenoh", "zenoh/engine-coop"]})
    check("a preset that stops naming the tokio engine ends the alternative",
          not alt_engine("engine-coop", demo, coop_preset, zenoh))

    held, failures = demo_held_back(demo, declared, held_predicates)
    check("a declared key is held back with no failure",
          held == ["engine-coop"] and failures == [])
    held, failures = demo_held_back(demo, {}, held_predicates)
    check("an undeclared key the preset does not reach is refused",
          held == ["engine-coop"] and len(failures) == 1
          and "does not reach it" in failures[0])
    reached = dict(demo, **{PRESET: demo[PRESET] + ["engine-coop"]})
    held, failures = demo_held_back(reached, declared, held_predicates)
    check("a declaration of a key the preset reaches is stale",
          held == [] and len(failures) == 1 and "STALE" in failures[0])
    held, failures = demo_held_back(demo, dict(declared, gone=("alt-engine", "why")), held_predicates)
    check("a declaration of no feature is refused",
          len(failures) == 1 and "no feature of wz-ap-demo" in failures[0])
    held, failures = demo_held_back(demo, {"engine-coop": ("no-such", "why")}, held_predicates)
    check("a declaration under an unknown category is refused",
          len(failures) == 1 and "unknown category" in failures[0])
    expired = {"alt-engine": (lambda key, features: False, "alt")}
    held, failures = demo_held_back(demo, declared, expired)
    check("a declaration whose predicate no longer holds is refused",
          len(failures) == 1 and "no longer say so" in failures[0])

    asked = []

    def features_of(manifest, package=None):
        asked.append(package)
        return zenoh if package == "zenoh" else dict(wz, **{"api-compat-c": ["wz-capi-c/os-host"]})

    table = demo_predicates(features_of)
    check("the demo table's alt-engine reads the facade's and the zenoh crate's tables it is handed",
          table["alt-engine"][0]("engine-coop", demo) and not table["alt-engine"][0]("routing-peer", demo))
    own = predicates(features_of)["own-engine"][0]
    check("an api-compat atom whose feature names os-host is on its own engine, another is not",
          own("api-compat-c", {}) and not own("api-compat-rust", {}) and not own("routing-peer", {}))
    check("each manifest is read once however often a predicate asks",
          sorted(asked, key=str) == sorted([None, "zenoh", None], key=str))

    failed = [name for name, ok in checks if not ok]
    for name in failed:
        print(f"apfull-membership selftest FAIL: {name}", file=sys.stderr)
    if failed:
        return 1
    print(f"apfull-membership selftest OK ({len(checks)} checks)")
    return 0


def classify_reason(argv):
    """`--classify-reason <category> <atom> <reason>` — exit 0 iff the predicate holds.

    R311y800. The exclusion / inert machinery is only as good as the five
    predicates under it, and NOTHING drove them: the tables are usually small or
    empty, so a predicate that answered `True` to everything and one that
    answered correctly produced the same run output. That is how a substring
    search sat in the `unbuilt` slot until a retraction happened to spell the
    word.

    This is the seam Layer C0e drives, deliberately from OUTSIDE and through the
    real `predicates` table rather than a self-test the gate defines about
    itself, which is the shape C0b and C0d already use for their scripts.
    """
    if len(argv) != 3:
        print("usage: --classify-reason <category> <atom> <reason>", file=sys.stderr)
        return 2
    category, atom, reason = argv
    # A category of DEMO_HELD_BACK is asked about a demo key, over the demo's manifest.
    demo = demo_predicates(cargo_features)
    if category in demo:
        predicate, expected = demo[category]
        return 0 if predicate(atom, cargo_features(DEMO_MANIFEST)) else 1
    predicate, expected = predicates(cargo_features).get(category, (None, None))
    if predicate is None:
        print(f"unknown category `{category}`", file=sys.stderr)
        return 2
    return 0 if predicate(atom, {"status": "reserved", "reason": reason}) else 1


def main():
    if "--selftest" in sys.argv:
        return selftest()
    if "--classify-reason" in sys.argv:
        i = sys.argv.index("--classify-reason")
        return classify_reason(sys.argv[i + 1:])
    report_only = "--report" in sys.argv
    atoms = inventory()
    wz_features = cargo_features(WZ_MANIFEST)
    members = closure(wz_features, PRESET)
    atom_members = sorted(a for a in atoms if a in members)
    omitted = sorted(a for a in atoms if a in wz_features and a not in members)

    print(f"preset-ap-full: {len(members)} feature(s) in closure, "
          f"{len(atom_members)} of {len(atoms)} inventory atoms")

    failures = []
    exclusion_predicates = predicates(cargo_features)

    # (1) every omitted atom must be on the table.
    for a in omitted:
        if a not in EXCLUSIONS:
            failures.append(
                f"atom `{a}` (status={atoms[a]['status']}) is a wz feature but is NEITHER a "
                f"member of {PRESET} NOR on the exclusion table in "
                f"scripts/lib/apfull_membership.py. Add it to the preset, or add it to "
                f"EXCLUSIONS with a category whose predicate the inventory supports."
            )

    # (2) every table entry must be real, still omitted, and still justified.
    for a, (category, why) in sorted(EXCLUSIONS.items()):
        if a not in atoms:
            failures.append(f"exclusion `{a}` names no inventory atom (renamed or removed?)")
            continue
        if a in members:
            failures.append(
                f"exclusion `{a}` is STALE: the atom IS a member of {PRESET}. "
                f"Remove the entry — an exclusion that does not exclude misdescribes the preset."
            )
            continue
        predicate, expected = exclusion_predicates.get(category, (None, None))
        if predicate is None:
            failures.append(f"exclusion `{a}` has unknown category `{category}`")
            continue
        if not predicate(a, atoms[a]):
            failures.append(
                f"exclusion `{a}` claims category `{category}`, which requires {expected}, "
                f"but the inventory says status={atoms[a]['status']} "
                f"reason={atoms[a]['reason'][:60]!r}. The exclusion no longer holds."
            )

    # (3) the demo binary must be able to reach everything the preset claims.
    demo_features = cargo_features(DEMO_MANIFEST)
    held_back, demo_failures = demo_held_back(demo_features, DEMO_HELD_BACK,
                                               demo_predicates(cargo_features))
    failures.extend(demo_failures)

    # (4) INERT MEMBERS — a member the preset counts as covered while the
    # inventory calls it UNBUILT. See the INERT_MEMBERS comment for why this is
    # the mirror image of the exclusion table rather than more of it.
    inert = sorted(a for a in atom_members if _predicate_unbuilt(a, atoms[a]))
    for a in inert:
        if a not in INERT_MEMBERS:
            failures.append(
                f"member `{a}` is UNBUILT per the inventory but is counted as covered by "
                f"{PRESET}. The headline '{len(atom_members)} of {len(atoms)} atoms' now "
                f"rests on a Cargo.toml line with nothing behind it. Build it, or declare "
                f"it in INERT_MEMBERS with the reason it is deferred."
            )
    for a in sorted(INERT_MEMBERS):
        if a not in atoms:
            failures.append(f"INERT_MEMBERS names `{a}`, which is no inventory atom")
        elif a not in atom_members:
            failures.append(
                f"INERT_MEMBERS names `{a}`, which is NOT a member of {PRESET}. An inert "
                f"member that is not a member describes nothing — remove the entry."
            )
        elif not _predicate_unbuilt(a, atoms[a]):
            failures.append(
                f"INERT_MEMBERS names `{a}`, but the inventory no longer tags it UNBUILT "
                f"(reason={atoms[a]['reason'][:60]!r}). It was BUILT — remove the entry, "
                f"which is the only way an inert declaration is allowed to expire."
            )

    print(f"exclusions: {len(EXCLUSIONS)} atom(s) deliberately out")
    for a, (category, why) in sorted(EXCLUSIONS.items()):
        marker = "  OPEN " if category == "unbuilt" else "       "
        print(f"{marker}- {a}  [{category}] {why}")
    print(f"INERT members: {len(inert)} member(s) counted as covered but UNBUILT")
    for a in inert:
        print(f"  INERT - {a}  {INERT_MEMBERS.get(a, '(UNDECLARED)')}")
    print(f"  (so the {len(atom_members)}-of-{len(atoms)} headline above is "
          f"{len(atom_members) - len(inert)} BUILT + {len(inert)} inert)")
    print(f"wz-ap-demo held-back keys: {len(held_back)}")
    for k in held_back:
        category, why = DEMO_HELD_BACK.get(k, ("UNDECLARED", ""))
        print(f"       - {k}  [{category}] {why}")

    if failures and not report_only:
        print()
        print("apfull-membership FAIL:")
        for f in failures:
            print(f"  - {f}")
        return 1
    if failures:
        print()
        print(f"(--report: {len(failures)} violation(s) not enforced)")
        return 0
    print("apfull-membership OK")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
