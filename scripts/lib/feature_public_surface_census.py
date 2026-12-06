#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2193 (no register item) — HOW MANY OF THIS WORKSPACE'S NON-DEFAULT
FEATURES GATE A PUBLIC ITEM, DERIVED RATHER THAN ESTIMATED.

## Why the citation says no item while the file answers for one

The debt this answers, 532, lives in the half of the register that is not the
store, so there is no `debt-` id to cite and the convention's explicit
declaration is the only true one. Its siblings `prose_feature_gate.py` and
`prose_dep_graph_gate.py` stand in the same place for the same reason. The item
is named in full below, which is what a reader grepping for it will find.

## The item, and the half of it this is

Item 532: `feature_gate_diagnostic.py` (R2115) makes rustc an oracle for "a
consumer who reaches for a feature-gated path is told WHICH feature" -- but it
is scoped to ONE package, and its banner ends "N other workspace package(s) are
NOT covered". That is an impression, not a fraction: nobody knew how many of
the 521 non-default features carry the same trap, so nobody could say what
widening the axis would cost or when it would be done.

The item is explicit that the HARD HALF is deciding the population, and that
counting it by hand is exactly what must not happen. So this file derives it.

## What "gates a public path" is derived FROM, and why not rustdoc

The item's own suggestion was to diff the public API across a feature ON/OFF
pair, which needs `rustdoc --output-format json` -- nightly-only, re-measured
this round on rustc 1.97.0 and still true. That is the wrong instrument here
for a reason that has nothing to do with nightly: it would need one rustdoc
build PER FEATURE, and the population is in the hundreds.

The BINDING side is cheaper and exact. R2115's own docstring records the
property that makes its probe work: rustc emits the note only when the
`#[cfg(feature = ...)]` sits ON the item it configured out. So the sites that
can carry the trap are exactly the sites where such an attribute is attached to
a publicly-visible item -- and that is a fact about the source, not about a
rendered API.

## EVERY attribute site is classified, and unclassified is RED

The population is every `#[cfg(...)]` carrying a `feature = "..."`, and each
one lands in exactly one class:

  * `public-item`      -- strictly `pub`, then an item keyword. THE DENOMINATOR.
  * `macro-invocation` -- a macro call, which can EXPAND to a public item.
                          Counted IN, because over-reporting is the safe
                          direction and a macro's expansion is not readable
                          from here.
  * `restricted-item`  -- `pub(crate)` / `pub(super)`; not reachable from
                          outside the crate, so not this trap.
  * `private-item`     -- an item with no visibility, an empty foreign block
                          (`extern "C" {}`, which only carries the `#[link]`
                          attributes in front of it) among them.
  * `not-an-item`      -- a block, statement, expression, match arm, struct
                          field or assertion. The item's own prose says most
                          sites are these, and the measurement agrees.

A site matching none of them is a FINDING. It has to be declared with the
reason, and a declaration whose site no longer occurs is a FINDING too, so the
list cannot rot into a permission slip.

## The denominator is a SET, pinned, not a count

A count moves for two reasons and names neither. What is pinned is the SET of
`(package, feature)` pairs that gate a public item and are outside the
package's default closure. Every pair must be one of:

  * PROBED           -- derived by importing `feature_gate_diagnostic`, both
                        its hand-written probes and the ones it reads off each
                        crate root, so widening that axis moves this fraction
                        automatically rather than needing a second edit;
  * NO_PUBLIC_PATH   -- that module's declaration, which this file DOES NOT
                        BELIEVE: a name declared to gate no public path and
                        found here attached to a publicly visible item is a
                        FINDING. Otherwise a reason-string table would be an
                        escape hatch from the very derivation it sits beside;
  * DEFERRED         -- that module's waiting list, for packages the axis HAS
                        taken: gates a public item, not probed yet, reason
                        given per feature;
  * OFF_AXIS         -- named HERE, per package, for packages the axis has not
                        taken at all. One reason for the whole package.

A pair in none of the four is a FINDING, so the population cannot grow in
silence: a feature added tomorrow that gates a public item reds this until
somebody decides which it is. A name in the waiting lists that no longer gates
a public item is a FINDING too, and so is a package listed BOTH on the axis and
in `OFF_AXIS` -- one fact, one place.

## What this deliberately does NOT decide

