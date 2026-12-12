#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y259 (no register item) — Layer A4: join the catalog to the cross-impl proof corpus.

Driven by scripts/audit-crossimpl-proof.sh, which documents the motivation and the
seven invariants. This module is the join itself.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import crossimpl_corpus as corpus  # noqa: E402
import feature_closure as fc  # noqa: E402
import inventory_kinds  # noqa: E402
from runci_plan import HOSTED_WORKFLOWS  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]

# ── The DENOMINATOR, declared and gated ─────────────────────────────────────────
#
# `built` (= active + FOUNDATIONAL + PARTIAL, from the R311y257 implementation axis)
# is NOT the denominator: the atoms below are excluded, because leaving them in would
# manufacture an unproven list that can never reach zero -- and a gate nobody can
# close is a gate everyone learns to ignore. NO COUNT IS WRITTEN HERE, deliberately
# (R311y314): this line used to say "25 of those atoms", R311y312 added 3 and did not
# update it, and the script PRINTS the real size four lines into its own stdout
# ("denominator = built(N) - foreign-NON-observable(28) = ..."). A count in a comment
# is a citation that nothing greps -- exactly the defect class R311y310 exists to
# name. `len(FOREIGN_NON_OBSERVABLE)` is the SSOT; read the stdout, not this header.
#
# R311y314 -- WHAT THIS SET ACTUALLY MEANS, reconciled with what it PRACTISES.
# The predicate stated below ("no foreign peer can produce or observe ANY difference")
# is TRUE of the substrate/seam/local-state entries and FALSE of the alias entries,
# and has been false since link-fragment / link-batching landed -- toggling
# `link-batching = ["transport-batching"]` demonstrably changes the wire, because the
# alias PULLS its vehicle. So this set holds TWO categories, and only the first
# matches the predicate:
#   (1) genuinely non-observable  -- host substrate, executor choice, internal seams,
#                                    local-only state. No peer can ever witness them.
#   (2) aliases / re-views        -- observable, but the observable BELONGS TO a
#                                    counted vehicle atom. Counting both double-counts
#                                    ONE artifact (link-frame's reason says exactly
#                                    that). Exclusion here is DE-DUPLICATION, not
#                                    non-observability.
# Category (2) costs falsifiability and the cost is real: A4-6 makes this set
# falsifiable by evidence ("witness one and the gate fails"), but a category-(2) entry
# CAN be witnessed -- the witness simply gets filed under the vehicle. For the qos
# trio the witness exists in this very tree (wz_qos_congestion_express_to_pico_zsub
# asserts a pico peer decoding all three bits) and reports as `pubsub-qos`. So A4-6
# cannot refute a category-(2) entry; only a human re-reading the vehicle mapping can.
# If you add to category (2), the burden is to show the named vehicle EXISTS, is in
# the denominator, and carries the proof -- a scripted cross-check of that is owed.
#
# So the exclusion is DECLARED here, per atom, with its reason -- and then made
# FALSIFIABLE by invariant A4-6: if any corpus test ever does witness one of these,
# the gate FAILS and the exclusion was wrong. That is "derive, then gate" applied to
# the denominator itself, not an exception to it.
#
# NOTE on what does NOT belong here: "pico does not implement this mechanism" is NOT
# a reason to exclude. A pico binary is still a perfectly good foreign counterparty
# for an atom pico itself lacks -- the canonical proof of `routing-routes` (which pico
# has no analog of) is pico-publisher -> wz-router -> pico-subscriber. Non-observable
# means no foreign peer can produce or observe ANY difference, not "the peer lacks the
# feature".
FOREIGN_NON_OBSERVABLE = {
    # Host / executor substrate — the wire is byte-identical either way.
    "platform-linux": "host substrate; no peer can tell which target triple wz was built for",
    "platform-bare-metal": "host substrate; selected by target-triple + no_std, not a wire trait",
    "platform-freertos": "host substrate; swaps clock/allocator, not the wire",
    "platform-zephyr": "host substrate; swaps clock/allocator, not the wire",
    "runtime-tokio": "executor choice is invisible on the wire (tokio vs coop emit identical bytes)",
    "runtime-coop": "executor choice is invisible on the wire",
    "runtime-no-std": "build shape, not wire shape",
    # Build-time mechanism.
    "plugin-static-registration": "cargo [features] + cfg IS the mechanism; no runtime artifact at all",
    # Pure cargo aliases / re-views of an atom that is itself counted.
    "link-frame": "alias view of codec-frame (the observable Frame envelope), would double-count",
    "link-fragment": "alias of transport-fragmentation",
    "link-batching": "alias of transport-batching",
    # R311y312 — the three former per-field QoS features. R311y307 merged them
    # into `pubsub-qos` (one byte, one gate, one compile unit) and left them as
    # cargo aliases with ZERO cfg sites of their own. Same shape as link-frame
    # above, same reason: the observable artifact is ONE qos byte, and counting
    # the aliases beside the atom that gates it double-counts it. Their proofs
    # moved onto `pubsub-qos` in this same commit -- required, not tidiness:
    # A4-6 rejects a claim on an excluded atom and fires BEFORE A4-2/A4-5, so
    # splitting the exclusion from the re-point turns the gate red.
    "pubsub-congestion-control": "alias of pubsub-qos; the nodrop bit of the one qos byte",
    "pubsub-express": "alias of pubsub-qos; the express bit of the one qos byte",
    # NOT called a pure alias, deliberately: this key is
    # ["session-extqos", "pubsub-qos", ..], not ["pubsub-qos"]. The extra edge is
    # inert today (session-extqos is reserved/PARTIAL at 0 cfg sites and reaches
    # no transport-qos), but it is live in the manifest, so the accurate reason
    # names it rather than flattening it to "alias of pubsub-qos".
    "pubsub-priority": "qos-byte priority bits via pubsub-qos; extra session-extqos edge is inert",
    "attachment-encoding-aware": "typed DATA-VIEW over attachment-bytes; not a separate wire toggle",
    # Purely local state.
    "transport-stats": "byte/msg counters; counting bytes changes no byte",
    "routing-route-cache": "a cache: same routes, computed faster; unobservable by construction",
    # Internal seams / traits / factories — remove them and the wire is identical.
    "routing-interceptor-framework": "the factory seam; the wire effect belongs to the access-* interceptors",
    "router-hat-multihat": "Box<dyn Any> polymorphism seam; monomorphic router emits identical wire",
    "config-plugin-validator": "inert validator hook (self-declared foundational-inert)",
    "config-change-notifier": "in-process observer over the local config tree; no wire",
    "config-json-pointer-access": "local config-tree manipulation; no wire",
    "time-timestamp-source": "selector seam; the observable stamp belongs to pubsub-timestamp",
    "storage-backend-capability": "a struct+enum data model; effects belong to storage-backend/-history",
    "storage-backend-volume-trait": "a Rust factory trait; no independent wire artifact",
    "storage-mgr-config": "declarative data model; effects belong to the storage-mgr-* atoms",
    # Declared wz-superset with no zenoh analog / no wire surface.
    "switchboard": "P=no zenoh equiv; the wire is a plain Push (already codec-push/declare-subscriber). "
                   "What wz does with the decoded Sample is not foreign-observable",
    "pubsub-allow-loop": "same-process delivery; zero wz-session-core sites, so it emits no bytes",
}

# A SECOND, independent copy of tag knowledge (audit-catalog-status.sh:234 holds the
# closed set; its grammar is embedded in a bash heredoc and cannot be imported). The
# two must be changed together -- R311y299 carry: single-source the tag set.
#
# Why COMPLETE is deliberately ABSENT here: it means "built", so omitting it looks
# like a bug. It is inert because `built` (see main()) admits an atom via
# `status == "active"` OR this set, and audit-catalog-status.sh only permits COMPLETE
# on status=active -- so the first disjunct always carries it and this one is never
# consulted. That inertness is load-bearing on A3 actually running: if A3 is disarmed
# and a reserved atom is tagged COMPLETE, it silently leaves `built`, shrinking the
# denominator and the unproven count with nothing failing (R311y300: NOT "inflates the
# proven percentage" -- this gate prints counts, never a percentage, per R311jl). R311y299 gave
# A3 a WZ_A3_REQUIRE mode for exactly this class of forfeit. If COMPLETE is ever
# widened to reserved, it MUST be added here in the same commit.
IMPL_TAGS_BUILT = {"FOUNDATIONAL", "PARTIAL"}
KIND_CLASS = corpus.KIND_CLASS

# ── Host-gated hosted-CI legs ─────────────────────────────────────────────────────
#
# A `--test` target a hosted lane NAMES, but whose leg ECHO-SKIPS on the hosted runner
# instead of executing -- host-gated on a capability the runner lacks and ci.yml does
# NOT provision. ci_executes must not count these as hosted-CI-executed: a proof that
# echo-skips there has NO hosted witness, so it belongs in the PROVEN-WITH-NO-HOSTED-CI-
# WITNESS report, not the [executed by hosted CI] count. Without this, the static
# lane-names-the-target model (ci_executes) reads the leg as executed and the atom's
# ONLY witness silently vanishes from the no-witness safety report -- the exact
# skip-looks-green failure this axis exists to catch (R311y402 surfaced it: the vsock
# acceptor cross-impl became a counted zenohd proof, and its Layer Z leg echo-skips).
#
# Declared, with reason, and made FALSIFIABLE by assert_host_gated_ci_targets():
#   (a) each entry is still NAMED by a hosted lane -- else it excludes nothing (stale);
#   (b) its Layer Z leg is WZ_Z_REQUIRE-EXEMPT in run-ci.sh (a bare echo-skip, not the
#       `_z_unavailable` / WZ_Z_REQUIRE FAIL every RUNNING Z leg uses) -- else the leg
#       is REQUIRED to run on the hosted job and the exclusion is wrong.
# If ci.yml ever provisions the oracle (so the leg runs on hosted CI), REMOVE the entry
# -- the atom then earns a real hosted witness. Same "declare, then gate" shape as
# FOREIGN_NON_OBSERVABLE: the set is falsifiable by evidence, not a silent hardcode.
# The WZ_Z_REQUIRE signal is Layer-Z-specific, so this is NOT auto-derived across all
# lanes: a naive "oracle guard without the required-FAIL" scan false-matches the pico
# E6/E7 legs (their `[[ -x <pico> ]]` guard uses a different required mechanism), which
# is exactly the fragile-derivation this module warns against elsewhere.
HOST_GATED_CI_TARGETS: dict[str, str] = {
    # R311y422 — EMPTY, and the emptiness is the point. This held exactly one entry,
    # wz_vsock_acceptor_zenohd_interop, on the reasoning that "AF_VSOCK loopback needs
    # the vsock_loopback kernel module + a vsock-enabled zenohd oracle; the hosted
    # runner has neither and ci.yml provisions neither". The second half was true and
    # fixable; the FIRST half was never measured, and run 30251723895 measured it
    # false -- `modprobe vsock_loopback` succeeds on the runner image and a bind on
    # VMADDR_CID_LOCAL returns a port. ci.yml now loads the module and builds the
    # oracle, and the Layer Z leg is no longer WZ_Z_REQUIRE-exempt, so the target
    # EXECUTES hosted and an entry here would be the stale-declaration case
    # assert_host_gated_ci_targets() exists to reject.
    #
    # Keep the mechanism: a genuinely host-gated target belongs here WITH its reason,
    # and the assertion falsifies the declaration in both directions -- it must still
    # be named by a hosted lane, and the leg running it must still be REQUIRE-exempt.
}

