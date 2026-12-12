#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh upstream_feature_census by
# every caller of the gate. This file stays for --upstream, which reads a
# machine's provisioned upstream, a driver's work the port refuses, and for the
# modules that import it until they are ported: host-bench/ap_matrix.py,
# lib/family_notice_gate.py, lib/rust_api_surface.py,
# lib/upstream_citation_anchor_gate.py, lib/z8_upstream_suite.py.

"""R2162 (no register item) — the upstream `zenoh` crate's CAPABILITY FEATURES
as a denominator, and the wz cargo feature that answers each one as the
numerator.

It answers for open-debt item 199, which lives in the agent-memory register
OUTSIDE this tree and therefore has no `debt-` id to cite — the same position
`debt_plane_census.py` and `deepenable_audit.py` record for themselves.

## The gap this closes

Item 199 recorded a measurement: of the zenoh crate's 19 capability-shaped
cargo features, 18 have a wz counterpart and one (`tracing-instrument`) does
not. That number was arrived at by reading upstream's manifest once, by hand,
and NOTHING in this tree re-derived it afterwards. Two things follow, and both
are the failure mode this project keeps paying for:

  * upstream growing a capability feature is INVISIBLE here. `zenoh` 1.5.0
    declares `transport_quic_datagram`, which zenoh 1.0 did not; a wz that had
    never heard of QUIC datagrams would have graded 18/18 and reported full
    coverage of a surface that had moved.
  * the 18 is a remembered number. Item 47's whole family is "a register reason
    outlives the code", and a coverage fraction nobody re-runs is that.

Every other instrument over wz's capability surface — the A3 grade,
`audit-catalog-status.sh`, `apfull_membership.py` — starts from a WZ ATOM and
asks what became of it. Starting from upstream is the only direction that can
see a capability wz has never heard of, and before this script the config
census (`HONOURED_CONFIG_KEYS` and its unhonoured half) was the only instrument
in the tree that ran that direction over a zenoh surface. This is the second.

## The two arms, and why they are separate invocations

**The SHAPE arm** (default) needs no upstream checkout. It reads the wz side
with cargo's own parse and asks whether `ANSWERS` is well formed: every wz
feature it names is really declared by a workspace member, every upstream
feature is judged exactly once, and every UNANSWERED row cites the open-debt
item that owns it. That arm has its input on every machine, so it runs in the
fast static lane (Layer C0) with nothing built.

**The UPSTREAM arm** (`--upstream`) needs a zenoh source tree, and asks the
question the shape arm structurally cannot: does the pinned surface still equal
what upstream declares? Both directions FAIL —

  * upstream declares a feature no row and no exclusion names: a capability
    arrived UNJUDGED. This is the direction the item was blind in.
  * a row or an exclusion names a feature upstream no longer declares: the
    table has outlived its subject.

It runs in Layer Z, beside `deepenable_audit.py`, because that is the lane whose
oracle IS the pinned upstream. Without an anchor it exits 2 and names every path
it tried — a gate that cannot read its input must not report green, which is the
rule the schema pin and `deepenable_audit.py` already apply.

⚠ R2164 — the input is PROVISIONED, not assumed. R2162 put this arm on Layer Z
reasoning "the lane builds zenohd, so the source is there". The hosted lane
restores `target/zenohd` from a cache and on a hit never runs
`build-zenohd.sh` at all, so the source was absent on every cached run and the
arm exited 2 for four consecutive pushes. `build-zenohd.sh` now installs
cargo's own answer as `zenoh-cargo-metadata.json` INSIDE that cached directory,
which is why the anchor chain below is (kind, path) rather than a list of
manifests. The cache key hashes `build-zenohd.sh`, so changing that script is
itself what retires every cache entry predating the artifact.

⚠ The default run PRINTS that the upstream arm was deferred, by name. A skip
that says nothing reads exactly like coverage.

## Why the exclusions are mostly DERIVED rather than listed

The manifest's `[features]` table is not the population. Two of its entries are
not capabilities at all and both are recognisable mechanically, so they are
recognised mechanically rather than typed into a list that would go stale:

  * `default` — an aggregate of other rows, by name.
  * the IMPLICIT feature cargo synthesises for an optional dependency
    (`zenoh-shm = ["dep:zenoh-shm"]`). It is the dependency-enabling half of
    `shared-memory`, which is the capability. Derived as "the feature's name is
    an optional dependency of the package AND its body is exactly that dep".
    ⚠ This one is INVISIBLE to a reader of `zenoh/Cargo.toml` — it appears in
    no `[features]` table there. Asking cargo rather than the file is what
    surfaces it, and it is why this script uses `cargo metadata` and not a TOML
    read.

Only `PINNED_NON_CAPABILITY` is typed by hand, because "this feature gates
visibility of internals rather than a capability" is a judgement no field
carries. Each entry states its reason, and the upstream arm holds it to the
same both-directions rule as the answered rows: an exclusion for a feature
upstream dropped is as much a stale fact as a missing row.

## What this does NOT claim

That wz's counterpart is as DEEP as upstream's. `transport-link-serial`
answering `transport_serial` says wz has a serial link feature, not that it
carries every parameter zenoh's does. That is open-debt item 200's question
(the depth axis), and item 220's for the config surface; this script is the
BREADTH axis and says so rather than letting a reader take a full table for a
full implementation.

Usage:
    python3 scripts/lib/upstream_feature_census.py            # shape arm
    python3 scripts/lib/upstream_feature_census.py --upstream # + upstream arm
    python3 scripts/lib/upstream_feature_census.py --selftest
"""

from __future__ import annotations

import argparse
import glob
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import oracle_store  # noqa: E402
import upstream_release_distance as urd  # noqa: E402
from artifact_root import artifact  # noqa: E402

WORKSPACE_MANIFEST = ROOT / "crates" / "Cargo.toml"

