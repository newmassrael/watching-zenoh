#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh zenoh_c_archive_arm by
# every caller of the gate. This file stays for the modules that import it
# until they are ported: lib/bump_sweep.py, lib/zenoh_c_census_arm_reach.py,
# lib/zenoh_c_oracle_arms.py.

"""R2278 (no register item) — WHICH BUILD OF zenoh-c UPSTREAM SHIPS IS A
DERIVED FACT WITH ONE HOME, AND EVERY SENTENCE THAT STATES IT IS ADJUDICATED.

## The citation, and why it is the escape hatch rather than a number

This answers the numeric open-debt register's item 612, which lives in the
operator's notes rather than in the store, so `gate_provenance_lint`'s item
grammar cannot resolve it. `prose_feature_gate` set the precedent for that
position: declare the escape hatch on the first line and name the item in the
body, because a citation the lint cannot check is not a citation.

## The defect this is the instrument for

Upstream's release workflow decides, per RELEASE, which `Z_FEATURE_*` set the
standalone package it publishes is built with. That is a PER-VERSION fact.
This tree wrote it down as a timeless one, in nine places, and then moved the
pin — R2229, 1.5.0 to 1.10.0 — without re-deriving any of them. Three sites
were corrected as their own rounds noticed them (R2256, R2258) and the rest
were not, so the tree carried both answers at once and a consumer opening the
manifest to choose a feature read the older one.

The failure is not "prose drifted from code". Nothing in the tree could have
been consulted: the fact belongs to upstream, and no wz file derived it.

## What this file is

The ONE home for the fact, plus the two derivations that judge it, plus the
gate that holds every sentence in the tree to it.

  * `--arm` prints it. Shell consumers read it here rather than restating it.
  * `--derive` re-derives it from upstream's OWN release workflow in the
    pinned checkout, and cross-checks the installed oracle's generated
    `zenoh_configure.h`. Both inputs are machine-local, so this is armed:
    absent input SKIPs unless `--require`, and `--require` belongs on any job
    that has just run `install-zenoh-c.sh`.
  * `--check` needs no external input, so it runs in Layer C0 on every push.
    It binds the constant to the version pin, derives the population of
    sentences that state the fact, and adjudicates each one.

## Why the constant exists at all when a derivation is available

The derivation's inputs are a source checkout and an install prefix. Neither
is in any clone, so a gate that required them would SKIP on the fast lane —
green, having read nothing. So the fact is DATA here, judged by upstream where
upstream is present, and BOUND to the version pin everywhere: `--check` reads
`ZENOH_C_VERSION` out of `scripts/zenoh-c-oracle.pin` and refuses
when it has moved. A pin bump therefore cannot land without re-deriving this,
which is the ratchet the 1.5.0-to-1.10.0 move did not have.

## The adjudication, stated as a rule rather than as a phrase list

A sentence that mentions the standalone package AND carries arm vocabulary
must NAME an arm, in the id form the four provisioning arms already use; the
one NEAREST the mention must be the derived one; and any `Z_FEATURE_*` macro
it names must be one that arm actually carries. A stale sentence cannot pass
by accident, because the id it would have to carry is the one the fact says
today.

Nearest rather than only, and that is a measurement rather than a taste. A
sentence saying the package resolves one way "so the other arm now needs a
source build" is CORRECT and names two ids; a sentence listing the package's
arm beside a different build's is STALE and names two ids. What separates them
is which id sits next to the package, so that is what is read.

A banned-spelling list was the alternative and it is a FLOOR, which this tree
has measured twice (open-debt item 190, and `prose_feature_gate`'s own
header): a sentence that correctly describes a superseded reading and one that
failed to follow it are the same string to a phrase list. Requiring a FORM
adjudicated against a derivation has neither problem.

## There is NO history escape, and that is a measurement rather than a stance

The obvious shape here is R2239's: let a sentence name the version it was
measured at and hold it to that release instead of to the pin. R2278 built
that, then measured whether anything needed it, and nothing did — because the
claim this file was written for was never true at EITHER pin. Both published
packages were fetched and read: 1.5.0's `zenoh_configure.h` declares both axes
and so does 1.10.0's. The tree's older reading came from an install that was
not the package.

So the escape had zero users, and an escape with zero users is attack surface
with nothing to weigh against it (the rule this tree states as "an exemption
no other derivation adjudicates is a way out"). It was removed rather than
kept unused.

A refutation is still writable, because the rule is ADJACENCY rather than
exclusivity: "the package is the `unstable-shm` build, and was never
`nounstable`" puts the true id next to the package and passes. If a future
release ever diverges from an earlier one, THAT is when a version-qualified
form earns its place, with a real sentence needing it.

## The manifest is a consumer's file, so it states BOTH arms

The `[features]` table is what a consumer opens to choose a build, and item
612 is a report from one who did. Which arm the DEFAULT feature set models is
derived here from that table's own contents — not from its prose — and the
table is required to name it AND to name the package's arm. Where those differ
the consumer reads it in the file they already have open; nothing is left to a
reader who knows to look elsewhere.

## Scope, stated so the green is not read wider than it is

The population is COMMENT and Markdown prose over tracked files. Code is not
scanned: a claim in this class is written in prose, and paragraph-joining over
code lines makes neighbouring literals into one sentence (a cache key beside a
provisioning step, measured while this was written). What that leaves uncovered
is a claim inside a string literal; nothing in the tree currently states the
fact that way, and `--check` reports its population every run so a zero can
never read as a pass.

`docs/.atomic/**` is out, and that is a rule rather than a taste: the frozen
ledger must keep the reading each round actually had.

⚠ THIS FILE CANNOT SPELL A FALSE EXAMPLE. It is tracked and the scan reads it,
so the shapes it refuses are described rather than written; the selftest builds
them in a temporary directory.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import artifact_root  # noqa: E402  (a sibling: where products are)

# ── the fact, and the pin it is bound to ─────────────────────────────────────
#
# Derived 2026-09-02 from eclipse-zenoh/zenoh-c at tag 1.10.0, by two readings
# that agree: the `Build standalone` step of upstream's own release workflow
# passes both axes ON, and the `zenoh_configure.h` that ships inside the
# resulting package declares both. `--derive` re-runs exactly that.
#
# R2531 — PIN 1.10.0 -> 1.10.1, RE-DERIVED and not merely retyped. R2527 moved
# `install-zenoh-c.sh`'s `ZENOH_C_VERSION` and left this pair behind, and THIS
# GATE IS WHAT CAUGHT IT: "install-zenoh-c.sh pins zenoh-c 1.10.1 and this
# file's arm was derived at 1.10.0 ... re-derive with `--derive --require`
# against a 1.10.1 checkout and move PIN and ARCHIVE_ARM together."
#
# ⭐ The re-derivation at 1.10.1 answers `unstable-shm` again — "upstream's
# release workflow builds the package `unstable-shm`" — so ARCHIVE_ARM does NOT
# move. That is a MEASUREMENT, not an assumption that a patch changes nothing:
# which build upstream publishes is a per-release fact and this file exists
# because the 1.5.0 -> 1.10.0 move retyped three sites without re-deriving any.
#
# R3976 — PIN 1.10.1 -> 1.10.2, RE-DERIVED the same way: `--derive --require`
# against the zenoh-c 1.10.2 source answered `unstable-shm` ("upstream's release
# workflow builds the package `unstable-shm`") before the pin moved, and the
# gate refused the run only because PIN still read 1.10.1. ARCHIVE_ARM does not
# move.
PIN = "1.10.2"
ARCHIVE_ARM = "unstable-shm"

# The four ids are `install-zenoh-c-arm.sh`'s argument vocabulary and
# `zenoh-c-oracle-arm.sh`'s output vocabulary. They are not spelled twice on
# purpose -- `--check` holds this tuple to the set the tree actually uses.
ARMS = ("nounstable", "unstable", "nounstable-shm", "unstable-shm")


def oracle_prefix(env: dict[str, str] | None = None) -> pathlib.Path:
    """Where the published archive's oracle (headers, libzenohc.so) is read: `WZ_ZENOH_C_PREFIX`,
    else the tree path the `zenoh-c` test fixture is linked at (scripts/lib/fixtures.toml)."""
    env = os.environ if env is None else env
    named = env.get("WZ_ZENOH_C_PREFIX")
    return pathlib.Path(named) if named else artifact_root.artifact("target/zenoh-c", env)


def oracle_source(env: dict[str, str] | None = None) -> pathlib.Path:
    """Where that oracle's source tree (the examples, upstream's tests) is read: `WZ_ZENOH_C_REF`,
    else the tree path the `zenoh-c` test fixture is linked at."""
    env = os.environ if env is None else env
    named = env.get("WZ_ZENOH_C_REF")
    return pathlib.Path(named) if named else artifact_root.artifact("target/zenoh-c-ref", env)

# The two CMake switches upstream's build exposes, and the axis each drives.
AXES = {
    "UNSTABLE_API": "ZENOHC_BUILD_WITH_UNSTABLE_API",
    "SHARED_MEMORY": "ZENOHC_BUILD_WITH_SHARED_MEMORY",
}

ROOT = pathlib.Path(__file__).resolve().parents[2]


def arm_id(unstable: bool, shm: bool) -> str:
    """The id form the provisioning scripts use, from the two axes."""
    return ("unstable" if unstable else "nounstable") + ("-shm" if shm else "")


def arm_axes(arm: str) -> dict[str, bool]:
    """Invert `arm_id`, by search rather than by a second table."""
    for unstable in (False, True):
        for shm in (False, True):
            if arm_id(unstable, shm) == arm:
                return {"UNSTABLE_API": unstable, "SHARED_MEMORY": shm}
    raise ValueError(f"not an arm id: {arm!r}")


# ── the population: prose, over tracked files ────────────────────────────────

# Extension -> the comment leaders that introduce prose in it. Markdown has no
# leader and is prose throughout, which is why it maps to the empty tuple.
LEADERS: dict[str, tuple[str, ...]] = {
    ".rs": ("//!", "///", "//"),
    ".c": ("//",),
    ".h": ("//",),
    ".sh": ("#",),
    ".py": ("#",),
    ".toml": ("#",),
    ".yml": ("#",),
    ".yaml": ("#",),
    ".md": (),
}

EXCLUDED_PREFIXES = ("docs/.atomic/", "vendor/", "out/", "target/")

# What names the thing whose build arm is at issue. Deliberately WIDE: an
# over-inclusive sweep is the safe direction here, because a sentence only
# reaches a verdict once it ALSO carries arm vocabulary, and "the apt archive"
# never does.
ARCHIVE_RE = re.compile(r"\barchives?\b|install-zenoh-c\.sh", re.IGNORECASE)

# What makes a sentence a CLAIM about the arm rather than a mention of the
# package. Every alternative here is a spelling this tree uses.
ARM_VOCAB_RE = re.compile(
    r"Z_FEATURE_UNSTABLE_API"
    r"|Z_FEATURE_SHARED_MEMORY"
    r"|zenoh-c-no-unstable-api"
    r"|zenoh-c-shared-memory"
    r"|(?<![\w-])no-?unstable(-shm)?(?![\w-])"
    r"|(?<![\w-])unstable(-shm)?(?![\w-])"
    r"|\bshared[- ]memory\b"
    r"|\bSHM\b",
    re.IGNORECASE,
)

# An arm id NAMED, in prose. Backticked, and that is the measurement rather
# than a style rule: bare `unstable` is also an English adjective, so "built
# without unstable" would otherwise read as naming an arm and satisfy the very
# rule it violates. The tree already writes ids this way where it names them.
# Longest first, so `unstable-shm` is never read as `unstable`.
ARM_ID_RE = re.compile(
    r"`(nounstable-shm|unstable-shm|nounstable|unstable)`"
)

# The same ids in ANY form. Used only to establish that each id this file
# carries is one the tree actually uses -- a vocabulary check, not a reading.
ARM_TOKEN_RE = re.compile(
    r"(?<![\w-])(nounstable-shm|unstable-shm|nounstable|unstable)(?![\w-])"
)

Z_FEATURE_RE = re.compile(r"Z_FEATURE_(UNSTABLE_API|SHARED_MEMORY)")

# The two manifest features that select an arm, and the axis each moves. The
# `no-` one is INVERTED, which is why this is a table of (feature, axis, sense)
# rather than a pair of names.
MANIFEST_FEATURES = {
    "zenoh-c-no-unstable-api": ("UNSTABLE_API", False),
    "zenoh-c-shared-memory": ("SHARED_MEMORY", True),
}

# The manifest features that select no arm: the CAPABILITIES a build exports. Each decides which
# doors the library has, not which footprint its types take, so none of them moves an axis. The
# default turns them all on, which keeps every build one that adds to the default and leaves the
# default at the origin of both axes; they are classified here, by name, so that a feature the
# manifest gains is still a decision a round has to make and not a name this gate waves through.
# The link, authentication and counter switches named by zenoh-c's own feature names select no
# arm either: each adds a link kind, a handshake method or the transport counters, and none moves
# a type's footprint. The ones zenoh-c turns on by default are on in the default here too; the
# others are off in both.
CAPABILITY_FEATURES = frozenset({
    "peer", "scout", "peer-scouting", "query", "queryable", "liveliness", "liveliness-get",
    "advanced", "group", "gossip", "link-udp", "timestamping",
    "auth_pubkey", "transport_multilink", "transport_quic", "transport_quic_datagram",
    "transport_tls", "transport_unixsock-stream", "transport_ws",
    "transport_serial", "transport_unixpipe", "transport_vsock", "stats",
    "e2e-sender", "transport_compression", "auth_usrpwd", "interceptors",
    # The doors that judge, emit and cost a configuration without opening it
    # (`wz_capi_c_config_validate*`, `_to_json5`, `_device_requires`): wz-own doors and the
    # verdict handle they fill, no zenoh-c type; on in the default as `e2e-sender` is.
    "config-verdict",
    # Open-debt item 913: a multicast listen endpoint joins a group, a door and not a footprint.
    "multicast-transport",
    # A session that forwards between its faces, opened where a config keeps its south apart
    # (`gateway/south`): the handle of a session holds it beside the registry of faces, and a
    # type's footprint is not moved by it. On in the default, as a router is in zenoh-c's own.
    "router-node",
    # The four instruments of the observation plane: wz's own doors, which zenoh-c has not and
    # which are off in a build made as the reference is. They add doors and no type, so none of
    # them moves an axis, and they are off in the default and in every arm.
    "clock-source", "event-ring", "supervision", "resource-snapshot",
    # The identity a client presents over TLS, made on its computer (`wz_capi_c_identity_make`):
    # a wz-own door and the struct it fills, which no zenoh-c type holds, so no footprint moves.
    # Off in the default and in every arm, as the observation plane's are.
    "identity-make",
    # A node's lifecycle verbs from a client (`wz_capi_c_lifecycle_*`): two wz-own doors and the
    # structs they take, no zenoh-c type; off in the default and in every arm.
    "lifecycle-doors",
    # The layout report (`wz_capi_c_layout`, `wz_capi_c_layout_name`): two wz-own doors that read
    # the types' footprints and move none; off in the default and in every arm.
    "layout-doors",
    # The config surface (`wz_capi_c_config_honoured*`, `wz_capi_c_config_disposition`): three
    # wz-own doors over the reader's tables, no zenoh-c type; off in the default and in every arm.
    "config-surface",
    # The statements of a call beyond the zenoh-c options (`wz_capi_c_*_ext`): seven wz-own doors
    # and the structs they take, no zenoh-c type; off in the default and in every arm.
    "switch-doors",
    # The sender of a declared segment profile (`wz_capi_c_segment_*`): wz-own doors and the
    # structs they take, no zenoh-c type; off in the default and in every arm.
    "segment-sender",
    # The endpoint of a transfer protocol (`wz_capi_c_transfer_endpoint_*`): wz-own doors and the
    # structs they take, no zenoh-c type; off in the default and in every arm.
    "transfer-endpoint",
    # A subscriber whose callback runs off the receive path (`wz_capi_c_*offload*`): wz-own doors
    # and the structs they take, no zenoh-c type; off in the default and in every arm.
    "rx-callback-offload",
    # The key ids every node shares, read from the config's `zext/key-ids` member: no door and no
    # type, so no footprint moves; off in the default and in every arm.
    "shared-key-ids",
    # The key ids the build is made with (`static-key-ids`), a table of the session core: no door
    # and no type, so no footprint moves; off in the default and in every arm, as zenoh-c makes no
    # table of keys at build time.
    "static-key-ids",
    # The engine's threads named by their role: what the host shows of a thread, no door and no
    # type, so no footprint moves. On in the default, as zenoh-c's runtime names its threads.
    "thread-names",
    # A time base the program supplies (`wz_capi_c_time_base_*`): wz-own doors and the structs they
    # take, no zenoh-c type; a config holds it beside its document, which no footprint carries.
    # Off in the default and in every arm.
    "time-base",
    # A transport the program supplies (`wz_capi_c_transport_*`, `wz_capi_c_config_transport`), how
    # a session is driven (`wz_capi_c_config_drive`) and one step of it on the program's thread
    # (`wz_capi_c_session_step`): wz-own doors and the structs they take, no zenoh-c type, a config
    # holding its choice beside its document. Off in the default and in every arm.
    "app-transport",
    "config-drive",
    "session-step",
    # A link's messages rejoined in the cooperative engine's reassembly Router: a behaviour of the
    # receive, no door and no type, so no footprint moves. Off in the default and in every arm.
    "reassembly-router",
    # An advanced subscriber's periodic gets run as one job from its declaration: a behaviour of
    # the subscriber, no door and no type, so no footprint moves. On in the default, off in the
    # zenoh-c preset, which runs one job for each source as zenoh does.
    "advanced-periodic-at-declare",
    # A serializer held to the quota of bytes the process's runtime limits state, a value past it
    # refused whole: a behaviour of the serializer and its writer's doors, no door and no type, so
    # no footprint moves. Off in the default and in every arm, as zenoh-c's refuses no value.
    "serialize-quota",
    # The session behaviours a policy turns on or off at open, each on in the default as zenoh-c's
    # session has it (`deploy/wz-config.toml`): a scouting window that asks on the family wildcard
    # where the host lists no multicast interface, a session's own put and get delivered to its own
    # subscribers and queryables, and the answer to a peer's Interest and the row it keeps. Each
    # decides what a session does with what it already holds, no door and no type, so none moves an
    # axis.
    "scout-wildcard-ask",
    "local-subscriber",
    "local-queryable",
    "interest-answer",
    "interest-future",
    # The rules of a session zenoh's follows and zenoh-pico's does not, each turned on by a policy at
    # zenoh-c's value: what a session does with what it holds, no door and no type, so none moves an
    # axis.
    "zenoh-session-rules",
    # The behaviours of a group the library carries (`deploy/wz-config.toml`), each turned on by
    # the engine feature `os-host` and held by its policy where it has one: what a group's sockets
    # do, no door and no type, so none moves an axis.
    "multicast-send-hold",
    "group-own-source-filter",
    "group-port-kept",
    "multicast-loopback",
    "group-join-retry",
    "group-answer-resume",
    # Behaviours of a link and of a get, each on in the default as zenoh-c's session runs it: a
    # client's open held on the endpoint it retries, a keep-alive paced after the last send, a
    # key expression told to a node once it asked, a get's legs ended by the face that owed them.
    # No door and no type of the ABI, so none moves an axis.
    "connect-holds-endpoint",
    "keep-alive-after-send",
    "keyexpr-declare-on-interest",
    "get-legs-by-face",
    # A listen locator tried once behind the open, and a connection past the handshakes closed at
    # once, each on in the default as zenoh-c's session does them: behaviours of the session, no
    # door and no type, so neither moves an axis.
    "listen-in-background",
    "accept-pending-close",
    # One transport to a node, a second link to a node the session holds refused in its handshake,
    # on in the default as zenoh-c's session holds one: a behaviour of the session's accept and
    # dial, no door and no type, so no footprint moves.
    "link-admission",
    # A handshake message longer than a stream link's buffer read through, the extensions the
    # session does not run passed over as their bytes arrive, on in the default as zenoh-c's links
    # read it: a behaviour of the session's handshake read, no door and no type, so no footprint
    # moves.
    "handshake-sieve",
    # The session's faces read by several threads at once, on in the default as zenoh-c reads each
    # link on a task of its own: a behaviour of the session's read, no door and no type, so no
    # footprint moves.
    "concurrent-reads",
    # The certificate material of the `tls/` and `quic/` links read at each link, and a TLS
    # material with empty roots refused, each a policy's carrier: behaviours of the link's
    # handshake, no door and no type, so no footprint moves.
    "tls-material-at-link",
    "tls-empty-roots-refused",
    # The traffic policy held to a session's multicast groups too: a behaviour of the
    # interceptors on a group, no door and no type, so no footprint moves.
    "access-acl-multicast",
    # Each link's auth identifier and priorities, which zenoh-c's link doors answer: the two
    # doors exist in every build and answer as for a link of neither without it, so neither a door
    # nor a type moves and no footprint moves. On in the default as zenoh-c answers both.
    "link-accessors",
    # A Close(EXPIRED) sent to a peer whose lease expired before its link is let go, as zenoh-pico's
    # lease task sends it: a behaviour of the session, no door and no type, so no footprint moves.
    # Off in the default and in every arm, as zenoh's receive task sends nothing there.
    "lease-expiry-close",
    # A lost link's dials paced past its mode's by the session's `reconnect` policy, and a peer's
    # Close ending the dials of its endpoint: behaviours of the session's redial, no door and no
    # type, so neither moves an axis. On in the default, as zenoh-c's sessions redial by their
    # connect schedule.
    "reconnect-pace",
    "peer-close-final",
    # A link taken off a port from a node the session holds an established link from takes that
    # link's place: a behaviour of the session's accept, no door and no type, so no footprint
    # moves. Off in the default and in every arm, as no original does it.
    "link-takeover",
    # Each link that comes up after an advanced publisher's declaration kept from its puts until
    # its cache answered a query over it: a behaviour of the publisher, read from a member of the
    # wz-own statement `wz_capi_c_declare_advanced_publisher_ext` takes, which every build lays
    # out alike, so no footprint moves. Off in the default and in every arm, as zenoh-c gates no
    # link.
    "link-history-gate",
})

# The manifest feature that selects the ENGINE a build's sessions run on, the cooperative one, the
# crate's one engine (a build without it is refused by name in `src/lib.rs`): `os-host`. The
# engine runs behind the same doors and the same types on every arm, so it moves no axis; the
# default names it, and that leaves the default at the origin of both axes.
ENGINE_FEATURES = frozenset({"os-host"})

CAPI_C_MANIFEST = "crates/wz-capi-c/Cargo.toml"

# Where the arm is SELECTED and where it is RUN. Both are read rather than
# assumed: the selector expresses an oracle's arm as ADDITIONS to the default,
# which is only correct while the default sits at the origin of both axes, and
# the lane legs are what make a default that differs from the published build
# cost something instead of merely being declared.
RUNCI = "scripts/run-ci.sh"
# The oracle form is a fixture of the shared builds: the arm is chosen by one function there and
# made into cargo's words by another, and every lane and test that builds the form asks for it.
BUILDS = "scripts/lib/wz-builds.sh"
ORACLE_FN = "wz_capi_c_over_default"
WORDS_FN = "wz_capi_c_oracle_words"

# A period/question/bang that ends a sentence: followed by space and something
# that starts one. `install-zenoh-c.sh` and `1.10.0` do not match, which is the
# whole reason for the lookahead.
SENTENCE_SPLIT_RE = re.compile(r"(?<=[\w)\]`\"*])[.?!]\s+(?=[A-Z(`*\[])")


def tracked_files() -> list[pathlib.Path]:
    out = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files"],
        capture_output=True, text=True, check=True,
    ).stdout.splitlines()
    keep = []
    for rel in out:
        if rel.startswith(EXCLUDED_PREFIXES):
            continue
        if pathlib.Path(rel).suffix not in LEADERS:
            continue
        keep.append(ROOT / rel)
    return keep


def prose_paragraphs(path: pathlib.Path, text: str) -> list[str]:
    """Contiguous runs of PROSE lines, joined, with the leaders stripped.

    A code line ends a paragraph rather than joining one: joining across code
    makes two unrelated literals into a sentence, and that reads as a claim
    nobody wrote.
    """
    leaders = LEADERS[path.suffix]
    paragraphs: list[str] = []
    current: list[str] = []
    for line in text.splitlines():
        stripped = line.strip()
        body: str | None = None
        if not leaders:
            body = stripped
        else:
            for leader in leaders:
                if stripped.startswith(leader):
                    body = stripped[len(leader):].strip()
                    break
        if body:
            current.append(body)
        else:
            if current:
                paragraphs.append(" ".join(current))
                current = []
    if current:
        paragraphs.append(" ".join(current))
    return paragraphs


def sentences(paragraph: str) -> list[str]:
    return [s.strip() for s in SENTENCE_SPLIT_RE.split(paragraph) if s.strip()]


def nearest_arm_id(sentence: str) -> str | None:
    """The arm id sitting closest to a mention of the package.

    Distance is between match spans, so a sentence that names the package
    twice is judged from whichever mention the id is actually beside.
    """
    ids = list(ARM_ID_RE.finditer(sentence))
    if not ids:
        return None
    anchors = list(ARCHIVE_RE.finditer(sentence))
    if not anchors:
        return None

    def gap(m: re.Match[str], a: re.Match[str]) -> int:
        if m.end() <= a.start():
            return a.start() - m.end()
        if a.end() <= m.start():
            return m.start() - a.end()
        return 0

    return min(ids, key=lambda m: min(gap(m, a) for a in anchors)).group(1)


def adjudicate(sentence: str, arm: str) -> list[str]:
    """Every way this sentence disagrees with `arm`. Empty means it agrees."""
    faults: list[str] = []
    nearest = nearest_arm_id(sentence)
    if nearest is None:
        faults.append(f"states the arm without naming `{arm}`")
    elif nearest != arm:
        faults.append(f"puts the `{nearest}` arm next to the package, not `{arm}`")
    axes = arm_axes(arm)
    for macro in sorted(set(Z_FEATURE_RE.findall(sentence))):
        if not axes[macro]:
            faults.append(f"names Z_FEATURE_{macro}, which `{arm}` does not carry")
    return faults


def scan(files: list[pathlib.Path], arm: str) -> tuple[int, int, list[str]]:
    """(mentions, adjudicated, findings) over the given files."""
    mentions = 0
    adjudicated = 0
    findings: list[str] = []
    for path in files:
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for paragraph in prose_paragraphs(path, text):
            for sentence in sentences(paragraph):
                if not ARCHIVE_RE.search(sentence):
                    continue
                mentions += 1
                if not ARM_VOCAB_RE.search(sentence):
                    continue
                adjudicated += 1
                for fault in adjudicate(sentence, arm):
                    rel = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
                    findings.append(f"{rel}: {fault}\n      {sentence[:200]}")
    return mentions, adjudicated, findings


def features_table(manifest: pathlib.Path) -> dict[str, list[str]]:
    """The `[features]` table: each feature and the list it enables."""
    text = manifest.read_text(encoding="utf-8")
    section = re.search(r"^\[features\]$(.*?)(?=^\[|\Z)", text, re.M | re.S)
    if not section:
        raise ValueError(f"{manifest}: no [features] table")
    table: dict[str, list[str]] = {}
    for m in re.finditer(r"^([A-Za-z0-9_-]+)\s*=\s*\[(.*?)\]",
                         section.group(1), re.M | re.S):
        table[m.group(1)] = re.findall(r'"([^"]+)"', m.group(2))
    return table


def default_closure(table: dict[str, list[str]]) -> set[str]:
    """What `default` enables, transitively -- as cargo would count it."""
    closure: set[str] = set()
    pending = list(table.get("default", []))
    while pending:
        name = pending.pop()
        if name in closure:
            continue
        closure.add(name)
        pending.extend(table.get(name, []))
    return closure


def arm_of(enabled: set[str]) -> str:
    """The arm a build with exactly `enabled` features models."""
    axes = {"UNSTABLE_API": True, "SHARED_MEMORY": False}
    for feature, (axis, sense) in MANIFEST_FEATURES.items():
        if feature in enabled:
            axes[axis] = sense
    return arm_id(axes["UNSTABLE_API"], axes["SHARED_MEMORY"])


def arm_features(arm: str) -> set[str]:
    """The manifest features a build must enable to BE `arm`.

    Derived by matching each feature's (axis, sense) against the arm's axes, so
    it cannot drift from `MANIFEST_FEATURES` the way a second table would.
    """
    want = arm_axes(arm)
    return {feature for feature, (axis, sense) in MANIFEST_FEATURES.items()
            if want[axis] == sense}


def manifest_default_arm(manifest: pathlib.Path) -> str:
    """The arm `wz-capi-c`'s DEFAULT feature set models, from the table itself.

    Read out of the `[features]` table rather than out of the prose beside it,
    which is the whole point: the prose is what this file adjudicates.
    """
    table = features_table(manifest)
    for feature in MANIFEST_FEATURES:
        if feature not in table:
            raise ValueError(f"{manifest}: [features] has no `{feature}`")
    return arm_of(default_closure(table))


def shell_function(path: pathlib.Path, name: str) -> str:
    """One shell function's body: `name() {` to the closing brace in column 0."""
    text = path.read_text(encoding="utf-8")
    head = re.search(rf"^{re.escape(name)}\(\)\s*\{{\s*$", text, re.M)
    if not head:
        raise ValueError(f"{path}: no function `{name}`")
    tail = re.compile(r"^\}$", re.M).search(text, head.end())
    if not tail:
        raise ValueError(f"{path}: `{name}` has no closing brace in column 0")
    return text[head.end():tail.start()]