# ── A4-9: the foreign-adjudicator ratchet ──────────────────────────────────────
#
# The sum, over atoms, of DISTINCT corpus tests that foreign-adjudicate them. It is
# an EXACT match rather than a floor, and both directions of failure are the point:
#
#   * Below it, a foreign witness was DELETED or silently stopped being accepted --
#     the regression `proven`/`partial` cannot see, because dropping one of an atom's
#     three witnesses leaves that bit untouched.
#   * Above it, a round ADDED foreign adjudication and did not say so. That is the
#     failure R311y569 and R311y571 both named: work that closes a plane and moves
#     no number reads, to the next session, as a round that changed nothing.
#
# So a round that adds a witness bumps this line, in the same commit, and the diff
# carries the claim. Derived wholly from the source tree (the corpus scan), so unlike
# the census baselines of R311y567 it is NOT machine-dependent -- there is no arm to
# get wrong and no oracle to pair with.
#
# MEASURED at R311y572, three times, and the sequence is the justification for
# this constant existing at all: 785 before the round, 786 after the pico
# `source_info` adjudicator for the seven remaining option structs, 787 after the
# `accept_replies` adjudicator. `proven=128 partial=39` did not move once.
# R311y573 took it to 788 with the zenoh-ext families' adjudicator — and that
# one first landed at 787 because the file resolved the oracle by joining a
# path, so A4-3 read its `wz->zenoh-c` claim as a wz-vs-wz test. The counter did
# not move until the claim was real.
# R311y575 took it to 790, in two measured steps from one new file: 789 for the
# `api-compat-pico` claim on the cancellation-token adjudicator, then 790 for its
# `liveliness-get` claim, whose legE drives that atom's own option struct and its
# own cancellation registration. The second step is the one worth naming — it took
# `1-test-only` from 61 to 60 and `1-impl-only` from 113 to 112, which is the first
# time either of the two populations R311y572 NAMED has moved. `proven=128
# partial=39` did not move for either step, which is exactly the blindness this
# counter exists to cover.
# R311y628 took it to 801, in ONE step of five, and the step is a different
# shape from every one above it. Those added a witness for a behaviour someone
# had thought to check; this one added a GENERATED corpus -- the whole 8-bit
# transport header space against a body ladder -- and claimed the five transport
# codecs it drives through both decoders. Every claim is `partial` on purpose:
# the differential compares the ACCEPT/REJECT verdict, so it adjudicates each
# codec's BOUNDARY and not its contents.
# R311y630 took it to 802, in ONE step, and the step's shape is a MECHANISM
# WITNESS rather than a new plane. The previous round's generated corpus found
# 27 disagreements and could not say whose they were; the triage split them
# into a wz defect (18, now fixed) and a pico one (16, now pinned with an owner)
# -- and the pico half needed a test that MEASURES the mechanism instead of
# citing it, because "pico never reads the CLOSE ext chain" read off a source
# file is a claim about one build, while four chains no reader could rate alike
# getting one verdict from the linked library is the fact.
# R311y630b took it to 806, in one step of four, from the VOCABULARY oracle --
# the generator that walks the extension identities the wire spec NAMES rather
# than the header space uniformly. The measurement that justified it: over 1536
# blind-sweep strings the corpus produced ten distinct mandatory extension
# identities and not one of them was an identity either implementation defines,
# so the positive half of the admission rule had never been driven. Driving it
# found three disagreements, all pico's, including the one that matters --
# `frame::ext::QoS`, the single mandatory extension the data plane defines,
# which zenoh's Frame codec reads and pico's refuses.
# R311y630d took it to 808, in one step of two, from the SECOND NAMESPACE:
# pico exports `_z_scouting_message_decode` beside the transport one, so SCOUT
# and HELLO cost one symbol and no new machinery. The step is worth naming
# because of what it adjudicates rather than its size -- SCOUT is MID 0x01 and
# so is INIT, their extension spaces differ (none versus eight), and this is
# the measurement that `ExtCarrier` tells them apart against the REAL decoder
# rather than against wz's opinion of itself.
# R311y718 takes it to 817, two links, and the pair is the textbook case this
# counter exists for. R311y714 closed [REDACTED-REQ] by asking a live zenohd for
# `@/**` and reading back its node information and its link-state graph, which
# gave `adminspace-read` and `adminspace-router-linkstate` a THIRD adjudicating
# test each. Neither atom moved in proven/partial -- both were proven already --
# so the round that bought a foreign opinion reported changing nothing, and this
# gate's red was the only thing that disagreed. The two lines are worth naming
# for WHOSE opinion arrived: every prior witness of both atoms was pico, so this
# is the first zenohd adjudication either one has, i.e. the half that moved is
# `1-impl-only`, which is the half `links` was split out to make visible.
# R311y764 takes it to 820, THREE links in one step, and the fact worth naming
# is that it is one step rather than three. Each of R311y759 / y760 / y762 added
# exactly one wire witness and none of them moved this constant, so hosted A4 has
# been red on `1808ba7f`, `8f19661e` and `6f689628` -- three consecutive rounds
# that each read the previous run, saw a red, and did not attribute it. Measured
# rather than reconstructed: the audit re-run at `9eeb336a` (the last green)
# reports 817, at `1808ba7f` 818, at `8f19661e` 819, and here 820.
# WHOSE opinion the three bought:
#   * `session-unicast-open` <- pico_wire_dissection (y759, Layer Ewire) -- the
#     analyzer's first bytes from a foreign process rather than a fixture.
#   * `session-unicast-open` <- zenohd_wire_dissection (y760, Layer Ewirez) --
#     the same atom's first ROUTER adjudication; pico and zenohd are two impls.
#   * `routing-router` <- zenohd_wire_dissection (y762) -- a router given
#     something to route, so the bytes are ones only a router emits. It is
#     `partial` on purpose: N68 records that the Frames were counted, not opened.
# R311y774/y775 take it to 822, and BOTH links land on ONE atom that was already
# `partial`: `declare-interest`. That is exactly the case this constant was split
# out to make visible -- the atom's proven/partial bit did not move, so the two
# rounds would otherwise have reported buying nothing, when what they bought is
# the atom's FIRST foreign adjudication on either plane.
#   * `declare-interest` <- wz_matching_status_through_zenohd_router (y774) --
#     the SUBSCRIBERS interest, judged by a real zenohd deciding whether to
#     forward a real pico subscriber's declaration to wz's face. Its first run
#     was RED and found that `preset-ap-client` shipped the matching listener
#     without `declare-interest`, so the listener was inert behind a router.
#   * `declare-interest` <- wz_querier_matching_through_zenohd_router (y775) --
#     the QUERYABLES half, a separate file because it swaps the wire bit, the
#     registry, the feature gate, the router gate and the foreign process. The
#     pair is what makes each specific: damaging the querier's emit reds only
#     its own witness.
# R311y778 takes it to 823. `declare-final` had ONE adjudicating test before
# this (it is on the SINGLE-ADJUDICATOR list) and gains a second here:
#   * `declare-final` <- wz_router_terminates_a_pico_liveliness_get -- a real
#     zenoh-pico `z_get_liveliness` against a wz `routing-routes` router. It is
#     the atom's first witness for the CURRENT-interest terminator specifically,
#     and the requester is the one consumer in either upstream that observably
#     waits for it (pico's write filter ignores the message; see R311y777).
# R311y781 takes it to 824. `adminspace-read` gains a second adjudicating test:
#   * `adminspace-read` <- wz_router_adminspace_read_deny_seen_by_pico_z_get -- a
#     real zenoh-pico `z_get` against a `--no-admin-read` wz ROUTER, which until
#     this round could not deny at all (its admin host hardcoded `read: true`).
#     The atom's existing witness is the PEER deny (E6g); this one speaks for the
#     router tier, where `answer_router_admin_query`'s own gate lives and where the
#     suppressed legs -- linkstate DOT and route-successor -- exist only on a
#     two-router federation. A different host, a different answerer, same atom.
# R311y791 takes it to 825. `liveliness-history` gains a second adjudicating
# test, and it leaves the SINGLE-ADJUDICATOR list this run printed it on:
#   * `liveliness-history` <- wz_liveliness_history_replays_locally_to_a_late_
#     second_subscriber_behind_zenohd -- the atom's existing witness is a
#     subscriber declared BEFORE the session is driven, which zenohd serves off
#     its answer to that subscriber's own CURRENT interest. This one declares a
#     SECOND history subscriber after the first has seen the token, where zenohd
#     answers with the id it already used for the resource (the broker hat
#     reuses the face's `local_tokens` entry,
#     `zenoh/src/net/routing/hat/broker/interests.rs` @ `.entry(token.clone())`)
#     and wz's first-declaration-wins guard drops the reply -- so only the R311y790
#     declare-time local replay can serve it. Same atom, same router, a plane
#     the first witness cannot reach.
# R311y798 takes it to 828. `session-matching` gains THREE adjudicating tests,
# all in wz_querier_all_complete_vs_pico_queryable.rs, for the AllComplete axis
# R311y797 built and could not witness:
#   * a_pico_incomplete_queryable_is_refused_by_an_all_complete_wz_querier --
#     the REMOTE arm. pico's stock `z_queryable` declares `complete = false`,
#     at which value pico OMITS the QueryableInfo ext entirely
#     (codec/declarations.c:107-112), so this binds wz's reading of an ABSENT
#     ext against a real encoder rather than against wz's own fixture.
#   * an_incomplete_session_local_queryable_does_not_satisfy_the_all_complete_
#     querier -- the LOCAL arm, one argv token (`--queryable-complete`) away
#     from the leg below. Its session opener is a `z_sub` and not a
#     `z_queryable` deliberately: a falsify probe showed that with pico's own
#     queryable in scope the leg reddened for the REMOTE arm's defect too, so
#     it proved "something refuses" rather than "the local half refuses".
#   * a_complete_session_local_queryable_does_satisfy_the_all_complete_querier
#     -- the anti-vacuity twin of the other two. An AllComplete watch that were
#     simply inert would satisfy both silences; this one makes it speak.
# R311y799 takes it to 830. `session-matching` gains the ACCEPT half of the same
# axis, in wz_querier_all_complete_vs_zenohd_storage.rs, and the adjudicator is a
# DIFFERENT implementation from y798's on purpose:
#   * a_zenohd_storage_declared_complete_satisfies_an_all_complete_wz_querier --
#     the only leg in this corpus where a FOREIGN encoder SETS the completeness
#     bit. zenoh-pico structurally cannot: its stock z_queryable example takes no
#     completeness option, so a pico `complete = true` would need a patched
#     oracle. zenoh-full's storage-manager declares its storage's queryable with
#     `.complete(self.configuration.complete)` (service.rs:154) from a plain
#     config key, so a stock zenohd sets it from the command line.
#   * a_zenohd_storage_declared_incomplete_does_not_satisfy_it -- its twin, one
#     config key apart, without which the leg above would be satisfied by a wz
#     that ignored the bit entirely. It also carries the ordinary querier's rise
#     as the control that zenohd forwarded the declaration at all.
# Together they also MEASURE what y798 left open: whether the routed path
# preserves the declarer's bit, which it does with one storage behind the router.
# R311y803 takes it to 833, in wz_router_routes_liveliness_pico_interop.rs. The
# atom under grade is the LIVELINESS plane of the `routing-routes` STAR router,
# which recorded no token at all until this round, and the three links are two
# atoms across two legs:
#   * wz_router_carries_a_pico_token_and_retracts_it_when_the_holder_dies --
#     TWO links (`liveliness-subscriber` + `routing-routes`), because the fixture
#     grades both halves of one clause: pico A's token reaching pico B through
#     the router, and the retraction wz SYNTHESISES when it watches A die. The
#     driver of the second half is a SIGKILL rather than a SIGINT: on SIGINT
#     `z_liveliness` retracts its own token, so the graceful shape would witness
#     the PEER's withdrawal, an arm the rise already covers.
#   * wz_router_replays_a_pre_existing_pico_token_to_a_history_subscriber -- one
#     link, the CURRENT dump, with the ordering reversed so the token predates
#     the subscriber's session. Its `-h`-off twin declares `none`: it binds the
#     replay to the CURRENT bit and claims no atom of its own.
# The substrate is the point. `wz_router_hat_liveliness_history_pico_interop.rs`
# grades the same observable on `--router-hat`, whose token plane is a different
# atom (`routing-token-tables`) and was already built; the star router's was not.
# The exit_on_first round takes it to 836, in
# pico_c_examples_on_wz_capi_dropin.rs. ONE new leg,
# `pico_zscout_source_on_wz_capi_reports_every_zenohd_on_the_group`, carrying TWO
# links because it grades two atoms at once: `api-compat-pico` (upstream's own
# `z_scout.c`, unmodified, on wz's cdylib) and `scouting-active` (pico's
# `exit_on_first == false` survey arm, which wz gained this round). Its sibling
# spawns ONE zenohd and therefore cannot grade the second — a single answer is
# reported identically by a survey and by a first-answer lookup, measured by a
# damage probe that leaves the one-router leg green and reds this one.
# The solicited-declare routing round takes it to 838, in
# wz_liveliness_get_zenohd_pico_interop.rs. ONE new leg,
# `a_zenohd_answered_liveliness_get_does_not_fire_a_live_subscription`, TWO
# links because the rule spans two planes: `liveliness-get` (the answer reaches
# the requester) and `liveliness-subscriber` (and reaches nobody else). Its
# claim is an ABSENCE, which is why the file's lane is count-guarded in the same
# commit -- a de-selected absence assertion reports success by silence.
# The consolidation-byte round takes it to 842, in
# query_consolidation_wire_byte_divergence.rs. THREE new legs carrying FOUR
# links: the zenohd leg and the pico leg each grade `codec-request` on their own
# encoder, and the wz parity leg grades `query-consolidation` and `query-get`
# together because the byte it pins is meaningless without the request that
# carries it. proven/partial did NOT move -- all four atoms were already
# `partial` -- which is the case this counter exists for: a first witness on a
# NEW plane of an already-graded atom is invisible to the per-atom bit.
# The close-scope round takes it to 844, in close_scope_zenohd_witness.rs. ONE
# new leg, TWO links: it reads the scope flag off a Close a real zenohd wrote,
# which grades `codec-close` (the flag is a field of that message) and
# `session-unicast-open` (the Close it reads is the establishment-phase reject,
# reached by handing zenohd's accept FSM a KeepAlive where it demands an
# InitSyn). The leg exists because the round it lands with changed wz's own
# scope byte on the strength of a claim about zenoh's SOURCE, and the class of
# claim this tree keeps retracting is exactly that one -- R311y838 ratified a
# divergence off zenoh-pico's constructor and missed the cap one function later.
# The router QUERY-plane round takes it to 847, in
# wz_router_routes_pico_interop.rs. TWO new legs, THREE links, MEASURED not
# guessed (844 -> 847 is exactly the three `wz-proves` lines added). The
# headline leg grades `routing-routes` AND `declare-queryable`: a real pico
# `z_get` reaches a real pico `z_queryable` through a wz `--router`, so the
# router's query fan-out and the DeclareQueryable it built the route from are
# both under a foreign endpoint at each end. The empty-route leg grades
# `routing-routes` alone -- a query nothing matches must still be CLOSED, and
# what it grades is the router's own termination, not any queryable.
#
# The second leg's deadline is 5s rather than the file's usual 15s, and that is
# a load-bearing number rather than impatience: pico closes its OWN query at
# `Z_GET_TIMEOUT_DEFAULT 10000` and prints the identical final line, so a
# generous deadline makes the leg green whether or not wz answered. Measured
# both ways -- at 15s it stayed GREEN under the probe that deletes `route_query`
# outright; at 5s it reds, and the real router-sent final arrives in 50ms.
# R311y841 takes it to 849, in the NEW wz_router_query_target_zenoh_interop.rs.
# ONE leg, TWO links, MEASURED not guessed (847 -> 849 is exactly the two
# `wz-proves` lines added). It grades `routing-routes` AND `declare-queryable`
# against a counterparty class this tree did not have: the CORE zenoh examples
# (`zenoh-core`), which are the only foreign binaries that can declare a
# queryable `--complete` and query with an explicit `--target`. zenohd declares
# no queryable at all and zenoh-pico's hardcodes `complete = false`, so before
# this round the QueryTarget decision had no foreign adjudicator that could even
# express its input.
# R311y900 takes it to 853, in the NEW zenoh_ext_body_foreign_witness.rs. ONE
# leg, TWO links, MEASURED not guessed (851 -> 853 is exactly the two
# `wz-proves` lines added). It grades `codec-declare` and `codec-request`
# against a shape no other leg in this tree has: BOTH ENDS OF THE TAPPED
# CONNECTION ARE FOREIGN. A stock `z_queryable --complete` dials through the
# tap and a stock `zenohd` forwards a stock `z_get --target ALL_COMPLETE`
# query back through it, so wz appears only as the reader of the synthesised
# pcap. Every other foreign witness here puts wz on one half of the wire,
# which is the right shape for grading an ENCODER and the wrong one for
# grading a DECODER -- a decoder needs no seat at the table, and open-debt
# item 406 was filed because the Z64 extension-body walkers had only ever been
# judged against this tree's own producers.
# R311y902 takes it to 855, in the NEW zenoh_auth_body_foreign_witness.rs. ONE
# leg, TWO links, MEASURED not guessed (853 -> 855 is exactly the two
# `wz-proves` lines added). It grades `session-extauth` and
# `access-extauth-usrpwd` in the shape R311y900 opened: BOTH ENDS OF THE
# TAPPED CONNECTION ARE FOREIGN. The reason it had to be that shape is
# specific to auth and worth recording -- the usrpwd body that carries
# `{user, hmac}` is written by the DIALER, and every existing auth interop
# test in this tree has wz dialling, so pointing the dissector at those
# captures would have graded wz's encoder against wz's decoder. A stock
# `z_get` carrying `transport/auth/usrpwd/{user,password}` is the initiator
# here, and a stock zenohd holding the dictionary is the acceptor.
# Round 2020 (item 271) — 855 -> 856. The INTEREST plane gained a foreign
# adjudicator: `the_interest_plane_reads_a_real_zenohd_session` runs
# `wz_capture::interest::interests` over a real zenohd session, where every
# fixture that plane had ever seen was built by this tree's own encoders.
# R311y569 asked for this counter precisely so that closing a plane MOVES it,
# and the gate refused the push until the claim was written here — which is the
# counter working rather than an obstacle to it.
# R2094 (item 510) — 856 -> 859, in the NEW zenohd_scouts_wz_router_interop.rs.
# ONE leg, THREE links, MEASURED not guessed (856 -> 859 is exactly the three
# `wz-proves` lines added), and one of them takes `scouting-responder` OFF the
# SINGLE-ADJUDICATOR list this file prints. The atom's only foreign witness was
# `zenohd_scouts_wz_interop`, which drives the PEER role on a demo built without
# `router-hat-router` — so the role a stock zenoh client's autoconnect default
# actually asks for (`["router"]`, DEFAULT_CONFIG.json5:149) had answered nothing
# but this tree's own scouter, and R2089's witness is wz<->wz precisely because
# A4-3 refuses it a marker. `router-hat-router` gains its first foreign witness
# on the DISCOVERY plane for the same reason: its existing zenohd adjudicators
# all dial, or are dialled at, an endpoint the test hands over, and none of them
# establish that the run-mode can be FOUND.
# R2200 (item 558) — 859 -> 865, in the NEW wz_channel_reassembly_zenohd_interop.rs.
# TWO proof legs, THREE links each (their `wz-proves` lines are exactly the
# delta); the calibration TWIN beside each declares `none` and is counted
# nowhere, which is the arrangement A4-3 asks for. What moved is not that
# `transport-fragmentation` gained another zenohd witness -- it had two -- but
# that none of them said anything about CHANNELS: `priority`, `reliability`,
# `conduit` and `qos` appear in neither of those two files, while wz keys a
# reassembly chain on `(peer, reliable, priority)`. `transport-qos` gains
# witnesses in which the conduit is not merely negotiated but SEPARATES two
# chains that overlap on one link.
#
# The two proofs are two witnesses rather than one repeated because they take
# the chain key's halves SEPARATELY -- priorities at one reliability, then
# reliabilities at one priority. MEASURED: dropping `priority` from
# `find_active` reds the first and not the second, dropping `reliable` reds the
# second and not the first, so neither is a duplicate of the other and the
# count is honest at six.
# R2221 (items 568, 569) — 865 -> 873, across two NEW zenohd fixtures. Their
# `wz-proves` lines are exactly the delta, and both files put their calibration
# arms behind `none --` so nothing is counted twice.
#
# `wz_negotiated_axes_zenohd_interop.rs` (item 568) is the one that changes what
# the number MEANS for these atoms. `codec-init-body` had zenohd witnesses
# already; none of them read `seq_num_res` or the `0x7` PATCH level AS A
# NEGOTIATED VALUE, so both axes' assertions in this tree stood on a wire this
# tree wrote. `codec-frame` gains a witness in which the frame's SEQUENCE NUMBER
# is the subject rather than the frame's arrival.
#
# `zenohd_binary_door_dissection.rs` (item 569) grades the decode of a genuine
# router's bytes through the fixed-layout C record — offset, length and time as
# VALUES. Its sweep and clock legs declare `none`: the sweep's inputs are
# mutated bytes no implementation would send, and the clock is the harness's.
#
# EIGHT, and the arithmetic is stated so the number is checkable rather than
# copied off a failure message: three proof legs in the 568 file at two atoms
# each (its twin declares `none`), plus one leg in the 569 file at two atoms
# (its two siblings declare `none`).
#
# R2224 (open-debt item 572) — 873 -> 877, and the arithmetic again. FOUR, from
# two new proof legs in `wz_negotiated_axes_zenohd_interop.rs` at two atoms
# each: `wz_adopts_the_request_id_ring_a_genuine_zenohd_answered`
# (`codec-init-body` + `session-unicast-open`) and
# `wz_negotiates_qos_only_when_a_genuine_zenohd_offers_it_back` (`transport-qos`
# + `session-unicast-open`).
#
# The round's other two new legs add NOTHING here, and that is the declaration
# working: `wz_keeps_a_request_id_ring_below_what_a_genuine_zenohd_holds` and
# `wz_lowlatency_offer_is_not_negotiated_by_a_stock_zenohd` are CALIBRATION
# TWINS and each declares `none`. A negotiation that correctly does not happen
# adjudicates nobody's implementation, so a round that added two controls and
# moved this counter by two would be counting its own controls as evidence.
#
# R2226 (open-debt item 575) — 877 -> 879, and the arithmetic again. TWO, from
# the one proof leg in `wz_chain_drop_zenohd_interop.rs` at two atoms:
# `transport-fragmentation` and `codec-fragment`, both `zenohd->wz`.
#
# ⚠ THAT LEG'S HEADLINE CLAIM IS A NEGATIVE — the `0x3 Drop` marker does NOT
# reach the wire — and it still adjudicates, which is why it counts. What a
# foreign implementation does at its abandon path is a fact about that
# implementation's fragment TX, measured against it; the leg pins the bytes it
# writes there (exactly one zero-length batch) as well as the ones it does not.
#
# Its calibration twin adds nothing here and declares `none`, on this counter's
# standing rule: a chain that correctly completes adjudicates nobody.
#
# R2244 — 879 -> 880, and this one is a DEBT PAID LATE rather than a claim
# declared with its round. ONE link, from `df0ec18b` (R2238): the abandon leg
# `wz_abandons_an_over_budget_chain_with_a_marker_a_real_zenohd_accepts` in
# `wz_fragment_tx_zenohd_interop.rs`, claiming `transport-fragmentation
# wz->zenohd`. It is the MIRROR of the R2226 leg two paragraphs up — that one
# measured what a genuine zenohd writes at ITS abandon path, this one measures
# what a genuine zenohd DOES WITH wz's `0x3 Drop`, so it adjudicates zenohd's
# fragment RX and counts.
#
# ⚠ THE ROUND THAT ADDED IT DID NOT MOVE THIS LINE, WHICH IS THE FAILURE THIS
# COUNTER EXISTS TO MAKE LOUD, AND IT WAS LOUD: hosted Layer A4 has been red at
# `measured 880, declared 879` on THREE consecutive pushes (the run at
# `847e725c`, which carried `df0ec18b`, and both runs after it). That is
# verbatim the three-in-a-row shape pre-push gate 2b was built for after
# R311y759/y760/y762. Re-derived rather than trusted: the diff from the commit
# that declared 879 to HEAD contains exactly ONE added `wz-proves:` line in
# `crates/`, and gate 2b's own scoping expression matches that push range, so
# the gate was not defective — it did not run.
# R2248 (open-debt item 595) — 880 -> 881, in the NEW
# `pico_declared_keyexpr_census_witness.rs`. ONE link, and the step's shape is a
# witness for a resolution nothing foreign had ever adjudicated: `declare-keyexpr
# pico->wz` had witnesses for the MESSAGE, and none for what the analyzer does
# with the id afterwards. Stock `z_put` declares the alias, publishes through it
# and undeclares it, and the census must report the row under the path pico
# serialised. Measured, not guessed: the audit read `881, declared 880` with the
# file staged, which is exactly its one `wz-proves:` line.
# R2306 (open-debt item 156) — 881 -> 882, in `zenoh_c_config_document_oracle.rs`.
# ONE link, and it is a debt R2303 left rather than new ground: that round added
# the file and no annotation, so hosted A4 refused it on two consecutive pushes
# with `corpus test declares nothing: 1` — the ANNOTATION was missing, which is
# the other half of the same gate. The claim it now carries is its siblings'
# (`api-compat-c wz->zenoh-c partial`), because it links the real `libzenohc.so`
# as the second arm; `partial` is the config plane and nothing else. Measured,
# not guessed: the audit read `882, declared 881` with the annotation in place.
# R2307 (open-debt item 515) — 882 -> 885, in
# `zenohd_scouts_wz_config_router_interop.rs`. THREE links, and they are the
# three its argv sibling already claims: an atom's proof is a claim about a
# REACHABLE path, and until this file the only path a foreign adjudicator had
# walked to `scouting-responder` / `scouting-multicast` / `router-hat-router`
# was wz's own command line. The spelling an operator types is
# `--config their.json5`, and item 515 is the record that nothing foreign had
# read the role it selects. Measured, not guessed: the audit read
# `885, declared 882` with the file staged, which is exactly its three lines.
# R2376 — 888 -> 890, and this is R2374's debt paid rather than new ground.
# That round added two `wz-proves:` annotations to
# `wz_storage_host_adminspace_read_deny_to_pico_zget.rs` (`adminspace-read
# pico->wz` and `adminspace-write pico->wz`, one above each `#[test]`) without
# moving this constant, so hosted A4 has been red since. Attribution MEASURED,
# not inherited: `git log -S` names commit `5008b477` as the one that introduced
# both lines, and the audit reads `890, declared 888` on the tree that carries
# them. They are real links — a foreign pico CLI adjudicates each — so the pin
# moves to meet them.
#
# ⚠ What this does NOT explain, and the next round should not assume it does:
# pre-push gate 2b triggers on exactly this (`wz-proves:` moving in the pushed
# range) and its logic reads correct, yet that push landed. Either the hook did
# not run for it or it was bypassed; both are unverified here, so nothing is
# claimed.
# R2562 — 890 -> 898, from `wz_multicast_departure_witnessed_by_pico.rs`: EIGHT
# links across two tests (5 + 3), each adjudicated by a real zenoh-pico peer.
# Measured, not counted off the diff: the audit read `898, declared 890` with the
# file staged, which is exactly its eight lines.
#
# WHAT MAKES THEM NEW RATHER THAN MORE OF THE SAME, which is the distinction this
# ratchet exists to record: `session-multicast` already had seven foreign proofs
# and every one is marked `partial`, because each witnesses wz ARRIVING. Nothing
# foreign had ever adjudicated wz LEAVING, which is why the atom's reason could
# carry "no foreign witness for the departure story" with seven proofs standing.
# These two tests close both halves of it — the announced departure (pico decodes
# wz's multicast Close) and the inferred one (pico's lease sweep expires a silent
# wz) — so they are claims on a plane no prior link reached.
#
# ⚠ They required the ORACLE to change, not just the corpus: the pico signal they
# witness sits under `Z_FEATURE_CONNECTIVITY`, which the vendored default leaves
# at 0, so the built `libzenohpico.so` exported ZERO `connectivit*` symbols before
# this round. `scripts/build-zenoh-pico-cli.sh` now requests the flag, asserts it
# against the GENERATED config.h, and installs `z_info`.
#
# The foreign VANISH round takes it to 899, in
# wz_matching_purge_on_pico_vanish.rs. ONE new leg, ONE link, and the +1 is the
# whole point of this counter rather than of the per-atom bit: `session-matching`
# was already `partial` with several pico witnesses, and every one of them
# adjudicates a DECLARED transition -- a subscriber arriving, or leaving by a
# retraction wz READS. Nothing foreign had ever adjudicated a peer that simply
# STOPS. This leg SIGKILLs a real pico `z_sub`, which cannot send an
# UndeclSubscriber by any path (without `-n` that binary never leaves its
# `while (1)` and so never reaches its own `z_drop`), so only the link-loss
# purge can lower wz's verdict. Marked `partial`: it closes ONE of that atom's
# four witness gaps and says nothing about the other three.
#
# R2579 (+1, 900) -- `session-matching` again, and this one did not fill a gap so
# much as EXPOSE one. Its residual list asked for a foreign witness of a matching
# status computed over a SESSION-LOCAL queryable; the witness was built as a
# compile-once-link-twice differential against `libzenohc.so` and it went RED,
# because wz's C ABI read the face sessions alone while a declaration also lands
# on the face-independent local plane. So the entry that moves this counter is a
# leg whose first run was a defect report. Marked `partial`: it covers the
# QUERYABLE plane's local half on one ABI, and the matching LISTENER still
# installs per face.
#
# R2581 (+2, 902) -- `session-matching`'s residual (3), SEVERAL queryables of
# DIFFERENT completeness behind one zenohd. Two legs, each with a control that
# reds IT and nothing else: the aggregate (one complete includer satisfies the
# querier despite an incomplete neighbour) and inclusion (a COMPLETE storage
# that merely intersects does not). Both need a WILDCARD querier keyexpr --
# against the literal the older pair uses, every intersecting queryable also
# includes, so those two legs cannot see either axis.
# R2586 — 902 -> 903: `transport-link-udp` pico->wz (partial), the atom's first
# FOREIGN witness of the `#join=` key. A pico `z_pub` in its own network
# namespace sends to a group wz reaches only through `#join=` on the pinned veth
# end. The namespace is what lets the silent arms discriminate: on one host the
# peer's own membership reaches wz through IP_MULTICAST_ALL. Partial because
# `ttl` is still unwitnessed by any foreign party.
# R2587 — 903 -> 904: `transport-link-udp` zenohd->wz (partial), the `ttl` key
# adjudicated by zenohd ON THE WIRE. zenohd and the wz router demo each get
# `#iface=<veth>;ttl=5` and then no key, and a libc `IP_RECVTTL` reader inside a
# namespace must read the same IP header value from both (5, then 1). The key sets
# the header field and one link does not decrement it, so no routed hop is
# needed. Reach across routers is kernel forwarding, and this claim does not cover it.
# R2590 — 904 -> 908: `transport-link-tcp`, `-tls`, `-udp` and `-quic` zenohd->wz
# (partial), one table-driven leg for the `bind` and `dscp` link keys. zenohd and
# the wz demo each dial a libc observer that reads the source address and the TOS
# byte of the first packet, zenohd adjudicates every row, and every keyed row has
# an unkeyed row on its scheme. Partial because each atom keeps other unread keys,
# and because on QUIC the TOS byte is quinn's ECN codepoint in both implementations.
# R2591 — 908 -> 910: `transport-link-tcp` and `-tls` zenohd->wz (partial), a second
# leg in the same file for `so_sndbuf` / `so_rcvbuf`. Neither key is in a header, so
# the observer reads the dialer's SYN window scale from the accepted end's `TCP_INFO`
# and the dialer socket's `rb` / `tb` from `ss`, after calibrating both on a plain
# socket. Partial because the same two keys also arrive from the zenoh config file,
# which wz does not read yet.
# R2594 — 910 -> 911: `query-reply` wz->zenoh (partial), the QoS a queryable's
# reply carries. A stock zenoh queryable and the wz demo queryable answer the same
# stock `z_get` through the same zenohd, each behind a tap, and the wz Response's
# `ext_qos` must equal the stock one recorded in that run. Partial because the
# ResponseFinal's QoS is printed there and not yet asserted, and because a stock
# get cannot vary its QoS, so inheritance itself is witnessed in-tree.
# R2623 — 911 -> 916, RISING because a round added foreign adjudication, which
# is what this counter exists to record. The leg is
# `wz_router_hat_hlc_stamps_a_bare_pico_put_for_pico_zsub_attachment`: a real
# zenoh-pico `z_put` publishes a bare Put, a wz `--router-hat` stamps it, and a
# real zenoh-pico `z_sub_attachment` decodes the timestamp, so BOTH ends of the
# claim are foreign and wz is the only hop in between. Its two claims
# (`time-hlc pico->wz`, `router-hat-router pico->wz`) reach five adjudicator
# links across the lanes that run this binary.
# R2624 — 916 -> 918, rising because the round added foreign adjudication of a
# kind this tree had none of: a wz-AUTHORED oracle linked against the pinned
# zenoh (`oracles/future-stamp`), driving the two `treat_timestamp` arms that are
# selected by the VALUE of an inbound timestamp. Its two legs claim
# `time-hlc zenoh->wz`, which the `zenoh-core` class admits.
# R2626 — 918 -> 919: the DROP arm's leg
# (`wz_router_hat_told_to_drop_future_timestamps_delivers_nothing`) claims
# `time-hlc zenoh->wz`, adjudicated by the same upstream-linked oracle the
# absorb / replace arms use. That closes the last clause `time-hlc` carried.
# R2631 — 919 -> 923, RISING because a round added foreign adjudication in the
# direction this tree had none of for usrpwd: a stock zenoh `z_get` configured as a
# usrpwd INITIATOR authenticating to a wz RESPONDER
# (`zenoh_usrpwd_client_to_wz_responder.rs`). Every earlier usrpwd leg had wz
# dialing. Two tests each claim `session-extauth` and `access-extauth-usrpwd`,
# and a link is a distinct (atom, test) pair, so the first test's two
# `session-extauth` directions count once: 2 tests x 2 atoms = 4.
# R2790 — 923 -> 925, RISING because two rounds gave
# `adminspace-config-hotreload` foreign adjudication of its DECLARATIVE half,
# one link each and in opposite directions. R2787's
# `wz_storage_host_plugins_section_drives_the_storage_manager_via_pico` is
# `pico->wz`: a stock pico client WRITES the storage manager's document, key by
# key, and the host's verdict for each write is what the leg waits on. R2788's
# `wz_storage_host_plugins_section_from_a_config_file_serves_via_pico` is
# `wz->pico`: the host is started on a config FILE and the pico client reads the
# storage back, so what is adjudicated is what wz SERVES rather than what it
# accepted. Both name one atom, and a link is a distinct (atom, test) pair.
#
# ⚠ The first of the two was pushed WITHOUT this constant moving, and hosted
# Layer A4 redded for it (run 35672309641). That is this ratchet's own class —
# a hosted-only gate is invisible to the commit that moves it — and the cost is
# recorded here rather than in prose: the round that adds a `wz-proves` line
# measures this number with `bash scripts/audit-crossimpl-proof.sh` before it
# pushes.
# R2804 — 925 -> 930, RISING because `storage-backend-filesystem` gained its
# first foreign adjudicator: the stock `zenoh-backend-filesystem` 1.10.1,
# driven in-process by `oracles/fs-backend`, shares one directory with wz's fs
# backend (`wz_fs_backend_shares_a_directory_with_upstream.rs`). Five tests,
# one atom, both directions; a link is a distinct (atom, test) pair, so the
# prefix-conflict test's two directions count once: 5 tests x 1 atom = 5.
#
# ⚠ It was pushed WITHOUT this constant moving (4190d455), the same class as
# R2790 above, and hosted Layer A4 redded on every main run after it (first
# 35806887276). Measured at 4190d455^ = 925 and at 4190d455 = 930, so the
# whole rise is that one commit.
# R2810 — 930 -> 932, RISING because `transport-link-udp`'s RELIABLE variant
# (`udp/...?rel=1`, the plaintext QUIC stream link) gained its first foreign
# adjudicator: `wz_udp_reliable_zenohd_interop.rs`, stock zenohd dialing wz's
# reliable listener and being dialed by wz. Two tests, one atom, one direction
# each: 2 tests x 1 atom = 2. Measured by `run-ci.sh --layer A4` before the
# commit, which is the rule R2790 wrote down.
# R2811 — 932 -> 934: `wz_peer_gossip_query_zenohd_interop.rs`, the query plane
# across a wz gossip peer and a stock zenohd peer, one test per direction, both
# `routing-peer`: 2 tests x 1 atom = 2. Measured by `audit-crossimpl-proof.sh`
# before the commit (`measured 934, declared 932`).
# 934 -> 936: `reply_keyexpr_contract_zenoh_zget.rs`, a stock zenoh `z_get`
# reading wz's responder-side `reply ⊆ query` refusal (default get) and its
# `_anyke` opt-out: 2 tests x 1 atom (`query-get`) = 2. Measured by
# `audit-crossimpl-proof.sh` before the commit (`measured 936, declared 934`).
# R2821 — 936 -> 937: `wz_plugin_config_write_starts_and_stops_a_library_plugin_via_pico`
# (`wz_plugin_dynamic_loading_pico.rs`, R2820's `d031c23a`), a stock pico `z_put`
# driving the config write that starts and stops a library plugin: 1 test x 1
# atom (`adminspace-config-hotreload`) = 1. ⚠ Pushed WITHOUT this constant
# moving, the R2790 / R2804 class again; hosted A4 redded on 35917348925.
# Measured `937` by `run-ci.sh --layer A4` at R2821's HEAD, whose own commits
# add no `wz-proves` line.
# R2859 — 937 -> 939. +1 is R2857's `0f4a1603`
# (`wz_storage_host_serves_its_config_metadata_as_zenohd_does`, a stock zenohd
# and a pico `z_get` reading `metadata`), pushed without this constant moving:
# the hosted A4 red on 36086732537 / 36088995113 (`measured 938, declared 937`).
# +1 is this round's `wz_router_lists_a_pico_multicast_member_in_its_sessions`
# (1 test x 1 atom, `adminspace-core`). Measured `939` by `run-ci.sh --layer A4`
# at this round's working tree.
# R2880 — 939 -> 938, a witness WITHDRAWN, not lost: the
# `router-master-election wz->zenohd partial` marker on
# `wz_router_hat_and_zenohd_federate_a_pico_query`. Open-debt item 751 step 6
# moved the query plane onto the inter-region filter and removed the
# route-master election with its last caller, so the leg no longer exercises
# the atom's subject (1 test x 1 atom = 1). Measured `938` by
# `audit-crossimpl-proof.sh` at this round's working tree.
# R2904 — 938 -> 946, EIGHT links from five legs that all went out without this
# constant moving, the R2790 / R2804 / R2821 class a fourth time. ATTRIBUTED by
# the `wz-proves` lines each commit since R2880's `004727ac` adds, tests x atoms:
# +4 R2900 `ead1ede0`, `wz_peer_mesh_dials_zenohd_over_unixsock` and
# `wz_router_mesh_dials_zenohd_over_unixsock` (2 x `routing-peer` /
# `routing-router` + `transport-link-unixsock`); +1 R2901 `daf9cd50`,
# `wz_peer_publish_routes_through_zenohd_to_pico_zsub`; +1 R2902 `c6c0f31c`,
# `wz_client_query_through_a_wz_peer_reaches_a_pico_queryable_on_zenohd`; +2
# R2903 `e4dab13b`, `pico_publisher_on_a_wz_peer_reaches_a_pico_subscriber_on_zenohd`
# (`routing-peer` + `routing-interest-pending-gc`). 938 + 8 = 946, the value
# `audit-crossimpl-proof.sh` measured at this round's working tree.
# +1 R2949 `c8021257`, `a_cancellation_token_stops_a_get_identically_on_wz_and_libzenohc`
# (`api-compat-c`, a first zenoh-c adjudicator for the cancellation plane).
# 946 + 1 = 947, the value gate 2b measured on R2949's first push attempt.
# +1 R2953 `6335a542`, `a_held_local_query_keeps_its_get_open_identically_on_wz_and_libzenohc`
# (`api-compat-c`, the session-local held query against libzenohc). 947 + 1 =
# 948, the value `audit-crossimpl-proof.sh` measured at this round's tree.
# +1 R2954, `orphaned_shm_segments_are_cleaned_up_identically_on_wz_and_libzenohc`
# (`api-compat-c`, the SHM orphan cleanup against libzenohc). 948 + 1 = 949,
# measured by the same script at this round's tree.
# +1 R2957, `a_sessions_own_shm_provider_is_obtained_identically_on_wz_and_libzenohc`
# (`api-compat-c`, the session's own SHM provider against libzenohc). 949 + 1 =
# 950, measured by the same script at this round's tree.
# +1 R2959, `a_declaring_program_puts_the_same_declarations_on_the_wire_as_the_real_pico`
# (`api-compat-pico`, the keyexprs a pico program declares, against libzenohpico).
# 950 + 1 = 951, measured by the same script at this round's tree.
# +1 R2964, `payload_constructors_on_wz_capi_pico_alias_and_release_as_real_libzenohpico`
# (`api-compat-pico`, which payload constructors alias and when the caller's
# deleter runs, against libzenohpico). 951 + 1 = 952, measured by the same
# script at this round's tree.
# +2 R2968, `a_pico_peer_beside_a_peer_puts_the_same_wire_as_the_real_pico` and
# `wz_router_hears_a_pico_peer_the_same_on_wz_and_on_the_real_pico`
# (`api-compat-pico`, the entity declarations and write filter of a PEER session
# against libzenohpico, beside a peer and beside a router; until this round the
# differential compared the client arm only). 952 + 2 = 954, measured by the
# same script at this round's tree.
# +1 R2970, `a_sessions_transport_capabilities_follow_its_config_on_wz_and_libzenohc`
# (`api-compat-c`, what a session's links offer from its config — QoS,
# lowlatency, compression and the qos+lowlatency refusal — against libzenohc).
# 954 + 1 = 955, measured by the same script at this round's tree.
# +4 R2980 `c64188e4`, pushed without this constant moving (the R2790 class a
# fifth time): `a_key_declared_twice_is_one_id_with_two_holders_on_the_wire_as_in_the_real_pico`,
# `an_advanced_publisher_puts_the_same_wire_as_the_real_pico`,
# `an_advanced_publisher_beside_a_peer_puts_the_same_wire_as_the_real_pico` and
# `wz_router_hears_a_pico_peer_advanced_publisher_the_same_on_wz_and_on_the_real_pico`
# (1 test x `api-compat-pico` each; the key table's holder count and the advanced
# publisher in a client, beside a peer and beside a router, against
# libzenohpico). 955 + 4 = 959, the value `run-ci.sh --layer A4` measured at
# `origin/main` 8edbe013, and what another session found red there.
# +3 R2983, `an_advanced_subscriber_declares_the_same_wire_as_the_real_pico`,
# `an_advanced_subscriber_beside_a_peer_declares_the_same_wire_as_the_real_pico` and
# `wz_router_hears_a_pico_peer_advanced_subscriber_the_same_on_wz_and_on_the_real_pico`
# (1 test x `api-compat-pico` each; the advanced subscriber in the same three
# topologies). 959 + 3 = 962, measured by `WZ_A4_REQUIRE=1 run-ci.sh --layer A4`
# at this round's working tree. A4 is a run-ci layer that pre-push defers to
# hosted CI, so it is run by hand with the round-fed gates from now on.
# +1 R2985, `a_peer_arriving_listed_and_leaving_is_told_the_same_on_wz_and_on_the_real_pico`
# (`api-compat-pico`, the connectivity plane: what a session lists and what its
# transport and link listeners are told, against libzenohpico). 962 + 1 = 963,
# measured by `WZ_A4_REQUIRE=1 run-ci.sh --layer A4` at this round's tree.
# +1 R2987, `an_open_stands_on_its_configured_id_identically_on_wz_and_libzenohc`
# (`api-compat-c`, wz->zenoh-c: the session's own zid is the config's `id`, and
# the insert and document doors refuse what the real config refuses, against
# libzenohc). It is the only new `wz-proves` marker in the range, counted from
# the diff and not assumed. 963 + 1 = 964, measured by
# `WZ_A4_REQUIRE=1 run-ci.sh --layer A4` at this round's tree, and the value
# gate 2b measured when this push was refused for the constant not moving.
# +4 R2991, `a_publisher_declared_with_options_sends_the_same_qos_as_the_real_pico`,
# `a_publisher_declared_with_options_beside_a_peer_sends_the_same_qos_as_the_real_pico`,
# `wz_router_hears_a_pico_peer_publisher_with_options_the_same_on_wz_and_on_the_real_pico`
# and `every_options_default_writes_the_values_the_real_pico_writes` (1 test x
# `api-compat-pico` each; what a declared publisher sends in a client, beside a
# peer and beside a router, and the value every options default writes, against
# libzenohpico). They are the only new `wz-proves` markers in the range, counted
# from the diff and not assumed. 964 + 4 = 968, measured by
# `scripts/audit-crossimpl-proof.sh` at this round's tree. (The +1 of R2985
# above is the connectivity plane, whose ledger row was filed as Round 2986 when
# main's R2985 landed first.)
# +6 R2992, `a_listening_session_opened_without_its_read_task_holds_traffic_until_it_is_started`,
# `a_session_opened_with_its_read_task_delivers_at_once_and_stops_when_told`,
# `a_dialled_session_opened_without_its_read_task_holds_traffic_until_it_is_started`,
# `a_dialled_session_whose_first_traffic_arrives_with_its_open_reads_none_of_it_until_started`,
# `stopping_the_read_task_waits_for_the_callback_in_flight_and_holds_the_rest`
# and `a_callback_cannot_stop_or_start_the_read_task_it_runs_on` (1 test x
# `api-compat-pico` each; the session's read task held, running, dialled and
# dialled behind a coalescing proxy, and the stop's two promises to the thread
# that calls it, against libzenohpico). They are the only new `wz-proves`
# markers in the range, counted from the diff and not assumed. 968 + 6 = 974,
# measured by `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3009 -- 974 -> 976, RISING because the shared-memory payload had no foreign
# adjudicator in either direction until the Put's layout followed its extension
# chain, and now has two: upstream's own `z_pub_shm` publishing a descriptor to a
# wz subscriber (`transport-shm zenoh->wz`) and wz's `publish_shm` read by
# upstream's own `z_sub_shm` (`transport-shm wz->zenoh`). They are the CORE
# `zenoh-examples` applications, class `zenoh-core`, registered in
# `crossimpl_corpus.py` as `zenoh_shm_example_binary`. Two links and not three:
# the same file's third leg (the publisher that lets go at once) is RED while
# the provider unlinks on drop, so it declares `none` and claims nothing, and
# the raw control declares `none` too. Counted from the diff: exactly the two
# `wz-proves` lines added.
# R3038 + R3040 -- 976 -> 978, RISING by two, both in
# `wz_shm_payload_zenohd_interop.rs`. +1 `transport-shm wz->zenoh`: the leg for a
# publisher that lets go at once, which the paragraph above records as a PIN of a
# defect declaring `none`, and which is the positive twin of the held leg now that
# the provider holds a chunk by upstream's reference count, `z_sub_shm` reading a
# payload its wz owner had already dropped. +1 `transport-shm zenoh->wz`: the
# watchdog leg, in which wz holds the first chunk zenoh's publisher sends and
# links and releases the others, and zenoh's OWN validator invalidates the ones
# wz let go of while it spares the one wz holds. Both are the same `zenoh-core`
# applications as the two above, so no new class. Counted from the diff: exactly
# the `wz-proves` line the first flipped from `none`, and the one the second added.
# 976 + 2 = 978, measured by `run-ci.sh --layer A4` at this round's tree. R3038's
# push carried the first and did not move this constant, which is the red hosted
# CI read on its run (`[A4-9]`, measured 977 against 976): A4 is a run-ci layer
# the pre-push hook defers to hosted CI, and the preflight that round was derived
# without it.
# R3042 -- 978 -> 979, RISING by one, in the new
# `wz_shm_query_reply_zenohd_interop.rs`: +1 `transport-shm zenoh->wz`, the leg in
# which upstream's `z_queryable_shm` answers through a buffer of its own provider and
# is asked past the size of its ten-chunk pool, which only a getter that gives each
# chunk back can be answered through. The same file holds two legs that declare
# `none` and claim nothing: the raw control, and the PIN of the query value ending
# the wz session, which proves what is NOT yet true. `z_queryable_shm` is another of
# the `zenoh-core` applications registered as `zenoh_shm_example_binary`, so no new
# class. Counted from the diff: exactly the one `wz-proves` line the file adds that
# is not `none`. 978 + 1 = 979, measured by `run-ci.sh --layer A4` at this round's
# tree, which this time was run BEFORE the push.
# R3045 -- 979 -> 980, RISING by one, in the same file: the PIN of the query value
# ending the wz session became the leg that proves the value arrives. Its
# `wz-proves` line went from `none` to `transport-shm zenoh->wz`, and its name
# from `..._ends_the_wz_session_until_its_codec_reads_upstreams_extension` to
# `..._reaches_a_wz_queryable_through_shared_memory`. It runs against the same
# `z_get_shm` program as before, so no new class. Counted from the diff: exactly
# that one line. 979 + 1 = 980, measured by `run-ci.sh --layer A4` at this round's
# tree, which was run before the push.
# R3048 -- 980 -> 981, RISING by one, in the same file: a new leg, the getter's own
# direction. A wz getter sends the value of its query through shared memory and
# upstream's `z_queryable_shm` reads it, which is `transport-shm wz->zenoh` against
# the `zenoh-core` application `z_queryable_shm` the file already registers, so no new
# class. Counted from the diff: exactly the one `wz-proves` line the file adds.
# 980 + 1 = 981, measured by `run-ci.sh --layer A4` at this round's tree.
# R3049 -- 981 -> 983, RISING by two, in the same file: the same leg through a declared
# querier's `get_shm` and through a querier declared on a keyexpr mapping, each against
# the application `z_queryable_shm` the file already registers, so no new class.
# Counted from the diff: exactly the two `wz-proves` lines the file adds.
# 981 + 2 = 983, measured by `run-ci.sh --layer A4` at this round's tree.
# R3050 -- 983 -> 984, RISING by one, in the same file: a zenoh publisher's shared-memory
# chunk that stays valid while the application keeps the sample it arrived in, read
# off zenoh's own headers, against the application `z_pub_shm` the file already
# registers, so no new class. Counted from the diff: exactly the one `wz-proves` line
# the file adds. 983 + 1 = 984, measured by `run-ci.sh --layer A4` at this round's tree.
# R3051 -- 984 -> 987, RISING by three, in a NEW file `wz_shm_router_zenohd_interop.rs`:
# the three router-hop legs, a wz publisher to `z_sub_shm`, `z_pub_shm` to a wz
# subscriber and a wz getter's value to `z_queryable_shm`, each with the shared-memory
# `zenohd` between the two ends, so `transport-shm` against applications the other two
# files already register and no new class. Counted from the diff: exactly the three
# `wz-proves` lines that name a layout; the raw control carries `none`.
# 984 + 3 = 987, measured by `run-ci.sh --layer A4` at this round's tree.
# R3052 -- 987 -> 988, RISING by one, in the file `zenoh_c_shm_and_advanced_on_wz_capi_c.rs`:
# upstream's `z_sub_shm.c`, compiled against wz's C ABI and against the real library,
# reports the same buffer type for a payload that upstream's own `z_pub_shm` put on
# the wire as shared memory, which is `api-compat-c zenoh->wz` against the
# application `z_pub_shm` that `zenoh_shm_example_binary` already registers, so no
# new class. Counted from the diff: exactly the one `wz-proves` line the file adds.
# 987 + 1 = 988, measured by `run-ci.sh --layer A4` at this round's tree.
# R3056 -- 988 -> 989, RISING by one, in the file `wz_shm_payload_zenohd_interop.rs`:
# the pool leg, in which a wz provider publishes the two chunks of ONE segment and
# upstream's `z_sub_shm` prints each chunk's own bytes as a shared-memory buffer, which
# is `transport-shm wz->zenoh` against an application the file already registers, so no
# new class. Counted from the diff: exactly the one `wz-proves` line the file adds.
# 988 + 1 = 989, to be measured by `run-ci.sh --layer A4` at this round's tree.
# R3058 -- 989 -> 990, RISING by one, and the net of three edits to `wz-proves` lines:
# the allocation differential `zenoh_c_shm_provider_allocation_twice_and_diff.rs` is
# restored into the tree and declares `api-compat-c zenoh-c->wz partial` (+1); the pico
# witness for an SHM-allocated query payload moves from the `z_get_shm` leg to a new leg
# of `zenoh_c_shm_and_advanced_on_wz_capi_c.rs`, which declares `api-compat-c wz->pico
# partial` (+1); and the old leg, which now pins both arms refusing, declares `none` (-1).
# Measured by `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3059 -- 990 -> 993, RISING by three, each a new `wz-proves` line in a file the audit
# already reads: leg 7 of `zenoh_c_shm_and_advanced_on_wz_capi_c.rs` (upstream's `z_pub_shm.c`
# on wz's ABI reaches upstream's own `z_sub_shm` as shared memory, `api-compat-c wz->zenoh
# partial`), leg 8 of the same file (the same for a chunk put on a declared keyexpr, same
# class), and the new `zenoh_c_shm_local_delivery_twice_and_diff.rs` (`api-compat-c
# zenoh-c->wz partial`, the class its sibling differentials declare). No new class, so no
# new execution lane is owed: leg 7 and 8 run on C1cc like leg 3b, which declares the same
# application. Measured by `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3060 -- 993 -> 995, RISING by two, each a new `wz-proves` line in
# `zenoh_c_shm_and_advanced_on_wz_capi_c.rs`: leg 9 (the derived `z_get_shm` reaches
# upstream's own `z_queryable_shm` with its value as shared memory) and leg 10 (the same
# through a declared querier), each `api-compat-c wz->zenoh partial`, the class legs 7 and 8
# already declare against the same lane and the same application. No new class, so no new
# execution lane is owed. Measured by `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3061 -- 995 -> 998, RISING by three, each a new `wz-proves` line in a corpus test that
# adjudicates against a foreign implementation: leg 11 of `zenoh_c_shm_and_advanced_on_wz_capi_c.rs`
# (upstream's own Rust `z_get_shm` asks a C queryable on each library, `api-compat-c zenoh->wz
# partial`, the class leg 3 already declares), the same-session query differential and the
# `z_bytes_to_string` differential (each `api-compat-c zenoh-c->wz partial`, the class the
# local-delivery differential already declares). No new class, so no new execution lane is
# owed. Measured by `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3062 -- 998 -> 1001, RISING by three, each a new `wz-proves` line: legs 12 and 13 of
# `zenoh_c_shm_and_advanced_on_wz_capi_c.rs` (a C queryable's chunk reply judged by upstream's
# own Rust `z_get_shm`, `api-compat-c wz->zenoh partial`; a C getter handed upstream's own
# `z_queryable_shm` reply, `api-compat-c zenoh->wz partial`) and the same-session reply
# differential (`api-compat-c zenoh-c->wz partial`). Each class is declared by an earlier
# witness against the same lane, so no new execution lane is owed. Measured by
# `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3063 -- 1001 -> 1002, RISING by one: leg 14 of `zenoh_c_shm_and_advanced_on_wz_capi_c.rs` (a
# chunk put through an advanced publisher, judged by upstream's own Rust `z_sub_shm`,
# `api-compat-c wz->zenoh partial`, the class legs 7 and 8 already declare against the same lane).
# No new class, so no new execution lane is owed. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3064 -- 1002 -> 1006, RISING by four, each a new `wz-proves` line: leg 15 of
# `zenoh_c_shm_and_advanced_on_wz_capi_c.rs` (a cache-only advanced publisher judged by upstream's
# own Rust `z_sub_shm`, `api-compat-c wz->zenoh partial`) and the three legs of the advanced-publisher
# declaration differential (the return code of each configuration, the same-session delivery of
# each subscriber shape, and which nodes hold a clock, each `api-compat-c zenoh-c->wz partial`).
# Each class is declared by an earlier witness against the same lane, so no new execution lane is
# owed. Measured by `scripts/audit-crossimpl-proof.sh` at this round's tree.
# R3065 -- 1006 -> 1007, RISING by one: the sender-side custom-protocol differential, whose
# receivers are the real library's and whose sender is the program linked against each arm
# (`api-compat-c zenoh-c->wz partial`, the class the R3064 legs already declare against the same
# lane, so no new execution lane is owed). Measured by `scripts/audit-crossimpl-proof.sh`.
# R3066 -- 1007 -> 1008, RISING by one: the receiving half of the same differential, with wz as the
# receiver over a client storage and the real library's sender as the foreign judge
# (`api-compat-c zenoh-c->wz partial`, the same class and lane). Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3067 -- 1008 -> 1011, RISING by three, each a new `wz-proves` line in
# `zenoh_c_open_roles_twice_and_diff.rs`: which endpoints a config states decides whether `z_open`
# answers and with which code, a node that listens and dials is reached from both sides, and two
# peers that dial each other keep one link (each `api-compat-c zenoh-c->wz partial`, the class and
# lane the R3064 legs already declare). Measured by `scripts/audit-crossimpl-proof.sh`.
# R3069 -- 1011 -> 1012, RISING by one: `zenoh_c_local_delivery_inline_twice_and_diff.rs`, the
# order in which the callbacks of a delivery a session makes to itself run against the calls
# that cause them (`api-compat-c zenoh-c->wz partial`, the class and lane R3067 declared).
# Measured by `scripts/audit-crossimpl-proof.sh`.
# R3070 -- 1012 -> 1016, RISING by four, each a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs`: a node with no endpoint finds a router by scouting, a node
# that scouts and finds nobody opens or fails as the real one does, two default peers find each
# other, and a peer with a live endpoint opens at once though it scouts (each
# `api-compat-c zenoh-c->wz partial`, the class and lane R3067 and R3069 declared). Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3071 -- 1016 -> 1018, RISING by two, each a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs` for the other direction of scouting: what a wz node says when
# a Scout asks for its role (six node shapes, read by the real library's `z_scout`), and whether a
# real client and a real peer that are told nothing find a wz node that listens and hear it (each
# `api-compat-c zenoh-c->wz partial`). Measured by `scripts/audit-crossimpl-proof.sh`.
# R3073 -- 1018 -> 1019, RISING by one: a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs`, a real peer that DIALS a wz peer at an endpoint opens at
# once as it does a real one (`api-compat-c zenoh-c->wz partial`). Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3074 -- 1019 -> 1021, RISING by two, each a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs` for gossip: two leaves of a hub are introduced to each other
# as they are by the real library (five placements of the two libraries), and the control, leaves
# with no listener that nobody introduces (each `api-compat-c zenoh-c->wz partial`). Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3075 -- 1021 -> 1025, RISING by four, each a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs` for the gossip keys a C session reads: a node told not to
# gossip introduces no one, a node's autoconnect and target decide whom it dials and tells, the
# strategy decides which end dials, and a target that names `client` fails the open (each
# `api-compat-c zenoh-c->wz partial`). Measured by `scripts/audit-crossimpl-proof.sh`.
# R3076 -- 1025 -> 1028, RISING by three, each a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs` for a session's `listen` as a set: a peer that states two
# listeners is reached at both, a listener that cannot bind fails the open, and one that cannot bind
# is skipped when the config says to (each `api-compat-c zenoh-c->wz partial`). Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3089 -- 1028 -> 1029, RISING by one: a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs` for the bind phase's budget and retry, a bind that fails is
# tried again inside its budget as the real library does it (`api-compat-c zenoh-c->wz partial`).
# Measured by `scripts/audit-crossimpl-proof.sh`.
# R3090 -- 1029 -> 1030, RISING by one: a new `wz-proves` line in
# `pico_listen_and_connect_twice_and_diff.rs`, a pico config that states `listen` and `connect`
# together listens and dials as the real zenoh-pico does (`api-compat-pico wz->pico partial`).
# Measured by `scripts/audit-crossimpl-proof.sh`.
# R3093 -- 1030 -> 1031, RISING by one: a new `wz-proves` line in
# `pico_initial_interest_twice_and_diff.rs`, a zenoh peer that dials a pico listener is told by the
# listener that it has sent everything it holds, as by the real zenoh-pico (`api-compat-pico
# wz->pico partial`). Measured by `scripts/audit-crossimpl-proof.sh`.
# R3096 -- 1031 -> 1032, RISING by one: a new `wz-proves` line in
# `zenoh_c_scouting_twice_and_diff.rs`, a listener a hub bound late is gossiped to a node that dials
# only the hub's neighbour, as it is on the real library (`api-compat-c zenoh-c->wz partial`).
# Measured by `scripts/audit-crossimpl-proof.sh`.
# R3099 -- 1032 -> 1035, RISING by three, each a new test in `wz_shm_router_zenohd_interop.rs`:
# with wz as the ROUTER, a zenoh publisher's chunk reaches a reader of shared memory, goes home
# to the publisher's pool when two readers hold it, and reaches a reader without shared memory as
# its bytes, each against upstream's own `z_pub_shm` and `z_sub_shm` (`transport-shm zenoh->wz`
# and `transport-shm wz->zenoh`, which a test that names both counts once). The two controls
# against upstream's router carry `none`. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3103 -- 1035 -> 1039, RISING by four, each a new test in `wz_shm_router_zenohd_interop.rs`:
# with wz as the ROUTER, the value of a query reaches a queryable of shared memory as a buffer
# and two of them as a buffer each, reaches a queryable without shared memory as its bytes, and
# the reply of a queryable of shared memory reaches a getter without shared memory as its bytes,
# each against upstream's own `z_get_shm` and `z_queryable_shm` (`transport-shm zenoh->wz` and
# `transport-shm wz->zenoh`, which a test that names both counts once). The four controls against
# upstream's router carry `none`. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3110 -- 1039 -> 1040, RISING by one: a new test in `wz_shm_payload_zenohd_interop.rs`, wz as
# the SENDER of a buffer of shared memory to upstream's own `z_sub_shm` that reads it late: the
# chunk is still delivered after its owner let go and the validator's window passed, because wz
# now keeps it confirmed until the reader acknowledges it (`transport-shm wz->zenoh`). The control
# against upstream's own publisher carries `none`. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3124 -- 1040 -> 1041, RISING by one: a new leg in `zenoh_c_shm_and_advanced_on_wz_capi_c.rs`,
# the real `libzenohc` puts a payload of two shared-memory slices on the wire and wz's C ABI
# reports it as two slices, as the same compiled subscriber linked at `libzenohc` does
# (`transport-shm zenoh-c->wz`, the library through its registered resolver). The reference arm
# is the control and carries no claim of its own. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3125 -- 1041 -> 1044, RISING by three, each a new row in `zenoh_c_scouting_twice_and_diff.rs`
# that runs one C program linked at the real `libzenohc` and at wz's C ABI and compares them
# (`api-compat-c zenoh-c->wz`): a peer answers a Scout only once its connect walk has ended, a
# router's open is held for `scouting/delay`, and a client that scouted its node does not search
# again when it is lost. The real library's row is asserted first in each. Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3126 -- 1044 -> 1045, RISING by one: a new row in the same file that runs one C program linked
# at the real `libzenohc` and at wz's C ABI on an IPv6 scouting group of each of the four scopes
# and compares them: a link-local group fails the open on both, a wider one opens and finds
# nobody on both. The real library's rows are asserted first. Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3127 -- 1045 -> 1046, RISING by one: a new row in the same file that runs one C program linked
# at the real `libzenohc` and at wz's C ABI on an IPv6 group with an IPv6 interface named for it,
# once per address of the host that can carry one, and compares them. The real library's rows are
# asserted first. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3130 -- 1046 -> 1047, RISING by one: a new test in `zenoh_c_ext_families_twice_and_diff.rs` that
# runs one C program linked at the real `libzenohc` and at wz's C ABI, fills a publication cache
# and asks it under forty-odd `_time` selectors built from the cached samples' own instants
# (`api-compat-c zenoh-c->wz`). The real library's answers are asserted first, from zenoh-util's
# grammar and not from a run. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3132 -- 1047 -> 1048, RISING by one: a new test in the same file that runs one C program linked
# at the real `libzenohc` and at wz's C ABI, holds a querying subscriber's query open, publishes
# two live samples, then answers out of order with a repeated timestamp, a repeat of a live
# sample's and one with none, and prints what the callback saw and when (`api-compat-c
# zenoh-c->wz`). The real library's lines are asserted first, from zenoh-ext's merge queue and
# not from a run. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3134 -- 1048 -> 1049, RISING by one: a new test in the same file that runs one C program linked
# at the real `libzenohc` and at wz's C ABI, joins two sessions of it by a link, declares an
# advanced publisher with a cache and a subscriber with history on each side, and counts how many
# times each callback runs (`api-compat-c zenoh-c->wz`). The real library's lines are asserted
# first. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3136 -- 1049 -> 1050, RISING by one: a new test in the same file that runs one C program linked
# at the real `libzenohc` and at wz's C ABI, opens five peers in a chain with only the first
# dialling what gossip names, once with `scouting/gossip/multihop` off and once on, and compares
# the links each ends with (`api-compat-c zenoh-c->wz`). The real library's two outputs are
# compared with each other as well, which is the measurement that the key leaves a chain's links
# alone. Measured by `scripts/audit-crossimpl-proof.sh`.
# R3137 -- 1050 -> 1051, RISING by one: a new test in the same file that runs one C program linked
# at the real `libzenohc` and at wz's C ABI, declares a queryable whose handler sends four replies
# and asks it three thousand times from the same session, counting the replies of each ask
# (`api-compat-c zenoh-c->wz`). The real library's count is asserted first. Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3138 -- 1051 -> 1052, RISING by one: a new test in `zenoh_c_scouting_twice_and_diff.rs` that
# runs one C program linked at the real `libzenohc` and at wz's C ABI, gives `scouting/multicast/
# interface` a name, a padded name, a comma list, a name nothing holds and an interface that has
# no IPv4 address or is down, and compares how two peers end (`api-compat-c zenoh-c->wz`). The
# real library's rows are asserted first where its source decides them. Measured by
# `scripts/audit-crossimpl-proof.sh`.
# R3168 -- 1052 -> 1054, RISING by two: the two tests Round 3162 added to `layer3_serial_framing.rs`
# (wz's COBS decoder and wz's serial frame verdict against the compiled pico decoder, on truncated
# and damaged input) carried no `wz-proves` tag, so A4-4 read them as declaring nothing and the
# census did not count them. Tagged `transport-link-serial codec-parity partial`, each is a link
# to the real pico code. Measured by `scripts/audit-crossimpl-proof.sh`.
# Debt 873 side finding -- 1054 -> 1057, RISING by three: the two scouting legs re-run in a
# network namespace with NO default route, one in `pico_c_examples_on_wz_capi_dropin.rs` (tagged
# `api-compat-pico` and `scouting-active`, each adjudicated by the real pico `z_scout`) and one in
# `zenoh_c_scouting_twice_and_diff.rs` (`api-compat-c`, adjudicated by the real `libzenohc`).
# Measured by `scripts/audit-crossimpl-proof.sh`.
# Item 751 -- 1057 -> 1058, RISING by one: `wz_router_hat_multicast_region_zenohd_interop.rs`
# runs the same group, unicast peer and client topology against zenohd and against a wz router,
# and the wz leg is tagged `router-multicast-faces zenohd->wz partial`; zenohd is the adjudicator
# of whether a router relays a group's Put to a unicast peer of its own region. The zenohd leg is
# a calibration and claims nothing. Measured by `scripts/audit-crossimpl-proof.sh`.
# Item 913 -- 1058 -> 1071, RISING by thirteen: the C ABI group legs and the open-failure probe.
# In `pico_peer_multicast_on_wz_capi.rs` the real pico library adjudicates what wz's drop-in puts
# on a group (declarations, interests, puts, the member listing) and the cross pub/sub legs; in
# `zenoh_c_peer_multicast_on_wz_capi.rs` libzenohc adjudicates the group pub/sub both ways and the
# subscriber announcement, and zenohd the member wz reports; `pico_open_failure_on_wz_capi.rs`
# holds wz's `z_open` codes to the real pico's. Measured by Layer A4, not counted by hand.
# Items 911 and 913 -- 1071 -> 1074, RISING by three: `pico_raweth_on_wz_capi.rs` runs
# upstream's raweth scenario across the real pico library (its raweth arm) and wz's drop-in
# both ways, and has the real `z_info.c` adjudicate the member wz reports. Measured by Layer A4.
# Upstream's defconfigs on the interop lanes -- 1074 -> 1075, RISING by one: LEG 1d of
# `pico_c_examples_on_wz_capi_dropin.rs`, upstream's `z_sub.c` compiled against pico's default
# header arm and linked to wz's build of that arm (the build `configs/zenoh-pico_defconfig`
# resolves to), adjudicated by the real pico `z_put`: 1 test x 1 atom (`api-compat-pico`) = 1.
# It was pushed WITHOUT the `wz-proves` line and hosted Layer A4 redded for it (run
# 39916164318), the class the R2790 note above records; measured by `audit-crossimpl-proof.sh`
# (`measured 1075, declared 1074`).
# L4 of docs/capi-pico-on-coop-engine.md -- 1075 -> 1078, RISING by three: `pico_dials_a_wz_listener.rs`,
# upstream's `z_pub`, `z_sub` and `z_get` dialling wz's listener (the `hold_a_listener` example of
# `wz-capi-pico`), each adjudicating `api-compat-pico` in the `pico->wz` direction: 3 tests x 1 atom
# = 3. They were never counted, because the audit resolved their binary to this test crate, whose
# closure lacks the atom and refused the claim (hosted Layer A4, run 40551486881); the helper
# `wz_held_listener_binary` now maps to `wz-capi-pico`. Measured by Layer A4 (`measured 1078,
# declared 1075`).
# L5's open item of docs/capi-pico-on-coop-engine.md -- 1078 -> 1081, RISING by three:
# `wz_pico_abi_dials_a_pico_listener.rs`, the wz ABI's `dial_a_listener` example dialling upstream's
# `z_sub`, `z_pub` and `z_queryable` run as `-m peer -l` listeners, each adjudicating
# `api-compat-pico` in the `wz->pico` direction: 3 tests x 1 atom = 3. The helper
# `wz_dialer_binary` maps to `wz-capi-pico` as `wz_held_listener_binary` does.
# Round 4028's two namespace legs of `wz_shm_establishment_zenohd_interop.rs` -- 1081 -> 1084,
# RISING by three: the control (a wz dialler that shares /dev/shm negotiates through a namespace)
# adjudicates `session-extshm` and `transport-shm` and the lenient half (a dialler with an empty
# /dev/shm and a stock zenohd both go on plain) adjudicates `session-extshm`, all `wz->zenohd`:
# 3 links. They were pushed WITHOUT the `wz-proves` lines and hosted Layer A4 redded for it (run
# 41192748568, `corpus test declares nothing: 2`); measured by `audit-crossimpl-proof.sh`
# (`measured 1084, declared 1081`).
# Step T5 of L6 -- 1084 -> 1087, RISING by three: the three legs of `pico_c_examples_on_wz_capi_dropin.rs`
# that carry a sample through a real zenohd to a subscriber on wz, each adjudicating `api-compat-pico`
# as `partial`: the plain-`tcp/` control and the leg where wz dials zenohd's `tls/` listener are
# `wz->zenohd`, and the leg where zenohd dials wz's `tls/` acceptor is `zenohd->wz`: 3 tests x 1 atom
# = 3. Measured by `audit-crossimpl-proof.sh` (`measured 1087, declared 1084`).
# docs/adminspace-client-mode.md -- 1087 -> 1088, RISING by one: the new
# `wz_client_adminspace_zenohd_interop.rs`, whose wz-client leg has a stock zenohd router
# learn a wz client's `@/<zid>/client/**` queryable and route another client's GET to it,
# tagged `adminspace-core wz->zenohd partial`: 1 test x 1 atom = 1. The zenohd-client
# control and the all-wz leg declare `none`. Counted from the diff, not yet measured.
# Open-debt item 175 and two interop legs -- 1088 -> 1091, RISING by three:
# `zenoh_close_scope_foreign_witness.rs`, where a stock `z_get` closing an established session to
# zenohd writes the Close wz's scope derivation is read against (`codec-close zenoh->wz partial`);
# the consolidation leg of `reply_qos_zenohd_differential.rs`, where a stock zenoh queryable
# answering the same query through zenohd adjudicates the consolidation field of wz's reply
# (`query-reply wz->zenoh partial`); and the replay leg of `apfull_preset_pico_interop.rs`, where
# a real pico OpenSyn replayed on another handshake is refused by the `preset-ap-full` acceptor
# (`session-unicast-accept pico->wz partial`): 3 tests x 1 atom = 3. Measured by
# `audit-crossimpl-proof.sh` (`measured 1091, declared 1088`).
# Open-debt item 173 -- 1091 -> 1093, RISING by two: `pico_nofrag_patch_answer.rs`, where the
# InitSyn of a pico built with `Z_FEATURE_FRAGMENTATION=0` (no patch level) and of the stock pico
# (CURRENT) are each answered by a wz acceptor whose InitAck is read off the relayed wire
# (`session-unicast-accept pico->wz partial`): 2 tests x 1 atom = 2. Counted from the diff, not
# yet measured.
# Open-debt item 781 -- 1093 -> 1094: the volume leg of `wz_storage_host_config_hotreload_pico.rs`,
# where a stock pico client adds a volume, mounts a storage on it and deletes the volume, and
# reads the cascade back through the status sub-tree (`adminspace-config-hotreload wz->pico`):
# 1 test x 1 atom = 1. Counted from the diff, not yet measured.
# QUIC mixed reliability -- 1094 -> 1095, RISING by one: the new
# `wz_quic_mixed_reliability_zenohd_interop.rs`, where a stock zenohd dials a wz acceptor with
# `mixed_rel=1`, holds the pair idle past wz's lease and still delivers a pico put to wz's
# subscriber, so wz's companion keepalives are adjudicated by zenohd's own companion lease
# (`transport-link-quic zenohd->wz`): 1 test x 1 atom = 1. Measured by
# `audit-crossimpl-proof.sh` (`measured 1095, declared 1094`).
# Config-key effect witnesses -- 1095 -> 1101, RISING by six: one config document handed to an
# upstream implementation and to wz for six keys. `zenoh_c_shm_session_keys_twice_and_diff.rs`
# (three tests: the promotion threshold, the promoted messages list, the shared-memory mode) and
# `zenoh_c_multicast_max_sessions_twice_and_diff.rs` (one), each `api-compat-c zenoh-c->wz
# partial`; `wz_tls_close_on_expiry_zenohd_interop.rs` (`transport-link-tls zenohd->wz partial`)
# and `wz_unixpipe_file_mask_zenohd_interop.rs` (`transport-link-unixpipe zenohd->wz partial`):
# 6 tests x 1 atom = 6. Counted from the diff, not yet measured.
# 1101 -> 1106, RISING by five: the remaining config-key witnesses of the same programme, tagged
# once the landing queue's audit read them as declaring nothing.
# `zenoh_c_declaration_aggregation_twice_and_diff.rs` (two: the subscriber and the publisher
# aggregates) and `zenoh_c_publication_qos_twice_and_diff.rs` (one), each `api-compat-c
# zenoh-c->wz partial`; `wz_storage_host_plugins_loading_matches_zenohd.rs` (two: by-name loading
# and the search dirs), `plugin-dynamic-loading zenohd->wz partial`. Measured by
# `audit-crossimpl-proof.sh` (`measured 1106, declared 1101`).
# The tokio engine's exit -- 1106 -> 1105, FALLING by one: the abandon leg of
# `wz_fragment_tx_zenohd_interop.rs` (`transport-fragmentation wz->zenohd`) set a fragment budget
# only the tokio engine's host had, and retired with it (`docs/design/tokio-engine-exit.md` 1.4).
# Counted from the diff, not yet measured.
# 1105 -> 1109, RISING by four. The six `storage-backend-filesystem` links of
# `wz_fs_backend_shares_a_directory_with_upstream.rs` (five) and
# `wz_storage_filesystem_serves_pico_zget.rs` (one) are counted in 1105 and had fallen out of the
# measure, the atom gone from the test crate's closure; they build the volume by its backend name
# again, through the arm the feature compiles. The four new are the cooperative host's legs of
# `apfull_storage_plane_pico_interop.rs`: `storage-backend-filesystem wz->pico` (two),
# `storage-backend-memory-volume wz->pico partial` and `adminspace-config-hotreload wz->pico
# partial`. Counted from the diff, not yet measured.
# 1109 -> 1111, RISING by two: the batch leg of `wz_negotiated_axes_zenohd_interop.rs`, where a
# zenohd stating the smaller batch is the one whose InitAck sets wz's send budget
# (`codec-init-body zenohd->wz`) and reassembles the chain wz cut to it
# (`transport-fragmentation wz->zenohd`): 1 test x 2 atoms = 2; its twin declares `none`.
# Counted from the diff, not yet measured.
# The tokio engine's exit -- 1111 -> 1104, FALLING by seven: the in-process legs that moved onto
# the cooperative engine build without the tokio engine, whose features are the only code
# `transport-link-udp` (four legs), `storage-backend`, `storage-mgr-complete-flag` and
# `storage-mgr-multi-storage-host` gate, and Layer A4-5 refused those claims. They are retired;
# the multicast and storage claims the cooperative engine compiles stay. Measured by
# `audit-crossimpl-proof.sh` (`measured 1104, declared 1111`).
# 1104 -> 1109, RISING by five: the legs that reach the reference zenoh-c library through
# `zenoh_c_oracle`, which the corpus reads as class `zenoh-c-lib`, declare what they prove.
# `api-compat-c` gains five: the two symbol census gates and the type footprints
# (`wz->zenoh-c partial`), the shared-library `z_put.c` leg and the option defaults
# (`zenoh-c->wz partial`); the census control, the static `z_put.c` leg and the throughput
# measurement decline. Counted from the diff, not yet measured.
# 1109 -> 1115, RISING by six. One is the group leg of
# `wz_group_cut_marker_netns_zenohd_interop.rs` (`transport-fragmentation wz->zenohd`), whose
# commit left this count behind. Five are legs that declared nothing: the cooperative storage
# legs of `coop_storage_pico_put_then_get.rs` (`storage-backend-memory-volume wz->pico partial`
# twice, `pubsub-put pico->wz`) and the stock pico legs of
# `wz_keyexpr_declare_on_use_interop.rs` (`declare-keyexpr wz->pico` twice); its two wz-to-wz
# legs declare `none`. Measured by `audit-crossimpl-proof.sh` (`measured 1115, declared 1109`).
FOREIGN_ADJUDICATOR_LINKS = 1115

