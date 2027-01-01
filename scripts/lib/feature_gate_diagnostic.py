#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2115 (no register item) — a consumer who reaches for a FEATURE-GATED path
must be told WHICH FEATURE, and the compiler is the one asked.

Closes item 239 of the unregistered register, which lives outside this
repository -- which is why the citation above reads "no register item", the
same way `cdylib_soname_gate.py` does for item 521.

## The item, and how its premise turned out

Item 239 said a new consumer of `wz-capture` gets `could not find 'fields_json'
in 'wz_capture'` -- the module is not missing, the feature is off -- and that
"nothing at that point tells them which feature". It also recorded why the
obvious remedy is wrong: `compile_error!` is not lazy, so an arm that carries
one breaks every default build.

MEASURED before writing any of this, on rustc 1.97, with a real consumer crate
outside the workspace naming `wz_capture::fields_json::fields_json`:

    error[E0433]: cannot find `fields_json` in `wz_capture`
    note: found an item that was configured out
      --> crates/wz-capture/src/lib.rs:99:9
       |   ------------------- the item is gated behind the `dissect` feature

The premise is REFUTED. The toolchain grew the diagnostic and the item's reason
outlived the thing it described -- open-debt item 47's class, arriving in a
register entry rather than in a comment. A `use` import (E0432) gets the same
note; both shapes were run.

## So why a gate rather than a note saying "the compiler handles it"

Because that sentence is exactly what would rot next. The property holds today
for a reason nothing in this tree holds down: rustc emits the note only when the
`#[cfg(feature = ...)]` sits ON the item it configured out. Move the gate into a
`cfg_if!`, behind a re-export, or one module further in, and the note goes with
it -- silently, because the consumer who would have noticed is not in this
repository. A toolchain that stops emitting it does the same.

So the compiler is made an ORACLE instead of a claim: this builds a real
consumer crate against a real feature-off `wz-capture` and reads what rustc
says. Three ways to fail, and the middle one is the point:

  * the build SUCCEEDS -- the path is reachable without the feature, so the
    probe has been measuring nothing. A dead probe and a negative result are
    the same exit code, which is what this workspace keeps paying for;
  * the build fails and the note does NOT name the feature -- the consumer is
    back to guessing, which is the item;
  * a declared feature has no probe and no reason -- silence.

## Where the population comes from

`cargo metadata`, not a grep over the source. The features a package declares
and the transitive closure of `default` are cargo's own answer; every feature
outside that closure has to be either PROBED or declared as gating no public
path. A feature added tomorrow fails this until somebody decides which it is.

## What it deliberately does NOT cover, said out loud