def capi_c_test_feature_sets(text: str) -> list[set[str]]:
    """The feature set of every `cargo test -p wz-capi-c` invocation in `text`.

    COMMENT lines are dropped first. R2287 (item 624): the divergence arm pays
    its bill from this list, and a commented-out leg is not a leg -- the same
    confusion `hook_gate_boundary_gate.py` records for a fix hint that PRINTS a
    command. Measured on the committed `run-ci.sh`: dropping comments leaves the
    verdict identical (2 legs, 1 paying), and only the vacuous branch closes.
    """
    text = "\n".join(line for line in text.splitlines()
                     if not re.match(r"^\s*#", line))
    out: list[set[str]] = []
    for call in re.finditer(r"cargo test -p wz-capi-c([^\n]*)", text):
        feats: set[str] = set()
        # R2845 — `/` admitted, as in every other run-ci feature scraper.
        for spelled in re.finditer(r"--features\s+([A-Za-z0-9_,/-]+)",
                                   call.group(1)):
            feats |= {f for f in spelled.group(1).split(",") if f}
        out.append(feats)
    return out


# ── the two derivations ──────────────────────────────────────────────────────

def checkout_version(ref: pathlib.Path) -> str:
    """The version a zenoh-c source checkout SAYS it is, from `version.txt`.

    R2535 — the one input of `derive_from_upstream` that can tell 1.10.0 from
    1.10.1. Both of the files that derivation reads (`CMakeLists.txt` and
    `.github/workflows/release.yml`) are BYTE-IDENTICAL across those two tags,
    measured with `git diff 1.10.0 1.10.1 --` over them, so the answer it
    returns cannot witness which release produced it.

    Raises rather than returning a sentinel: a version this cannot read is a
    checkout that cannot be told apart from a build of another upstream, and
    `install-zenoh-c-arm.sh` already treats that as a FAIL on both of its
    routes.
    """
    text = (ref / "version.txt").read_text(encoding="utf-8").strip()
    if not text:
        raise ValueError(f"{ref}/version.txt is empty")
    return text