# ── Execution disclosure ────────────────────────────────────────────────────────
#
# A proof that never runs is not a proof. The interop tests are #[ignore]d and their
# lanes SKIP (green) when the foreign binaries are absent, so "proven" could otherwise
# be reported off a test that has never executed anywhere — a number with MORE false
# authority than the hand estimate it replaces.
#
# Which lane carries which class is a small declared map; WHICH LANES HOSTED CI ACTUALLY
# RUNS is derived from the hosted workflows (runci_plan.HOSTED_WORKFLOWS), so the
# disclosure cannot rot when a workflow changes. (R311y264 wired E2/E6/E6b/E8/Z in, and the printed line moved with it
# without an edit here -- which is the property to keep.) Layer M used to be the hole
# named here: opt-in, so it ran on NO default path at all, not even the pre-push full run,
# and the atoms whose only witnesses live there sat in the headline `proven` regardless.
# R311y421 wired it onto the interop job with WZ_M_REQUIRE=1, so it is hosted now. It is
# STILL opt-in locally -- the guard opt_in_lanes() reads is deliberately unchanged, since
# a local sweep on a box without multicast should not hard-fail -- which is why the two
# populations can still differ for it. The PROVEN-WITH-NO-HOSTED-CI-WITNESS roll-up
# remains the thing to read; it is derived, so it will name whatever the next such lane is
# without an edit here.
# R311y271 — CLASS_LANES WAS HARDCODED, AND IT HAD ALREADY ROTTED. The comment above
# claimed "R311y264 wired E2/E6/E6b/E8/Z in, and the printed line moved with it without an
# edit here". It did not: the disclosure intersects this map with the hosted set, so a lane
# in hosted CI but ABSENT from the map is invisible to it -- and E6b was exactly that,
# printing "hosted CI runs E/E2/E6/E8" while E6b's pico proofs ran there all along. The
# roll-up COUNTS were right (ci_executes derives them end to end); only the sentence
# describing them lied, which is the failure this axis exists to catch, one level up.
#
# So it is derived now, from the same two sources ci_executes uses: the corpus (which class
# a test proves) and run-ci.sh's lane -> --test target map. Wiring a lane into the workflow
# now moves the disclosure as well as the number, with no edit here -- the property the old
# comment asserted and did not have.
def class_lanes(corpus_files) -> dict[str, list[str]]:
    """Which lanes carry each proof class. Derived; never hardcoded."""
    out: dict[str, set[str]] = {}
    for cf in corpus_files:
        lanes: set[str] = set()
        # NOT #[ignore]d -> `cargo test --workspace` (Layer C1) runs it every push.
        if any(not t.has_ignore for t in cf.tests):
            lanes.add("C1")
        # A dedicated lane that names this file as a --test target.
        for lane, targets in LANE_TARGETS.items():
            if cf.path.stem in targets:
                lanes.add(lane)
        # Layer E's --ignored catch-all, unless the fn name matches one of its --skips.
        if any(t.has_ignore and not any(s in t.name for s in E_SKIPS) for t in cf.tests):
            lanes.add("E")
        for cls in cf.classes:
            out.setdefault(cls, set()).update(lanes)
    return {cls: sorted(v) for cls, v in out.items()}