# The upstream this census grades, keyed the way the shared pin deriver keys it.
# R2540 — reading the pin through `urd` rather than re-spelling a fourth copy
# of `build-zenohd.sh`'s parse is the point: item 690's whole subject is a pin
# spelled in more places than read one.
UPSTREAM_URL = "https://github.com/eclipse-zenoh/zenoh"

UPSTREAM_PACKAGE = "zenoh"
# The pinned upstream. build-zenohd.sh asserts the same equality against the
# same checkout before it builds the oracle, for the same reason: a cache that
# later resolves a different zenoh must fail fast rather than silently regrade
# the surface. Bumping it is a round that RE-JUDGES the table below.
#
# R2230 (open-debt item 579) — 1.5.0 -> 1.10.0, and the re-judgement is recorded
# rather than asserted. The refusal above did its job: R2229 moved the pin and
# this gate stopped Layer Z rather than regrading 19 rows against a surface
# nobody had looked at. Measured on the move: every existing row still names a
# feature 1.10.0 declares (no row outlived its subject), and TWO arrived
# unjudged. `test` became a PINNED_NON_CAPABILITY and `uring` became an
# UNANSWERED row — see both for the evidence each was judged on.
#
# R2540 (open-debt item 690) — the comment above asserted a binding this file
# did not make. `build-zenohd.sh` does assert the same equality, but only when
# it RUNS: on a machine whose zenoh checkout was provisioned by hand, this
# constant and that checkout can be stale TOGETHER, agree, and report green,
# while hosted CI — which provisions AT the pin — is the only place that ever
# disagrees. That is the shape R2535 paid a hosted red for. `pin_arm` below now
# makes the binding in code, in the DEFAULT mode, so it is readable offline and
# without a provisioned tree.
UPSTREAM_VERSION = "1.10.2"

# Features that are upstream capability toggles by shape but not by meaning.
# `default` and the implicit optional-dep feature are DERIVED (see the module
# doc); these three are not derivable and are named with their reason.
PINNED_NON_CAPABILITY: dict[str, str] = {
    "internal": (
        "widens the VISIBILITY of zenoh-internal items to other zenoh crates "
        "(zenoh-keyexpr's, "
        '`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @ `#[cfg(feature = "internal")]`'
        ", et al). It gates no capability an operator "
        "can deploy -- a node built with and without it speaks the same wire"
    ),
    "internal_config": (
        "un-hides config-struct internals to zenoh's own crates. Same shape as "
        "`internal`, one crate narrower"
    ),
    "test": (
        "R2230: ARRIVED in 1.10.0. It exposes zenoh-transport's own test "
        "scaffolding -- its helpers module "
        "(`io/zenoh-transport/src/unicast/mod.rs` @ `pub mod test_helpers;`), "
        "the transport manager builder's test constructor "
        "(`io/zenoh-transport/src/manager.rs` @ `pub fn build_test(self, handler: Arc<dyn TransportEventHandler>)`), "
        "and the auth unit tests "
        '(`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `#[cfg(all(test, feature = "test"))]`). '
        "Same class as `internal`: a visibility toggle over items "
        "upstream wrote for its own suite, gating no capability an operator can "
        "deploy, and a node built with and without it speaks the same wire"
    ),
}