def grade_checkout_version(seen: str, ref: pathlib.Path) -> str | None:
    """`None` when `seen` is the pin, else the FAIL text naming both numbers.

    Split out from `cmd_derive` so the selftest can drive the DECISION rather
    than only the reader: the two-armed control this was built from is a real
    checkout moved between two tags, which no selftest can arrange.
    """
    if seen == PIN:
        return None
    return (
        f"  archive-arm FAIL: this derivation read a zenoh-c {seen}\n"
        f"    checkout and the tree pins {PIN}. The files it parses are\n"
        f"    identical across some releases, so its answer cannot say\n"
        f"    which one it came from — a derivation against the old\n"
        f"    upstream looks exactly like one against the new. Move the\n"
        f"    checkout to {PIN} (`git -C {ref} fetch --depth 1 origin\n"
        f"    tag {PIN} && git -C {ref} checkout {PIN}`) and re-run."
    )


def derive_from_upstream(ref: pathlib.Path) -> str:
    """The arm upstream's OWN release workflow builds the package with.

    The defaults come from `CMakeLists.txt`'s `declare_cache_var`, so a switch
    the workflow omits is read from upstream rather than assumed here.
    """
    cmakelists = ref / "CMakeLists.txt"
    workflow = ref / ".github" / "workflows" / "release.yml"
    if not cmakelists.is_file() or not workflow.is_file():
        raise FileNotFoundError(f"{ref} is not a zenoh-c source checkout")

    cmake_text = cmakelists.read_text(encoding="utf-8")
    values: dict[str, bool] = {}
    for axis, switch in AXES.items():
        m = re.search(
            rf"declare_cache_var\(\s*{switch}\s+(TRUE|FALSE|ON|OFF)\b", cmake_text
        )
        if not m:
            raise ValueError(f"{cmakelists}: no declared default for {switch}")
        values[axis] = m.group(1) in ("TRUE", "ON")

    lines = [
        ln for ln in workflow.read_text(encoding="utf-8").splitlines()
        if "cmake" in ln and "CPACK_PACKAGE_NAME" in ln
    ]
    if not lines:
        raise ValueError(f"{workflow}: no packaging cmake invocation found")
    arms = set()
    for line in lines:
        seen = dict(values)
        for axis, switch in AXES.items():
            m = re.search(rf"-D{switch}=(ON|OFF|TRUE|FALSE)\b", line)
            if m:
                seen[axis] = m.group(1) in ("ON", "TRUE")
        arms.add(arm_id(seen["UNSTABLE_API"], seen["SHARED_MEMORY"]))
    if len(arms) != 1:
        raise ValueError(
            f"{workflow}: packaging steps disagree on the arm: {sorted(arms)}"
        )
    return arms.pop()