def opt_in_lanes() -> set[str]:
    """Lanes that run on NO default path -- not hosted CI, and not the local full run-ci.

    Layer M guards itself with `[[ "$ONLY_LAYER" != "M" && "${WZ_RUN_LAYER_M:-0}" -ne 1 ]]`,
    so `run-ci.sh` with no arguments -- which is exactly what the pre-push hook runs --
    SKIPs it. Calling that "local only" would be a lie: it is NOWHERE. The disclosure line
    used to say "only in the local full run-ci (pre-push)" for M, which was false, and the
    proofs whose ONLY witness lives there were counted in the headline `proven` with
    nothing naming them. Derived from the guard itself so it cannot drift.
    """
    return {
        lane
        for lane, body in lane_bodies().items()
        if re.search(r'ONLY_LAYER"? != "%s"' % re.escape(lane), body)
        and re.search(r"WZ_RUN_LAYER_%s" % re.escape(lane.upper()), body)
    }


def hosted_ci_layers() -> set[str]:
    """Which lanes hosted CI runs -- from the `run:` STEPS of the hosted workflows, not their prose.

    Regexing the whole file scrapes lane names out of comments (it was picking up a
    phantom lane `X` from a sentence about `--layer X`), and a comment like "Layer Z is
    deliberately NOT run here" would then invert the one honest disclosure this gate
    makes. Parse what executes, not what is written about.
    """
    lanes: set[str] = set()
    for rel in HOSTED_WORKFLOWS:
        wf = REPO_ROOT / rel
        if not wf.is_file():
            continue
        for line in wf.read_text().splitlines():
            s = line.strip()
            if not s.startswith("run:"):
                continue
            lanes.update(re.findall(r"--layer ([A-Za-z0-9]+)", s))
    return lanes