ONE package. The axis is scoped to `wz-capture`, which is the crate item 239 is
about, and the banner counts the workspace packages it does not reach so the
bound is a number rather than an impression. Widening it is a decision about
how much build time a static-ish lane may spend, not an oversight here.
"""

from __future__ import annotations

import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
from typing import Callable, NamedTuple

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import artifact  # noqa: E402  (a sibling: where products are)
# lane-digest: builds in . -- its probe is a package it writes over one of crates/

ROOT = pathlib.Path(__file__).resolve().parents[2]
# The directory of the workspace's packages; the workspace's manifest and lock are the root's.
WORKSPACE = ROOT / "crates"

# The packages this axis covers, each with the library name a consumer spells
# in a path. R2193 made this a TABLE rather than a single constant: the
# workspace-wide denominator is derived by `feature_public_surface_census.py`
# from this module's tables, and a single-package constant made that derivation
# unable to follow the axis anywhere else -- which was measured, not assumed.
AXIS: dict[str, str] = {
    "wz-capture": "wz_capture",
    # R2194 — the largest public surface in the workspace, and the one an
    # external consumer actually imports. 62 of its 80 non-default features
    # gate a public item, and 44 of those gate one at the CRATE ROOT, where the
    # path a consumer would type is derivable rather than hand-written.
    "wz-runtime-tokio": "wz_runtime_tokio",
    # R2207 — the protocol core, and the row `feature_public_surface_census`
    # carried the longest: 65 of its non-default features gate a public item,
    # which was 65 of the 90 pairs no axis had taken.
    #
    # It sat OFF the axis under the reason "probing here and at the runtime
    # would ask the same question twice", and that reason is REFUTED by
    # measurement rather than by argument. Of the 65, only 23 are probed at
    # `wz-runtime-tokio` at all and 31 do not exist there under any name -- so
    # the overlap it feared covers a third of the row. More decisively, the two
    # are not the same question even where the NAME is shared: rustc attaches
    # its "gated behind the `x` feature" note to the ITEM it configured out, so
    # a probe naming `wz_runtime_tokio::…` says nothing whatever about a
    # consumer who types `wz_session_core::…`. The probe is owned by the crate
    # whose path the consumer spells, and both layers own their own.
    "wz-session-core": "wz_session_core",
    # The storage plane, above the core since the server-layer split. Its
    # `adminspace-config-hotreload` gates `storage_plugin_config` at the crate
    # root, which the core's crate root gated (and this axis probed) until step 3
    # moved it: a consumer now types `wz_storage::storage_plugin_config`, so the
    # probe is this crate's, read off its root as the core's are.
    "wz-storage": "wz_storage",
    # The admin space, above the core since the server-layer split. Its
    # `adminspace-write` gates `admin_connect` at the crate root, which the
    # core's crate root gated until step 6 moved it: a consumer now types
    # `wz_admin::admin_connect`, so the probe is this crate's.
    "wz-admin": "wz_admin",
    # The application frame, which left `wz-capture` with the segment profile
    # and its synthetic fixture. Its non-default features each gate a module a
    # consumer types the path of: `fixtures` gates `segment_profile::synthetic`,
    # `proto` the schema reader and the typed reader (`proto_schema`,
    # `proto_decode` and the two behind them), and `instance-key` the keyer
    # (`instance_key`). The probes are read off the module tree, as the storage
    # plane's are off its root.
    "wz-app-frame": "wz_app_frame",
}

# What `--check` reads of the tree (scripts/lib/changed_gate_selftests.py): the manifests of the
# workspace, which `cargo metadata` reads, and the source of each package on the axis, which its
# probes are read off. A change to one of them runs `--check` before it lands; the selftest holds
# the list to AXIS.
ARM_READS = {
    "--check": (
        "crates/**/Cargo.toml",
        "crates/wz-capture/src/**",
        "crates/wz-runtime-tokio/src/**",
        "crates/wz-session-core/src/**",
        "crates/wz-storage/src/**",
        "crates/wz-admin/src/**",
        "crates/wz-app-frame/src/**",
    ),
}

# package -> feature -> the probes that prove a consumer is told about it.
#
# Each probe is a whole `src/lib.rs` for a throwaway consumer. TWO SHAPES on
# purpose: a path expression resolves through E0433 and an import through
# E0432, and they are separate code paths in rustc -- a note present on one and
# absent on the other is precisely the half-answer this axis exists to catch.
# R2195 — each probe is `(label, body, extra features the PATH needs)`. The
# third element exists because a public item can sit inside a module that is
# itself feature-gated: to ask "is the consumer told about the INNER feature",
# the OUTER one has to be ON, or rustc answers about the outer instead. Those
# extras are DERIVED from the `pub mod` chain, never typed.
PROBES: dict[str, dict[str, list[tuple[str, str, frozenset[str]]]]] = {
    "wz-capture": {
        "dissect": [
            (
                "a path expression",
                "pub fn reach(d: &wz_capture::Dissection, b: &[u8]) -> String {\n"
                "    wz_capture::fields_json::fields_json(d, b, None, None)\n"
                "}\n",
                frozenset(),
            ),
            (
                "an import",
                "use wz_capture::payload_decode::Declarations;\n"
                "pub fn hold(_d: &Declarations<'_>) {}\n",
                frozenset(),
            ),
        ],
    },
    # R2194 — every other probe for this package is read off its crate root by
    # `derived_probes` and `submodule_probes`.
    #
    # `access-acl` is typed because its one module-level site is a re-export of
    # several names in braces across lines (`routing_policy`'s `pub use
    # wz_access_control::{..}`), a shape neither derivation reads; its other site
    # is a method. Its module-level sites in this package were the interceptor's
    # until the interceptors moved to the router core, whose own row covers them.
    # `routing-router-hat` rides along because `routing_policy` exists only with it.
    "wz-runtime-tokio": {
        "access-acl": [
            (
                "an import of `routing_policy::AclPolicy`",
                "#[allow(unused_imports)]\nuse wz_runtime_tokio::routing_policy::AclPolicy;\n",
                frozenset({"routing-router-hat"}),
            ),
        ],
        # The same shape at the crate root: the verifier, its seed and the declaration of a node
        # are re-exported in braces. `lifecycle_query` beside them is behind a compound cfg,
        # which rustc names no feature for.
        "session-close-ingress": [
            (
                "an import of `node_declaration`",
                "#[allow(unused_imports)]\nuse wz_runtime_tokio::node_declaration;\n",
                frozenset(),
            ),
        ],
    },
    # R2207 — derived too, and for the same reason: an empty entry is what the
    # table-agreement check requires of a package on the axis, and it says
    # "every probe here is read off the crate root", not "nobody wrote one".
    "wz-session-core": {},
    # Derived, as the core's: an empty entry says every probe is read off the root.
    "wz-storage": {},
    "wz-admin": {},
    "wz-app-frame": {},
}

# package -> feature -> why it gates no public path. A reason is what the next
# reader needs: the alternative is an empty entry, which reads the same as
# "nobody got round to it".
#
# ⚠ THIS TABLE IS NOT BELIEVED. `feature_public_surface_census.py` derives, from
# every `#[cfg(feature)]` in the tree, which features gate a publicly-visible
# item -- and it FAILS on any name declared here that its derivation puts in
# the denominator. So a wrong entry is caught by a scan rather than by a
# reader, which is what keeps this from being the escape hatch a reason-string
# table would otherwise be.
NO_PUBLIC_PATH: dict[str, dict[str, str]] = {
    "wz-capture": {
        # The step 4b carry's round: `message-payload` turns `wz-app-frame`'s feature of that
        # name on for one test, which a dev-dependency feature could not do without changing
        # Layer C1's resolution of `wz-app-frame` (the C1cap partition). It gates that test and
        # nothing public.
        "message-payload": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; "
            "it gates one test (`proto_encode_tests`), which Layer C1cap runs with it on"
        ),
        # `transfer-endpoint` turns `wz-app-frame`'s feature of that name on for the tests that
        # read a capture of two transfer endpoints, a feature and not a dev-dependency feature for
        # the reason `message-payload` gives. It gates that test module and nothing public.
        "transfer-endpoint": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; "
            "it gates one test module (`transfer_endpoint_tests`)"
        ),
        # R2972 — `compression` gated `passive::compression_active`, a public
        # accessor, until that accessor was removed (`compression_active` had no
        # reader once the session-wide answer went). What is left is one
        # `cfg!(feature = "compression")` inside a test: a runtime boolean, never
        # a `#[cfg]` on an item. R2972 removed the accessor and did not come back
        # for this table, so the feature sat undecided until R2973's 2z sweep.
        "compression": (
            "no `#[cfg]` in this package attaches this feature to a publicly "
            "visible item; it appears only as `cfg!(feature = ..)` in a test, "
            "which the census re-derives every run"
        ),
        # The selector's `matches`. It gates the private `pattern` module's
        # engine field and arms, never a public item: what it changes is what
        # `Filter::parse` ACCEPTS (`matches` refused at the operator without it)
        # and what the field list reports (`matches`), both of which exist in
        # every build.
        "filter-regex": (
            "no `#[cfg]` in this package attaches this feature to a publicly "
            "visible item; it gates the private pattern engine, and the public "
            "parser and field list exist in every build and say whether it is on"
        ),
    },
    # R2207 — the thirty of this package's ninety-five non-default features
    # that attach to no publicly visible item at all.
    #
    # ⚠ THE LIST IS DERIVED FROM THE SAME SCAN THAT CHECKS IT, and saying so is
    # the honest part: `feature_public_surface_census` computes which features
    # gate a public item, these are exactly the complement, so its
    # `declared & denom` arm cannot fail on them TODAY. What it can do is fail
    # TOMORROW -- the moment somebody attaches one of these to a `pub` item the
    # derivation grows and the declaration becomes false. That is the whole
    # value of the arm here: it is a ratchet against drift, not a check of this
    # afternoon's typing, and a reader who expected the second would otherwise
    # take false comfort.
    #
    # MEASURED at the same time, and it is why this list can be trusted to be
    # the complement rather than a leftover: the features the diagnostic said
    # nothing was decided about, and the features the census derives as gating
    # no public item, are the SAME set -- thirty either way, compared as sets
    # and not as counts.
    "wz-session-core": {
        f: (
            "no `#[cfg]` in this package attaches this feature to a publicly "
            "visible item; it gates private items, expressions or struct "
            "fields only, which the census re-derives every run"
        )
        for f in (
            # `event-ring` LEFT this list: its limit `EVENT_RING_SLOTS` belongs to it
            # (deploy/wz-config.toml `capability`), so the limit's value (`caps`), binding and
            # type (`limits`) are public items under its cfg.
            # `rx-key-plans` chooses whether the storage policies keep a delivery plan in a peer's
            # alias rows: a crate-private alias (`bounded::KeyPlans`) and the bodies that read and
            # forget a plan, none an item with a path of its own.
            "rx-key-plans",
            # `told-group-faces` counts the groups' places among those of a row's told set
            # (`session_tables::told::ROW_FACES`), read as `cfg!(feature = ..)` in the number itself.
            "told-group-faces",
            # `group-interface-auto` has a group's endpoint that names the interface `auto` leave its
            # interface to the joiner: a `cfg!` in `GroupLocator::iface_is_auto`, which every build
            # has, as it has the word itself (`group_locator::IFACE_AUTO`).
            "group-interface-auto",
            # `link-pipeline` gates the private lanes of a link's records (`link::lanes`), the
            # private arms and fields of `link::records` that read them and the impl blocks of
            # that module's regions that make them.
            "link-pipeline",
            # Server-layer split, step 7: the three admin features that headed this list
            # left with the admin space; the wz-admin row says the same of them.
            # R2454 — `codec-fragment` LEFT this list, for the same reason
            # `declare-final` did below and by the same route: the claim was
            # true when R2207 derived it, and R2448 is the round that made it
            # false. Widening `frame_encode::build_fragment_wire` off
            # `transport-fragmentation` and onto `all(codec-fragment,
            # reassembly)` attached this feature to a `pub fn` in a `pub mod`.
            # It is DEFERRED below rather than probed because that single
            # public site is COMPOUND -- which the census re-derives, so the
            # marker cannot rot into a permission slip.
            "codec-keep-alive",
            # `e2e-sender-demux` and `instance-key` hold the process's rows of a receiving judge's
            # slots and of a keyer's fields and instances: fields of `ProcessRows` and
            # `ProcessStatement`, whose readers (`ProcessRows::e2e_sender_slots` and its two
            # siblings) are in every build.
            "e2e-sender-demux",
            "instance-key",
            # `link-dial-walk` gates the link machine's Dialing, Handshaking and Held states and
            # their transitions (`sources/session/unicast_link.scxml`): variants and match arms
            # of the generated module, none an item with a path of its own.
            "link-dial-walk",
            # `lease-expiry-close` gates the Close(EXPIRED) the session machine sends before it lets
            # an expired link go (`sources/session/session_fsm_unicast.scxml`): a transition and its
            # action in the generated module, none an item with a path of its own.
            "lease-expiry-close",
            # `room-promises` LEFT this list for `DEFERRED` when the word a link's promises are
            # counted in became a public module of its own (`promise_word`).
            # `limits-zenoh` chooses the default a limit is compiled with (`caps_generated.rs`
            # `zenoh_or`, a `cfg!` in a const fn): an expression, no item with a path of its own.
            "limits-zenoh",
            # `model` turns the atomics of the modules threads share into the model checker's
            # (`atomic.rs`, `pub(crate)`) and gives them the crate's private traits: no item with a
            # path of its own.
            "model",
            # R2386 — `declare-final` LEFT this list. The claim was true when it
            # was written and the round that made it false is the one that
            # removed it: the feature then gated two `pub fn`s of the owned
            # declaration builders, where before it was necessary to nothing at
            # all and merely OR-contributed to twelve `any(..)` gates. The
            # census caught this on the first run after the change, which is the
            # ratchet the comment above promises. Those builders are gone and it
            # is `compound-cfg` below.
            #
            # R2973 — `declare-keyexpr` LEFT this list for `DEFERRED`, by that
            # same route and for the same reason: three public sites, all behind
            # a wrapped `all(..)` this census could not read until it read the
            # whole attribute. `dissect-serde` STAYS, and for a different reason
            # the census now states in terms: its five sites are `cfg_attr`
            # derives, which are not gates (see `is_cfg_attr` there).
            "dissect-serde",
            "liveliness-subscriber",
            # `no_std` LEFT this list for `DEFERRED` below, by the route `declare-keyexpr`
            # took: the claim held until `pub mod hlc` was put behind
            # `any(target_has_atomic = "64", feature = "no_std")`, a compound cfg, and the
            # census found the site on the first run after.
            # `pubsub-attachment`, `pubsub-encoding`, `pubsub-qos`,
            # `pubsub-source-info` and `pubsub-timestamp` LEFT this list by the
            # R2386 route: the round that moved `PublishOptions` down from
            # `wz-runtime-tokio` (`publish_options.rs`) made the claim false.
            # Each now gates a `with_*` setter of that type, a METHOD, so they
            # are deferred below as `impl-method`, beside the other method-only
            # features.
            "pubsub-congestion-control",
            # `rx-push` selects whether the slot profile's lent walk reads a Push off the wire, in
            # private items, match arms and struct fields. The public surface it touches is
            # `InPlaceRecord::push`, which exists in every build (its gate is the codec's) and
            # answers `None` without it.
            # `rx-response` and `rx-control` select the same of a reply and of a control record:
            # `InPlaceRecord::kind`, the record's kind a sink switches on, exists in every build.
            "rx-control",
            "rx-push",
            "rx-response",
            # `rx-lent-only` LEFT `DEFERRED` for this list once a frame's outcome held no owned
            # record in any build: it is a selector a final build names, which takes the owned
            # projection of a lent record out of the in-place receives (`reply/in_place.rs`,
            # `query/in_place.rs`, private items and arms), and appears in public only as `cfg!` in
            # the constant `driver_loop::RX_LENT_ONLY`, which exists in every build.
            "rx-lent-only",
            # `limits-lent-at-open` is a selector a final build names: it appears only as `cfg!` in the
            # constant `limit_binding::LIMITS_LENT_AT_OPEN`, which exists in every build, and what
            # it changes is the capacity, so the domain, of each limit bound at the open.
            "limits-lent-at-open",
            # `session-keeps-keyexprs` is a selector a final build names: it takes the crate-private
            # `LinkKeyexprs::Held` out, and appears in public only as `cfg!` in the constant
            # `declared_keyexprs::SESSION_KEEPS_KEYEXPRS`, which exists in every build.
            "session-keeps-keyexprs",
            # `sha256-compact` turns on a feature of the `sha2` dependency alone and appears in no
            # `cfg` of this package: the digest's path and value are the same either way.
            "sha256-compact",
            # `pubsub-delete` and `pubsub-put` LEFT this list, by the R2386
            # route: the round that delivered a Push read in place to its
            # subscriber lent made the claim false. `pubsub` (a `pub mod`) now
            # carries `pub struct InPlaceFallbacks` and the registry's
            # `in_place_fallbacks`, both behind
            # `all(feature = "alloc", any(feature = "pubsub-put", feature =
            # "pubsub-delete"))`. Both sites are compound, so both features are
            # DEFERRED below as `compound-cfg`, not probed.
            "pubsub-express",
            "pubsub-priority",
            # `query-queryable` and `query-selector-parameters` LEFT this list by the
            # R2386 route: the round that moved `QueryOptions` down from
            # `wz-runtime-tokio` (`query_options.rs`) made the claim false. Each now
            # gates METHODS of that type (`matching_needs_complete`; `with_parameters`
            # and `with_accept_replies`), so they are deferred below as `impl-method`.
            "query-reply",
            # `query-target` joined with that move: it gates the BODY of
            # `QueryOptions::with_target` and of `effective_target`, never an item.
            # `pool-monitor` gates `pool_gauge::HighWater`'s private mark and the
            # bodies of its public methods, which exist in every build.
            "pool-monitor",
            "query-target",
            "reply-source-info",
            "session-reconnect",
            # `session-unicast-accept` and `session-unicast-open` LEFT this list for
            # `DEFERRED`, by the R2386 route: the handshake-stray-message policy's
            # `SessionLinkActions::held_answer_len`, a `pub` method behind a compound cfg that
            # named both, made the claim false. See `session-unicast-accept`'s row there.
            # `session-unicast-open` came back: the held answer's condition is stated once in
            # the build script, as the build cfg `wz_held_answer` (`build.rs`), so
            # `held_answer_len` names no feature, and what this one gates is private items,
            # arms and fields of the open alone.
            "session-unicast-open",
            # R3243 — `transport-batching` LEFT this list, by the R2386 route:
            # the claim was true until the round that staged a batch window in
            # a lent slot made it false. `session_actions` (a `pub mod`) now
            # carries `pub struct BatchLendCounts` and the method
            # `batch_lend_counts` on the session, both behind
            # `all(feature = "transport-batching", feature = "transport-tx-lend")`.
            # Both sites are compound, so it was DEFERRED below as
            # `compound-cfg` beside `transport-tx-lend`, not probed; a method
            # under the bare feature since makes it `impl-method` (its own row).
            # `link-peer` gates the `link_peer` field of the sample, query and reply records
            # (`SampleRef`, `QueryRef`, `ReplyRef`) and of a held reply's row: struct fields and
            # their initialisers, never an item with a path of its own.
            "link-peer",
            # `sample-link-peer`, which `link-peer` turns on, gates that field of the sample record and
            # of the samples kept and carried from one: fields and their initialisers again.
            "sample-link-peer",
            # `transport-closed-whole` (0e1a934192, which added the feature and no row here) gates
            # the private `closed_whole` field of `SessionLinkActions` and the statements that set,
            # read and clear it (`session_actions.rs`), and a statement of the driver loop under
            # `all(codec-close, ..)` (`drive.rs`); the public `note_closed_whole` and
            # `closed_whole` exist in every build and answer `false` without it.
            "transport-closed-whole",
            # The carriers of the pace of a lost link's dials and of a peer's Close taken as final
            # gate more than the generated domain's `cfg!`: fields of `link_life::Reconnect` (its
            # first wait and its growth, and whether a peer's Close ends the dials), their
            # initialisers and the private code of a link's life that reads them, never an item
            # with a path of its own.
            "carries-reconnect-pace",
            "carries-peer-close-final",
            # The carrier of a client's open that holds its endpoint gates, as the two above do,
            # the generated domain's variant and entries of its policy and private fields and
            # methods of a link's life (`link_life::TimesUs::holds`, `LinkData::held`,
            # `LinkData::holds_row`, `UnicastLink::hold`), never an item with a path of its own.
            "carries-connect-holds-endpoint",
        )
    } | {
        # The keys of an endpoint's `#config` a capability of the build reads: each is read only as
        # `cfg!(feature = ..)` in the private rows of the locator grammar
        # (`locator_grammar::TLS_PSK_ROWS`, `PLACE_KEYS`, `QUIC_KEYS`, `LinkKey::DECLARED`, which exist in every build) and by
        # its tests; no policy names it and no `#[cfg]` attaches it to an item.
        f: (
            "no `#[cfg]` in this package attaches this feature to any item; it appears only as "
            "`cfg!(feature = ..)` in the private rows of the locator grammar, which the census "
            "re-derives every run"
        )
        for f in (
            "carries-tls-psk-at-link",
            "link-socket-place",
            "quic-tuning-keys",
            "stream-socket-buffers",
        )
    } | {
        # `link-quic-datagram` (6cf6fa88d2, which added the feature and no row here) gates the
        # variant `endpoint::Scheme::QuicDatagram` of an enum every build has, that variant's
        # element of `Scheme::NAMED` and its match arms (`endpoint.rs`); the row count beside it
        # is a `cfg!`. A variant is no item with a path of its own, and one that goes is an E0599.
        "link-quic-datagram": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "gates one variant of the public `Scheme`, its element and its match arms, which "
            "the census re-derives every run"
        ),
        # `link-dtls` gates the variants `endpoint::Scheme::Dtls`, `link::LinkKind::Dtls` and
        # `link::InterceptorLink::Dtls` of enums every build has, their elements of the lists of
        # each and their match arms (`endpoint.rs`, `link.rs`); the row count beside them is a
        # `cfg!`. A variant is no item with a path of its own, and one that goes is an E0599.
        "link-dtls": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "gates one variant each of the public `Scheme`, `LinkKind` and `InterceptorLink`, "
            "their elements and their match arms, which the census re-derives every run"
        ),
        # `received-loss-count` gates the variants `IterationEvent::FramesMissed` and
        # `IterationEvent::FrameTurnedAway` of an enum every build has (`driver_loop.rs`) and the
        # statements that send them (`drive.rs`, and a group's behind the build cfg
        # `wz_group_counts_loss` of `build.rs`). A variant is no item with a path of its own, and
        # one that goes is an E0599.
        "received-loss-count": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "gates two variants of the public `IterationEvent` and the statements that send "
            "them, which the census re-derives every run"
        ),
        # Which link a Close this session writes names. Its one site is a `cfg!` in the private
        # `close_scope_is_session` (`session_actions.rs`).
        "close-scope-link": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "appears only as `cfg!(feature = ..)` in a private function, which the census "
            "re-derives every run"
        ),
        # Decision D2 of docs/session-lifecycle-intent.md. A marker the secure-channel
        # links turn on; its one `#[cfg]` is the `compile_error!` in `lib.rs` that
        # refuses the lifecycle verbs without it, and
        # `lifecycle-channel-guard-gate.sh` builds that refusal.
        "secure-channel": (
            "a marker with no item: its only `#[cfg]` is the crate-level "
            "`compile_error!` that refuses `session-close-ingress` without it, "
            "which lifecycle-channel-guard-gate.sh builds"
        ),
        # A host preset's selector of the C library's `inet_pton` and `inet_ntop` in place of the
        # core's own address reader and writer. The public readers and writer it reaches
        # (`address_text::read_socket_addr`, `TextOut::push_ip`) exist in every build; what it
        # swaps is the private `use` that names the linked reader, a `let` inside the writer and
        # the crate-private `address_text::host`, beside the `compile_error!` that refuses it
        # on a target with no C library.
        "host-address-text": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "swaps the private reader and writer of an address's text behind public paths that "
            "exist in every build, which the census re-derives every run"
        ),
        # The QoS a link's egress gate may give what it admits. Its condition is stated once in
        # the build script, as the build cfg `wz_egress_qos` beside `wz_egress_gate` (`build.rs`),
        # so no `#[cfg]` in the package names the feature: what that cfg gates is the private
        # `with_qos`, the variant `EgressVerdict::AdmitWith` of a type every gated build has, and
        # the statements of the sends that write a message with the QoS it names.
        "egress-qos-overwrite": (
            "no `#[cfg]` in this package names this feature; its condition is the build cfg "
            "`wz_egress_qos` (`build.rs`), which gates a private function, one variant of "
            "`EgressVerdict` and statements of the sends that apply it, which the census "
            "re-derives every run"
        ),
        # What a link's read keeps owed of its peer's Interests while an answer is under way.
        # Its condition is stated once in the build script, as the build cfg `wz_owes_interest`
        # (`build.rs`), so the public methods the engine keeps them through
        # (`TableViewMut::owe_link_interest` and those beside it, `pubsub.rs`) name no feature;
        # the generated domain of its policy reads the feature itself.
        # A link's keep-alive told from what the session last sent. What it gates is the clock a
        # send stamps its link's line with, a field of `TxRoute` (`transport_tx.rs`), and the
        # statements that read it; the callback type of that clock, `SendClock`, stands in every
        # build, since a type a macro declares is one rustc names no feature for when it is gone.
        "carries-keep-alive-after-send": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "gates the field of `TxRoute` that holds a send's clock, the statements that stamp a "
            "link by it, and the generated domain of its policy, which the census re-derives "
            "every run"
        ),
        "carries-interest-answer": (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; its "
            "condition is the build cfg `wz_owes_interest` (`build.rs`), which gates the methods "
            "that keep a link's owed Interests, and the generated domain of its policy reads it, "
            "which the census re-derives every run"
        ),
    } | {
        # The carriers of a capability a policy turns on (`carries-<capability>`): each is read
        # only as `cfg!(feature = ..)` in the generated domain of its policy
        # (`policy_generated.rs`), a boolean that lets a document select the policy's other values,
        # and the ABI's capability of the same name forwards it (`wz_config.py`, rule 11). The
        # public paths a document is selected through exist in every build.
        f: (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "appears only as `cfg!(feature = ..)` in the generated domain of the policy whose "
            "capability it carries, which the census re-derives every run"
        )
        for f in (
            "carries-multicast-declarations",
            "carries-local-subscriber",
            "carries-local-queryable",
            "carries-advanced-source-retention",
            "carries-advanced-node-clock",
            "carries-advanced-time-grammar",
            "carries-scout-group-socket",
            "carries-scout-rx-verdicts",
            "carries-scout-wildcard-ask",
            "carries-scouting-ext-read-past",
            "carries-tx-fragment-credit",
            "carries-tx-held-wait",
            "carries-dial-address-reader",
            "carries-interest-future",
            "carries-switch-doors",
            # `carries-interest-answer` is not in this list: it has a row of its own above.
            "carries-query-replies-with-final",
            "carries-multicast-send-hold",
            "carries-multicast-loopback",
            "carries-link-admission",
            "carries-handshake-regions",
            "carries-handshake-sieve",
            "carries-ext-body-rules",
            "carries-listen-in-background",
            "carries-accept-pending-close",
            "carries-tls-material-at-link",
            "carries-tls-empty-roots-refused",
            "carries-concurrent-reads",
            "carries-lease-beside-read",
            "carries-reassembly-router",
            "carries-access-acl-multicast",
            "carries-group-tx-coalesce",
            "carries-connect-joins-group",
            "carries-group-link-once",
            "carries-group-key-form",
            "carries-multicast-transport",
            "carries-close-tells-peers",
            "carries-datagram-close-tag",
            "carries-initial-final-every-peer-link",
            "carries-declaration-sync-lose-link",
            "carries-keyexpr-declare-on-interest",
        )
    } | {
        # The build's original (`original-zenoh-pico`, `original-zenoh-c`, `original-zenoh`): read
        # only as `cfg!(feature = ..)`, by `policy::Original`'s selection and the generated
        # domains' `of_original` values, so the build's defaults follow the upstream it presets.
        f: (
            "no `#[cfg]` in this package attaches this feature to a publicly visible item; it "
            "appears only as `cfg!(feature = ..)` where the policies read the build's original, "
            "which the census re-derives every run"
        )
        for f in ("original-zenoh-pico", "original-zenoh-c", "original-zenoh")
    },
    "wz-runtime-tokio": {
        f: (
            "no `#[cfg]` in this package attaches this feature to a publicly "
            "visible item; it gates private items, expressions or struct "
            "fields only, which the census re-derives every run"
        )
        for f in (
            # `access-extauth-usrpwd` is forwarded to the open plan, which reads the dictionary; the
            # method is `wz-auth`'s and the cooperative engine runs it.
            "access-extauth-usrpwd",
            "adminspace-metrics",
            "adminspace-read",
            # `metrics-gzip` is forwarded to `wz-admin` (its metrics leg gzipped as upstream's is,
            # 1dbec26e3a) and gates nothing in this package: the codec and the leg's encoding are
            # `wz-admin`'s, under its feature of the same name.
            "metrics-gzip",
            # `clock-source` is forwarded to `wz-node-time` (`time-hlc` and the clock registry)
            # and gates nothing in this package: the registry is `wz-node-time`'s, which this
            # package re-exports module by module at the paths it has always had.
            "clock-source",
            # `local-subscriber`, `local-queryable`, `interest-future`, `interest-answer` and
            # `zenoh-session-rules` are each forwarded to the session core's carrier of the same
            # name, which puts zenoh's values in the domain of the policies it carries; they gate
            # nothing in this package.
            "local-subscriber",
            "local-queryable",
            "interest-future",
            "interest-answer",
            "zenoh-session-rules",
            # R2684 — `adminspace-router-linkstate` LEAVES this list, by the same
            # route R2571 records above and R2454 before it: the claim was true
            # when written and THIS round falsified it. Serving `linkstate/peers`
            # from a plain peer needed the render seam to be reachable from the
            # peer tier, so the peer forwarder gained a `net_view` method, and
            # `RouterForwarder` carries the same shape today:
            # `#[cfg(feature = "adminspace-router-linkstate")] pub fn peers_net_view`
            # — a `#[cfg]` in this package attaching the feature to a publicly
            # visible item, which is exactly what this list denies.
            #
            # Removed rather than re-worded: the entry is a CLAIM the census
            # re-derives every run, not an exemption, and the honest repair for a
            # claim a change makes false is to withdraw it. The round that
            # falsifies one is the round that owes the withdrawal — the comment
            # above exists because a previous round did not come back for it and
            # two gates reported the same defect.
            #
            # R2827 — `adminspace-write` LEAVES this list by that same route.
            # R2822 made the write surface exist only under the feature, so
            # `lib.rs` now has `#[cfg(feature = "adminspace-write")] pub fn
            # admin_write_permit` at the crate root, a publicly visible item
            # this claim denied. The hosted run for R2822 (35951692857) is
            # where it surfaced: this module reported the feature as both
            # probed and declared, and `feature_public_surface_census` reported
            # the declaration as false. The round that falsified it did not
            # come back for it; this one does.
            "config-mutate-runtime",
            # `declarations-synced-event` gates the observer's firing of the
            # final declarations and a listener's private registration with it;
            # the listener's event type exists in every build.
            "declarations-synced-event",
            # `session-extcompression` and `transport-lowlatency` are forwarded to the session
            # core and reached here through a session's one offer (`SessionOffer`), which every
            # build has; what they gate in this package is inside private functions and tests.
            "session-extcompression",
            "transport-lowlatency",
            # `ext-pubsub-sample-miss-detection` LEFT this list for `DEFERRED`, by the R2386
            # route: `AdvancedPublisher::emit_heartbeat_once`, which sends the publisher's beacon
            # at once, is a `pub` method under the bare feature.
            "multicast-declarations",
            # `remote-declaration-watch` gates the reading of the peer an event is stamped
            # with, inside a private function; the event's field and `DeclEvent::peer` exist
            # in every build and say `None` without it.
            "remote-declaration-watch",
            "reply-source-info",
            # R2684 — TWO features this package declared and no table decided
            # about, both added by recent rounds that did not come back for the
            # declaration. Neither is new work: they were already silent when
            # this round started, and the axis calls that silence the thing it
            # exists to refuse.
            #
            # `rest-http-bridge` (R2680, mine) is a MARKER with no forward, and
            # it appears in this package ONLY as `cfg!(feature = ..)` — a runtime
            # boolean inside the private `compiled_plugin_ids`, never a `#[cfg]`
            # on an item. The claim above names expressions in terms, so it is
            # true of it literally rather than by stretch.
            #
            # `session-close-ingress` (R2678) forwarded to wz-session-core and
            # gated one integration-test crate root (`tests/`), which is not a
            # publicly visible item of this library either.
            #
            # R2973 — that second sentence STOPPED BEING TRUE at R2721
            # (2026-09-19): `pub mod session_lifecycle_open` is gated on it, in
            # `lib.rs`. `session-close-ingress` MOVED to `DEFERRED` below. Nobody
            # saw it for eleven days because that `all(..)` names six features,
            # rustfmt wraps it, and the census read only the first line.
            "rest-http-bridge",
            # R2667 — `router-connect-reconcile` LEAVES this list, the same way
            # and for the same kind of reason `access-extauth-usrpwd` did above.
            # The round that falsified it wired `connect/endpoints` into the
            # runtime-mutable surface, and doing that needs a sink the config
            # seam can name: `accept_loop.rs` now gates `pub trait
            # ConnectEndpointsSink` on this feature, with `ConfigSinks`'s
            # `with_connect_endpoints` builder and `WzConfig`'s
            # `reconfigure_connect_endpoints` beside it. ⚠ Unlike R2571 this did
            # NOT go unnoticed for a round: the census refused the push that
            # introduced it, which is the behaviour the note above wanted.
            # R2912 — `routing-routes` gates NO item at all now: it names the
            # routes the mesh forwarders compute, delivered whole by
            # `routing-peer`, since the `routing_forward` module it gated was
            # retired with the `RouteTable` engine.
            "routing-routes",
            # `storage-backend-filesystem` is a forward: the filesystem volume is
            # `wz-storage-filesystem`'s, and this package gates only its tests on it.
            "storage-backend-filesystem",
            # `storage-aligner` and `storage-replication` are forwards to `wz-storage`'s features
            # of the names; the exchange on a session is `wz-storage-host`'s.
            "storage-aligner",
            "storage-replication",
            "storage-history",
            "storage-mgr-complete-flag",
            # `storage-mgr-dynamic-volume-loading` is a forward: the loaded volume is
            # `wz-storage-volumes`' (`dynamic_volume`), which the volume a document
            # declares resolves to, and this package gates nothing public on it.
            "storage-mgr-dynamic-volume-loading",
            "storage-mgr-strip-prefix",
            "storage-mgr-wildcard-updates",
            "switchboard",
            # `tracing-instrument` picks which body the crate-private
            # `runtime_pool::in_caller_span` has (the caller's span carried or not), and every spawn
            # of the crate calls it, so no public item carries the feature.
            "tracing-instrument",
            # `tracing-spans` opens the spans of upstream's routing (`demux`, `register_subscriber`,
            # `register_queryable`) inside the router core's functions
            # (`wz_router_core::routing_spans`), each of one signature with the feature or without
            # it, and a session's sinks installed by crate-private functions, so no public item
            # carries the feature.
            "tracing-spans",
            "transport-compression",
            # `transport-fragmentation` gates no entry point below: a receiver alone bounds what
            # it rejoins, and what the feature gates here is crate-private and tests.
            "transport-fragmentation",
            "transport-link-tls-keylog",
            # `routing-interceptor-hotreload` is forwarded to `wz-router-core` (and brings
            # `routing-peer`) and gates nothing in this package: the interceptor cache it turns on
            # is the router core's. ea2f0de167 took it off this package's `impl-method` row when
            # the router moved there and put it in no table.
            "routing-interceptor-hotreload",
        )
    } | {
        # The entry points b6d457a15e gave `RouterForwarder` when it compiled the router in
        # this crate (`router_forward/forwarder.rs`, `entry_points!`) are written as `fn`
        # lines inside the macro call, each under its feature, and the macro makes them `pub`:
        # `attach_mcast_group`, `host_token` and the token readers,
        # `linkstate_regions_text` and `routers_net_view`. No `#[cfg]` the census reads
        # attaches these features to an item written `pub`, and a method that goes is an
        # E0599, not the E0432/E0433 this axis adjudicates, so there is no path to probe. The
        # rest of their sites are trait-impl methods (`face_forwarder.rs`,
        # `router_engine.rs`), statements, tests and compound cfgs on crate-private items.
        # `adminspace-router-linkstate` LEAVES this list again: it gates
        # `router_forward::RouterTableLimits`, the view of the router tables' limits a host
        # holds, a `pub struct` under a simple cfg, so the probe derived off the module tree is
        # its decision. The other three left `DEFERRED` with ea2f0de167.
        f: (
            "no `#[cfg]` in this package attaches this feature to an item written `pub`; "
            "the public methods it gates are `RouterForwarder`'s entry points, written as "
            "`fn` in the `entry_points!` call, which the census re-derives every run"
        )
        for f in ("router-multicast-faces",)
    },
    # The features that gate a crate-root module are probed off the root; this one
    # moved here from the core's list with the module whose fields it gates
    # (server-layer split, step 4).
    "wz-storage": {
        "storage-mgr-wildcard-updates": (
            "no `#[cfg]` in this package attaches this feature to a publicly "
            "visible item; it gates private items, expressions or struct "
            "fields only, which the census re-derives every run"
        ),
    },
    # Server-layer split, step 7: the admin space arrived with these three, and the sentence
    # the core's row said of them holds of the same `#[cfg]`s here, which the census
    # re-derives. `adminspace-fixed` and `adminspace-write` gate the crate-root modules,
    # probed off the root. `adminspace-core` joins them: what it gates on its own here is
    # the heap half of the `SessionAdminRow` trait (`admin_links`, `admin_session`),
    # items of a trait and not of a module, which the census counts as no public item;
    # the core's `LinkEndpoints::into_strings` it gated there is `alloc`'s now.
    "wz-admin": {
        f: (
            "no `#[cfg]` in this package attaches this feature to a publicly "
            "visible item; it gates private items, expressions or struct "
            "fields only, which the census re-derives every run"
        )
        for f in (
            "adminspace-core",
            # The metrics leg's registry encoder, which writes what its holder hands it: the
            # statements of the leg's body and the tests of them.
            "adminspace-stats",
            "adminspace-introspection-handlers",
            "adminspace-plugins-handlers",
            # `adminspace-router-linkstate` LEAVES this list by the route the runtime's row
            # records for it (R2684): the text of a region's graph became
            # `adminspace::single_hop_graph_text`, a `pub fn` under a simple cfg that the
            # runtime crate calls, so the feature gates a public path here and the probe
            # derived off the module tree is its decision.
            # The core's fixed backing, forwarded as the shells forward it: a selector that
            # gates nothing in this package.
            "session-slot",
        )
    },
    # Every non-default feature of the application frame gates a public module a consumer types
    # the path of, probed off the module tree: the empty entry the table-agreement check asks of
    # a package on the axis, saying that no feature of it is declared to gate nothing.
    "wz-app-frame": {},
}

# package -> feature -> why it is not probed YET, though it does gate a public
# item. A THIRD state, and it earns its place rather than being an escape
# hatch: `feature_public_surface_census.py` reads this table as the workspace's
# waiting list, prints its size beside the denominator every run, and FAILS
# both on a name here that no longer gates a public item AND on a
# public-gating feature that appears in none of the three tables. The list can
# therefore shrink or be corrected, but it cannot grow in silence.
#
# R2195 emptied the SUBMODULE half of this list: `submodule_probes` now follows
# the `pub mod` chain and names the whole path, so eighteen features that were
# waiting on "the path is not derivable" are probed instead. What is left is
# ONE reason, and it is a fact about rustc rather than about this workspace.
#
# MEASURED on rustc 1.97.0, first by widening the axis and then again when the
# submodule walk was written: when an item is gated by a COMPOUND cfg -- an
# `any(...)`, an `all(...)`, a target predicate -- the note reads "the item is
# gated here" and NAMES NO FEATURE. This axis exists to hold down the property
# that a consumer is told WHICH feature is missing, so a compound-gated item
# cannot be its witness: the probe would fail for a reason that is not the
# defect. Every feature below gates its only public item that way.
#
# `transport-link-tls` is NOT here, and the difference is the point: it has a
# simple-cfg item too, and the derivation prefers that one.
DEFERRED: dict[str, dict[str, str]] = {
    "wz-capture": {},
    "wz-runtime-tokio": {
        **{
            f: (
                "@defer compound-cfg -- every public item it gates is behind a "
                "COMPOUND cfg, and rustc's note for those reads 'the item is "
                "gated here' without naming a feature -- measured on 1.97.0"
            )
            for f in (
                "live-capture",
                # R2973 — `session-close-ingress` LEFT this list when the lifecycle
                # queries gave it public sites under a SIMPLE cfg (the
                # `lifecycle_query` re-export, the two session directories and the
                # forwarders' `lifecycle_directory`): it was deferred only because
                # its one public site was compound, and a probe can now name it.
                "time-hlc",
                # R3397 -- `timestamp-wall-clock` gates the SAME `pub mod timestamp_source`
                # as `time-hlc` above, whose cfg is an `any(..)` over four features.
                "timestamp-wall-clock",
                # Open-debt item 911 -- `transport-link-raweth` LEFT this list when the
                # `raweth_link` re-export gave it a public site under a SIMPLE cfg
                # (`lib.rs`), so a probe can now name it, as `session-close-ingress` above.
                "transport-link-unixpipe",
                # R2973 — `transport-link-unixsock` JOINED this list, and the
                # round that made it true is this one: `pub mod unixsock_pipeline`
                # was gated on the feature alone (and so PROBED) until the module
                # was put behind `all(feature, unix)`, because upstream compiles
                # its unixsock link on a Unix only. The census flagged the feature
                # on the first run after the change, the ratchet the note above
                # promises. Both public sites are compound (`lib.rs`), which the
                # census re-derives.
                "transport-link-unixsock",
                "transport-link-vsock",
            )
        },
        # The SECOND reason, and R2195 found it by building probes for these
        # and watching them fail with a bare E0432 and NO note: what they gate
        # is a METHOD inside an `impl` block, spelled `Type::name` and never
        # `module::name`. Turning the feature off removes a method, which rustc
        # reports as E0599 -- a different diagnostic from the E0432/E0433 pair
        # this axis is about. The census still counts them in the denominator
        # because they ARE public surface; separating "public path" from
        # "public method" there is the work that would retire this class.
        **{
            f: (
                "@defer impl-method -- it gates only METHODS inside `impl` "
                "blocks, so there is no `module::name` path to import; "
                "removing one is an E0599, not the E0432/E0433 this axis "
                "adjudicates"
            )
            for f in (
                # R2686 — `adminspace-introspection-handlers` LEFT this list,
                # by the very route the note below describes for its sibling,
                # and the note is why this took one measurement rather than an
                # argument. R2683 added `pub struct RouterDeclarationsView`
                # under a bare `#[cfg(feature = "adminspace-introspection-
                # handlers")]` at `crates/wz-runtime-tokio/src/router_forward.rs`
                # — a MODULE-LEVEL site under a simple cfg, which is the shape
                # `derived_probes` reads off the crate root. The deferral's
                # claim, "it gates only METHODS inside `impl` blocks", became
                # false the moment that type landed, and the gate said so by
                # refusing: probed and deferred cannot both be true.
                #
                # ⚠ THE ROUND THAT MADE IT FALSE IS NOT THE ROUND FIXING IT.
                # R2683 never pushed, so no gate ever graded its tree; this is
                # the adopting round paying a ratchet it did not feed.
                # R2684 — `adminspace-router-linkstate` is NOT here, and the
                # round that nearly put it here records why. It left this
                # package's `NO_PUBLIC_PATH` when a forwarder's `net_view` (today
                # `RouterForwarder::peers_net_view`) falsified that claim, and `@defer impl-method` was the obvious
                # next home: a `pub fn` in an `impl` has no `module::name` path.
                # Then gating the view TYPE on this feature — the repair for the
                # dead-code the diagnostic's own probe build found — gave it two
                # MODULE-LEVEL sites under a simple cfg, which is the shape
                # `derived_probes` reads off the crate root. So it is probed, not
                # deferred, and nothing is typed here for it. That held until the view
                # type left this crate for the router core; it is in this package's
                # `NO_PUBLIC_PATH` now.
                #
                # R2855 — `transport-stats` LEFT this list by the R2686 route a
                # third time. R2848 added `pub struct MulticastTransportStats`
                # under a bare `#[cfg(feature = "transport-stats")]` in the
                # public module `multicast_glue`, which `submodule_probes`
                # reads, so the feature became probed and this row false. The
                # refusal stayed invisible because Layer C1bn is fail-fast and
                # an intermittent uring red ahead of this gate kept it
                # unreached (hosted run 36064882812: 3 of 13 legs).
                #
                # `access-acl-multicast` gates `InterceptorConfig::with_govern_multicast`
                # and its field, and three methods of the multicast `Session`
                # (`set_group_link_subject`, `ingress_gate`, `install_ingress_gate`):
                # all inside `impl` blocks, none at module level, so there is no
                # `module::name` for a probe to import.
                "access-acl-multicast",
                # `event-ring` is forwarded to `wz-node-time`, whose event log it turns on, and
                # gates one method of this package, `SnapshotService::with_event_log`, which
                # takes the log whose loss a snapshot states.
                "event-ring",
                # `ext-pubsub-sample-miss-detection` gates one method of this package,
                # `AdvancedPublisher::emit_heartbeat_once`, which sends the publisher's beacon at
                # once; the rest is the beacon's job, the field that holds it and its sender.
                "ext-pubsub-sample-miss-detection",
                "liveliness-get",
                # `resource-snapshot` LEFT this list when `pub mod resource_snapshot_host` and
                # `pub struct RouterMessagesView` gave it module-level sites under a simple cfg,
                # which the axis probes; it had been here for the one method `OpenedSession::
                # message_reading`, which is still a method and is now one of its sites.
                # `router-multicast-faces`, `routing-interceptor-hotreload`,
                # `routing-token-tables` and `transport-fragmentation` LEFT this list when the
                # router moved to `wz-router-core` (ea2f0de167). The three that gate the entry
                # points b6d457a15e brought back are in this package's `NO_PUBLIC_PATH`, with
                # `adminspace-router-linkstate`: see the note there.
                # `routing-token-tables` gates one method of this package written `pub`,
                # `RouterDeclarations::tokens`, the token leg of the router's declarations view,
                # which reads the core's token tables; its entry points are `RouterForwarder`'s.
                "routing-token-tables",
                # `shared-key-ids` gates one method of this package, `Session::install_link_keys`,
                # which hands a face session the dictionary and its link's key-wire form.
                "shared-key-ids",
            )
        },
        # The THIRD reason, and the axis found it by building the probe and
        # watching it SUCCEED. `link_interfaces::multicast_iface_selector_v4`
        # is declared twice -- once under the feature, once under `not` -- so
        # turning it off swaps the body and leaves the path in place. There is
        # nothing for a consumer to be told about, because nothing disappears.
        # The derivation now sees such twins and declines them, and this row
        # records the one that taught it.
        "locator-iface": (
            "@defer cfg-not-twin -- the only path it gates has a `cfg(not(...))` "
            "twin, so the feature swaps an implementation rather than removing "
            "a path; there is no resolution error for rustc to annotate"
        ),
    },
    # R2912 — sixteen now: `routing-routes` left this package with the
    # `RouteTable` engine it gated, so it has no site here to agree with.
    # R2207 — the seventeen this package's own features landed on when the axis
    # took it. NOT written from a reading: the row was left EMPTY, the census
    # was run, and it named exactly these seventeen as decided nowhere. Their
    # split into the two classes below is derived the same way -- for each
    # feature, every `#[cfg]` in this package that attaches it to a public item
    # was read for whether the attribute is compound and whether the item sits
    # at column zero. The census now re-derives both every run and FAILS on a
    # name whose sites stop agreeing with its marker, so neither list can rot
    # into a permission slip.
    "wz-session-core": {
        **{
            f: (
                "@defer compound-cfg -- every public item it gates is behind a "
                "COMPOUND cfg, and rustc's note for those reads 'the item is "
                "gated here' without naming a feature -- measured on 1.97.0"
            )
            for f in (
                # Server-layer split, step 7: `adminspace-write` and `adminspace-core` left
                # this list with the package, as every admin feature did (the wz-admin
                # crate's now, under the same names). `connect-endpoints` left it too: with
                # `adminspace-write` gone, `pub mod connect_endpoints` is behind the bare
                # feature, a simple site the root probe reads.
                # `attachment-bytes` LEFT this list: `pub mod attachment` is at the crate root
                # under the bare feature now that a build without a heap holds an attachment's
                # reader too, a simple site the root probe reads, so the feature is probed there.
                # `bounded-heapless` joins from the methods list below: its two accessors of
                # `ApplicationLayerObserver` (`reply_refusals`, `request_refusals`) carry no
                # cfg since the reply and final stages hold the session's quota on every backing,
                # and what it still gates is the choice of the storage policy, under compound
                # attributes alone (`all(alloc, not(..))` and `any(not(alloc), ..)`).
                "bounded-heapless",
                # `test-doors` LEFT this list: `multicast_dispatch::RowRead`, what a test reads a
                # row of a group's table as, is behind the bare feature in a public module, which
                # `submodule_probes` reads.
                # R3291 -- `bounded-heapless` LEFT this list by the R2686 route.
                # It was here because every public item it gated sat behind
                # `any(test, doc, not(feature = ..))` (the closure-taking
                # registry wrappers turning it ON removes). S9a then added
                # public items under a bare `#[cfg(feature = "bounded-heapless")]`
                # in the public modules `observer` and `reply_stage`, which
                # `submodule_probes` reads, so the feature became probed and this
                # row false. The merge of that branch did not run this gate.
                "codec-fragment",
                # `codec-hello` and `codec-linkstate` LEFT this list by the R3291
                # route. The SCE pin past ADR 0077 section 7 took the default
                # profile from the codecs whose lists the protocol bounds by
                # nothing, and `transport_profile::owned` names their owned forms
                # at the transport profile under a bare `#[cfg(feature = ..)]`, so
                # both features now gate public items a probe reads.
                "codec-scout",
                # `carries-interest-answer` LEFT this list for `NO_PUBLIC_PATH` (see its row
                # there) once the methods that keep a link's owed Interests moved behind the
                # build cfg `wz_owes_interest`, which names no feature.
                # MOVED HERE from `NO_PUBLIC_PATH`: the word a link's promises of room are
                # counted in, owned by the row that holds the link, is `pub mod promise_word`
                # (`lib.rs`), and the link is lent it by `BoxedLinkDriver::lend_promises`
                # (`link.rs`), both behind an `all(..)` with `target_has_atomic`.
                "room-promises",
                # R2973 — MOVED HERE from `NO_PUBLIC_PATH`. Its claim was that
                # it gates no public item, and R2386's note in that table
                # already recorded one such claim failing (`declare-final`); this
                # one failed the same way and was not seen, because all three of
                # its public sites sit behind an `all(..)` that rustfmt wraps
                # onto several lines and the census used to read only the first
                # line of an attribute. All three are compound
                # (`session_actions.rs`), which is exactly `compound-cfg`.
                "declare-keyexpr",
                # Round 3301 -- `declare-queryable` MOVED HERE from the method-only
                # list below. S9 put its three public sites behind compound cfgs
                # (`session_actions.rs`), so "every public item it gates is a method
                # under a simple cfg" is no longer what the sites show, and rustc
                # names no feature for a compound one: the word that is true is this
                # one.
                "declare-queryable",
                # `declare-final` joins: with the owned declaration builders deleted, its public
                # sites are the group's keyexpr answers (`GroupKeyexprAnswers`, `KeyexprAsk`,
                # `multicast_reply_sink.rs`), each behind an `all(..)` with `codec-declare`,
                # `storage-profile` and the answering kinds.
                "declare-final",
                # `declare-subscriber` joins: its public sites (the subscriber interest's replies in
                # `pubsub`, the owned declare in `session_actions`, the observer's declare replies)
                # are each behind an `all(..)` or `any(..)` with `interest-answer`, `alloc` or
                # `liveliness-token`; what it gates under its bare name is struct fields alone.
                "declare-subscriber",
                # `declare-token` MOVED HERE from the method-only list below, as
                # `declare-queryable` did, for the same reason: the slot node's token
                # needed `send_declare_token` to write from the caller's text with no
                # allocator, so the owned form (`prepare_declare_token`, and the reconnect
                # cache `cache_token_declaration`) is `all(declare-token, alloc)` now, and
                # every public site the feature gates is under a compound cfg
                # (`session_actions.rs`).
                "declare-token",
                # `no_std` MOVED HERE from `NO_PUBLIC_PATH` (see the note there). The
                # 64-bit word of the node clock exists where the target has a 64-bit atomic
                # or `no_std` brings `portable-atomic` to provide one, so `pub mod hlc` is
                # behind `any(target_has_atomic = "64", feature = "no_std")`: one public
                # site, compound, which rustc's note for a compound cfg does not name.
                "no_std",
                # `declare-undeclare` is back on this list: what it gates in public is the
                # retraction of an AGGREGATE answer (`mark_aggregate_announced`,
                # `take_aggregate_retract` in `pubsub.rs`), which reads the peer's kept
                # Interest row, so each site is behind `all(interest-future,
                # declare-undeclare)`, with `declare-subscriber` where the registry wraps it.
                # Under its bare name it gates fields and private code alone.
                "declare-undeclare",
                # `heap-tables-refused` is a selector a final build names: the one public item
                # it gates, `slot_map::HeapRowsRefused` (the growable policy's rows' column in a
                # build that refuses that policy's tables), is behind
                # `all(alloc, heap-tables-refused)`, and it appears otherwise only as `cfg!` in
                # the constant `slot_map::HEAP_TABLES_REFUSED`, which exists in every build.
                "heap-tables-refused",
                # `liveliness-by-key` gates one public item, `PinnedFanOut::beside`
                # (`session_tables.rs`), behind `any(liveliness-by-key, link-sets)`: the
                # holders it hands a walk (`link_restriction::KeyHolders`) are in every build.
                "liveliness-by-key",
                # `paced-window` gates the window a session's own senders write: its public sites
                # are the methods `pace_link_window`, `end_paced_window` and `flush_paced` of
                # `SessionLinkActions`, each behind `all(paced-window, target_has_atomic = "ptr")`.
                "paced-window",
                #
                # `pubsub-delete` and `pubsub-put` were moved here from
                # `NO_PUBLIC_PATH` (see the note there): the
                # in-place delivery's fallback counts and their getter, both
                # behind `all(alloc, any(pubsub-put, pubsub-delete))`.
                "pubsub-delete",
                "pubsub-put",
                # Three join with `QueryOptions` (`query_options.rs`, moved down from
                # `wz-runtime-tokio`), each gating its public items under a compound cfg:
                # `query-timeout` the constant `DEFAULT_QUERY_TIMEOUT_MS`
                # (`any(query-timeout, liveliness-get)`), `query-consolidation` the method
                # `effective_consolidation` (`all(query-get, query-consolidation)`), and
                # `query-queryable` the method `matching_needs_complete`
                # (`any(declare-queryable, query-queryable)`).
                "query-consolidation",
                "query-queryable",
                "query-timeout",
                # `rx-path-counts` gates the receive's count of the paths its units took
                # (`unicast_rx::RxPathCounts` and its accessor), which only a receive in place
                # has: each site is behind `all(rx-in-place, rx-path-counts)`.
                "rx-path-counts",
                # `reply-egress-gate` compiles in the egress admission of the replies a session
                # sends. Both of its public items, the gate's type `ReplyEgressGate` and
                # `SessionLinkActions::set_egress_reply_gate` that installs one, are behind
                # `all(reply-egress-gate, any(codec-response, liveliness-token,
                # declare-subscriber))` (`session_actions.rs`), a compound cfg; the reader a
                # reply passes through (`reply_egress_verdict`) exists in every build with the
                # codec and admits every reply without it.
                "reply-egress-gate",
                # `session-matching` LEFT this list: the form a matching Interest is asked in
                # (`declare_form::InterestForm`, `InterestAsk`) is under the bare feature, a simple
                # site the submodule probe reads, so the feature is probed there.
                # `session-unicast-accept` is in the methods list below. `session-unicast-open`
                # left this list for `NO_PUBLIC_PATH` (see the note there) once the held answer's
                # reader `SessionLinkActions::held_answer_len` moved behind the build cfg
                # `wz_held_answer`, which names no feature.
                # `transport-batching` LEFT this list: see its own row below.
                # `transport-tx-lend` LEFT this list: the session's count of the frames it built
                # in a lent slot and the ones it built itself (`session_actions::FrameLendCounts`
                # and `frame_lend_counts`) are under the bare feature in a public module, a
                # simple site the submodule probe reads, so the feature is probed there.
            )
        },
        **{
            f: (
                "@defer impl-method -- it gates only METHODS inside `impl` "
                "blocks, so there is no `module::name` path to import; "
                "removing one is an E0599, not the E0432/E0433 this axis "
                "adjudicates"
            )
            for f in (
                # `addressed-gets` narrows a pending get to one node's replies and Final. What it
                # gates in public is METHODS of `SessionTables` under a simple cfg
                # (`admit_answers_only_of`, `answer_leg_from`) and one under an `all(..)`
                # with `storage-profile` (`admit_reply_from`); the rest is the row's private
                # `answerer` field.
                "addressed-gets",
                # `action-trace` keeps the session machine's action counters. Their type
                # (`action_trace::ActionTrace`) is in every build; what the feature gates in
                # public is the reader `SessionLinkActions::trace_snapshot`, a METHOD under a
                # simple cfg, and the counters' slot on the session, a field.
                "action-trace",
                # `declaration-aggregation` keeps the row an aggregate's subscribers stand on and
                # the filter its publishers share. What it gates in public under a simple cfg is
                # METHODS (`EntityAsk::untold`, `SubscriberRow::untold`,
                # `SessionTables::declare_aggregate_filter`) and variants of enums every build has
                # (`DeclaredTable::Aggregates`, `ListenerKind::Aggregate`, `EntityAsk::Aggregate`).
                "declaration-aggregation",
                # `filter-room` keeps bytes of an ABI's with a write filter's row. What it gates in
                # public under a simple cfg is METHODS (`SessionTables::keep_filter_room`,
                # `WriteFilterRow::room`, `KeyMaker::room`, `ByteBacking::room`,
                # `KeySpace::room`); the holder of the bytes is private.
                "filter-room",
                # `filter-listeners` keeps a count of the matching listeners reserved for a write
                # filter's row. What it gates in public under a simple cfg is METHODS
                # (`SessionTables::reserve_matching_listeners`,
                # `WriteFilterRow::reserved_listeners`); the count of those taken is private.
                "filter-listeners",
                # `fragment-pacing` tells a link that paces its fragments the session's time. What it
                # gates in public under a simple cfg is METHODS; the route's own holder of that time,
                # `transport_tx::RoutePacing`, is behind an `all(..)` with `session-unicast`, whose
                # link's state it holds.
                "fragment-pacing",
                # `growing-chains` gates `HeapByteCells::try_growing`, a table whose buffers
                # start empty and grow as they are written, a METHOD under a simple cfg; the
                # rest is the table's private `grows` field and the claim's room.
                "growing-chains",
                "declare-interest",
                # `keyexpr-declare-on-use` keeps what a link under `on-use` was told. What it gates
                # in public is METHODS under a simple cfg: `LinkKeys::declares_on_use`,
                # `was_told`, `note_told` and `retracts`, and
                # `SessionLinkActions::declares_on_use`.
                "keyexpr-declare-on-use",
                # `link-loss-count` LEFT this list: the messages a send place lost at once
                # (`send_place::LostMessages`) are under the bare feature in a public module, a
                # simple site the submodule probe reads, so the feature is probed there.
                # `link-loss-detail` keeps the detail of a loss beside that count. What it gates
                # in public under a simple cfg is METHODS (`TransportTx::framed_data_lost_this_life`,
                # `SessionLinkActions::link_framed_data_lost_at`) and fields of types every build
                # with the count has (`LostMessages::framed_data`, `PlaceMessage::control`).
                "link-loss-detail",
                "multicast-declarations",
                # `session-unicast-accept` gates a link's place in its session's receive pool,
                # METHODS of `link::records::RxRegion` under a simple cfg (`pooled`, `idle`,
                # `starved`, `leave`, `is_pooled`), and the cookie key's reader
                # `CookieKey::signing_key` under an `all(..)` with `accept-cookie`.
                "session-unicast-accept",
                # The five metadata features of a publish join: `PublishOptions` moved here
                # from `wz-runtime-tokio` (`publish_options.rs`), and what each gates is its
                # `with_*` setter (`with_qos`, `with_priority`, `with_congestion_control`
                # and `with_express` for `pubsub-qos`), METHODS of that type.
                "pubsub-attachment",
                "pubsub-encoding",
                "pubsub-qos",
                "pubsub-source-info",
                "pubsub-timestamp",
                "query-attachment",
                # The requesting end's features join with `QueryOptions` (`query_options.rs`,
                # moved down from `wz-runtime-tokio`): what each gates is METHODS of that type
                # (`expected_finals`, the `effective_*` readings and `query_metadata` for
                # `query-get`; `with_parameters` and `with_accept_replies` for
                # `query-selector-parameters`). `query-consolidation` and `query-queryable`
                # gate one method each under a compound cfg, so they are `compound-cfg` above.
                "query-get",
                "query-reply-err",
                "query-selector-parameters",
                "query-source-info",
                "query-value",
                # `rx-in-place` gates the in-place receive's METHODS under a simple cfg
                # (`UnicastRx::dispatch_datagram`, `UnicastTransport::on_datagram` and those
                # beside them); the count of its paths, a path of its own, is `rx-path-counts`
                # above.
                "rx-in-place",
                "switchboard",
            )
        },
        # R3243 moved it to `compound-cfg` from `NO_PUBLIC_PATH`: its two public sites then, the
        # per-reason staging count `BatchLendCounts` and the session's `batch_lend_counts`, are
        # both behind `all(transport-batching, transport-tx-lend)`. The count of a conduit's
        # staged messages (`SessionLinkActions::batch_staged_messages`) came since under the bare
        # feature, so "every public item it gates is compound" stopped being true. What is under
        # a simple cfg is that METHOD alone, and the compound two name no feature to rustc
        # either, so there is still no path an import could probe: the word the sites show is
        # this one.
        "transport-batching": (
            "@defer impl-method -- the one public item it gates under a simple cfg is a METHOD "
            "(`batch_staged_messages`), with no `module::name` path to import, and the struct "
            "and method it gates beside `transport-tx-lend` are behind an `all(..)`, for which "
            "rustc's note names no feature"
        ),
        # `peer-row-pools` keeps what a peer writes by its own choice in rows lent at the open.
        # The public items it gates under a simple cfg are the module-level functions
        # `peer_tables::lend_peer_pools`, `peer_tables::lay_peer_pools` and
        # `peer_tables::peer_pool_counts`, each with a `cfg(not(..))` twin of the same signature
        # that lends and lays nothing or answers `None`, so those paths resolve in every build.
        # What a build without it loses in public, `id_map::IdAliases`, is behind
        # `all(alloc, peer-row-pools)`, for which rustc's note names no feature, and what lists a
        # key's token rows is behind the build cfg `wz_token_lists`, which names none either.
        "peer-row-pools": (
            "@defer cfg-not-twin -- every public path it gates under a simple cfg has a "
            "`cfg(not(...))` twin, so the feature swaps a function body rather than removing a "
            "path, and what does disappear is behind an `all(..)` or a build cfg"
        ),
        # `listen-set` gives a listener entry a budget of handshakes of its own. The one public path
        # it gates under a simple cfg, `listen_shares::ListenShares`, has a `cfg(not(..))` twin of
        # the same name that states no entry, so the path resolves in every build; the rest it
        # gates is the METHODS of that type (`of`, `share`, `states_any`, `kept`).
        "listen-set": (
            "@defer cfg-not-twin -- the one public path it gates under a simple cfg "
            "(`listen_shares::ListenShares`) has a `cfg(not(...))` twin, so the feature swaps "
            "a type's body rather than removing a path; the rest is METHODS of that type"
        ),
        # `initial_sn::derive_initial_sn` is declared twice, once under the feature (a compact pure
        # function of the two zids) and once under `not` (zenoh's SHAKE128), so turning the feature
        # off swaps the body and leaves the path in place: nothing disappears for rustc to annotate.
        # `face-departures` holds a face's departure for its watchers. What it gates in public
        # under a simple cfg is METHODS: `link_life::Effects::departs`,
        # `UnicastLink::read_departure` and `LinkIo::departure` (a provided method).
        "face-departures": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD, "
            "with no `module::name` path to import"
        ),
        # `publish-targets` addresses a publish to a set of nodes. What it gates in public is the
        # field `PublishOptions::target_nodes`, the METHOD `PublishOptions::with_target_nodes` and
        # the variant `PublishStatement::TargetNodes`: the set's type (`peer_target::TargetNodes`)
        # and its reader `target_nodes()` are in every build, so every path stays.
        "publish-targets": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD, "
            "a variant or a field, with no `module::name` path to import"
        ),
        # `publish-reached-targets` lets a publish go to the nodes of a list that are reached. What it
        # gates in public is the METHOD `TargetNodes::reached`, and beside it a private field: the
        # type and `TargetNodes::all_or_none`, which says which of the two a publish states, are in
        # every build, so every path stays.
        "publish-reached-targets": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD, "
            "with no `module::name` path to import"
        ),
        # `publish-fallback` lets a publish to one node fall back to its groups. What it gates in
        # public is the field `PublishOptions::node_fallback` and the METHOD
        # `PublishOptions::with_node_fallback`: the fallback's type, its decision
        # (`peer_target::fallback_leg`) and its reader `node_fallback()` are in every build, so
        # every path stays.
        "publish-fallback": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD "
            "or a field, with no `module::name` path to import"
        ),
        # `row-name-lists` lets a row of a configuration document hold a list of names. What it
        # gates in public is the METHOD `json5_rows::Row::names` and the variant
        # `json5_rows::RowValue::Names`: `Row` and `RowValue` are in every build, so every path
        # stays.
        "row-name-lists": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD "
            "or a variant, with no `module::name` path to import"
        ),
        # `carries-link-takeover` lets a link taken off a port take the place of the ones its node
        # held. What it gates in public is the METHODS `LinkBook::take_over_links` and
        # `LinkRegistry::taking_over`, and beside them a private field: the admission's types are
        # in every build that has the admission, so every path stays.
        "carries-link-takeover": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD, "
            "with no `module::name` path to import"
        ),
        # `carries-zenoh-session-rules` gates the rows the session's close keeps for their keys
        # (`closed-entity-key`): the tables' methods that read and let go of them, and variants.
        "carries-zenoh-session-rules": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD, "
            "with no `module::name` path to import"
        ),
        "initial-sn-compact": (
            "@defer cfg-not-twin -- the only path it gates has a `cfg(not(...))` "
            "twin, so the feature swaps an implementation rather than removing "
            "a path; there is no resolution error for rustc to annotate"
        ),
        # `told-link-facts` gates the field `NumberedRow::said` and the METHOD that fills it: a
        # row told is the same type in every build, so every path stays.
        "told-link-facts": (
            "@defer impl-method -- every public item it gates under a simple cfg is a METHOD, "
            "a variant or a field, with no `module::name` path to import"
        ),
        # `row-said-at` names, in each row of a face's link, where the engine that made it keeps
        # what the link said (`face::SaidAt`). The type and its `NONE` are declared twice, under
        # the feature (a place and a generation) and under `not` (no field), so turning it off
        # swaps the type's fields and leaves every path in place.
        "row-said-at": (
            "@defer cfg-not-twin -- the only path it gates has a `cfg(not(...))` twin, so the "
            "feature swaps the type's fields rather than removing a path; there is no "
            "resolution error for rustc to annotate"
        ),
        # Its simple-cfg public items with no twin (`SIGNING_KEY_MAX`, the fixed `SessionBytes`)
        # went to `session-fixed-storage`, which it turns on. What it gates under a simple cfg
        # now is a storage form with a `cfg(not(..))` twin of the same name (`ExtChainOwned`,
        # `HandshakeStorage`, `CookieEntropy`, `LocatorText`, the bundle's `core` and `link`
        # fields), and what disappears without it, `pub mod session_slot`, is behind
        # `all(session-unicast, session-slot)` (`lib.rs`), for which rustc's note names no
        # feature.
        "session-slot": (
            "@defer cfg-not-twin -- every public path it gates under a simple cfg has a "
            "`cfg(not(...))` twin, so the feature swaps a storage form rather than removing a "
            "path, and the module that does disappear (`session_slot`) is behind an `all(..)`"
        ),
        # `retry-schedule` grows a link's retry waits by a rule its owner states. Its public
        # type `link_life::PaceRule` and that type's `PICO` are declared twice, the rule's
        # fields under the feature and an empty rule under `not`, and what has no twin is the
        # METHOD `PaceRule::of`, so no path disappears for an import to probe.
        "retry-schedule": (
            "@defer cfg-not-twin -- its public type `PaceRule` and its `PICO` have a "
            "`cfg(not(...))` twin, so the feature swaps the rule's shape rather than removing a "
            "path, and the one item with no twin (`PaceRule::of`) is a METHOD"
        ),
    },
    # Moved here from the core's list with `StorageState::collect_garbage`, the method
    # it gates (server-layer split, step 4).
    "wz-storage": {
        "storage-mgr-garbage-collection": (
            "@defer impl-method -- it gates only METHODS inside `impl` "
            "blocks, so there is no `module::name` path to import; "
            "removing one is an E0599, not the E0432/E0433 this axis "
            "adjudicates"
        ),
    },
    "wz-admin": {},
    "wz-app-frame": {},
}

# A crate-root item a `#[cfg(feature)]` is attached to, by the shape that names
# it. `pub mod X;`, `pub mod X {`, a re-export, an aliased re-export, and the
# plain item keywords -- every shape measured at the root of the two crates on
# this axis, with anything else left UNNAMED so it lands in the undecided arm
# rather than being guessed at.
ROOT_ITEM = [
    re.compile(r"^pub mod ([A-Za-z_][A-Za-z0-9_]*)\s*[;{]"),
    re.compile(r"^pub use (?:[A-Za-z_][A-Za-z0-9_]*::)*([A-Za-z_][A-Za-z0-9_]*)\s*;"),
    re.compile(
        r"^pub use (?:[A-Za-z_][A-Za-z0-9_:]*)\s+as\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"
    ),
    re.compile(r"^pub (?:async\s+)?fn ([A-Za-z_][A-Za-z0-9_]*)"),
    re.compile(
        r"^pub (?:struct|enum|trait|type|const|static|union) "
        r"([A-Za-z_][A-Za-z0-9_]*)"
    ),
]
# ⚠ A SINGLE-feature cfg, and nothing else. MEASURED on rustc 1.97.0: when the
# attribute is a compound (`any(...)`, `all(...)`, a target predicate), the note
# rustc emits is "the item is gated HERE" -- it points at the line and does NOT
# name a feature. That is the very property this axis exists to hold down, so a
# compound-gated item cannot serve as its witness: the probe would fail for a
# reason the gate must not accept as a pass. Found by widening the axis, not by
# reasoning about it.
ROOT_FEATURE = re.compile(r'^#\[cfg\(feature\s*=\s*"([^"]+)"\)\]$')


PUB_MOD = re.compile(r"^\s*pub mod ([A-Za-z_][A-Za-z0-9_]*)\s*;")
FEATURE_NAME = re.compile(r'feature\s*=\s*"([^"]+)"')
SIMPLE_CFG = re.compile(r'^#\[cfg\(feature\s*=\s*"([^"]+)"\)\]$')
# The OTHER half of a two-implementation pair. R2195 measured this the
# expensive way: `multicast_iface_selector_v4` is declared twice in the same
# file, once under `cfg(feature = "locator-iface")` and once under
# `cfg(not(...))`, so turning the feature OFF does not remove the path -- it
# swaps the body. The probe compiled, which this axis correctly reports as
# "measuring nothing". A name with a `not` twin is not a witness for path
# disappearance, so the derivation has to see the twin.
NEGATED_CFG = re.compile(r'^#\[cfg\(not\(feature\s*=\s*"([^"]+)"\)\)\]$')
# Items whose name IS the last segment of a consumer's path.
#
# ⚠ ANCHORED AT COLUMN ZERO, and that is not tidiness. A `pub fn` INSIDE an
# `impl` block is a METHOD: `Type::with_acl`, never `module::with_acl`. The
# first version of this walk accepted indented items and produced five probes
# for paths that had never existed, which rustc reported as a bare E0432 with
# NO note at all -- correctly, since nothing was configured out. Column zero is
# the cheap, exact test for "declared directly in this module": an inline
# `mod X { ... }` body is indented too, and leaving it out is the
# under-reporting direction, which the census turns into a finding rather than
# a silence.
PATH_ITEM = re.compile(
    r"^pub\s+(?:async\s+|unsafe\s+|extern\s+\"[^\"]*\"\s+|const\s+|default\s+)*"
    r"(?:fn|struct|enum|trait|type|const|static|union|mod)\s+"
    r"([A-Za-z_][A-Za-z0-9_]*)"
    # A re-export of ONE name is a path too: `pub use a::b::Name;` makes `<module>::Name`
    # resolve only with the feature on. A brace group, a glob and a rename name more than
    # one thing (or something else), and are left to the census's own account of them.
    r"|^pub\s+use\s+(?:[A-Za-z_][A-Za-z0-9_]*::)+([A-Za-z_][A-Za-z0-9_]*)\s*;"
)


#: R2207 — how far up a multi-line attribute's opener may be. A bound rather
#: than an unbounded walk: without one, an item whose tail-shaped line is
#: ordinary code would walk this function to the top of the file.
_ATTR_SPAN = 40


def _attributes_above(lines: list[str], index: int) -> list[str]:
    """The attribute stack an item at `index` carries, nearest last.

    R2207 — MULTI-LINE ATTRIBUTES ARE JOINED, and until they were this
    function returned nothing at all for them. It matched `#[` at the start of
    a line, so an attribute written

        #[cfg(all(
            feature = "codec-init-body",
            feature = "codec-frame"
        ))]
        pub mod passive;

    presented `))]` as the line above the item; that starts with neither `#[`
    nor a comment, so the walk BROKE THERE and reported an unattributed item.

    MEASURED, and it is why this is a repair rather than a tidy-up: three
    features of `wz-session-core` had probes whose builds failed with rustc
    naming the WRONG feature. `passive::Carried` is gated by `codec-frame`
    inside a module gated by `codec-init-body`, and because the chain's
    requirement was invisible the probe turned neither on -- so rustc answered
    about the module and a consumer was told a feature that is not the one it
    is missing. That is the half-answer this whole axis exists to refuse,
    arriving inside the axis's own derivation.
    """
    out: list[str] = []
    j = index - 1
    while j >= 0:
        s = lines[j].strip()
        if s.startswith("//") or s == "":
            j -= 1
            continue
        if s.startswith("#[") and s.count("[") == s.count("]"):
            out.insert(0, s)
            j -= 1
            continue
        if s.endswith("]"):
            # The TAIL of a multi-line attribute. Walk up to the line that
            # opens it, and accept only if the join is a balanced `#[...]` --
            # so a line of ordinary code that happens to end in `]` joins
            # nothing and falls through to the break below.
            buf = [s]
            k = j - 1
            while k >= 0 and len(buf) < _ATTR_SPAN:
                t = lines[k].strip()
                buf.insert(0, t)
                if t.startswith("#["):
                    break
                k -= 1
            joined = " ".join(buf)
            if joined.startswith("#[") and joined.count("[") == joined.count("]"):
                out.insert(0, joined)
                j = k - 1
                continue
        break
    return out


def _next_item_line(lines: list[str], start: int) -> str | None:
    """The first line at or after `start` that is not blank, a comment or an attribute.

    A MULTI-LINE attribute is skipped whole: its opener starts `#[` with the
    brackets unbalanced, and the walk consumes lines until they balance. Before
    this, an item written

        #[cfg(feature = "key-set-closed")]
        #[allow(
            clippy::indexing_slicing,
        )]
        pub mod key_catalogue;

    presented `clippy::indexing_slicing,` as the item line, which is not `pub `,
    so the feature lost its derived probe and read as undecided.
    """
    j = start
    while j < len(lines):
        s = lines[j].strip()
        if s == "" or s.startswith("//"):
            j += 1
            continue
        if s.startswith("#["):
            depth = s.count("[") - s.count("]")
            k = j
            while depth > 0 and k + 1 < len(lines) and k - j < _ATTR_SPAN:
                k += 1
                t = lines[k].strip()
                depth += t.count("[") - t.count("]")
            j = k + 1
            continue
        return lines[j]
    return None


def negated_names(lines: list[str]) -> set[str]:
    """Names declared under `cfg(not(feature = ...))` in this file.

    A name that has one of these has a body for the feature-off build too, so
    the path survives the feature going away and cannot witness its removal.
    """
    out: set[str] = set()
    for i, line in enumerate(lines):
        if not NEGATED_CFG.match(line):
            continue
        following = _next_item_line(lines, i + 1)
        m = PATH_ITEM.match(following) if following is not None else None
        if m:
            out.add(m.group(1) or m.group(2))
    return out


def _module_file(base: pathlib.Path, name: str) -> pathlib.Path | None:
    for candidate in (base / f"{name}.rs", base / name / "mod.rs"):
        if candidate.is_file():
            return candidate
    return None


def _cfg_requirements(attr: str) -> tuple[set[str], list[frozenset[str]]]:
    """What a `#[cfg(...)]` REQUIRES, split into the two shapes that differ.

    R2207. Returns `(required, alternative groups)`: a feature named outside
    every `any(...)` must be on, while an `any(...)` needs only ONE of its
    members -- and which one is not fixed here, because the answer depends on
    the feature a probe is trying to turn OFF.

    That distinction is the repair. `public_module_tree` used to take
    `sorted(names)[0]` for an attribute whose text began `#[cfg(any(`, which
    handled the flat case and nothing else: `wz-session-core` writes
    `all(feature = "alloc", any(feature = "codec-init-body", …))`, and reading
    every name in that as REQUIRED makes a module look unreachable without the
    very feature under test. `codec-close` is the measured instance -- its
    module needs `alloc` plus one of four codecs, and `codec-init-body` is a
    sibling that makes it exist while `codec-close` stays off.

    A `not(...)` span contributes nothing: it is satisfied by the feature being
    ABSENT. Nested `any(any(...))` is folded into the outer group, which is
    over-permissive in a shape this tree does not currently write -- and a probe
    built on a wrong alternative FAILS LOUDLY rather than passing, which is the
    direction to be wrong in.
    """
    masked = list(attr)
    groups: list[frozenset[str]] = []
    i = 0
    while i < len(attr):
        for kw, collect in (("any(", True), ("not(", False)):
            if not attr.startswith(kw, i):
                continue
            depth, j = 0, i + len(kw) - 1
            while j < len(attr):
                if attr[j] == "(":
                    depth += 1
                elif attr[j] == ")":
                    depth -= 1
                    if depth == 0:
                        break
                j += 1
            if collect:
                inside = frozenset(FEATURE_NAME.findall(attr[i + len(kw) : j]))
                if inside:
                    groups.append(inside)
            for k in range(i, min(j + 1, len(masked))):
                masked[k] = " "
            i = j
            break
        i += 1
    return set(FEATURE_NAME.findall("".join(masked))), groups


def public_module_tree(
    src: pathlib.Path,
) -> dict[str, tuple[tuple[str, ...], frozenset[str], tuple[frozenset[str], ...]]]:
    """Every file reachable from `lib.rs` through `pub mod`, with what it needs.

    The second element is the set of features the CHAIN requires -- a module
    declared under `#[cfg(feature = "x")]` puts `x` there, and everything below
    inherits it. That is what lets a probe turn the OUTER feature on while
    turning the inner one off, which is the only way to ask rustc about the
    inner one at all.

    R2207 — the second element is now a PAIR: the features the chain requires
    outright, and the `any(...)` groups it needs one member of each. See
    `_cfg_requirements` for why the two cannot be one set.
    """
    tree: dict[
        str, tuple[tuple[str, ...], frozenset[str], tuple[frozenset[str], ...]]
    ] = {}

    def walk(
        f: pathlib.Path,
        chain: tuple[str, ...],
        need: frozenset[str],
        groups: tuple[frozenset[str], ...],
    ) -> None:
        key = str(f.relative_to(src))
        if key in tree:
            return
        tree[key] = (chain, need, groups)
        try:
            lines = f.read_text(encoding="utf-8").split("\n")
        except (UnicodeDecodeError, OSError):
            return
        base = src if f.name == "lib.rs" else (
            f.parent if f.name == "mod.rs" else f.parent / f.stem
        )
        for i, line in enumerate(lines):
            m = PUB_MOD.match(line)
            if not m:
                continue
            extra: set[str] = set()
            alts: list[frozenset[str]] = []
            for attr in _attributes_above(lines, i):
                if "cfg(" not in attr:
                    continue
                req, grp = _cfg_requirements(attr)
                extra.update(req)
                alts.extend(grp)
            nxt = _module_file(base, m.group(1)) or _module_file(src, m.group(1))
            if nxt is None:
                continue
            walk(
                nxt,
                chain + (m.group(1),),
                need | frozenset(extra),
                groups + tuple(alts),
            )

    walk(src / "lib.rs", (), frozenset(), ())
    return tree


def submodule_probes(
    package: str, crate_path: str
) -> dict[str, list[tuple[str, str, frozenset[str]]]]:
    """Probes for public items INSIDE the public module tree.

    R2195. The crate-root derivation answers for items at the root; this one
    follows `pub mod` down and names the whole path. The chain's own features
    ride along as the probe's extras, so the module exists and only the item
    under test is missing -- otherwise rustc reports the OUTER feature and the
    probe would be asking a different question than the one it claims.

    A feature that appears in its own chain is skipped: the module it would
    have to turn on is the thing being turned off, and that item's absence is
    already the root derivation's subject.

    R2207 — that skip is now decided PER FEATURE against the chain's `any(...)`
    groups. A module needing "one of four codecs" is reachable while any one of
    the other three is on, so a feature is skipped only when a group has no
    member BUT itself. Reading such a group as four requirements is what made
    three of this package's features look unprobeable.
    """
    src = WORKSPACE / package / "src"
    if not (src / "lib.rs").is_file():
        return {}
    found: dict[str, list[tuple[str, str, frozenset[str]]]] = {}
    for rel, (chain, need, groups) in sorted(public_module_tree(src).items()):
        if not chain:
            continue
        try:
            lines = (src / rel).read_text(encoding="utf-8").split("\n")
        except (UnicodeDecodeError, OSError):
            continue
        twins = negated_names(lines)
        for i, line in enumerate(lines):
            # Column zero here too: an indented `#[cfg]` is attached to
            # something inside a block, and the item it gates is not a path.
            m = SIMPLE_CFG.match(line)
            if not m:
                continue
            feature = m.group(1)
            if feature in need:
                continue
            # R2207 — satisfy each `any(...)` with a member that is NOT the
            # feature under test; a group offering nothing else means the
            # module really does go away with it.
            extras = set(need)
            unreachable = False
            for group in groups:
                alternative = sorted(group - {feature})
                if not alternative:
                    unreachable = True
                    break
                extras.add(alternative[0])
            if unreachable:
                continue
            following = _next_item_line(lines, i + 1)
            if following is None:
                continue
            im = PATH_ITEM.match(following)
            name = im and (im.group(1) or im.group(2))
            if not im or name in twins:
                continue
            path = "::".join(chain + (name,))
            found.setdefault(feature, []).append(
                (
                    f"an import of `{path}`",
                    f"#[allow(unused_imports)]\nuse {crate_path}::{path};\n",
                    frozenset(extras),
                )
            )
    # One probe per feature, deterministically the shortest path then the
    # alphabetically first -- a shorter path crosses fewer gated modules.
    return {
        f: [sorted(v, key=lambda e: (len(e[0]), e[0]))[0]] for f, v in found.items()
    }


def derived_probes(package: str, crate_path: str) -> dict[str, list[tuple[str, str]]]:
    """Probes read off the crate ROOT, where the consumer's path is unambiguous.

    A `#[cfg(feature = "f")]` sitting on a crate-root `pub` item means the path
    `<crate>::<name>` exists only with `f` on. That is exactly the sentence a
    probe has to falsify, and it is derived rather than typed -- so a feature
    added tomorrow gets a probe without anyone remembering to write one, and a
    renamed module cannot leave a probe pointing at nothing.

    ONE probe per feature, on the alphabetically first name it gates. The
    question is whether a consumer is TOLD which feature is missing; asking it
    once per feature answers that, and asking it once per gated name would
    multiply the builds by a factor nothing here would learn from.

    Only the IMPORT shape is derivable: an E0433 path expression needs an item
    INSIDE the module, which the root does not name. `wz-capture`'s
    hand-written pair still carries both shapes, so the axis keeps a witness
    that the two rustc code paths behave alike.
    """
    root = WORKSPACE / package / "src" / "lib.rs"
    if not root.is_file():
        return {}
    names: dict[str, set[str]] = {}
    lines = root.read_text(encoding="utf-8").split("\n")
    for i, line in enumerate(lines):
        if not line.startswith("#[cfg") or "feature" not in line:
            continue
        feats = ROOT_FEATURE.findall(line.strip())
        if not feats:
            continue
        following = _next_item_line(lines, i + 1)
        if following is None or not following.startswith("pub "):
            continue
        for pattern in ROOT_ITEM:
            m = pattern.match(following)
            if m:
                for f in feats:
                    names.setdefault(f, set()).add(m.group(1))
                break
    return {
        f: [
            (
                f"a crate-root import of `{sorted(n)[0]}`",
                f"#[allow(unused_imports)]\nuse {crate_path}::{sorted(n)[0]};\n",
                frozenset(),
            )
        ]
        for f, n in names.items()
    }

# The rustc note this axis is about, as a template over the feature name.
#
# The WORDING is the toolchain's and this gate is deliberately pinned to it: a
# looser match ("configured out") would keep passing on the day rustc stops
# naming the feature, which is the whole property. If a rustc release rewords
# it, the fix is here and the round that makes it should say which release.
NOTE = "the item is gated behind the `{feature}` feature"


def metadata() -> dict:
    """Cargo's own answer about this workspace."""
    out = subprocess.run(
        [
            "cargo",
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
            str(ROOT / "Cargo.toml"),
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    if out.returncode != 0:
        print(
            "feature-gate-diagnostic: FAIL -- cargo metadata did not run, so the "
            "feature population could not be derived. A population this gate "
            "could not read is not an empty one.",
            file=sys.stderr,
        )
        print(out.stderr[-2000:], file=sys.stderr)
        sys.exit(1)
    return json.loads(out.stdout)


def default_closure(features: dict[str, list[str]]) -> set[str]:
    """Every feature `default` turns on, transitively.

    `dep/feature` entries are another package's business and are skipped; what
    is wanted here is the set of THIS package's features a plain build has.
    """
    seen: set[str] = set()
    stack = list(features.get("default", []))
    while stack:
        name = stack.pop()
        if "/" in name or name in seen:
            continue
        if name not in features:
            continue
        seen.add(name)
        stack.extend(features[name])
    return seen


def patch_section() -> str:
    """The workspace's `[patch.crates-io]`, with every path made absolute.

    The probe is a fresh `[workspace]`, so the patches the real workspace
    carries do not follow it. The copied lock names a patched crate by its path,
    not by a registry checksum, so without the section cargo looks the crate up
    in the registry index, which `--offline` cannot reach: `no matching package
    named `tokio` found`, reported here as "rustc did not say the item is
    gated". The section is read from the workspace manifest, never listed here,
    so a crate patched later reaches the probe without anyone editing this file.
    """
    # Read line by line: the oldest python a runner provides has no `tomllib`. A line of the section
    # that is not `name = { path = "..." }` stops the gate, so a patch of another shape (a git source)
    # is not silently left out of the probe.
    patches: dict[str, str] = {}
    inside = False
    for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines():
        text = line.strip()
        if text.startswith("["):
            inside = text == "[patch.crates-io]"
        elif inside and text and not text.startswith("#"):
            found = re.fullmatch(r'([A-Za-z0-9_-]+)\s*=\s*\{\s*path\s*=\s*"([^"]+)"\s*\}', text)
            if found is None:
                raise SystemExit(f"feature-gate-diagnostic: cannot read the patch line {text!r}")
            patches[found[1]] = str((ROOT / found[2]).resolve())
    if not patches:
        return ""
    return "[patch.crates-io]\n" + "".join(f'{n} = {{ path = "{p}" }}\n' for n, p in sorted(patches.items())) + "\n"


def build_probe(
    package: str,
    feature: str,
    label: str,
    body: str,
    enabled: list[str],
    target_dir: str,
) -> tuple[int, str]:
    """Compile one throwaway consumer against a feature-OFF `wz-capture`.

    The feature set is DERIVED: everything `default` would have turned on,
    minus the one under test, with `default-features = false` so the subtraction
    actually happens. That works the same for a feature outside the default set
    and for one inside it, which is what keeps this from needing a per-feature
    recipe nobody would maintain.
    """
    tmp = tempfile.mkdtemp(prefix="wz-feature-probe-")
    try:
        crate = pathlib.Path(tmp)
        (crate / "src").mkdir()
        (crate / "src" / "lib.rs").write_text(body)
        wanted = ", ".join(f'"{f}"' for f in sorted(enabled))
        (crate / "Cargo.toml").write_text(
            "[package]\n"
            'name = "wz-feature-probe"\n'
            'version = "0.0.0"\n'
            'edition = "2021"\n'
            "publish = false\n\n"
            "[dependencies]\n"
            f'{package} = {{ path = "{WORKSPACE / package}", '
            f"default-features = false, features = [{wanted}] }}\n\n"
            f"{patch_section()}"
            "[workspace]\n"
        )
        # THE WORKSPACE'S OWN LOCKFILE, and no network. The probe is a fresh
        # `[workspace]` with no lock of its own, so cargo resolved it from the
        # registry INDEX on every run: the lane then depended on crates.io being
        # reachable from the build host for a question that is about a feature
        # gate, and a host whose transfer stalled (30 s without 10 bytes) failed
        # the layer with `failed to get hashbrown as a dependency`, which this
        # script then reported as "rustc did not say the item is gated". The
        # probe's dependencies are a subgraph of the workspace's, which the lane
        # has just built, so the pinned versions are already in the local cache:
        # copy the lock so resolution takes them, and build `--offline` so a
        # missing one is said in cargo's own words instead of being waited out.
        shutil.copy(ROOT / "Cargo.lock", crate / "Cargo.lock")
        env = dict(os.environ)
        # The workspace's own target directory, so the dependencies this probe
        # needs are the ones the lane just built. Measured: 33s cold, 1s warm.
        env["CARGO_TARGET_DIR"] = target_dir
        out = subprocess.run(
            [
                "cargo",
                "build",
                "--offline",
                "--manifest-path",
                str(crate / "Cargo.toml"),
            ],
            capture_output=True,
            text=True,
            check=False,
            env=env,
        )
        return out.returncode, out.stderr
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


class Tables(NamedTuple):
    """What the tables say of the workspace's packages (`table_findings`): every finding, and
    for each package of the axis its probes, its non-default features and what `default` turns
    on, and how many probes were read off its source."""

    findings: list[str]
    probes: dict[str, dict[str, list[tuple[str, str, frozenset[str]]]]]
    optional: dict[str, set[str]]
    enabled: dict[str, set[str]]
    derived: int


def derive_probes(pkg: str, crate_path: str) -> dict[str, list[tuple[str, str, frozenset[str]]]]:
    """Every probe read off the package's source: a submodule path first, then the crate root's
    over it, since a shorter path crosses fewer gates."""
    return {**submodule_probes(pkg, crate_path), **derived_probes(pkg, crate_path)}


def table_findings(
    packages: dict[str, dict],
    axis: dict[str, str] | None = None,
    probes: dict[str, dict] | None = None,
    none_gated: dict[str, dict[str, str]] | None = None,
    deferred: dict[str, dict[str, str]] | None = None,
    derive: Callable[[str, str], dict] = derive_probes,
) -> Tables:
    """The tables (`AXIS`, `PROBES`, `NO_PUBLIC_PATH`, `DEFERRED`, each its module's unless
    given) against `packages` (cargo's packages by name): a feature nobody decided about, a row
    of a feature the package has not or has by default, a feature in two tables, a probe row
    with no probe, and a package the axis names that the workspace has not. Builds nothing."""
    axis = AXIS if axis is None else axis
    probes = PROBES if probes is None else probes
    none_gated = NO_PUBLIC_PATH if none_gated is None else none_gated
    deferred = DEFERRED if deferred is None else deferred
    findings: list[str] = []
    if not packages:
        findings.append("cargo reported no workspace package at all.")
    if not axis:
        findings.append("the axis covers no package, so every check below would pass over an empty set.")

    # The tables must name the same packages: a probe for a package the axis
    # does not claim, or a claimed package with no tables, is a row nobody
    # would notice going stale.
    for name, table in (
        ("PROBES", probes),
        ("NO_PUBLIC_PATH", none_gated),
        ("DEFERRED", deferred),
    ):
        for pkg in sorted(set(table) ^ set(axis)):
            findings.append(
                f"`{pkg}` appears in {name} or AXIS but not both -- the axis's "
                f"scope and its tables have to name the same packages"
            )

    # Probes read off each crate root, filled in per package below once its
    # optional set is known. The DERIVATION cannot filter itself: a crate root
    # gates DEFAULT features too, and a probe for one of those would turn off a
    # feature a plain build has -- a different question from the one this axis
    # asks. Measured: six such rows, reported as stale before this filter.
    all_probes: dict[str, dict[str, list[tuple[str, str, frozenset[str]]]]] = {}
    derived_count = 0

    optional_by_pkg: dict[str, set[str]] = {}
    default_by_pkg: dict[str, set[str]] = {}
    for pkg in sorted(axis):
        if pkg not in packages:
            findings.append(
                f"`{pkg}` is not a member of this workspace any more, so this "
                f"axis is pointed at nothing for it"
            )
            continue
        features: dict[str, list[str]] = packages[pkg].get("features", {})
        if not features:
            findings.append(
                f"`{pkg}` declares no feature, so this axis would pass over an "
                f"empty set for it"
            )
            continue
        enabled = default_closure(features)
        optional = {f for f in features if f != "default"} - enabled
        optional_by_pkg[pkg], default_by_pkg[pkg] = optional, enabled
        derived = {f: v for f, v in derive(pkg, axis[pkg]).items() if f in optional}
        derived_count += len(derived)
        # Hand-written probes merge OVER derived ones, so a deliberate probe
        # always wins.
        merged = dict(derived)
        merged.update(probes.get(pkg, {}))
        all_probes[pkg] = merged
        pkg_none, pkg_deferred = none_gated.get(pkg, {}), deferred.get(pkg, {})
        if not optional:
            findings.append(
                f"`{pkg}` has no feature outside its default set, so every path "
                f"is reachable from a plain build and this axis has nothing to "
                f"measure there -- an empty population reads exactly like total "
                f"compliance"
            )
        for feature in sorted(
            optional - set(merged) - set(pkg_none) - set(pkg_deferred)
        ):
            findings.append(
                f"`{pkg}` declares the non-default feature `{feature}` and its "
                f"tables say nothing about it. Give it a probe naming a public "
                f"path it gates, an entry in NO_PUBLIC_PATH with the reason it "
                f"gates none, or a DEFERRED row with the reason it is waiting "
                f"-- a feature nobody decided about is the silence this axis "
                f"exists to refuse"
            )
        for a, b in (
            ("probed", "declared to gate no public path"),
            ("probed", "deferred"),
            ("declared to gate no public path", "deferred"),
        ):
            first = merged if a == "probed" else pkg_none
            second = (
                pkg_none if b == "declared to gate no public path" else pkg_deferred
            )
            for feature in sorted(set(first) & set(second)):
                findings.append(
                    f"`{pkg}` / `{feature}` is both {a} and {b}, and those "
                    f"cannot both be true"
                )
        for feature in sorted(
            (set(merged) | set(pkg_none) | set(pkg_deferred)) - optional
        ):
            where = "a default feature" if feature in enabled else "no feature"
            findings.append(
                f"the tables name `{pkg}` / `{feature}` and that package has "
                f"{where} by that name -- the row is stale"
            )
        for feature, entries in sorted(merged.items()):
            if not entries:
                findings.append(
                    f"`{pkg}` / `{feature}` is listed as probed and carries no "
                    f"probe, which is a green result over nothing"
                )
    return Tables(findings, all_probes, optional_by_pkg, default_by_pkg, derived_count)


def said_findings(findings: list[str]) -> int:
    print("feature-gate-diagnostic: FAIL", file=sys.stderr)
    for f in findings:
        print(f"  - {f}", file=sys.stderr)
    return 1


def check() -> int:
    """The tables against the workspace as cargo reads it, with no probe built (`--check`): the
    part of the diagnostic a change to a manifest or to the tables can turn red, in seconds."""
    tables = table_findings({p["name"]: p for p in metadata().get("packages", [])})
    if tables.findings:
        return said_findings(tables.findings)
    covered = sum(len(features) for features in tables.optional.values())
    print(
        f"  feature-gate-diagnostic: the tables decide each of the {covered} non-default "
        f"feature(s) of the {len(AXIS)} package(s) on this axis; no probe was built (--check)"
    )
    return 0


def selftest() -> int:
    """The tables' rule (`table_findings`) over fixture packages, with no cargo and no probe."""
    failures: list[str] = []

    def expect(name: str, ok: bool, got: object = None) -> None:
        print(f"  [{'ok' if ok else 'FAIL'}] {name}" + ("" if ok else f": {got!r}"))
        if not ok:
            failures.append(name)

    packages = {"p": {"features": {"default": ["on"], "on": ["deep", "dep/x"], "deep": [], "a": [], "b": [],
                                   "c": []}}}
    why = "no public item"
    decided = {"p": {"a": why, "b": why, "c": why}}

    def tables(probes=None, none=None, deferred=None, derive=lambda pkg, crate: {}, pkgs=None, axis=None):
        return table_findings(
            packages if pkgs is None else pkgs,
            {"p": "p"} if axis is None else axis,
            {"p": {}} if probes is None else probes,
            {"p": {"a": why, "b": why}} if none is None else none,
            {"p": {}} if deferred is None else deferred,
            derive,
        )

    got = tables()
    # Red when a feature nobody decided about passes, which is the silence the axis refuses.
    expect("a non-default feature no table names is one finding naming it",
           len(got.findings) == 1 and "`c` and its tables say nothing" in got.findings[0], got.findings)
    expect("what default turns on, transitively, is no non-default feature",
           got.optional == {"p": {"a", "b", "c"}} and got.enabled == {"p": {"on", "deep"}},
           (got.optional, got.enabled))
    expect("every feature decided is no finding", tables(none=decided).findings == [])
    expect("a feature deferred is decided too",
           tables(deferred={"p": {"c": "waits"}}).findings == [])
    for name, kwargs, words in (
        ("a row of a default feature", {"none": {"p": {**decided["p"], "deep": why}}}, "a default feature"),
        ("a row of a feature the package has not", {"none": {"p": {**decided["p"], "gone": why}}}, "no feature"),
        ("a feature both probed and declared", {"probes": {"p": {"c": [("l", "use p::c;", frozenset())]}},
                                                "none": decided}, "both probed and declared"),
        ("a feature both declared and deferred", {"none": decided, "deferred": {"p": {"c": "waits"}}},
         "both declared to gate no public path and deferred"),
        ("a probe row with no probe", {"probes": {"p": {"c": []}}}, "carries no probe"),
        ("a table naming a package off the axis", {"none": {**decided, "q": {}}}, "`q` appears in NO_PUBLIC_PATH"),
        ("a package the workspace has not", {"pkgs": {"r": {"features": {}}}}, "not a member of this workspace"),
        ("a workspace with no package", {"pkgs": {}}, "no workspace package"),
        ("an axis of no package", {"axis": {}, "probes": {}, "none": {}, "deferred": {}}, "covers no package"),
        ("a package with no feature", {"pkgs": {"p": {"features": {}}}}, "declares no feature"),
    ):
        found = tables(**kwargs).findings
        expect(f"{name} is a finding", any(words in f for f in found), found)
    derived = tables(none=decided, derive=lambda pkg, crate: {"c": [("l", "use p::c;", frozenset())],
                                                              "on": [("l", "use p::on;", frozenset())]})
    # Red when a probe read off the source for a default feature is kept, which turns off a
    # feature a plain build has.
    expect("a probe read off the source is kept for a non-default feature and left out for a default one",
           set(derived.probes["p"]) == {"c"} and derived.derived == 1, (derived.probes, derived.derived))
    hand = tables(probes={"p": {"c": [("hand", "use p::hand;", frozenset())]}},
                  derive=lambda pkg, crate: {"c": [("read", "use p::read;", frozenset())]})
    expect("a hand-written probe is kept over one read off the source",
           hand.probes["p"]["c"][0][0] == "hand" and hand.findings == [], (hand.probes, hand.findings))
    # Red when a package joins the axis and a change to its source does not run `--check`.
    expect("the declaration of what --check reads names the source of every package on the axis",
           all(f"crates/{pkg}/src/**" in ARM_READS["--check"] for pkg in AXIS)
           and "crates/**/Cargo.toml" in ARM_READS["--check"], ARM_READS)

    if failures:
        print(f"feature-gate-diagnostic selftest: {len(failures)} arm(s) FAILED")
        return 1
    print("feature-gate-diagnostic selftest: every arm passes")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check()
    if argv:
        print(
            "usage: feature_gate_diagnostic.py [--check | --selftest]",
            file=sys.stderr,
        )
        return 2
    tables = table_findings({p["name"]: p for p in metadata().get("packages", [])})
    if tables.findings:
        return said_findings(tables.findings)
    findings: list[str] = []
    all_probes, derived_count = tables.probes, tables.derived
    optional_by_pkg, default_by_pkg = tables.optional, tables.enabled

    # The workspace's own target directory as the artifact root rule places it:
    # the probe crate shares its dependency builds, and under WZ_ARTIFACT_ROOT
    # a directory inside the checkout may not be written.
    target_dir = str(artifact("target"))
    probed = 0
    for pkg in sorted(AXIS):
        optional, enabled = optional_by_pkg[pkg], default_by_pkg[pkg]
        for feature in sorted(set(all_probes.get(pkg, {})) & optional):
            for label, body, extra in all_probes[pkg][feature]:
                # The path's own gates ride along, minus the one under test.
                wanted = sorted((enabled | set(extra)) - {feature})
                rc, stderr = build_probe(
                    pkg, feature, label, body, wanted, target_dir
                )
                probed += 1
                if rc == 0:
                    findings.append(
                        f"`{pkg}` / `{feature}` / {label}: the probe COMPILED "
                        f"with the feature off, so the path it names is "
                        f"reachable without it and this probe has been "
                        f"measuring nothing"
                    )
                    continue
                want = NOTE.format(feature=feature)
                if want not in stderr:
                    findings.append(
                        f"`{pkg}` / `{feature}` / {label}: the build failed and "
                        f"rustc did not say `{want}`, so a consumer is left to "
                        f"work out that a feature is what is missing. Either "
                        f"the gate moved off the item it configures out (a "
                        f"`cfg_if`, a re-export, one module further in), or "
                        f"this toolchain no longer words the note this way -- "
                        f"the compiler's output is below"
                    )
                    findings.append(
                        "    " + "\n    ".join(stderr.strip().splitlines()[-25:])
                    )

    if findings:
        return said_findings(findings)
    if not probed:
        print(
            "feature-gate-diagnostic: FAIL -- no probe was built, so nothing "
            "was asked of the compiler.",
            file=sys.stderr,
        )
        return 1

    covered = sum(len(optional_by_pkg[p]) for p in AXIS if p in optional_by_pkg)
    declared = sum(len(NO_PUBLIC_PATH.get(p, {})) for p in AXIS)
    waiting = sum(len(DEFERRED.get(p, {})) for p in AXIS)
    hand = sum(len(PROBES.get(p, {})) for p in AXIS)
    print(
        f"  feature-gate-diagnostic: {len(AXIS)} package(s) on this axis, "
        f"{covered} non-default feature(s) between them -- {declared} gating no "
        f"public path, {waiting} deferred with a reason, {hand} hand-written "
        f"probe set(s) and {derived_count} read off a crate root; {probed} "
        f"probe(s) built and every one told by rustc which feature was "
        f"missing. How much of the WORKSPACE that is, is not this gate's to "
        f"say and is derived by feature_public_surface_census.py from these "
        f"same tables."
    )
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