Whether a `pub` item is reachable from OUTSIDE its crate. A `pub fn` inside a
private module is not, and this counts it anyway -- over-reporting, which
inflates the work remaining rather than hiding it, and each such pair can be
retired into NO_PUBLIC_PATH with that as its reason. Narrowing it needs module
reachability, which is the rustdoc-shaped question this file avoided; the
retirement path exists so the number can still reach zero.
"""

from __future__ import annotations

import collections
import functools
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import typing

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import feature_gate_diagnostic as fgd  # noqa: E402 -- after the path insert

FEATURE = re.compile(r'feature\s*=\s*"([^"]+)"')

# An item keyword, after any leading qualifier.
#
# R2973 — `macro_rules!` is its own alternative and NOT in the keyword list. The
# list is followed by `\b`, and there is no word boundary between `!` and the
# space after it, so `macro_rules! name {` matched NOTHING: it fell through to
# UNCLASSIFIED, and the two sites in the tree that reached it were invisible
# only because the scan never read them (see `attribute_span`).
_KW = (
    r"(?:(?:fn|mod|struct|enum|trait|impl|use|type|const|static|union"
    r"|macro|extern\s+crate)\b|macro_rules!)"
)
_QUAL = r"(?:async\s+|unsafe\s+|extern\s+\"[^\"]*\"\s+|const\s+|default\s+)*"

PUBLIC_ITEM = re.compile(r"^\s*pub\s+" + _QUAL + _KW)
RESTRICTED_ITEM = re.compile(r"^\s*pub\s*\([^)]*\)\s+" + _QUAL + _KW)
PRIVATE_ITEM = re.compile(r"^\s*" + _QUAL + _KW)
# An assertion is a macro too, and it is never an item; checked FIRST so the
# macro class stays the genuinely ambiguous one. `compile_error!` is the same: it
# expands to a build failure, never to an item (the guard of decision D2 in
# docs/session-lifecycle-intent.md is the first one these packages gate on a
# feature).
ASSERTION = re.compile(
    r"^\s*(?:(?:debug_)?assert(?:_eq|_ne|_matches)?|compile_error)!\s*\("
)
MACRO_CALL = re.compile(r"^\s*[A-Za-z_][A-Za-z0-9_]*!\s*[({\[]")
# R2973 — `mut name: T,` is a gated function PARAMETER, the same non-item as
# `name: T,`; `mut` was the one qualifier a parameter carries that a field does
# not, and two parameters in multicast_glue.rs surfaced as unclassified once the
# scan read the attributes they sit behind.
FIELD = re.compile(
    r"^\s*(?:pub\s*(?:\([^)]*\)\s*)?)?(?:mut\s+)?[A-Za-z_][A-Za-z0-9_]*\s*:"
)
# S9e -- `&` opens a gated call ARGUMENT, `&mut || Ok(Vec::new())` or `&mut ||
# chain.owned(..)`: a borrow expression, which no item starts with. The shape the
# in-place walk's two closure arguments take once their heap form is behind `alloc`.
BLOCK_OR_STMT = re.compile(
    r"^\s*(?:[{}()\[\]]|let\b|if\b|for\b|while\b|loop\b|match\b|return\b"
    r"|break\b|continue\b|else\b|\.|\||&|\"|\d|_\b)"
)
CALL_OR_PATH = re.compile(
    r"^\s*[A-Za-z_][A-Za-z0-9_:<>\.]*\s*(?:[({,]|=>|=[^=]|\.|::<)"
)
BARE_NAME = re.compile(r"^\s*[A-Za-z_][A-Za-z0-9_:.]*\s*,?\s*$")
# A match arm with a guard, `None if cond =>` or `Some(x) if cond =>`: a pattern followed by
# `if`, which no item starts with.
GUARDED_ARM = re.compile(r"^\s*[A-Za-z_][A-Za-z0-9_:]*(?:\s*\([^)]*\))?\s+if\b")
# A match arm that binds what it matches, `name @ Pattern =>`: a pattern, which no item starts with.
BOUND_ARM = re.compile(r"^\s*[A-Za-z_][A-Za-z0-9_]*\s*@")
# A field a destructuring pattern binds by its own name with a mode, `mut name,` or `ref mut name,`
# (`let Waited { mut wait, #[cfg(..)] mut awaited_us, } = waited;`): a pattern, and no item starts
# with `mut` or `ref`. A bare `name,` is `BARE_NAME`'s and a `mut name: T,` parameter `FIELD`'s.
BOUND_FIELD = re.compile(r"^\s*(?:ref\s+mut|ref|mut)\s+[A-Za-z_][A-Za-z0-9_]*\s*,?\s*$")
# A gated lifetime parameter of a generic list, `'c,` or `'a: 'b,`: no item starts with a lifetime.
LIFETIME_PARAM = re.compile(r"^\s*'[A-Za-z_][A-Za-z0-9_]*\s*(?::[^,>]*)?[,>]?\s*$")
# A foreign block that declares nothing: an item with no visibility whose only effect is the
# `#[link]` attributes in front of it, naming a library for the linker. A foreign block that
# declares functions makes each public or not by its own visibility, which the attribute in front
# of the block does not show, so that shape stays unclassified and is decided where it occurs.
EMPTY_FOREIGN_BLOCK = re.compile(r'^\s*(?:unsafe\s+)?extern\s*(?:"[^"]*"\s*)?\{\s*\}\s*$')

DENOMINATOR_CLASSES = ("public-item", "macro-invocation")

# R2207 — a cfg that is not a bare `feature = "x"`. MEASURED on rustc 1.97.0
# and recorded in `feature_gate_diagnostic`'s own DEFERRED prose: when the
# attribute is a compound, the note reads "the item is gated here" and NAMES NO
# FEATURE, so such an item cannot witness the property the axis holds down.
COMPOUND = re.compile(r"\b(?:any|all|not)\s*\(")


class Shape(typing.NamedTuple):
    """Where one denominator site is, and the two facts a deferral turns on."""

    where: str
    #: the attribute is an `any(...)` / `all(...)` / `not(...)`
    compound: bool
    #: the gated item's indentation. Zero is a module-level item, which a
    #: consumer names as `module::thing`; anything deeper is inside an `impl`
    #: or a nested block, and a method there is spelled `Type::thing`.
    column: int


# R2207 — the CLOSED vocabulary a `DEFERRED` reason must carry, and what each
# word OBLIGES. Marker spelling: `@defer <word>` anywhere in the reason.
#
# ## Why a reason string needed a marker at all
#
# `feature_gate_diagnostic.DEFERRED` is the axis's waiting list: gates a public
# item, not probed yet, reason given. Until this existed the reason was PROSE,
# and prose is what this workspace keeps paying for -- `NO_PUBLIC_PATH` one
# table up already carries the warning in capitals ("THIS TABLE IS NOT
# BELIEVED") precisely because a reason nobody measures is an escape hatch from
# the derivation it sits beside. The waiting list had no such check: a feature
# whose public item is a plain module-level `pub fn` under a simple cfg -- one
# a probe could be written for this afternoon -- could sit there forever under
# any sentence at all.
#
# So each word implies something DERIVED FROM THE SITES, and the check below
# holds it:
#
#   * `compound-cfg`  -- EVERY public-item site of that feature is compound.
#                        A single simple-cfg site refutes it: that one could
#                        carry the probe.
#   * `impl-method`   -- there IS a public-item site under a simple cfg, and
#                        none of them is at column zero. A module-level item
#                        under a simple cfg is exactly the shape the axis
#                        probes, so the deferral would be declining work that
#                        is already possible.
#                        ⚠ R2454 added the FIRST half, and a green control
#                        group is what found it missing. The obligation used to
#                        be the second half alone -- purely negative -- which an
#                        all-compound feature satisfies VACUOUSLY, since a
#                        feature with no simple-cfg site has none at column zero
#                        either. `impl-method` therefore SUBSUMED `compound-cfg`
#                        and the two words could not be told apart on exactly
#                        the input the vocabulary exists to separate: R2454
#                        moved `wz-session-core` / `codec-fragment` here under
#                        the wrong word on purpose and the gate passed it. A
#                        marker that cannot refuse the neighbouring word is a
#                        reason nobody measures, which is the escape hatch this
#                        table's own header refuses one paragraph up.
#   * `cfg-not-twin`  -- the package writes `cfg(not(feature = "x"))` for it,
#                        so the feature swaps an implementation rather than
#                        removing a path and there is no resolution error to
#                        annotate. Its module-level site is expected, which is
#                        why it cannot be folded into `impl-method`.
#
# A reason carrying no marker, or a word outside this set, is a FINDING --
# unclassified is not a pass. And a marker whose obligation the sites refute is
# a FINDING, which is the direction that matters: it turns "somebody wrote a
# sentence" into "the tree still agrees with it".
DEFER_POLICY = ("compound-cfg", "impl-method", "cfg-not-twin")
DEFER_MARKER = re.compile(r"@defer\s+([a-z-]+)")

# path -> why this gate cannot classify the site there. BOTH DIRECTIONS: an
# undeclared unclassified site FAILS, and a declaration with no site FAILS.
#
# R2973 — EMPTY, and it was emptied by repairing the reader rather than by
# fixing a file. The one entry it held, `multicast_pubsub_loopback.rs`, was a
# declared exemption for exactly the defect `attribute_span` removes: the site
# was "followed by the continuation of a multi-line string literal belonging to
# an earlier attribute", i.e. a multi-line `#[ignore = "..."]` in the attribute
# stack, which the scan read as a line of code. Every one of that file's eleven
# sites now classifies as the item it is (`async fn`, `use`). The mechanism is
# kept, both directions checked, so the next shape this reader cannot classify
# is declared here rather than passed.
UNCLASSIFIED_DECLARED: dict[str, str] = {}

# Packages the diagnostic axis has NOT taken yet -> (why, the features that
# gate a public item there).
#
# R2194 split the waiting list in two, because the two halves are answered by
# different tables. Once a package JOINS the axis, every one of its non-default
# features has to be decided over there -- probed, declared to gate no public
# path, or deferred with a reason -- and this table must not name it any more.
# What stays here is the packages nobody has taken.
#
# A SET, not a count, in both halves. A feature that gates a public item and is
# in none of the tables FAILS; a name here that no longer gates one FAILS; and
# a package that has joined the axis while still listed here FAILS.
OFF_AXIS: dict[str, tuple[str, frozenset[str]]] = {
    "wz": (
        "the facade: each of these re-exports a whole runtime or platform "
        "subtree, so one probe per feature is a probe of somebody else's "
        "public surface and belongs to that crate's row instead",
        frozenset(
            {
                "api-compat-c",
                "api-compat-pico",
                "api-compat-rust",
                "platform-freertos",
                # `platform-zephyr` LEFT this set: its only "public" sites were the
                # facade's `compile_error!` guards (one RTOS per deploy), which the
                # scan counted as macro calls that might expand to an item until it
                # learned that a `compile_error!` never does. It gates no public
                # item, so there is nothing for a probe to wait on.
                "platform-zephyr-fixed",
                "rest-http-bridge",
                "runtime-coop-core",
                "runtime-coop-fixed",
                "runtime-tokio",
                "session-lwip-shell",
                # `transport-unicast` gates `ext::redeclare`, the door that tells a session's
                # peers its declarations again; it is a forward of the tokio runtime's unicast
                # transport, whose own row is where its surface is probed.
                "transport-unicast",
                # `zenoh-engine-coop` opens `zenoh_family` with the session crate alone, on the
                # cooperative engine: the subtree is `zenoh`'s, whose row is where it is probed.
                "zenoh-engine-coop",
            }
        ),
    ),
    # The demo's application machine on a zenoh session: `session` gates `pub mod session`
    # (`attach`, `Attached`), the subscribers that hand each sample to the machine.
    "wz-ap-demo-app": (
        "the demo's application crate, consumed by the demo binary alone: `session` gates the "
        "module that rides the machine on a session of the `zenoh` crate, whose own row is where "
        "the session's surface is probed, and `tests/switchboard_on_session.rs`, a leg of the "
        "non-default tests gate, runs it",
        frozenset({"session"}),
    ),
    # R3059 -- `transport-shm` gates `SharedSession::publish_shm_all` and
    # `publish_shm_aliased_all`, the model's shared-memory publish, which exists only where
    # the runtime's own `transport-shm` does. The row is PROSE and sits in `PROSE_ONLY`
    # while it is: the claim is about who consumes the crate, not about what the feature
    # gates. The node-config features join it: `access-extauth-usrpwd` gates `NodeAuth` (the
    # credentials a node's config states) and `interceptors` gates `NodePolicy` (its
    # `access_control`, `low_pass_filter` and `downsampling`). The zenoh-c ABI crate turns both
    # on unconditionally and the pico ABI crate neither, so what a program reaches is that
    # crate's symbols, and the items are exercised through `z_open` by its `listener_auth` and
    # `interceptors*` legs, with a control beside every refusal.
    # R3418 -- the two node-config features left the row when Round 3417 made them
    # capabilities, on in this crate's default build: a default feature is not on this
    # census's axis, and a row that keeps naming one waits for nothing.
    # 2026-11-05 -- `router-node` (and the `routing-namespace` it implies) left the `wz-capi-core`
    # row when it became a capability on in the default build (`deploy/wz-config.toml`): the
    # router node (`drive::RouterState`, `OpenArguments::run_router`) and the namespace of the
    # node are what a default build holds, the top crate `zenoh` still turning both on for its
    # own router and namespace tests.
    # R3494 -- a member of the zenoh compatibility family (`api-compat-rust`): its features are
    # the arms of upstream's own surface. Held to `FAMILY_GRADED` below.
    "zenoh-keyexpr": (
        "a crate of the zenoh compatibility family: `unstable` and `internal` are arms of upstream's "
        "own public surface that `scripts/lib/rust_api_surface.py` emits the wz crate with and "
        "holds it to (`internal`, the doc-hidden set upstream's `zenoh` turns on for this crate in "
        "every build, read with its hidden items), and `conformance/differential` enables both on "
        "both crates. Held to `FAMILY_GRADED` below rather than to this sentence",
        frozenset({"internal", "unstable"}),
    ),
    # R3525 -- the second family member with features of its own.
    "zenoh-buffers": (
        "a crate of the zenoh compatibility family: `shared-memory` is an arm of upstream's own "
        "public surface that `scripts/lib/rust_api_surface.py` emits the wz crate with and holds "
        "it to (it adds the kind a slice carries). The `test` feature, whose doc-hidden random "
        "constructors sit in a gated `impl` and so attach to no public item the census reads, "
        "is held as an arm there too. Held to `FAMILY_GRADED` below rather than to this "
        "sentence",
        frozenset({"shared-memory"}),
    ),
    # R3538 -- the third family member with features of its own.
    "zenoh-protocol": (
        "a crate of the zenoh compatibility family: `shared-memory` is an arm of upstream's own "
        "public surface that `scripts/lib/rust_api_surface.py` emits the wz crate with and holds "
        "it to (it adds the shared-memory extension of a put, a reply error and a query body). "
        "`internal` and `test` are the doc-hidden sets (the widened visibility zenoh's own "
        "crates use, and the random constructors) that the arm list leaves out and "
        "`conformance/differential` enables on both crates. The `unstable` arm leaves this row "
        "until a `#[cfg]` of the crate attaches it to a public item. Held to `FAMILY_GRADED` "
        "below rather than to this sentence",
        frozenset({"internal", "shared-memory", "test"}),
    ),
    # R3565 -- the fourth family member with features of its own.
    "zenoh-codec": (
        "a crate of the zenoh compatibility family: `shared-memory` is an arm of upstream's own "
        "public surface that `scripts/lib/rust_api_surface.py` emits the wz crate with and holds "
        "it to (it adds the codec of a buffer that is sliced). Held to `FAMILY_GRADED` below "
        "rather than to this sentence",
        frozenset({"shared-memory"}),
    ),
    # R3586 -- the fifth family member with a feature of its own.
    "zenoh-shm": (
        "a crate of the zenoh compatibility family: `test` is an arm of upstream's own public "
        "surface that `scripts/lib/rust_api_surface.py` emits the wz crate with and holds it to "
        "(it makes the internal modules public, so the tests of the crate and the differential "
        "tests that drive both crates alike can reach them). Held to `FAMILY_GRADED` below "
        "rather than to this sentence",
        frozenset({"test"}),
    ),
    # R3625 -- the sixth family member with a feature of its own.
    "zenoh-util": (
        "a crate of the zenoh compatibility family: `test` is an arm of upstream's own public "
        "surface that `scripts/lib/rust_api_surface.py` emits the wz crate with and holds it to "
        "(it adds the logging setup the valgrind lane uses). Held to `FAMILY_GRADED` below "
        "rather than to this sentence",
        frozenset({"test"}),
    ),
    # R3673 -- the top crate, `zenoh`, the eighth family member with a feature of its own.
    # R3681 -- `unstable` and `internal` join with the cancellation module, the first public
    # items of the crate that those two features gate.
    # R3688 -- `plugins` joins with the config module: it gates the subscription of the
    # configuration's notifier, and is enabled on the crate by `conformance/differential`, which
    # exercises what a subscriber receives.
    "zenoh": (
        "the top crate of the zenoh compatibility family: `shared-memory` and `unstable` are "
        "arms of upstream's own public surface that `scripts/lib/rust_api_surface.py` emits "
        "the wz crate with and holds it to (`shared-memory` adds the buffer of a payload in "
        "shared memory and the `shm` module, `unstable` the cancellation token), `internal` "
        "is enabled on the crate by `conformance/differential`, which exercises the group under "
        "the token with it, and `plugins` is enabled there too, which exercises the "
        "subscription of the configuration's notifier. Held to `FAMILY_GRADED` below rather "
        "than to this sentence. `admission-retry`, `atomic-publish`, `link-restriction` and "
        "`targeted-query` are wz's own additions beyond upstream's surface, each the Rust "
        "door of a default-off policy switch, and `open-policies` is the Rust door of the "
        "open's own layer of policies and of the snapshot an open resolved; all five are held "
        "to `WZ_EXTENSION` below: no upstream arm, and a leg of the non-default tests gate "
        "runs the crate with each on",
        frozenset(
            {
                "admission-retry",
                "atomic-publish",
                "internal",
                "link-restriction",
                "open-policies",
                "plugins",
                "shared-memory",
                "targeted-query",
                "unstable",
            }
        ),
    ),
    "wz-capi-core": (
        "the ABI-neutral session model: a workspace-internal rlib whose only "
        "consumers are the two C ABI crates, and the one of them that turns the "
        "shared-memory feature on does it from its own shared-memory arm "
        "(`wz-capi-c`'s `zenoh-c-shared-memory`). What a C program can reach is "
        "that crate's symbol set, graded against upstream's own library, and the "
        "gated methods are exercised by that arm's legs against upstream's own "
        "subscriber; `resource-snapshot` "
        "gates the accessor `SharedSession::message_reading`, the node's received-message "
        "count, which the pico crate's `snapshot_doors` test reads through the doors; "
        "`shared-key-ids` gates `faces::KeyIdPlan`, the key ids and each face's key-wire form "
        "the registry hands its face sessions, and `SharedSession::names_keys_by_link`, which "
        "the pico crate's `key_ids` test drives through the doors in its tokio build",
        frozenset({"resource-snapshot", "shared-key-ids", "transport-shm"}),
    ),
    "wz-capi-coop": (
        "the cooperative engine behind a wz C ABI: a workspace-internal rlib the C ABI crate "
        "selects as its engine, with no path a C program names; its features that gate a "
        "public items, `scout`, `scout-datagram`, `listen`, `tls-mbedtls` and `tls-rustls`, are the "
        "blocking "
        "scouting window, the window over one datagram socket of the stack the engine runs on "
        "(`scout_datagram::scout_window`, which the pico ABI's `scout-mcu` asks through, and "
        "`run_scout` and `scout_first` over it), the listening role's `CoopEngine::listening` and the host's `tls/` link "
        "(`tls::HostTls`) over Mbed TLS (`tls::MbedTls`) or rustls (`tls::RustlsTls`), and all "
        "five are run: the second by `scout_datagram`'s unit tests, the others over loopback "
        "sockets (`tests/tls_provider.rs` for Mbed TLS, and both channels through the pico "
        "ABI's `tls_coop_roundtrip`, under its `tls-mbedtls` and `transport-link-tls`); `shared-key-ids` gates `OpenKeyIds::shared` and "
        "`OpenKeyIds::new`, the dictionary and the endpoints' key-wire forms an open hands the "
        "session, which `tests/shared_key_ids.rs` runs over loopback; `app-transport` gates the "
        "`app_link` re-export of the runtime's links over a transport the program supplies, "
        "which the pico ABI's `app_transport_doors` opens a session over; `group-host` gates "
        "`host_group::HostGroups`, the groups a session joins on the host's own sockets, which "
        "`host_group`'s unit tests run and Layer M runs over a real group; "
        "`serial-host` gates `host_serial`'s `SerialStream`, `SerialPlace`, `WithSerial` and "
        "`with_serial`, the `serial/` links every ABI composes over the host's ttys, which the "
        "crate's own `tests::host_serial` runs between two sessions over two pty pairs; "
        "`unixpipe-host` gates `host_unixpipe`'s `PipeStream`, `PipePlace`, `WithUnixpipe` and "
        "`with_unixpipe`, the `unixpipe/` links every ABI composes over the host's named FIFOs, "
        "which the crate's own `tests::host_unixpipe` runs between a listener and two clients; "
        "`transport-stats` gates `CoopEngine::transport_stats`, the session's transport "
        "counters, a Rust surface neither C ABI reports, which the crate's own "
        "`tests::congestion` reads; `time-base` gates `ClockMoves`, the word of a clock the "
        "program moves that ends a read's wait, which the pico ABI's time base hands the engine "
        "and the crate's own `clock_moves_tests` run; `runtime-plan` gates `ArenaPlan::rows`, "
        "the plan of a session's arena read row by row, `PlanFrom::Config` and `CoopEngine::open` "
        "with the opens beside it, the plan laid out from the config at the open, which the "
        "crate's own tests run whatever it says (`tests::arena` and every engine test) and the "
        "pico ABI's `config-limits` and `config-document` builds open through; `raweth` gates the "
        "`raweth_group` re-export of the runtime's joiner of `reth/` groups, which the pico "
        "ABI's `raweth-transport` wraps the host's groups in and the runtime's own "
        "`raweth_group` unit tests run; `advanced-cache` gates `SessionRows::cache_bytes`, the "
        "row of a session's arena the advanced publishers' caches keep their samples in, which "
        "the open claims and the crate's own "
        "`an_open_keeps_a_zeroed_ring_of_its_own_for_its_caches` runs; `query` gates "
        "`SessionRows::held_replies`, the replies the consolidating gets hold, which the open "
        "lends and `tests::arena` holds to the lent rows; "
        "`resource-snapshot` gates `CoopEngine::message_reading`, what the receive paths of the "
        "session's links and groups counted, which `tests::congestion` and `tests::group` read; "
        "`udp-listen` gates `PlanShape::over_udp` and `group` gates `PlanShape::joining`, the "
        "shapes of a session that listens on `udp/` and of a group's member, by which the pico "
        "ABI's `udp-listen` and `multicast-transport` builds lay out the regions of those "
        "sessions when they are compiled (`session::preset_shapes`), and which the crate's own "
        "`tests::arena` holds to the shape of the config each stands for "
        "(`a_listeners_shape_is_the_shape_of_its_config`, "
        "`a_group_members_shape_is_the_shape_of_its_config`); `queryable` gates "
        "`CoopEngine::history_queryables`, `share_history_queryables` and the refusal "
        "`HistoryShareRefused`, the share of the rows an open kept for the history caches' "
        "queryables, which the pico ABI's history-queryables door states and the crate's own "
        "`a_history_cache_takes_a_kept_row_and_then_the_common_one` runs; `key-set-closed` "
        "gates `CoopEngine::hold_key_set`, the closed key set an assembled engine holds before "
        "its open, which the pico ABI's `zext_config_set_key_set` hands it and `tests::key_set` "
        "runs; `link-peer` gates `LINK_PEER_CARRIED`, whether the engine's messages name the "
        "node at the far end of their link, which the pico ABI's link-peer doors read and "
        "`tests::link_peer` asserts; `node-clock` gates `NodeClockAsk`, `CoopEngine::node_clock` and "
        "`OpenError::ClockRefused`, the session's node clock the open builds from the config's ask "
        "and keeps in the engine's place, which the pico ABI's stampers borrow through the engine "
        "and the crate's own `the_open_builds_the_node_clock_its_config_asks_for_over_the_sessions_zid` "
        "and `an_open_whose_clock_bound_is_refused_opens_nothing` run; `gossip` gates `GossipAsk`, "
        "the policy the session gossips under, which the pico ABI's open resolves from the "
        "config's document and hands the engine, and which the crate's own `tests::gossip` and "
        "the pico ABI's `coop_gossip_mesh` run between peers that each dial a third; "
        "`routing-namespace` gates `SessionNamespace`, the routing namespace "
        "`CoopConfig::namespace` opens a session under (an empty enum of the same name without "
        "it, so the config names the field in either build), which the crate's own "
        "`tests::namespace` runs over the simulated world; `open-plan` gates `open_plan`, this "
        "engine's factory of the open plan (`CoopBuild`, `CoopChoices`, `PlannedOpen`), which "
        "makes a zenoh document's plan into the config the engine opens a session from and which "
        "the module's own tests run on documents of each role; `transport-qos` and "
        "`transport-lowlatency` each gate `SessionTransport`, the unicast transport "
        "`CoopConfig::transport_mode` offers on each link (an empty enum of the same name with "
        "neither), which the crate's own `tests::transport_mode` runs between two sessions of "
        "the simulated world; `quic` gates `quic`, the host's `quic/` link (`quic_tls`, the "
        "TLS of the dial and the listener made from a config's material, and the re-exports of "
        "`wz-link-quic`'s host and connection and the runtime's `QuicLinks`), which the pico "
        "ABI's `transport-link-quic` builds the session's links from and the module's own "
        "`quic::tests` run over loopback sockets; `transport-compression` gates "
        "`SessionCompression`, the batch compression `CoopConfig::compression` offers on each "
        "link (an empty enum of the same name without it), which the crate's own "
        "`tests::compression` runs between two sessions of the simulated world and reads off "
        "the stream they write; `auth-usrpwd` gates `SessionUsrPwd`, the user-password "
        "authentication `CoopConfig::usrpwd` runs on each link (an empty enum of the same name "
        "without it), which the crate's own `tests::user_password` runs between two sessions of "
        "the simulated world; `auth-pubkey` gates `SessionPubKey`, the public-key "
        "authentication `CoopConfig::pubkey` runs on each link (an empty enum of the same name "
        "without it), which the crate's own `tests::rsa_identity` runs between two sessions of "
        "the simulated world; `transport-multilink` gates `SessionMaxLinks`, the count of links "
        "to one peer `CoopConfig::max_links` runs the multilink extension under (an empty enum of "
        "the same name without it), which the crate's own `tests::multilink_offer` runs between "
        "two sessions of the simulated world; `interceptors` gates `SessionTrafficPolicy`, the "
        "traffic policy `CoopConfig::traffic_policy` judges each record a face's peer sends and "
        "each message a link sends by (an empty enum of the same name without it), which the "
        "crate's own `tests::access_rules` and `tests::traffic_rules` run between two sessions "
        "of the simulated world; `lease-beside-read` gates `LeaseTurn`, "
        "`LeaseTurnRefused` and `CoopEngine::lease_turn`, the keep-alives a thread of the ABI's "
        "sends beside the read, and `LeaseBesideRead`, what `CoopConfig::lease_beside_read` "
        "holds (an empty enum of the same name without it), which the crate's own "
        "`tests::lease_turn` runs over the simulated world and the zenoh-c ABI's cooperative "
        "session turns on; "
        "`transport-shm` gates `SessionShm`, the reader "
        "of the shared memory `CoopConfig::shared_memory` offers on each link (an empty enum of "
        "the same name without it), which the crate's own `tests::shared_memory` runs between "
        "two sessions of the simulated world; "
        "`liveliness-to-self` gates `LivelinessToSelf`, a "
        "session's own tokens told to its own liveliness subscribers and answering its own "
        "liveliness get (an empty enum of the same name without it, so "
        "`CoopConfig::liveliness_to_self` is named in either build), which the C ABI crate's "
        "`liveliness` turns on and the crate's own `tests::liveliness` and `tests::snapshot` run; "
        "`scout-survey` gates `scout::survey`, zenoh's scout that asks again each window and "
        "lends each Hello as it arrives, and `scout::AskSockets`, the interfaces, hop limit and "
        "loopback its sockets are opened with, which the C ABI crate's `scout` runs `z_scout` "
        "and a client's lookup on and `scout::tests` runs against a responder on loopback; "
        "`scout-answer` gates `scout_answer` (`ScoutAnswerAsk`, `ScoutAnswerCounts`) and "
        "`CoopEngine::scout_answers`, a session's answering of the Scouts of its scouting group "
        "(`ScoutAnswerAsk` is an empty enum of the same name without it, so "
        "`CoopConfig::scout_answer` is named in either build), a capability the zenoh-pico "
        "preset leaves off, which the zenoh-c ABI's peer turns on and the crate's own "
        "`tests::scout_answer` runs against the engine's own scout over loopback; "
        "`scout-autoconnect` gates `scout::autoconnect`, the faces a peer opens to the nodes "
        "its scouting finds, which the C ABI crate's `peer` runs and the crate's own "
        "`tests::scout_autoconnect` runs against a peer that answers over loopback; "
        "`admin-space` gates `admin_space` (`AdminSpace`, `COMPLETE`), the runtime admin space "
        "a session answers on `@/<zid>/<whatami>/**`, off by default as upstream's is, which the "
        "zenoh-c ABI's cooperative session declares at its open where its config enables it, and "
        "which the crate's own `admin_space` tests and the C ABI crate's admin space tests run "
        "between a peer and a client over loopback",
        frozenset(
            {
                "admin-space",
                "advanced-cache",
                "app-transport",
                "auth-pubkey",
                "auth-usrpwd",
                "gossip",
                "group",
                "group-host",
                "interceptors",
                "key-set-closed",
                "lease-beside-read",
                "link-peer",
                "listen",
                "liveliness-to-self",
                "node-clock",
                "open-plan",
                "query",
                "quic",
                "queryable",
                "raweth",
                "resource-snapshot",
                "routing-namespace",
                "runtime-plan",
                "scout",
                "scout-answer",
                "scout-autoconnect",
                "scout-datagram",
                "scout-survey",
                "serial-host",
                "shared-key-ids",
                "time-base",
                "tls-mbedtls",
                "tls-rustls",
                "transport-compression",
                "transport-lowlatency",
                "transport-multilink",
                "transport-qos",
                "transport-shm",
                "transport-stats",
                "udp-listen",
                "unixpipe-host",
            }
        ),
    ),
    "wz-tls-mbedtls": (
        "the secure channel over Mbed TLS that the cooperative engine's `tls/` link runs (its "
        "consumers are `wz-capi-coop`, whose `tls-mbedtls` turns both features on, and the deploy "
        "images); it is not a surface the analyzer's diagnostic axis probes. The one public item "
        "the two gate together is `channel::HOST_KEY_SLOTS`, the number of keys the host build's "
        "key store holds (`host-lock` selects the host configuration, `vendored` builds it), "
        "which this crate's own tests hold to the library's store (`tests.rs` and "
        "`tests/key_store_exhaustion.rs`). `session-slot` (with `alloc`) selects the slot form of "
        "the cooperative engine's task, and what it gates off, `CountedTlsListener` and "
        "`TlsDial::listen_counted`, is the heap form's accept counting that the cooperative "
        "engine's listener calls, run by its `stream` tests. `es256` gates `es256::PsaEs256` and "
        "`random_echo`, the ES256 verifier and the echo of a sealed lifecycle command over PSA "
        "(decision D17), which a fixed node's verbs verify with and the crate's `es256` tests "
        "hold to a signature `ring` made",
        frozenset({"host-lock", "vendored", "session-slot", "es256"}),
    ),
    "wz-capi-port": (
        "the port between a wz C ABI and its engine: a workspace-internal rlib with no path a C "
        "program names. "
        "`shared-key-ids` gates `wire_on_link` and `interest_on_link`, a key and an Interest's "
        "key as one link's key-wire form names them, which both engines call for each link, this "
        "crate's `link_form_tests` run and the cooperative engine's `shared_key_ids` tests run; "
        "`shared-sinks` gates `SubscriberSink::shared`, `MatchingSink::shared`, "
        "`LivelinessSink::shared`, `LivelinessSink::per_leg`, `LivelinessSink::mint_leg`, "
        "`SharedLiveliness`, `SharedLivelinessFn` and "
        "`SharedSampleFn`, a Rust program's own closure as a callback, which the engines with a "
        "Rust API name and this crate's `shared_sink_tests` and the cooperative engine's tests run. "
        "`key-anchors` gates `WireKey::keeping` and `WireKey::aliased_in`, a key that keeps an "
        "object of the ABI's alive past its declaration, which the advanced subscriber's host, the "
        "Rust API and the cooperative engine's `liveliness` tests make and this crate's own "
        "`tests::a_kept_` run; without it `KeyAnchor` is of no size, which "
        "`tests::an_anchor_is_of_no_size_where_no_abi_keeps_one` holds. "
        "`owned-key-rests` gates `WireKey::aliased`, a key whose rest is a copy of its own, which "
        "the Rust API and the advanced subscriber's host make, `key-anchors` names and this "
        "crate's own `tests::an_owned_rest_` run; without it a key has no drop, which "
        "`tests::a_key_holds_no_text_of_its_own_where_no_abi_makes_one` holds. "
        "`column-sides` gates `SubscriberSink::Column`, `LivelinessSink::Column` and "
        "`ColumnRoute`, a side subscription whose deliveries are walked through a subscriber's "
        "column by the route its engine's form has, which an engine whose ABI hosts the advanced "
        "plane names, the advanced subscriber's host declares and the cooperative engine's and the "
        "core's `column` tests run; without it each sink keeps its callback forms alone. "
        "`os-sys` asks the platform (`wz-platform`) for the lock, condition variable and threads "
        "`std` makes, of the host's own calls, for a host library built without `std`, and "
        "gates the port's own `face_record` with `std`, a host's record of a face; every site "
        "is `any(std, os-sys)`, so it gates no name a default build lacks, and the pico ABI's "
        "default `os-host` turns it on",
        frozenset(
            {
                "column-sides",
                "key-anchors",
                "os-sys",
                "owned-key-rests",
                "shared-key-ids",
                "shared-sinks",
            }
        ),
    ),
    "wz-platform": (
        "the platform the session core, the engine port, the engines and the C ABIs stand on: a "
        "workspace-internal rlib with no path a C program names. `os-sys` makes, for a host "
        "library built without `std`, the lock, condition variable and threads `std` makes, of "
        "the host's own calls (`os`: the `wz-host-sync` re-export, `StaticMutex`, "
        "`StaticCondvar`); every site is `any(std, os-sys)`, so it gates no name a default "
        "build lacks, and the pico ABI's default `os-host` turns it on through the port's "
        "`os-sys`",
        frozenset({"os-sys"}),
    ),
    "wz-capi-c": (
        "a C ABI crate: its public contract is the SYMBOL SET a C program "
        "links against, not a Rust path a consumer names, and that contract "
        "is already measured against upstream's own library on all four ABI "
        "arms. Held to `ABI_CONTRACT` below rather than to this sentence",
        # The four instruments of the observation plane gate `pub mod clock_source`, `event_log`,
        # `supervision` and `snapshot`, whose public items are wz's own `wz_capi_c_*` doors, each
        # `#[no_mangle] extern "C"`, and the types and constants they take, all declared in
        # `wz_capi_c.h`. Off by default as the reference build is; upstream has no name for them.
        # `identity-make` the same: it gates `pub mod identity`, whose public items are the door
        # `wz_capi_c_identity_make` and the struct it fills, declared in `wz_capi_c.h`; off by
        # default for the size of the certificate writer it links.
        # `switch-doors` the same: it gates `pub mod switch_doors`, whose public items are the
        # ten `wz_capi_c_*_ext` doors (the liveliness get's with `liveliness-get` too), the three
        # `_default` functions and the three statement structs, declared in `wz_capi_c.h`; off by
        # default, as upstream has no such statements.
        # `segment-sender` the same: it gates `pub mod segment_sender`, whose public items are the
        # `wz_capi_c_segment_*` doors and the structs and constants they take, declared in
        # `wz_capi_c.h`; off by default, as upstream has no such doors.
        # `rx-callback-offload` the same: it gates `pub mod offload`, whose public items are the
        # three `wz_capi_c_*offload*` doors and the structs and constants they take, declared in
        # `wz_capi_c.h`; off by default, as upstream runs a callback where the sample arrives.
        # `time-base` the same: it gates `pub mod time_base`, whose public items are the
        # `wz_capi_c_time_base_*` doors, `wz_capi_c_config_time_base` and the structs and function
        # types they take, declared in `wz_capi_c.h`; off by default, as upstream times its sessions
        # by the system's clock alone.
        frozenset(
            {
                "clock-source",
                "event-ring",
                "identity-make",
                "lifecycle-doors",
                "resource-snapshot",
                "rx-callback-offload",
                "segment-sender",
                "supervision",
                "switch-doors",
                "time-base",
                "zenoh-c-no-unstable-api",
                "zenoh-c-shared-memory",
            }
        ),
    ),
    # R3416 -- `admin-space` (pico's `Z_FEATURE_ADMIN_SPACE`, off by default as upstream's is)
    # gates `pub mod admin_space`, whose two public items are pico's `zp_start_admin_space` and
    # `zp_stop_admin_space`, both `#[no_mangle] extern "C"`. It is the first non-default feature
    # of this crate to gate a public item; the others gate private modules or default-on ones.
    "wz-capi-pico": (
        "a C ABI crate: its public contract is the SYMBOL SET a C program "
        "links against, not a Rust path a consumer names, and that set is "
        "measured against upstream's own library. Held to `ABI_CONTRACT` "
        "below rather than to this sentence",
        # `clock-source` gates `pub mod clock_source`, whose three public items are wz's own
        # doors `zext_clock_source_register`, `zext_clock_source_unregister` and
        # `zext_clock_report`, each `#[no_mangle] extern "C"` and declared in `zext.h`. Like
        # `admin-space` it is off by default; unlike it, upstream has no name for them.
        # `event-ring` gates `pub mod event_log`, whose public items are wz's own doors
        # `zext_event_emit`, `zext_event_read`, `zext_event_advance` and
        # `zext_event_get_dropped`, declared in `zext.h`, off by default as `clock-source` is.
        # `supervision` gates `pub mod supervision`, whose public items are wz's own doors
        # `zext_supervision_set_hook`, `_start`, `_feed`, `_stop`, `_check`, `_get_healthy` and
        # `_get_state`, declared in `zext.h`, off by default as `event-ring` is.
        # `resource-snapshot` gates `pub mod snapshot`, whose public items are wz's own doors
        # `zext_snapshot_set_source`, `_poll`, `_get_size` and `_read`, and the types they take,
        # declared in `zext.h`, off by default as `supervision` is.
        # `segment-sender` gates `pub mod segment_sender`, whose public items are wz's own doors
        # `zext_segment_sender_new`, `_put`, `_split`, `_next`, `_set`, `_loan`, `_move`,
        # `_drop`, `zext_segment_put_options_default` and the two `zext_internal_*` doors,
        # and the types and constants they take, declared in `zext.h`; off by default, as
        # upstream has no such doors.
        # `e2e-sender` gates `pub mod e2e_sender` and `e2e-receiver` gates `pub mod e2e_receiver`,
        # whose public items are wz's own doors `zext_e2e_sender_*` and `zext_e2e_receiver_*`,
        # the types and constants they take, declared in `zext.h` (what both share is the
        # private `mod e2e`); `e2e-sender-demux` gates the receiver's two slot doors
        # `zext_e2e_receiver_get_counts` and `_get_slot_sender` inside it. Off by default in
        # this ABI, as upstream has no such doors.
        # `scout-mcu` gates `pub mod scout` beside the default `scout`: the same module, whose
        # public items are pico's `z_scout`, `z_hello_*` and `z_closure_hello*` doors, each
        # `#[no_mangle] extern "C"`, and the types they take; the feature only changes the window
        # the doors ask through (one datagram socket of the engine's stack, for an image).
        # `remote-declaration-watch` and `declarations-synced-event` each gate `pub mod
        # decl_watch` (either one is enough), whose public items are wz's own doors
        # `zext_declare_declaration_listener` and `zext_undeclare_declaration_listener`, the event
        # struct, the owned listener and the constants they take, declared in `zext.h`, off by
        # default as the observation plane's doors are.
        # `e2e-supervision` gates `pub mod stream_supervision`, whose public items are wz's own
        # doors `zext_stream_supervisor_new`, `_add`, `_received`, `_set_condition`,
        # `_set_sender_present`, `_set_callback`, `_poll`, `_get_stream_errors`,
        # `_get_node_errors`, `_get_phase`, `_get_notify`, `_start_task`, `_stop_task`, `_loan`,
        # `_loan_mut`, `_move`, `_drop` and the two
        # `zext_internal_*` doors, and the types and constants they take, declared in
        # `zext.h`; off by default, as upstream has no such doors.
        # `app-transport` gates `pub mod app_transport`, whose public items are wz's own doors
        # `zext_transport_new`, `_received`, `_event`, `_accepted`, `_loan`, `_move`, `_drop`,
        # `zext_config_set_transport` and the two `zext_internal_transport_*` doors, and the types
        # and constants they take, declared in `zext.h`; off by default, as upstream has no such
        # doors.
        # `link-event-cause` gates, beside `app-transport`, `pub mod link_cause`, and inside it
        # wz's own doors `zext_link_event_get_cause`, `_get_event`, `zext_link_event_with_cause_*`
        # and the owned and moved structs of the event, and in `pub mod connectivity` the door
        # `zext_declare_link_events_listener`, declared in `zext.h`; off by default, as upstream
        # has no such doors.
        # `supervision`, `e2e-supervision`, `replay-cache`, `link-event-cause` and either of
        # `remote-declaration-watch` and `declarations-synced-event` each gate in `pub mod
        # closures` one `zext_closure_family!` call, which expands to the closure doors of its
        # event (`zext_closure_<event>`, `_call`, `_loan`, `_move`, `_drop` and the two
        # `zext_internal_closure_<event>_*` doors) and the event, callback and closure types they
        # take, declared in `zext/handles.h`; `ABI_CONTRACT` reads the macro's definition.
        # `capability-query` gates `pub mod capability`, whose public item is wz's own door
        # `zext_capability_present`, declared in `zext.h`; off by default, as upstream has no such
        # door and an image built for one deployment knows its capabilities when it is compiled.
        # `time-base` gates `pub mod time_base`, whose public items are wz's own doors
        # `zext_time_base_new`, `_advanced`, `_loan`, `_move`, `_drop`,
        # `zext_config_set_time_base` and the two `zext_internal_time_base_*` doors, and the types
        # they take, declared in `zext.h`; off by default, as upstream has no such doors.
        # `shared-key-ids` gates the doors `zext_config_set_key_ids` and
        # `zext_config_set_key_wire_form` of `pub mod key_ids`, declared in `zext.h`; off by
        # default, as upstream has no such doors.
        # `config-document` gates the door `zext_config_apply_document` of `pub mod config_policy`
        # (its two siblings are in every build), declared in `zext.h`; off by default, as
        # zenoh-pico reads no document and the door links a JSON5 reader.
        # `replay-cache` gates `pub mod replay_publisher` and `pub mod replay_subscriber`, whose
        # public items are wz's own doors `zext_replay_publisher_storage_size`, `_new`,
        # `_record`, `_put`, `_serve`, `_get_phase`, `_get_counts`, `_loan`, `_move`, `_drop`,
        # `zext_replay_serve_options_default`, `zext_replay_subscriber_options_default`,
        # `_new`, `_poll`, `_get_phase`, `_get_counts`, `_loan`, `_move`, `_drop` and the four
        # `zext_internal_replay_*` doors, and the types and constants they take, declared in
        # `zext.h`; off by default, as upstream has no such doors.
        # `message-catalog` gates `pub mod message_catalog`, whose public items are wz's own doors
        # `zext_message_catalog_new`, `_len`, `_find`, `_find_id`, `_find_node`, `_get_entry`,
        # `_get_direction`, `_get_supervision_start_delay`, `_loan`, `_move`, `_drop`, the two
        # `zext_internal_message_catalog_*` doors, and, beside `e2e-sender`, `e2e-receiver` and
        # `e2e-supervision`, `zext_e2e_sender_from_catalog`, `zext_e2e_receiver_from_catalog`,
        # `_get_supervision_rows` and `_supervise`, with the types and constants they take,
        # declared in `zext.h`; off by default, as upstream has no such doors.
        # `instance-key` gates `pub mod instance_key`, whose public items are wz's own doors
        # `zext_instance_keyer_from_descriptor_set`, `_get_instances`, `_index`, `_flush`,
        # `_get_counts`, `_get_last`, `_set_last`, `_loan`, `_move`, `_drop`,
        # `zext_instance_keyer_options_default` and the
        # two `zext_internal_instance_keyer_*` doors, and the types and constants they take,
        # declared in `zext.h`; `e2e-receiver` and `e2e-sender` gate its `_judge` and `_protect`
        # doors inside it. Off by default, as upstream has no such doors.
        # `message-payload` gates `pub mod message_payload`, whose public items are wz's own doors
        # `zext_payload_schema_from_descriptor_set`, `_loan`, `_move`, `_drop`, `zext_message_payload_new`,
        # `_options_default`, `_storage_size`, `_get_key_expr`, the six `_set_*` and six `_get_*`
        # doors, `_get_count`, `_clear`, `_reset`, `_encode`, `_decode`, `_refusal`, `_loan`, `_move`, `_drop`, the four `zext_internal_*`
        # doors of the two handles, and the types they take, declared in `zext.h`; off by
        # default, as upstream has no such doors.
        # `proto-text` gates the doors `zext_payload_schema_new` (inside `message-payload`'s
        # module) and `zext_instance_keyer_new` (inside `instance-key`'s), which read a schema
        # from `.proto` text, and, beside either of those two, `pub mod proto_file`, whose one
        # public item is the `zext_proto_file_t` struct both take, declared in `zext.h`; off
        # by default, as upstream has no such doors and a schema is otherwise read from the
        # `FileDescriptorSet` `protoc` compiled.
        # `object-pool` gates `pub mod object_pool`, whose public items are wz's own doors
        # `zext_object_pool_storage_size`, `_reserve`, `_get_class` and `_release`, the
        # `ZEXT_OBJECT_POOL_CLASSES` constant and the two structs they take, declared in
        # `zext.h`; `object-pool-region` gates its `zext_object_pool_place` door inside it. Off
        # by default, as upstream has no such doors.
        # Each of `e2e-sender`, `e2e-receiver`, `e2e-supervision`, `instance-key`,
        # `message-catalog` and `replay-cache` also gates `pub mod ext_interface`, the versioned
        # interface the doors of those capabilities reach the core through, whose public items are
        # wz's own doors `zext_interface_version`, `_session_facts`, `_bytes_view` and
        # `_run_in_callback`, and the types and constants they take, declared in `zext.h`; and
        # `pub mod additional`, whose public item is wz's own door `zext_additional_interface`.
        # `session-memory` gates `pub mod session_memory`, whose public items are wz's own doors
        # `zext_session_get_memory` and `zext_session_get_memory_row` and the two structs they
        # write, declared in `zext.h`; off by default, as upstream has no such doors.
        # `switch-doors` gates `pub mod link_sets`, whose public items are wz's own doors
        # `zext_link_set_from_slots` and the declaring doors with an options struct
        # (`zext_declare_subscriber`, `zext_declare_queryable`, `zext_declare_querier`,
        # `zext_liveliness_declare_token`, `zext_liveliness_declare_subscriber`), their
        # `*_options_default` doors and structs, and the `zext_link_set_t` they take, declared in
        # `zext.h`; off by default, as upstream has no such doors. A door of several members is
        # gated by any capability one of them needs: `switch-doors` gates, beside
        # `publication-options`, the doors of `pub mod publication` that take a set of links
        # (`zext_put`, `zext_declare_publisher`) and, beside `get-options`, those of
        # `pub mod get_end`.
        # `publish-retry` gates, beside `publication-options`, the write doors of
        # `pub mod publication` (`zext_put`, `zext_delete`, `zext_publisher_put`,
        # `zext_publisher_delete`, their `*_options_default` doors) and the `zext_retry_t` they
        # take; `matching-links`, `link-set-reads` and
        # `keyexpr-on-links` each gate `pub mod link_reads`, whose public items are the doors that
        # read a write filter link by link, an entity's set and a key's set, and the structs they
        # write; `entity-link-table` gates `pub mod link_table`, whose public items are
        # `zext_config_set_entity_links` and the row it takes. All declared in `zext.h`; off by
        # default, as upstream has no such doors.
        # `placed-channels` gates `pub mod placed_channel`, whose public items are wz's own doors
        # `zext_channel_options_default`, `zext_channel_storage_held` and, for each of the sample,
        # query and reply kinds, `zext_channel_*_storage_size`, `_new_in`, `_try_recv`, `_recv`,
        # `_get_counts`, `_loan`, `_move`, `_drop` and the two `zext_internal_channel_*` doors, and
        # the types and constants they take, declared in `zext.h`; off by default, as upstream has
        # no such doors.
        # Each of the following gates wz's own doors, declared in `zext.h` and off by default, as
        # upstream has no such doors, and the types and constants they take: `encoding-parts`
        # `pub mod encoding_parts` (`zext_encoding_get_parts`); `key-set-closed` `pub mod key_set`
        # (`zext_config_set_key_set`); `link-facts` `pub mod link_facts` (`zext_link_get_facts`,
        # `zext_session_get_links`); `link-peer` `pub mod link_peer` (`zext_sample_get_link_peer`,
        # `zext_query_get_link_peer`, `zext_reply_get_link_peer`); `link-settings`
        # `pub mod link_settings` (`zext_link_settings_default`, `zext_config_set_link_settings`);
        # `open-declared` `pub mod open_declared` (`zext_open`, `zext_close`);
        # `publisher-settings` `pub mod publisher_settings` (`zext_publisher_get_settings`,
        # `zext_publisher_set_settings`, `zext_publisher_get_encoding`) and, beside
        # `publication-options`, the `ZEXT_QOS_*` mask of `pub mod publication`;
        # `publication-options` the doors of `pub mod publication` (`zext_put`, `zext_delete`,
        # `zext_publisher_put`, `zext_publisher_delete`, `zext_declare_publisher` and their
        # `*_options_default` doors) with the `ZEXT_SEND_*` outcomes and the `zext_qos_t` they
        # take; `get-options` the doors of `pub mod get_end` (`zext_get`,
        # `zext_get_options_default` and, beside `liveliness-get`, `zext_liveliness_get`) with the
        # `ZEXT_GET_*` ends; `locality-check` the two doors
        # `zext_locality_allows_local` and `_remote` of `pub mod locality`; `tls-mbedtls`
        # `pub mod tls_memory` (`zext_tls_memory_place`, `zext_tls_memory_release`), the memory
        # of the TLS library's arena; `token-state` `pub mod token_state`
        # (`zext_liveliness_token_get_state`); and `testing-doors` `pub mod transmit_hold`
        # (`zext_session_hold_transmit`), a test door of `zext_testing.h` which no release has,
        # where `transmit-hold` is the engine's hold behind it and gates no item of this crate.
        # `transfer-receiver` gates `pub mod transfer_receiver`, whose public items are wz's own
        # doors `zext_transfer_receiver_storage_size`, `_options_default`, `_new_in`, `_receive`,
        # `_poll`, `_reset`, `_get_phase`, `_get_counts`, `_loan`, `_loan_mut`, `_move`, `_drop`
        # and the two `zext_internal_transfer_receiver_*` doors, the `transfer` closure's doors,
        # and the types and constants they take, declared in `zext.h`; off by default, as
        # upstream has no such doors. `transfer-sender` gates `pub mod transfer_sender`, whose
        # public items are wz's own doors `zext_transfer_sender_options_default`, `_new`, `_put`,
        # `_split`, `_get_frame_size`, `_get_next`, `_set_next`, `_loan`, `_loan_mut`, `_move`,
        # `_drop` and the two `zext_internal_transfer_sender_*` doors, and the types and constants
        # they take, declared in `zext.h`; off by default for the same reason.
        frozenset(
            {
                "admin-space",
                "app-transport",
                "capability-query",
                "clock-source",
                "config-document",
                "declarations-synced-event",
                "e2e-receiver",
                "e2e-sender",
                "e2e-sender-demux",
                "e2e-supervision",
                "encoding-parts",
                "entity-link-table",
                "event-ring",
                "get-options",
                "instance-key",
                "key-set-closed",
                "keyexpr-on-links",
                "link-event-cause",
                "link-facts",
                "link-peer",
                "link-set-reads",
                "link-settings",
                "locality-check",
                "matching-links",
                "message-catalog",
                "message-payload",
                "object-pool",
                "object-pool-region",
                "open-declared",
                "placed-channels",
                "proto-text",
                "publication-options",
                "publish-retry",
                "publisher-settings",
                "remote-declaration-watch",
                "replay-cache",
                "resource-snapshot",
                "scout-mcu",
                "segment-sender",
                "session-memory",
                "shared-key-ids",
                "supervision",
                "switch-doors",
                "time-base",
                "tls-mbedtls",
                "testing-doors",
                "token-state",
                "transfer-receiver",
                "transfer-sender",
            }
        ),
    ),
    # The second form of the pico C ABI (docs/capi-pico-additional-library.md): the doors of the
    # additional capabilities compiled again, by `#[path]`, from `wz-capi-pico`'s own door files
    # into a library of their own over the core library. Each feature here is `wz-capi-pico`'s of
    # that name: `e2e-sender`, `e2e-receiver`, `e2e-supervision`, `instance-key`,
    # `message-catalog`, `message-payload`, `replay-cache` and `transfer-receiver` gate the
    # `pub mod` of their door files, and each of them but `message-payload` and
    # `transfer-receiver` (whose `e2e-receiver` does) gates `pub mod additional` too;
    # `transfer-receiver` gates the transfer closure's view as well; `transfer-sender` gates
    # `pub mod transfer_sender` and, with `replay-cache`, the publisher's view it puts on;
    # `proto-text` gates the two doors that read a schema from text inside those files and `pub mod proto_file`;
    # `event-ring`, `replay-cache` and `time-base` gate the modules of `src/core_view.rs`, the
    # core's C ABI as the doors import it, and their re-exports at the crate root, where the door
    # files name them; `time-base` gates too the two interface calls through which the doors hold
    # and read the program's time base. A `#[path]` module, an inline module and a re-export are
    # shapes `ABI_CONTRACT` refuses, so the row is held to `PROSE_ONLY` below.
    "wz-capi-pico-ext": (
        "a C ABI library built as a `cdylib` alone, so no Rust consumer can take a dependency on "
        "it and name a path; its exports are the doors of `wz-capi-pico`'s own files, which that "
        "package's row holds to `ABI_CONTRACT`, and `additional_view_tests` in that crate holds "
        "what it imports of the core to the core's declarations",
        frozenset(
            {
                "e2e-receiver",
                "e2e-sender",
                "e2e-supervision",
                "event-ring",
                "instance-key",
                "message-catalog",
                "message-payload",
                "proto-text",
                "replay-cache",
                "time-base",
                "transfer-receiver",
                "transfer-sender",
            }
        ),
    ),
    "wz-codecs-test-support": (
        "a test-support crate: `publish = false`, and NO workspace library "
        "consumes it -- every edge into it is a `dev-dependency`, so the only "
        "Rust sites that can name its gated paths are this workspace's own "
        "test targets. Held to `TEST_ONLY_REACH` below rather than to this "
        "sentence",
        frozenset(
            {
                "codec-declare",
                "codec-push",
                "codec-request",
                "codec-response",
                "codec-response-final",
            }
        ),
    ),
    "wz-link-lwip": (
        "an MCU link crate whose consumers are the deploy probes, not an "
        "external caller reaching for a path",
        # `tx-pool` gates the transmit pool (`pub mod tx_pool` and its generated
        # emit) at the crate root, a firmware's to install; `mac-rx-pool` the
        # receive pool (`pub mod mac_rx_pool` and its emit) the same way, and
        # `rx-hold` the sockets that hold lent frames (`pub mod rx_hold`).
        # Round 3277 -- `static-link-storage` joins: a SELECTOR for the MCU final
        # binary (it takes the allocating constructors out and puts the pool-taking
        # ones in), gating `pub mod static_slots` and the `*_in` binders. `tcp` gates
        # `pub mod tcp` (the stream socket over lwIP's raw TCP API) at the crate root,
        # a firmware's to use; it also builds lwIP's TCP sources (`lwip-sys/tcp`).
        frozenset(
            {
                "buffer-pool-session-rx-slim",
                "mac-rx-pool",
                "rx-hold",
                "static-link-storage",
                "tcp",
                "test-support",
                "tx-pool",
            }
        ),
    ),
    "wz-packet-socket": (
        "one feature, gating a Linux-only capture path",
        frozenset({"tap"}),
    ),
    "wz-host-net": (
        "the host's network facts and the multicast sockets built from them, reached through "
        "the tokio runtime's `link-interfaces` and `locator-iface` (which forward here) and by "
        "the cooperative host; it is not a surface the analyzer's diagnostic axis probes, and "
        "its one feature, `locator-iface`, is run by this crate's own tests on the host's "
        "interface table",
        frozenset({"locator-iface"}),
    ),
    "wz-ext-pubsub": (
        "the rules of the advanced publisher and subscriber that no runtime owns, reached through "
        "the tokio runtime's re-exports at the paths it has always had and by the cooperative "
        "engine; it is not a surface the analyzer's diagnostic axis probes, and the features "
        "that gate a public item are run by this crate's own tests: `transport-shm` (a cached "
        "sample may hold a buffer of shared memory; the chunk the publisher puts, the tokio "
        "runtime's feature of that name forwarded), `advanced-publisher` (the publisher's "
        "composite and its plane, which the tokio runtime's `ext-pubsub-advanced-publisher` "
        "turns on), `ext-pubsub-sample-miss-detection` (the options a heartbeat beacon is "
        "sent with, forwarded the same way) and the subscriber's three, `advanced-subscriber` "
        "(its options and its ordering machine), `advanced-recovery` (the gap-recovery half) "
        "and `advanced-history` (the startup and late-publisher history), which the tokio "
        "runtime's `ext-pubsub-advanced-subscriber`, `-recovery` and `-history` turn on, "
        "`advanced-retention` (the sweep of the sources that went away, which the tokio "
        "runtime's `-recovery` turns on and the pico ABI's `advanced-source-retention`), "
        "`engine-host` (the subscriber hosted on an engine's port, which the cooperative "
        "engine's C ABI turns on), and `callback-outlet` (the subscriber's machine handing its "
        "samples and holes to callbacks it holds itself, which the tokio runtime's subscriber "
        "turns on and every test build of this crate keeps), and `group-events` (zenoh-ext's "
        "group membership, `group`, whose `group-membership` adds the union and the host over "
        "the engine's port inside it, which the tokio runtime's `ext-pubsub-group-membership` "
        "and the C ABI's `group` turn on). `host-sync` is the one this "
        "crate's tests do not turn on: its "
        "one public item is `advanced_cache`, the module `std` gates, behind a cfg of either, and "
        "what it changes is the lock beneath it, the host's own calls in place of `std`'s, for the "
        "C library's `os-host` form, which selects it where `advanced` builds the plane; the "
        "note rustc gives for a compound cfg names no feature, so the axis has nothing of it to "
        "probe",
        frozenset(
            {
                "host-sync",
                "transport-shm",
                "advanced-publisher",
                "advanced-subscriber",
                "advanced-recovery",
                "advanced-history",
                "advanced-retention",
                "engine-host",
                "callback-outlet",
                "ext-pubsub-sample-miss-detection",
                "group-events",
                "group-membership",
            }
        ),
    ),
    "wz-node-time": (
        "the node's time (the wall clock in NTP64, the node HLC with its per-role switch, the "
        "fallback stamper), reached through the tokio runtime's re-exports at the paths it has "
        "always had and by the cooperative engine; it is not a surface the analyzer's diagnostic "
        "axis probes, and its features that gate a public item are forwarded from the session "
        "core or the tokio runtime and run by this crate's own tests: `codec-push` (the "
        "forward-path stamp over a Push), `time-hlc` (the node clock) and `clock-source` (the "
        "clock registry an application registers sources in, which the node clock then reads) "
        "and `pubsub-ts-stack` (the clock the interceptions of a timestamp stack are recorded "
        "with, which a forwarder takes a stamp from), and `event-ring` (the node's event log, "
        "one ring the node writes events into, stamped with the node clock), and `time-base` "
        "(the time base a program supplies, which the tokio runtime's `program-time` re-exports "
        "and the pico ABI's door makes, and which a session's timers then read and wait on). "
        "With `clock-source` and `event-ring` they gate `observation`, the one behaviour of the "
        "doors of both C ABIs over the node's clock registry, event log, supervisor and resource "
        "sampler, with `supervision` (`observation::supervision`) and `resource-snapshot` "
        "(`observation::snapshot`), the supervisor and the snapshot being the session core's; "
        "each function in it is run by this crate's own `observation::` tests and again through "
        "each ABI's doors (`wz-capi-pico`'s `observation_links` and `wz-capi-c`'s door tests). "
        "`host-sync` is the one the crate's tests do not turn on: its one public item is "
        "`timestamp_source`, the module `std` gates, behind a cfg of either, and what it changes "
        "is the wall clock and the lock beneath it, the host's own calls in place of `std`'s, for "
        "the C library's `os-host` form, which selects it where a capability brings this crate "
        "in; the note rustc gives for a compound cfg names no feature, so the axis has nothing of "
        "it to probe",
        frozenset(
            {
                "clock-source",
                "codec-push",
                "event-ring",
                "host-sync",
                "pubsub-ts-stack",
                "resource-snapshot",
                "supervision",
                "time-base",
                "time-hlc",
            }
        ),
    ),
    "wz-auth": (
        "the auth methods a node plugs into the session handshake, a crate above the session "
        "core built by the engines that authenticate; not a surface the analyzer's diagnostic "
        "axis probes. `pubkey` gates the RSA public-key method and the accepted-key set its "
        "handshakes share, which need `std`",
        frozenset({"pubkey"}),
    ),
    "wz-shm-host": (
        "the shared memory of the process as a session engine on a host sends and reads it, a "
        "crate built on the session core's `extshm` seams that both engines, the zenoh-c ABI and "
        "the top crate link; not a surface the analyzer's diagnostic axis probes. "
        "`session-extshm` gates the establishment's auth segment and the handoff counters its "
        "links lease, which the core's handshake of the same name reads",
        frozenset({"session-extshm"}),
    ),
    "wz-open-plan": (
        "the reader of a node's configuration document and the open plan it makes, a crate with no "
        "runtime in it; reached through the tokio runtime's re-exports at the paths it had there "
        "(`zenoh_config`, `zenoh_config_finding`, `accept_bounds`) and through the tokio "
        "engine's C ABI crate (`wz-capi-core`: its open plan, session defaults, dial and listen "
        "phases, and the node's policy and authentication), whose features of the same names "
        "forward here; it is not a surface the analyzer's diagnostic axis probes. What each "
        "gates: `zenoh-config` (the document's reader, its findings, the gossip and scouting "
        "plans), the four interceptor capabilities `access-acl`, `access-downsampling`, "
        "`access-quota` and `access-qos-overwrite` (their part of the policy statement; their "
        "rule types are the router core's, which this crate re-exports), `interceptors` (the "
        "router core's interceptor configuration a statement builds), `access-extauth-usrpwd` and `access-extauth-pubkey` (the dictionary "
        "file and the RSA identity of the authentication statement), `adminspace-core` (the "
        "first key of upstream's document the reader leaves unhonoured, which the admin space "
        "reports), `session-defaults` (the publication QoS rules a session applies itself), "
        "`transport-unicast` (the timeouts left to an accept, the dial phase) and `open-plan` "
        "(the plan an open runs and the facilities it asks of the system). All but `open-plan` "
        "are run by this crate's own lane leg of `nondefault-tests-gate.sh` at every feature it "
        "has; `open-plan`'s modules hold no test of their own and are run through the tokio "
        "engine's C ABI crate, whose `open-plan` turns it on",
        frozenset(
            {
                "access-acl",
                "access-downsampling",
                "access-extauth-pubkey",
                "access-extauth-usrpwd",
                "access-qos-overwrite",
                "access-quota",
                "adminspace-core",
                "interceptors",
                "open-plan",
                "session-defaults",
                "transport-unicast",
                "zenoh-config",
            }
        ),
    ),
    "wz-rest": (
        "the REST bridge: the facade re-exports the whole crate as `wz::rest` "
        "and is its ONLY workspace consumer, so the path a Rust caller names "
        "into this gated surface is the facade's. Held to `FACADE_ONLY` below "
        "rather than to this sentence",
        frozenset({"adminspace-plugins-handlers"}),
    ),
    "wz-runtime-coop": (
        "the no_std runtime: reached through the facade's `runtime-coop`, so "
        "the facade row above is where a consumer-facing probe would sit",
        # R2572 — `switchboard` joins the row. It gates a crate-root `pub use`
        # of the §5.20 ingress port, the same shape `scouting-static` already
        # has here, and it arrived with the facade forward that made
        # `wz --features runtime-coop,switchboard` activate anything at all.
        # `reassembly-slots` gates the session's own reassembly arena
        # (`reassembly_rx::ReassemblyArena` and its re-exports,
        # `SessionPump::reassembly`). The re-exports in `pub mod reassembly_rx` name one item
        # each under the bare feature, the shape the submodule derivation probes; the rest sit
        # in an `impl` or behind an `all(..)` with `reassembly`.
        # Round 3279 -- `session-slot` joins: the per-session-slot SELECTOR for the
        # MCU final binary, gating `session_runtime::new_session_in_slot` and the
        # slot handle bindings in `pub mod`s (the shape the sites above have).
        # S9e -- `runtime` joins: the runtime proper (the executor, the task pool
        # and the session-drive modules) is present without the heap, so it sits
        # behind its own name and `alloc` adds the heap forms; the sites are `pub
        # mod`s and re-exports, the shape the sites above have.
        # `app-link` joins: the cooperative engine's links over a transport the program supplies
        # (`pub mod app_link`: the stream, datagram and group sockets and `AppLinks`), selected
        # by the pico ABI's `app-transport` through `wz-capi-coop`, which is where a consumer
        # reaches it; a site inside a `pub mod`, the shape `reassembly-slots`'s sites have.
        # `udp-listen` joins: the heap profile's `udp/` listener (`udp_link::UdpPort`,
        # `PortPeer`, `PortPeerError`, `PORT_PEER_BACKLOG` in `pub mod udp_link`), selected by
        # `wz-capi-coop`'s `listen`, which is where a consumer reaches it; sites inside a `pub mod`,
        # the shape `app-link`'s have.
        # `session-unicast-accept` joins: the pooled link storage a listening session's links share
        # (`link_storage::LinkRx`, `LinkTxStore`, `LinkStorage::claim`) and the faces' owed writes
        # (`Faces::write_owed_now`, `owing_waits`), selected by `wz-capi-coop`'s `listen`; sites
        # inside a `pub mod` or an `impl`, the shape `udp-listen`'s have.
        # `serial` joins: the locator of a link over a serial line (`Locator::Serial`,
        # `SerialLocator`, `SerialLine`, `SerialPath`, `SERIAL_PATH_LEN` in `pub mod session_drive`),
        # selected by the pico ABI's `transport-link-serial`; sites inside a `pub mod` or an `impl`,
        # the shape `udp-listen`'s have.
        # `ws` joins the same way: the locator of a WebSocket link (`Locator::Ws`, `WsLocator`,
        # `Locator::ws`, `Locator::as_ws` in `pub mod session_drive`), selected by the pico ABI's
        # `transport-link-ws`.
        # `unixpipe` joins: the locator of a link over a pair of named FIFOs (`Locator::Unixpipe`,
        # `UnixpipeLocator`, `UnixpipePath`, `UNIXPIPE_PATH_LEN` in `pub mod session_drive`), selected
        # by the pico ABI's `transport-link-unixpipe`; the shape `serial`'s have.
        # `unixsock-stream` joins: the locator of a link over a Unix-domain stream socket
        # (`Locator::UnixsockStream`, `UnixsockLocator`, `UnixsockPath`, `UNIXSOCK_PATH_LEN` in
        # `pub mod session_drive`), selected by the C ABI's `transport_unixsock-stream` through
        # `wz-runtime-posix`, and the link over a host's sockets (`pub mod unixsock_link`), the
        # shape `quic`'s sites have.
        # `vsock` joins the same way: the locator of a link over a vsock socket (`Locator::Vsock`,
        # `VsockLocator`, `VSOCK_SCHEME`, `LONGEST_VSOCK_LOCATOR_LEN` in `pub mod session_drive`),
        # selected by the C ABI's `transport_vsock` through `wz-runtime-posix`, and the link over
        # a host's sockets (`pub mod vsock_link`), the shape `unixsock-stream`'s sites have.
        # `quic` joins the same way: the locator of a QUIC link (`Locator::Quic`, `QuicLocator`,
        # `Locator::quic`, `Locator::as_quic`, `quic_ends_fit` and the two lengths in
        # `pub mod session_drive`), selected by the pico ABI's `transport-link-quic`, and the link
        # over a host's connections (`pub mod quic_link`: `QuicOpen`, `QuicLinks`, `QuicDial`,
        # `QuicListener`), the shape `raweth`'s site has.
        # `raweth` joins: the groups over raw Ethernet (`pub mod raweth_group`: `RawEthDevice`,
        # `RawEthOpen`, `RawEthGroup`, `RawethJoiner`), selected by the crate that joins
        # `reth/` groups on this engine; the shape `app-link`'s site has.
        # Six join with the session's faces and transport state held in the runtime (`faces`,
        # `transport::state`), each selected by `wz-capi-coop`'s feature of the same name, which
        # is where a consumer reaches it. `listen` gates `faces::Accepted`, the reassembly's
        # `SessionPeers` and the listening methods of `LinkSupervisor` and `TransportState`
        # (`listen`, `accept_at`, `next_accepted`); `resource-snapshot` gates
        # `faces::MessageCount` and the faces' `message_reading`: both have module-level sites
        # the derivation reads. `group` gates `transport::GroupHalves`, a module-level site of
        # `pub mod transport` the derivation probes, and the group methods of `TransportState`
        # (`open_group`, `add_group`, `groups_due_ms` and the rest), `query` and `queryable`
        # the faces a get or a reply is routed over (`next_up_face`, `next_group_to_ask`,
        # `write_answers`, `group_answer_sink`), and `shared-key-ids` the key-wire form of a
        # face (`TransportState::key_form_of`): methods of an `impl`, some behind an `any(..)`,
        # which the second clause reads off the sites. `held-sessions` gates `pub mod held_gates`
        # (the runtime's table of gates, `SessionKey`, `SessionRead`), `CoopRuntime::held` and the
        # held sessions of `pub mod owned_session` (`held_actions`, `owned_actions`, `OwnedPump`,
        # `HeldKey`): a crate-root module and items of a module, the shapes the sites above have.
        # Two join, each selected by `wz-capi-coop`'s feature of the same name. `link-settings`
        # gates the session over both stacks at once (`either_links::BothStacks`, `BothWaits`,
        # module-level sites of `pub mod either_links`) and the dial, the listener and the
        # settings of one link by its endpoint (`LinkSupervisor::begin_dial_on`, `listen_on`,
        # `TransportState::link_settings_of`), methods of an `impl`. `link-loss-count` gates,
        # beside `resource-snapshot` in an `any(..)`, `faces::MessageCount` and
        # `FaceAt::counted_by`, the count of the frames a link did not write.
        # `auth-usrpwd` joins: the user-password authentication of a session's links
        # (`pub mod auth`: `UsrPwdAuth`, and `TransportState::usrpwd`), selected by
        # `wz-capi-coop`'s feature of the same name, which is where a consumer reaches it; a
        # crate-root module, the shape `raweth`'s site has. `auth-pubkey` joins the same way: the
        # public-key authentication (`auth::PubKeyAuth`, `TransportState::pubkey`), the module
        # now gated on either method. `transport-multilink` joins the same way: the multilink
        # extension of a session's links (`pub mod peer_links`, `TransportState::peer_links`).
        # `growing-chains` joins: chains whose buffers grow to the session's bound
        # (`reassembly_rx::SESSION_CHAIN_CAP`, `HeapChains::try_growing`), selected by
        # `wz-capi-coop`'s `grow-with-peers`, the growth of everything a remote peer adds; sites
        # inside a `pub mod` or an `impl`, the shape `udp-listen`'s have.
        frozenset(
            {
                "alloc",
                "app-link",
                "auth-pubkey",
                "auth-usrpwd",
                "group",
                "growing-chains",
                "held-sessions",
                "link-loss-count",
                "link-settings",
                "listen",
                "query",
                "queryable",
                "raweth",
                "reassembly",
                "reassembly-slots",
                "resource-snapshot",
                "runtime",
                "scouting-static",
                "serial",
                "session-slot",
                "session-unicast",
                "session-unicast-accept",
                "shared-key-ids",
                "switchboard",
                "transport-multilink",
                "quic",
                "udp-listen",
                "unixpipe",
                "unixsock-stream",
                "vsock",
                "ws",
            }
        ),
    ),
    # The schema's readers, moved out of the application frame into a crate built for size. Its
    # one non-default feature that gates a public item, `proto-text`, gates the `.proto` text
    # reader's three crate-root modules (`proto_lex`, `proto_parse`, `proto_schema`), which a
    # consumer types at `wz-app-frame`'s paths, re-exported there behind that crate's own
    # `proto-text`, the probe the axis runs for it. Held to `AXIS_REACHABLE` below.
    "wz-app-schema": (
        "the schema readers of the application frame, built for size in a crate of their own: "
        "its consumers are `wz-app-frame`, whose `proto-text` re-exports the text reader at the "
        "paths it had there, and `wz-capture` (`docs`). Held to `AXIS_REACHABLE` below rather "
        "than to this sentence",
        frozenset({"proto-text"}),
    ),
    "wz-runtime-core": (
        "the trait skeleton; its one non-default feature gates the alloc-only "
        "half of that skeleton",
        frozenset({"alloc"}),
    ),
    "wz-link-cause": (
        "why a link went, read by the engines: its one non-default feature gates the reading of "
        "a `std::io::Error` (`LinkCause::of_io_error`), a method a runtime with `std` reads its "
        "sockets' failures through; a program meets the kinds through the C ABI's "
        "`zext_link_cause_t`, never by this path. Held to `AXIS_REACHABLE` below rather than to "
        "this sentence",
        frozenset({"std"}),
    ),
    "wz-router-core": (
        "the router's tables, lifted out of the tokio engine: `routing-peer` gates every table "
        "module at the crate root, which a consumer meets at the paths they had in "
        "`wz-runtime-tokio`, re-exported there behind that crate's own `routing-peer`, and "
        "`gossip` the crate-root `pub mod gossip`, the sans-I/O gossip core and policy the tokio "
        "engine's `gossip_plane` re-exports behind its `routing-gossip`. `interceptors` gates "
        "the crate-root `pub mod interceptor` and `interceptor-rules` the crate-root `pub mod "
        "interceptor_rules`, which the tokio engine's `interceptor` and the open plan's "
        "`interceptor_rules` re-export; the five `access-*` features each gate their enforcer and "
        "rule modules inside those two, as the tokio engine's features of the same names forward "
        "here. `routing-regions` gates the crate-root `pub mod routing_region`, the regions and "
        "hats every routing node builds, which the tokio engine re-exports behind its "
        "`routing-accept`, and `route-instruments` the route memo's instruments inside "
        "`route_cache`, which the tokio engine's tests turn on. `transport-shm` gates the "
        "crate-root `pub mod shm_relay`, the router's relay of shared-memory chunks, which the "
        "tokio engine re-exports behind its `transport-shm`, and `session-extauth` the "
        "`SessionAuth` inside `session_auth`, which the tokio engine's accept loop re-exports "
        "behind its `session-extauth`. `transport-stats` gates the form of "
        "`linkstate_routes::charge_interceptor_drop` that also counts the drop on the face's "
        "statistics, at the path its twin without the feature has, which the tokio engine "
        "re-exports behind its `transport-stats`. `router` gates the crate-root `pub mod "
        "router_forward`, the router itself, which the tokio engine re-exports at the path it had "
        "there behind its `routing-router-hat`, and the engine's features of the same names "
        "forward the rest of that module's gated items here. `std` gates the crate-root `pub mod "
        "host_router` behind `all(std, routing-peer)`, the host's locks, wake and dial queue as a "
        "router's engine, which a host engine (the cooperative one's `router`) runs the router "
        "over. Held to `AXIS_REACHABLE` below rather than to this sentence",
        frozenset(
            {
                "routing-peer",
                "routing-regions",
                "route-instruments",
                "gossip",
                "interceptors",
                "interceptor-rules",
                "access-acl",
                "access-acl-multicast",
                "access-downsampling",
                "access-qos-overwrite",
                "access-quota",
                "session-extauth",
                "transport-shm",
                "transport-stats",
                "router",
                "std",
                "adminspace-core",
                "adminspace-introspection-handlers",
                "adminspace-router-linkstate",
                "pubsub-delete",
                "pubsub-ts-stack",
                "resource-snapshot",
                "router-connect-reconcile",
                "router-multicast-faces",
                "routing-accept",
                "routing-interceptor-hotreload",
                "routing-namespace",
                "routing-token-tables",
                "transport-fragmentation",
            }
        ),
    ),
    # `wz-runtime-tokio` used to sit here, carrying all 62 of its
    # public-gating features. R2194 put it ON the axis, so its features are
    # decided in `feature_gate_diagnostic`'s own tables now -- 44 probed from
    # the crate root, 18 deferred with a reason. Listing it in both places
    # would be the second copy of one fact that this file exists to refuse
    # elsewhere, and the check below fails if a package on the axis reappears
    # here.
    "wz-runtime-tokio-test-support": (
        "a test-support crate: `publish = false`, and the one workspace "
        "library consuming it outside a `dev-dependency` (`wz-e2e-harness`) "
        "is itself consumed only by packages with no library target, so no "
        "library a Rust consumer could name reaches its gated paths. NOT "
        "\"same reason as the other one\", which is what this row used to say "
        "and which the graph refuted. Held to `TEST_ONLY_REACH` below",
        frozenset({"tls-fixtures", "multicast"}),
    ),
    # `wz-session-core` used to sit here with all 65 of its public-gating
    # features -- 65 of the 90 pairs no axis had taken, the longest row this
    # table ever held. R2207 put it ON the axis, so its features are decided in
    # `feature_gate_diagnostic`'s own tables now; listing it in both places
    # would be the second copy of one fact this file refuses elsewhere, and the
    # check below fails if a package on the axis reappears here.
    #
    # ⛔ ITS REASON WAS REFUTED, not outgrown, and that is worth the sentence.
    # It read "probing here and at the runtime would ask the same question
    # twice". MEASURED when the axis came to take it: of the 65, only 23 are
    # probed at `wz-runtime-tokio` at all and 31 exist there under no name. And
    # even where the NAME is shared the two are not one question -- rustc
    # attaches its "gated behind the `x` feature" note to the ITEM it configured
    # out, so a probe spelling `wz_runtime_tokio::…` says nothing whatever about
    # a consumer who types `wz_session_core::…`. A reason that sounds structural
    # can still be a guess, and this table is where such a guess goes to live
    # for months.
    # R2829 — no longer "one feature": R2828 added `adminspace-write` (the
    # node's config-write host, `admin_host`) and R2829 `adminspace-core` (its
    # admin GET answerer, `admin_status`), each gating a `pub mod`. The row
    # stays off the axis for the reason the rest of the sentence gave, restated
    # so it is still true: the crate's consumers are MCU firmware images and
    # deploy probes that compile it with a fixed feature set, not a library a
    # Rust caller adds and then reaches into.
    # R2973 — three features join the row: `codec-response`,
    # `codec-response-final` and `liveliness-token` gate `pub struct
    # MulticastReplyQueue` in `multicast_drive.rs` through one `any(..)` that
    # rustfmt wraps onto four lines, which the scan could not read before it
    # read whole attributes. The facade weak-forwards all three
    # (`wz-session-lwip?/codec-response` and its two siblings), so they are
    # reached through it exactly as the first three are.
    # Round 3277 / 3279 -- `static-link-storage` (S7) and `session-slot` (S5) join.
    # They are SELECTORS an MCU final binary turns on, never a library's
    # dependency line, and the facade deliberately does not forward them (a
    # forward would let workspace feature unification take the heap constructors
    # away from the AP host tests). The predicate this row is held to measures the
    # WORKSPACE edges into the crate, which is the facade's alone; the firmware
    # images that name these two are deploy crates outside this workspace, and the
    # predicate does not speak for them.
    # Round 3286 -- `session-unicast-accept` joins. It gates the listener and the
    # session host of the `session-slot` profile (`pub mod listener`,
    # `pub mod session_host`): a choice an MCU final binary makes next to the two
    # selectors above, which the facade does not forward, for the same reason; the
    # sentence above about what the predicate does and does not speak for holds for
    # it as it does for those. `reassembly` gates no public item of the crate since
    # its sessions run on the engine's links alone.
    "wz-session-lwip": (
        "the lwip session glue; its consumers are MCU firmware images and "
        "deploy probes built with a fixed feature set",
        frozenset(
            {
                "adminspace-core",
                # Round 3301 -- `adminspace-fixed` joins, for the same reason as
                # `adminspace-core` beside it: the admin node's slot-profile form is
                # chosen by an MCU final binary, and the facade weak-forwards it.
                "adminspace-fixed",
                "adminspace-write",
                "codec-response",
                "codec-response-final",
                "liveliness-token",
                "session-slot",
                "session-unicast-accept",
                "static-link-storage",
                # `tcp` joins, for the same reason as `static-link-storage`: the cooperative
                # engine's TCP stream (`pub mod stream`) is chosen by an MCU final binary, and
                # the facade forwards it no more than it does the storage selector.
                "tcp",
                "transport-multicast",
            }
        ),
    ),
    # R3080 — the MCU session shell, split out of `wz-session-lwip` so a board
    # on another network stack does not carry lwIP. It brings its features with
    # it: `adminspace-write` and `adminspace-core` gate the node's `pub mod`s
    # exactly as they gated them in the lwIP crate (which now forwards both),
    # and `test-support` exposes the in-memory network for a sibling crate's
    # tests. Its consumers are that crate and MCU firmware images built with a
    # fixed feature set, not a library a Rust caller adds a feature to and then
    # reaches into. Held to `AXIS_REACHABLE` below, not to prose: the axis has
    # not been extended to this package, which is a decision about
    # `feature_gate_diagnostic` and not a sentence about this crate.
    "wz-session-mcu": (
        "the MCU session shell; its consumers are the lwip session crate and "
        "MCU firmware images built with a fixed feature set",
        # Round 3279 -- `session-slot` joins: the selector that takes `dial`,
        # `admin_node` and `memory` out of the shell and lets a slot handle stand in
        # for the `Rc` one (`app_layer::dispatch_to` takes either).
        frozenset(
            {
                # D17 -- `sealed-commands` gates `admin_fixed::FixedSeal` and
                # `admin_fixed::distinct_commanders`, the fixed node's verifier of a sealed
                # lifecycle command and its size, chosen by the declared node's `verbs`.
                "sealed-commands",
                "adminspace-core",
                # Round 3301 -- `adminspace-fixed` joins (see the lwip row above).
                "adminspace-fixed",
                "adminspace-write",
                # Round 3338 -- the group drive loop moves here from
                # `wz-session-lwip` (`pub mod group_drive`, behind
                # `transport-multicast`), and brings the three reply features that
                # gate its reply queue. They are the features the lwip row above
                # names for the same items, chosen by an MCU final binary through
                # the lwip crate's forwards.
                "codec-response",
                "codec-response-final",
                # The client node: `dial` gates the dialler and the connection manager,
                # `client-core` adds the wire halves of a queryable and a subscriber on
                # either memory profile, and `client-node` the heap node. (`client-slot`
                # is a forward of `session-slot` and `client-core` and gates nothing.)
                "client-core",
                "client-node",
                "dial",
                "liveliness-token",
                # A node that ASKS: `SlotDispatch::get`, its request and its error, in
                # `app_layer` behind `all(session-slot, query-get)`, and the sweep of
                # expired queries in the dispatch. Selected by an image (`host-slot-node
                # --features get`), never added to by a library caller.
                "query-get",
                # The client node as a member of a multicast group (`slot_group`, behind
                # `all(session-slot, client-core, transport-multicast, codec-push)`): the group
                # plane's Put offer needs `codec-push` as the group drive's own does, and
                # `group` (the feature an image selects) is a forward of the three and gates
                # nothing. Selected by an image (`host-slot-node --features multicast`).
                "codec-push",
                # The fixed node's close, reset and status (`NodeDesk`, `StoreNode`,
                # `LifecyclePermits` and `ConnectManager::reset_node` in `connect_manager`,
                # and the flags, mirror and record of generations behind them in its store).
                # Items of one module behind a feature, not a crate-root `pub mod`, selected
                # by an image or a host node that binds the verbs (`host-slot-node
                # --features control`), never added to by a library caller.
                "lifecycle-verbs",
                # The verbs that machinery serves, each a capability of the build: `reset` gates
                # `NodeDesk::take_generation` and `ConnectManager::reset_node` (and the record of
                # generations), `status` gates `NodeDesk::read_machines` and the test seam,
                # selected by an image that binds the verb and never added to by a library
                # caller. `close` gates no item, only the bodies of `NodeDesk` and the manager's
                # tick through `cfg!`, so the census has nothing of it to grade.
                "lifecycle-reset",
                "lifecycle-status",
                # The verbs a client of the slot profile binds in band (`InBandVerbs::name`, `answer`,
                # `VERB_REPLY_BYTES`, `slot_client::Answer::Verbs`, `slot_node::Entities::verbs`):
                # items of modules behind a feature, selected by an image whose declaration
                # names a commander (`host-slot-node --features verbs`), never added to by a
                # library caller.
                "client-verbs",
                "session-slot",
                "test-support",
                "transport-multicast",
                # The counters a group session counts what it sends and receives into
                # (`GroupTxCore::stats`, `MulticastPump::stats`): methods of
                # the group drive's types, selected by the cooperative C engine's
                # `transport-stats`, which no MCU image selects.
                "transport-stats",
                # The group's batch window (`GroupTxCore::batch_start`, `batch_flush`,
                # `batch_stop`): methods of the group drive's transmit state, selected by
                # the cooperative C engine, whose every build compiles the window.
                "transport-batching",
            }
        ),
    ),
    # Fixed-memory step S9c -- the acceptor e2e crate's one feature that gates a public
    # item: `fixed-memory` takes the heap form out and puts `pub mod fixed`
    # (`run_acceptor_e2e_fixed`, `AcceptorStatics`) in its place. Its consumers are
    # the QEMU image of `deploy/mcu-session-acceptor` (a crate outside this
    # workspace, built with a fixed feature set) and its own host test, which is a
    # test target of the crate itself. Held to `AXIS_REACHABLE` below.
    "wz-mcu-session-acceptor": (
        "the MCU acceptor e2e library; its consumers are the QEMU image and its own "
        "host test, built with a fixed feature set",
        frozenset({"fixed-memory"}),
    ),
    # The multicast e2e crate has the same shape and the same one feature: `fixed-memory`
    # gates `mod fixed` (`run_multicast_e2e_fixed`, `MulticastE2eStatics`). Its
    # consumers are the multicast QEMU image and its own host test.
    "wz-mcu-multicast-e2e": (
        "the MCU multicast e2e library; its consumers are the QEMU image and its own "
        "host test, built with a fixed feature set",
        frozenset({"fixed-memory"}),
    ),
    # Fixed-memory step S9c -- the Zephyr runtime profile's one feature that gates a
    # public item: `session-slot` takes `pub mod links` (`ZephyrLinks`, the heap
    # `SessionLinks` seam over Zephyr's sockets) out, because the slot profile has no
    # such seam. Its consumers are the facade (`platform-zephyr`, which forwards no
    # selector) and the Zephyr firmware images, which are crates outside this workspace
    # built with a fixed feature set. Held to `AXIS_REACHABLE` below.
    # S9e -- the heap profile (`alloc`: `ZephyrAllocator`, and `pub mod net` and `links`,
    # the Zephyr socket stack) is this crate's DEFAULT feature, so it is in the census's
    # denominator no more than any default is; the facade's `platform-zephyr` names it and
    # the no-heap form (`platform-zephyr-fixed`) leaves it off.
    "wz-runtime-zephyr": (
        "the Zephyr cooperative runtime profile; its consumers are the facade and "
        "Zephyr firmware images built with a fixed feature set",
        frozenset({"session-slot"}),
    ),
    # The host cooperative single-thread profile with no allocator: the Zephyr profile's
    # shape over a POSIX libc. `session-slot` builds `net::PosixStack` and
    # `net::PosixUdpDriver`, the stack the slot profile's session host is given; its one
    # consumer is `deploy/host-slot-node`, a crate outside this workspace built with a fixed
    # feature set (`--no-default-features --features session-slot`), so no probe of this
    # workspace can name the gated items. `host-multicast` builds the host's multicast
    # sockets (`interfaces`, `multicast`, `scouting`) the cooperative engine scouts and joins
    # groups on, a heap-profile surface of the host library and no diagnostic surface. The
    # default (`alloc`) only lets the crate compile beside the crates that need the heap form
    # of the cooperative runtime in a workspace-wide build.
    "wz-runtime-posix": (
        "the host cooperative runtime profile with no allocator; the consumer of "
        "`session-slot` is `deploy/host-slot-node`, a crate outside this workspace built with "
        "a fixed feature set; `host-multicast` gates the host's interface table, a group's "
        "sockets and a scouting window's sockets (`interfaces`, `multicast`, `scouting`), which "
        "the cooperative engine's `scout` and `group-host` open and this crate's own tests run; "
        "`serial` gates the host's ttys as serial lines (`serial`), which the cooperative engine's "
        "serial links open and this crate's own tests run; `unixpipe` gates the host's named FIFOs "
        "(`unixpipe`), which the cooperative engine's unixpipe links open and this crate's own "
        "tests run; `unixsock-stream` gates the host's Unix-domain stream sockets (`unixsock`), "
        "which the cooperative engine's unixsock-stream links open and this crate's own tests "
        "run; `vsock` gates the host's vsock sockets (`vsock`), which the cooperative engine's "
        "vsock links open on Linux and this crate's own tests run; `raweth` gates the host's raw packet sockets (`raweth`), which the "
        "cooperative engine's `reth/` groups open and this crate's own tests run; `ws` gates "
        "the opener of the cooperative engine's WebSocket links over the host's TCP (`ws`), "
        "which this crate's own tests run; `scout-group-socket` gates the socket a scouting "
        "window reads the scouting group by (`multicast::bind_scout_group`, "
        "`scouting::ScoutMembers::listening_on_group`), a capability the zenoh-pico preset "
        "leaves off, which the cooperative engine's `scout` opens and this crate's own tests run",
        frozenset(
            {
                "host-multicast",
                "raweth",
                "scout-group-socket",
                "serial",
                "session-slot",
                "unixpipe",
                "unixsock-stream",
                "vsock",
                "ws",
            }
        ),
    ),
    "wz-tls-record": (
        "`publish = false`, and the only workspace edge that turns `fixtures` "
        "on is a `dev-dependency`; no feature definition anywhere in this "
        "workspace enables it either, so the only sites that can name its "
        "gated paths are test targets. The CRATE is not test-only -- "
        "`wz-analyze` takes it as a normal dependency -- which is why this is "
        "held to `TEST_ONLY_FEATURE` below and not to `TEST_ONLY_REACH`",
        frozenset({"fixtures"}),
    ),
}

# R2260 (open-debt item 593's residue) — the packages whose `OFF_AXIS` reason is
# the claim "this crate's public contract is a C ABI symbol set, not a Rust
# path", MEASURED instead of asserted.
#
# ## Why this exists, and what refuted the sentence it replaces
#
# `OFF_AXIS` reasons are PROSE, which is the shape this file already warns
# about one table up: "a reason nobody measures is an escape hatch from the very
# derivation it sits beside". `wz-capi-c`'s reason was "one feature, and it
# selects between two ABI spellings rather than adding or removing a Rust path a
# consumer names", and BOTH halves were false when re-measured:
#
#   * "one feature" — R2259 made it two, which is how this row was found at all.
#   * "rather than adding or removing a Rust path" — the row's own feature gates
#     FIVE `pub mod` declarations (`advanced`, `cancellation`, `events`,
#     `source_info`, `zenoh_ext`). A gated `pub mod` is exactly a Rust path
#     appearing and disappearing.
#
# The row is still RIGHT to be off the axis; the reason for it was wrong. So the
# reason becomes a predicate, and the predicate is the narrow true one: what the
# crate exposes under these features is the C ABI, so a Rust consumer has no
# non-`extern` function to reach for and the missing-feature diagnostic R2115
# probes for has no subject here.
#
# ## The predicate
#
# For every `(package, feature)` in this table's `OFF_AXIS` row, every
# public-item site it gates must be one of:
#
#   * an `fn` carrying `#[no_mangle]` — a C entry point;
#   * a `pub mod` whose every STRICTLY-`pub` `fn` carries `#[no_mangle]` — an
#     ABI module, checked by opening the module's own file;
#   * a `const` / `struct` / `enum` / `type` / `union` — what a C header
#     declares, and not something a Rust caller can call;
#   * a macro call in item position whose `macro_rules!` definition, found in
#     the calling file or else once in its crate's `src/`, expands to no
#     strictly-`pub` fn without `#[no_mangle]` and no `pub use`, every macro
#     it calls in item position held to the same rule — read by opening the
#     definition, as a `pub mod` is read by opening its file. A family of C
#     doors stamped out by one macro is the shape this admits.
#
# A `use` is a FINDING even though there is none today: a gated re-export IS a
# Rust path, and the whole point of writing this down is that the population
# must not be able to grow in silence. So is any item shape this does not know —
# unclassified is RED, never a pass.
#
# ## What this deliberately does NOT claim
#
# That the OTHER `OFF_AXIS` rows are measured. Some are not; their reasons are
# still prose, and that residue is filed (open-debt item 606) rather than
# hidden. ⛔ R2266 struck the number that used to stand in this sentence: it
# said "the other seven" while the table held ten rows and nine of them were
# prose. A residue named by a hand-typed count is a count nobody re-derives, so
# `PROSE_ONLY` below carries the residue as a SET and `check` refuses a row
# that is in neither the predicates nor that set.
ABI_CONTRACT: dict[str, str] = {
    "wz-capi-c": (
        "the zenoh-c drop-in cdylib; its symbol set is graded against "
        "upstream's own libzenohc.so by "
        "`crates/wz-integration-tests/tests/zenoh_c_abi_symbol_census.rs`, "
        "which holds a ceiling for each of the four ABI arms and is RUN on the "
        "arms a lane provisions an oracle for -- how many that is is derived "
        "per push by `scripts/lib/zenoh_c_census_arm_reach.py`, not asserted "
        "here (R2282 found this sentence claiming all four while one was run)"
    ),
    "wz-capi-pico": (
        "the zenoh-pico drop-in cdylib; its symbol set is graded against "
        "upstream's own libzenohpico.so by "
        "`crates/wz-integration-tests/tests/pico_abi_symbol_census.rs`, which "
        "names each symbol wz defines only behind a switch the oracle build "
        "keeps off (the admin-space pair among them) rather than counting it"
    ),
}

#: A strictly-`pub` `fn`, at any depth — the shape that would be a Rust caller's
#: entry point if it were not an `extern "C"` one. `pub(crate)` is deliberately
#: NOT matched: it is unreachable from outside the crate, the same line
#: `classify` draws with `restricted-item`.
ABI_PUB_FN = re.compile(r"^\s*pub\s+(?:unsafe\s+|const\s+|async\s+)*(?:extern\s+\"[^\"]*\"\s+)?fn\b")

#: `pub mod name;` — a gated Rust path whose contents decide whether it is one.
ABI_PUB_MOD = re.compile(r"^\s*pub\s+mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")

#: The item keywords a C header declares and a Rust caller cannot call.
ABI_DECLARATION = re.compile(r"^\s*pub\s+(?:const|static|struct|enum|type|union)\b")

#: A gated re-export. Not present today; a FINDING if it ever is.
ABI_USE = re.compile(r"^\s*pub\s+use\b")

#: A macro call in item position, `name! {`, `name!(` or a path to it
#: (`crate::m::name!(`, `$crate::m::name!(`): group 1 is the macro's name.
ABI_MACRO_CALL = re.compile(
    r"^\s*(?:\$?[A-Za-z_][A-Za-z0-9_]*::)*([A-Za-z_][A-Za-z0-9_]*)!\s*[({\[]"
)


# R2266 (open-debt item 606) — the packages whose `OFF_AXIS` reason is the claim
# "this crate's consumers are this workspace's own test targets", MEASURED
# instead of asserted.
#
# ## What refuted the sentence this replaces
#
# `wz-runtime-tokio-test-support` read "a test-support crate; same reason as the
# other one", and the other one reads "its consumers are this workspace's own
# test targets, which the lanes already compile under every combination". The
# first half is FALSE and the graph says so: `wz-e2e-harness` consumes it as a
# NORMAL dependency, from a `lib` target, and its own manifest argues the case
# in a comment nobody could reach from here. A `lib` is not a test target; it is
# exactly the shape whose public paths a Rust consumer names.
#
# The row is still RIGHT to be off the axis, and the reason for it was wrong --
# the same shape R2260 found one row over. So the reason becomes a predicate,
# and the predicate is the narrow true one below.
#
# ## The predicate
#
# For each package here, BOTH of these must hold:
#
#   * `publish = false` in its own manifest. `cargo` refuses to publish a crate
#     that carries an unpublishable path dependency, so this closes the whole
#     library closure below it against a registry consumer, not just this
#     crate. It is the "outside the workspace" half, and it is a fact in the
#     metadata rather than a habit.
#   * every workspace package that consumes it through a NON-dev edge is a
#     library, and walking those edges upward terminates only at packages with
#     no library target at all -- a `bin` or a test-only crate, which nothing
#     can name a path through. That transitive set of libraries is PINNED here
#     as a SET, and it is checked in BOTH directions: a library that starts
#     consuming one of these reds because the set grew, and a name left behind
#     after its edge is deleted reds because the set shrank.
#
# A `build`-dependency edge is a FINDING: a build script is not a test target,
# and its code names paths like any other consumer. There is none today, which
# is the point -- the population must not be able to grow in silence.
#
# An empty population is a FINDING too, per package and overall: a crate no
# workspace edge reaches at all is one this row excuses without measuring, and
# "nobody consumes it" is the shape that makes every check below vacuous.
#
# ## What this does NOT claim
#
# The second half of the old sentence, "which the lanes already compile under
# every combination". That is a claim about lane coverage, it is `OFF_AXIS`'s
# weakest link, and NOTHING here measures it. It is deliberately dropped from
# both reasons rather than carried unmeasured -- feature COMBINATIONS have no
# instrument in this workspace at all (open-debt item 374), so a reason that
# leaned on them was leaning on nothing.
#
#: package -> the transitive set of workspace LIBRARIES that consume it through
#: non-dev edges. Empty means no library consumes it at all.
TEST_ONLY_REACH: dict[str, frozenset[str]] = {
    "wz-codecs-test-support": frozenset(),
    # `wz-integration-tests` (a `publish = false` library) became a consumer
    # through a normal edge when `PortReservation` began drawing its numbers
    # from `bind_unautoselected`, so that the child reservations and `free_port`
    # share one picker; `wz-host-interop-tests` reaches it through that library.
    # Both are test-only crates and the predicate above holds them.
    "wz-runtime-tokio-test-support": frozenset(
        {"wz-e2e-harness", "wz-integration-tests", "wz-host-interop-tests"}
    ),
}


# R2266 (open-debt item 606) — the FEATURE-level form of the same claim, for a
# crate that is NOT test-only but whose gated feature is.
#
# `wz-tls-record` read "one feature, and it gates test fixtures". The crate is
# ordinary -- `wz-analyze` consumes it as a normal dependency and `wz-replay`
# reaches it transitively -- so `TEST_ONLY_REACH` above cannot hold it: its
# library closure is real. What IS test-only is the FEATURE, and that is a
# different predicate rather than a looser one:
#
#   * `publish = false`, as above and for the same reason;
#   * every workspace edge that turns the named feature ON is a
#     `dev-dependency`, and at least one does -- a feature nothing enables is a
#     population of zero, which reports green by construction;
#   * NO feature definition anywhere in the workspace enables it, in this
#     package or another. That is the escape route: `wz-session-lwip`'s
#     `buffer-pool-session-rx-slim` enables `wz-link-lwip`'s feature of the
#     same name, so this shape is real in this tree and an edges-only check
#     would miss it;
#   * the `OFF_AXIS` row is covered ENTIRELY. A predicate holding part of a row
#     leaves the rest excused by prose while the row reads as measured, which
#     is worse than prose that admits what it is.
#: package -> the features of its `OFF_AXIS` row that are test-only
TEST_ONLY_FEATURE: dict[str, frozenset[str]] = {
    "wz-tls-record": frozenset({"fixtures"}),
}

# R2294b (open-debt item 606) — the PLATFORM form, and the third kind of claim
# these rows make.
#
# `wz-packet-socket` reads "one feature, gating a Linux-only capture path". The
# two halves are separately checkable and the row is only excused when BOTH
# hold, so this predicate reads them separately:
#
#   * every public item the named feature gates is ALSO gated on a `target_os`
#     cfg, in the same `cfg(all(..))` as the feature. That is what makes the
#     probe the axis would run a probe of the PLATFORM rather than of the
#     feature: on any other target the item is absent whatever the feature
#     says, and on the named one the feature is the only remaining variable —
#     which is a claim about a build the axis does not have;
#   * the row is covered ENTIRELY, for the reason `TEST_ONLY_FEATURE` gives.
#     A predicate that held one of two features would leave the other excused
#     by prose while the banner counted the row as measured.
#
# ⚠ What it deliberately does NOT check is that the platform named is Linux.
# The reason string says Linux and the source says `target_os = "linux"`, but
# holding the check to that literal would make it a spelling test: a row that
# moved to `target_os = "macos"` would still be off-axis for the same reason,
# and the sentence this predicate answers is "is the item's presence decided by
# the platform", not "which platform". The cfg's own text is reported in the
# finding so a reader can see which one it is.
#: package -> the features of its `OFF_AXIS` row whose public items are
#: platform-gated
PLATFORM_GATED: dict[str, frozenset[str]] = {
    "wz-packet-socket": frozenset({"tap"}),
}

#: the one facade in this workspace. Named rather than derived because "which
#: crate re-exports the others" is a fact about this repository's shape, not
#: about any file's contents -- but `FACADE_ONLY` refuses to lean on it unless
#: it has an `OFF_AXIS` row of its own, so the name cannot silently point at
#: nothing.
FACADE = "wz"

# R2296 (open-debt item 606) — the REACH form, and the fourth kind of claim.
#
# Three rows read as claims about who consumes the crate: `wz-link-lwip` and
# `wz-session-lwip` said "consumers are the deploy probes", `wz-runtime-coop`
# said "reached through the facade". MEASURED against the dependency graph, ALL
# THREE ARE FALSE as written -- the refutations are recorded in item 606 -- and
# only one of the three has a true claim of this shape underneath it:
#
#   * every workspace edge into the package comes from the FACADE. Not "mostly",
#     and not "the others are deploy probes": one consumer, so the path a Rust
#     caller names into this crate is the facade's re-export of it;
#   * the facade has an `OFF_AXIS` row of its own -- otherwise this excuse
#     forwards to a row that does not exist and excuses nothing;
#   * that row names a feature whose definition pulls the package in
#     (`dep:<pkg>`), so the forwarding is the row's OWN subject rather than a
#     coincidence of names;
#   * at least one edge exists. A package nothing consumes satisfies "every
#     consumer is the facade" vacuously, which is the zero-population trap this
#     file refuses everywhere else.
#
# ⚠ It does NOT assert that probing the facade row would be equivalent. The
# facade's own row is `OFF_AXIS` too, so the probe does not exist there either;
# what this predicate says is narrower and true — the consumer-facing surface
# is the facade's, so THAT row is where the question belongs.
#: package -> the features of its `OFF_AXIS` row reached only through the facade
FACADE_ONLY: dict[str, frozenset[str]] = {
    # R2680 — `wz-rest` gained its first feature to gate a public item
    # (`RestAdmin::plugin_record` / `status_leaves`, behind
    # `adminspace-plugins-handlers`), which is what put it in this file's
    # population at all. MEASURED against `cargo metadata`, not asserted: the
    # workspace holds exactly ONE edge into the crate, `wz` -> `wz-rest`
    # (normal, optional), and `wz`'s own `OFF_AXIS` row names
    # `rest-http-bridge`, whose definition opens with `dep:wz-rest`. The facade
    # re-exports the whole crate (`pub use wz_rest as rest;`), so the path a
    # caller names is `wz::rest::..` and the consumer-facing surface is the
    # facade's.
    "wz-rest": frozenset({"adminspace-plugins-handlers"}),
    # R2829 — the two admin features join, and the row is whole again: the
    # facade's `adminspace-core` / `adminspace-write` now weak-forward to this
    # crate, so they are reached through the facade exactly as
    # `transport-multicast` is. Without that forward a predicate covering part
    # of the row would have left the rest excused by prose.
    "wz-session-lwip": frozenset(
        {
            "adminspace-core",
            "adminspace-fixed",
            "adminspace-write",
            "codec-response",
            "codec-response-final",
            "liveliness-token",
            "session-slot",
            "session-unicast-accept",
            "static-link-storage",
            "tcp",
            "transport-multicast",
        }
    ),
}

# Fixed-memory step S9c -- the one kind of second consumer `FACADE_ONLY` can excuse.
#
# The excuse says "the facade is the only package whose paths reach this crate". A
# second package that names the crate breaks it only if it REACHES a path through the
# crate. `wz-mcu-session-acceptor` names `wz-session-lwip` (and `wz-link-lwip`) to turn
# the selectors `session-slot` and `static-link-storage` on, so that they land on the
# SAME instance the facade pulls: the facade deliberately forwards neither (a forward
# would let workspace feature unification take the heap constructors away from the AP
# host tests), and the final binary chooses them. Every type it uses it names through
# the facade, `wz::session_lwip::..`.
#
# That is a claim about the consumer's SOURCE, so it is read from the source: an edge
# listed here holds only while no non-comment line of the consumer's `src`, `tests`
# and `build.rs` names the crate's Rust path. The day one does, the consumer reaches a
# path directly, the facade's row stops speaking for it, and this arm says so.
#: package -> the consumers whose edge into it only turns features on
SELECTOR_ONLY_EDGE: dict[str, frozenset[str]] = {
    "wz-session-lwip": frozenset({"wz-mcu-session-acceptor", "wz-mcu-multicast-e2e"}),
}


def code_naming_crate(consumer: str, pkg: str, root: pathlib.Path | None = None) -> list[str]:
    """The files of `consumer` whose non-comment lines name `pkg`'s Rust path."""
    base = (root if root is not None else ROOT) / "crates"
    crate = axis_reachable_crate(pkg) or pkg.replace("-", "_")
    name = re.compile(rf"\b{re.escape(crate)}\b")
    hits: list[str] = []
    files = [base / consumer / "build.rs"]
    for sub in ("src", "tests", "benches", "examples"):
        files.extend(sorted((base / consumer / sub).rglob("*.rs")))
    for f in files:
        if not f.is_file():
            continue
        for line in f.read_text(encoding="utf-8").splitlines():
            if not line.lstrip().startswith("//") and name.search(line):
                hits.append(str(f.relative_to(base.parent)))
                break
    return hits