def run_ci_text() -> str:
    return (REPO_ROOT / "scripts" / "run-ci.sh").read_text()


def lane_bodies() -> dict[str, str]:
    """lane id -> the shell body of the function that lane registers.

    Derived from the `run_layer <ID> <fn>` registrations, so a lane renamed or added in
    run-ci.sh is picked up automatically. Hardcoding the mapping here would be the very
    prose-list-that-rots this axis exists to replace.
    """
    txt = run_ci_text()
    out: dict[str, str] = {}
    for lane, fn in re.findall(r"^run_layer (\S+) (\S+)", txt, re.M):
        m = re.search(r"^%s\(\) \{.*?^\}" % re.escape(fn), txt, re.S | re.M)
        if m:
            out[lane] = m.group(0)
    return out


def lane_test_targets() -> dict[str, set[str]]:
    """lane id -> the `--test <target>` names that lane runs explicitly."""
    return {
        lane: set(re.findall(r"--test ([A-Za-z0-9_]+)", body))
        for lane, body in lane_bodies().items()
    }


def layer_e_skips() -> list[str]:
    """The --skip substrings Layer E passes to libtest.

    Layer E is the CATCH-ALL ignored-test lane (no `--test` target of its own): it runs
    every #[ignore]d test in the crate EXCEPT the families that belong to dedicated lanes.
    So a test's fn name matching any of these means Layer E does not execute it, and only
    its dedicated lane can.
    """
    body = lane_bodies().get("E", "")
    return re.findall(r"--skip ([A-Za-z0-9_]+)", body)