# The census proper: one row per upstream CAPABILITY feature.
#
# `wz` is the cargo feature in THIS workspace that answers it -- the anchor, and
# it is a cargo feature rather than a prose description on purpose (R2150: an
# anchor must be in the code, because a comment is not a mechanism). The shape
# arm holds every one against cargo's own view of the workspace, so a renamed or
# deleted wz feature reds here instead of leaving a row pointing at nothing.
#
# `wz = None` means UNANSWERED, and the note must cite the open-debt item that
# owns it. An unanswered row is not a defect in this table -- it is the table
# working.
ANSWERS: tuple[tuple[str, str | None, str], ...] = (
    (
        "auth_pubkey",
        "access-extauth-pubkey",
        "the RSA-keypair handshake extension; wz drives it against a real "
        "zenohd in pubkey_zenohd_interop",
    ),
    (
        "auth_usrpwd",
        "access-extauth-usrpwd",
        "the user/password handshake extension",
    ),
    (
        "plugins",
        "plugin-host-trait",
        "the compiled-in plugin HOST surface -- upstream's `zenoh::api::plugins` "
        "(PluginControl / PluginStatus) behind the same toggle",
    ),
    (
        "runtime_plugins",
        "adminspace-config-hotreload",
        "the config-diff-driven runtime plugin lifecycle -- upstream gates its "
        "adminspace legs on this "
        "(`zenoh/src/net/runtime/adminspace.rs` @ `diffs.push(PluginDiff::Start(request))`), "
        "and wz's hot-reload feature is "
        "the same surface over its own registry",
    ),
    (
        "shared-memory",
        "transport-shm",
        "the SHM buffer plane; `session-extshm` composes it for the "
        "establishment extension",
    ),
    ("stats", "transport-stats", "per-transport counters"),
    ("transport_multilink", "transport-multilink", "several links per session"),
    ("transport_compression", "transport-compression", "the batch compression codec"),
    ("transport_quic", "transport-link-quic", "the QUIC stream link"),
    (
        "transport_quic_datagram",
        "transport-link-quic-datagram",
        "the QUIC DATAGRAM link -- upstream added it after 1.0, which is the "
        "kind of arrival only this direction can see",
    ),
    ("transport_serial", "transport-link-serial", "the serial link"),
    ("transport_unixpipe", "transport-link-unixpipe", "the named-pipe link"),
    ("transport_tcp", "transport-link-tcp", "the TCP link"),
    ("transport_tls", "transport-link-tls", "the TLS link"),
    ("transport_udp", "transport-link-udp", "the UDP link"),
    (
        "transport_unixsock-stream",
        "transport-link-unixsock",
        "the unix-domain stream link",
    ),
    ("transport_ws", "transport-link-ws", "the WebSocket link"),
    ("transport_vsock", "transport-link-vsock", "the AF_VSOCK link"),
    (
        "tracing-instrument",
        "tracing-instrument",
        "the facade's forwarding feature, to zenoh-runtime's "
        '(`commons/zenoh-runtime/src/lib.rs` @ `#[cfg(feature = "tracing-instrument")]`), '
        "zenoh-task's "
        '(`commons/zenoh-task/src/lib.rs` @ `#[cfg(feature = "tracing-instrument")]`), '
        "the platform's (`wz_platform`) and the tokio runtime's: the caller's "
        "tracing span rides onto the runtime a future is spawned on, for every "
        "spawn of the family's pool, of a `TaskController` or "
        "`TerminatableTask`, and of either engine, which takes the span "
        "current at `open` (or at a scout, or at a close) onto the threads and "
        "local tasks it does that work on through the one carrier both cross "
        "with (`caller_span::CallerSpan`), the tokio engine's runtime spawns "
        "carrying it on (`runtime_pool::in_caller_span`), as upstream's "
        "`open` spawns its transport tasks and runs its close in the caller's "
        "context. An instrumentation axis, not a protocol capability: each of "
        "those crates' tests runs a spawn with the feature on and off, and the "
        "facade's open a session inside a span and close it inside another, and "
        "find its callbacks (on either engine), its faces' spans (on the tokio "
        "engine) and its close under them exactly when the feature is on",
    ),
    (
        "unstable",
        "unstable",
        "the facade's `unstable`, which opens the unstable half of the zenoh "
        "crate's public API and forwards to the config, keyexpr and protocol "
        "crates' own. R3406 had it UNANSWERED until the compatibility crate "
        "(open-debt item 910) existed; the surface gate "
        "(`rust_api_surface.py`) now holds the facade's `unstable` arm to "
        "upstream's line for line, as it does the default arm",
    ),
    (
        "uring",
        "runtime-tokio-uring",
        "the io_uring fixed-buffer read adapter (`uring.rs`) and the reactor "
        "that drives it (`uring_reactor.rs`); on Linux a TCP, unix-domain "
        "stream, unixpipe or vsock link picks the ring body when the feature "
        "is on (`StreamReadDriver::choose_ring`), and so does a dialed, "
        "connected UDP link (`UdpReadDriver`), as upstream's "
        "dispatch "
        "(`io/zenoh-transport/src/unicast/universal/link.rs` @ `async fn rx_task_uring(`) "
        "picks it for a link whose descriptor answers "
        "(`io/zenoh-transport/src/unicast/universal/link.rs` @ `link.link.get_fd()?`) "
        "(`link_ring_fd.rs` holds the table row by row). The reactor cuts a "
        "stream link's completions by its length prefixes and hands a "
        "datagram link's up one datagram per frame, upstream's two ring reads ("
        "`io/zenoh-transport/src/unicast/universal/link.rs` @ `r.setup_fragmented_read(link.link.get_fd()?, ring_cb)` and "
        "`io/zenoh-transport/src/unicast/universal/link.rs` @ `r.setup_read(link.link.get_fd()?, ring_cb)`"
        "); an unconnected UDP socket "
        "stays off the ring on both sides. ARRIVED in 1.10.0 and was judged "
        "UNANSWERED at R2230 on the belief that wz had no io_uring path and "
        "that `uring.rs` shared only a name with it; both were wrong, and the "
        "module headers that said no link selects it were stale too. It adds "
        "no link scheme and moves no byte on the wire, so it is a row and not "
        "an exclusion on this table's own precedent: `stats` and "
        "`tracing-instrument` are rows though neither touches the wire, while "
        "every PINNED_NON_CAPABILITY entry is a VISIBILITY toggle",
    ),
)

# The rows whose wz feature answers PART of the upstream capability, and what is owed.
#
# Two verdicts could not say "the feature exists and is narrower than upstream's", and rows sat
# UNANSWERED after wz had grown a counterpart because the only other word was a claim of equality
# nobody had checked: the labels outlived the code. A PARTIAL row names the wz feature that gives
# the part (it is in `ANSWERS` with a feature, held against cargo like every answered row) and
# states the part that is not, citing the register item that owns it. This is not the depth axis
# (open-debt item 200), which says of EVERY answered row that wz's counterpart may be shallower
# than upstream's: a PARTIAL row is one whose missing part is KNOWN and named.
PARTIAL: dict[str, str] = {}

# The shape a note must have to hand a row's residue to the register. Checked,
# not trusted: an UNANSWERED row whose note cites nothing is a gap with no owner.
DEBT_CITATION = "open-debt item "


class InputError(RuntimeError):
    """The census cannot read an input. Never a pass -- always exit 2."""


def _cargo_metadata(manifest: Path) -> dict:
    cmd = [
        "cargo",
        "metadata",
        "--format-version=1",
        "--no-deps",
        "--manifest-path",
        str(manifest),
    ]
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    except FileNotFoundError as e:
        raise InputError("cargo is not on PATH") from e
    if proc.returncode != 0:
        raise InputError(
            f"`cargo metadata --manifest-path {manifest}` failed "
            f"(rc={proc.returncode}): {proc.stderr.strip() or '<no stderr>'}"
        )
    return json.loads(proc.stdout)


def workspace_features() -> dict[str, list[str]]:
    """Every cargo feature any workspace member declares, to its owning crates.

    Raises rather than returning a partial answer: a census that cannot read its
    input must not report coverage.
    """
    md = _cargo_metadata(WORKSPACE_MANIFEST)
    owners: dict[str, list[str]] = {}
    for pkg in md["packages"]:
        for feature in pkg.get("features", {}):
            owners.setdefault(feature, []).append(pkg["name"])
    if not owners:
        raise InputError(
            "the workspace declares NO cargo features -- a population of zero "
            "would report green about nothing"
        )
    return owners