# R2297 (open-debt item 606) — the AXIS-REACH form, and the fifth kind of claim.
#
# `wz-runtime-coop`'s reason said "reached through the facade's `runtime-coop`,
# so the facade row above is where a consumer-facing probe would sit". R2296
# refuted the first half against the graph: `wz-runtime-freertos`,
# `wz-runtime-zephyr` and `wz-session-lwip` all consume it on NORMAL edges, and
# two of them turn on `alloc` — a feature IN THE ROW. This round measured the
# second half and it is false too: `wz`'s forwarding features gate no public
# item in `wz` at all, so no probe sits at the facade either.
#
# What IS true is about the axis rather than about the crate, and it took three
# measurements to find:
#
#   * the crate builds standalone on the host at the row's own feature set, so
#     "it needs a target the lanes do not have" is not the reason;
#   * its gated sites are ordinary `pub mod` / `pub use` / `pub fn`, so
#     "nothing here is nameable" is not the reason either;
#   * `feature_gate_diagnostic.AXIS` is THREE packages. Everything else is off
#     the axis because the axis has not been extended, not because the package
#     resists it — and for this one the extension would cost nothing, because
#     the DERIVATION already produces a probe for every feature in the row.
#
# So the predicate asserts exactly that, and it is a ratchet in the useful
# direction: the row is excused only while the axis could take it for free. A
# feature added tomorrow that the derivation cannot reach makes this row RED,
# which is the moment the excuse stops being true.
#
# ⚠ It does NOT say the row should stay off the axis. It says the reason is a
# fact about `AXIS`'s reach, so the work it names is "extend the axis", which is
# a decision about `feature_gate_diagnostic` and not a sentence about this
# crate.
#: package -> the features of its `OFF_AXIS` row the axis could probe today
AXIS_REACHABLE: dict[str, frozenset[str]] = {
    # R2572 — `switchboard` is reachable by the derivation, not excused from it:
    # it gates `pub use wz_session_core::switchboard::EventInjector;` at the
    # crate root, which is the simple crate-root shape this axis names. It goes
    # in the same commit as the OFF_AXIS row above, so the row never states a
    # reach the axis does not have.
    # `app-link` joins with its OFF_AXIS row: its one site, `pub mod app_link`, is at the crate
    # root behind `all(app-link, alloc, not(session-slot))`, a compound the crate-root derivation
    # cannot name, which is the second clause's subject.
    # `udp-listen` joins with its OFF_AXIS row: its sites (`UdpPort`, `PortPeer`, `PortPeerError`,
    # `PORT_PEER_BACKLOG`) sit inside `pub mod udp_link` behind `all(udp-listen,
    # not(session-slot))`, compound and nested, which the second clause reads off the sites.
    # `serial` joins with its OFF_AXIS row: its sites sit inside `pub mod session_drive`, nested,
    # which the second clause reads off the sites. `ws`, `unixpipe`, `unixsock-stream`, `vsock` and
    # `quic` join the same way;
    # `quic`'s `pub mod quic_link` sits at the crate root behind `all(quic, not(session-slot))`,
    # the compound `raweth`'s site has.
    # `raweth` joins with its OFF_AXIS row: its one site, `pub mod raweth_group`, is at the crate
    # root behind `all(raweth, not(session-slot))`, the compound `app-link`'s site has.
    # `listen` and `resource-snapshot` join with their OFF_AXIS row: each has module-level sites
    # in `pub mod faces` (`Accepted`, `MessageCount`) that the derivation probes. `group` has one
    # too, `transport::GroupHalves` in `pub mod transport`, defined there and not in the private
    # module whose method returns it, so its path is gated by `group` alone. `query`, `queryable`
    # and `shared-key-ids` join as `group`'s methods do: every site is a method of
    # `TransportState` or `LinkSupervisor`, some behind an `any(..)`, which the second clause reads.
    # `link-settings` joins with its OFF_AXIS row: its module-level sites (`BothStacks`,
    # `BothWaits`) are in `pub mod either_links`, which the derivation probes, as `listen`'s in
    # `pub mod faces`; the rest are methods. `link-loss-count` joins the same way: both of its
    # sites are behind an `any(..)` with `resource-snapshot`, which the second clause reads.
    # `auth-usrpwd` and `auth-pubkey` join with their OFF_AXIS row: their site is the crate-root
    # `pub mod auth`, gated on either, which the second clause reads. `transport-multilink` joins
    # the same way: its site is the crate-root `pub mod peer_links`, gated by the feature alone.
    "wz-runtime-coop": frozenset(
        {
            "alloc",
            "app-link",
            "auth-pubkey",
            "auth-usrpwd",
            "group",
            "growing-chains",
            "held-sessions",
            "link-loss-count",
            "link-settings",
            "listen",
            "query",
            "queryable",
            "raweth",
            "reassembly",
            "reassembly-slots",
            "resource-snapshot",
            "runtime",
            "scouting-static",
            "serial",
            "session-slot",
            "session-unicast",
            "session-unicast-accept",
            "shared-key-ids",
            "switchboard",
            "transport-multilink",
            "quic",
            "udp-listen",
            "unixpipe",
            "unixsock-stream",
            "vsock",
            "ws",
        }
    ),
    # R2298 — the last three, and they failed R2297's first clause on ONE
    # feature each for the SAME derivable reason. See the second clause of
    # `axis_reachable_findings`: `wz-runtime-core/alloc` gates a `cfg_attr(not(
    # ..))` enum and an `impl` method, `wz-link-lwip/test-support` an
    # `any(test, feature = ..)`, `wz/session-lwip` an `all(feature = ..,
    # lwip_real_build)` whose second conjunct is a BUILD cfg and not a feature
    # at all. None is a simple crate-root item, so none is a shape the
    # derivation could have named. `tx-pool` gates two crate-root `pub mod`s,
    # the simple shape the derivation names, and so do `mac-rx-pool` (the
    # receive pool's emit and `mac_rx_pool`) and `rx-hold` (`rx_hold`). `tcp` gates one
    # crate-root `pub mod tcp`, the same simple shape.
    "wz-link-lwip": frozenset(
        {
            "buffer-pool-session-rx-slim",
            "mac-rx-pool",
            "rx-hold",
            "static-link-storage",
            "tcp",
            "test-support",
            "tx-pool",
        }
    ),
    # R3080 — the MCU session shell. Its row is the same three features the
    # derivation either names (a crate-root `pub mod`) or reads as compound
    # (`any(test, feature = ..)`, `all(core, write)`), which is the second
    # clause's subject; the row is excused only while that stays true.
    "wz-session-mcu": frozenset(
        {
            # D17 -- `sealed-commands` (see its OFF_AXIS row).
            "sealed-commands",
            "adminspace-core",
            "adminspace-fixed",
            "adminspace-write",
            "client-core",
            "client-node",
            "client-verbs",
            "codec-push",
            "codec-response",
            "codec-response-final",
            "dial",
            "lifecycle-reset",
            "lifecycle-status",
            "lifecycle-verbs",
            "liveliness-token",
            "query-get",
            "session-slot",
            "test-support",
            "transport-multicast",
            "transport-stats",
            # `transport-batching` joins with its OFF_AXIS row: its sites are methods of the group
            # drive's transmit state, which the second clause reads off the sites.
            "transport-batching",
        }
    ),
    # `proto-text` gates three crate-root `pub mod`s under a simple cfg, the shape the derivation
    # probes, so the row is excused only while the axis could take it for free.
    "wz-app-schema": frozenset({"proto-text"}),
    "wz-runtime-core": frozenset({"alloc"}),
    # `std` gates one site, `LinkCause::of_io_error`, a method inside `impl LinkCause`: nested,
    # which the second clause reads off the site, as `wz-runtime-core`'s `alloc` method is.
    "wz-link-cause": frozenset({"std"}),
    # `routing-peer`, `routing-regions`, `gossip`, `interceptors` and `interceptor-rules` gate
    # crate-root `pub mod`s under a simple cfg, the shape the derivation probes, and each `access-*`
    # gates modules and items inside those public modules, which the submodule walk reads, so the
    # row is excused only while the axis could take it for free; `route-instruments` gates methods
    # inside the public `route_cache`, nested, as the `access-*` items are. `transport-shm`
    # gates the crate-root `pub mod shm_relay` behind `all(routing-peer, transport-shm)`, a
    # compound, `session-extauth` an item inside the public `session_auth`, nested, and
    # `transport-stats` a function inside the public `linkstate_routes` behind
    # `all(interceptors, transport-stats)`, a compound; `std` the crate-root `pub mod host_router`
    # behind `all(std, routing-peer)`, a compound.
    "wz-router-core": frozenset(
        {
            "routing-peer",
            "routing-regions",
            "route-instruments",
            "gossip",
            "interceptors",
            "interceptor-rules",
            "access-acl",
            "access-acl-multicast",
            "access-downsampling",
            "access-qos-overwrite",
            "access-quota",
            "session-extauth",
            "transport-shm",
            "transport-stats",
            "router",
            "std",
            "adminspace-core",
            "adminspace-introspection-handlers",
            "adminspace-router-linkstate",
            "pubsub-delete",
            "pubsub-ts-stack",
            "resource-snapshot",
            "router-connect-reconcile",
            "router-multicast-faces",
            "routing-accept",
            "routing-interceptor-hotreload",
            "routing-namespace",
            "routing-token-tables",
            "transport-fragmentation",
        }
    ),
    "wz-runtime-zephyr": frozenset({"session-slot"}),
    # The host profile: `session-slot` gates one crate-root `pub mod slot`, and `host-multicast`
    # three crate-root modules, the simple shape the axis names, so the row is excused only while
    # the axis could take it for free. `raweth` gates one crate-root `pub mod raweth` behind
    # `all(raweth, not(session-slot))`, the compound `wz-runtime-coop`'s `app-link` site has.
    # `scout-group-socket` joins with its OFF_AXIS row: its column-zero site,
    # `multicast::bind_scout_group`, sits in the crate-root `pub mod multicast`, which the
    # submodule derivation names with `host-multicast` as its extra. `vsock` gates one crate-root
    # `pub mod vsock`, the simple shape `unixsock-stream`'s site has.
    "wz-runtime-posix": frozenset(
        {
            "host-multicast",
            "raweth",
            "scout-group-socket",
            "serial",
            "session-slot",
            "unixpipe",
            "unixsock-stream",
            "vsock",
            "ws",
        }
    ),
    # Fixed-memory step S9c -- `wz-mcu-session-acceptor` joins. Its one row,
    # `fixed-memory`, gates `pub mod fixed` and its re-export behind
    # `all(feature = .., lwip_real_build)`, a compound the derivation reads.
    "wz-mcu-session-acceptor": frozenset({"fixed-memory"}),
    # `wz-ap-demo-app` joins with its OFF_AXIS row: `session` gates a crate-root `pub mod`, the
    # simple shape this axis names.
    "wz-ap-demo-app": frozenset({"session"}),
    "wz-mcu-multicast-e2e": frozenset({"fixed-memory"}),
    "wz": frozenset(
        {
            "api-compat-c",
            "api-compat-pico",
            "api-compat-rust",
            "platform-freertos",
            # `platform-zephyr` left with the OFF_AXIS row above, for the same
            # reason: its sites are `compile_error!` guards, never an item.
            "platform-zephyr-fixed",
            "rest-http-bridge",
            "runtime-coop-core",
            "runtime-coop-fixed",
            "runtime-tokio",
            "session-lwip-shell",
            # `transport-unicast` joins with its OFF_AXIS row: its one site, `ext::redeclare`,
            # is inside `pub mod ext` behind `all(runtime-tokio, transport-unicast)`, nested and
            # compound, which the second clause reads off the site.
            "transport-unicast",
            # `zenoh-engine-coop` joins with its OFF_AXIS row: its one site is
            # `zenoh_family`, behind `any(api-compat-rust, zenoh-engine-coop)`, a compound.
            "zenoh-engine-coop",
        }
    ),
}