def ci_executes(test, cf) -> bool:
    """Does hosted CI actually RUN this test?

    A proof that never runs is not a proof, so the roll-up reports the executed and the
    declared populations separately rather than fusing them. This is the predicate that
    separates them, and it is DERIVED end to end -- the hosted lane set comes from
    ci.yml's `run:` steps, and lane -> test-target comes from run-ci.sh -- so wiring a new
    lane into the workflow moves the number without anyone editing this file.

      - NOT #[ignore]d -> Layer C1 (`cargo test --workspace`) runs it. This is how the 26
        `codec` files (the linked-pico-C differentials) execute on every push.
      - #[ignore]d     -> a dedicated lane that names its `--test` target runs it, or
                          Layer E's catch-all does (unless its fn name matches a --skip).
    """
    if not test.has_ignore:
        return "C1" in HOSTED
    target = cf.path.stem
    # A hosted lane may NAME this target while its leg echo-skips on the runner; a leg
    # that never executes there is not a hosted witness (see HOST_GATED_CI_TARGETS).
    if target in HOST_GATED_CI_TARGETS:
        return False
    for lane, targets in LANE_TARGETS.items():
        if lane in HOSTED and target in targets:
            return True
    if "E" in HOSTED and not any(s in test.name for s in E_SKIPS):
        return True
    return False