def derive_from_install(prefix: pathlib.Path) -> str:
    """The arm the INSTALLED oracle is, through the shared resolver.

    Not an inlined copy: `test-zenoh-c-oracle-arm.sh` drives that file on all
    four combinations, and a probe against a copy proves nothing about what
    runs.
    """
    resolver = ROOT / "scripts" / "lib" / "zenoh-c-oracle-arm.sh"
    proc = subprocess.run(
        ["bash", str(resolver), str(prefix)], capture_output=True, text=True
    )
    if proc.returncode != 0:
        raise FileNotFoundError(proc.stderr.strip() or f"no oracle at {prefix}")
    return proc.stdout.strip()


PIN_FILE = ROOT / "scripts" / "zenoh-c-oracle.pin"


def pin_value(text: str, key: str) -> str:
    """`key`'s value in the pin file's text: its first `KEY=VALUE` line.

    A missing or empty key is an error, never an empty answer -- a pin read as
    empty would let every comparison below pass against nothing.
    """
    for line in text.splitlines():
        if line.startswith(key + "="):
            value = line[len(key) + 1:]
            if value:
                return value
            break
    raise ValueError(f"{PIN_FILE.name}: no {key}")


def installer_pin() -> str:
    return pin_value(PIN_FILE.read_text(encoding="utf-8"), "ZENOH_C_VERSION")