#: The target kinds cargo gives a library a dependent can name by its crate path.
LIB_KINDS = frozenset({"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"})


def lib_crate_names(meta: dict) -> dict[str, str]:
    """`{package: crate path}` for every library package in `meta`, as cargo
    names the library target.

    Open-debt item 629: the crate path used to be re-derived from each manifest
    line by line, which a `[lib] name` spread over lines or inherited from the
    workspace would have sent silently to the package-name fallback. Cargo has
    already resolved every such spelling into the target's `name`, so this
    reads cargo's answer rather than repeating its rule. A package with no
    library target is absent, and a workspace with none is an error: a reader
    that found no library would answer `None` for every row.
    """
    names: dict[str, str] = {}
    for package in meta.get("packages", []):
        for target in package.get("targets", []):
            if LIB_KINDS & set(target.get("kind", [])):
                names[package["name"]] = target["name"]
                break
    if not names:
        raise RuntimeError(
            "cargo metadata named no library package, so no crate path can be "
            "read and every AXIS_REACHABLE row would be refused for nothing"
        )
    return names


def axis_reachable_crate(pkg: str) -> str | None:
    """The Rust crate path `pkg` is named by, as cargo resolves it.

    R2298b — this replaces a four-row table that stated the same four names,
    whose docstring claimed `axis_reachable_findings` would refuse a wrong one
    "because it produces no probe at all". Mutated, that was FALSE: the crate
    path only spells the probe's `use` line, so `derived_probes` returns the
    same KEYS for `wz_link_lwip` and for `wz_link_lwipZZZ` and every arm of the
    file stayed green. A declared fact no check can read is exactly the class
    item 606 is about, so the fix is to stop declaring it -- derived, "wrong"
    is not a state this can be in.

    Returns `None` when cargo knows no library package of that name, which IS
    a finding -- the package named in the row does not exist.
    """
    return lib_crate_names(_metadata()).get(pkg)

# R3494 -- the packages whose `OFF_AXIS` reason is the claim "this crate is a member of the zenoh
# compatibility family, whose public surface is graded against upstream's own, per feature arm",
# MEASURED instead of asserted (inventory atom `api-compat-rust`).
#
# The crate's features are not Rust paths a diagnostic probe should expect a consumer to find
# missing: they are the ARMS of upstream's own public surface, and a wz crate is held to the arm
# it carries by `scripts/lib/rust_api_surface.py`, line by line, with a ratchet for the lines it
# lacks. So the predicate is the narrow true one: every feature of the row is either
#   * a feature of an arm of the member, which the surface gate emits the wz crate WITH and holds
#     to that arm (`Member.split_wz`), or
#   * enabled on the wz crate's dependency line in `conformance/differential/Cargo.toml`, where the
#     differential tests exercise it against upstream's crate with the same feature on. This is
#     the case of `internal`, which the arm list leaves out on purpose (it widens visibility for
#     zenoh's own crates, and a user replacing zenoh does not build with it).
# A row naming a feature that is neither is a FINDING, as is a package that is not a member, one
# whose surfaces are not split per arm, or a row the table covers only part of.
FAMILY_GRADED: dict[str, frozenset[str]] = {
    "zenoh-keyexpr": frozenset({"internal", "unstable"}),
    "zenoh-buffers": frozenset({"shared-memory"}),
    "zenoh-protocol": frozenset({"internal", "shared-memory", "test"}),
    "zenoh-codec": frozenset({"shared-memory"}),
    "zenoh-shm": frozenset({"test"}),
    "zenoh-util": frozenset({"test"}),
    "zenoh": frozenset({"internal", "plugins", "shared-memory", "unstable"}),
}

# The features of a family member that are wz's OWN additions, the other half of such a row.
#
# `FAMILY_GRADED` holds a feature to an arm of UPSTREAM's surface, and upstream has no such
# arm for a feature wz adds beyond it (wz is a framework that extends past its presets, and a
# preset's parity is a contract about the presets' surface, not a ceiling on the framework's).
# Such a feature cannot be graded against an upstream arm, and prose is what this file keeps
# refusing to be, so the predicate is the narrow true one: the feature is NOT an arm of the
# member (else it belongs in `FAMILY_GRADED`), and a leg of `nondefault-tests-gate.sh` runs
# the package with it on, so the tests that exercise what it gates are RUN before a push and
# not only compiled. Each is a default-off switch of the policy catalogue, stated through
# the Rust API of the crate; the policy decides what a build does with a statement. One is the
# door of the open's own layer of policies (`open-policies`), whose statements the build's
# domains decide in the same way.
#
# A row covered half by `FAMILY_GRADED` and half by this table is covered ENTIRELY: the row is
# exactly the union, so neither predicate leaves a feature excused by prose.
WZ_EXTENSION: dict[str, frozenset[str]] = {
    "zenoh": frozenset(
        {
            "admission-retry",
            "atomic-publish",
            "link-restriction",
            "open-policies",
            "targeted-query",
        }
    ),
}

#: the script whose `LEGS` table names the feature sets the non-default tests are RUN under
NONDEFAULT_TESTS_GATE = ROOT / "scripts" / "lib" / "nondefault-tests-gate.sh"

#: The manifest of the differential workspace, whose dependency line names the features the wz
#: crate is exercised with.
FAMILY_DIFFERENTIAL_MANIFEST = ROOT / "conformance" / "differential" / "Cargo.toml"