HOSTED = hosted_ci_layers()
LANE_TARGETS = lane_test_targets()
E_SKIPS = layer_e_skips()


def assert_host_gated_ci_targets() -> list[str]:
    """Falsify the HOST_GATED_CI_TARGETS declarations; returns human-readable problems.

    (a) a declared target must still be NAMED by a hosted lane -- else it excludes
    nothing and is stale. (b) the leg that runs it must be WZ_Z_REQUIRE-EXEMPT in
    run-ci.sh: if the `local <oracle>=`-delimited leg chunk that names its `--test`
    also names WZ_Z_REQUIRE, the leg FAILs when required, i.e. it RUNS on the hosted
    job and the exclusion is wrong. Both are derived from the same sources ci_executes
    uses, so the declaration cannot rot silently into a lie the way a bare hardcode would.
    """
    problems: list[str] = []
    bodies = lane_bodies()
    for target in HOST_GATED_CI_TARGETS:
        hosting = [lane for lane in HOSTED if target in LANE_TARGETS.get(lane, set())]
        if not hosting:
            problems.append(
                "%s: declared host-gated but no hosted lane names it as a --test target "
                "(stale -- it excludes nothing; remove it)" % target)
            continue
        for lane in hosting:
            chunk = next(
                (c for c in re.split(r"\n\s+local ", bodies.get(lane, ""))
                 if re.search(r"--test %s\b" % re.escape(target), c)),
                "")
            if "WZ_Z_REQUIRE" in chunk or "_z_unavailable" in chunk:
                problems.append(
                    "%s: declared host-gated but its %s leg enforces the required-FAIL "
                    "(WZ_Z_REQUIRE / _z_unavailable), so it RUNS on the hosted job -- the "
                    "exclusion is wrong (remove it)"
                    % (target, lane))
    return problems

# Which binary a corpus test drives comes from the corpus module's CALL-GRAPH resolution
# (cf.binary), not from a grep in this file -- a grep here would re-introduce exactly the
# defect crossimpl_corpus.py exists to fix, and A4-5 would then check the wrong binary's
# closure (wz-integration-tests and wz-ap-demo are NOT nested: 17 denominator features
# are in the former and not the latter).


def impl_tag(reason: str | None) -> str | None:
    # R311y800 — delegated to `inventory_kinds`, the one definition. This spelling
    # and `audit-catalog-status.sh`'s were identical and both correct; the FOURTH
    # copy (Layer A5's `unbuilt` predicate) was a substring search and redded a
    # hosted run on a reason that merely discussed the tag. Measured no-op here:
    # the two forms agree on all 219 atoms.
    return inventory_kinds.reason_head_tag(reason)