def upstream_anchors() -> list[tuple[str, Path]]:
    """Every place the pinned zenoh feature table is looked for, in order.

    Each entry is `(kind, path)`. A `manifest` is read by asking cargo; a
    `metadata` is cargo's own answer, already recorded. Both end at the same
    structure, and keeping the KIND explicit is what stops a reader assuming the
    chain is homogeneous the way it was when every entry was a Cargo.toml.

    The chain deliberately mirrors `scripts/build-zenohd.sh`: the census and the
    reference oracle must not be able to disagree about WHICH upstream they mean.
    Absolute paths are resolved per machine and never written into a tracked
    file (the CLAUDE.md rule) -- hence an env override and $HOME-relative globs.

    ORDER, and why the installed answer outranks a live checkout: an operator's
    explicit `ZENOHD_SRC` wins, because an instruction beats a discovery. After
    that comes the metadata installed BESIDE the zenohd this lane actually runs
    against. A developer's cargo checkout can sit at a different revision from
    the binary under test, and grading the table against one while the interop
    grades against the other is the two-identities trap -- the same reason
    R2109 installed `DEFAULT_CONFIG.json5` beside the binary rather than reading
    it off a checkout. Version drift is still caught: `upstream_arm` refuses any
    package whose version is not the pin.
    """
    out: list[tuple[str, Path]] = []
    explicit = os.environ.get("ZENOHD_SRC")
    if explicit:
        out.append(("manifest", Path(explicit) / "zenoh" / "Cargo.toml"))
    # The provisioned answer, beside the oracle it was derived from. WZ_ZENOHD_BIN
    # is honoured because Layer Z honours it: when the lane is pointed at a
    # zenohd elsewhere, the denominator must follow the binary, not stay here.
    zenohd_bin = os.environ.get("WZ_ZENOHD_BIN")
    install_dirs = [Path(zenohd_bin).parent] if zenohd_bin else []
    install_dirs.append(artifact("target/zenohd"))
    for d in install_dirs:
        out.append(("metadata", d / "zenoh-cargo-metadata.json"))
    # Source A2: the shallow clone build-zenohd.sh makes on a runner with no
    # cargo-git checkout.
    out.append(
        (
            "manifest",
            artifact("target/zenohd-build/zenoh-src/zenoh/Cargo.toml"),
        )
    )
    # R3978 -- the same clone where build-zenohd.sh makes it, in the machine's
    # oracle store, for a checkout that has not had it copied in yet. The path
    # is the store module's, not spelled a second time here.
    out.append(("manifest", oracle_store.source_dir(UPSTREAM_VERSION) / "zenoh" / "Cargo.toml"))
    # Source A: the cargo git checkout, hash-named, hence the glob.
    home = Path(os.environ.get("HOME", "~")).expanduser()
    out.extend(
        ("manifest", Path(p))
        for p in sorted(
            glob.glob(str(home / ".cargo/git/checkouts/zenoh-*/*/zenoh/Cargo.toml"))
        )
    )
    # Source B: what `cargo install zenohd` leaves in the registry cache.
    cargo_home = Path(os.environ.get("CARGO_HOME", home / ".cargo"))
    out.extend(
        ("manifest", Path(p))
        for p in sorted(
            glob.glob(
                str(cargo_home / f"registry/src/*/zenoh-{UPSTREAM_VERSION}/Cargo.toml")
            )
        )
    )
    # DEDUPE, order-preserving. WZ_ZENOHD_BIN normally points at exactly the
    # default install dir -- Layer Z itself defaults it to `$PWD/target/zenohd/
    # zenohd` -- so without this the chain names that one path twice, and the
    # failure message then claims two places were tried when one was. A list of
    # places-tried is a DIAGNOSTIC, and one that miscounts its own attempts is
    # the same species of defect as this round's headline: a gate saying
    # something other than what it did.
    seen: set[tuple[str, Path]] = set()
    return [a for a in out if not (a in seen or seen.add(a))]


def manifest_declares(path: Path, want: str) -> bool:
    """Whether the `zenoh` manifest at `path` belongs to a tree at version `want`.

    The member manifest inherits its version (`version = { workspace = true }`), so the number is
    read from the workspace manifest two directories up when the member does not quote one. The
    anchor gate's `upstream_root` reads it the same way.
    """
    for candidate in (path, path.parent.parent / "Cargo.toml"):
        try:
            text = candidate.read_text(errors="replace")
        except OSError:
            continue
        m = re.search(r'^version\s*=\s*"([^"]+)"', text, re.M)
        if m:
            return m.group(1) == want
    return False


def pick_anchor(
    tried: list[tuple[str, Path]], want: str
) -> tuple[str, Path] | None:
    """The anchor the census reads: the first present one that IS the pin.

    A machine that kept the previous pin's checkout beside the current one lists the older first
    (the cargo glob is sorted), and taking the first present file graded the table against the
    wrong upstream and then failed on the version it had just chosen. A recorded `metadata` answer
    is taken as it stands, since its version is checked against the pin when it is read; a manifest
    is taken only if it declares `want`. When nothing present declares the pin the first present
    one is returned, so the version refusal names the tree that was actually found rather than the
    run claiming that nothing was found.
    """
    present = [(k, p) for k, p in tried if p.is_file()]
    for kind, path in present:
        if kind == "metadata" or manifest_declares(path, want):
            return kind, path
    return present[0] if present else None


def _read_metadata_json(path: Path, what: str) -> dict:
    """Read a RECORDED `cargo metadata` answer, as an INPUT rather than a verdict.

    Both file-shaped denominators go through here -- the one installed beside
    zenohd and the one `--selftest` injects -- so neither can reach the
    comparison as a traceback. A traceback exits 1, and 1 is the code that means
    "the table disagrees with upstream": a file this program could not read
    would then be reported as a fact about upstream.
    """
    try:
        return json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as e:
        raise InputError(
            f"{what} {path} is not readable `cargo metadata` JSON ({e})"
        ) from e