# The residue of item 606, as a SET so that it is derived rather than recounted.
# Every `OFF_AXIS` row is in exactly one of three places: `ABI_CONTRACT`,
# `TEST_ONLY_REACH`, or here -- meaning its reason is still prose that nothing
# measures. A row in none of them, or in two, is a FINDING, so a row added
# tomorrow cannot land unclassified and this residue cannot drift.
#
# ⛔ These are NOT one kind of claim, which is why one predicate does not take
# them: `wz` re-exports whole subtrees, `wz-runtime-coop` points at the facade
# row, `wz-link-lwip` / `wz-session-lwip` point at deploy probes, and
# `wz-runtime-core` asserts what its one feature gates. Retiring one is a
# round's work, and the round that does it moves the name out of this set in
# the same edit.
#
# R2294b took `wz-packet-socket` out of here into `PLATFORM_GATED`: its claim
# was about the PLATFORM deciding the surface, which is a third kind again and
# is read off the attribute rather than the reason.
# R2298 — EMPTY. Every `OFF_AXIS` row is now held to a predicate, which is what
# item 606 asked for. The set stays rather than being deleted: it is the place a
# row added tomorrow lands while its reason is still prose, and the
# both/neither rule below is what forces that landing to be deliberate. An
# empty residue is not the same as no residue mechanism.
#
# R3059 -- `wz-capi-core` lands here, which is the use this set was kept for: its row's
# reason is a claim about who consumes the crate (the two C ABI crates and nothing else,
# MEASURED in the dependency graph this round), and no predicate above holds a row to that.
# The set is no longer empty for exactly one row, and retiring it is a predicate for
# "every workspace consumer of this package is a package this file already holds to
# `ABI_CONTRACT`", which `wz-capi-pico` does not yet have a row for.
# R3416 -- `wz-capi-pico` has that row now, so both workspace consumers of `wz-capi-core` are
# held to `ABI_CONTRACT`; what is left is writing the predicate, not waiting for a row.
#
# `wz-host-net` lands here for the same reason `wz-capi-core` did: its row's reason is a claim
# about who consumes the crate (the tokio runtime, whose `link-interfaces` and `locator-iface`
# forward to it, and the cooperative host), and no predicate above holds a row to that. Its one
# feature, `locator-iface`, is run by the crate's own tests.
#
# `wz-capi-coop` lands here for the same reason: its row's reason is a claim about who consumes
# the crate (the C ABI crate that selects the engine) and no predicate above holds a row to that.
#
# `wz-ext-pubsub` lands here as well: its row's reason is a claim about who consumes the crate (the
# tokio runtime's re-exports and the cooperative engine), which no predicate above holds a row to.
#
# `wz-node-time` too, for the same reason: who consumes the crate (the tokio runtime's re-exports,
# the cooperative engine) is a claim no predicate above holds a row to.
#
# `wz-tls-mbedtls` as well: who consumes the crate (the cooperative engine and the deploy images)
# is a claim no predicate above holds a row to.
#
# `wz-platform` as well, for the reason `wz-capi-port` is: its row's reason is who consumes the
# crate (every crate of the stack above it) and that its one non-default feature gates no name a
# default build lacks, which no predicate above holds a row to.
#
# `wz-capi-pico-ext` too: its row's reason is that the crate is a `cdylib` alone whose exports are
# `wz-capi-pico`'s door files compiled again. `ABI_CONTRACT` reads a gated `pub mod` in the file
# beside the crate root and refuses a re-export, and this crate's door modules are `#[path]` files
# of the other crate and its view of the core an inline module re-exported at the root, so no
# predicate above holds the row; the doors themselves are held under `wz-capi-pico`.
#
# `wz-open-plan` too, for the reason `wz-node-time` is: who consumes the crate (the tokio
# runtime's re-exports and the tokio engine's C ABI crate) is a claim no predicate above holds a
# row to.
#
# `wz-auth` for the same reason: who turns its `pubkey` on (the tokio runtime's
# `access-extauth-pubkey` and the tokio engine's C ABI crate through it) is a claim no predicate
# above holds a row to.
#
# `wz-shm-host` too: who links it (both engines, the zenoh-c ABI and the top crate) and who turns
# its `session-extshm` on is a claim no predicate above holds a row to.
PROSE_ONLY: frozenset[str] = frozenset(
    {
        "wz-auth",
        "wz-capi-core",
        "wz-capi-coop",
        "wz-capi-pico-ext",
        "wz-capi-port",
        "wz-host-net",
        "wz-ext-pubsub",
        "wz-node-time",
        "wz-open-plan",
        "wz-platform",
        "wz-shm-host",
        "wz-tls-mbedtls",
    }
)


class Dep(typing.NamedTuple):
    """One workspace dependency edge, seen from the package depended UPON."""

    consumer: str
    #: `cargo metadata` spells a normal edge as `null`; normalised here.
    kind: str
    #: the features this edge turns on explicitly. `TEST_ONLY_FEATURE` asks
    #: WHICH edge enables a name, which a crate-level walk cannot answer.
    features: frozenset[str] = frozenset()


#: The target kinds that make a package nameable by a Rust consumer. A `bin`,
#: a `test`, a `bench` and an `example` are NOT here on purpose: nothing can
#: take a dependency on them, so a path cannot be named through one.
LIB_KINDS = frozenset({"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"})


def dep_graph() -> tuple[dict[str, list[Dep]], set[str], set[str]]:
    """(package -> the workspace edges INTO it, libraries, unpublishables).

    The direction is deliberately reversed from a manifest's. The question
    `TEST_ONLY_REACH` asks is "who can name a path into this crate", and that
    is answered by CONSUMERS; a dependency list answers the other question.

    `publish` arrives as `[]` when a manifest says `publish = false` and as
    `null` when it says nothing at all, and `null` means "any registry". So the
    unpublishable set is the one carrying an EMPTY registry list, and reading
    it as a boolean would put every silent package in it.
    """
    meta = _metadata()
    into: dict[str, list[Dep]] = collections.defaultdict(list)
    libs: set[str] = set()
    unpublishable: set[str] = set()
    names = {p["name"] for p in meta["packages"]}
    for p in meta["packages"]:
        if any(set(t["kind"]) & LIB_KINDS for t in p["targets"]):
            libs.add(p["name"])
        if p.get("publish") == []:
            unpublishable.add(p["name"])
        for d in p["dependencies"]:
            if d["name"] in names:
                into[d["name"]].append(
                    Dep(
                        p["name"],
                        d.get("kind") or "normal",
                        frozenset(d.get("features") or ()),
                    )
                )
    return dict(into), libs, unpublishable


def feature_defs() -> dict[str, dict[str, list[str]]]:
    """package -> its feature table, exactly as `cargo metadata` reports it.

    Needed because an edge is not the only way a feature comes on: one
    package's feature can name another's (`wz-session-lwip`'s
    `buffer-pool-session-rx-slim` names `wz-link-lwip`'s, and that is a real
    row in this workspace), and a check that only read edges would call such a
    name unreachable.
    """
    return {p["name"]: p["features"] for p in _metadata()["packages"]}


class Reach(typing.NamedTuple):
    """What walking the consumer edges upward from one package found."""

    #: the transitive workspace LIBRARIES consuming it through non-dev edges
    libs: set[str]
    #: the packages the walk terminated at, which have no library target
    terminals: set[str]
    #: `(subject, consumer, kind)` for every edge that was not `normal`
    other: list[tuple[str, str, str]]
    #: how many edges were examined at all -- zero is a finding, never a pass
    edges: int


def reach_of(pkg: str, into: dict[str, list[Dep]], libs: set[str]) -> Reach:
    """Walk consumer edges upward from `pkg`, following libraries only.

    A non-library consumer ENDS the walk rather than continuing it, and that is
    the whole predicate: a `bin` cannot be depended on, so no path runs through
    one and the missing-feature diagnostic has no site to fire at beyond it.
    """
    seen: set[str] = set()
    terminals: set[str] = set()
    other: list[tuple[str, str, str]] = []
    edges = 0
    walked = {pkg}
    work = [pkg]
    while work:
        subject = work.pop()
        for dep in into.get(subject, []):
            edges += 1
            if dep.kind != "normal":
                other.append((subject, dep.consumer, dep.kind))
                continue
            if dep.consumer in libs:
                if dep.consumer not in walked:
                    walked.add(dep.consumer)
                    seen.add(dep.consumer)
                    work.append(dep.consumer)
            else:
                terminals.add(dep.consumer)
    return Reach(seen, terminals, other, edges)


@functools.lru_cache(maxsize=1)
def _metadata() -> dict:
    """`cargo metadata` for this workspace, read ONCE.

    Two derivations need it now -- the non-default feature lists below, and the
    dependency graph `TEST_ONLY_REACH` is decided from. Two subprocess runs
    could disagree about a tree edited between them, and that disagreement
    would surface as an unexplained finding rather than as itself.
    """
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=CRATES,
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        raise RuntimeError(f"cargo metadata failed: {out.stderr[:400]}")
    return json.loads(out.stdout)


def workspace() -> tuple[dict[str, str], dict[str, set[str]]]:
    """(manifest dir -> package, package -> its NON-DEFAULT features)."""
    meta = _metadata()
    dirs: dict[str, str] = {}
    nondefault: dict[str, set[str]] = {}
    for p in meta["packages"]:
        d = pathlib.Path(p["manifest_path"]).parent
        try:
            dirs[str(d.relative_to(ROOT))] = p["name"]
        except ValueError:
            continue
        feats = p["features"]
        nondefault[p["name"]] = set(feats) - {"default"} - fgd.default_closure(feats)
    return dirs, nondefault


def owner(path: str, dirs: dict[str, str]) -> str | None:
    best: tuple[str, str] | None = None
    for d, name in dirs.items():
        if path.startswith(d + "/") and (best is None or len(d) > len(best[0])):
            best = (d, name)
    return best[1] if best else None


def classify(following: str, in_list: bool = False) -> str:
    """Which class the item an attribute is attached to belongs to.

    `in_list` says the attribute stands in a list of values (`in_element_list`): what it gates
    there, past an item keyword, is an element of an array or an argument of a call, which no
    item can be, a macro call by its path (`$crate::m!(`) as well as by its name.
    """
    if PUBLIC_ITEM.match(following):
        return "public-item"
    if RESTRICTED_ITEM.match(following):
        return "restricted-item"
    if PRIVATE_ITEM.match(following) or EMPTY_FOREIGN_BLOCK.match(following):
        return "private-item"
    if ASSERTION.match(following) or in_list:
        return "not-an-item"
    if MACRO_CALL.match(following):
        if macro_call_is_expression(following):
            return "not-an-item"
        return "macro-invocation"
    if FIELD.match(following) or BLOCK_OR_STMT.match(following):
        return "not-an-item"
    if CALL_OR_PATH.match(following) or BARE_NAME.match(following):
        return "not-an-item"
    if GUARDED_ARM.match(following):
        return "not-an-item"
    if BOUND_ARM.match(following) or LIFETIME_PARAM.match(following):
        return "not-an-item"
    if BOUND_FIELD.match(following):
        return "not-an-item"
    return "UNCLASSIFIED"


_CLOSER = {"[": "]", "(": ")", "{": "}"}


def _matching_bracket(text: str, open_at: int) -> int | None:
    """Index of the bracket that closes the `[`, `(` or `{` at `open_at`, or `None`.

    A bracket inside a string literal does not count: a feature name or a
    message is free text, and counting it would end an attribute early or
    never. Only the opener's own kind is counted, which is enough for the
    well-nested text it is given.
    """
    opener = text[open_at]
    closer = _CLOSER.get(opener)
    if closer is None:
        return None
    depth = 0
    in_string = False
    k = open_at
    while k < len(text):
        ch = text[k]
        if in_string:
            if ch == "\\":
                k += 1
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif ch == opener:
            depth += 1
        elif ch == closer:
            depth -= 1
            if depth == 0:
                return k
        k += 1
    return None


def _without_line_comment(line: str) -> str:
    """`line` up to a `//` that is not inside a string, trailing space trimmed."""
    in_string = False
    k = 0
    while k < len(line):
        ch = line[k]
        if in_string:
            if ch == "\\":
                k += 1
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif line.startswith("//", k):
            return line[:k].rstrip()
        k += 1
    return line.rstrip()


def macro_call_is_expression(line: str) -> bool:
    """True when the macro call at the start of `line` heads an expression and is no item.

    A macro in item position is `name!(..);`, `name![..];` or `name! {..}`: nothing follows its
    group on the line but the `;`. `addr_of_mut!((*at).x).write(v);` calls a method on the
    macro's value, a statement no item can be, the way `f(x).write(v);` is one
    (`CALL_OR_PATH`); so is a value followed by `?` or an operator. A group that does not close
    on its line is left a macro invocation: the line alone cannot say, and counting it is the
    over-reporting direction.

    A `(..)` or `[..]` group that closes with nothing after it on its line is no item either:
    such a macro in item position needs its `;` right after the group, so the statement goes on
    below, as `addr_of_mut!((*at).x)` does when rustfmt wraps its `.write(v);` onto the next
    line, or the call is a block's value. Only a `{..}` group stands as an item with nothing after.
    """
    found = MACRO_CALL.match(line)
    if found is None:
        return False
    close = _matching_bracket(line, found.end() - 1)
    if close is None:
        return False
    rest = _without_line_comment(line[close + 1 :]).strip()
    if rest == "":
        return line[found.end() - 1] in "(["
    return not rest.startswith(";")


def after_attributes(text: str) -> str | None:
    """What `text` carries AFTER the attributes that open it, if anything.

    Each attribute is closed by its own balanced `]`, so `#[cfg(all(a, b))]`
    ends at the bracket that matches its opening one and not at the first `]`.
    Text whose remainder is empty or a `//` comment carries no item.

    R2973 — `text` may be several lines joined (see [`attribute_span`]); a
    bracket that closes on a later line is the same bracket.
    """
    rest = text.strip()
    while rest.startswith("#["):
        end = _matching_bracket(rest, 1)
        if end is None:
            return None
        rest = rest[end + 1 :].strip()
    if rest == "" or rest.startswith("//"):
        return None
    return rest


def attribute_span(lines: list[str], start: int) -> tuple[str, int]:
    """The attribute (or run of them) that OPENS at `lines[start]`, whole.

    Returns (its text with comments dropped and lines joined by a space, the
    index of the line it closes on).

    R2973 — the population of this whole file used to be "the first line of an
    attribute", and rustfmt wraps any attribute wider than 70 columns, so an
    `all(...)` of three predicates puts its `feature = ...` on the SECOND line
    and the scan never saw it: 547 attributes in the tree, of which 17 findings
    were hiding (see the ledger). A site is an attribute, so it is read whole.
    """
    text = ""
    for j in range(start, len(lines)):
        text = f"{text} {_without_line_comment(lines[j]).strip()}".strip()
        rest = text
        closed = True
        while rest.startswith("#["):
            end = _matching_bracket(rest, 1)
            if end is None:
                closed = False
                break
            rest = rest[end + 1 :].lstrip()
        if closed:
            return text, j
    return text, len(lines) - 1


def is_cfg_attr(text: str) -> bool:
    """True when the attribute run at the start of `text` is a `cfg_attr`.

    R2973 — the axis this census feeds holds down ONE property: when a feature
    is off and a path stops resolving, rustc's note names the feature. A
    `#[cfg_attr(feature = "x", derive(..))]` never stops a path resolving; it
    adds or removes an attribute on an item that is there either way. MEASURED
    on rustc 1.97.0 with a probe of that shape, the consumer of the absent
    derive is told `error[E0599]: no method named 'clone' found for struct 'S'`
    and the feature is not named anywhere -- the path was fine. So the site is
    no witness of the property, and counting it as a public item put five
    `dissect-serde` derives into the denominator with no probe that could ever
    be written for them (the R2454 shape: a marker that cannot be satisfied
    is not a reason).
    """
    return text.lstrip().startswith("#[cfg_attr")


def in_element_list(lines: list[str], start: int) -> bool:
    """True when the attribute at `start` stands in a list of values, not among items.

    A gated element of an array, `[a, #[cfg(..)] m!(..), ]`, or argument of a call follows a
    line that opens the list (`[`, `(`) or ends the element before it (`,`); an item follows
    the end of another item, a block's `{` or the file's start. Read from the last code line
    above the attribute's stack, every attribute of the stack skipped whole: a macro call that
    wraps onto lines of its own (`preset!(` with its arguments below) is no expression on its
    line alone, so this is what says a defaults table's gated row is no item.
    """
    j = start - 1
    while j >= 0:
        s = lines[j].strip()
        if s == "" or s.startswith("//") or s.startswith("#["):
            j -= 1
            continue
        if s.endswith("]"):
            # The last line of an attribute that spans lines: skip to the line that opens it.
            k = j - 1
            while k >= 0 and not lines[k].strip().startswith("#[") and j - k < 16:
                k -= 1
            if k >= 0 and lines[k].strip().startswith("#[") and attribute_span(lines, k)[1] == j:
                j = k - 1
                continue
        return s.endswith(("[", "(", ","))
    return False


def attached(lines: list[str], start: int) -> str | None:
    """The source line the attribute at `start` is attached to.

    Attributes, blank lines and `//` comments stack in front of the item, so
    the first line that is none of those IS the item. The window runs to the
    end of the file on purpose: a bounded one reported 31 sites as having no
    following line when they simply had a long attribute stack.

    R2972 — but an attribute can share its line with its item, and then the
    item is what follows the attribute ON THAT LINE: `#[cfg(feature = "x")]
    namespace: Option<` is a gated function parameter rustfmt keeps inline.
    Reading the next line instead classified a DIFFERENT item — three sites in
    the tree, two of which passed only because the next line happened to be
    classifiable, and the third surfaced as unclassified when its type wrapped
    onto a line of its own.

    R2973 — and an attribute can span lines, in the stack as well as at
    `start`: a stacked attribute is skipped WHOLE (its continuation lines are
    not items), and one that carries its item inline ends the search there.
    """
    text, last = attribute_span(lines, start)
    inline = after_attributes(text)
    if inline is not None:
        return inline
    j = last + 1
    while j < len(lines):
        s = lines[j].strip()
        if s == "" or s.startswith("//"):
            j += 1
            continue
        if s.startswith("#["):
            stacked, end = attribute_span(lines, j)
            inline = after_attributes(stacked)
            if inline is not None:
                return inline
            j = end + 1
            continue
        return lines[j]
    return None


def scan(
    root: pathlib.Path, files: list[str], dirs: dict[str, str], nondefault: dict[str, set[str]]
) -> tuple[
    collections.Counter,
    set[tuple[str, str]],
    list[tuple[str, int, str]],
    dict[tuple[str, str], list["Shape"]],
]:
    """(class counts, denominator pairs, unclassified sites, site shapes)."""
    counts: collections.Counter = collections.Counter()
    denom: set[tuple[str, str]] = set()
    unclassified: list[tuple[str, int, str]] = []
    sites: dict[tuple[str, str], list[Shape]] = collections.defaultdict(list)
    for rel in files:
        if not rel.endswith(".rs"):
            continue
        path = root / rel
        if not path.is_file():
            continue
        pkg = owner(rel, dirs)
        try:
            lines = path.read_text(encoding="utf-8").split("\n")
        except (UnicodeDecodeError, OSError):
            continue
        for i, line in enumerate(lines):
            if not line.strip().startswith("#[cfg"):
                continue
            # R2973 — the WHOLE attribute, not its first line; see
            # `attribute_span`.
            text, _last = attribute_span(lines, i)
            if "feature" not in text:
                continue
            feats = FEATURE.findall(text)
            if not feats:
                continue
            if is_cfg_attr(text):
                # R2973 — a conditional ATTRIBUTE, not a gate: the item is there
                # whichever way the feature goes. See `is_cfg_attr`.
                counts["conditional-attribute"] += 1
                continue
            following = attached(lines, i)
            if following is None:
                counts["UNCLASSIFIED"] += 1
                unclassified.append((rel, i + 1, "<no line after the attribute>"))
                continue
            kind = classify(following, in_element_list(lines, i))
            counts[kind] += 1
            if kind == "UNCLASSIFIED":
                unclassified.append((rel, i + 1, following.strip()[:60]))
            elif kind in DENOMINATOR_CLASSES and pkg is not None:
                # R2207 — the SHAPE of the site, kept so a deferral's stated
                # reason can be held to it. See `DEFER_POLICY`.
                shape = Shape(
                    where=f"{rel}:{i + 1}",
                    compound=bool(COMPOUND.search(text)),
                    column=len(following) - len(following.lstrip()),
                )
                for f in feats:
                    if f in nondefault.get(pkg, ()):
                        denom.add((pkg, f))
                        sites[(pkg, f)].append(shape)
    return counts, denom, unclassified, sites


def probed_pairs() -> set[tuple[str, str]]:
    """DERIVED from the diagnostic axis, so widening it moves this fraction.

    MEASURED, because the first version of this was a dead probe: it read a
    single-package constant, so adding a probe for any OTHER package moved
    nothing here and the "widening moves the fraction" claim was prose. R2193
    made that axis a per-package table for this reason.

    R2194: the hand-written table is no longer the whole answer -- that axis
    now also READS probes off each crate root, and a fraction that counted only
    the typed ones would under-report the coverage it exists to report.
    """
    pairs = {(pkg, f) for pkg, feats in fgd.PROBES.items() for f in feats}
    for pkg, crate_path in fgd.AXIS.items():
        # BOTH derivations. R2195 added the submodule walk, and reading only
        # the crate-root one here made this file report features as decided
        # nowhere while the axis was probing every one of them -- the R2193
        # dead-probe shape again, caught this time by the gate rather than by
        # a mutation.
        #
        # R2197 re-ran that mutation before landing the round and it is TEN
        # findings, not the seventeen first written here: nineteen features
        # reach a public path through a submodule and nine of those are
        # derivable at the crate root as well. The GUARD is this union; the
        # count is only what the mutation printed on the day.
        pairs |= {(pkg, f) for f in fgd.derived_probes(pkg, crate_path)}
        pairs |= {(pkg, f) for f in fgd.submodule_probes(pkg, crate_path)}
    # A crate root gates DEFAULT features too, and the axis filters those out
    # before probing. Leaving them in here would credit coverage for probes
    # that are never built.
    return {(p, f) for p, f in pairs if f in nondefault_of(p)}


@functools.lru_cache(maxsize=None)
def nondefault_of(package: str) -> frozenset[str]:
    _dirs, nd = workspace()
    return frozenset(nd.get(package, ()))


def declared_pairs() -> set[tuple[str, str]]:
    return {(pkg, f) for pkg, feats in fgd.NO_PUBLIC_PATH.items() for f in feats}


def unprobed_pairs() -> set[tuple[str, str]]:
    """The waiting list: deferred ON the axis, plus the packages not on it.

    R2194 split it. A package the axis has taken keeps its per-feature reasons
    over there, because joining forces a decision on every one of its features;
    a package nobody has taken keeps one reason here for the whole package.
    Listing a package in both would be the second copy of one fact that this
    file exists to refuse elsewhere, and `check` fails on exactly that.
    """
    deferred = {(pkg, f) for pkg, feats in fgd.DEFERRED.items() for f in feats}
    off = {(pkg, f) for pkg, (_why, fs) in OFF_AXIS.items() for f in fs}
    return deferred | off