# ── the arm lattice (open-debt item 616) ─────────────────────────────────────

def wz_config_module():
    """The build configuration's tool, which holds the selector's rule (the zenoh-c rows of
    deploy/wz-config.toml that name a macro)."""
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import wz_config  # noqa: PLC0415 - loaded where the rule is graded, not at import

    return wz_config


def arm_header(arm: str) -> str:
    """A `zenoh_configure.h` of an installed zenoh-c built on `arm`: the macro of each axis it
    carries, as zenoh-c writes it."""
    return "".join(f"#define Z_FEATURE_{axis}\n" for axis, on in arm_axes(arm).items() if on)


def check_lattice(manifest: pathlib.Path,
                  runci: pathlib.Path,
                  builds: pathlib.Path,
                  decl: dict | None = None) -> tuple[int, list[str], list[str]]:
    """Where the DEFAULT sits, and what the divergence it accepts has to cost.

    Item 616 asked whether the default should move to the build upstream ships.
    It cannot, and the reason is a property of cargo rather than a preference:
    features are ADDITIVE, so every arm has to be `default + <features>`. With
    the default empty all four arms are reachable that way; with the shm axis in
    it, the two no-shm arms would need `--no-default-features` -- which a
    dependent enabling the default takes straight back, so the crate would be
    the wrong size in exactly the build a consumer assembles by accident.

    That decision leaves a DIVERGENCE, and a divergence nobody exercises is a
    declaration. So it is priced: a named lane leg has to RUN the feature set
    that reaches upstream's build, and the selector that turns an installed
    header into a build has to name every axis and add rather than subtract.

    Returns `(rc, report, failures)` so the selftest can read the verdict
    instead of parsing what was printed.
    """
    rc = 0
    report: list[str] = []
    fail: list[str] = []

    table = features_table(manifest)
    declared = set(table) - {"default"}
    # No exemption list on purpose. An unclassified feature is a decision a
    # round has to make -- the lattice below is SIZED from MANIFEST_FEATURES,
    # so a feature that table does not know makes it the wrong size.
    for extra in sorted(declared - set(MANIFEST_FEATURES) - CAPABILITY_FEATURES - ENGINE_FEATURES):
        fail.append(f"  archive-arm FAIL: {CAPI_C_MANIFEST} declares `{extra}`, "
                    f"which\n    MANIFEST_FEATURES does not classify. The arm "
                    f"lattice is sized from that\n    table, so an unclassified "
                    f"feature makes it the wrong size: classify it,\n    or move "
                    f"it out of this crate.")
        rc = 1
    for gone in sorted(set(MANIFEST_FEATURES) - declared):
        fail.append(f"  archive-arm FAIL: MANIFEST_FEATURES carries `{gone}` and "
                    f"the\n    manifest no longer declares it.")
        rc = 1

    # The arm lattice is over the arm axes alone: a capability the default turns on is neither
    # an axis nor a way out of additive reach, so it is left out of the closure the arms are
    # compared against. (Its forwards to `wz-capi-core/...` are left out for the same reason.)
    closure = default_closure(table) & set(MANIFEST_FEATURES)
    default_arm = arm_of(closure)
    lost = sorted(arm for arm in ARMS if not arm_features(arm) >= closure)
    if lost:
        fail.append(f"  archive-arm FAIL: the default feature set "
                    f"{sorted(closure)} puts\n    "
                    f"{', '.join('`%s`' % a for a in lost)} out of ADDITIVE reach "
                    f"-- those arms would need\n    `--no-default-features`, and a "
                    f"dependent that enables the default takes\n    it back. The "
                    f"default has to sit at the ORIGIN of every axis.")
        rc = 1

    divergence = arm_features(ARCHIVE_ARM) - closure
    legs = capi_c_test_feature_sets(runci.read_text(encoding="utf-8"))
    paying = [feats for feats in legs if feats >= divergence]
    if not divergence:
        report.append(f"  archive-arm: the default models `{default_arm}`, the "
                      f"build upstream ships -- nothing to price")
    elif not paying:
        fail.append(f"  archive-arm FAIL: the default models `{default_arm}`, "
                    f"upstream ships\n    `{ARCHIVE_ARM}`, and no `cargo test -p "
                    f"wz-capi-c` leg in {RUNCI} enables\n    {sorted(divergence)}. "
                    f"The divergence is accepted BECAUSE the other arm is\n    "
                    f"exercised; with no leg running it, moving the default is "
                    f"the only\n    honest option left.")
        rc = 1

    try:
        selector = shell_function(builds, ORACLE_FN)
        words = shell_function(builds, WORDS_FN)
    except ValueError as exc:
        fail.append(f"  archive-arm FAIL: {exc}. The selector is what turns an "
                    f"installed\n    header into a build; a selector this gate "
                    f"cannot find is one it cannot\n    grade.")
        rc = 1
        selector = words = None
    if selector is not None and words is not None:
        # The rule the selector applies is the declaration's, so the selector has to call it, and
        # the rule is graded on every arm here: for the header of each, it must add exactly that
        # arm's features to the default. An axis the rule never adds serves that oracle the
        # default build -- a size mismatch, which is a corrupted caller frame rather than a link
        # error.
        if "--drop-in-features c" not in selector:
            fail.append(f"  archive-arm FAIL: `{ORACLE_FN}` does not call `wz_config.py\n"
                        f"    --drop-in-features c`, so the arm it builds is not the one the\n"
                        f"    declaration's rule selects.")
            rc = 1
        wz_config = wz_config_module()
        decl = decl if decl is not None else wz_config.load_decl()
        for arm in sorted(ARMS):
            served = set(wz_config.drop_in_arm(decl, arm_header(arm)))
            if served != arm_features(arm):
                missing = sorted(arm_features(arm) - served)
                fail.append(f"  archive-arm FAIL: the declaration's rule serves an oracle on "
                            f"`{arm}` {sorted(served)},\n    and that arm is "
                            f"{sorted(arm_features(arm))}"
                            + (f": it never adds\n    `--features {missing[0]}`." if missing
                               else "."))
                rc = 1
        if "--no-default-features" in selector + words:
            fail.append(f"  archive-arm FAIL: `{ORACLE_FN}` or `{WORDS_FN}` uses "
                        f"`--no-default-features`.\n    Selecting an arm by "
                        f"SUBTRACTION means the default is no longer the\n    "
                        f"origin, and cargo hands a dependent the default back.")
            rc = 1

    report.append(f"  archive-arm: {len(ARMS)} arm(s) from "
                  f"{len(MANIFEST_FEATURES)} axis(es), all additively reachable "
                  f"from the default {sorted(closure)}; divergence "
                  f"{sorted(divergence)} run by {len(paying)} of {len(legs)} "
                  f"wz-capi-c test leg(s)")
    return rc, report, fail