def upstream_package() -> dict:
    """The upstream `zenoh` package as cargo itself resolves it.

    `WZ_UPSTREAM_FEATURE_METADATA` substitutes a `cargo metadata` JSON directly.
    That seam exists for `--selftest`, which must be able to drive both
    directions of the comparison on a machine with no zenoh checkout at all.
    """
    injected = os.environ.get("WZ_UPSTREAM_FEATURE_METADATA")
    # WHERE the answer came from, carried alongside it. Every INPUT fault below
    # names it, because the three sources have three different repairs and a
    # message that omits which one was read sends the reader to re-provision a
    # file the run never opened.
    if injected:
        source = "the injected WZ_UPSTREAM_FEATURE_METADATA fixture"
        md = _read_metadata_json(Path(injected), source)
    else:
        tried = upstream_anchors()
        found = pick_anchor(tried, UPSTREAM_VERSION)
        if found is None:
            raise InputError(
                "no pinned zenoh feature table found. Tried, in order:\n    "
                + "\n    ".join(f"[{k}] {p}" for k, p in tried)
                + "\n  Provision one with `bash scripts/build-zenohd.sh`, "
                "which installs the [metadata] answer beside the zenohd it "
                "builds, or point ZENOHD_SRC at a clone of the pinned tag."
            )
        kind, path = found
        if kind == "metadata":
            # A provisioned answer that cannot be parsed is an INPUT fault,
            # never a verdict about upstream. Saying which file it was is the
            # whole point -- this one is generated, so a reader has to know that
            # re-provisioning is the fix.
            source = f"the installed capability denominator {path}"
            md = _read_metadata_json(path, "the installed capability denominator")
        else:
            source = f"`cargo metadata` on {path}"
            md = _cargo_metadata(path)
    # SHAPE-CHECK the denominator before indexing it. Until R2164 this line was
    # `md["packages"]`, so a file that parsed as JSON but was not `cargo
    # metadata` raised KeyError -- an uncaught traceback, exit 1, which the
    # caller reads as "the table disagrees with upstream". That is this round's
    # own headline defect (a verdict about the subject from a check that never
    # reached it) surviving inside the path this round ADDS: the `metadata` kind
    # reads a plain file out of a restored cache, which is exactly the artifact
    # that can arrive truncated or overwritten. An unusable denominator is an
    # INPUT fault in every kind.
    packages = md.get("packages") if isinstance(md, dict) else None
    if not isinstance(packages, list):
        raise InputError(
            f"{source} carries no `packages` array -- it parsed as JSON but is "
            f"not `cargo metadata` output. Re-provision it with "
            f"`bash scripts/build-zenohd.sh`"
        )
    pkgs = [
        p
        for p in packages
        if isinstance(p, dict) and p.get("name") == UPSTREAM_PACKAGE
    ]
    if len(pkgs) != 1:
        raise InputError(
            f"expected exactly one `{UPSTREAM_PACKAGE}` package in {source}, "
            f"found {len(pkgs)}"
        )
    return pkgs[0]


def classify_upstream(pkg: dict) -> tuple[set[str], dict[str, str]]:
    """Split upstream's features into CAPABILITIES and derived non-capabilities.

    Returns (capabilities, {non-capability: why it is one}). The two derived
    kinds are named in the returned reasons so the printed breakdown can show
    what was removed from the denominator and on what ground.
    """
    features: dict[str, list[str]] = pkg.get("features", {})
    optional = {d["name"] for d in pkg.get("dependencies", []) if d.get("optional")}
    derived: dict[str, str] = {}
    for name, body in features.items():
        if name == "default":
            derived[name] = "derived: cargo's `default` aggregate"
        elif name in optional and body == [f"dep:{name}"]:
            derived[name] = (
                f"derived: cargo's implicit feature for the optional dependency "
                f"`{name}`"
            )
    for name, why in PINNED_NON_CAPABILITY.items():
        if name in features:
            derived[name] = f"pinned: {why}"
    return set(features) - set(derived), derived


def shape_arm(
    owners: dict[str, list[str]],
    answers: tuple[tuple[str, str | None, str], ...] | None = None,
    partial: dict[str, str] | None = None,
    quiet: bool = False,
) -> tuple[list[str], list[tuple]]:
    """Is the table well formed, and does every anchor it names exist in wz?

    `answers` and `partial` default to the table; the selftest hands it fixtures.
    """
    answers = ANSWERS if answers is None else answers
    partial = PARTIAL if partial is None else partial
    failures: list[str] = []
    rows: list[tuple] = []

    if not answers:
        failures.append(
            "ANSWERS is empty -- a census with no population reports green about "
            "nothing"
        )

    seen: dict[str, int] = {}
    for upstream, wz, note in answers:
        seen[upstream] = seen.get(upstream, 0) + 1
        if wz is None:
            if DEBT_CITATION not in note:
                failures.append(
                    f"`{upstream}` is UNANSWERED and its note cites no register "
                    f"item -- a gap with no owner is a gap nobody is carrying. "
                    f"Write `{DEBT_CITATION}<n>` into the note"
                )
        elif wz not in owners:
            failures.append(
                f"`{upstream}` is answered by wz feature `{wz}`, which NO "
                f"workspace member declares -- the anchor was renamed or removed "
                f"and this row now points at nothing"
            )
        rows.append((upstream, wz, note))

    for upstream, n in sorted(seen.items()):
        if n > 1:
            failures.append(
                f"`{upstream}` carries {n} rows -- two answers to one question"
            )

    overlap = sorted(set(seen) & set(PINNED_NON_CAPABILITY))
    if overlap:
        failures.append(
            f"judged as BOTH a capability and a non-capability: {overlap} -- an "
            f"excluded feature that also carries a row is two verdicts"
        )

    by_name = {r[0]: r for r in rows}
    for upstream, owed in sorted(partial.items()):
        row = by_name.get(upstream)
        if row is None:
            failures.append(
                f"`{upstream}` is marked PARTIAL but no row judges it -- the mark "
                f"outlived its row"
            )
        elif row[1] is None:
            failures.append(
                f"`{upstream}` is marked PARTIAL but is UNANSWERED: a partial "
                f"answer names the wz feature that gives the part, and a row "
                f"with none is the other verdict"
            )
        if DEBT_CITATION not in owed:
            failures.append(
                f"`{upstream}` is PARTIAL and says what is not there without "
                f"citing the register item that owns it -- a known gap with no "
                f"owner. Write `{DEBT_CITATION}<n>` into it"
            )

    answered = [r for r in rows if r[1] is not None]
    if not answered:
        failures.append("no row is ANSWERED -- the numerator emptied")
    unanswered = [r for r in rows if r[1] is None]
    partly = [r for r in answered if r[0] in partial]
    in_full = [r for r in answered if r[0] not in partial]

    if quiet:
        return failures, rows
    print(
        f"  upstream-feature-census: {len(rows)} upstream capability feature(s) "
        f"judged -- {len(in_full)} answered by a wz feature, "
        f"{len(partly)} PARTIAL (a wz feature answers a named part), "
        f"{len(unanswered)} UNANSWERED"
    )
    width = max((len(r[0]) for r in rows), default=4)
    for upstream, wz, note in rows:
        anchor = wz if wz else "-- none --"
        print(f"    {upstream.ljust(width)}  {anchor}")
        print(f"    {' ' * width}    {note}")
        if upstream in partial:
            print(f"    {' ' * width}    PARTIAL: {partial[upstream]}")
    # The breakdown, not the total. "18 of 19" reads the same whether the
    # one gap is instrumentation or the TCP link.
    if partly:
        print(f"    -- PARTIAL by name: {', '.join(r[0] for r in partly)}")
    if unanswered:
        print(f"    -- UNANSWERED by name: {', '.join(r[0] for r in unanswered)}")
    return failures, rows