@functools.lru_cache(maxsize=None)
def negated_in(package: str) -> frozenset[str]:
    """Features this package writes a `cfg(not(feature = "x"))` for.

    The obligation behind `@defer cfg-not-twin`: such a feature SWAPS an
    implementation rather than removing a path, so turning it off leaves the
    path resolvable and there is no error for rustc to annotate. Read out of the
    package's own sources, so the claim ages with them.
    """
    out: set[str] = set()
    listed = subprocess.run(
        ["git", "ls-files", f"crates/{package}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    ).stdout.split()
    for rel in listed:
        if not rel.endswith(".rs"):
            continue
        try:
            text = (ROOT / rel).read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        lines = text.split("\n")
        for i, line in enumerate(lines):
            # R2973 — an attribute is read whole: `#[cfg(all(` on one line and
            # `not(feature = "x")` on the next is still a negation.
            seen = attribute_span(lines, i)[0] if line.strip().startswith("#[cfg") else line
            if "not(" in seen and "feature" in seen:
                out.update(FEATURE.findall(seen))
    return frozenset(out)


def abi_module_is_abi(root: pathlib.Path, rel: str, module: str) -> str | None:
    """Why `module`, declared in `rel`, is not an ABI module — or `None`.

    Opens the module's own file, which is the whole point: a gated `pub mod` is
    a Rust path, and the only thing that makes it an ABI path instead is what is
    inside it. Reads the SIBLING file (`src/x.rs`) and the directory form
    (`src/x/mod.rs`), because either spelling is a module.

    A module whose file cannot be found is a finding, not a pass — the same rule
    the rest of this file follows for anything it could not read.
    """
    src = (root / rel).parent
    for candidate in (src / f"{module}.rs", src / module / "mod.rs"):
        if not candidate.is_file():
            continue
        lines = candidate.read_text(encoding="utf-8", errors="replace").split("\n")
        i = unmarked_pub_fn(lines)
        if i is not None:
            rel_c = candidate.relative_to(root).as_posix()
            return (
                f"`{rel_c}:{i + 1}` is a strictly-`pub` fn with no "
                f"`#[no_mangle]`, so `{module}` is a Rust path a caller can "
                f"reach, not a C ABI module"
            )
        return None
    return f"the file for `pub mod {module}` was not found beside `{rel}`"


def unmarked_pub_fn(lines: list[str]) -> int | None:
    """The index of the first strictly-`pub` fn of `lines` with no `#[no_mangle]`, or `None`.

    Walks BACK over the attribute / doc stack in front of each fn: the
    attributes are what carry `#[no_mangle]`, and they sit above the signature
    rather than on it.
    """
    for i, line in enumerate(lines):
        if not ABI_PUB_FN.match(line):
            continue
        j = i - 1
        marked = False
        while j >= 0:
            s = lines[j].strip()
            if s.startswith("#["):
                marked = marked or "no_mangle" in s
            elif s.startswith("//") or s == "":
                pass
            else:
                break
            j -= 1
        if not marked:
            return i
    return None


def crate_src(root: pathlib.Path, rel: str) -> pathlib.Path:
    """The `src/` directory of the crate `rel` is a file of: the nearest parent so named, or
    the file's own directory when no parent is."""
    path = (root / rel).parent
    for parent in (path, *path.parents):
        if parent.name == "src":
            return parent
        if parent == root:
            break
    return path


def abi_macro_is_abi(
    root: pathlib.Path, rel: str, name: str, seen: frozenset[str] = frozenset()
) -> str | None:
    """Why the call of `name!` in `rel` is not a C ABI item — or `None`.

    Opens the `macro_rules!` definition, as `abi_module_is_abi` opens a module's
    file: a macro call in item position can expand to anything, and only its body
    says whether that is C doors and the types they take or a Rust path. The
    definition is the one in the calling file, which textual scoping reaches
    first, else the one in the crate's `src/`; none, or several there, cannot be
    read, and that is a finding, not a pass. Each macro the body calls in item
    position is read the same way; an assertion and a call that heads an
    expression are not items.
    """
    if name in seen:
        return None
    pattern = re.compile(r"^\s*macro_rules!\s*" + re.escape(name) + r"\s*([({\[])")
    calling = root / rel
    src = crate_src(root, rel)
    defs: list[tuple[pathlib.Path, list[str], int]] = []
    candidates = [calling] + sorted(p for p in src.rglob("*.rs") if p != calling)
    for candidate in candidates:
        if not candidate.is_file():
            continue
        lines = candidate.read_text(encoding="utf-8", errors="replace").split("\n")
        defs.extend((candidate, lines, i) for i, line in enumerate(lines) if pattern.match(line))
        if defs and candidate == calling:
            break
    src_rel = src.relative_to(root).as_posix()
    if not defs:
        return (
            f"no `macro_rules! {name}` is defined in `{src_rel}`, so what the call "
            f"of `{name}!` expands to cannot be read"
        )
    if len(defs) > 1:
        where = ", ".join(f"`{p.relative_to(root).as_posix()}:{i + 1}`" for p, _, i in defs)
        return (
            f"`macro_rules! {name}` is defined {len(defs)} times in `{src_rel}` "
            f"({where}), so which one the call expands to cannot be read"
        )
    path, lines, at = defs[0]
    rel_d = path.relative_to(root).as_posix()
    text = "\n".join(_without_line_comment(line) for line in lines[at:])
    opened = pattern.match(text)
    close = _matching_bracket(text, opened.start(1)) if opened else None
    if close is None:
        return f"`macro_rules! {name}` at `{rel_d}:{at + 1}` does not close"
    body = lines[at : at + text.count("\n", 0, close) + 1]
    bad = unmarked_pub_fn(body)
    if bad is not None:
        return (
            f"`{rel_d}:{at + bad + 1}` in `macro_rules! {name}` expands to a "
            f"strictly-`pub` fn with no `#[no_mangle]`, so the call is a Rust path "
            f"a caller can reach"
        )
    for k, line in enumerate(body[1:], start=1):
        if ABI_USE.match(line):
            return (
                f"`{rel_d}:{at + k + 1}` in `macro_rules! {name}` expands to a "
                f"`pub use` — a re-export IS a Rust path"
            )
        call = ABI_MACRO_CALL.match(line)
        if call is None or ASSERTION.match(line) or macro_call_is_expression(line):
            continue
        why = abi_macro_is_abi(root, rel_d, call.group(1), seen | {name})
        if why:
            return why
    return None


#: An item's name after its keyword, as `attached` hands back its line.
ITEM_NAME = re.compile(
    r"\b(?:fn|struct|enum|trait|type|const|static|mod|union)\s+([A-Za-z_][A-Za-z0-9_]*)"
)


def has_not_twin(where: str, feat: str, root: pathlib.Path = ROOT) -> bool:
    """Whether the item at `where` (`path:line` of its attribute) is defined again in its file
    under an attribute that says `not(feature = "feat")`: the feature then swaps the item's
    definition, and its path resolves in either build."""
    rel, _, number = where.rpartition(":")
    try:
        lines = (root / rel).read_text(encoding="utf-8").split("\n")
        start = int(number) - 1
    except (OSError, UnicodeDecodeError, ValueError):
        return False
    named = ITEM_NAME.search(attached(lines, start) or "")
    if named is None:
        return False
    negated = re.compile(r'not\(\s*feature\s*=\s*"' + re.escape(feat) + r'"\s*\)')
    for i, line in enumerate(lines):
        if i == start or not line.strip().startswith("#[cfg"):
            continue
        if not negated.search(attribute_span(lines, i)[0]):
            continue
        other = ITEM_NAME.search(attached(lines, i) or "")
        if other is not None and other.group(1) == named.group(1):
            return True
    return False


def axis_reachable_findings(
    derive: typing.Callable[[str, str], dict[str, object]] | None = None,
    sites: dict[tuple[str, str], list[Shape]] | None = None,
    crate_of: typing.Callable[[str], str | None] | None = None,
) -> list[str]:
    """R2297 — hold every `AXIS_REACHABLE` row to the axis's own derivation.

    The claim is that the axis could probe this row today, so the check runs the
    derivation `feature_gate_diagnostic` would run and asks whether it produces
    a probe for every feature the row names. `derive` is injectable so the
    selftest can drive the refusals; the real run uses the two derivations the
    diagnostic merges, in the same order it merges them.

    # R2298 — the second clause, and why "the derivation misses it" is not
    # automatically a finding

    Three rows were left after R2297 and all three failed on ONE feature each:
    `wz-runtime-core/alloc`, `wz-link-lwip/test-support`, `wz/session-lwip`.
    Measured, every site those three have is either a COMPOUND cfg
    (`any(test, feature = ..)`, `all(feature = .., lwip_real_build)`) or sits
    inside an `impl` rather than at the crate root. The crate-root derivation
    cannot name either shape -- which is not a gap in this row, it is the same
    fact `feature_gate_diagnostic.DEFERRED` already spells `@defer compound-cfg`
    and `@defer impl-method` for the packages the axis DID take.

    So a feature the derivation misses is excused only when the SITES say it
    could not have been derived, and that is read off the sites rather than
    declared: every public-item site of that feature must be compound or nested.
    A feature with even one SIMPLE crate-root site that the derivation still
    missed is a real gap and stays a finding -- which is the direction that
    keeps this clause from becoming the escape hatch "or it was hard".

    ⚠ MEASURED, and recorded rather than left implied: that gap arm has NO
    instance in today's tree, and a mutation is why it is known. Adding a
    simple `#[cfg(feature = "alloc")] pub use` at column 0 of
    `wz-runtime-core/src/lib.rs` did NOT produce it -- `submodule_probes`
    reaches a `lib.rs` site even though `derived_probes` skips it (`if not
    chain: continue`), so the merged derivation covered the new item and the
    excuse simply stopped being needed. The arm is therefore driven by the
    selftest's injected derivation, like every other predicate arm in this
    file. What holds the three rows to something today is the OTHER arms: the
    both/neither ratchet, partial coverage, and the STALE arm.
    """

    def real(pkg: str, crate: str) -> dict[str, object]:
        merged: dict[str, object] = dict(fgd.submodule_probes(pkg, crate))
        merged.update(fgd.derived_probes(pkg, crate))
        return merged

    derive = derive or real
    findings: list[str] = []
    reached = 0
    for pkg in sorted(AXIS_REACHABLE):
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` claims axis reach in `AXIS_REACHABLE` but has no "
                f"`OFF_AXIS` row, so the claim excuses nothing and is unread"
            )
            continue
        if pkg in fgd.AXIS:
            findings.append(
                f"`{pkg}` is excused because the axis has not been extended to "
                f"it, and `feature_gate_diagnostic.AXIS` now names it. The row "
                f"is stale: the axis took the package and this excuse outlived "
                f"the fact it rested on"
            )
            continue
        crate = (crate_of or axis_reachable_crate)(pkg)
        if crate is None:
            findings.append(
                f"`{pkg}` is in `AXIS_REACHABLE` but a library package of that "
                f"name does not exist in `cargo metadata`, so its crate path "
                f"cannot be read and the derivation cannot be run against anything"
            )
            continue
        _why, row = OFF_AXIS[pkg]
        feats = set(AXIS_REACHABLE[pkg])
        if feats != set(row):
            findings.append(
                f"`{pkg}`'s `OFF_AXIS` row names {sorted(row)} and "
                f"`AXIS_REACHABLE` holds {sorted(feats)}. A predicate covering "
                f"PART of a row leaves the rest excused by prose while the row "
                f"reads as measured"
            )
            continue
        # R2298 — an EMPTY derivation is not itself a finding. It was, until
        # `wz-runtime-core` measured it: that package's one row feature gates a
        # `cfg_attr(not(..))` enum and an `impl` method, so there is nothing for
        # the crate-root derivation to name and producing nothing is the RIGHT
        # answer. This comment used to add "a wrong crate path still surfaces,
        # through the per-feature clause below". MEASURED, that was false --
        # `derived_probes` returns the same KEYS whatever path it is handed,
        # because the path only spells the probe's `use` line. The path is now
        # READ from the manifest (`axis_reachable_crate`) instead of declared,
        # so there is no wrong one to catch.
        produced = set(derive(pkg, crate))
        reached += len(feats)
        for feat in sorted(feats - produced):
            # R2298 — the derivation missed it. That is a FINDING only when the
            # sites say it could have been derived: a SIMPLE cfg on a
            # crate-root item is exactly what `derived_probes` reads, so one of
            # those left unprobed is a real gap. Everything else -- a compound
            # cfg, or an item inside an `impl` -- is a shape the crate-root
            # derivation cannot name at all, and the axis spells that
            # `@defer compound-cfg` / `@defer impl-method` for the packages it
            # took. Same fact, so the same verdict.
            found = (sites or {}).get((pkg, feat), [])
            if not found:
                findings.append(
                    f"`{pkg}` / `{feat}` is in an `AXIS_REACHABLE` row and gates "
                    f"no public item at all, so nothing here was graded -- the "
                    f"row and the site table disagree about what this feature is"
                )
                continue
            # A site whose item is defined again under `cfg(not(feature = ..))` is one the
            # derivation declines on purpose: the feature swaps the item's definition and its path
            # resolves in either build, so no probe could be written -- the axis spells it
            # `@defer cfg-not-twin` for the packages it took. Read off the site, not the feature.
            nameable = [
                s
                for s in found
                if not s.compound and s.column == 0 and not has_not_twin(s.where, feat)
            ]
            if nameable:
                findings.append(
                    f"`{pkg}` / `{feat}` is excused because the axis could take "
                    f"this row for free, and the derivation produces no probe "
                    f"for it while it has {len(nameable)} SIMPLE crate-root "
                    f"site(s) ({', '.join(s.where for s in nameable[:3])}) -- "
                    f"which is the shape the derivation reads. Extending the "
                    f"axis would cost a hand-written probe, so the reason no "
                    f"longer holds"
                )
    if AXIS_REACHABLE and reached == 0:
        findings.append(
            "no `AXIS_REACHABLE` row had a single feature to hold its reason "
            "to, so this arm graded nothing while reporting clean"
        )
    return findings


def facade_only_findings(
    graph: tuple[dict[str, list[Dep]], set[str], set[str]] | None = None,
    defs: dict[str, dict[str, list[str]]] | None = None,
    naming: typing.Callable[[str, str], list[str]] = code_naming_crate,
) -> list[str]:
    """R2296 — hold every `FACADE_ONLY` row to the dependency graph.

    Both inputs are injectable for the reason the sibling arms give: the
    selftest has to drive the refusals, and the tree is clean, so every FAIL
    path here is one the real run never takes.
    """
    into, _libs, _unpublishable = graph if graph is not None else dep_graph()
    tables = defs if defs is not None else feature_defs()
    findings: list[str] = []
    examined = 0
    for pkg in sorted(FACADE_ONLY):
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` claims facade-only reach in `FACADE_ONLY` but has no "
                f"`OFF_AXIS` row, so the claim excuses nothing and is unread"
            )
            continue
        _why, row = OFF_AXIS[pkg]
        feats = set(FACADE_ONLY[pkg])
        if feats != set(row):
            findings.append(
                f"`{pkg}`'s `OFF_AXIS` row names {sorted(row)} and "
                f"`FACADE_ONLY` holds {sorted(feats)}. A predicate covering "
                f"PART of a row leaves the rest excused by prose while the row "
                f"reads as measured"
            )
            continue
        edges = into.get(pkg, [])
        if not edges:
            findings.append(
                f"nothing in this workspace consumes `{pkg}`, so the claim that "
                f"only `{FACADE}` does is held to an empty population -- which "
                f"every such claim satisfies"
            )
            continue
        examined += len(edges)
        others = sorted({d.consumer for d in edges if d.consumer != FACADE})
        selector_only = SELECTOR_ONLY_EDGE.get(pkg, frozenset())
        for consumer in sorted(selector_only - set(others)):
            findings.append(
                f"`{consumer}` is listed in `SELECTOR_ONLY_EDGE` for `{pkg}` but has "
                f"no edge into it, so the entry excuses nothing and is unread"
            )
        for consumer in [c for c in others if c in selector_only]:
            direct = naming(consumer, pkg)
            if direct:
                findings.append(
                    f"`{consumer}` is held to turning features of `{pkg}` on and "
                    f"nothing else, but names the crate in code ({direct}): it "
                    f"reaches a path directly, which the facade's row does not "
                    f"speak for"
                )
        others = [c for c in others if c not in selector_only]
        if others:
            findings.append(
                f"`{pkg}` is excused because `{FACADE}` is its only consumer, "
                f"but {others} also depend on it. A crate a second package "
                f"names is one whose paths that package reaches directly, and "
                f"the facade's row does not speak for it"
            )
        if FACADE not in OFF_AXIS:
            findings.append(
                f"`{pkg}` forwards its excuse to `{FACADE}`, which has no "
                f"`OFF_AXIS` row -- the excuse points at nothing"
            )
            continue
        _facade_why, facade_row = OFF_AXIS[FACADE]
        pulling = sorted(
            f
            for f in facade_row
            if any(e == f"dep:{pkg}" for e in tables.get(FACADE, {}).get(f, []))
        )
        if not pulling:
            findings.append(
                f"`{pkg}` forwards its excuse to `{FACADE}`'s row, and no "
                f"feature in that row pulls `dep:{pkg}` in. The row named is "
                f"not about this crate, so the forwarding is a coincidence of "
                f"names rather than a route"
            )
    if FACADE_ONLY and examined == 0:
        findings.append(
            "no `FACADE_ONLY` package has a single workspace dependency edge to "
            "hold its reason to, so this arm graded nothing while reporting "
            "clean"
        )
    return findings


def _dependency_features(manifest: str, package: str) -> set[str] | None:
    """The features named on the dependency line of `manifest` that is on `package` by path, or
    `None` when there is no such line. A line is one `name = { ... }` of the table, which the
    differential workspace keeps on a single line per crate."""
    for line in manifest.splitlines():
        if f'package = "{package}"' in line and "path =" in line:
            match = re.search(r"features\s*=\s*\[([^\]]*)\]", line)
            return set(re.findall(r'"([^"]+)"', match.group(1))) if match else set()
    return None


def family_graded_findings(
    members: dict[str, typing.Any] | None = None, manifest: str | None = None
) -> list[str]:
    """R3494 -- hold every `FAMILY_GRADED` row to the surface gate's member table and to the
    differential workspace's manifest. Both inputs are injectable, for the reason the sibling
    arms give."""
    if members is None:
        import rust_api_surface as ras

        members = {m.package: m for m in ras.MEMBERS}
    if manifest is None:
        try:
            manifest = FAMILY_DIFFERENTIAL_MANIFEST.read_text(encoding="utf-8")
        except OSError as e:
            return [f"cannot read {FAMILY_DIFFERENTIAL_MANIFEST} ({e}), so `FAMILY_GRADED` is held "
                    f"to nothing"]
    findings: list[str] = []
    for pkg in sorted(FAMILY_GRADED):
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` claims graded arms in `FAMILY_GRADED` but has no `OFF_AXIS` row, so the "
                f"claim excuses nothing and is unread"
            )
            continue
        _why, row = OFF_AXIS[pkg]
        feats = set(FAMILY_GRADED[pkg])
        # the other part of the row is `WZ_EXTENSION`'s, held by `wz_extension_findings`
        if feats | set(WZ_EXTENSION.get(pkg, ())) != set(row):
            findings.append(
                f"`{pkg}`'s `OFF_AXIS` row names {sorted(row)} and `FAMILY_GRADED` holds "
                f"{sorted(feats)} (with `WZ_EXTENSION` {sorted(WZ_EXTENSION.get(pkg, ()))}). A "
                f"predicate covering PART of a row leaves the rest excused by prose while the "
                f"row reads as measured"
            )
            continue
        member = members.get(pkg)
        if member is None or not member.split_wz:
            findings.append(
                f"`{pkg}` is not a member of `rust_api_surface.py` whose wz surface is emitted "
                f"per arm (`split_wz`), so no surface gate holds its features to an arm"
            )
            continue
        arm_features = {f for _arm, fs in member.arms for f in fs.split(",") if f}
        exercised = _dependency_features(manifest, pkg)
        if exercised is None:
            findings.append(
                f"the differential workspace has no dependency line on `{pkg}` by path, so "
                f"nothing exercises its features against upstream's"
            )
            continue
        for feat in sorted(feats - arm_features - exercised):
            findings.append(
                f"`{pkg}` / `{feat}` is neither a feature of an arm the surface gate holds the wz "
                f"crate to nor enabled on its dependency line in the differential workspace, so "
                f"nothing grades what it gates"
            )
    return findings


def _test_leg_features(text: str) -> dict[str, set[str]]:
    """package -> every feature some leg of the non-default tests gate turns on for it. A row of
    the table is `package|scope|features|filter|handoff`, a string literal that may continue
    over lines with a backslash, with the features separated by commas."""
    joined = re.sub(r"\\\n\s*", "", text)
    legs: dict[str, set[str]] = collections.defaultdict(set)
    for m in re.finditer(r'^\s+"([A-Za-z0-9_-]+)\|([a-z]+)\|([^|"]*)\|', joined, re.M):
        pkg, _scope, feats = m.groups()
        legs[pkg].update(f.strip() for f in feats.split(",") if f.strip())
    return legs


def wz_extension_findings(
    members: dict[str, typing.Any] | None = None, legs_text: str | None = None
) -> list[str]:
    """Hold every `WZ_EXTENSION` row to the `OFF_AXIS` row it is half of, to the surface gate's
    arms (an extension is no arm) and to the legs of the non-default tests gate (a leg runs the
    package with it on). Both inputs are injectable, as the sibling arms'."""
    if members is None:
        import rust_api_surface as ras

        members = {m.package: m for m in ras.MEMBERS}
    if legs_text is None:
        try:
            legs_text = NONDEFAULT_TESTS_GATE.read_text(encoding="utf-8")
        except OSError as e:
            return [f"cannot read {NONDEFAULT_TESTS_GATE} ({e}), so `WZ_EXTENSION` is held to no leg"]
    legs = _test_leg_features(legs_text)
    findings: list[str] = []
    for pkg in sorted(WZ_EXTENSION):
        ext = set(WZ_EXTENSION[pkg])
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` names extension features in `WZ_EXTENSION` but has no `OFF_AXIS` row, "
                f"so the claim excuses nothing and is unread"
            )
            continue
        graded = set(FAMILY_GRADED.get(pkg, ()))
        row = set(OFF_AXIS[pkg][1])
        if ext & graded:
            findings.append(
                f"`{pkg}` holds {sorted(ext & graded)} in both `FAMILY_GRADED` and "
                f"`WZ_EXTENSION`, which answer different claims -- one fact, one place"
            )
        if graded | ext != row:
            findings.append(
                f"`{pkg}`'s `OFF_AXIS` row names {sorted(row)}, which is not the union of "
                f"`FAMILY_GRADED` {sorted(graded)} and `WZ_EXTENSION` {sorted(ext)}. A predicate "
                f"covering PART of a row leaves the rest excused by prose"
            )
        member = members.get(pkg)
        arm_features = (
            {f for _arm, fs in member.arms for f in fs.split(",") if f} if member else set()
        )
        for feat in sorted(ext & arm_features):
            findings.append(
                f"`{pkg}` / `{feat}` is an arm of upstream's surface, so it is graded against "
                f"that arm and belongs in `FAMILY_GRADED`, not among wz's own additions"
            )
        for feat in sorted(ext - legs.get(pkg, set())):
            findings.append(
                f"`{pkg}` / `{feat}` is a wz extension that no leg of "
                f"`scripts/lib/nondefault-tests-gate.sh` runs the package with, so the tests of "
                f"what it gates are compiled by no lane and run by none"
            )
    return findings


#: the `target_os = "..."` a platform-gated site must carry, in the SAME
#: attribute as the feature. The value is captured so a finding can name it.
PLATFORM_CFG = re.compile(r'target_os\s*=\s*"([a-z0-9_]+)"')


def platform_gated_findings(
    root: pathlib.Path, sites: dict[tuple[str, str], list[Shape]]
) -> list[str]:
    """R2294b — hold every `PLATFORM_GATED` row to the attribute in the source.

    The reason claims the feature's public surface is decided by the PLATFORM,
    which is why probing the feature would be probing a build this axis does
    not have. That is true only when every public item the feature gates
    carries a `target_os` in the same attribute, so this reads the attribute
    line rather than the reason.
    """
    findings: list[str] = []
    reached = 0
    for pkg in sorted(PLATFORM_GATED):
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` claims a platform gate in `PLATFORM_GATED` but has no "
                f"`OFF_AXIS` row, so the claim excuses nothing and is unread"
            )
            continue
        _why, row = OFF_AXIS[pkg]
        feats = set(PLATFORM_GATED[pkg])
        if feats != set(row):
            findings.append(
                f"`{pkg}`'s `OFF_AXIS` row names {sorted(row)} and "
                f"`PLATFORM_GATED` holds {sorted(feats)}. A predicate covering "
                f"PART of a row leaves the rest excused by prose while the row "
                f"reads as measured, which is worse than prose that admits "
                f"what it is"
            )
            continue
        for feat in sorted(feats):
            found = sites.get((pkg, feat), [])
            if not found:
                findings.append(
                    f"`{pkg}` / `{feat}` is excused as platform-gated and gates "
                    f"no public item at all, so the excuse is held to an empty "
                    f"population -- either the row belongs elsewhere or this "
                    f"read of the sites is wrong"
                )
                continue
            for shape in found:
                rel, ln = shape.where.rsplit(":", 1)
                path = root / rel
                if not path.is_file():
                    findings.append(f"`{shape.where}` no longer exists")
                    continue
                lines = path.read_text(encoding="utf-8", errors="replace").split("\n")
                # R2973 — the whole attribute: `target_os` is often on the
                # second line of one rustfmt wrapped.
                attr = attribute_span(lines, int(ln) - 1)[0]
                reached += 1
                platform = PLATFORM_CFG.search(attr)
                if not platform:
                    findings.append(
                        f"`{pkg}` / `{feat}` is excused because the platform "
                        f"decides its surface, but `{shape.where}` gates a "
                        f"public item on the FEATURE ALONE "
                        f"(`{attr.strip()[:70]}`) — on every target that item "
                        f"appears and disappears with the feature, which is "
                        f"exactly what this axis probes"
                    )
    # An excuse held to an empty population excuses everything, and here the
    # per-feature branch above already reports a row that reached nothing. This
    # is the whole-table twin: a table whose every row vanished would otherwise
    # report clean.
    if PLATFORM_GATED and reached == 0:
        findings.append(
            "no `PLATFORM_GATED` package has a single public-item site to hold "
            "its reason to, so this arm graded nothing while reporting clean"
        )
    return findings


def abi_contract_findings(root: pathlib.Path, sites: dict[tuple[str, str], list[Shape]]) -> list[str]:
    """R2260 — hold every `ABI_CONTRACT` package's `OFF_AXIS` reason to the source.

    The reason claims the crate's feature-gated public surface is a C ABI. This
    reads every site that surface actually has and refuses anything a Rust
    caller could name.
    """
    findings: list[str] = []
    reached = 0
    for pkg in sorted(ABI_CONTRACT):
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` claims an ABI contract in `ABI_CONTRACT` but has no "
                f"`OFF_AXIS` row, so the claim excuses nothing and is unread"
            )
            continue
        _why, feats = OFF_AXIS[pkg]
        for feat in sorted(feats):
            for shape in sites.get((pkg, feat), []):
                rel, ln = shape.where.rsplit(":", 1)
                path = root / rel
                if not path.is_file():
                    findings.append(f"`{shape.where}` no longer exists")
                    continue
                lines = path.read_text(encoding="utf-8", errors="replace").split("\n")
                item = attached(lines, int(ln) - 1)
                if item is None:
                    findings.append(f"`{shape.where}` has no item after its attribute")
                    continue
                reached += 1
                mod = ABI_PUB_MOD.match(item)
                if mod:
                    why = abi_module_is_abi(root, rel, mod.group(1))
                    if why:
                        findings.append(
                            f"`{pkg}` / `{feat}` is excused as a C ABI contract, but {why} "
                            f"(`{shape.where}`)"
                        )
                    continue
                if ABI_PUB_FN.match(item):
                    stack = []
                    # R2973 — the stack starts after the attribute's LAST line;
                    # `int(ln)` is one past its first, which is inside it when it
                    # spans lines.
                    j = attribute_span(lines, int(ln) - 1)[1] + 1
                    while j < len(lines) and lines[j].strip().startswith("#["):
                        stack.append(lines[j])
                        j += 1
                    if not any("no_mangle" in a for a in stack):
                        findings.append(
                            f"`{pkg}` / `{feat}` is excused as a C ABI contract, but "
                            f"`{shape.where}` gates a strictly-`pub` fn with no "
                            f"`#[no_mangle]` — a Rust caller can name it"
                        )
                    continue
                if ABI_USE.match(item):
                    findings.append(
                        f"`{pkg}` / `{feat}` is excused as a C ABI contract, but "
                        f"`{shape.where}` gates a `pub use` — a re-export IS a Rust path"
                    )
                    continue
                call = ABI_MACRO_CALL.match(item)
                if call:
                    why = abi_macro_is_abi(root, rel, call.group(1))
                    if why:
                        findings.append(
                            f"`{pkg}` / `{feat}` is excused as a C ABI contract, but {why} "
                            f"(`{shape.where}`)"
                        )
                    continue
                if ABI_DECLARATION.match(item):
                    continue
                findings.append(
                    f"`{pkg}` / `{feat}` is excused as a C ABI contract, but "
                    f"`{shape.where}` gates an item shape this check does not know "
                    f"(`{item.strip()[:60]}`) — unclassified is RED, not a pass"
                )
    # An excuse held to an EMPTY population excuses everything. The packages in
    # `ABI_CONTRACT` are there because they gate a public surface; a run that
    # reached none of it has measured nothing and must say so.
    if ABI_CONTRACT and reached == 0:
        findings.append(
            "no `ABI_CONTRACT` package has a single public-item site to hold its "
            "reason to, so this arm graded nothing while reporting clean"
        )
    return findings