# ── modes ────────────────────────────────────────────────────────────────────

def cmd_check() -> int:
    rc = 0

    # 1. The constant is bound to the pin. A bump re-opens the derivation.
    pin = installer_pin()
    if pin != PIN:
        print(
            f"  archive-arm FAIL: zenoh-c-oracle.pin pins zenoh-c {pin} and this\n"
            f"    file's arm was derived at {PIN}. Which build upstream publishes is\n"
            f"    a per-release fact: re-derive with `--derive --require` against a\n"
            f"    {pin} checkout and move PIN and ARCHIVE_ARM together.",
            file=sys.stderr,
        )
        rc = 1

    files = tracked_files()

    # 2. The id vocabulary is EQUAL to what the tree uses, not a subset of it.
    used: set[str] = set()
    for path in files:
        try:
            used |= set(ARM_TOKEN_RE.findall(path.read_text(encoding="utf-8")))
        except (OSError, UnicodeDecodeError):
            continue
    if used != set(ARMS):
        for dead in sorted(set(ARMS) - used):
            print(f"  archive-arm FAIL: `{dead}` is in ARMS and occurs nowhere.",
                  file=sys.stderr)
        for extra in sorted(used - set(ARMS)):
            print(f"  archive-arm FAIL: the tree uses the arm id `{extra}`, "
                  f"which ARMS does not carry.", file=sys.stderr)
        rc = 1

    # 3. The manifest a consumer opens names the arm its default models AND the
    #    arm the package is. Derived from the table, checked against the prose.
    manifest = ROOT / CAPI_C_MANIFEST
    default_arm = manifest_default_arm(manifest)
    features_prose = " ".join(
        line.strip().lstrip("#").strip()
        for line in re.search(
            r"^\[features\]$(.*?)(?=^\[|\Z)",
            manifest.read_text(encoding="utf-8"), re.M | re.S,
        ).group(1).splitlines()
        if line.strip().startswith("#")
    )
    for arm, role in ((default_arm, "its default feature set models"),
                      (ARCHIVE_ARM, "upstream publishes")):
        if not ARM_ID_RE.search(features_prose) or arm not in set(
            ARM_ID_RE.findall(features_prose)
        ):
            print(
                f"  archive-arm FAIL: {CAPI_C_MANIFEST}'s [features] table does not\n"
                f"    name `{arm}`, the arm {role}. This table is what a consumer\n"
                f"    opens to choose a build; leaving the pairing to a reader who\n"
                f"    knows to look elsewhere is what item 612 reported.",
                file=sys.stderr,
            )
            rc = 1

    # 3b-3e. The arm LATTICE. Its own function so the selftest can drive the
    #        SAME verdict over mutated manifests and mutated lane scripts --
    #        grading the committed path rather than a restatement of it.
    lattice_rc, lattice_report, lattice_fail = check_lattice(manifest,
                                                             ROOT / RUNCI, ROOT / BUILDS)
    for line in lattice_fail:
        print(line, file=sys.stderr)
    for line in lattice_report:
        print(line)
    if lattice_rc:
        rc = 1

    # 4. The prose.
    mentions, adjudicated, findings = scan(files, ARCHIVE_ARM)
    if adjudicated == 0:
        print(
            "  archive-arm FAIL: no sentence in the tree states the published\n"
            "    package's arm, so this gate adjudicated nothing. A population of\n"
            "    zero is not a pass.",
            file=sys.stderr,
        )
        rc = 1
    for finding in findings:
        print(f"  archive-arm FAIL: {finding}", file=sys.stderr)
        rc = 1
    print(f"  archive-arm: pin {PIN}; upstream publishes `{ARCHIVE_ARM}`, "
          f"{CAPI_C_MANIFEST.split('/')[1]}'s default models `{default_arm}`")
    print(f"  archive-arm: {mentions} sentence(s) name the package, "
          f"{adjudicated} state its arm, {len(findings)} disagree")
    return rc


def cmd_derive(require: bool, ref: pathlib.Path, prefix: pathlib.Path) -> int:
    rc = 0
    reached = 0

    try:
        upstream = derive_from_upstream(ref)
    except (FileNotFoundError, ValueError) as exc:
        if require:
            print(f"  archive-arm FAIL — required, and upstream's workflow could not\n"
                  f"    be read: {exc}", file=sys.stderr)
            rc = 1
        else:
            print(f"  archive-arm SKIP — no zenoh-c source checkout at {ref} ({exc})")
        upstream = None
    # R2535 — WHICH RELEASE THAT CHECKOUT IS, asserted before its answer is
    # believed. `cmd_check` above binds this file's PIN to the installer's, so a
    # bump re-opens the derivation; what nothing checked is that the re-opened
    # derivation reads the NEW upstream. It does not follow from the answer: the
    # two files `derive_from_upstream` parses are identical at 1.10.0 and
    # 1.10.1, so a stale checkout returns `unstable-shm` just as confidently.
    #
    # Measured on this workstation at R2535, which is why this exists rather
    # than being a hypothetical: `~/zenoh-c-ref` sat at 1.10.0 for the five
    # pushes after R2527 moved the pin, and `--derive --require` printed
    # "upstream's release workflow builds the package `unstable-shm`" and exited
    # 0 every time. The gate that catches a pin moving without a re-derivation
    # had inherited the very blindness it was built to escape.
    #
    # It is judged only when the checkout is THERE — an absent one is already
    # the SKIP / FAIL above, and saying it twice would turn one fact into two.
    if upstream is not None:
        reached += 1
        try:
            seen = checkout_version(ref)
        except (OSError, ValueError) as exc:
            print(f"  archive-arm FAIL: {ref} is a zenoh-c checkout whose version\n"
                  f"    cannot be read ({exc}), so which upstream this derivation\n"
                  f"    read is unknown. A check that cannot read its input must not\n"
                  f"    report green.", file=sys.stderr)
            rc = 1
        else:
            print(f"  archive-arm: the checkout at {ref} is zenoh-c {seen}")
            stale = grade_checkout_version(seen, ref)
            if stale is not None:
                print(stale, file=sys.stderr)
                rc = 1
        print(f"  archive-arm: upstream's release workflow builds the package "
              f"`{upstream}`")
        if upstream != ARCHIVE_ARM:
            print(f"  archive-arm FAIL: this file says `{ARCHIVE_ARM}` and upstream's\n"
                  f"    own release workflow says `{upstream}`. Upstream is the fact;\n"
                  f"    move ARCHIVE_ARM and re-run `--check` for the sentences.",
                  file=sys.stderr)
            rc = 1

    try:
        installed = derive_from_install(prefix)
    except FileNotFoundError as exc:
        if require:
            print(f"  archive-arm FAIL — required, and no oracle is installed at\n"
                  f"    {prefix}: {exc}", file=sys.stderr)
            rc = 1
        else:
            print(f"  archive-arm SKIP — no installed oracle at {prefix}")
        installed = None
    if installed is not None:
        reached += 1
        print(f"  archive-arm: the oracle installed at {prefix} is `{installed}`")
        if installed != ARCHIVE_ARM:
            print(f"  archive-arm FAIL: the oracle at {prefix} is `{installed}` and\n"
                  f"    the published package is `{ARCHIVE_ARM}`. Either that prefix\n"
                  f"    holds a source build rather than the package, or the package\n"
                  f"    moved; the lanes that compare wz against it assume the latter.",
                  file=sys.stderr)
            rc = 1

    if require and reached == 0:
        print("  archive-arm FAIL — required and NEITHER derivation ran.",
              file=sys.stderr)
        rc = 1
    return rc


# ── selftest ─────────────────────────────────────────────────────────────────