def pinned_upstream() -> str | None:
    """What this tree PINS zenoh at, from the shared deriver.

    `None` when the deriver cannot name this upstream at all, which is a
    different answer from a disagreement and is reported as its own failure:
    a binding whose other end cannot be read is not a binding.
    """
    try:
        pins = {**urd.submodule_pins(), **urd.script_pins(urd.tracked_paths())}
    except Exception:  # noqa: BLE001 - a deriver that cannot run is UNREADABLE
        return None
    return pins.get(UPSTREAM_URL)


def pin_arm() -> list[str]:
    """Is the constant this table is graded at still the tree's pin?

    Runs in the DEFAULT mode on purpose. The upstream arm needs a provisioned
    zenoh source tree and so is deferred on most machines; this needs two
    tracked files, so the one check that catches a moved pin is the one that
    always runs.
    """
    pinned = pinned_upstream()
    if pinned is None:
        return [
            f"the pin deriver could not name {UPSTREAM_URL}, so "
            f"UPSTREAM_VERSION ({UPSTREAM_VERSION}) is compared against "
            f"nothing. A binding whose other end cannot be read is not a "
            f"binding"
        ]
    if pinned != UPSTREAM_VERSION:
        return [
            f"this table is graded at {UPSTREAM_VERSION} and the tree pins "
            f"{pinned}. Move UPSTREAM_VERSION in a round that RE-JUDGES the "
            f"rows -- a surface carried across a pin bump is one nobody "
            f"re-read"
        ]
    return []


def upstream_arm(rows: list[tuple]) -> list[str]:
    """Does the pinned surface still equal what upstream declares?"""
    failures: list[str] = []
    pkg = upstream_package()
    if pkg["version"] != UPSTREAM_VERSION:
        failures.append(
            f"the zenoh source tree is version {pkg['version']}, not the pinned "
            f"{UPSTREAM_VERSION} -- grading a surface against a different "
            f"upstream is not the measurement this table records. Move "
            f"UPSTREAM_VERSION in a round that RE-JUDGES the rows"
        )
        return failures

    capabilities, derived = classify_upstream(pkg)
    judged = {r[0] for r in rows}

    unjudged = sorted(capabilities - judged)
    for name in unjudged:
        failures.append(
            f"upstream declares capability feature `{name}`, which no row and no "
            f"exclusion names -- a capability arrived UNJUDGED. Answer it with a "
            f"wz feature, or record it UNANSWERED with the register item that "
            f"owns it"
        )
    stale = sorted(judged - capabilities)
    for name in stale:
        why = derived.get(name)
        failures.append(
            f"a row names `{name}`, which upstream "
            + (
                f"no longer treats as a capability ({why})"
                if why
                else "no longer declares"
            )
            + " -- the table has outlived its subject"
        )
    stale_excl = sorted(set(PINNED_NON_CAPABILITY) - set(pkg.get("features", {})))
    for name in stale_excl:
        failures.append(
            f"PINNED_NON_CAPABILITY names `{name}`, which upstream no longer "
            f"declares -- an exclusion for a feature that is gone is as stale as "
            f"a missing row"
        )

    print(
        f"  upstream-feature-census: upstream {UPSTREAM_PACKAGE} "
        f"{pkg['version']} declares {len(pkg.get('features', {}))} feature(s); "
        f"{len(capabilities)} are capabilities, {len(derived)} are not"
    )
    for name, why in sorted(derived.items()):
        print(f"    not a capability: {name} -- {why}")
    return failures


def zenoh_defaults_arm(default_features: set[str], decl: dict | None = None) -> list[str]:
    """Does each capability's declared default for the `zenoh` original (deploy/wz-config.toml,
    `upstream_on` / `upstream_off`) equal what zenoh's own default features have?

    The capabilities a zenoh feature reaches are those the declaration's zenoh-c `maps` rows
    reach: every zenoh-c capability feature passes through to zenoh's of the same name
    (zenoh-c's `transport_tls = ["zenoh/transport_tls"]`), so the row that judges zenoh-c's
    switch judges zenoh's. A capability no zenoh feature reaches is judged in the declaration
    alone, as it is for zenoh-c.
    """
    import upstream_switch_map as switch_map  # noqa: PLC0415 - the rows' reader, loaded here
    import wz_config  # noqa: PLC0415

    decl = decl if decl is not None else wz_config.load_decl()
    expected = switch_map.zenoh_c_expected(
        decl, switch_map.rows_of(decl, "zenoh-c"), default_features)
    failures = switch_map.upstream_default_arm("zenoh", decl, expected)
    print(f"    zenoh defaults: {len(expected)} capability default(s) held to zenoh's `default` "
          f"features")
    return failures