def test_only_reach_findings(
    graph: tuple[dict[str, list[Dep]], set[str], set[str]] | None = None,
) -> list[str]:
    """R2266 — hold every `TEST_ONLY_REACH` row to the dependency graph.

    `graph` is injectable so the selftest can drive the FAIL paths the real
    tree cannot produce while it is clean, which is the half of any check here
    that nobody would otherwise exercise.
    """
    into, libs, unpublishable = graph if graph is not None else dep_graph()
    findings: list[str] = []
    examined = 0
    for pkg in sorted(TEST_ONLY_REACH):
        pinned = set(TEST_ONLY_REACH[pkg])
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` pins a test-only closure in `TEST_ONLY_REACH` but has "
                f"no `OFF_AXIS` row, so the claim excuses nothing and is unread"
            )
            continue
        if pkg not in libs:
            findings.append(
                f"`{pkg}` is excused as a test-support LIBRARY and has no "
                f"library target, so there is no public Rust surface for this "
                f"row to be about"
            )
            continue
        if pkg not in unpublishable:
            findings.append(
                f"`{pkg}` is excused because its consumers are this "
                f"workspace's own test targets, and its manifest does not say "
                f"`publish = false` -- a registry consumer outside this "
                f"workspace would be one this row never counted"
            )
        reach = reach_of(pkg, into, libs)
        examined += reach.edges
        if reach.edges == 0:
            findings.append(
                f"`{pkg}` is excused as test-support and NO workspace package "
                f"consumes it, by any kind of edge. An excuse held to an empty "
                f"population excuses everything: either something depends on "
                f"it and this walk is wrong, or the crate is dead and the row "
                f"is about nothing"
            )
        for subject, consumer, kind in sorted(reach.other):
            if kind == "dev":
                continue
            findings.append(
                f"`{consumer}` consumes `{subject}` as a `{kind}`-dependency, "
                f"and `{pkg}`'s row is excused on the claim that only test "
                f"targets name it. A build script is not a test target"
            )
        grew = reach.libs - pinned
        shrank = pinned - reach.libs
        for name in sorted(grew):
            findings.append(
                f"`{name}` is a workspace LIBRARY that now reaches `{pkg}` "
                f"through non-dev dependency edges, and `TEST_ONLY_REACH` does "
                f"not list it. A library is exactly the shape whose public "
                f"paths a Rust consumer names, so either the pin grows with a "
                f"reason or the row leaves this table"
            )
        for name in sorted(shrank):
            findings.append(
                f"`TEST_ONLY_REACH` pins `{name}` in `{pkg}`'s closure and no "
                f"chain of non-dev edges reaches it any more. A pin that "
                f"outlives its subject reports a closure nobody has; delete "
                f"the name in the commit that deleted the edge"
            )
    if TEST_ONLY_REACH and examined == 0:
        findings.append(
            "no `TEST_ONLY_REACH` package has a single workspace dependency "
            "edge to hold its reason to, so this arm graded nothing while "
            "reporting clean"
        )
    # THE RESIDUE, DERIVED. Every `OFF_AXIS` row is measured by one of the
    # predicates or declared prose-only; a row in neither is unclassified, and
    # unclassified is RED here for the same reason it is in `classify`.
    measured = (
        set(ABI_CONTRACT)
        | set(TEST_ONLY_REACH)
        | set(TEST_ONLY_FEATURE)
        | set(PLATFORM_GATED)
        | set(FACADE_ONLY)
        | set(AXIS_REACHABLE)
        | set(FAMILY_GRADED)
    )
    for pkg in sorted(set(OFF_AXIS) - measured - PROSE_ONLY):
        findings.append(
            f"`{pkg}` has an `OFF_AXIS` row and is in neither predicate table "
            f"nor `PROSE_ONLY`. A row nothing measures and nothing admits to "
            f"be prose is an escape hatch from the derivation it sits beside "
            f"-- name it in `PROSE_ONLY` with item 606, or measure it"
        )
    for pkg in sorted(measured & PROSE_ONLY):
        findings.append(
            f"`{pkg}` is held to a predicate AND declared prose-only, and "
            f"those cannot both be true -- one fact, one place"
        )
    for pkg in sorted(PROSE_ONLY - set(OFF_AXIS)):
        findings.append(
            f"`{pkg}` is declared prose-only and has no `OFF_AXIS` row, so the "
            f"residue it reports is work nobody has. Delete the name"
        )
    tables = (
        ABI_CONTRACT,
        TEST_ONLY_REACH,
        TEST_ONLY_FEATURE,
        PLATFORM_GATED,
        FACADE_ONLY,
        AXIS_REACHABLE,
        FAMILY_GRADED,
    )
    for i, first in enumerate(tables):
        for second in tables[i + 1 :]:
            for pkg in sorted(set(first) & set(second)):
                findings.append(
                    f"`{pkg}` is held to two predicate tables, and each was "
                    f"written for a different kind of claim -- pick the one "
                    f"its row makes"
                )
    return findings


def test_only_feature_findings(
    graph: tuple[dict[str, list[Dep]], set[str], set[str]] | None = None,
    defs: dict[str, dict[str, list[str]]] | None = None,
) -> list[str]:
    """R2266 — hold every `TEST_ONLY_FEATURE` row to the graph AND the feature
    tables. Both inputs are injectable, for the reason the sibling arm gives.
    """
    into, _libs, unpublishable = graph if graph is not None else dep_graph()
    tables = defs if defs is not None else feature_defs()
    findings: list[str] = []
    examined = 0
    for pkg in sorted(TEST_ONLY_FEATURE):
        feats = set(TEST_ONLY_FEATURE[pkg])
        if pkg not in OFF_AXIS:
            findings.append(
                f"`{pkg}` names test-only features in `TEST_ONLY_FEATURE` but "
                f"has no `OFF_AXIS` row, so the claim excuses nothing and is "
                f"unread"
            )
            continue
        _why, row = OFF_AXIS[pkg]
        if feats != set(row):
            findings.append(
                f"`{pkg}`'s `OFF_AXIS` row names {sorted(row)} and "
                f"`TEST_ONLY_FEATURE` holds {sorted(feats)}. A predicate "
                f"covering PART of a row leaves the rest excused by prose "
                f"while the row reads as measured, which is worse than prose "
                f"that admits what it is"
            )
            continue
        if pkg not in unpublishable:
            findings.append(
                f"`{pkg}` has a test-only feature row and its manifest does "
                f"not say `publish = false`, so a registry consumer could "
                f"enable that feature from outside this workspace"
            )
        for feat in sorted(feats):
            enabling = [d for d in into.get(pkg, []) if feat in d.features]
            examined += len(enabling)
            if not enabling:
                findings.append(
                    f"nothing in this workspace turns `{pkg}`'s `{feat}` on, "
                    f"so the claim that only test targets do is held to an "
                    f"empty population -- either the feature is dead or this "
                    f"read of the edges is wrong"
                )
            for dep in sorted(enabling):
                if dep.kind != "dev":
                    findings.append(
                        f"`{dep.consumer}` turns `{pkg}`'s `{feat}` on through "
                        f"a `{dep.kind}` edge, and the row is excused on the "
                        f"claim that only test targets enable it"
                    )
            for other_pkg, table in sorted(tables.items()):
                for other_feat, enables in sorted(table.items()):
                    if other_pkg == pkg and other_feat == feat:
                        continue
                    for token in enables:
                        base = token.split("?/")[0].split("/")[0]
                        base = base[4:] if base.startswith("dep:") else base
                        named = token.split("/", 1)[1] if "/" in token else token
                        if (base == pkg or other_pkg == pkg) and named == feat:
                            findings.append(
                                f"`{other_pkg}`'s `{other_feat}` feature "
                                f"enables `{pkg}`'s `{feat}` (`{token}`), so "
                                f"an edge that never names `{feat}` can still "
                                f"turn it on. A check that only read edges "
                                f"would call this unreachable"
                            )
    if TEST_ONLY_FEATURE and examined == 0:
        findings.append(
            "no `TEST_ONLY_FEATURE` row has a single edge enabling it, so this "
            "arm graded nothing while reporting clean"
        )
    return findings


def defer_findings(sites: dict[tuple[str, str], list[Shape]]) -> list[str]:
    """R2207 — hold every `DEFERRED` reason to what its marker obliges.

    See `DEFER_POLICY` for the vocabulary and why prose alone was not enough.
    Only pairs the scan actually found sites for are judged: a name whose sites
    have gone is a different finding, already raised above, and reporting both
    for one edit would say the same thing twice.
    """
    out: list[str] = []
    for pkg, feats in sorted(fgd.DEFERRED.items()):
        for feat, why in sorted(feats.items()):
            marks = DEFER_MARKER.findall(why)
            if len(marks) != 1 or marks[0] not in DEFER_POLICY:
                out.append(
                    f"`{pkg}` / `{feat}` is deferred with a reason carrying "
                    f"{'no' if not marks else 'the'} `@defer` marker"
                    f"{'' if not marks else ' ' + repr(marks)}. Exactly one is "
                    f"required, from {DEFER_POLICY}: a waiting-list reason "
                    f"nothing can check is the escape hatch this file refuses "
                    f"one table up."
                )
                continue
            found = sites.get((pkg, feat))
            if not found:
                continue
            word = marks[0]
            if word == "compound-cfg":
                simple = [s for s in found if not s.compound]
                if simple:
                    out.append(
                        f"`{pkg}` / `{feat}` is deferred as `compound-cfg` -- "
                        f"every public item it gates behind an `any`/`all`/"
                        f"`not`, which rustc cannot name a feature for. It has "
                        f"{len(simple)} site(s) under a SIMPLE cfg "
                        f"({', '.join(s.where for s in simple[:3])}), and one "
                        f"of those can carry the probe."
                    )
            elif word == "impl-method":
                simple = [s for s in found if not s.compound]
                bare = [s for s in simple if s.column == 0]
                if bare:
                    out.append(
                        f"`{pkg}` / `{feat}` is deferred as `impl-method` -- "
                        f"reachable only as `Type::name`, which removing makes "
                        f"an E0599 rather than the E0432/E0433 this axis "
                        f"adjudicates. It has {len(bare)} MODULE-LEVEL site(s) "
                        f"under a simple cfg "
                        f"({', '.join(s.where for s in bare[:3])}), which is "
                        f"the shape the axis probes."
                    )
                elif not simple:
                    # The POSITIVE half. Without it this arm passes any feature
                    # whose every site is compound, because such a feature has
                    # no simple site at column zero either -- so `impl-method`
                    # would report clean on precisely the input `compound-cfg`
                    # is the word for. See `DEFER_POLICY`.
                    out.append(
                        f"`{pkg}` / `{feat}` is deferred as `impl-method` -- "
                        f"reachable only as `Type::name` -- and it has no "
                        f"public-item site under a SIMPLE cfg at all: all "
                        f"{len(found)} are compound "
                        f"({', '.join(s.where for s in found[:3])}). rustc "
                        f"names no feature for those, so the word that is true "
                        f"here is `compound-cfg`; `impl-method` claims a shape "
                        f"the sites do not show."
                    )
            elif word == "cfg-not-twin" and feat not in negated_in(pkg):
                out.append(
                    f"`{pkg}` / `{feat}` is deferred as `cfg-not-twin` -- an "
                    f"implementation swap with no resolution error to "
                    f"annotate -- and no `cfg(not(feature = \"{feat}\"))` "
                    f"occurs in that package. The twin the reason turns on is "
                    f"not there."
                )
    return out


def check() -> int:
    dirs, nondefault = workspace()
    files = subprocess.run(
        ["git", "ls-files", "crates"], cwd=ROOT, capture_output=True, text=True
    ).stdout.split()
    counts, denom, unclassified, sites = scan(ROOT, files, dirs, nondefault)

    findings: list[str] = []

    total_sites = sum(counts.values())
    if total_sites == 0:
        print(
            "feature-public-surface: FAIL -- no `#[cfg(feature = ...)]` site in "
            "this workspace, so every arm below would report clean over an "
            "empty population"
        )
        return 1
    if not denom:
        print(
            "feature-public-surface: FAIL -- no non-default feature gates a "
            "public item, which would make the diagnostic axis's coverage a "
            "fraction with no denominator. If that is genuinely true now, this "
            "floor comes down in the same commit that made it true."
        )
        return 1

    seen_paths = {rel for rel, _line, _what in unclassified}
    for rel, line, what in unclassified:
        if rel not in UNCLASSIFIED_DECLARED:
            findings.append(
                f"{rel}:{line}: a `#[cfg(feature = ...)]` whose item this gate "
                f"cannot classify -- it is attached to `{what}`. Unclassified "
                f"is not a pass: it decides whether the feature belongs in the "
                f"denominator, so either the shape belongs in `classify`, or "
                f"the file belongs in `UNCLASSIFIED_DECLARED` with the reason."
            )
    for rel, why in sorted(UNCLASSIFIED_DECLARED.items()):
        if rel not in seen_paths:
            findings.append(
                f"{rel}: declared to hold an unclassifiable site ({why}) and it "
                f"no longer does. A declaration that outlives its subject is a "
                f"permission slip nobody re-reads; delete the entry."
            )

    probed, declared, unprobed = probed_pairs(), declared_pairs(), unprobed_pairs()
    accounted = probed | declared | unprobed
    for pkg in sorted(set(OFF_AXIS) & set(fgd.AXIS)):
        findings.append(
            f"`{pkg}` is on the diagnostic axis AND still listed as off it. "
            f"Joining the axis forces a decision on every one of that "
            f"package's non-default features over there, so the whole-package "
            f"row here has to go -- one fact, one place."
        )
    for pkg, feat in sorted(denom - accounted):
        findings.append(
            f"`{pkg}` / `{feat}` is a non-default feature gating a public item "
            f"and nothing says what is being done about it. If its package is "
            f"on the diagnostic axis, give it a probe, a `NO_PUBLIC_PATH` "
            f"entry or a `DEFERRED` row there; if it is not, name the feature "
            f"in this file's `OFF_AXIS` row for that package -- the population "
            f"must not be able to grow in silence, which is the whole of item "
            f"532."
        )
    for pkg, feat in sorted(unprobed - denom):
        findings.append(
            f"`{pkg}` / `{feat}` is listed as an unprobed public-surface "
            f"feature and no `#[cfg]` in that package attaches it to a public "
            f"item any more. Delete the name: a waiting list that keeps names "
            f"nothing is waiting for reports work that does not exist."
        )
    # THE OTHER DIRECTION ON `NO_PUBLIC_PATH`, and it is the one that stops a
    # reason-string table being an escape hatch: the diagnostic axis accepts
    # "this gates no public path" as a decision, and nothing over there can
    # check it. Here it is a DERIVED claim, and a false one fails.
    for pkg, feat in sorted(declared & denom):
        findings.append(
            f"`{pkg}` / `{feat}` is declared to gate no public path, and this "
            f"scan finds a `#[cfg]` in that package attaching it to a publicly "
            f"visible item. A declaration is not a decision the derivation has "
            f"to accept: probe it, defer it with a reason, or correct the "
            f"claim."
        )
    overlap = (probed | declared) & unprobed
    for pkg, feat in sorted(overlap):
        findings.append(
            f"`{pkg}` / `{feat}` is both handled by the diagnostic axis and "
            f"listed as unprobed, and those cannot both be true"
        )
    findings.extend(defer_findings(sites))
    findings.extend(abi_contract_findings(ROOT, sites))
    findings.extend(platform_gated_findings(ROOT, sites))
    findings.extend(facade_only_findings())
    findings.extend(axis_reachable_findings(sites=sites))
    findings.extend(family_graded_findings())
    findings.extend(wz_extension_findings())
    findings.extend(test_only_reach_findings())
    findings.extend(test_only_feature_findings())

    if findings:
        print(f"feature-public-surface: FAIL -- {len(findings)} finding(s)")
        for f in findings:
            print(f"  {f}")
        return 1

    nd_total = sum(len(v) for v in nondefault.values())
    deferred_on_axis = {
        (pkg, f) for pkg, feats in fgd.DEFERRED.items() for f in feats
    }
    print(
        f"  feature-public-surface: {total_sites} `#[cfg(feature)]` site(s) all "
        f"classified; of {nd_total} non-default feature(s) in this workspace, "
        f"{len(denom)} gate a public item -- "
        f"{len(denom & probed)} probed, {len(denom & declared)} declared to "
        f"gate no public path, {len(denom & deferred_on_axis)} deferred on the "
        f"axis, {len(denom & unprobed) - len(denom & deferred_on_axis)} in "
        f"{len(OFF_AXIS)} package(s) the axis has not taken"
    )
    # The residue of item 606, DERIVED. It used to be a number in a comment,
    # and that number was wrong by two for as long as it stood.
    print(
        f"    off-axis reasons: {len(set(ABI_CONTRACT) & set(OFF_AXIS))} held to "
        f"`ABI_CONTRACT`, {len(set(TEST_ONLY_REACH) & set(OFF_AXIS))} to "
        f"`TEST_ONLY_REACH`, {len(set(TEST_ONLY_FEATURE) & set(OFF_AXIS))} to "
        f"`TEST_ONLY_FEATURE`, {len(set(PLATFORM_GATED) & set(OFF_AXIS))} to "
        f"`PLATFORM_GATED`, {len(set(FACADE_ONLY) & set(OFF_AXIS))} to "
        f"`FACADE_ONLY`, {len(set(AXIS_REACHABLE) & set(OFF_AXIS))} to "
        f"`AXIS_REACHABLE`, {len(set(FAMILY_GRADED) & set(OFF_AXIS))} to "
        f"`FAMILY_GRADED`, {len(PROSE_ONLY)} still prose (item 606)"
    )
    for kind in (
        "public-item",
        "macro-invocation",
        "restricted-item",
        "private-item",
        "not-an-item",
    ):
        print(f"    {counts[kind]:5}  {kind}")
    return 0


# ASSEMBLED, NEVER SPELLED. The production scan reads `crates/**`, not this
# file, so a fixture here could not be mistaken for a real site -- but the
# sibling gates in this directory learned the same lesson the expensive way and
# the habit costs nothing.
_ATTR = "#[cfg(fea" + 'ture = "{f}")]'


def _fixture() -> dict[str, str]:
    """One file per class, plus the shapes an earlier scanner got WRONG."""
    a = _ATTR.format(f="alpha")
    b = _ATTR.format(f="beta")

    return {
        "demo/src/pub_item.rs": f"{a}\npub fn reach() {{}}\n",
        "demo/src/macro_item.rs": f"{b}\nmake_public_thing!(one, two);\n",
        "demo/src/restricted.rs": f"{a}\npub(crate) fn hidden() {{}}\n",
        "demo/src/private.rs": f"{a}\nfn internal() {{}}\n",
        "demo/src/expr.rs": f"fn f() {{\n    {a}\n    let x = 1;\n}}\n",
        "demo/src/field.rs": f"pub struct S {{\n    {a}\n    pub n: usize,\n}}\n",
        # an assertion is a macro call and must NOT reach the denominator
        "demo/src/assertion.rs": f"fn t() {{\n    {a}\n    assert!(true);\n}}\n",
        # a build guard expands to an error, never to an item
        "demo/src/guard.rs": f"{a}\ncompile_error!(\"needs a companion\");\n",
        # a long attribute stack: the item is several lines down, and a bounded
        # window reported these as having no following line at all
        "demo/src/stacked.rs": (
            f"{a}\n#[allow(dead_code)]\n// a comment\n\npub struct Late;\n"
        ),
        # attached to nothing this gate can name
        "demo/src/weird.rs": f"{a}\n@@@ not rust @@@\n",
        # R2972 — an attribute sharing its line with its item (a gated
        # parameter). The item is `gated: u8`, NOT the public fn on the next
        # line, which a reader of the next line would count as public.
        "demo/src/inline.rs": f"{a} gated: u8,\npub fn after() {{}}\n",
        # R2973 — the shapes the scan could not READ. Every one below has its
        # `feature = ...` on a line the old first-line reading never looked at,
        # or is an item shape `classify` had no word for.
        #
        # an `all(..)` rustfmt wraps: `feature` is on the SECOND line
        "demo/src/wrapped.rs": (
            '#[cfg(all(\n    feature = "alpha",\n    unix\n))]\npub fn wrapped() {}\n'
        ),
        # a comment between two arms, with a `]` in it and one in a string, which
        # must neither end the attribute early nor be read as a feature
        "demo/src/commented.rs": (
            '#[cfg(all(\n    feature = "alpha", // note ]\n    not(target_os = "a]b")\n))]\n'
            "pub fn commented() {}\n"
        ),
        # a WRAPPED attribute in the stack: its continuation lines are not items
        # (`feature = "beta",` is what the old reader returned as the item), and
        # the site itself is a `cfg_attr`, i.e. no gate
        "demo/src/wrapped_stack.rs": (
            f'{a}\n#[cfg_attr(\n    feature = "beta",\n    derive(Debug)\n)]\n'
            "pub struct Late2;\n"
        ),
        # a `cfg_attr` derive: the item is there whichever way the feature goes
        "demo/src/cfg_attr.rs": '#[cfg_attr(feature = "beta", derive(Debug))]\npub struct D;\n',
        # `macro_rules!` is followed by a space, so `\b` after the keyword list
        # never matched it
        "demo/src/macro_rules.rs": f"{b}\nmacro_rules! helper {{\n    () => {{}};\n}}\n",
        # a gated `mut` parameter
        "demo/src/param.rs": f"fn f(\n    {a}\n    mut n: u8,\n) {{}}\n",
        # a statement that calls a method on a macro's value: an expression, as
        # `f(x).write(v);` is, and no item a feature could take away
        "demo/src/macro_value.rs": (
            f"fn f() {{\n    {b}\n    addr_of_mut!((*at).x).write(None);\n}}\n"
        ),
    }


def axis_reachable_selftest() -> int:
    """R2297 — drive `axis_reachable_findings` through every way it refuses.

    The CONTROL is a row the derivation covers entirely, and it is what makes
    the rest a measurement: refusing it would refuse the shape the excuse is
    for. The sharpest refusal is the STALE one — the axis taking the package is
    the event that makes this excuse false, and nothing else would notice.
    """
    pkg, crate = "demo", "demo_crate"
    real_row, real_ar = OFF_AXIS.get(pkg), dict(AXIS_REACHABLE)
    real_axis = pkg in fgd.AXIS
    AXIS_REACHABLE.clear()

    def named(_p: str) -> str | None:
        return crate

    def covers_all(_p: str, _c: str) -> dict[str, object]:
        return {"one": [], "two": []}

    def covers_some(_p: str, _c: str) -> dict[str, object]:
        return {"one": []}

    def covers_none(_p: str, _c: str) -> dict[str, object]:
        return {}

    # R2298 — the sites decide whether an unprobed feature is a gap. `two` has a
    # SIMPLE crate-root site, so the derivation missing it is a real gap;
    # `deferred_shape` has only a compound one and an `impl` one, which the
    # crate-root derivation cannot name and the axis defers for the packages it
    # took. Both shapes are here because the clause has to separate them.
    nameable = Shape(where="demo/src/lib.rs:1", compound=False, column=0)
    site_map = {
        (pkg, "one"): [nameable],
        (pkg, "two"): [nameable],
    }
    undeferrable = {
        (pkg, "one"): [nameable],
        (pkg, "two"): [
            Shape(where="demo/src/lib.rs:2", compound=True, column=0),
            Shape(where="demo/src/lib.rs:3", compound=False, column=4),
        ],
    }

    try:
        OFF_AXIS[pkg] = ("fixture", frozenset({"one", "two"}))
        AXIS_REACHABLE[pkg] = frozenset({"one", "two"})
        control = axis_reachable_findings(covers_all, site_map, named)
        gap = axis_reachable_findings(covers_some, site_map, named)
        # THE SECOND CONTROL: the same miss, but every site of the missed
        # feature is a shape the derivation could not have named. Must PASS.
        deferrable = axis_reachable_findings(covers_some, undeferrable, named)
        # A feature in the row that the SITE TABLE does not know at all.
        no_sites = axis_reachable_findings(
            covers_some, {(pkg, "one"): [nameable]}, named
        )
        empty = axis_reachable_findings(covers_none, site_map, named)
        # R2298b — the crate path is READ, not declared, so this case drives the
        # REAL reader over a cargo answer with no `demo` library in it, and a
        # row naming a package that is not in the tree must be refused rather
        # than skipped.
        no_crate = axis_reachable_findings(
            covers_all, site_map, lambda p: lib_crate_names(LIB_META_FIXTURE).get(p)
        )
        OFF_AXIS[pkg] = ("fixture", frozenset({"one", "two", "three"}))
        partial = axis_reachable_findings(covers_all, site_map, named)
        del OFF_AXIS[pkg]
        orphan = axis_reachable_findings(covers_all, site_map, named)
        # THE STALE CASE: the axis took the package, so the excuse is spent.
        OFF_AXIS[pkg] = ("fixture", frozenset({"one", "two"}))
        fgd.AXIS[pkg] = crate
        stale = axis_reachable_findings(covers_all, site_map, named)
    finally:
        OFF_AXIS.pop(pkg, None)
        if not real_axis:
            fgd.AXIS.pop(pkg, None)
        if real_row is not None:
            OFF_AXIS[pkg] = real_row
        AXIS_REACHABLE.clear()
        AXIS_REACHABLE.update(real_ar)

    # A twin is read off the site's own file: the same name under `not(feature = ..)` is one;
    # the same name under another feature's negation, or a name defined once, is not.
    with tempfile.TemporaryDirectory() as tmp:
        twin_root = pathlib.Path(tmp)
        (twin_root / "lib.rs").write_text(
            '#[cfg(feature = "x")]\npub type Rx = A;\n'
            '#[cfg(not(feature = "x"))]\npub type Rx = B;\n'
            '#[cfg(feature = "x")]\npub type Tx = A;\n'
            '#[cfg(not(feature = "y"))]\npub type Tx = B;\n'
            '#[cfg(feature = "x")]\npub fn lone() {}\n',
            encoding="utf-8",
        )
        twin = has_not_twin("lib.rs:1", "x", twin_root)
        other_feature = has_not_twin("lib.rs:5", "x", twin_root)
        lone = has_not_twin("lib.rs:9", "x", twin_root)

    checks = (
        (twin, "an item defined again under `cfg(not(feature = ..))` is a twin"),
        (not other_feature, "a negation of ANOTHER feature makes no twin of this one"),
        (not lone, "an item with no negated definition is no twin"),
        (not control, "the CONTROL -- a row the derivation covers entirely -- "
                      "must PASS, or the predicate refuses the shape the excuse "
                      "is for"),
        (any("SIMPLE crate-root site" in f for f in gap),
         "a feature the derivation missed while it HAS a simple crate-root "
         "site is a real gap and must be reported"),
        (not deferrable,
         "the SECOND CONTROL -- the same miss, on a feature whose every site is "
         "compound or nested -- must PASS. The crate-root derivation cannot "
         "name those shapes at all, and refusing them would make this clause "
         "demand a probe nobody could write"),
        (any("gates\nno public item" in f or "gates no public item at all" in f
             for f in no_sites),
         "a row feature the SITE TABLE does not know was graded against "
         "nothing, and that must be reported rather than pass"),
        (any("SIMPLE crate-root site" in f for f in empty),
         "a derivation that produces NOTHING while the sites ARE nameable is a "
         "row the axis cannot in fact reach, and must FAIL rather than pass"),
        (any("does not exist" in f for f in no_crate),
         "a row naming a package with no library in the tree cannot have its "
         "crate path read, and must be reported rather than skipped"),
        (any("PART of a row" in f for f in partial),
         "a predicate covering part of a row must be reported"),
        (any("has no `OFF_AXIS` row" in f for f in orphan),
         "an `AXIS_REACHABLE` entry whose package has no row excuses nothing"),
        (any("The row is stale" in f for f in stale),
         "the axis TAKING the package is what makes this excuse false, and "
         "nothing else in this file would notice"),
    )
    for ok, why in checks:
        if not ok:
            print(f"feature-public-surface: SELFTEST FAIL -- {why}")
            return 1
    return lib_crate_names_selftest()


#: A cargo answer in the shape `cargo metadata --format-version 1` gives it,
#: holding each spelling the line-by-line manifest reader could not see.
LIB_META_FIXTURE: dict = {
    "packages": [
        {"name": "wz-plain", "targets": [{"name": "wz_plain", "kind": ["lib"]}]},
        # A `[lib] name` that differs from the package, as a multi-line or
        # workspace-inherited spelling resolves to.
        {"name": "wz-renamed", "targets": [{"name": "renamed_core", "kind": ["lib"]}]},
        {
            "name": "wz-capi",
            "targets": [
                {"name": "wz-capi", "kind": ["bin"]},
                {"name": "wz_capi", "kind": ["cdylib", "rlib"]},
            ],
        },
        {"name": "wz-macros", "targets": [{"name": "wz_macros", "kind": ["proc-macro"]}]},
        {"name": "wz-tool", "targets": [{"name": "wz-tool", "kind": ["bin"]}]},
    ]
}


def lib_crate_names_selftest() -> int:
    """Open-debt item 629 -- the crate path is cargo's, in each shape it takes."""
    got = lib_crate_names(LIB_META_FIXTURE)
    want = {
        "wz-plain": "wz_plain",
        "wz-renamed": "renamed_core",
        "wz-capi": "wz_capi",
        "wz-macros": "wz_macros",
    }
    if got != want:
        print(
            f"feature-public-surface: SELFTEST FAIL -- lib_crate_names read "
            f"{got}, cargo's answer says {want}. A renamed library must keep its "
            f"own name and a binary-only package must be absent"
        )
        return 1
    try:
        lib_crate_names({"packages": [LIB_META_FIXTURE["packages"][-1]]})
    except RuntimeError:
        return 0
    print(
        "feature-public-surface: SELFTEST FAIL -- a cargo answer with no library "
        "package was read as an empty map, so every row would be refused for nothing"
    )
    return 1


def facade_only_selftest() -> int:
    """R2296 — drive `facade_only_findings` through every way it refuses.

    The CONTROL is the first case and it is what makes the rest a measurement:
    a package the facade alone consumes, whose facade row pulls it in, must
    PASS. Refusing that would refuse the shape the row is excused for.
    """
    pkg, other = "demo", "demo-other"
    libs: set[str] = set()
    unpub: set[str] = set()
    row = ("fixture", frozenset({"feat"}))
    good_defs = {FACADE: {"take-demo": [f"dep:{pkg}"]}}
    real_off_pkg, real_off_facade = OFF_AXIS.get(pkg), OFF_AXIS.get(FACADE)
    # The REAL rows are lifted out for the duration: the injected graph knows
    # only the fixture, so leaving a production row in the table would grade it
    # against a graph that does not contain it and report an empty population
    # for a package the workspace really does consume.
    real_fo = dict(FACADE_ONLY)
    real_so = dict(SELECTOR_ONLY_EDGE)
    FACADE_ONLY.clear()
    SELECTOR_ONLY_EDGE.clear()
    only ={pkg: [Dep(FACADE, "normal", frozenset())]}
    two = {pkg: [Dep(FACADE, "normal", frozenset()), Dep(other, "normal", frozenset())]}
    try:
        OFF_AXIS[pkg] = row
        OFF_AXIS[FACADE] = ("fixture facade", frozenset({"take-demo"}))
        FACADE_ONLY[pkg] = frozenset({"feat"})
        control = facade_only_findings((only, libs, unpub), good_defs)
        second = facade_only_findings((two, libs, unpub), good_defs)
        empty = facade_only_findings(({}, libs, unpub), good_defs)
        # the facade row exists but names no feature that pulls this dep in
        wrong_row = facade_only_findings((only, libs, unpub), {FACADE: {"take-demo": []}})
        # the predicate covers only part of the row
        OFF_AXIS[pkg] = ("fixture", frozenset({"feat", "another"}))
        partial = facade_only_findings((only, libs, unpub), good_defs)
        # the package has no `OFF_AXIS` row at all
        del OFF_AXIS[pkg]
        orphan = facade_only_findings((only, libs, unpub), good_defs)
        # the facade itself has no row, so the excuse forwards to nothing
        OFF_AXIS[pkg] = row
        del OFF_AXIS[FACADE]
        no_facade = facade_only_findings((only, libs, unpub), good_defs)
        # S9c -- a second consumer that only turns features on is excused while its
        # source never names the crate, and refused the moment it does (or when the
        # entry has no edge behind it).
        OFF_AXIS[FACADE] = ("fixture facade", frozenset({"take-demo"}))
        SELECTOR_ONLY_EDGE.clear()
        SELECTOR_ONLY_EDGE[pkg] = frozenset({other})
        selector_control = facade_only_findings(
            (two, libs, unpub), good_defs, naming=lambda _c, _p: []
        )
        selector_names = facade_only_findings(
            (two, libs, unpub), good_defs, naming=lambda _c, _p: ["demo-other/src/lib.rs"]
        )
        SELECTOR_ONLY_EDGE[pkg] = frozenset({"ghost"})
        selector_stale = facade_only_findings(
            (only, libs, unpub), good_defs, naming=lambda _c, _p: []
        )
    finally:
        OFF_AXIS.pop(pkg, None)
        OFF_AXIS.pop(FACADE, None)
        SELECTOR_ONLY_EDGE.clear()
        SELECTOR_ONLY_EDGE.update(real_so)
        FACADE_ONLY.clear()
        FACADE_ONLY.update(real_fo)
        if real_off_pkg is not None:
            OFF_AXIS[pkg] = real_off_pkg
        if real_off_facade is not None:
            OFF_AXIS[FACADE] = real_off_facade

    checks = (
        (not control, "the CONTROL -- facade-only reach with a row that pulls "
                      "the dep in -- must PASS, or the predicate refuses the "
                      "very shape the excuse is for"),
        (any("also depend on it" in f for f in second),
         "a second consumer must be reported"),
        (any("empty population" in f for f in empty),
         "a package nothing consumes satisfies the claim vacuously and must FAIL"),
        (any("coincidence of\nnames" in f or "coincidence of" in f for f in wrong_row),
         "a facade row that pulls no `dep:` in is not a route and must be reported"),
        (any("PART of a row" in f for f in partial),
         "a predicate covering part of a row must be reported"),
        (any("has no `OFF_AXIS` row" in f for f in orphan),
         "a `FACADE_ONLY` entry whose package has no row excuses nothing"),
        (any("points at nothing" in f for f in no_facade),
         "an excuse forwarded to a facade with no row must be reported"),
        (not selector_control,
         "a second consumer listed as selector-only whose source never names the "
         "crate must PASS, or the entry excuses nothing it was written for"),
        (any("names the crate in code" in f for f in selector_names),
         "a selector-only consumer that names the crate in code must be reported"),
        (any("excuses nothing and is unread" in f for f in selector_stale),
         "a selector-only entry with no edge behind it must be reported"),
    )
    for ok, why in checks:
        if not ok:
            print(f"feature-public-surface: SELFTEST FAIL -- {why}")
            return 1
    return 0


def family_graded_selftest() -> int:
    """R3494 -- drive `family_graded_findings` through every way it refuses.

    The CONTROL is first: a member split per arm, whose row names one arm feature and one feature the
    differential workspace enables, must PASS, or the predicate refuses the shape it is written for.
    """

    class Fixture(typing.NamedTuple):
        split_wz: bool
        arms: tuple[tuple[str, str], ...]

    pkg = "demo-family"
    member = Fixture(True, (("default", ""), ("unstable", "unstable")))
    manifest = (
        'wz_demo = { package = "demo-family", path = "../../crates/wz-demo", '
        'features = ["unstable", "internal"] }\n'
    )
    row = ("fixture", frozenset({"unstable", "internal"}))
    real_off, real_graded = OFF_AXIS.get(pkg), dict(FAMILY_GRADED)
    FAMILY_GRADED.clear()
    try:
        OFF_AXIS[pkg] = row
        FAMILY_GRADED[pkg] = frozenset({"unstable", "internal"})
        control = family_graded_findings({pkg: member}, manifest)
        # a feature that is no arm and that nothing enables
        OFF_AXIS[pkg] = ("fixture", frozenset({"unstable", "internal", "orphan"}))
        FAMILY_GRADED[pkg] = frozenset({"unstable", "internal", "orphan"})
        ungraded = family_graded_findings({pkg: member}, manifest)
        # the table covers only part of the row
        FAMILY_GRADED[pkg] = frozenset({"unstable"})
        partial = family_graded_findings({pkg: member}, manifest)
        OFF_AXIS[pkg] = row
        FAMILY_GRADED[pkg] = frozenset({"unstable", "internal"})
        # the package is not a member, or is a member whose surface is not split per arm
        not_member = family_graded_findings({}, manifest)
        unsplit = family_graded_findings({pkg: Fixture(False, member.arms)}, manifest)
        # the differential workspace has no line for it, or does not enable the feature
        no_line = family_graded_findings({pkg: member}, "other = { path = \"x\" }\n")
        not_enabled = family_graded_findings(
            {pkg: member},
            'wz_demo = { package = "demo-family", path = "x", features = ["unstable"] }\n',
        )
        # the package has no row
        del OFF_AXIS[pkg]
        orphan = family_graded_findings({pkg: member}, manifest)
    finally:
        OFF_AXIS.pop(pkg, None)
        FAMILY_GRADED.clear()
        FAMILY_GRADED.update(real_graded)
        if real_off is not None:
            OFF_AXIS[pkg] = real_off

    checks = (
        (not control, "the CONTROL -- an arm feature and an exercised one -- must PASS"),
        (any("nothing grades what it gates" in f for f in ungraded),
         "a feature that is no arm and that nothing enables must be reported"),
        (any("PART of a row" in f for f in partial),
         "a predicate covering part of a row must be reported"),
        (any("not a member" in f for f in not_member),
         "a package that is not a member of the surface gate must be reported"),
        (any("not a member" in f for f in unsplit),
         "a member whose surface is not split per arm must be reported"),
        (any("no dependency line" in f for f in no_line),
         "a package the differential workspace does not depend on must be reported"),
        (any("`internal`" in f for f in not_enabled),
         "a feature the differential workspace does not enable must be reported"),
        (any("has no `OFF_AXIS` row" in f for f in orphan),
         "a `FAMILY_GRADED` entry whose package has no row excuses nothing"),
    )
    for ok, why in checks:
        if not ok:
            print(f"feature-public-surface: SELFTEST FAIL -- {why}")
            return 1
    return 0


def wz_extension_selftest() -> int:
    """Drive `wz_extension_findings` through every way it refuses. The CONTROL is a row that is
    the union of a graded arm and an extension a leg runs, which must PASS: a predicate that
    refused it would refuse the shape it is written for."""

    class Fixture(typing.NamedTuple):
        arms: tuple[tuple[str, str], ...]

    pkg = "demo-family"
    member = Fixture((("default", ""), ("unstable", "unstable")))
    legs = '    "demo-family|hook|own-switch,other|"\n    "demo-family|hook|a,\\\n      b|x"\n'
    saved = (OFF_AXIS.get(pkg), dict(FAMILY_GRADED), dict(WZ_EXTENSION))
    try:
        OFF_AXIS[pkg] = ("fixture", frozenset({"unstable", "own-switch"}))
        FAMILY_GRADED.clear()
        FAMILY_GRADED[pkg] = frozenset({"unstable"})
        WZ_EXTENSION.clear()
        WZ_EXTENSION[pkg] = frozenset({"own-switch"})
        control = wz_extension_findings({pkg: member}, legs)
        # a leg continued over lines is read as one row
        continued = _test_leg_features(legs)[pkg]
        # an extension no leg runs
        WZ_EXTENSION[pkg] = frozenset({"own-switch", "unrun"})
        OFF_AXIS[pkg] = ("fixture", frozenset({"unstable", "own-switch", "unrun"}))
        unrun = wz_extension_findings({pkg: member}, legs)
        # an extension that is an arm of upstream's surface
        WZ_EXTENSION[pkg] = frozenset({"own-switch", "unstable"})
        FAMILY_GRADED[pkg] = frozenset()
        OFF_AXIS[pkg] = ("fixture", frozenset({"own-switch", "unstable"}))
        is_arm = wz_extension_findings({pkg: member}, legs + '    "demo-family|hook|unstable|"\n')
        # the row is not the union of the two tables
        WZ_EXTENSION[pkg] = frozenset({"own-switch"})
        FAMILY_GRADED[pkg] = frozenset({"unstable"})
        OFF_AXIS[pkg] = ("fixture", frozenset({"unstable", "own-switch", "stray"}))
        partial = wz_extension_findings({pkg: member}, legs)
        # the same feature in both tables
        FAMILY_GRADED[pkg] = frozenset({"unstable", "own-switch"})
        OFF_AXIS[pkg] = ("fixture", frozenset({"unstable", "own-switch"}))
        both = wz_extension_findings({pkg: member}, legs)
        # no row at all
        del OFF_AXIS[pkg]
        norow = wz_extension_findings({pkg: member}, legs)
    finally:
        OFF_AXIS.pop(pkg, None)
        FAMILY_GRADED.clear()
        FAMILY_GRADED.update(saved[1])
        WZ_EXTENSION.clear()
        WZ_EXTENSION.update(saved[2])
        if saved[0] is not None:
            OFF_AXIS[pkg] = saved[0]

    checks = (
        (not control, "the CONTROL -- an arm and an extension a leg runs -- must PASS"),
        (continued == {"own-switch", "other", "a", "b"},
         "a leg continued over lines with a backslash must be read as one row"),
        (any("no leg of" in f and "`unrun`" in f for f in unrun),
         "an extension no leg runs must be reported"),
        (any("belongs in `FAMILY_GRADED`" in f for f in is_arm),
         "an extension that is an arm of upstream's surface must be reported"),
        (any("not the union" in f for f in partial),
         "a row that is not the union of the two tables must be reported"),
        (any("one fact, one place" in f for f in both),
         "a feature in both tables must be reported"),
        (any("has no `OFF_AXIS` row" in f for f in norow),
         "an extension whose package has no row excuses nothing"),
    )
    for ok, why in checks:
        if not ok:
            print(f"feature-public-surface: SELFTEST FAIL -- {why}")
            return 1
    return 0


def platform_gated_selftest() -> int:
    """R2294b — drive `platform_gated_findings` through every way it refuses.

    The CONTROL is the first site, and it is the half that makes the rest mean
    anything: a predicate that refused `all(feature, target_os)` would be
    refusing exactly the shape the row is excused for, and the row would have to
    come back out.
    """
    files = {
        "demo/src/lib.rs": (
            # CONTROL — the shape the excuse is about. Must NOT be refused.
            '#[cfg(all(feature = "tap", target_os = "linux"))]\npub mod capture;\n'
            # THE DEFECT — the feature alone decides whether this path exists,
            # on every target, which is what the axis probes.
            '#[cfg(feature = "tap")]\npub fn portable() {}\n'
        ),
        "demo/src/capture.rs": "pub fn go() {}\n",
    }
    dirs = {"demo": "demo"}
    nondefault = {"demo": {"tap"}}
    real_off = OFF_AXIS.get("demo")
    real_pg = PLATFORM_GATED.get("demo")
    with tempfile.TemporaryDirectory() as tmp:
        home = pathlib.Path(tmp)
        for rel, body in files.items():
            (home / rel).parent.mkdir(parents=True, exist_ok=True)
            (home / rel).write_text(body, encoding="utf-8")
        _c, _d, _u, sites = scan(home, sorted(files), dirs, nondefault)
        try:
            OFF_AXIS["demo"] = ("fixture", frozenset({"tap"}))
            PLATFORM_GATED["demo"] = frozenset({"tap"})
            findings = platform_gated_findings(home, sites)
            # A row whose predicate covers only PART of it.
            OFF_AXIS["demo"] = ("fixture", frozenset({"tap", "other"}))
            partial = platform_gated_findings(home, sites)
            # A `PLATFORM_GATED` package with no `OFF_AXIS` row excuses nothing.
            del OFF_AXIS["demo"]
            orphan = platform_gated_findings(home, {})
            # A row that gates NO public item is an excuse held to nothing.
            OFF_AXIS["demo"] = ("fixture", frozenset({"tap"}))
            empty = platform_gated_findings(home, {})
        finally:
            OFF_AXIS.pop("demo", None)
            PLATFORM_GATED.pop("demo", None)
            if real_off is not None:
                OFF_AXIS["demo"] = real_off
            if real_pg is not None:
                PLATFORM_GATED["demo"] = real_pg

    feature_alone = [f for f in findings if "on the FEATURE ALONE" in f]
    if len(feature_alone) != 1:
        print(
            f"feature-public-surface: SELFTEST FAIL -- the platform predicate "
            f"must refuse exactly the one feature-alone site and it produced "
            f"{len(feature_alone)} ({findings}). The `all(feature, target_os)` "
            f"site is the CONTROL: refusing it would refuse the very shape the "
            f"row is excused for."
        )
        return 1
    if not any("covering\nPART" in f or "PART of a row" in f for f in partial):
        print(
            "feature-public-surface: SELFTEST FAIL -- a predicate covering part "
            "of an `OFF_AXIS` row must be reported; half a row measured reads "
            "as a whole row measured"
        )
        return 1
    if not any("has no `OFF_AXIS` row" in f for f in orphan):
        print(
            "feature-public-surface: SELFTEST FAIL -- a `PLATFORM_GATED` entry "
            "whose package has no `OFF_AXIS` row excuses nothing and must be "
            "reported"
        )
        return 1
    if not any("empty\npopulation" in f or "empty" in f for f in empty):
        print(
            "feature-public-surface: SELFTEST FAIL -- a row that gates no "
            "public item must FAIL rather than report clean; a reason held to "
            "nothing excuses everything"
        )
        return 1
    return 0


def abi_selftest() -> int:
    """R2260 — drive `abi_contract_findings` through every way it refuses.

    Two of these are CONTROLS that must PASS, and they are the half that makes
    the rest mean anything: a predicate that refused an `extern "C"` fn or a C
    constant would be refusing exactly what an ABI crate is made of, and the row
    would have to come back out.
    """
    nm = '#[no_mangle]\npub unsafe extern "C" fn ok() {}\n'
    bare = "pub fn a_rust_caller_can_name() {}\n"
    files = {
        "demo/src/lib.rs": (
            '#[cfg(feature = "abi")]\n#[no_mangle]\npub extern "C" fn direct() {}\n'
            '#[cfg(feature = "abi")]\npub const Z_THING: u32 = 1;\n'
            '#[cfg(feature = "abi")]\npub mod good;\n'
            '#[cfg(feature = "abi")]\npub mod bad;\n'
            '#[cfg(feature = "abi")]\npub fn loose() {}\n'
            '#[cfg(feature = "abi")]\npub use crate::good::ok as Alias;\n'
            '#[cfg(feature = "abi")]\npub mod missing;\n'
            # a public item shape the predicate has no rule for. It must be a
            # FINDING rather than fall through the bottom as a pass — the
            # unclassified-is-RED rule this file applies to its own scanner,
            # applied to this arm too.
            '#[cfg(feature = "abi")]\npub trait NotAnAbiThing {}\n'
            # macro calls in item position: one whose expansion, through a macro
            # it calls by path, is C doors and a struct (a CONTROL), one whose
            # expansion reaches a Rust fn only through the macro it calls, one
            # defined nowhere and one defined twice
            '#[cfg(feature = "abi")]\ndoor_family! {\n    name: one,\n}\n'
            '#[cfg(feature = "abi")]\nleaky_family! {\n    name: two,\n}\n'
            '#[cfg(feature = "abi")]\nnowhere_family! {\n    name: three,\n}\n'
            '#[cfg(feature = "abi")]\ntwice_family! {\n    name: four,\n}\n'
        ),
        "demo/src/macros.rs": (
            "macro_rules! door_family {\n"
            "    (name: $name:ident $(,)?) => {\n"
            "        /// A door.\n"
            "        #[no_mangle]\n"
            '        pub unsafe extern "C" fn $name() {}\n'
            "        pub struct Event {\n            pub word: u32,\n        }\n"
            "        crate::macros::inner_doors!($name);\n"
            "        #[cfg(test)]\n"
            "        mod tests {\n"
            "            #[test]\n"
            "            fn calls() {\n"
            "                assert_eq!(\n                    1,\n                    1\n                );\n"
            "            }\n"
            "        }\n"
            "    };\n"
            "}\n"
            "macro_rules! inner_doors {\n"
            "    ($name:ident) => {\n"
            "        #[no_mangle]\n"
            '        pub extern "C" fn inner() {}\n'
            "    };\n"
            "}\n"
            "macro_rules! leaky_family {\n"
            "    (name: $name:ident $(,)?) => {\n"
            "        $crate::macros::leaky_inner!($name);\n"
            "    };\n"
            "}\n"
            "macro_rules! leaky_inner {\n"
            "    ($name:ident) => {\n"
            "        pub fn $name() {}\n"
            "    };\n"
            "}\n"
            "macro_rules! twice_family {\n    ($($t:tt)*) => {};\n}\n"
        ),
        "demo/src/again.rs": "macro_rules! twice_family {\n    ($($t:tt)*) => {};\n}\n",
        "demo/src/good.rs": nm,
        # the shape the whole predicate exists for: a module that LOOKS like an
        # ABI module from `lib.rs` and is a Rust path once opened
        "demo/src/bad.rs": nm + bare,
    }
    dirs = {"demo": "demo"}
    nondefault = {"demo": {"abi"}}
    real_off, real_abi = OFF_AXIS.get("demo"), ABI_CONTRACT.get("demo")
    with tempfile.TemporaryDirectory() as tmp:
        home = pathlib.Path(tmp)
        for rel, body in files.items():
            (home / rel).parent.mkdir(parents=True, exist_ok=True)
            (home / rel).write_text(body, encoding="utf-8")
        _c, _d, _u, sites = scan(home, sorted(files), dirs, nondefault)
        try:
            OFF_AXIS["demo"] = ("fixture", frozenset({"abi"}))
            ABI_CONTRACT["demo"] = "fixture"
            findings = abi_contract_findings(home, sites)
            # An `ABI_CONTRACT` package with no `OFF_AXIS` row excuses nothing.
            del OFF_AXIS["demo"]
            orphan = abi_contract_findings(home, {})
        finally:
            OFF_AXIS.pop("demo", None)
            ABI_CONTRACT.pop("demo", None)
            if real_off is not None:
                OFF_AXIS["demo"] = real_off
            if real_abi is not None:
                ABI_CONTRACT["demo"] = real_abi

    got = set()
    for f in findings:
        if "gates a strictly-`pub` fn" in f:
            got.add("loose-fn")
        elif "is a strictly-`pub` fn with no" in f:
            got.add("bad-module")
        elif "`pub use`" in f:
            got.add("reexport")
        elif "was not found beside" in f:
            got.add("missing-module")
        elif "expands to a strictly-`pub` fn" in f and "leaky_inner" in f:
            got.add("leaky-macro")
        elif "no `macro_rules! nowhere_family` is defined" in f:
            got.add("missing-macro")
        elif "`macro_rules! twice_family` is defined 2 times" in f:
            got.add("ambiguous-macro")
        elif "does not know" in f:
            got.add("unknown-shape")
    want = {
        "loose-fn",
        "bad-module",
        "reexport",
        "missing-module",
        "leaky-macro",
        "missing-macro",
        "ambiguous-macro",
        "unknown-shape",
    }
    if got != want:
        print(
            f"feature-public-surface: SELFTEST FAIL -- the ABI-contract "
            f"predicate must refuse exactly {sorted(want)} and it refused "
            f"{sorted(got)} (from {findings}). The `extern \"C\"` fn, the "
            f"`pub const`, the module whose every `pub fn` is `#[no_mangle]` "
            f"and the macro that expands to C doors are the CONTROLS: refusing "
            f"those would refuse what an ABI crate is made of."
        )
        return 1
    controls = [f for f in findings if "door_family" in f or "inner_doors" in f]
    if controls:
        print(
            f"feature-public-surface: SELFTEST FAIL -- a macro whose expansion is C "
            f"doors and a struct, through a macro it calls by path, is the CONTROL "
            f"of the macro rule and was refused: {controls}"
        )
        return 1
    if not any("has no `OFF_AXIS` row" in f for f in orphan):
        print(
            "feature-public-surface: SELFTEST FAIL -- an `ABI_CONTRACT` entry "
            "whose package has no `OFF_AXIS` row excuses nothing and must be "
            "reported, or the two tables can drift apart unread"
        )
        return 1
    if not any("graded nothing" in f for f in abi_contract_findings(pathlib.Path("/"), {})):
        print(
            "feature-public-surface: SELFTEST FAIL -- an empty population must "
            "FAIL rather than report clean; a reason held to nothing excuses "
            "everything"
        )
        return 1
    return 0


def test_only_selftest() -> int:
    """R2266 — drive `test_only_reach_findings` through every way it refuses.

    An INJECTED graph rather than the tree, for the reason the sibling arms
    give: the tree is (and must stay) clean, so every FAIL path here is one the
    real run never takes. Two of the rows are CONTROLS that must PASS, and they
    are what stops the predicate being one that refuses test-support crates in
    general -- `ts_dev` is the dev-edges-only shape and `ts_chain` is the one
    the refuted `wz-runtime-tokio-test-support` row actually has: a library
    consumer, terminating at a package with no library target.
    """
    libs = {
        "ts_dev",
        "ts_chain",
        "h_lib",
        "ts_grown",
        "new_lib",
        "ts_shrunk",
        "ts_orphan",
        "ts_pub",
        "ts_build",
        "ts_noff",
        "px_dual",
    }
    unpublishable = libs - {"ts_pub"} | {"ts_nolib"}
    into: dict[str, list[Dep]] = {
        "ts_dev": [Dep("t_tests", "dev")],
        "ts_chain": [Dep("h_lib", "normal")],
        "h_lib": [Dep("b_bin", "normal")],
        "ts_grown": [Dep("new_lib", "normal")],
        "ts_shrunk": [Dep("t_tests", "dev")],
        "ts_pub": [Dep("t_tests", "dev")],
        "ts_build": [Dep("bs", "build")],
        "ts_nolib": [Dep("t_tests", "dev")],
        "ts_noff": [Dep("t_tests", "dev")],
        "px_dual": [Dep("t_tests", "dev")],
    }
    reach = {
        "ts_dev": frozenset(),
        "ts_chain": frozenset({"h_lib"}),
        "ts_grown": frozenset(),
        "ts_shrunk": frozenset({"vanished"}),
        "ts_orphan": frozenset(),
        "ts_pub": frozenset(),
        "ts_build": frozenset(),
        "ts_nolib": frozenset(),
        "ts_noff": frozenset(),
        "px_dual": frozenset(),
    }
    off = {
        name: ("fixture", frozenset({"f"}))
        for name in list(reach) + ["px_prose", "px_unclassified", "px_both"]
        if name != "ts_noff"
    }
    real = (OFF_AXIS.copy(), TEST_ONLY_REACH.copy(), ABI_CONTRACT.copy(), PROSE_ONLY)
    try:
        OFF_AXIS.clear()
        OFF_AXIS.update(off)
        TEST_ONLY_REACH.clear()
        TEST_ONLY_REACH.update(reach)
        ABI_CONTRACT.clear()
        ABI_CONTRACT.update({"px_both": "fixture", "px_dual": "fixture"})
        globals()["PROSE_ONLY"] = frozenset({"px_prose", "px_both", "px_ghost"})
        findings = test_only_reach_findings((into, libs, unpublishable))
        empty = test_only_reach_findings(({}, libs, unpublishable))
    finally:
        OFF_AXIS.clear()
        OFF_AXIS.update(real[0])
        TEST_ONLY_REACH.clear()
        TEST_ONLY_REACH.update(real[1])
        ABI_CONTRACT.clear()
        ABI_CONTRACT.update(real[2])
        globals()["PROSE_ONLY"] = real[3]

    marks = (
        ("excuses nothing and is unread", "no-off-axis-row"),
        ("has no library target", "not-a-library"),
        ("`publish = false`", "publishable"),
        ("NO workspace package consumes it", "empty-population"),
        ("-dependency, and", "build-edge"),
        ("does not list it", "closure-grew"),
        ("outlives its subject", "closure-shrank"),
        ("nor `PROSE_ONLY`", "unclassified-row"),
        ("AND declared prose-only", "measured-and-prose"),
        ("the residue it reports is work nobody has", "prose-only-ghost"),
        ("held to two predicate tables", "two-predicates"),
    )
    got = {mark for needle, mark in marks if any(needle in f for f in findings)}
    want = {mark for _needle, mark in marks}
    if got != want:
        print(
            f"feature-public-surface: SELFTEST FAIL -- the test-only-reach "
            f"predicate must refuse exactly {sorted(want)} and it refused "
            f"{sorted(got)} (from {findings}). `ts_dev`, `ts_chain` and "
            f"`px_prose` are the CONTROLS: refusing a crate whose only edges "
            f"are dev ones, or one whose library consumer terminates at a "
            f"package with no library target, would refuse exactly what a "
            f"test-support crate is."
        )
        return 1
    for control in ("ts_dev", "ts_chain", "px_prose"):
        if any(f"`{control}`" in f for f in findings):
            print(
                f"feature-public-surface: SELFTEST FAIL -- `{control}` is a "
                f"CONTROL and the predicate reported it: {findings}"
            )
            return 1
    if not any("graded nothing" in f for f in empty):
        print(
            "feature-public-surface: SELFTEST FAIL -- a graph with no edge at "
            "all must FAIL rather than report clean; a closure held to nothing "
            "excuses everything"
        )
        return 1
    return 0


def test_only_feature_selftest() -> int:
    """R2266 — drive `test_only_feature_findings` through every way it refuses.

    `tf_ok` is the CONTROL: a `publish = false` crate with one feature that a
    single `dev-dependency` edge enables and no feature definition names. That
    is exactly `wz-tls-record`'s shape, and a predicate refusing it would be
    refusing what a test-fixture feature IS.
    """
    unpublishable = {"tf_ok", "tf_normal", "tf_dead", "tf_indirect", "tf_partial", "tf_noff"}
    into: dict[str, list[Dep]] = {
        "tf_ok": [Dep("t_tests", "dev", frozenset({"fx"}))],
        "tf_normal": [Dep("prod", "normal", frozenset({"fx"}))],
        "tf_pub": [Dep("t_tests", "dev", frozenset({"fx"}))],
        "tf_dead": [Dep("t_tests", "dev", frozenset())],
        "tf_indirect": [Dep("t_tests", "dev", frozenset({"fx"}))],
        "tf_partial": [Dep("t_tests", "dev", frozenset({"fx"}))],
        "tf_noff": [Dep("t_tests", "dev", frozenset({"fx"}))],
    }
    rows = {
        "tf_ok": frozenset({"fx"}),
        "tf_normal": frozenset({"fx"}),
        "tf_pub": frozenset({"fx"}),
        "tf_dead": frozenset({"fx"}),
        "tf_indirect": frozenset({"fx"}),
        "tf_partial": frozenset({"fx"}),
        "tf_noff": frozenset({"fx"}),
    }
    off = {
        name: ("fixture", frozenset({"fx", "other"}) if name == "tf_partial" else frozenset({"fx"}))
        for name in rows
        if name != "tf_noff"
    }
    defs = {
        "tf_ok": {"fx": []},
        "tf_normal": {"fx": []},
        "tf_pub": {"fx": []},
        "tf_dead": {"fx": []},
        # the escape route: another package's feature turns it on, so no edge
        # has to name it
        "tf_indirect": {"fx": []},
        "neighbour": {"bundle": ["tf_indirect/fx"]},
        "tf_partial": {"fx": [], "other": []},
        "tf_noff": {"fx": []},
    }
    real_off, real_rows = OFF_AXIS.copy(), TEST_ONLY_FEATURE.copy()
    try:
        OFF_AXIS.clear()
        OFF_AXIS.update(off)
        TEST_ONLY_FEATURE.clear()
        TEST_ONLY_FEATURE.update(rows)
        findings = test_only_feature_findings((into, set(), unpublishable), defs)
        empty = test_only_feature_findings(({}, set(), unpublishable), defs)
    finally:
        OFF_AXIS.clear()
        OFF_AXIS.update(real_off)
        TEST_ONLY_FEATURE.clear()
        TEST_ONLY_FEATURE.update(real_rows)

    marks = (
        ("excuses nothing and is unread", "no-off-axis-row"),
        ("covering PART of a row", "partial-row"),
        ("does not say `publish = false`", "publishable"),
        ("nothing in this workspace turns", "dead-feature"),
        ("edge, and the row is excused", "normal-edge"),
        ("would call this unreachable", "feature-enables-it"),
    )
    got = {mark for needle, mark in marks if any(needle in f for f in findings)}
    want = {mark for _needle, mark in marks}
    if got != want:
        print(
            f"feature-public-surface: SELFTEST FAIL -- the test-only-feature "
            f"predicate must refuse exactly {sorted(want)} and it refused "
            f"{sorted(got)} (from {findings}). `tf_ok` is the CONTROL."
        )
        return 1
    if any("`tf_ok`" in f for f in findings):
        print(
            f"feature-public-surface: SELFTEST FAIL -- `tf_ok` is the CONTROL "
            f"and the predicate reported it: {findings}"
        )
        return 1
    if not any("graded nothing" in f for f in empty):
        print(
            "feature-public-surface: SELFTEST FAIL -- a graph with no enabling "
            "edge at all must FAIL rather than report clean"
        )
        return 1
    return 0


def attribute_selftest() -> int:
    """R2973 — drive the attribute READER directly, both directions.

    The scan's fixture proves the counts; this proves WHY, so a count that is
    right for the wrong reason cannot pass: the span's last line, the text the
    features are read from, and the two ways a naive bracket count goes wrong.
    """
    one = ['#[cfg(feature = "a")]', "pub fn f() {}"]
    wrapped = ["#[cfg(all(", '    feature = "a",', "    unix", "))]", "pub fn f() {}"]
    comment = [
        "#[cfg(all(",
        '    feature = "a", // a stray ] here',
        '    not(target_os = "x]y")',
        "))]",
        "pub fn f() {}",
    ]
    stack = [
        '#[cfg(feature = "a")]',
        "#[cfg_attr(",
        '    feature = "b",',
        "    derive(Debug)",
        ")]",
        "// note",
        "pub struct S;",
    ]
    inline = ['#[cfg(all(', '    feature = "a", unix', "))] pub fn g() {}"]
    checks = [
        ("one line", attribute_span(one, 0), ('#[cfg(feature = "a")]', 0)),
        (
            "wrapped",
            attribute_span(wrapped, 0),
            ('#[cfg(all( feature = "a", unix ))]', 3),
        ),
        ("a stray ] in a comment", attribute_span(comment, 0)[1], 3),
        ("a ] in a string", attribute_span(comment, 0)[0].count('"x]y"'), 1),
        ("the item after a wrapped attribute", attached(wrapped, 0), "pub fn f() {}"),
        ("the item after a commented one", attached(comment, 0), "pub fn f() {}"),
        ("the item past a wrapped STACKED attribute", attached(stack, 0), "pub struct S;"),
        ("an item sharing the last line", attached(inline, 0), "pub fn g() {}"),
    ]
    for label, got, want in checks:
        if got != want:
            print(
                f"feature-public-surface: SELFTEST FAIL -- attribute reader, "
                f"{label}: expected {want!r} and got {got!r}"
            )
            return 1
    foreign = [
        ("an empty foreign block", 'extern "C" {}', "private-item"),
        ("an empty unsafe foreign block", 'unsafe extern "C" {}', "private-item"),
        ("a foreign block that declares a function", 'extern "C" { pub fn f(); }',
         "UNCLASSIFIED"),
        ("a foreign block opened on its line", 'extern "C" {', "UNCLASSIFIED"),
    ]
    macros = [
        ("a macro statement", "make_public_thing!(one, two);", "macro-invocation"),
        ("a macro whose group closes on a later line", "helper! {", "macro-invocation"),
        ("a macro statement with a comment", "helper! { a } // b.c", "macro-invocation"),
        ("a method on a macro's value", "addr_of_mut!((*at).x).write(None);", "not-an-item"),
        ("a macro's value with `?`", "try_thing!(x)?;", "not-an-item"),
        ("a ) in a string inside the group", 'm!(")").f();', "not-an-item"),
        ("a macro's value whose method call wraps", "addr_of_mut!((*at).x)", "not-an-item"),
        ("a bracket macro's value ending its line", "vec![a, b] // the tail", "not-an-item"),
        ("a brace macro ending its line", "helper! { a }", "macro-invocation"),
    ]
    patterns = [
        ("a match arm that binds its value", "unixpipe @ Self::Unixpipe { .. } => unixpipe,",
         "not-an-item"),
        ("a gated lifetime parameter", "'c,", "not-an-item"),
        ("a gated bounded lifetime parameter", "'a: 'b,", "not-an-item"),
        ("an item whose generics hold a lifetime", "pub fn f<'a>(x: &'a u8) {}", "public-item"),
        ("a field a destructuring binds mutably", "mut awaited_us,", "not-an-item"),
        ("a field a destructuring binds by mutable reference", "ref mut held,", "not-an-item"),
        ("the last field a destructuring binds by reference", "ref held", "not-an-item"),
        ("a mutable static is still an item", "pub static mut COUNT: u8 = 0;", "public-item"),
        ("`mut` before more than one name binds nothing", "mut a b,", "UNCLASSIFIED"),
    ]
    for label, line, want in foreign + macros + patterns:
        if classify(line) != want:
            print(
                f"feature-public-surface: SELFTEST FAIL -- classify, {label}: expected "
                f"{want!r} and got {classify(line)!r}"
            )
            return 1
    listed = [
        ("a gated row of a defaults array",
         ["static D: [u8; 1] = [", '    #[cfg(feature = "a")]', "    preset!(", "        a", "    ),"],
         1, True),
        ("a row after a row", ["    m!(a),", '    #[cfg(feature = "a")]', "    $crate::m!("], 1, True),
        ("a row behind an attribute that spans lines",
         ["    m!(a),", "    #[cfg(any(", '        feature = "a",', '        feature = "b"', "    ))]",
          '    #[cfg(feature = "c")]', "    m!("],
         5, True),
        ("an item after an item", ["fn f() {}", '#[cfg(feature = "a")]', "helper! {"], 1, False),
        ("an item at a block's start", ["mod m {", '    #[cfg(feature = "a")]', "    helper!("], 1,
         False),
        ("an item at the file's start", ['#[cfg(feature = "a")]', "helper!("], 0, False),
    ]
    for label, lines, at, want in listed:
        if in_element_list(lines, at) != want:
            print(
                f"feature-public-surface: SELFTEST FAIL -- in_element_list, {label}: expected "
                f"{want!r}"
            )
            return 1
    for line, want in (("$crate::m!(", "not-an-item"), ("preset!(", "not-an-item"),
                       ("pub fn f() {}", "public-item")):
        if classify(line, True) != want:
            print(
                f"feature-public-surface: SELFTEST FAIL -- classify in a list of values, {line!r}: "
                f"expected {want!r} and got {classify(line, True)!r}"
            )
            return 1
    if not is_cfg_attr("#[cfg_attr(feature = \"a\", derive(Debug))]") or is_cfg_attr(
        '#[cfg(feature = "a")]'
    ):
        print(
            "feature-public-surface: SELFTEST FAIL -- `is_cfg_attr` must be true "
            "for a cfg_attr and false for a cfg"
        )
        return 1
    return 0


def selftest() -> int:
    """Every class, both denominator members, and the two late repairs."""
    dirs = {"demo": "demo"}
    nondefault = {"demo": {"alpha", "beta"}}
    with tempfile.TemporaryDirectory() as tmp:
        home = pathlib.Path(tmp)
        fixture = _fixture()
        for rel, body in fixture.items():
            (home / rel).parent.mkdir(parents=True, exist_ok=True)
            (home / rel).write_text(body, encoding="utf-8")
        counts, denom, unclassified, sites = scan(
            home, sorted(fixture), dirs, nondefault
        )

    want_counts = {
        # pub_item, stacked, wrapped, commented, wrapped_stack's first attribute
        "public-item": 5,
        "macro-invocation": 1,
        "restricted-item": 1,
        # private, macro_rules
        "private-item": 2,
        # expr, field, assertion, guard, inline, param, macro_value
        "not-an-item": 7,
        "UNCLASSIFIED": 1,
        # wrapped_stack's second attribute, cfg_attr
        "conditional-attribute": 2,
    }
    if dict(counts) != want_counts:
        print(
            f"feature-public-surface: SELFTEST FAIL -- expected {want_counts} "
            f"and the scan produced {dict(counts)}. An assertion must not count "
            f"as a macro invocation, a stacked attribute must still find its "
            f"item, and an attribute sharing its line with its item must not "
            f"be charged to the next line's (R2972). R2973: an attribute is "
            f"read WHOLE (a wrapped `all(..)`, a comment or a `]` inside one, a "
            f"wrapped attribute in the stack), a `cfg_attr` is no gate, "
            f"`macro_rules!` is an item and `mut n: T,` is a parameter. A "
            f"method called on a macro's value is a statement, not an item."
        )
        return 1
    if attribute_selftest() != 0:
        return 1
    if denom != {("demo", "alpha"), ("demo", "beta")}:
        print(
            f"feature-public-surface: SELFTEST FAIL -- the denominator must "
            f"hold the public item's feature AND the macro invocation's, and "
            f"it held {sorted(denom)}. A macro can expand to a public item, so "
            f"leaving it out is the under-reporting direction."
        )
        return 1
    if [rel for rel, _l, _w in unclassified] != ["demo/src/weird.rs"]:
        print(
            f"feature-public-surface: SELFTEST FAIL -- exactly the "
            f"unrecognisable site must be unclassified, and the scan said "
            f"{unclassified}"
        )
        return 1
    # R2207 — AND THE DEFERRAL POLICY, driven through every way it refuses.
    #
    # A fixture rather than the tree, for the reason this whole function
    # exists: the tree is (and must stay) clean, so the FAIL paths of a check
    # that only ever sees clean input are the half nobody exercises. Each probe
    # below is a shape the OLD prose-only waiting list would have swallowed
    # without a word.
    shapes = {
        ("demo", "compound_ok"): [Shape("a.rs:1", True, 0)],
        ("demo", "compound_bad"): [Shape("a.rs:2", True, 0), Shape("a.rs:3", False, 0)],
        ("demo", "method_ok"): [Shape("b.rs:1", False, 4)],
        ("demo", "method_bad"): [Shape("b.rs:2", False, 0)],
        # R2454 — the shape a GREEN control group found: every site compound,
        # deferred as `impl-method`. Nothing here is at column zero under a
        # simple cfg, so the old purely-negative obligation reported clean and
        # the two markers became indistinguishable on the one input that tells
        # them apart. This entry is what keeps the positive half graded: the
        # real tree has no such row, so without it the new arm's population is
        # zero and it would pass by never running.
        ("demo", "method_all_compound"): [
            Shape("b.rs:3", True, 4),
            Shape("b.rs:4", True, 0),
        ],
        ("demo", "marker_missing"): [Shape("c.rs:1", True, 0)],
        ("demo", "marker_unknown"): [Shape("c.rs:2", True, 0)],
        ("demo", "gone"): [],
    }
    probes = {
        "compound_ok": "@defer compound-cfg",
        "compound_bad": "@defer compound-cfg",
        "method_ok": "@defer impl-method",
        "method_bad": "@defer impl-method",
        "method_all_compound": "@defer impl-method",
        "marker_missing": "no marker at all",
        "marker_unknown": "@defer someday",
        "gone": "@defer compound-cfg",
    }
    real = fgd.DEFERRED
    try:
        fgd.DEFERRED = {"demo": probes}
        got = {f.split("`")[3] for f in defer_findings(shapes)}
    finally:
        fgd.DEFERRED = real
    want = {
        "compound_bad",
        "method_bad",
        "method_all_compound",
        "marker_missing",
        "marker_unknown",
    }
    if got != want:
        print(
            f"feature-public-surface: SELFTEST FAIL -- the deferral policy must "
            f"refuse exactly {sorted(want)} and it refused {sorted(got)}. "
            f"`compound_ok` and `method_ok` are the CONTROLS: a check that "
            f"refused those would be refusing the shapes the markers exist to "
            f"describe, and `gone` is the one whose sites have vanished, which "
            f"a different arm already reports."
        )
        return 1

    # R2260 — AND THE ABI-CONTRACT PREDICATE, driven the same way and for the
    # same reason: the tree is clean, so every FAIL path here is one the real
    # run never takes. Each shape below is one the OLD prose-only `OFF_AXIS`
    # reason swallowed in silence — which is not hypothetical, because the row
    # this predicate replaces asserted "rather than adding or removing a Rust
    # path" while gating five `pub mod` declarations.
    if abi_selftest() != 0:
        return 1

    # R2294b — AND THE PLATFORM PREDICATE. Its CONTROL is what makes it a
    # measurement: `all(feature, target_os)` must PASS, because refusing it
    # would refuse the shape the row is excused for and the excuse would have
    # to come back out. The defect it must catch is the same row gaining a
    # second, portable public path — which is how a platform excuse silently
    # widens into a feature the axis should have probed.
    if platform_gated_selftest() != 0:
        return 1

    # R2296 — AND THE FACADE-REACH PREDICATE. The three rows it was written for
    # all claimed something about consumers, and the graph refuted all three as
    # written; only one had a true claim of this shape underneath. So the
    # refusals below are the shapes that refutation is made of — a second
    # consumer, a facade row that pulls nothing in, an empty graph.
    if facade_only_selftest() != 0:
        return 1
    if family_graded_selftest() != 0:
        return 1
    if wz_extension_selftest() != 0:
        return 1

    # R2297 — AND THE AXIS-REACH PREDICATE. Its subject is the axis rather than
    # the crate, so its sharpest refusal is the one no other arm could make: the
    # axis EXTENDING to the package is what spends this excuse, and a row left
    # behind after that would read as measured forever.
    if axis_reachable_selftest() != 0:
        return 1

    # R2266 — AND THE TEST-ONLY-REACH PREDICATE, on an injected dependency
    # graph and for the same reason. The row this one replaces said "same
    # reason as the other one" while a `lib` target consumed it as a normal
    # dependency, so the shapes below are not hypothetical either.
    if test_only_selftest() != 0:
        return 1
    if test_only_feature_selftest() != 0:
        return 1

    print(
        "feature-public-surface: selftest OK -- separates a public item, a "
        "macro call, a restricted item, a private item, a field, a statement "
        "and an assertion; finds an item behind a stacked attribute; refuses "
        "to guess at a shape it does not know; and holds each `@defer` marker "
        "to what its sites say, refusing a simple-cfg site under "
        "`compound-cfg`, a module-level one under `impl-method`, an "
        "ALL-COMPOUND feature under `impl-method` (the word that used to be "
        "satisfiable by having no simple site at all), a missing "
        "marker and an unknown word -- past two clean controls; and holds "
        "each `ABI_CONTRACT` row to the source, refusing a loose `pub fn`, a "
        "module that is one once opened, a `pub use`, a module file that is "
        "not there, a shape it has no rule for, a row with no `OFF_AXIS` "
        "entry and an empty population -- past three clean controls; and "
        "holds each `TEST_ONLY_REACH` row to the dependency graph, refusing a "
        "publishable crate, one with no library target, a build-dependency "
        "edge, a library consumer the pin does not list, a pinned name no "
        "edge reaches, a crate nothing consumes, a row with no `OFF_AXIS` "
        "entry, an `OFF_AXIS` row in neither predicate nor `PROSE_ONLY`, a "
        "row in both, a prose-only name with no row, and an empty graph -- "
        "past three clean controls; and holds each `TEST_ONLY_FEATURE` row to "
        "the graph AND the feature tables, refusing a publishable crate, a "
        "non-dev edge that enables the feature, a feature no edge enables, a "
        "feature another package's feature turns on, a row covered only in "
        "part, a row with no `OFF_AXIS` entry and an empty graph -- past one "
        "clean control; and holds each `PLATFORM_GATED` row to the ATTRIBUTE, "
        "refusing a public item the feature alone decides, a row covered only "
        "in part, a row with no `OFF_AXIS` entry and a row that gates nothing "
        "-- past one clean control, the `all(feature, target_os)` site the "
        "excuse is about; and holds each `FACADE_ONLY` row to the dependency "
        "graph, refusing a second consumer, a package nothing consumes, a "
        "facade row that pulls no `dep:` in, a row covered only in part, a row "
        "with no `OFF_AXIS` entry and a facade with no row of its own -- past "
        "one clean control; and holds each `AXIS_REACHABLE` row to the axis's "
        "OWN derivation, refusing a feature it missed that HAS a simple "
        "crate-root site, a row feature the site table does not know, a "
        "derivation that produces nothing while the sites are nameable, a row "
        "naming a package with no manifest in the tree (the crate path is READ "
        "from it, not declared), a row covered only in part, a row with no "
        "`OFF_AXIS` entry, and -- the one no other arm could make -- a row the "
        "axis has since TAKEN, whose excuse is spent -- past TWO clean "
        "controls, the second being a miss on a feature whose every site is "
        "compound or nested, which the crate-root derivation cannot name"
    )
    return 0


def main(argv: list[str]) -> int:
    if len(argv) != 1 or argv[0] not in {"--check", "--selftest"}:
        print("usage: feature_public_surface_census.py --check | --selftest")
        return 2
    return selftest() if argv[0] == "--selftest" else check()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