def cmd_selftest() -> int:
    """Fixtures written to a temporary tree, because this file is scanned.

    Each case is a shape a per-line or phrase-list implementation lets through.
    """
    passed = 0
    failed = 0

    def case(name: str, ok: bool) -> None:
        nonlocal passed, failed
        if ok:
            passed += 1
        else:
            failed += 1
            print(f"  archive-arm selftest FAIL: {name}", file=sys.stderr)

    with tempfile.TemporaryDirectory() as tmp:
        d = pathlib.Path(tmp)

        # The claim WRAPPED across two comment lines. A per-line scan sees
        # neither half as a claim.
        wrapped = d / "wrapped.rs"
        wrapped.write_text(
            "//! The published standalone archive is the\n"
            "//! no-unstable build.\n"
            "fn main() {}\n"
        )
        _, adj, findings = scan([wrapped], "unstable-shm")
        case("a wrapped stale claim is adjudicated", adj == 1)
        case("a wrapped stale claim is a finding", len(findings) == 1)

        # The same sentence, correct. It must PASS -- a gate that reds on the
        # right answer teaches nothing.
        good = d / "good.rs"
        good.write_text("//! The published archive is the `unstable-shm` build.\n")
        _, adj, findings = scan([good], "unstable-shm")
        case("the canonical form passes", adj == 1 and not findings)

        # A DIFFERENT arm id sitting next to the package.
        both = d / "both.sh"
        both.write_text(
            "# The published archive (`nounstable`) and the CI build\n"
            "# (`unstable-shm`) are different oracles.\n"
        )
        _, adj, findings = scan([both], "unstable-shm")
        case("the nearer arm id is the one judged", adj == 1 and len(findings) == 1)

        # The SAME two ids, the other way round: the package resolves to the
        # derived arm and the other id belongs to something else. This is the
        # shape a "names any other arm" rule got wrong, so it is a fixture.
        contrast = d / "contrast.rs"
        contrast.write_text(
            "//! That archive resolves as `unstable-shm`, so building from\n"
            "//! source is the only route to a `nounstable` oracle now.\n"
        )
        _, adj, findings = scan([contrast], "unstable-shm")
        case("a correct contrast passes", adj == 1 and not findings)

        # A REFUTATION, which is what removing the history escape had to keep
        # writable: the true id sits nearest and the refuted one follows.
        refute = d / "refute.md"
        refute.write_text(
            "The published archive is the `unstable-shm` build at every "
            "release measured, and was never `nounstable`.\n"
        )
        _, adj, findings = scan([refute], "unstable-shm")
        case("a refutation passes", adj == 1 and not findings)

        # A macro the arm does not carry. Driven with an arm that has an axis
        # OFF, because the shipped arm carries both and could never fail this.
        macro = d / "macro.md"
        macro.write_text(
            "The published archive is the `nounstable` build, "
            "carrying `Z_FEATURE_UNSTABLE_API`.\n"
        )
        _, adj, findings = scan([macro], "nounstable")
        case("a macro the arm lacks is a finding", adj == 1 and len(findings) == 1)

        # A version literal buys NOTHING. There is no history escape, and this
        # is the fixture that says so: the same stale claim, dated, still reds.
        dated = d / "dated.sh"
        dated.write_text(
            "# At 1.5.0 the published archive was the `nounstable` build.\n"
        )
        _, adj, findings = scan([dated], "unstable-shm")
        case("dating a stale claim does not excuse it",
             adj == 1 and len(findings) == 1)

        # Mentions the package, claims nothing. Not a subject.
        mention = d / "mention.sh"
        mention.write_text("# Fetch the release archive and unpack it.\n")
        mentions, adj, findings = scan([mention], "unstable-shm")
        case("a bare mention is not adjudicated", mentions == 1 and adj == 0)

        # A CODE line must not join the prose around it into one sentence.
        code = d / "code.yml"
        code.write_text(
            "# The published archive is the `unstable-shm` build.\n"
            "  key: zenoh-c-shm-cache\n"
            "# It is fetched once.\n"
        )
        _, adj, findings = scan([code], "unstable-shm")
        case("code does not join prose", adj == 1 and not findings)

        # The manifest reader walks the feature CLOSURE, not the literal list.
        man = d / "Cargo.toml"
        man.write_text(
            "[features]\n"
            'default = ["archive-arm"]\n'
            'archive-arm = ["zenoh-c-shared-memory"]\n'
            "zenoh-c-no-unstable-api = []\n"
            "zenoh-c-shared-memory = []\n"
            "\n[dependencies]\n"
        )
        case("the default arm follows the feature closure",
             manifest_default_arm(man) == "unstable-shm")
        man.write_text(
            "[features]\n"
            "zenoh-c-no-unstable-api = []\n"
            "zenoh-c-shared-memory = []\n"
            "\n[dependencies]\n"
        )
        case("an absent default is the bare arm",
             manifest_default_arm(man) == "unstable")

        # The arm-id tokeniser: `no-unstable` is not the `unstable` id, and
        # `unstable-shm` is not the `unstable` id either.
        case("`no-unstable` is not an arm id",
             set(ARM_ID_RE.findall("the no-unstable build")) == set())
        case("a bare adjective is not an arm id",
             set(ARM_ID_RE.findall("built without unstable")) == set())
        case("`unstable-shm` reads whole",
             set(ARM_ID_RE.findall("the `unstable-shm` build")) == {"unstable-shm"})

        # The axis inversion is a search over `arm_id`, so it cannot drift.
        case("arm_axes inverts arm_id",
             all(arm_id(unstable=arm_axes(n)["UNSTABLE_API"],
                        shm=arm_axes(n)["SHARED_MEMORY"]) == n
                 for n in ARMS))

        # Sentence splitting must not break a filename or a version.
        case("a filename is not a sentence end",
             len(sentences("Run install-zenoh-c.sh first. Then build.")) == 2)
        case("a version is not a sentence end",
             len(sentences("The pin is 1.10.0 today.")) == 1)

        # ── the CHECKOUT VERSION (R2535) ─────────────────────────────────
        #
        # `--derive` reads two files that are byte-identical across 1.10.0 and
        # 1.10.1, so its answer cannot witness which release it came from. The
        # reader and the decision are driven separately: the reader over real
        # files, the decision over the pin, so neither can pass by standing in
        # for the other.
        ck = d / "checkout"
        ck.mkdir()
        (ck / "version.txt").write_text(f"{PIN}\n")
        case("a checkout states its version", checkout_version(ck) == PIN)
        case("the pin passes", grade_checkout_version(PIN, ck) is None)

        # The mutation is DERIVED from `PIN` rather than spelled, so it cannot
        # silently stop mutating when the pin moves -- the class R2534 paid for
        # in `sn_resolution_words.py`'s own selftest.
        older = PIN.rsplit(".", 1)[0] + ".0" if PIN.rsplit(".", 1)[1] != "0" \
            else PIN + ".0"
        stale_msg = grade_checkout_version(older, ck)
        case("a checkout that is not the pin reds",
             stale_msg is not None and older in stale_msg and PIN in stale_msg)

        # An unreadable version is a FAIL rather than a pass: the reader raises
        # and `cmd_derive` turns that into rc=1.
        (ck / "version.txt").write_text("   \n")
        empty_raised = False
        try:
            checkout_version(ck)
        except ValueError:
            empty_raised = True
        case("an empty version.txt raises", empty_raised)
        (ck / "version.txt").unlink()
        absent_raised = False
        try:
            checkout_version(ck)
        except OSError:
            absent_raised = True
        case("an absent version.txt raises", absent_raised)

        # ── the lattice arms (item 616) ──────────────────────────────────
        #
        # Driven through `check_lattice`, the SAME function `--check` calls,
        # over mutated copies of the two files it reads. Each mutation is one
        # a round could plausibly make, and each case pins the phrase its own
        # arm produces -- a case that reds for a neighbour's reason is not a
        # control.
        good_manifest = (
            "[features]\n"
            "zenoh-c-no-unstable-api = []\n"
            "zenoh-c-shared-memory = []\n"
            "\n[dependencies]\n"
        )
        good_builds = (
            "wz_capi_c_over_default() {\n"
            '    a="$(python3 scripts/lib/wz_config.py --drop-in-features c "$h")"\n'
            '    echo "$a"\n'
            "}\n"
            "wz_capi_c_oracle_words() {\n"
            '    echo "--features $(wz_capi_c_over_default)"\n'
            "}\n"
        )
        good_runci = (
            "layer_c1cc() {\n"
            "    cargo test -p wz-capi-c --quiet\n"
            "    cargo test -p wz-capi-c --features zenoh-c-shared-memory "
            "--quiet\n"
            "}\n"
        )
        # The declaration's two arm rows, as deploy/wz-config.toml writes them.
        good_decl = {"caps": {}, "switches": [
            {"original": "zenoh-c", "switch": "unstable", "class": "maps",
             "anchor": "wz-capi-c/zenoh-c-no-unstable-api", "macro": "Z_FEATURE_UNSTABLE_API",
             "sense": "inverse", "note": "x"},
            {"original": "zenoh-c", "switch": "shared-memory", "class": "maps",
             "anchor": "wz-capi-c/zenoh-c-shared-memory", "macro": "Z_FEATURE_SHARED_MEMORY",
             "note": "x"},
        ]}

        def lattice(manifest_text: str, runci_text: str,
                    decl: dict = good_decl, builds_text: str = good_builds) -> tuple[int, str]:
            (d / "lat.toml").write_text(manifest_text)
            (d / "lat.sh").write_text(runci_text)
            (d / "lat-builds.sh").write_text(builds_text)
            code, _, failures = check_lattice(d / "lat.toml", d / "lat.sh", d / "lat-builds.sh",
                                              decl)
            return code, "\n".join(failures)

        rc_ok, _ = lattice(good_manifest, good_runci)
        case("the committed shape passes", rc_ok == 0)

        rc_bad, why = lattice(
            good_manifest.replace("[features]\n",
                                  '[features]\ndefault = ["zenoh-c-shared-memory"]\n'),
            good_runci)
        case("a default off the origin loses two arms",
             rc_bad == 1 and "out of ADDITIVE reach" in why
             and "`nounstable`" in why and "`unstable`" in why)

        rc_bad, why = lattice(
            good_manifest.replace("\n[dependencies]",
                                  "zenoh-c-something-else = []\n\n[dependencies]"),
            good_runci)
        case("an unclassified feature is refused",
             rc_bad == 1 and "does not classify" in why)

        # Red if the engine is left out of the classification: an engine selects no arm, so a
        # manifest that declares it passes, and one that declares an engine it does not know is
        # refused.
        rc_engines, _ = lattice(
            good_manifest.replace("\n[dependencies]", "os-host = []\n\n[dependencies]"),
            good_runci)
        case("the engine feature is classified, no arm", rc_engines == 0)
        rc_bad, why = lattice(
            good_manifest.replace("\n[dependencies]", "engine-tokio = []\n\n[dependencies]"),
            good_runci)
        case("an engine the crate does not have is refused",
             rc_bad == 1 and "`engine-tokio`" in why and "does not classify" in why)

        rc_bad, why = lattice(good_manifest, good_runci.replace(
            "    cargo test -p wz-capi-c --features zenoh-c-shared-memory "
            "--quiet\n", ""))
        case("an unpriced divergence is refused",
             rc_bad == 1 and "no `cargo test -p wz-capi-c` leg" in why)

        # R2287 (item 624). The leg that pays the divergence has to RUN. A
        # commented-out one satisfied the first cut of this arm, which is the
        # vacuity that made the bill payable with a string.
        rc_bad, why = lattice(good_manifest, good_runci.replace(
            "    cargo test -p wz-capi-c --features zenoh-c-shared-memory "
            "--quiet\n",
            "    # cargo test -p wz-capi-c --features zenoh-c-shared-memory\n"))
        case("a COMMENTED-OUT leg does not pay the divergence",
             rc_bad == 1 and "no `cargo test -p wz-capi-c` leg" in why)

        rc_bad, why = lattice(good_manifest, good_runci,
                              {**good_decl, "switches": good_decl["switches"][:1]})
        case("a rule blind to an axis is refused",
             rc_bad == 1 and "never adds" in why and "zenoh-c-shared-memory" in why)

        inverted = [dict(good_decl["switches"][0]), good_decl["switches"][1]]
        del inverted[0]["sense"]
        rc_bad, why = lattice(good_manifest, good_runci, {**good_decl, "switches": inverted})
        case("a rule reading an inverse axis the other way round is refused",
             rc_bad == 1 and "serves an oracle on" in why)

        rc_bad, why = lattice(good_manifest, good_runci, builds_text=good_builds.replace(
            'echo "--features', 'echo "--no-default-features --features'))
        case("selecting an arm by subtraction is refused",
             rc_bad == 1 and "SUBTRACTION" in why)

        rc_bad, why = lattice(good_manifest, good_runci, builds_text=good_builds.replace(
            "--drop-in-features c", "--features pico"))
        case("a selector that does not call the declaration's rule is refused",
             rc_bad == 1 and "does not call" in why)

        rc_bad, why = lattice(good_manifest, good_runci, builds_text=good_builds.replace(
            "wz_capi_c_over_default() {", "_some_other_name() {"))
        case("a selector this gate cannot find is not a pass",
             rc_bad == 1 and "no function" in why)
        rc_bad, why = lattice(good_manifest, good_runci, builds_text=good_builds.replace(
            "wz_capi_c_oracle_words() {", "_some_other_name() {"))
        case("a words function this gate cannot find is not a pass",
             rc_bad == 1 and "no function" in why)

        # The lattice itself, so the two derivations cannot drift apart.
        case("arm_features round-trips through arm_of",
             all(arm_of(arm_features(a)) == a for a in ARMS))
        case("the committed default is the origin",
             arm_features("unstable") == set())

        # The pin file. A comment that mentions the key must not be read as the
        # key, and an absent or empty key must raise rather than answer "".
        pin_text = "# ZENOH_C_VERSION=0.0.0\nZENOH_C_VERSION=9.9.9\nOTHER=x\n"
        case("the pin is the KEY= line, not a comment naming it",
             pin_value(pin_text, "ZENOH_C_VERSION") == "9.9.9")
        for label, text in (("absent", "OTHER=x\n"), ("empty", "ZENOH_C_VERSION=\n")):
            try:
                pin_value(text, "ZENOH_C_VERSION")
                refused = False
            except ValueError:
                refused = True
            case(f"a {label} pin key is refused", refused)
        case("the committed pin file names every key its readers use",
             all(pin_value(PIN_FILE.read_text(encoding="utf-8"), k)
                 for k in ("ZENOH_C_VERSION", "ZENOH_C_ARCHIVE",
                           "ZENOH_C_RELEASE_URL", "ZENOH_C_SOURCE_URL",
                           "ZENOH_C_SOURCE_SHA256",
                           # the targets install-zenoh-c.sh maps `uname -m` to
                           "ZENOH_C_SHA256_x86_64-unknown-linux-gnu",
                           "ZENOH_C_SHA256_aarch64-unknown-linux-gnu")))
        digests = [line.split("=", 1)[1]
                   for line in PIN_FILE.read_text(encoding="utf-8").splitlines()
                   if line.startswith(("ZENOH_C_SHA256_", "ZENOH_C_SOURCE_SHA256="))]
        case("every pinned digest is a SHA-256 in lowercase hex",
             bool(digests) and all(re.fullmatch(r"[0-9a-f]{64}", d) for d in digests))

        # Where the oracle is read: a named location is the caller's, and an unnamed one is the
        # `zenoh-c` fixture's tree path, under the artifact root when one is set; an empty value
        # names nothing, as the shell's `${VAR:-}` reads it.
        case("a named prefix and source are read where they are named",
             oracle_prefix({"WZ_ZENOH_C_PREFIX": "/p"}) == pathlib.Path("/p")
             and oracle_source({"WZ_ZENOH_C_REF": "/r"}) == pathlib.Path("/r"))
        case("an unnamed prefix and source are the zenoh-c fixture's tree paths",
             oracle_prefix({}) == ROOT / "target/zenoh-c"
             and oracle_source({"WZ_ZENOH_C_REF": ""}) == ROOT / "target/zenoh-c-ref")
        case("the fixture's tree paths move with the artifact root",
             oracle_prefix({"WZ_ARTIFACT_ROOT": str(d)}) == d / "target/zenoh-c"
             and oracle_source({"WZ_ARTIFACT_ROOT": str(d)}) == d / "target/zenoh-c-ref")

    print(f"  archive-arm selftest: {passed}/{passed + failed} arm(s) pass")
    return 1 if failed else 0