def main() -> int:
    inv = json.load(open(os.environ["INV_FILE"]))
    entries = inv if isinstance(inv, list) else inv.get("entries", inv.get("inventory", []))

    status: dict[str, str] = {}
    reason: dict[str, str] = {}
    # R311y743 — the atom/preset/debt line comes from `inventory_kinds`, the
    # ONE definition all four consumers share, rather than a fourth inline copy.
    for e in entries:
        aid = inventory_kinds.entry_id(e)
        if not aid or not inventory_kinds.is_atom(aid):
            continue
        status[aid] = e.get("status")
        # session-matching's reason is JSON null, not "" -- a .split() on it throws.
        reason[aid] = e.get("reason") or ""

    built = {
        a for a in status
        if status[a] == "active" or impl_tag(reason[a]) in IMPL_TAGS_BUILT
    }
    denominator = built - set(FOREIGN_NON_OBSERVABLE)

    # Include any file that is in the corpus OR says anything about proof -- including a
    # file whose only `wz-proves` line is MALFORMED. Filtering on `declared` alone would
    # drop a typo'd claim out of the scan before the malformed-line invariant could report
    # it, so the one lint that catches "you meant to claim something" would be the one
    # lint a typo escapes.
    files = [
        cf for cf in corpus.scan_all()
        if cf.classes
        or cf.stray_claims
        or any(t.declared or t.bad_claim_lines for t in cf.tests)
    ]

    fail_name, fail_denominator, fail_foreign = [], [], []
    fail_undeclared, fail_containment, fail_excluded, fail_kind, fail_malformed = [], [], [], [], []
    # A4-8 (R311y571): the per-TEST half of A4-3. See its report block.
    fail_self_witness = []

    # (full/partial) x (all lanes / only the lanes hosted CI actually runs)
    proven_full: dict[str, set[str]] = {}   # atom -> {kinds}
    proven_partial: dict[str, set[str]] = {}
    ci_full: set[str] = set()
    ci_partial: set[str] = set()
    # A4-9 (R311y572) — the FOREIGN ADJUDICATOR CENSUS. See its report block for
    # what this is for; in short, `proven`/`partial` is one bit per atom, so the
    # first foreign witness for a NEW plane of an already-`partial` atom moves no
    # number at all and the work is invisible to this axis.
    adjudicators: dict[str, set[tuple[str, str]]] = {}   # atom -> {(file, test)}
    adjudicator_impls: dict[str, set[str]] = {}          # atom -> {foreign class}
    none_tests: list[tuple[str, str, str]] = []
    closures: dict[str, frozenset[str]] = {}
    n_ignored = 0

    for cf in files:
        rel = str(cf.path.relative_to(REPO_ROOT))
        # A file may drive several wz binaries; union their closures. A union is a
        # SUPERSET, so containment can never produce a false FAIL -- only a weaker true
        # one. (Picking one, as this used to, would have validated a tight subset
        # binary's claims against wz-ap-demo's 110-feature union.)
        pkg = "+".join(cf.binaries)
        if pkg not in closures:
            merged: set[str] = set()
            for b in cf.binaries:
                merged |= fc.binary_closure(b)
            closures[pkg] = frozenset(merged)
        closure = closures[pkg]

        for ln, txt in cf.stray_claims:
            fail_malformed.append((rel, ln, txt))

        for t in cf.tests:
            for ln, txt in t.bad_claim_lines:
                fail_malformed.append((rel, ln, txt))

            if not cf.classes:
                # A4-3: a wz<->wz test may not claim foreign proof.
                if t.claims or t.none_reason:
                    fail_foreign.append((rel, t.name))
                continue

            # A4-4: every corpus test declares something.
            if not t.declared:
                fail_undeclared.append((rel, t.name))
                continue

            if t.has_ignore:
                n_ignored += 1
            runs_in_ci = ci_executes(t, cf)

            if t.none_reason is not None and not t.claims:
                none_tests.append((rel, t.name, t.none_reason))
                continue

            for atom, kind, partial in t.claims:
                if atom not in status:
                    fail_name.append((rel, t.name, atom))
                    continue
                if atom in FOREIGN_NON_OBSERVABLE:
                    fail_excluded.append((rel, t.name, atom))
                    continue
                if atom not in denominator:
                    fail_denominator.append((rel, t.name, atom, status[atom]))
                    continue
                if not (KIND_CLASS[kind] & cf.classes):
                    fail_kind.append((rel, t.name, atom, kind, ",".join(sorted(cf.classes))))
                    continue
                # A4-8 — the same question one level finer. A4-3 and A4-7 above
                # ask what the FILE reaches; this asks what THIS TEST reaches.
                # A file that spawns a foreign implementation anywhere licensed
                # every test in it to claim foreign proof, so a self-witnessing
                # test sat inside a foreign-classed file and counted.
                if not (KIND_CLASS[kind] & t.classes):
                    fail_self_witness.append(
                        (rel, t.name, atom, kind,
                         ",".join(sorted(cf.classes)) or "-",
                         ",".join(sorted(t.classes)) or "-"))
                    continue
                # A4-5 containment applies ONLY to cfg-gated (active) atoms.
                #
                # A FOUNDATIONAL atom has ZERO cfg(feature=..) sites of its OWN by A3
                # invariant #2, so not enabling its cargo key elides no code that names it,
                # and containment has nothing to refute. Only an active atom's code can be
                # elided by not enabling its feature, and that is the case this arm exists
                # to refute.
                #
                # R311y312 — the reason stated here USED to be "its code is compiled
                # unconditionally, whether or not its `= []` cargo key happens to be
                # enabled". That is FALSE of every alias-shaped FOUNDATIONAL in the tree,
                # which is 18 of the 57 (8 locator-* forwards, attachment-encoding-aware,
                # keyexpr-canon, link-batching, link-fragment, liveliness-historical-samples,
                # scouting-gossip, scouting-multicast, and post-y307 the three pubsub-qos
                # aliases -- R311y314 corrected this list, which said "9 locator-*" for 8
                # and omitted four members; DERIVE it, do not trust the prose): their key
                # is NOT `= []` and their
                # vehicle's code IS elided when the vehicle feature is off. The exemption
                # is still correct, but for the narrower reason above -- the atom names no
                # cfg site, so containment over ITS name is vacuous either way. The
                # alias-shaped ones escape a real check only because FOREIGN_NON_OBSERVABLE
                # short-circuits them first, which is why an alias belongs in that set.
                if status[atom] == "active" and atom not in closure:
                    fail_containment.append((rel, t.name, atom, pkg))
                    continue
                bucket = proven_partial if partial else proven_full
                bucket.setdefault(atom, set()).add(kind)
                if runs_in_ci:
                    (ci_partial if partial else ci_full).add(atom)
                # A4-9 — every claim that survives the checks above IS a foreign
                # adjudication: every KIND is a cross-impl kind, and A4-8 has just
                # established that THIS TEST's own call graph reaches the foreign
                # class the kind requires. So the census is exactly the accepted
                # claims, counted per atom rather than collapsed to a bit.
                adjudicators.setdefault(atom, set()).add((rel, t.name))
                adjudicator_impls.setdefault(atom, set()).update(KIND_CLASS[kind] & t.classes)

    # An atom proven fully by ANY test outranks a partial claim elsewhere.
    full = set(proven_full)
    partial = set(proven_partial) - full
    unproven = sorted(denominator - full - partial)
    ci_full_only = ci_full
    ci_partial_only = ci_partial - ci_full
    ci_unproven = denominator - ci_full_only - ci_partial_only
    # The dishonest case the split exists to expose: an atom whose ONLY witness hosted CI
    # runs is a `partial`, promoted to `proven` by a `full` claim on a test CI never runs.
    promoted_by_unrun = sorted(full & ci_partial_only)
    # The STRICTLY WORSE population, which used to have no line at all and was visible
    # only as an unexplained delta between the two headline counts: an atom sitting in
    # `proven` with NO hosted-CI witness of any kind. Some of these are proven only by a
    # lane that runs on no default path whatsoever (see opt_in_lanes) -- not hosted, not
    # even the pre-push full run. A headline number resting on those is the exact false
    # authority this axis exists to end, so it gets named.
    proven_without_ci_witness = sorted(full - ci_full_only - ci_partial_only)

    # ── A4-9 — the foreign-adjudicator census ────────────────────────────────
    #
    # `proven` / `partial` / `unproven` is ONE BIT per atom, and R311y569 and
    # R311y571 both recorded the consequence: giving an already-`partial` atom
    # its first foreign witness for a NEW plane moves no counter, so the axis
    # reports the work as having changed nothing. R311y571 closed the half that
    # can REFUSE a bad claim (A4-8); this is the half that can COUNT a good one.
    #
    # Two numbers, because they answer different questions:
    #   * tests  — how many distinct corpus tests foreign-adjudicate this atom.
    #              A new plane's first witness moves this one.
    #   * impls  — how many distinct foreign IMPLEMENTATIONS answered. Five tests
    #              all driving the same spawned pico CLI are five opinions from
    #              ONE implementation, and that distinction is what stops the
    #              first number from being gamed by splitting a test in two.
    witness_links = sum(len(v) for v in adjudicators.values())
    single_witness = sorted(a for a, v in adjudicators.items() if len(v) == 1)
    single_impl = sorted(a for a, v in adjudicator_impls.items() if len(v) == 1)

    fail_host_gated = assert_host_gated_ci_targets()

    ok = not (fail_self_witness or fail_name or fail_denominator or fail_foreign or fail_undeclared
              or fail_containment or fail_excluded or fail_kind or fail_malformed
              or fail_host_gated)

    corpus_files = [cf for cf in files if cf.classes]
    n_tests = sum(len(cf.tests) for cf in corpus_files)
    by_class: dict[str, int] = {}
    for cf in corpus_files:
        by_class[",".join(sorted(cf.classes))] = by_class.get(",".join(sorted(cf.classes)), 0) + 1

    print("=== cross-impl proof audit ===")
    print("  corpus: %d files / %d tests  [%s]" % (
        len(corpus_files), n_tests,
        " ".join("%s=%d" % (k, v) for k, v in sorted(by_class.items()))))
    print("  denominator = built(%d) - foreign-NON-observable(%d) = %d"
          % (len(built), len(FOREIGN_NON_OBSERVABLE), len(denominator)))
    print("  CROSS-IMPL PROOF [all lanes, incl. local-only]: proven=%d partial=%d unproven=%d"
          % (len(full), len(partial), len(unproven)))
    print("  CROSS-IMPL PROOF [executed by hosted CI]:       proven=%d partial=%d unproven=%d"
          % (len(ci_full_only), len(ci_partial_only), len(ci_unproven)))
    print("    (%d of the %d corpus tests are #[ignore]d. A proof that never runs is not a"
          % (n_ignored, n_tests))
    print("     proof, so the two populations are reported separately rather than fused into")
    print("     one number -- a fused number would carry MORE false authority than the hand")
    print("     estimate this axis replaces. Counts, never a percentage: R311jl already ruled")
    print("     that a single number against an unnamed denominator is the error here, and")
    print("     these are NOT comparable to the legacy ~75% zenoh-pico-parity figure.)")
    if proven_without_ci_witness:
        print("  PROVEN WITH NO HOSTED-CI WITNESS AT ALL (%d): %s"
              % (len(proven_without_ci_witness), ", ".join(proven_without_ci_witness)))
        print("     (these sit in the headline `proven` on tests hosted CI does not run.")
        print("      Check whether their lane runs on ANY default path -- an opt-in lane")
        print("      like M is skipped by the pre-push full run too, i.e. it runs NOWHERE.)")
    if promoted_by_unrun:
        print("  PROMOTED BY A TEST HOSTED CI NEVER RUNS (%d): %s"
              % (len(promoted_by_unrun), ", ".join(promoted_by_unrun)))
        print("     (hosted CI's only witness for each of these is a `partial`; the `full`")
        print("      claim comes from a lane it does not run.)")
    print("  UNPROVEN (%d, actionable): %s" % (len(unproven), ", ".join(unproven) if unproven else "(none)"))
    print("  witnesses-no-atom (declared `none`): %d" % len(none_tests))
    print("  FOREIGN ADJUDICATORS [A4-9]: links=%d over %d atom(s); "
          "1-test-only=%d  1-impl-only=%d"
          % (witness_links, len(adjudicators), len(single_witness), len(single_impl)))
    print("     (`links` is the sum over atoms of DISTINCT foreign-adjudicating tests.")
    print("      proven/partial is one bit per atom, so a first foreign witness for a new")
    print("      plane of an already-`partial` atom moves nothing there; it moves this.")
    print("      `1-impl-only` is the sharper list: those atoms have several opinions but")
    print("      all from ONE foreign implementation.)")
    if single_witness:
        print("  SINGLE-ADJUDICATOR atoms (%d): %s"
              % (len(single_witness), ", ".join(single_witness)))
        print("     (exactly one test speaks for each. Not a failure -- an inventory of")
        print("      where a second, differently-shaped witness would buy the most.)")
    if HOST_GATED_CI_TARGETS:
        print("  HOST-GATED hosted-CI targets (named by a lane but echo-skip on the "
              "runner, so NOT counted as hosted-executed): %s"
              % ", ".join(sorted(HOST_GATED_CI_TARGETS)))

    hosted = hosted_ci_layers()
    opt_in = opt_in_lanes()
    lanes_by_class = class_lanes(corpus_files)
    for cls in sorted(lanes_by_class):
        lanes = lanes_by_class[cls]
        run_here = [x for x in lanes if x in hosted]
        local_only = [x for x in lanes if x not in hosted and x not in opt_in]
        nowhere = [x for x in lanes if x not in hosted and x in opt_in]
        note = "hosted CI runs %s" % "/".join(run_here) if run_here else "NOT RUN in hosted CI"
        if local_only:
            note += "; %s only in the local full run-ci (pre-push)" % "/".join(local_only)
        if nowhere:
            # An opt-in lane is skipped by `run-ci.sh` with no arguments, which is what the
            # pre-push hook runs. Calling it "local only" would be a lie: it runs NOWHERE.
            note += "; %s runs on NO default path (opt-in; not even the pre-push full run)" \
                % "/".join(nowhere)
        print("  EXECUTION [%s]: %s" % (cls, note))

    if fail_malformed:
        ok = False
        print("FAIL: malformed or unattached wz-proves line: %d" % len(fail_malformed))
        for rel, ln, txt in fail_malformed:
            print("    - %s:%d  %s" % (rel, ln, txt))
        print("    (grammar: `// wz-proves: <atom> <kind> [partial]` or `// wz-proves: none -- <reason>`,")
        print("     immediately above the #[test] / #[tokio::test] attribute; kind in %s)"
              % "/".join(sorted(corpus.KINDS)))

    if witness_links != FOREIGN_ADJUDICATOR_LINKS:
        ok = False
        direction = "ROSE" if witness_links > FOREIGN_ADJUDICATOR_LINKS else "FELL"
        print("FAIL [A4-9] the foreign-adjudicator link count %s: measured %d, "
              "declared %d" % (direction, witness_links, FOREIGN_ADJUDICATOR_LINKS))
        if witness_links > FOREIGN_ADJUDICATOR_LINKS:
            print("    A round added foreign adjudication. Say so: set")
            print("    FOREIGN_ADJUDICATOR_LINKS = %d in scripts/lib/crossimpl_audit.py"
                  % witness_links)
            print("    in the SAME commit, so the diff carries the claim. This is the")
            print("    counter R311y569 asked for -- closing a plane is supposed to move it.")
        else:
            print("    A foreign witness was DELETED, or stopped being accepted by an")
            print("    invariant above. proven/partial cannot see this: an atom keeps its")
            print("    bit when one of its several witnesses goes away. Find which atom")
            print("    lost a test before touching the constant.")

    if fail_name:
        ok = False
        print("FAIL [A4-1] claimed atom is not in the inventory: %d" % len(fail_name))
        for rel, fn, atom in fail_name:
            print("    - %s::%s claims `%s` (renamed? typo? -> the proof silently vanished)" % (rel, fn, atom))

    if fail_denominator:
        ok = False
        print("FAIL [A4-2] claimed atom is not BUILT: %d" % len(fail_denominator))
        for rel, fn, atom, st in fail_denominator:
            print("    - %s::%s claims `%s` (status=%s). A claim of foreign proof for code "
                  "that is not built makes the numerator exceed the denominator." % (rel, fn, atom, st))

    if fail_foreign:
        ok = False
        print("FAIL [A4-3] wz<->wz test claims FOREIGN proof: %d" % len(fail_foreign))
        for rel, fn in fail_foreign:
            print("    - %s::%s (this file spawns/links no foreign implementation)" % (rel, fn))

    if fail_undeclared:
        ok = False
        print("FAIL [A4-4] corpus test declares nothing: %d" % len(fail_undeclared))
        print("    (an interop test that declares nothing contributes nothing, and the")
        print("     proof number silently under-reports. Say what it proves, or say")
        print("     `// wz-proves: none -- <why it witnesses no atom>`.)")
        for rel, fn in fail_undeclared:
            print("    - %s::%s" % (rel, fn))

    if fail_containment:
        ok = False
        print("FAIL [A4-5] claimed atom is NOT COMPILED into the binary under test: %d"
              % len(fail_containment))
        for rel, fn, atom, pkg in fail_containment:
            print("    - %s::%s claims `%s`, but it is not in %s's enabled-feature closure."
                  % (rel, fn, atom, pkg))
            print("      cfg-gated code that is not compiled cannot have been witnessed.")

    if fail_excluded:
        ok = False
        print("FAIL [A4-6] claimed atom is declared foreign-NON-observable: %d" % len(fail_excluded))
        for rel, fn, atom in fail_excluded:
            print("    - %s::%s claims `%s`" % (rel, fn, atom))
            print("      excluded because: %s" % FOREIGN_NON_OBSERVABLE[atom])
            print("      If this witness is REAL, the exclusion is WRONG -- remove it from")
            print("      FOREIGN_NON_OBSERVABLE (the denominator grows). That is the point of")
            print("      this invariant: the exclusion set is falsifiable by evidence.")

    if fail_kind:
        ok = False
        print("FAIL [A4-7] proof kind does not match the file's foreign class: %d" % len(fail_kind))
        for rel, fn, atom, kind, classes in fail_kind:
            print("    - %s::%s claims `%s %s` but the file's foreign classes are [%s]"
                  % (rel, fn, atom, kind, classes))

    if fail_self_witness:
        ok = False
        print("FAIL [A4-8] a SELF-witnessing test claims foreign proof: %d"
              % len(fail_self_witness))
        print("    A4-3 and A4-7 ask what the FILE reaches. A file that spawns or")
        print("    links a foreign implementation ANYWHERE licensed every test in it")
        print("    to claim foreign proof, so a test that only ever drives wz could")
        print("    sit inside one and count. R311y569 and R311y570 both recorded")
        print("    that this axis cannot tell a self-witness from a foreign one;")
        print("    this is that distinction.")
        print("    The call graph is resolved through file-local fns, `common::*`")
        print("    helpers, `use zenoh_pico_sys::*` imports, and a re-exec whose")
        print("    target is named in a STRING literal. If a real foreign route is")
        print("    missed here it is one of those four shapes -- extend the resolver")
        print("    in crossimpl_corpus.py rather than weakening the claim.")
        for rel, fn, atom, kind, fclasses, tclasses in fail_self_witness:
            print("    - %s::%s claims `%s %s`; file reaches [%s] but this test "
                  "reaches [%s]" % (rel, fn, atom, kind, fclasses, tclasses))

    if fail_host_gated:
        ok = False
        print("FAIL [A4-8] HOST_GATED_CI_TARGETS declaration is stale/wrong: %d"
              % len(fail_host_gated))
        for p in fail_host_gated:
            print("    - %s" % p)

    if ok:
        print("cross-impl proof audit OK")
        return 0
    return 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