def selftest() -> int:
    """Drive BOTH directions of the upstream arm against injected metadata.

    The upstream arm is the half no machine without a zenoh checkout exercises,
    so it gets a population here instead of none. One case is the CONTROL -- the
    faithful surface, which must pass -- and every other case MUTATES that same
    fixture at the exact place the arm reads. A case that expects a FAIL without
    mutating anything is green from birth: it can only fail when the control
    already has, which makes it a second copy of the control rather than a test
    of the branch it names.
    """
    import tempfile

    base_rows = list(ANSWERS)
    judged = [r[0] for r in base_rows]

    def metadata(
        features: dict[str, list[str]], version: str = UPSTREAM_VERSION
    ) -> dict:
        return {
            "packages": [
                {
                    "name": UPSTREAM_PACKAGE,
                    "version": version,
                    "features": features,
                    "dependencies": [{"name": "zenoh-shm", "optional": True}],
                }
            ]
        }

    faithful: dict[str, list[str]] = {name: [] for name in judged}
    faithful["default"] = list(judged[:2])
    faithful["zenoh-shm"] = ["dep:zenoh-shm"]
    for name in PINNED_NON_CAPABILITY:
        faithful[name] = []

    cases: list[tuple[str, dict, bool]] = [
        ("a faithful surface passes", metadata(faithful), True),
        (
            "a capability upstream GREW is unjudged",
            metadata({**faithful, "transport_zzz_new": []}),
            False,
        ),
        (
            "a row whose feature upstream DROPPED is stale",
            metadata({k: v for k, v in faithful.items() if k != judged[0]}),
            False,
        ),
        (
            "an exclusion upstream DROPPED is stale",
            metadata(
                {
                    k: v
                    for k, v in faithful.items()
                    if k != next(iter(PINNED_NON_CAPABILITY))
                }
            ),
            False,
        ),
        (
            "a different upstream VERSION is refused",
            metadata(faithful, version="9.9.9"),
            False,
        ),
        (
            # The derivation is a CONJUNCTION -- the name is an optional dep AND
            # the body is exactly that dep -- and only the first half had a case.
            # Measured by mutating the implementation: dropping the body conjunct
            # left the selftest at 6/6 and the live upstream arm at rc=0, so the
            # narrowness was asserted nowhere. Here the optional dep's feature
            # does MORE than enable it, which makes it a real capability upstream
            # is declaring, so it must be JUDGED rather than derived away.
            #
            # ⚠ The case this replaced re-used the faithful fixture unchanged and
            # expected a pass, so it could only fail when case 1 already had --
            # green from birth, which is the one thing every case here must not
            # be (R2137's lesson, in the file that lesson is about).
            "an optional-dep feature that does MORE than enable the dep is a "
            "capability",
            metadata({**faithful, "zenoh-shm": ["dep:zenoh-shm", judged[0]]}),
            False,
        ),
    ]

    passed = 0
    with tempfile.TemporaryDirectory() as td:
        path = Path(td) / "meta.json"
        for label, md, want_ok in cases:
            path.write_text(json.dumps(md))
            os.environ["WZ_UPSTREAM_FEATURE_METADATA"] = str(path)
            try:
                failures = upstream_arm(base_rows)
            except InputError as e:  # a broken fixture is not a negative result
                print(f"  selftest FAIL [{label}]: input error {e}", file=sys.stderr)
                return 1
            got_ok = not failures
            if got_ok != want_ok:
                print(
                    f"  selftest FAIL [{label}]: expected "
                    f"{'pass' if want_ok else 'FAIL'}, got "
                    f"{'pass' if got_ok else 'FAIL'} {failures}",
                    file=sys.stderr,
                )
                return 1
            passed += 1
    os.environ.pop("WZ_UPSTREAM_FEATURE_METADATA", None)

    # The SHAPE arm's PARTIAL rules, on a table of its own so the cases do not move with the real
    # rows. One CONTROL that must pass, and each other case changes that fixture at the one place a
    # rule reads, so none of them is green for any reason but its rule.
    shape_owners = {"wz-a": ["x"], "wz-c": ["x"]}
    shape_answers: tuple[tuple[str, str | None, str], ...] = (
        ("a", "wz-a", "answered"),
        ("b", None, "UNANSWERED -- open-debt item 1: nothing"),
        ("c", "wz-c", "answered in part"),
    )
    shape_cases: list[tuple[str, tuple, dict[str, str], bool]] = [
        (
            "a PARTIAL row that names its feature and its owner passes",
            shape_answers,
            {"c": "open-debt item 2 owns the rest"},
            True,
        ),
        (
            "a PARTIAL mark on an UNANSWERED row is refused",
            shape_answers,
            {"b": "open-debt item 2 owns the rest"},
            False,
        ),
        (
            "a PARTIAL mark on a feature no row judges is refused",
            shape_answers,
            {"zzz": "open-debt item 2 owns the rest"},
            False,
        ),
        (
            "a PARTIAL row that cites no register item is refused",
            shape_answers,
            {"c": "the rest is missing"},
            False,
        ),
        (
            "an UNANSWERED row that cites no register item is refused",
            (("b", None, "UNANSWERED -- nobody owns this"),) + shape_answers[2:],
            {},
            False,
        ),
        (
            "an answered row whose feature no member declares is refused",
            (("a", "wz-gone", "answered"),) + shape_answers[1:],
            {},
            False,
        ),
    ]
    shape_passed = 0
    for label, table, owed, want_ok in shape_cases:
        failures, _rows = shape_arm(shape_owners, table, owed, quiet=True)
        if (not failures) != want_ok:
            print(
                f"  selftest FAIL [{label}]: expected "
                f"{'pass' if want_ok else 'FAIL'}, got "
                f"{'pass' if not failures else 'FAIL'} {failures}",
                file=sys.stderr,
            )
            return 1
        shape_passed += 1
    passed += shape_passed

    # The CHOICE among present anchors, on trees built in a temporary directory: the previous pin
    # listed first must not be the one read when the current pin is also present.
    with tempfile.TemporaryDirectory() as td:
        def tree(name: str, version: str) -> Path:
            root = Path(td) / name
            (root / "zenoh").mkdir(parents=True)
            (root / "zenoh" / "Cargo.toml").write_text("[package]\nversion = { workspace = true }\n")
            (root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{version}"\n')
            return root / "zenoh" / "Cargo.toml"

        old, new = tree("old", "9.9.1"), tree("new", "9.9.2")
        meta = Path(td) / "zenoh-cargo-metadata.json"
        meta.write_text("{}")
        anchor_cases: list[tuple[str, list[tuple[str, Path]], tuple[str, Path] | None]] = [
            ("the pin is chosen over an older tree listed before it",
             [("manifest", old), ("manifest", new)], ("manifest", new)),
            ("the only tree present is returned even when it is not the pin",
             [("manifest", old)], ("manifest", old)),
            ("nothing present answers none",
             [("manifest", Path(td) / "gone" / "Cargo.toml")], None),
            ("a recorded metadata answer listed first is kept",
             [("metadata", meta), ("manifest", new)], ("metadata", meta)),
        ]
        for label, tried, want_pick in anchor_cases:
            if pick_anchor(tried, "9.9.2") != want_pick:
                print(f"  selftest FAIL [{label}]", file=sys.stderr)
                return 1
            passed += 1

    # ARM TWO (R2164) -- an UNUSABLE denominator must raise InputError, which is
    # rc=2, which the caller reports as "nothing was graded". The arm above can
    # never see this: every fixture there is well formed by construction, so the
    # read path it drives is the one that works.
    #
    # Each case below is one the previous implementation got WRONG, and that is
    # the membership rule: it indexed `md["packages"]` directly, so all three
    # escaped as a TRACEBACK -- exit 1, the code that means "the table disagrees
    # with upstream". A denominator that arrived truncated would have been
    # reported as a fact about zenoh. Cases the old code already handled
    # (`packages: []`, two `zenoh` packages) are deliberately absent: they were
    # green before this round and would test nothing it changed.
    unusable: list[tuple[str, str]] = [
        ("an empty file", ""),
        ("JSON that is not `cargo metadata`", '{"not_packages": 1}'),
        ("a `packages` that is not an array", '{"packages": {}}'),
    ]
    input_faults = 0
    with tempfile.TemporaryDirectory() as td:
        path = Path(td) / "meta.json"
        for label, text in unusable:
            path.write_text(text)
            os.environ["WZ_UPSTREAM_FEATURE_METADATA"] = str(path)
            try:
                upstream_package()
            except InputError:
                input_faults += 1
                continue
            except Exception as e:  # noqa: BLE001 -- the defect IS "some other exception"
                print(
                    f"  selftest FAIL [{label}]: raised {type(e).__name__}, not "
                    f"InputError -- an unreadable denominator would exit 1 and be "
                    f"read as a verdict about upstream",
                    file=sys.stderr,
                )
                return 1
            print(
                f"  selftest FAIL [{label}]: ACCEPTED as a denominator",
                file=sys.stderr,
            )
            return 1
    os.environ.pop("WZ_UPSTREAM_FEATURE_METADATA", None)

    # The zenoh defaults arm, on a declaration of one zenoh-c row: transport_tls judged on in
    # zenoh's own default build.
    decl = {"caps": {"transport_tls": {"id": "transport_tls", "upstream_on": ["zenoh"]}},
            "switches": [{"original": "zenoh-c", "switch": "transport_tls", "class": "maps",
                          "anchor": "wz-capi-c/transport_tls", "note": "x"}]}
    if zenoh_defaults_arm({"transport_tls"}, decl) != [] \
            or zenoh_defaults_arm(set(), decl) == []:
        print("  selftest FAIL [zenoh's defaults held to the declaration]", file=sys.stderr)
        return 1

    # The BREAKDOWN, not the total: the two arms answer different questions, and
    # one number lets a collapsed population hide behind the other's.
    print(
        f"  upstream-feature-census: selftest {passed}/{len(cases) + len(shape_cases) + len(anchor_cases)} comparison "
        f"case(s) + {input_faults}/{len(unusable)} unusable-denominator case(s) "
        f"pass"
    )
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="upstream zenoh capability census")
    ap.add_argument(
        "--upstream",
        action="store_true",
        help="also compare the table against a pinned zenoh source tree",
    )
    ap.add_argument(
        "--selftest",
        action="store_true",
        help="drive both directions of the upstream arm against fixtures",
    )
    args = ap.parse_args()

    if args.selftest:
        return selftest()

    try:
        owners = workspace_features()
    except InputError as e:
        print(f"  upstream-feature-census: INPUT -- {e}", file=sys.stderr)
        return 2

    failures, rows = shape_arm(owners)
    failures += pin_arm()

    if args.upstream:
        try:
            failures += upstream_arm(rows)
            failures += zenoh_defaults_arm(
                set(upstream_package().get("features", {}).get("default", [])))
        except InputError as e:
            print(f"  upstream-feature-census: INPUT -- {e}", file=sys.stderr)
            return 2
    else:
        # A deferral states itself. A skip that says nothing reads as coverage.
        print(
            "    -- upstream arm DEFERRED: run with --upstream where a pinned "
            "zenoh source tree is (Layer Z). Without it, a capability upstream "
            "GREW cannot be seen from here."
        )

    if failures:
        for f in failures:
            print(f"  upstream-feature-census: FAIL -- {f}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