def main() -> int:
    ap = argparse.ArgumentParser(description="the published zenoh-c package's arm")
    ap.add_argument("--arm", action="store_true",
                    help="print the published package's arm id and exit")
    ap.add_argument("--check", action="store_true",
                    help="adjudicate the tree's sentences (needs no external input)")
    ap.add_argument("--derive", action="store_true",
                    help="re-derive the fact from upstream and from the install")
    ap.add_argument("--require", action="store_true",
                    help="with --derive, an absent input is a FAIL rather than a SKIP")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--ref", default=None,
                    help="zenoh-c source checkout "
                         "(default $WZ_ZENOH_C_REF or the zenoh-c fixture's)")
    ap.add_argument("--prefix", default=None,
                    help="install prefix (default $WZ_ZENOH_C_PREFIX or the zenoh-c fixture's)")
    args = ap.parse_args()

    if not (args.arm or args.check or args.derive or args.selftest):
        ap.error("one of --arm / --check / --derive / --selftest is required")

    rc = 0
    if args.arm:
        print(ARCHIVE_ARM)
    if args.selftest:
        rc |= cmd_selftest()
    if args.check:
        rc |= cmd_check()
    if args.derive:
        ref = pathlib.Path(args.ref) if args.ref else oracle_source()
        prefix = pathlib.Path(args.prefix) if args.prefix else oracle_prefix()
        rc |= cmd_derive(args.require, ref, prefix)
    return rc


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
