#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R2153 (no register item) — RUN the tests a non-default feature is the only way
# to reach. `nondefault-features-gate.sh` beside this one COMPILES them; nothing
# ran them before a push.
#
# The citation reads `no register item` for the reason `debt_plane_census.py`
# gives for its own: the item this closes -- unregistered open-debt item 542 --
# lives in the agent-memory register, which has no store id for
# `gate_provenance_lint.py` to resolve. The item is named in prose below.
#
# ## The defect, measured before this existed
#
# R2150 and R2151 each built an instrument in two halves, deliberately sharing no
# predicate: a PYTHON half that reads the tree (`unhonoured_kind_evidence_gate.py`,
# pre-push gate 2g) and a RUST half that owns the list shape
# (`#[test]`s in `wz-runtime-tokio`'s `zenoh_config`). Only the python half had a
# local gate.
#
#   * `zenoh_config` is `#[cfg(feature = "zenoh-config")]`, and that feature
#     is NOT in the crate's `default` set;
#   * pre-push gate 3 is `cargo test -p <pkg>` at default features, so it does
#     not compile the module at all;
#   * pre-push gate 7 is `cargo check -p <pkg> --all-features`, so it compiles
#     the tests and never runs them -- which is this item's whole point;
#   * the only place they ran was hosted Layer C1bn.
#
# MEASURED: seven `#[test]` fns in that module assert on the same constants the
# python gate parses, and all four of the Rust-half red-first probes R2150 and
# R2151 ran died at exit 101 while passing pre-push. The asymmetry was reported
# to the owner as two options -- close it, or leave it to hosted CI -- and the
# owner's answer on 2026-08-27 was to close it: run that half before the push,
# with the measured cost accepted.
#
# ## Why a shared script and not a line in the hook
#
# The lane and the hook must not be able to disagree about WHAT to run. Layer
# C1bn used to carry the command inline; it called this file, and since R3464 the
# call is Layer C1bnl's, so there is one spelling of the leg and one guard on its
# result. Adding a leg is one row in LEGS below and both callers get it.
#
# ## What it refuses
#
#   * an empty LEGS table -- a gate whose population is zero reports green about
#     nothing;
#   * a malformed row;
#   * a leg whose feature field says `--all-features`. That spelling is refused
#     BY NAME, and the reason is the whole shape of this file -- see below;
#   * a leg that ran NO test. `cargo test` prints `ok` for a filter that selects
#     nothing, so "the leg passed" and "the leg ran" are different facts and only
#     the second one is worth anything;
#   * (`--census`) a test that only a feature build reaches and that no leg runs
#     and no SKIPS row excuses.
#
# ## Why the feature set is NAMED and `--all-features` is refused
#
# R2156 (open-debt item 543). The obvious way to widen this table is one row per
# crate reading `--all-features`, and it is wrong twice over:
#
#  1. It makes `--census` VACUOUS. The census defines the population as the tests
#     `--all-features` lists minus the ones default features list. A leg built
#     with `--all-features` therefore covers that set BY CONSTRUCTION -- the
#     remainder is zero for every tree, forever, and the check can never fire
#     again. That is this project's "a population of zero reports green" trap
#     with the population supplied by the check's own definition.
#  2. It silently absorbs the NEXT feature. Item 543's point is that nobody had
#     judged whether a feature-gated test is safe and quick to run locally;
#     `--all-features` makes that judgement never happen again, because tomorrow's
#     feature joins the leg without anyone deciding.
#
# A NAMED list is the pin. When a feature is added, its tests enter the census
# population and NOT the leg, the remainder goes positive, and someone has to
# decide: widen the leg, or write a SKIPS row saying why not. The list is spelled
# one feature per source line so that decision shows up as a one-line diff.
#
# MEASURED, and the reason this is not theory: `wz-ap-demo` at `--all-features`
# is RED, and correctly so. Its
# `stock_config_tests::a_key_that_is_read_while_reaching_nothing_is_not_reported_as_applied`
# is a ZERO-POPULATION guard over the keys a build drops; turn every feature on
# and no key is dropped, so the guard has no subject and fails on purpose. A
# crate-level `--all-features` leg could not have run that crate at all.
#
# ## What it does NOT cover, by name
#
# The census prints the split every run, so the honest answer is a command, not a
# sentence here. What is structurally out of reach:
#
#   * FEATURE COMBINATIONS. Each leg is ONE build. A defect that needs feature A
#     on and B off is invisible -- open-debt item 374, still without an
#     instrument;
#   * the `wz` facade crate, which `nondefault-features-gate.sh` excludes from
#     all-features entirely (a vendored `compile_error!`); `--list-members`
#     reports it as `excluded` and the census prints it as SKIPPED rather than
#     counting it silently;
#   * every test named in SKIPS, each of which carries its measured reason.
#
# Usage:
#   bash scripts/lib/nondefault-tests-gate.sh            # every leg
#   bash scripts/lib/nondefault-tests-gate.sh --list     # name them, run nothing
#   bash scripts/lib/nondefault-tests-gate.sh --plan     # the build keys and the legs,
#                                                        # run nothing
#   bash scripts/lib/nondefault-tests-gate.sh --census   # what is claimed by
#                                                        # nothing (a LANE, not
#                                                        # the hook: it builds
#                                                        # every crate twice)

set -uo pipefail

# `--census` decides set membership with `sort`/`comm`, and those two agree only
# when they collate the same way. This tree's shells are not all in the same
# locale, and a `comm` reading a differently-collated `sort` silently reports
# bogus differences -- which here would read as "a test nothing claims". Pinning
# the collation is what makes the population a fact rather than a locale.
export LC_ALL=C

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
# Products (cargo's target directory) are under the artifact root, scripts/lib/artifact-root.sh.
# shellcheck source=scripts/lib/artifact-root.sh
source "$here/artifact-root.sh"
wz_artifact_root_init "$repo" || exit 2
# shellcheck source=scripts/lib/build-evidence.sh
source "$here/build-evidence.sh"

# package|scope|features|test-name-filter|handed-off-tests
#
# The last two fields may be omitted; a row ending in `|` simply has neither.
#
# `handed-off-tests` is a comma-separated list of test paths THIS leg must not
# run because ANOTHER leg runs them properly. It is not an excuse and is not the
# same thing as SKIPS below: `--census` refuses a handoff whose test no other leg
# runs, so it can only ever move a test between legs, never out of the gate.
#
# `scope` is `hook` or `lane`, and it is the per-leg answer to the SECOND half of
# item 543's criterion. The item asks of every candidate leg whether it is "safe
# AND QUICK to run on a developer's machine"; `hook` says yes to both, `lane`
# says the leg is safe but too slow to sit in front of every push. A `lane` leg
# still RUNS -- Layer C1bnl takes the whole table -- and `--census` counts it as
# claimed either way, so the split changes WHERE a leg runs and never whether it
# is covered. Every `lane` row carries its measured seconds.
#
# This is what keeps the standing pre-push policy honest instead of quietly
# reversing it: the hook stays fast, the full surface still runs, and the gate
# PRINTS what it deferred rather than letting a silent omission read as coverage.
#
# `features` is a comma-separated list of NON-DEFAULT feature names, never
# `--all-features` (refused by name below, for the reasons in the header). It may
# be written one feature per line with `\` continuations; whitespace is stripped,
# so the list stays diffable a line at a time. The token `-default` in it builds the
# package without its default features (`leg_feature_args`): a test that only a build
# with no allocator compiles is reached that way, and nothing else is. A token
# `@env:NAME=VALUE` is no feature: the leg's cargo runs with NAME set to VALUE in its
# environment (`LEG_ENV`), the one way a leg reaches a build form that the build's
# environment decides and no feature does, as a policy's domain (`WZ_POLICY_*_ALLOWS_*`)
# is. NAME is a `WZ_` word; the census lists such a leg in the same environment.
#
# `test-name-filter` may be EMPTY, which means the whole crate at that feature
# set. An empty filter cannot hide a defect -- it runs MORE, not less -- and the
# ran-count guard below still refuses a leg that ended up running nothing.
LEGS=(
    # ── the two config-surface legs R2153 and the round before it added ──
    #
    # `zenoh_config::` is the module the two instruments live in; the filter is
    # the module path so a test ADDED there is covered without touching this row.
    "wz-open-plan|hook|zenoh-config|zenoh_config::"
    # The document's `zext/key-ids`, read with the member's policies and written back by the export
    # (`zenoh_config::wz_member_tests`, its key-id tests built with `shared-key-ids`); the twin a
    # build without the capability runs is on the row above.
    "wz-open-plan|hook|zenoh-config,shared-key-ids|zenoh_config::wz_member_tests::"
    # The reader's tests that need the tokio runtime (the link schemes a build binds, the typed
    # configuration's mapping onto the document, the key loader) stay beside that runtime.
    "wz-runtime-tokio|hook|zenoh-config|zenoh_config_runtime_tests::"
    # The configuration reader's crate at every feature it has: the reader's tests that a capability
    # gates (the access-control compile, the interceptor and QoS sections, the link keys, the
    # session defaults, the gossip and scouting plans, the usrpwd dictionary file) are built by
    # those features alone, and no other crate's leg runs a dependency's tests. `open-plan` gates
    # modules with no test of their own (the plan an open runs, the facilities it asks for); it is
    # named so the leg is the crate at every feature, its test build compiling those modules too.
    "wz-open-plan|lane|\
        zenoh-config,\
        access-acl,\
        access-downsampling,\
        access-extauth-pubkey,\
        access-extauth-usrpwd,\
        access-qos-overwrite,\
        access-quota,\
        adminspace-config-hotreload,\
        adminspace-core,\
        keyexpr-includes,\
        open-plan,\
        plugin-dynamic-loading,\
        routing-router-hat,\
        runtime-zero-copy,\
        session-defaults,\
        shared-key-ids,\
        transport-link-tcp,\
        transport-link-quic,\
        transport-link-tls,\
        transport-link-unixpipe,\
        transport-multilink,\
        transport-qos,\
        transport-stats,\
        transport-unicast|"
    # ── the empty endpoint and locator ──
    #
    # Two tests of `zenoh-protocol` (`core::endpoint::empty_endpoint_address` and
    # `empty_locator_address`) are behind its `internal` feature, which the family keeps as
    # upstream does: off by default, and no leg built it, so the census (Layer C1cn) found them
    # claimed by nothing. The filter is their shared prefix.
    "zenoh-protocol|hook|internal|core::endpoint::empty_"
    # ── the Rust doors of four default-off policy switches and of the open's policies ──
    #
    # `link-restriction`, `targeted-query`, `admission-retry` and `atomic-publish` of the
    # `zenoh` crate are wz's own additions, so no upstream arm grades them
    # (`WZ_EXTENSION` in `feature_public_surface_census.py` holds each to this table), and so
    # is `open-policies`, the door of the open's own layer of policies. Their tests sit in the
    # crate's session and config test modules and run in a build that turns the features on;
    # the default build compiles them to nothing. The filter is empty, which runs the whole
    # crate at this feature set and so cannot hide a test added later.
    "zenoh|hook|link-restriction,targeted-query,admission-retry,atomic-publish,open-policies|"
    # ── R2678 — session-close-ingress ──
    #
    # This row is REQUIRED for the atom's grade to mean anything, and the
    # reason is worth stating because it is easy to ship without it: both
    # features are non-default, so the changed-crate gate (default features)
    # compiles the witness file to NOTHING, and no hosted lane turned either
    # one on. Without this row the tests exist, pass when run by hand, and are
    # executed by no lane at all -- a green backed by a population of zero.
    #
    # `switchboard` rides along because the ingress IS a switchboard target:
    # the registry that matches the keyexpr is `alloc` + `switchboard` gated,
    # so the seam cannot be exercised end to end without it.
    #
    # ⛔ THE FILTER SELECTS THE TEST TARGET, NOT A NAME PREFIX (R2714b), and the
    # difference is a coverage gap this row actually had. It used to read
    # `session_close_ingress`, a NAME substring, under a comment claiming "every
    # test in the file carries it as a prefix on purpose -- a test ADDED there is
    # covered without touching this row". That property is a CONVENTION, and
    # nothing enforced it: R2714 added
    # `a_documented_row_is_still_refused_by_the_authority` to that file and the
    # leg went on reporting `-> 8 test(s)` while the file held 9. The test ran
    # nowhere, which is the population-of-zero green this whole table exists to
    # prevent, and it was caught only by reading the number the gate prints.
    #
    # `--test=<name>` names the integration-test TARGET, so every test in
    # `tests/session_close_ingress.rs` is covered BY CONSTRUCTION -- the same
    # structural property the `zenoh_config::` / `multicast_glue` rows have for
    # free, because a module path is structural where a name prefix is a habit.
    # Test names in that file are now free to read however they read best.
    #
    # `transport-link-tls` in every row of this feature: the verbs compile only
    # beside a secure channel (decision D2 of docs/session-lifecycle-intent.md),
    # and wz-session-core refuses the build without one.
    "wz-runtime-tokio|hook|session-close-ingress,switchboard,transport-link-tls|--test=session_close_ingress"
    # The storage manager driven through its public path over a loopback TCP link
    # (`tests/storage_manager_hosts_a_storage_e2e.rs`, its other gates default features):
    # the one executing test outside
    # the module that names `storage_manager_service`, which is what the catalog's A3
    # reads as the `storage-mgr-multi-storage-host` atom's witness since the manager's
    # kernel left the core. The target covers the file by construction.
    "wz-runtime-tokio|hook|storage-mgr-multi-storage-host|--test=storage_manager_hosts_a_storage_e2e"
    # R2721 — the AP binding for the same grammar's `open` verb. A SECOND row
    # rather than a widening of the one above, because the two do not share a
    # build: `--test=` names an integration target and these are LIB unit tests,
    # so no filter on that row can reach them however it is spelled. The census
    # is what said so -- it reported all four as `unclaimed` the moment they
    # landed, which is the whole reason gate 2h2 runs it before a push.
    #
    # The feature list is the module's OWN `cfg(all(..))`, copied whole: the
    # module is a join of four existing parts and compiles to nothing without
    # any one of them, so a leg naming fewer would build a file that is not
    # there and report a population of zero as green.
    "wz-runtime-tokio|hook|session-close-ingress,routing-peer,routing-accept,\
router-connect-reconcile,transport-link-tcp,transport-link-tls,transport-unicast|session_lifecycle_open::"
    # Decision D5 (Round 3557) — the node an `open` names, held by its connection
    # machine: the reconcile's hand-back of a node (named by its full path, the
    # census's rule for one test in a large module), and the two-loop witness. The
    # same feature list as the row above, which is what the opener's `cfg(all(..))`
    # names. The planner's own unit tests (`loop_peers`, since the configured
    # endpoints joined it) are gated as the connect reconcile is, and the row lists
    # that module's `cfg(all(..))` whole, with `session-close-ingress` beside it:
    # a `close` withdrawing a peer (decision D6, Round 3579) is that seam's, and so
    # are the planner's tests of it. `transport-link-tls` rides along for the rule
    # stated above the first row of this feature; Round 3579 left it out and the row
    # built nothing (wz-session-core's D2 refusal), so the census found the two
    # withdraw tests claimed by no leg.
    "wz-runtime-tokio|hook|routing-accept,router-connect-reconcile,session-close-ingress,\
transport-link-tls|loop_peers::"
    "wz-runtime-tokio|hook|session-close-ingress,routing-peer,routing-accept,\
router-connect-reconcile,transport-link-tcp,transport-link-tls,transport-unicast|\
accept_loop::tests::an_added_node_is_handed_to_the_planner_and_added_locators_name_no_node"
    "wz-runtime-tokio|hook|session-close-ingress,routing-peer,routing-accept,\
router-connect-reconcile,transport-link-tcp,transport-link-tls,transport-unicast|--test=node_peer_open_e2e"
    # Decision D10 over a real secure channel: two loops over mutual TLS, the waiting node's
    # lifecycle queries asked in process, the hold, the reset and the close of a peer held by the
    # session it opens, and the control of a peer whose key does not name its claim. The feature
    # list is the file's own `cfg(all(..))`.
    "wz-runtime-tokio|hook|router-connect-reconcile,session-close-ingress,transport-link-tls|\
--test=passive_hold_over_mtls_e2e"
    # The close verb as a QUERY: the runtime half of it, in two rows for the reason
    # the row above gives (an integration TARGET and lib unit tests share no
    # build filter). The census reported five of them `unclaimed` on the hosted
    # run of the push that added them, because the local pre-push does not run it
    # and no row named `session-close-ingress` together with the router and
    # linkstate forwarders these tests exercise.
    #
    # The feature list is what the tests and their modules are gated on, copied
    # whole: the forwarders are `routing-peer` and `routing-router-hat`
    # (`lib.rs`), and a leg naming fewer builds a file that is not there and
    # reports a population of zero as green. `--test=session_close_query` covers
    # every test of that target by construction. The unit test in the router
    # forwarder (the linkstate forwarder it once sat beside is retired) is named
    # by its full module path: the gate admits a bare test name as neither (a
    # name prefix covers whatever the next test is called, R2714b), and a leg on
    # the whole forwarder module would run its hundreds of tests in front of
    # every push. A lifecycle test added to the module is then reported
    # `unclaimed` by the census, which is the reminder to add its path here.
    "wz-runtime-tokio|hook|session-close-ingress,routing-peer,routing-router-hat,transport-link-tls|--test=session_close_query"
    "wz-router-core|hook|router|router_forward::tests::a_lifecycle_close_orders_every_link_to_the_peer_and_no_other"
    # The heap node's grants, read from its declaration when it starts (`node_declaration::`), and
    # the verifier of the sealed commands it is sent (`lifecycle_seal::`): both modules are
    # `session-close-ingress`'s, and `transport-link-tls` rides along for the rule stated above the
    # first row of this feature. One build for the two rows.
    "wz-runtime-tokio|hook|session-close-ingress,transport-link-tls|lifecycle_seal::"
    "wz-runtime-tokio|hook|session-close-ingress,transport-link-tls|node_declaration::"
    # R2743 — the storage MANAGER's lib unit tests, and this row exists for a
    # reason none of the rows above had: the census DID NOT ASK FOR IT.
    #
    # `storage_manager_service` is `#[cfg(feature = "storage-mgr-multi-storage-host")]`
    # and that feature is not in the crate's default set, so pre-push gate 3
    # compiles the module to nothing and gate 7 compiles it without running it --
    # the familiar shape. What is DIFFERENT is that the wide
    # `wz-runtime-tokio` row further down already names that feature, so
    # `--census` reports these tests as `run by a leg` and is content. That row
    # is `lane`, i.e. hosted-only, and the census does not read the scope field
    # at all: it answers "does SOME leg run this", never "does a leg THIS MACHINE
    # runs run this". So a test can be claimed by the census and still be
    # unreachable by every gate a push passes through, which is exactly where the
    # two tests below sat when they were written.
    #
    # They are the ones that pin the Layer E12 repair -- a storage stays HOSTED
    # when its declaration cannot reach the wire, and a storage the CONFIG
    # forbids is still refused -- so leaving them to a hosted lane would leave
    # the repair regressible by any push. MEASURED before adding, on this
    # machine because that is where the hook runs it: 9 tests, 13s cold and
    # under 1s warm.
    #
    # The filter is a MODULE PATH, so a test added to that module is covered by
    # construction (the `zenoh_config::` property, not the name-prefix habit
    # R2714b had to repair). `session-reconnect` is named although it is
    # currently a default feature: the first test is `cfg`-gated on it, and a
    # leg that relies on the default set to reach its own subject loses that
    # subject silently the day the default set moves.
    "wz-runtime-tokio|hook|storage-mgr-multi-storage-host,session-reconnect|storage_manager_service::"
    # The `declarations-synced-event` tests of the tokio session (`session/tests.rs`). The hosted and
    # the pc2 census both refused the tree with "wz-runtime-tokio has 1898 test(s) only a feature build
    # reaches; legs run 1893 and SKIPS excuses 2, leaving 3 claimed by NOTHING": each test is under a
    # `cfg(all(..))` that no row spelled, so no leg compiled them. The feature list is that
    # `cfg(all(..))` whole (the longest of the three, `liveliness-token` and `declare-queryable`
    # included, plus `remote-declaration-watch` for the third); a shorter list would compile fewer of
    # them and report the rest as a population of zero. The filters are the three full names because
    # the module has no narrower path: `session::tests::` would run every unit test of the session.
    "wz-runtime-tokio|hook|declarations-synced-event,remote-declaration-watch,session-reconnect,\
codec-declare,declare-interest,declare-subscriber,declare-queryable,liveliness-token|\
session::tests::each_listener_is_told_once_when_the_peers_initial_declarations_are_final"
    "wz-runtime-tokio|hook|declarations-synced-event,remote-declaration-watch,session-reconnect,\
codec-declare,declare-interest,declare-subscriber,declare-queryable,liveliness-token|\
session::tests::a_listener_declared_after_the_peer_finished_reads_the_fact_and_is_not_told"
    "wz-runtime-tokio|hook|declarations-synced-event,remote-declaration-watch,session-reconnect,\
codec-declare,declare-interest,declare-subscriber,declare-queryable,liveliness-token|\
session::tests::a_declaration_event_names_the_peer_that_was_connected_when_it_arrived"
    # The demo's half of the same surface. Its
    # `a_key_that_is_read_while_reaching_nothing_is_not_reported_as_applied` is a
    # ZERO-POPULATION guard over the keys this build drops, which is exactly why
    # this leg names ONE feature: widen it and the guard loses its subject.
    # MEASURED: 35 tests, 4s.
    "wz-ap-demo|hook|zenoh-config|args::stock_config_tests::"
    # ── R2156 (item 543): the nine crates whose whole non-default surface
    #    was MEASURED safe to run locally ────────────────────────────────
    #
    # Each row names every non-default feature the crate has, so the census
    # population and the leg's build move together only when someone edits this
    # table. `cargo test -p <c> --all-features` was run for each before it was
    # written here -- that is the per-leg safety verdict item 543 asks for, and
    # these nine came back green:
    #
    #   capi-pico 100 tests 30s | capture 637 | coop 20 | core 7 | lwip 8
    #   mcu-session-acceptor 4  | packet-socket 9 (+2 ignored: the AF_PACKET
    #   arms degrade without privilege by design) | rest 16 | session-core 1645
    #
    # They are spelled out rather than `--all-features` for the reason in the
    # header: a named list is what makes the census a ratchet instead of a
    # tautology.
    #
    # `transport-link-serial` and `transport-link-ws` each add one test target
    # (`serial_link_roundtrip`, `ws_link_roundtrip`): a sample across a loopback
    # ws listener, and across two pty pairs this process pumps into each other.
    # Neither leaves the host, which is what `hook` asks of a leg.
    #
    # `admin-space` joins with the pico admin space: its unit tests and the
    # `admin_space_roundtrip` target are reached only by that feature.
    #
    # `transport-link-quic`'s connections link `std`, which `src/lib.rs` refuses beside
    # `os-host` alone, so the leg is the host's explicit `host-std` build. The features are the
    # crate's default list with the links, spelled out because a leg's field is cargo features.
    "wz-capi-pico|hook|-default,os-host,host-std,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,config-policy,conformance-digest,device-requires,config-limits,\
admin-space,transport-link-quic,transport-link-serial,transport-link-tls,transport-link-unixpipe,\
transport-link-ws|"
    # The merged test executable `it` requires the pools' door (`object-pool`), its harness
    # reserving through it the share of the programs it runs in one process (the crate's
    # `Cargo.toml`), so a whole-crate leg leaves it out and tests the library in the form that
    # ships. These legs run it whole with the door, over the default list and over the list of the
    # row above; a leg that names a file of it names the door too.
    "wz-capi-pico|hook|object-pool|--test-target=it"
    "wz-capi-pico|hook|-default,os-host,host-std,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,config-policy,conformance-digest,device-requires,config-limits,\
admin-space,transport-link-quic,transport-link-serial,transport-link-tls,transport-link-unixpipe,\
transport-link-ws,object-pool|--test-target=it"
    # The files of `it` that only a whole-crate or a module-name leg of their feature reached
    # before the target required the door: each by name, with it.
    "wz-capi-pico|hook|resource-snapshot,peer,query,admin-space,object-pool|--test=admin_space_roundtrip"
    "wz-capi-pico|hook|e2e-supervision,object-pool|--test=stream_supervision_doors"
    "wz-capi-pico|hook|time-base,object-pool|--test=time_base_accept"
    "wz-capi-pico|hook|session-memory,object-pool|--test=session_memory_door"
    # wz's link events listener, whose events tell why a link left: its delivery and its doors.
    "wz-capi-pico|hook|link-event-cause,app-transport|cause_tests::"
    # The cause's own module in the same build (`link_cause::tests::`, compiled with
    # `link-event-cause`): the kinds' numbers are the table's and the struct is laid out as the
    # header states it.
    "wz-capi-pico|hook|link-event-cause,app-transport|link_cause::tests::"
    # The tests beside a door the two whole-crate legs above do not name: each is named here over
    # the default list with the multi-threaded arm and the advanced plane, with the door its file
    # or module requires. Each is a build of its own, so they are the lane's and not the hook's.
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,clock-source|--test=clock_source_stamps"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,remote-declaration-watch,object-pool|files::decl_watch_doors::"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,time-base,object-pool|files::get_roundtrip::c_get_on_a_time_base"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,shared-key-ids,object-pool|files::key_ids::"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,replay-cache,config-policy,outbound-key-canon,object-pool|\
files::replay_cache_doors::"
    # A session's outbound key policy at its door and at its faces
    # (`files::outbound_key_policy_faces::`): the whole-crate legs above name neither the gate nor,
    # beside it, the policy's selection, so the file is named here with both. NOT YET MEASURED.
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,config-policy,outbound-key-canon,object-pool|\
files::outbound_key_policy_faces::"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,placed-channels,object-pool|placed_channel"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,config-document,shared-key-ids|\
key_ids::tests::one_document_gives_the_key_ids_the_zenoh_reader_gives"
    # A get addressed to one peer through its door (`files::get_to_peer_door::`, the file behind
    # `get-to-peer`), the door that answers none where the callbacks are refused (`ffi::tests::`,
    # its test behind `callbacks-refused`), and the door of what an open asks of the operating
    # system held against the open of a document over the program's transport
    # (`device_requires::`, its test behind `device-requires`, `app-transport`,
    # `config-document` and a backend that reads TLS material, here rustls's
    # `transport-link-tls`: without one the material resolves to none and the test has no order
    # to hold).
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,get-to-peer,object-pool|files::get_to_peer_door::"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,callbacks-refused|ffi::tests::"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,device-requires,app-transport,config-document,transport-link-tls|\
device_requires::"
    # The extension handles shared by threads (`files::ext_handles_across_threads`), which needs
    # five doors at once, where each leg of one of them names it alone.
    "wz-capi-pico|lane|e2e-sender,e2e-receiver,instance-key,message-catalog,message-payload,\
object-pool|files::ext_handles_across_threads::"
    # Layer C1nh's target (`no_heap_after_open`, needs `app-transport` beside the default build):
    # its reading of an allocation site. Its measurement is Layer C1nh's (a SKIPS row below).
    "wz-capi-pico|lane|app-transport|--test=no_heap_after_open"
    # The `serial/` link on the cooperative engine, the default one: the host's ttys beside its
    # sockets, a sample across two pty pairs this process pumps into each other, and a pin pair,
    # which names no tty of a host, refused at the dial. Nothing leaves the host.
    "wz-capi-pico|hook|transport-link-serial,object-pool|files::serial_link_roundtrip::"
    # The `ws/` link on the cooperative engine, the default one: WebSocket links over the host's
    # TCP beside its sockets, a sample across a loopback ws listener. Nothing leaves the host.
    "wz-capi-pico|hook|transport-link-ws,peer,object-pool|files::ws_link_roundtrip::"
    # The `unixpipe/` link on the cooperative engine, the default one: the host's named FIFOs
    # beside its sockets, a listen that holds its request FIFO, and a sample across the pair a
    # dial reserved and the listener confirmed. Nothing leaves the host.
    "wz-capi-pico|hook|transport-link-unixpipe,object-pool|files::unixpipe_link_roundtrip::"
    "wz-capi-pico|hook|transport-link-unixpipe,object-pool|files::unixpipe_listen_multiclient::"
    # The channels a program places in its own memory (`zext_channel_*`, behind `placed-channels`,
    # which no preset turns on): the tests of the doors, and the file that feeds them from two
    # sessions over loopback TCP. Nothing leaves the host.
    "wz-capi-pico|hook|placed-channels|placed_channel::"
    "wz-capi-pico|hook|placed-channels,object-pool|files::placed_channel_doors::"
    # pico's session-local delivery, a row of its own rather than two more features on
    # the row above: with them a session's own put reaches its own subscribers, which
    # every other test of the crate is written against pico's default build NOT doing.
    # `--test=local_delivery` covers that target by construction.
    "wz-capi-pico|hook|local-subscriber,local-queryable,object-pool|--test=local_delivery"
    # Open-debt item 911 -- `z_open` with a `reth/` listen endpoint opens pico's raweth
    # transport, or fails as its raw socket does where `CAP_NET_RAW` is absent. The target is
    # compiled only with `raweth-transport` on Linux, which no other leg turns on.
    "wz-capi-pico|hook|raweth-transport,object-pool|--test=raweth_door"
    # The clock a program registers (`zext_clock_source_register` and its two siblings), which
    # the stamp of `z_timestamp_new` reads: the unit tests of the module, and the target that opens a
    # session over a registered clock (`clock_source_stamps`, which `Cargo.toml` requires the feature
    # for). Off by default, as the pico oracle's build has no such door.
    "wz-capi-pico|hook|clock-source|"
    # Whether the library was built with a capability, asked by its stable id
    # (`zext_capability_present`): the unit tests of the module, which hold its table to the ids
    # `zext/version.h` declares and each id to its own feature. Off by default, as the MCU presets
    # leave the door out.
    "wz-capi-pico|hook|capability-query|capability::"
    # The node's event log written and read from C (`zext_event_emit` and its three siblings):
    # the unit tests of the module's types and the target that writes, reads, wraps and releases
    # through the doors (`event_log_doors`, which `Cargo.toml` requires the feature for).
    "wz-capi-pico|hook|event-ring|"
    # The node's supervisor driven from C (`zext_supervision_*`): the target that starts a
    # checkpoint, feeds it, lets a deadline pass and checks that the hook runs once
    # (`supervision_doors`, which `Cargo.toml` requires the feature for).
    "wz-capi-pico|hook|supervision|"
    # The node's resource snapshot taken and read from C (`zext_snapshot_*`): the target that
    # handshakes two sessions, takes a snapshot of the one that listened and reads it back as
    # bytes (`snapshot_doors`, which `Cargo.toml` requires the feature, and the peer mode, for),
    # and the target that asks a peer's admin space for the same snapshot as a document
    # (`snapshot_admin_space`, which also needs the admin space and the query).
    "wz-capi-pico|hook|resource-snapshot,peer,query,admin-space|"
    # The four instruments of the observation plane together, and the links between them: the
    # clock's time on an event, a supervision expiry written as an event, the ring's loss count in
    # the snapshot (`observation_links`, which `Cargo.toml` requires all four features for).
    "wz-capi-pico|hook|clock-source,event-ring,supervision,resource-snapshot,peer|--test=observation_links"
    # The sender of a declared segment profile driven from C (`zext_segment_sender_*`): the file
    # that splits to a callback, refuses what it cannot cut, and puts the pieces on a publisher
    # over loopback (`segment_sender_doors`, whose module is behind the feature, and its loopback
    # half behind `peer` too). The module's unit tests (`segment_sender::tests::`), a result a byte
    # short of its struct refused untouched, run over the same build.
    "wz-capi-pico|hook|segment-sender,peer,object-pool|--test=segment_sender_doors"
    "wz-capi-pico|hook|segment-sender,peer,object-pool|segment_sender::tests::"
    # An entity, a get or a put limited to a set of the session's links
    # (`zext_link_set_from_slots`, the `links` of a door's options): the module's unit tests, its
    # sessions over loopback on the cooperative engine, the default one (a door refused while the
    # policy is off, and the dialled link's slot that reaches the peer where another slot does
    # not), and the set a door hands the body it shares with its upstream twin (`door_links`),
    # with the retry a door of `publish-retry` hands it the same way. The doors split from it each
    # a capability of their own: a publish's retry (`publish_retry`), the reads of a write filter
    # link by link, of an entity's set and of a key's set (`link_reads`, whose sessions need all
    # three), and a config's table of sets, read back by the set doors (`link_table`). Off by
    # default, as zenoh-pico states no such set.
    "wz-capi-pico|hook|switch-doors|link_sets::"
    "wz-capi-pico|hook|switch-doors,publish-retry|door_links::"
    "wz-capi-pico|hook|publish-retry|publish_retry::"
    "wz-capi-pico|hook|matching-links,link-set-reads,keyexpr-on-links|link_reads::"
    "wz-capi-pico|hook|entity-link-table,link-set-reads|link_table::"
    # Reception supervision per stream driven from C (`zext_stream_supervisor_*`): the unit
    # tests of the module and the file that drives the doors on a model clock, its task half with
    # the default `multi-thread` (`stream_supervision_doors`, whose module is behind the feature).
    "wz-capi-pico|hook|e2e-supervision|"
    # End-to-end protection driven from C (`zext_e2e_sender_*`, `zext_e2e_receiver_*`): the
    # file that round-trips frames through both doors and refuses what they cannot do
    # (`e2e_doors`, whose module needs both capabilities). With the receiver's sender slots, where
    # the slot tests run; and without them, where the file asserts that sender keying is refused
    # by name. The sender's door reads its options no further than their size (`e2e_sender::`,
    # over the first row's build); the mechanism's tests are `wz-app-frame`'s.
    "wz-capi-pico|hook|e2e-sender,e2e-sender-demux,object-pool|--test=e2e_doors"
    "wz-capi-pico|hook|e2e-sender,e2e-sender-demux,object-pool|e2e_sender::"
    "wz-capi-pico|hook|e2e-sender,e2e-receiver,object-pool|--test=e2e_doors"
    # The replay cache driven from C (`zext_replay_publisher_*`, `zext_replay_subscriber_*`):
    # the unit tests of the two modules and the file that answers a late subscriber's asking over
    # loopback, two publishers appearing at different times (`replay_cache_doors`, whose module is
    # behind the feature). The round, the ring and the admission have model tests of their own in
    # `wz-session-core` and `wz-app-frame`, each a leg below.
    "wz-capi-pico|hook|replay-cache|"
    # The transfer receiver driven from C (`zext_transfer_receiver_*`): the module's unit tests,
    # once with the program's time base, where the silence test runs, and once without, where any
    # time base is refused by name; and the doors' library's view of the transfer closure
    # (`additional_view_tests`, which the implied `e2e-receiver` builds), each by its module.
    "wz-capi-pico|hook|transfer-receiver,time-base|transfer_receiver::"
    "wz-capi-pico|hook|transfer-receiver,time-base|additional_view_tests::"
    "wz-capi-pico|hook|transfer-receiver|transfer_receiver::"
    "wz-capi-pico|hook|transfer-receiver|additional_view_tests::"
    # The transfer sender driven from C (`zext_transfer_sender_*`): the module's unit tests and the
    # view's of the publisher it puts on.
    "wz-capi-pico|hook|transfer-sender|transfer_sender"
    # The two sides together, each made from its own door (`transfer_doors`, whose module is behind
    # both features, and its loopback half, a put on a real publisher, behind `peer` too).
    "wz-capi-pico|hook|transfer-sender,transfer-receiver,peer,object-pool|--test=transfer_doors"
    # The doors' library's view of the core (`wz-capi-pico-ext/src/core_view.rs`) held to the core's
    # declarations (`additional_view_tests`, behind any door capability): the replay cache's leg
    # above runs its replay half; these run the event log's constants the instance keys report with
    # (`event-ring`), the local queryable's field of the get options the replay subscriber sets
    # (`local-queryable`), and the door that asks the interface's version (`additional`).
    "wz-capi-pico|hook|instance-key,event-ring|additional_view_tests::"
    "wz-capi-pico|hook|replay-cache,local-queryable|additional_view_tests::"
    "wz-capi-pico|hook|message-catalog|additional::tests::"
    # The library's own unit tests of three wz doors, each behind its feature: the program's
    # transport (`app_transport`, `app-transport`), the config's document door (`config_policy`,
    # the tests behind `config-document`) and the key ids a config states (`key_ids`, its tests
    # behind `shared-key-ids`). The filter is each module path.
    "wz-capi-pico|hook|app-transport|app_transport::tests::"
    # A listener's history over the simulated world behind the ABI (`sim_world`), whose sessions
    # open over the program's transport and are stepped from the test's thread.
    "wz-capi-pico|hook|app-transport|connectivity::history_tests::"
    "wz-capi-pico|hook|config-document|config_policy::tests::"
    # The refusal of an open whose document asks for the program's transport while the config is
    # handed none: it needs the document reader and the program's transport together.
    "wz-capi-pico|hook|config-document,app-transport|config_policy::tests::an_open_without_the_program_transport_its_document_asks_for_is_refused"
    # A peer's gossip on the cooperative engine (`gossip`): the policy the open resolves for the
    # session's role (`gossip::tests::`) from the `scouting/gossip` keys of the config's document,
    # which only the document door reads (`config_policy::tests::gossip::`).
    "wz-capi-pico|hook|gossip,config-document|gossip::"
    # Two peers that each dial a third come to hold a link to each other, and stay apart under a
    # document that gives gossip nobody to dial (`files::coop_gossip_mesh::`, the `it` target).
    "wz-capi-pico|hook|gossip,config-document,object-pool|files::coop_gossip_mesh::"
    # The cooperative engine's dispatch in a build with the program's transport: the host's links
    # and the program's are one type of links, so the engine is built once
    # (`session::static_dispatch_tests::`, its transport test behind `app-transport`).
    "wz-capi-pico|hook|app-transport|session::static_dispatch_tests::"
    # An open over the program's transport reading its own regions on the cooperative engine
    # (`session::preset_open_tests::`, its test behind `app-transport`), in the same build.
    "wz-capi-pico|hook|app-transport|session::preset_open_tests::"
    # Sessions the application drives in the simulated world (`drive_mode::world_tests::`) and the
    # world itself (`sim_world::`), both compiled with `app-transport`, `session-step`,
    # `config-drive` and `connectivity` on the cooperative engine: no row above names the two
    # drive features. One build for the two rows, the lane's: 3 and 1 passed in 20 s each through
    # bx on a 32-core host (2026-12-03).
    "wz-capi-pico|lane|app-transport,config-drive,connectivity,session-step|drive_mode::world_tests::"
    "wz-capi-pico|lane|app-transport,config-drive,connectivity,session-step|sim_world::"
    # The matching listeners of the cooperative engine under a session whose document states their
    # limit (`matching::tests::`, its test of two listeners on one filter behind `config-document`).
    "wz-capi-pico|hook|config-document|matching::tests::"
    # The process's runtime document with the three machines that read its limits: a document
    # that lowers each limit, and each machine refusing the one past what it was lent.
    "wz-capi-pico|hook|config-document,supervision,e2e-supervision,message-catalog|config_policy::tests::a_runtime_document"
    # The same module in a build with the key ids a config states (`shared-key-ids`): the door's
    # reading of `zext/key-ids` against the tree reader, and the arms that capability turns on in the
    # other tests of the module, are compiled in no other build, so no row above runs them.
    "wz-capi-pico|hook|config-document,shared-key-ids|config_policy::tests::"
    "wz-capi-pico|hook|shared-key-ids|key_ids::"
    # A key whose tables take their memory on use (`tables-on-use`, the engine's, which the library
    # forwards): a share or a copy of a declared key is a text of its own rather than the arena's
    # block, and its places are taken of the allocator (`keyexpr::arena_key_tests`), which only that
    # feature compiles. The module path.
    "wz-capi-pico|hook|tables-on-use|keyexpr::"
    # The same doors driven from C-shaped calls over loopback: sessions joined by the program's
    # transport (`app_transport_doors`), behind its feature on top of the default peer, query and
    # queryable.
    "wz-capi-pico|hook|app-transport,object-pool|--test=app_transport_doors"
    # The file's module of wz's link events listener (`files::app_transport_doors::link_cause::`,
    # behind `link-event-cause`): each end of a failed stream and of a failed datagram link told why
    # it went. A build of its own, so the lane's: 2 passed in 35 s through bx on a 32-core host,
    # the build included (2026-12-03).
    "wz-capi-pico|lane|app-transport,link-event-cause,object-pool|files::app_transport_doors::link_cause::"
    # The puts and gets by a shared id through the C doors (`files::key_ids::`), whose file names no
    # engine: here on the default build, the one the library ships, with the dictionary and the
    # pools' door its target requires; the multi-threaded leg of the same file is the lane's (above).
    # Loopback only.
    "wz-capi-pico|hook|shared-key-ids,object-pool|files::key_ids::"
    # The same transport in the multi-threaded peer: the library's unit tests of the door and the file of sessions over the pipe, whose datagram pair
    # and two-member group (`multicast-transport`) this engine carries too. `multi-thread` gives
    # each session the read task that steps it while the test thread waits. The filter names both
    # module paths.
    "wz-capi-pico|hook|\
        -default,\
        os-host,\
        app-transport,\
        peer,\
        query,\
        queryable,\
        multi-thread,\
        multicast-transport,\
        object-pool\
        |app_transport"
    # pico's multicast declarations (`multicast-declarations`): a session that joins a group tells it
    # its keyexprs and write filters too. The two-member group over the program's transport, on each
    # engine, opened with the group's declarations mapped: the put and the get still cross it. What
    # goes on the group's wire is held where the mapping is made (`wz-capi-port`'s `group` tests and
    # `wz-capi-coop`'s `tests::group::`); this is the open that selects it.
    "wz-capi-pico|hook|app-transport,multicast-declarations,object-pool|--test=app_transport_doors"
    "wz-capi-pico|hook|\
        -default,\
        os-host,\
        app-transport,\
        peer,\
        query,\
        queryable,\
        multi-thread,\
        multicast-transport,\
        multicast-declarations,\
        object-pool\
        |app_transport"
    # The scout of an image (`scout-mcu`), over one datagram socket of the cooperative engine's
    # stack, here the host's: an open that names no locator scouts for the budget and finds nobody,
    # where a build that cannot scout answers at once. The C1co lane runs the same file with `scout`.
    "wz-capi-pico|hook|-default,os-host,link-udp,scout-mcu,object-pool|--test=open_scouts_for_a_locator"
    # The cooperative engine without a read task (no `multi-thread`), as the row above builds it:
    # the entry points of that arm answer a closed and an open session, a closed session refuses
    # its entities with a listener the program steps on its own thread (`files::session_check::`,
    # with `peer` and `query`), and its FIFO drops the newest and never blocks
    # (`handlers::tests::`). Without `single-thread` the host's locks are the threaded ones, so the
    # harness's threads may share the build. One build for the two rows, the lane's: 5 and 9
    # passed in 3 s and 1 s through bx on a 32-core host (2026-12-03).
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,query,object-pool|files::session_check::"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,query,object-pool|handlers::tests::"
    # A session's batch size stated by its config's document (`zext/limits`) through the document door:
    # three pairs of sessions open at once in one process, each held on the wire to its own size, and a
    # size past the build's ceiling refused by name (`batch_size_per_session`, behind `config-document`
    # on top of the default `peer`). Two tests.
    "wz-capi-pico|hook|config-document,object-pool|--test=batch_size_per_session"
    # A matching listener past the table a document lowered, refused with pico's out of memory and
    # its slot left null (`files::matching_listener_refused::`, its test behind `config-document`).
    "wz-capi-pico|hook|config-document,object-pool|files::matching_listener_refused::"
    # A time base the program supplies (`zext_time_base_*`): the doors' refusals and ownership
    # and a listening session that runs on the program's time with its control on the system's
    # (`time_base::`), a silent inbound link held to the accept timeout of the program's time
    # (`files::time_base_accept::`), an open's scouting window of the program's time
    # (`files::open_scouts_for_a_locator::an_open_on_a_time_base_...`) and a get held to a timeout
    # of the program's time (`files::get_roundtrip::c_get_on_a_time_base_...`): every name says
    # `time_base`, which is the filter. The default build first, then the multi-threaded peer,
    # where the session's clock itself and its read's word run too.
    "wz-capi-pico|hook|time-base|time_base"
    # The cooperative opens on a time base waiting on the one sleep each open set aside, over the
    # program's transport: the time base and the program's transport together.
    "wz-capi-pico|hook|time-base,app-transport|time_base::tests::the_opens_of_a_session_on_a_time_base_wait_on_one_sleep_with_no_memory_taken"
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,connectivity,time-base|time_base"
    # The files of the merged target `it` are built only with the pools' door, which the two rows
    # above leave out: the scouting window of the program's time runs with it, over the build of
    # the `time_base_accept` row.
    "wz-capi-pico|hook|time-base,object-pool|files::open_scouts_for_a_locator::"
    # The library of the peer build on the cooperative engine with none of the behaviours of wz's own
    # that the zenoh-pico preset turns off, its unit tests whole (`--lib`): every test that reads one
    # of those switches holds the form this build has, and no other row builds the library so. The
    # whole library and not a filter per test, so a test that reads a switch the preset turns off
    # runs here the day it is written, without a row of its own. Among them: the code a refused open
    # of the cooperative engine answers (`session::coop_open_refusal_tests::`, behind the engine the
    # default build does not name), an arena the memory cannot give pico's out of memory and a
    # session limit over the build's value an invalid value; the limits key recorded unread
    # (`config::tests::`, gated `not(feature = "config-limits")`); and the doors without the
    # outbound key gate (`outbound-key-canon`), whose sessions hold no key to it whatever their
    # policy states, so a key not in canon form or one a zenoh-pico peer's canonizer aborts on is
    # declared, asked and sent as it is held
    # (`keyexpr::door_reading_tests::`), and a view past the key bound is read as it is held while
    # a stored key is still refused past it (`keyexpr::bound_tests::`). The pools' door is left out,
    # as the whole-crate legs leave it, so the library is tested in the form that ships.
    # NOT YET MEASURED.
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp|"
    # The same build is a library without the send's behaviours zenoh-pico's transport does not
    # have, as the zenoh-pico preset builds it: a count of `TX_EXPIRY_CLOSE_AFTER` its key states is
    # refused, the run of expiries being one of them (`config_limits::`). The key itself is a
    # capability the preset leaves out (`config-limits`), so the row names it.
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,config-limits|config_limits::tests::a_build_without_the_expiry_run_refuses_its_count"
    # The files of `it` that drive the doors in the same build without the outbound key gate, with
    # the pools' door the target requires: each reads the switch and holds the form the build has.
    # NOT YET MEASURED.
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,object-pool|files::noncanon_keys_refused::"
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,object-pool|files::listener_multipeer::declare_subscriber_rejects_a_pico_unsafe_keyexpr"
    # The advanced plane without the node clock its publisher stamps from (`advanced-node-clock`,
    # off in the zenoh-pico preset), on the cooperative engine: the session holds no clock, so a
    # sample takes the system clock's time. NOT YET MEASURED.
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,advanced|advanced_block::no_node_clock_tests::"
    # The advanced cache without zenoh's whole _time grammar (`advanced-time-grammar`, off in the
    # zenoh-pico preset), on the cooperative engine: a duration's number is the C library's
    # `strtod` read at its head, as zenoh-pico's cache reads it. NOT YET MEASURED.
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,advanced|advanced_block::time_head_tests::"
    # Whether a reply of a replay reaches the receiving judge (`replay_admission`, behind `replay`):
    # its model tests on a synthetic profile, and the receiver's baseline CRC they read.
    "wz-app-frame|hook|replay|"
    # The message catalog driven from C (`zext_message_catalog_*`): the file that reads the
    # reader's synthetic catalog, reads each entry back and refuses what the reader refuses
    # (`message_catalog_doors`, whose module is behind the feature). With the e2e doors and
    # supervision, where it holds the sender, receiver and supervision rows a catalog makes to
    # those made by hand; with the receiver's sender slots, where a receiver of listed senders
    # binds them, and without, where it is refused by name. The reader's own tests are
    # `wz-app-frame`'s, in its default build.
    "wz-capi-pico|hook|message-catalog,object-pool|--test=message_catalog_doors"
    "wz-capi-pico|hook|message-catalog,e2e-sender,e2e-receiver,e2e-supervision,object-pool|--test=message_catalog_doors"
    "wz-capi-pico|hook|message-catalog,e2e-sender,e2e-sender-demux,object-pool|--test=message_catalog_doors"
    # The module's unit tests (`message_catalog::tests::`): an entry a byte short of its struct
    # refused untouched.
    "wz-capi-pico|hook|message-catalog|message_catalog::tests::"
    # A catalog message's payload driven from C (`zext_payload_schema_*`,
    # `zext_message_payload_*`): the file that makes a schema and a payload, sets, encodes,
    # decodes and reads back, and refuses each misuse by its own code (`message_payload_doors`,
    # whose module is behind the feature). The payload's own tests are `wz-app-frame`'s, a leg
    # below. Alone the schema is read from a compiled descriptor set; with `proto-text` the file
    # also reads it from text and holds that door's refusals.
    "wz-capi-pico|hook|message-payload,object-pool|--test=message_payload_doors"
    # The payload door's options read no further than their size (`message_payload::`), over the
    # build of the row above.
    "wz-capi-pico|hook|message-payload,object-pool|message_payload::"
    "wz-capi-pico|hook|message-payload,proto-text,object-pool|--test=message_payload_doors"
    # The object pools (`zext_object_pool_*`): the unit tests of the doors, of the pools' plan and
    # layout, and of the place an object is taken
    # from, and the file that reserves, exhausts, reuses and
    # releases the pools through the doors, a process of its own (`object_pool_doors`, which
    # `Cargo.toml` requires the feature for); with the region door, the same file lays the pools
    # over the program's memory too.
    "wz-capi-pico|hook|object-pool|object_pool::"
    "wz-capi-pico|hook|object-pool|process_pool::"
    "wz-capi-pico|hook|object-pool|object_slot::"
    "wz-capi-pico|hook|object-pool|--test=object_pool_doors"
    "wz-capi-pico|hook|object-pool-region|--test=object_pool_doors"
    # Instance keys (`wz_app_frame::instance_key`): the model tests of the keyer, its last values
    # and its two stream doors. The tests of the schema reader's tokenizer and parser are
    # `wz-app-schema`'s, the leg below.
    "wz-app-frame|hook|instance-key,proto-text|"
    # The schema's text reader (`proto_lex`, `proto_parse`, `proto_schema`, behind `proto-text`,
    # which the crate's default leaves off so a device image links none of it): the tokenizer's,
    # the parser's and the linker's tests, with no comment kept.
    "wz-app-schema|hook|proto-text|"
    # The comments a schema keeps (`wz_app_schema::proto_lex::Gap`, behind `docs`): the
    # tokenizer's tests of which comment trails a token and which leads the next.
    "wz-app-schema|hook|docs|"
    # The crate as an image with no allocator links it (`-default` drops its default `alloc`): the
    # message catalog's static tables alone, their test building a whole catalog as a constant.
    "wz-app-schema|hook|-default|message_catalog_table::"
    # The message payload (`wz_app_frame::message_payload`): the model tests of a message set and
    # read by path, its bytes laid by hand, decoded, merged and kept, on a synthetic schema.
    "wz-app-frame|hook|message-payload,proto-text|message_payload_tests::"
    # The schema compiled by protoc and read without the text reader (`proto_descriptor`, behind
    # `proto`): the fixture's tables, a payload set, encoded, decoded and refused on them, and the
    # refused descriptor sets. With the text reader too, the same fixture's text is held to them,
    # and the writer's and the typed reader's own tests on schemas read from text run.
    "wz-app-frame|hook|message-payload|proto_descriptor_tests::"
    "wz-app-frame|hook|proto-text|"
    # The keyer driven from C (`zext_instance_keyer_*`): alone, where the file indexes, keeps
    # the last values and counts the drops; and with both end-to-end doors, the receiver's sender
    # slots and the event log, where it also judges and protects in the stream of an instance,
    # refuses a receiver kept per sender, and reads a report of drops back as an event; with
    # `proto-text`, a keyer made from the schema's text as well as from its descriptor set.
    "wz-capi-pico|hook|instance-key,object-pool|--test=instance_key_doors"
    "wz-capi-pico|hook|instance-key,proto-text,object-pool|--test=instance_key_doors"
    "wz-capi-pico|hook|instance-key,e2e-sender,e2e-sender-demux,event-ring,object-pool|--test=instance_key_doors"
    # The module's unit tests (`instance_key::tests::`), each door refusing a struct a byte short
    # of its own: the judging one behind `e2e-receiver` and the protecting one behind `e2e-sender`,
    # so over the build of the row above, whose sender slots select the receiver.
    "wz-capi-pico|hook|instance-key,e2e-sender,e2e-sender-demux,event-ring,object-pool|instance_key::tests::"
    # The declaration listener driven from C (`zext_declare_declaration_listener`): the unit tests
    # of the module and the target that watches a peer's subscriber, queryable and token come and
    # go over loopback
    # (`decl_watch_doors`, compiled with either capability). Both capabilities, where each event
    # names its peer and the sync is told; and the first alone, where the sync never is, which is
    # what the target asserts of a build without `declarations-synced-event`. Both of the
    # target's builds are the lane's, over the multi-threaded list: both capabilities here, and the
    # first alone with the legs above (`files::decl_watch_doors::`).
    "wz-capi-pico|hook|remote-declaration-watch,declarations-synced-event|"
    "wz-capi-pico|lane|-default,os-host,link-udp,peer,\
multicast-transport,scout,query,queryable,liveliness,liveliness-get,advanced,multi-thread,\
unstable-api,connectivity,remote-declaration-watch,declarations-synced-event,object-pool|\
files::decl_watch_doors::"
    # The most memory a session holds (`zext_session_get_memory`, `_row`): the unit tests of the
    # rows this ABI adds and of how a row is handed over (`session_memory::`), and the doors over a
    # listener and a session that dials it (`files::session_memory_door::`), on each engine: the
    # filter names both, and a listener's links are bounded as its engine bounds them. With the
    # document door, a session whose document lowers the batch size reports the lowered size.
    "wz-capi-pico|hook|session-memory|session_memory"
    "wz-capi-pico|hook|-default,os-host,peer,multi-thread,link-udp,session-memory|session_memory"
    # A host library with `std` (`host-std`), the one build of the cooperative engine that links
    # the host's QUIC connections: a `quic/` endpoint is a scheme of its links, read where the
    # build's schemes are judged (`endpoint::tests`).
    "wz-capi-pico|hook|-default,os-host,host-std,link-udp,multi-thread,transport-link-quic|endpoint::tests::"
    "wz-capi-pico|hook|session-memory,config-document,object-pool|session_memory_door::a_document"
    # The rows of the process's machines in the report, which follow what its runtime lends them.
    "wz-capi-pico|hook|session-memory,supervision,e2e-supervision,message-catalog|session_memory::tests::the_process_rows"
    # The report a panic of the host's library writes, formatted whole (`panic-report-formatted`):
    # the formatted form's tests beside the literal form's, which the default build runs.
    "wz-capi-pico|hook|panic-report-formatted|panic_report_tests::"
    # What those doors do, once, in the node's time both C ABIs and both engines share
    # (`wz-node-time`'s `observation`): the unit tests of the clock callback and of the refusals.
    "wz-node-time|hook|clock-source,event-ring,supervision,resource-snapshot|observation::"
    # How an Interest names its key on a link of each key-wire form, the rule both engines take
    # from the port (`interest_on_link`): its unit tests compile only with `shared-key-ids`.
    "wz-capi-port|hook|shared-key-ids|link_form_tests::"
    # A Rust program's own closure as a subscriber's or a matching listener's callback, which an
    # engine with a Rust API hands the port and a C library never does (`shared-sinks`): the call
    # through each arm and the hold let go with the sink (`shared_sink_tests::`).
    "wz-capi-port|hook|shared-sinks|shared_sink_tests::"
    # A side subscription's route (`column-sides`), which an engine hosting the advanced plane
    # gives its subscribers' and liveliness subscribers' sinks and a C library's has beside its
    # plain form alone: a sink takes no tag word beside its parts, and a raw sink is plain.
    "wz-capi-port|hook|column-sides|tests::"
    # A key that keeps an object of the ABI's alive past its declaration (`key-anchors`), which the
    # advanced subscriber's host and the Rust API make and a build without them never does: the
    # rest lent from what the key keeps, the anchor that outlives the key, and what the key keeps
    # let go once with it (`tests::a_kept_`, the prefix each such test's name opens with).
    "wz-capi-port|hook|key-anchors|tests::a_kept_"
    # A key whose rest past its declaration is a copy of its own (`owned-key-rests`), which the
    # Rust API and the advanced subscriber's host make and a C library never does: the rest is
    # named as it was given, moved in and not copied again, and let go with its key
    # (`tests::an_owned_rest_`, the prefix each such test's name opens with).
    "wz-capi-port|hook|owned-key-rests|tests::an_owned_rest_"
    # The liveliness token and subscriber as kinds a declaration orders (`liveliness`), which the
    # crates whose door or engine serves them turn on: a token's key admitted in the token's role
    # (`declare_request::tests::`, the module path, so a test added there is covered).
    "wz-capi-port|hook|liveliness|declare_request::tests::"
    # The listener rows a session holds for an extension (`ext-listeners`), which only an engine
    # whose ABI hosts the advanced plane holds: the walk per owner, the bound, the growth, and the
    # walk holding the table's lock across its calls as zenoh-pico's does (`ext_listeners::tests::`).
    "wz-session-core|hook|ext-listeners|ext_listeners::tests::"
    # The same rows with a row's calls counted (`ext-listeners-reentrant`, which the pico ABI's
    # `advanced-miss-self-retract` names): the retraction inside and outside a call.
    "wz-session-core|hook|ext-listeners-reentrant|ext_listeners::tests::"
    # The set of a program's listeners on one entity of a C ABI (`listener-sets`, which the
    # zenoh-c ABI's engine names): listeners that stand side by side and leave one at a time
    # (`listener_set::tests::`).
    "wz-session-core|hook|listener-sets|listener_set::tests::"
    # The queries an engine keeps past their callbacks (`held-slab`, which the tokio engine's
    # faces and router node name): a keep read until its one release, a row's turn that never
    # reaches the bit of a callback's row (`held_slab::tests::`).
    "wz-session-core|hook|held-slab|held_slab::tests::"
    # A periodic job held by an engine that runs it in a task or a thread of its own (`held-tick`,
    # which the tokio engine names): a stop that waits for a run in flight on another thread and
    # not for one it is inside of (`held_tick::tests::`).
    "wz-session-core|hook|held-tick|held_tick::tests::"
    # A table of the allocator's buffers that grow as they are written (`growing-chains`).
    "wz-session-core|hook|growing-chains|byte_cells::tests::"
    # A node's book of its links where two to one node both ran the multilink extension.
    "wz-session-core|hook|link-admission,transport-multilink|link_admission::book_tests::links_that_both_ran"
    # The scheme of the link of QUIC datagrams alone (`link-quic-datagram`): `quic-datagram/` read
    # to its tag and written back by its name, which a build without it reads as no link's.
    "wz-session-core|hook|link-quic-datagram|endpoint::tests::a_scheme_is_read_to_its_tag"
    # The platform's `os` made of the host's own calls (`os-sys`, `wz-host-sync`), which a host
    # library without `std` runs its read task and holds its locks on: a test build with `std`
    # compiles the module beside `std`'s for its own tests (`os::sys::tests::`), a spawned thread's
    # identity and end, the condition variable's wake and the mutex's try.
    "wz-platform|hook|os-sys|os::sys::tests::"
    # The span of the code that opens or closes a session, carried across the threads and onto the
    # tasks either engine does that work on (`caller_span::`, built with `tracing-instrument`): a
    # task polled and a closure run on another thread after the span was left both find it current.
    "wz-platform|hook|tracing-instrument|caller_span::"
    # The host's locks themselves with `std` (`wz-host-sync`'s `std`): the typed forms are
    # `std`'s where `std`'s lock lies in its own bytes and the in-place ones elsewhere, and either
    # way a lock whose holder panicked reads as poisoned (`tests::` and `in_place::tests::`, the
    # two poisoning tests only this feature compiles). The whole crate: the census refused the
    # tree with "wz-host-sync has 2 test(s) only a feature build reaches ... leaving 2 claimed by
    # NOTHING", the feature being new and no row naming it.
    "wz-host-sync|hook|std|"
    # A link's cause read off an `io::Error` (`wz-link-cause`'s `std`): by the host's number it
    # carries, and by its kind without one, the one test only that feature compiles. The whole
    # crate.
    "wz-link-cause|hook|std|"
    # The router's tables (`wz-router-core`'s `routing-peer`) and a peer's gossip (its `gossip`):
    # every table module, the gossip core and their unit tests, which a build without the features
    # compiles none of, over the host's locks (`std`'s `host_router`, whose own tests it runs
    # too). The whole crate.
    "wz-router-core|hook|routing-peer,gossip,std|"
    # The router itself (`router`, its tables, routes and egress over the test engine) with every
    # part an engine's features turn on in it: its unit tests, which no build without `router`
    # compiles. `lane`, as the engine's wide leg is: hundreds of tests, not one module. The whole
    # crate.
    "wz-router-core|lane|\
        router,\
        access-acl,\
        access-acl-multicast,\
        access-downsampling,\
        access-qos-overwrite,\
        access-quota,\
        adminspace-introspection-handlers,\
        adminspace-router-linkstate,\
        codec-close,\
        codec-response-final,\
        interceptor-rules,\
        pubsub-delete,\
        pubsub-put,\
        pubsub-timestamp,\
        pubsub-ts-stack,\
        resource-snapshot,\
        route-instruments,\
        router-connect-reconcile,\
        router-multicast-faces,\
        routing-interceptor-hotreload,\
        routing-interest-pending-gc,\
        routing-namespace,\
        routing-token-tables,\
        session-close-ingress,\
        session-extauth,\
        session-extshm,\
        time-hlc,\
        transport-batching,\
        transport-fragmentation,\
        transport-keepalive,\
        transport-multilink,\
        transport-qos,\
        transport-shm,\
        transport-stats\
        |"
    # The same four as the zenoh-c ABI's doors (`wz_capi_c_*`): the unit tests of each module, which
    # a build made as the reference is compiles none of.
    "wz-capi-c|hook|clock-source,event-ring,supervision,resource-snapshot,identity-make,lifecycle-doors,switch-doors,segment-sender,rx-callback-offload|"
    # The node a `z_open` holds behind a session handle (`router-node`): the roles file's one test
    # that opens a config keeping its south apart as the node that places a remote by it. The hosted
    # census refused the tree with "wz-capi-c has 12 test(s) only a feature build reaches ... leaving
    # 1 claimed by NOTHING: a_gateway_south_of_subregions_opens_a_node_that_carries_little_yet", the
    # test being `cfg(feature = "router-node")` and no row naming that feature for this crate. The
    # filter is the integration target, so a test added to it under the feature is claimed without
    # touching the row; the `cfg(not(..))` twin it replaces runs in the default build.
    "wz-capi-c|hook|router-node|--test=session_roles"
    # A time base the program supplies, through this ABI's doors (`time-base`): the doors' unit
    # tests (`time_base::tests`) and the integration file (`time_base_open`), an open whose connect
    # budget is the program's time and a node refused on one. The filter is the shared word.
    "wz-capi-c|hook|time-base|time_base"
    # The config's `zext/key-ids` through this ABI's doors, read into what the open hands its
    # session (`config::tests::wz_member`, its key-id tests built with `shared-key-ids`).
    "wz-capi-c|hook|shared-key-ids|config::tests::wz_member::"
    # The library on the cooperative engine (`os-host`, without the tokio default): its lib test
    # build, which no other leg compiles, so a door whose engine calls moved to another port trait
    # fails here and not after a landing. One test of the engine's open stands for the build.
    "wz-capi-c|hook|-default,os-host|session::coop_engine::tests::a_config_the_engine_does_not_carry_is_refused_by_its_key"
    # The traffic policy on the cooperative engine: a config's access control is the session's
    # through `z_open` (`interceptors`), and a build without it refuses the config by its key.
    "wz-capi-c|hook|-default,os-host,interceptors|\
session::coop_engine::tests::a_put_the_configs_access_control_denies_is_handed_to_no_subscriber"
    "wz-capi-c|hook|-default,os-host|\
session::coop_engine::tests::a_build_without_interceptors_refuses_a_config_that_states_an_access_control"
    # The public-key handshake on the cooperative engine: a config's RSA identity is asked and
    # presented on the session's links through `z_open` (`auth_pubkey`), and a build without it
    # refuses the config by its key.
    "wz-capi-c|hook|-default,os-host,auth_pubkey|\
session::coop_engine::tests::a_pubkey_identity_is_asked_and_presented_on_the_sessions_links"
    "wz-capi-c|hook|-default,os-host|\
session::coop_engine::tests::a_build_without_pubkey_refuses_a_config_that_states_an_identity"
    # The multilink extension on the cooperative engine: a peer that dials another twice holds one
    # transport over two links (`transport_multilink`), and a build without it refuses a config
    # that asks for more than one link to a peer by its key.
    "wz-capi-c|hook|-default,os-host,transport_multilink|\
session::coop_engine::tests::a_peer_that_dials_twice_holds_one_transport_over_two_links"
    "wz-capi-c|hook|-default,os-host|\
session::coop_engine::tests::a_build_without_multilink_refuses_a_config_that_asks_for_more_links"
    # The runtime admin space on the cooperative engine, which a build with the queryable answers:
    # a peer's root document lists the client it stands on, a space not read or not enabled answers
    # nothing beside a queryable that does, and a build without the queryable refuses one.
    "wz-capi-c|hook|-default,os-host,peer,query,queryable|admin_space"
    "wz-capi-c|hook|-default,os-host|admin_space"
    # A link that joins a transport is told to the link listener alone, put as it joins and
    # deleted as it goes, and the transport listener is told the one transport.
    "wz-capi-c|hook|-default,os-host,transport_multilink|\
session::coop_engine::tests::a_link_that_joins_a_transport_is_a_link_event_and_no_transport_event"
    # The answer to a peer's Interest on the cooperative engine: a client's liveliness get is
    # answered by its peer's token under the session's `interest-answer` policy and by none with
    # the policy off.
    "wz-capi-c|hook|-default,os-host,interest-answer,liveliness-get|\
session::coop_engine::tests::a_clients_liveliness_get_is_answered_by_its_peer_only_under_the_policy"
    # A peer's gossip on the cooperative engine (`gossip`): two peers that each dial a third come
    # to hold a face to each other; a leaf that listens nowhere is introduced to one that listens
    # and dials it; with the hub's gossip off no leaf is introduced (the control).
    "wz-capi-c|hook|-default,os-host,gossip|session::coop_engine::tests::two_peers_a_third_tells_of_each_other_connect"
    "wz-capi-c|hook|-default,os-host,gossip|session::coop_engine::tests::a_leaf_is_introduced_to_another_by_the_hub_both_dialled"
    "wz-capi-c|hook|-default,os-host,gossip|session::coop_engine::tests::a_hub_told_not_to_gossip_introduces_no_one"
    # A peer on the cooperative engine answers the Scouts of its scouting group (`peer`, which
    # turns the engine's `scout-answer` on): a client's lookup opens to it, and a build that
    # scouts without `peer` opens a peer nobody finds.
    "wz-capi-c|hook|-default,os-host,peer|\
session::coop_engine::tests::a_client_finds_a_peer_that_answers_its_scouting_group"
    "wz-capi-c|hook|-default,os-host,scout|\
session::coop_engine::tests::a_peer_of_a_build_without_peer_answers_no_scout"
    # Shared memory on the cooperative engine: a large put copied into the client's provider
    # reaches a peer opened over a client storage as shared memory.
    "wz-capi-c|hook|-default,os-host,zenoh-c-shared-memory|session::coop_engine::tests::a_large_put_goes_from_the_sessions_provider_to_a_peer_that_reads_shared_memory"
    # A build of that engine without `transport_vsock` refuses a `vsock/` endpoint by its scheme.
    "wz-capi-c|hook|-default,os-host|session::coop_engine::tests::a_build_without_vsock_refuses_a_vsock_endpoint"
    # Its `quic/` links on that engine (`transport_quic`): a put each way over the streamed link,
    # a dial that trusts another root refused, material that makes no TLS refused, a `rel=0`
    # listener refused by its endpoint, and the scheme door listing the scheme. The filter is the
    # shared word.
    "wz-capi-c|hook|-default,os-host,config-verdict,transport_quic|quic"
    "wz-capi-c|hook|-default,os-host,config-verdict,transport_quic|session::coop_engine::tests::the_scheme_door_lists_what_the_sessions_links_open"
    # The link of QUIC datagrams alone (`transport_quic_datagram`): a put each way over `rel=0`,
    # beside the streamed link's tests.
    "wz-capi-c|hook|-default,os-host,transport_quic_datagram|quic"
    # A build of that engine without `transport_quic` refuses a `quic/` endpoint by its text.
    "wz-capi-c|hook|-default,os-host|session::coop_engine::tests::a_build_without_quic_refuses_a_quic_endpoint"
    # The offloaded subscriber on the cooperative engine (`rx-callback-offload` over `os-host`):
    # the lane's thread (`offload::tests`) and a callback that blocks while the session's read task
    # goes on (`coop_engine`'s offloaded test). The filter is the shared word.
    "wz-capi-c|hook|-default,os-host,rx-callback-offload|offload"
    # Its `unixpipe/` links on that engine (`transport_unixpipe`): a put across a FIFO pair, the
    # request FIFO's mode, and the scheme door listing the scheme. No other leg builds it so.
    "wz-capi-c|hook|-default,os-host,config-verdict,transport_unixpipe|unixpipe"
    # Its `serial/` links on that engine (`transport_serial`): a listener on a pseudo-terminal and
    # one refused on what is no terminal, and the scheme door listing the scheme.
    "wz-capi-c|hook|-default,os-host,config-verdict,transport_serial|serial"
    "wz-capi-c|hook|-default,os-host,config-verdict,transport_unixpipe|session::coop_engine::tests::the_scheme_door_lists_what_the_sessions_links_open"
    # zenoh-ext's publication cache and querying subscriber on the cooperative engine: a session
    # whose clock stamps nothing is refused a cache (with `timestamping`, beside its control, a
    # session that stamps), and a stamping peer's cached history reaches a client's querying
    # subscriber at its declaration, then the peer's puts and the history asked again.
    "wz-capi-c|hook|-default,os-host,query,queryable|\
session::coop_engine::tests::a_publication_cache_is_refused_a_session_that_stamps_nothing"
    "wz-capi-c|hook|-default,os-host,query,queryable,timestamping|\
session::coop_engine::tests::a_publication_cache_is_refused_a_session_that_stamps_nothing"
    "wz-capi-c|hook|-default,os-host,query,queryable,local-subscriber,timestamping|\
session::coop_engine::tests::a_querying_subscriber_is_handed_a_peers_cached_history_then_its_puts"
    # The same document through the pico ABI's document door, over which its key-id doors go,
    # and against the reader the zenoh-c ABI's open reads it with (`key_ids::tests`, built with
    # `shared-key-ids` and `config-document`); and the twin of a build with the document door and
    # without the capability, which refuses the member.
    "wz-capi-pico|hook|shared-key-ids,config-document|key_ids::tests::"
    "wz-capi-pico|hook|config-document|config_policy::tests::the_document_door_refuses_key_ids_without_the_capability"
    # The two node-config features the zenoh-c ABI turns on: the usrpwd
    # credential machinery and the interceptor chain (`access_control`,
    # `low_pass_filter`, `downsampling`). Both are off here by default, so the
    # twelve tests that build a `NodeAuth` / `NodePolicy` from a config
    # document, and the matching-aggregate test that needs a stated policy,
    # were compiled by no lane until this row -- the census reported them as
    # claimed by nothing. The filter is empty: every test of the build runs.
    "wz-capi-core|hook|access-extauth-usrpwd,interceptors|"
    # The router node's own face (`drive::router_node::local_face`): what a program is told of the
    # liveliness tokens of the faces a router node holds, and where its own are counted. The module
    # is built only with `router-node`, which no leg named, so its six tests were compiled by
    # none. The filter is the module path, so a test added there is covered.
    "wz-capi-core|hook|router-node|drive::router_node::"
    # The extension listener rows the tokio engine's session holds (`advanced`, which names the
    # port's `ext-listeners`): a table that grows by blocks past the rows of its own, since the
    # engine's bound of advanced subscribers is open (`faces::ext_listener_tests::`).
    "wz-capi-core|hook|advanced|faces::ext_listener_tests::"
    # A router node taken through the port's engine (`drive::router_node::engine::port_tests`):
    # a node and a registry client in one process over one link, which a build without
    # `transport-qos` does not have, so the module is compiled only with both features. The row
    # above leaves `transport-qos` off, so the census of the hosted run of c91572906a named its
    # five tests unclaimed. The filter is the module path, so a test added there is covered.
    "wz-capi-core|hook|router-node,transport-qos|drive::router_node::engine::port_tests::"
    # The port's shared-memory publication (`port_tests::shared_memory`): a node and two registry
    # clients, one of which offers shared memory, so the module is compiled only with
    # `session-extshm` beside the two features above, which the row above leaves off.
    "wz-capi-core|hook|router-node,transport-qos,session-extshm|drive::router_node::engine::port_tests::shared_memory::"
    # Whether a peer that scouts is a forwarding node (`open_plan::peer_fits_node`): it is one only
    # when it holds a gateway. The test is compiled only with `router-node` and `scout` together,
    # which no leg named, so the census reported it as claimed by nothing. The filter is the module
    # path, so a test added there is covered.
    "wz-capi-core|hook|router-node,scout|open_plan::"
    # The key ids a document's `zext/key-ids` hands the session the plan opens, and the node that
    # refuses them by name (`open_plan::`, built with `shared-key-ids`, the node's test with
    # `router-node` too). The same module path, so the row's build adds one feature to the row
    # above and a test added there under the feature is claimed.
    "wz-capi-core|hook|router-node,scout,shared-key-ids|open_plan::"
    # What an accepted face hears of a node that holds a dictionary, and the subscriptions it is
    # told by their dictionary ids (`faces::face_reception_tests::`, those tests behind
    # `shared-key-ids`), over the build of the row above.
    "wz-capi-core|hook|router-node,scout,shared-key-ids|faces::face_reception_tests::"
    # The node that refuses a time base the program supplies by name (`open_plan::`, its test built
    # with `router-node` and `time-base`): the same module path, one feature added to the row above.
    "wz-capi-core|hook|router-node,scout,time-base|open_plan::"
    # The copy a session promotes a large payload into (`session_defaults`, whose copy test is
    # built with `transport-shm`). No leg named the feature, so the census named its test
    # unclaimed; the filter is the module path.
    "wz-capi-core|hook|transport-shm|session_defaults::"
    # A put of an shm chunk nobody in the node hears lets the chunk go without waiting on the local
    # plane (`faces::shm_owner_release_tests::`, built with `transport-shm` on Linux). Same build.
    "wz-capi-core|hook|transport-shm|faces::shm_owner_release_tests::"
    # The establishment's challenge and the handoff counters of the process's shared memory
    # (`wz-shm-host`'s `shm_auth_segment`, `session-extshm`): a segment reopened by its id, a chunk
    # valid until its peer acknowledges it, a band of counters leased and given back; and the
    # protocols a storage offers in the establishment (`shm_reader`).
    "wz-shm-host|hook|session-extshm|shm_auth_segment::"
    "wz-shm-host|hook|session-extshm|shm_reader::tests::"
    # The cooperative engine's two ends of a query, against a router stand-in on its own thread:
    # the queryable answers outside the session's lock and a kept query holds its Final; a get's
    # leg ends with its Final, its deadline, its cancelled token or its lost link. Their tests
    # are compiled only with `queryable` and `query`. Its liveliness tokens reach the router and
    # come back over a new link, and its liveliness subscribers hear the router's, with history
    # and across a lost link; those are compiled only with `liveliness`. Its liveliness get lists
    # the tokens alive and ends like a query's get does (final, deadline, cancel, lost link);
    # those are compiled only with `liveliness-get`. MEASURED: 8 passed with default features,
    # 12 with `liveliness` (its 4), 23 with all four (and the 4 of `query`, the 2 of `queryable`
    # and the 5 of `liveliness-get`), 5 s. Its delivery to the session's own subscribers and to
    # its own queryables is compiled only with `local-subscriber` and `local-queryable`
    # (`tests::local::`, `tests::local_query::`), and its faces, which a connectivity plane
    # reads, only with `connectivity` (`tests::faces::`), and its periodic jobs only with `ticker`
    # (`tests::ticker::`, 7). MEASURED: 32 passed with the seven before `ticker`, 6 s. The
    # advanced subscriber's host runs on this engine against a stand-in that plays the advanced
    # publisher (`tests::advanced::`, 5, compiled with `ticker`, `query` and `liveliness`; the
    # subscriber's machine is a column of its row, which only `advanced` keeps, so four of them
    # are compiled with it, and a build without it runs the one that names its refusal), and
    # the session on two faces, a second router dialled beside the first (`tests::face_table::`,
    # 4, compiled with `query`, `queryable` and `local-queryable`), and the session that listens,
    # taking two clients of its own engine over loopback (`tests::listen::`, 5, compiled with
    # `listen`, `query` and `queryable`, its `udp/` port's with `udp-listen`, and its answers to
    # a peer's Interest with `interest-answer`), and one face to a node that dials and is dialled
    # (`tests::one_face::`, 3, compiled with `link-admission`); the crate's own tests were 65
    # passed with all of them.
    # The `tls/` provider of a host (`tests/tls_provider.rs`, 8, compiled with `tls-mbedtls`) builds
    # the pinned Mbed TLS from its submodules, which is why the feature is a leg of its own cost.
    # The sessions a host holds at once (`tests/tls_sessions.rs`, 1, compiled with the same
    # feature) starts the provider's own arena and so runs in a binary of its own.
    # A session's own tokens are told to its own liveliness subscribers and answer its own
    # liveliness get as zenoh's do (`liveliness-to-self`, `tests::liveliness::`,
    # `tests::snapshot::`), which the zenoh-pico preset's rows below leave off.
    "wz-capi-coop|hook|advanced,connectivity,interest-answer,link-admission,listen,liveliness,liveliness-get,liveliness-to-self,local-queryable,local-subscriber,query,queryable,scout,ticker,tls-mbedtls,transport-stats,udp-listen|"
    # A peer's gossip (`gossip`, which brings `listen`): the session's core told of each face
    # and each OAM a face reads, what it answers kept until the session's turn carries it out
    # (`engine::gossip::tests::`, 6), and two peers that each dial a third coming to hold a face
    # to each other in the simulated world, and staying apart where gossip introduces neither
    # (`tests::gossip::`, 2). MEASURED: 8 passed. The core's own tests are `wz-router-core`'s
    # row above.
    "wz-capi-coop|hook|gossip|gossip::"
    # A publish to all of its faces or none (`atomic-tx`), carried out on a build that listens: the
    # passes of its two phases, the refusals of a publish's statements that read it, and a session
    # that admits it beside one that does not.
    "wz-capi-coop|hook|atomic-tx,listen|engine::atomic::"
    "wz-capi-coop|hook|atomic-tx,listen|engine::link_sets::publish_refusals::"
    "wz-capi-coop|hook|atomic-tx,listen|tests::atomic_tx::"
    # Where the session's ports are reached, read off the host (`host-locators`).
    "wz-capi-coop|hook|host-locators|advertised::"
    # A listen locator tried once behind the open, and a connection past `accept_pending` closed at
    # once, each under its policy and waited for under the policy off (`listen-in-background`,
    # `accept-pending-close`).
    "wz-capi-coop|hook|app-transport,listen-in-background|tests::app_listen::under_way::a_port_refused_at_the_open_is_listened_on_behind_it_only_under_the_policy"
    "wz-capi-coop|hook|accept-pending-close,query,queryable|tests::listen::a_connection_past_accept_pending_is_closed_at_once_only_under_the_policy"
    # The router role (`router`, which brings `listen` and `threads`): the engine's router over the
    # two faces two clients dial a hub on in the simulated world, routing a put one face reads to
    # the face that declared its key (`tests::router_role::`, 1).
    "wz-capi-coop|hook|router|tests::router_role::"
    # The same suite in the form the C library ships for pico's single-threaded arm: no `threads`,
    # so the rows count their calls on the latch of one thread, a delivery is one flag and no read
    # task starts (`row_callback::OneThread`). The tests a read task or a second thread on one
    # session steps are `threads`' and leave this build; the rest must pass in it as they do above.
    # `tls-mbedtls` is the row above's cost and is not repeated. Matching listeners on a key stay
    # in (`key-matching-listener`, a default the row above has), so the suite's tests of them run
    # in this form too. It listens without `udp-listen`, `interest-answer`, `link-admission`,
    # `accept-cookie` and `face-send-places`, as the zenoh-pico preset's peer does, so a `udp/`
    # endpoint to listen on is refused here, a peer's Interest is not answered, a second link to a
    # node is a face of its own (`tests::one_thread::listen::`), each accept is held with an empty
    # cookie, no key drawn for a dial
    # (`tests::an_open_whose_source_gives_nothing_opens_where_no_cookie_key_is_drawn`), and every
    # face shares the session's lock as its one send place: an operation holds no face's place
    # (`tests::direct_receive::an_operation_holds_no_face_place_where_the_faces_share_the_sessions_lock`)
    # and a put is one leg that reaches every face
    # (`tests::one_thread::listen::a_put_of_a_listener_of_one_thread_reaches_every_face_it_took`).
    # It rejoins each link's fragmented messages in the link's own buffers, without
    # `reassembly-router`, as the zenoh-pico preset does (`tests::face_rejoin::`).
    "wz-capi-coop|hook|-default,std,key-matching-listener,connectivity,listen,liveliness,liveliness-get,local-queryable,local-subscriber,query,queryable,scout,ticker,transport-stats|"
    # The same form with each face's reassembly Router (`reassembly-router`), which the row above
    # leaves out: its quota, its deadline and a reliable start left unread while the pool is empty
    # (`tests::face_routers::`).
    "wz-capi-coop|hook|-default,std,key-matching-listener,connectivity,listen,liveliness,liveliness-get,local-queryable,local-subscriber,query,queryable,reassembly-router,scout,ticker,transport-stats|tests::face_routers::"
    # A scout window's capabilities zenoh-pico's scout does not have (`scout::tests::`): the
    # group socket asking where no other member can (`scout-group-socket`), each datagram the
    # window does not take counted under its own verdict (`scout-rx-verdicts`), and zenoh's scout
    # asking again each window and lending each Hello as it arrives (`scout-survey`). The two rows
    # above scout without them, so the one-count arm runs there.
    "wz-capi-coop|hook|scout,scout-group-socket,scout-rx-verdicts,scout-survey|scout::tests::"
    # A session that answers the Scouts of its group (`scout-answer`): who it says it is
    # (`scout_answer::tests`), a peer found by the engine's own scout over loopback and the refusals
    # (`tests::scout_answer`), and the document's `listen` key read into the config (`open_plan`).
    "wz-capi-coop|hook|open-plan,scout-answer|scout_answer"
    # A peer's autoconnect (`scout-autoconnect`): it scouts the group, finds the peer that answers
    # and opens a face to it (`tests::scout_autoconnect`).
    "wz-capi-coop|hook|scout-answer,scout-autoconnect,threads|tests::scout_autoconnect::"
    # The window's verdicts in the core (`scouting_host::`), in the four features that build the
    # module; the core's other legs read the one count.
    "wz-session-core|hook|scouting-active,codec-scout,codec-hello,scout-rx-verdicts|scouting_host::"
    # The initiator's half of the same window (`scout_initiator::`): why a datagram that reached it
    # advanced nothing, each verdict its own (`scout-rx-verdicts`), in a module the two scouting
    # codecs build. The features of the row above, so one build serves both.
    "wz-session-core|hook|scouting-active,codec-scout,codec-hello,scout-rx-verdicts|scout_initiator::"
    # The declaration watch in the same form: a round of one thread tells a catch-up a declaration a
    # round with the links held, which the watch's tests prove only where they run in it.
    "wz-capi-coop|hook|-default,std,liveliness,query,queryable,remote-declaration-watch|"
    # The features that hold more than one link, face or session, in the same form: each session
    # is opened, called and read on a thread of its own (`tests::one_thread::OwnThread`). The
    # `listen` ones (a listener, one face, the outbound pool, a dial under way) run in the row
    # above; the dictionary of key ids and the group of the program's transport here, and the
    # listener's again with its links admitted (`link-admission`), which the row above leaves out
    # as the zenoh-pico preset's peer does: a second link to a node is refused here.
    "wz-capi-coop|hook|-default,std,key-matching-listener,link-admission,query,queryable|tests::one_thread::listen::"
    "wz-capi-coop|hook|-default,std,listen,liveliness,liveliness-get,query,queryable,shared-key-ids|tests::one_thread::shared_key_ids::"
    "wz-capi-coop|hook|-default,std,app-transport,group|tests::one_thread::group::"
    # The same forms of one thread with each face's own send place (`face-send-places`), which the
    # rows above leave out as the zenoh-pico preset's peer does: here an operation holds every
    # face's place before the session's lock and a put sends each face a leg of its own, its dial
    # role's at rest (`tests::one_thread::listen::`, the put to every face among them, and
    # `tests::direct_receive::`, the holds of an operation), and a member's put reaches its group
    # by a leg of its own (`tests::one_thread::group::`). One build for the two rows of `listen`.
    "wz-capi-coop|hook|-default,std,key-matching-listener,face-send-places,listen,query,queryable|tests::one_thread::listen::"
    "wz-capi-coop|hook|-default,std,key-matching-listener,face-send-places,listen,query,queryable|tests::direct_receive::"
    "wz-capi-coop|hook|-default,std,app-transport,face-send-places,group|tests::one_thread::group::"
    # The host's group in the same form: the joiner's tests run here; the engine's, which needs a
    # multicast route as its twin of `threads` does, Layer M runs with `--ignored` in this form.
    "wz-capi-coop|hook|-default,std,group-host|host_group::"
    # The host's serial links as every ABI composes them (`serial-host`): two sessions across a
    # wire of two pty pairs, and a pin pair refused. No other row builds the feature.
    "wz-capi-coop|hook|serial-host,listen,query,queryable|tests::host_serial::"
    # The host's FIFOs as every ABI composes them (`unixpipe-host`): two clients of one listener,
    # each over a pair of its own, and the request FIFO's mode. No other row builds the feature.
    "wz-capi-coop|hook|unixpipe-host,listen,query,queryable|tests::host_unixpipe::"
    # The default build less `key-matching-listener`, as the pico C ABI builds the engine: a matching
    # listener declared on a key is refused as not built, its sink let go of, while one on an
    # entity's filter is taken. No other row builds without it, so this one runs the refusal.
    "wz-capi-coop|hook|-default,std,threads|tests::entity_tables::a_build_without_key_listeners_refuses_one_as_not_built"
    # The same build is one without the outbound key gate (`outbound-key-canon`, a default of the
    # crate): a key a zenoh-pico peer's canonizer aborts on is declared and told as it is held
    # (`a_key_expression_no_link_could_carry_is_not_declared` reads the switch). NOT YET MEASURED.
    "wz-capi-coop|hook|-default,std,threads|tests::entity_tables::a_key_expression_no_link_could_carry_is_not_declared"
    # A `tls/` listener that tells the node's event log of a connection it dropped (`event-ring`): bytes
    # that are no handshake are dropped and the event follows (`tests/tls_provider.rs`, whose other
    # tests run as the row above runs them).
    "wz-capi-coop|hook|event-ring,tls-mbedtls|--test=tls_provider"
    # The `tls/` link sealed by rustls alone (`tls-rustls`): the channel a provider names when it
    # is not told one is rustls's, and an endpoint's own dial is found by its row (`tls::tests`).
    "wz-capi-coop|hook|tls-rustls|tls::tests::"
    # The `quic/` link on a host (`quic`, which takes `tls-rustls`): a config's material makes a
    # dial and a listener that meet, and a role it gives no material for is refused.
    "wz-capi-coop|hook|quic|quic::tests::"
    # Two sessions over the host's QUIC connections (`tests::host_quic`): over a link of datagrams
    # alone (`quic-datagram`, `rel=0`) puts cross both ways, one in fragments, and over the
    # streamed link, the CONTROL, the same.
    "wz-capi-coop|hook|quic-datagram,listen|tests::host_quic::"
    # The unicast transport a session's links offer (`tests::transport_mode`): the QoS one alone,
    # the lean one alone, and the two with the batch compression, each over the world's streams;
    # the modes a build does not carry are refused at the open in each.
    "wz-capi-coop|hook|connectivity,listen,transport-qos|tests::transport_mode::"
    "wz-capi-coop|hook|connectivity,listen,transport-lowlatency|tests::transport_mode::"
    "wz-capi-coop|hook|\
        connectivity,\
        listen,\
        transport-compression,\
        transport-lowlatency,\
        transport-qos\
        |tests::transport_mode::"
    # The batch compression (`transport-compression`): a link both ends of which offered it writes
    # each batch behind its header, and one whose ends did not both offer it runs bare.
    "wz-capi-coop|hook|connectivity,listen,transport-compression|tests::compression::"
    # A session opened under a routing namespace (`routing-namespace`): its declarations, puts,
    # gets, replies and tokens go under it and its keys read bare.
    "wz-capi-coop|hook|liveliness,query,queryable,routing-namespace|tests::namespace::"
    # The open plan a zenoh document makes (`open-plan`, which takes `retry-schedule` and
    # `transport-qos`): its retry schedules, transport, handshake bounds and endpoints, with the
    # keys of what the build does not carry refused by key; then the same with the namespace, the
    # lean transport and the compression carried, which the plan reads.
    "wz-capi-coop|hook|open-plan|open_plan::tests::"
    "wz-capi-coop|hook|\
        listen,\
        open-plan,\
        routing-namespace,\
        transport-compression,\
        transport-lowlatency\
        |open_plan::tests::"
    # The open plan with the interceptors carried (`interceptors`): a document's access control is
    # the session's, and a kind of traffic policy the engine does not run is refused by its key.
    "wz-capi-coop|hook|interceptors,open-plan|open_plan::tests::"
    # The open plan with the runtime admin space carried (`admin-space`): the statement reaches the
    # open, and the space's key, graphs and session rows (`admin_space::tests`).
    "wz-capi-coop|hook|admin-space,listen,open-plan|admin_space"
    # The open plan with the rate and size limits and the QoS overwrite carried: a document's
    # limits and overwrite are the session's.
    "wz-capi-coop|hook|access-downsampling,access-qos-overwrite,access-quota,open-plan|\
open_plan::tests::"
    # The keys a session names by a dictionary it shares with its peers (`tests::shared_key_ids::`,
    # 19), compiled with `shared-key-ids` beside `listen`, `query` and `queryable`, the four the
    # module's `cfg` names; the rest of the crate's tests are the leg above's. `liveliness` and
    # `liveliness-get` join so that the Interests of a liveliness subscriber and of a liveliness
    # get are held to the link's key-wire form too (one test each, compiled only with them).
    "wz-capi-coop|hook|listen,liveliness,liveliness-get,query,queryable,shared-key-ids|tests::shared_key_ids::"
    # The same build's write filter under the `fixed-keys` profile, whose deployments share a key
    # dictionary (`tests::filter_scope::`, the module path; the module asks `listen`).
    "wz-capi-coop|hook|listen,liveliness,liveliness-get,query,queryable,shared-key-ids|tests::filter_scope::"
    # An entity's set of links (`link-sets`, policy `entity-link-restriction`): the faces numbered
    # by how they came to be, the dial role's and each port's, and every put, declaration, replay,
    # retraction and get held to the set (`engine::link_sets::`, `tests::link_sets::`), compiled with
    # `listen`, `query` and `queryable`, which number a port's faces and walk a get's legs.
    "wz-capi-coop|hook|link-sets,listen,query,queryable|link_sets::"
    # The same with the groups a session joins (`group`, over the program's transport): the groups
    # numbered from slot 32 by their row and a set that reaches the groups whose slots it names
    # (`engine::link_sets::`), and a publish and a subscriber on slot 32 sent on the first group
    # alone (`tests::group::link_slots::`). The row above keeps the build without groups, whose
    # numbering has no slot past the faces'. One build for the two rows, the lane's: 20 and 2
    # passed in 32 s and 7 s through bx on a 32-core host, the build in the first (2026-12-03).
    "wz-capi-coop|lane|app-transport,group,link-sets,listen,query,queryable|link_sets::"
    "wz-capi-coop|lane|app-transport,group,link-sets,listen,query,queryable|tests::group::link_slots::"
    # The multicast groups a session joins (`tests::group::`), compiled with `group` beside
    # `app-transport`, whose links over a transport the program supplies are what the module's
    # members join their group over: two members learn each other by their JOINs, a put crosses
    # the group and a close leaves it, and a group the stack does not join fails the open.
    "wz-capi-coop|hook|app-transport,group|tests::group::"
    # The same module with the two ends of a query (`tests::group::asked::`, compiled with `query`
    # and `queryable`): a get of the group is answered by a member's queryable and ends with its
    # Final, and one asked while the group holds no member asks nobody.
    "wz-capi-coop|hook|app-transport,group,query,queryable|tests::group::"
    # And with `connectivity` (`tests::group::watched::`): each member is a multicast transport of
    # its own, which a watcher of the faces is told of as it comes and as it goes.
    "wz-capi-coop|hook|app-transport,group,connectivity|tests::group::"
    # And with `liveliness` (`tests::group::alive::`): a liveliness subscriber asks the group for
    # its members' tokens, which a member answers from the tokens its session holds. Each of the
    # four runs the module's own tests too, a JOIN asked between two beacons among them.
    "wz-capi-coop|hook|app-transport,group,liveliness|tests::group::"
    # And with `transport-stats`: a member's datagram is still read where it lies and its records
    # lent, each counted once against the member and in the session's `transport_stats`
    # (`tests::group::in_place::`), with the module's other tests, a get and its answer among them.
    # The second row adds the members' keyexprs read member by member.
    "wz-capi-coop|hook|app-transport,group,query,queryable,transport-stats|tests::group::"
    "wz-capi-coop|hook|app-transport,group,multicast-declarations,query,queryable,transport-stats|tests::group::"
    # A reply a group's full socket had no room for is dropped and charged to the transport's
    # `tx.n_dropped`, as the tokio engine's group counts it. The test is a full group's socket's
    # (`tests::group_congested::`), a module beside `tests::group::` that the rows above do not
    # reach, and the one test of it that `transport-stats` compiles; over the first row's build.
    # NOT YET MEASURED.
    "wz-capi-coop|hook|app-transport,group,query,queryable,transport-stats|\
tests::group_congested::replies_the_full_socket_has_no_room_for_are_the_transports_drops"
    # The same module without the group send socket's hold (`multicast-send-hold`, a default of
    # the crate), as the zenoh-pico preset builds the engine: a put on a full socket waits inside
    # its send until the socket takes its frame, and each reply it has no room for is a drop. The
    # crate's other defaults are named, so the hold is the one switch the row leaves out.
    # NOT YET MEASURED.
    "wz-capi-coop|hook|-default,std,key-matching-listener,threads,tx-expiry-run,\
tx-fragment-credit,tx-held-wait,dial-in-flight,dial-address-reader,\
handshake-regions,multicast-locator-keys,query-replies-with-final,accept-cookie,face-send-places,\
engine-rows,app-transport,group,transport-stats|tests::group_congested::"
    # The session's one reader (`concurrent-reads` off, a default of the crate), as the zenoh-pico
    # preset builds the engine: a read beside the reader reads nothing and no read leads another. The
    # reader's seat itself (`engine::seat::tests::`), and the read task's tests on a host's links,
    # the program's read beside the task among them (`tests::listen_host::`). The crate's other
    # defaults are named, so the switch is the one the rows leave out. A build of one thread marks
    # the seat with a flag, which the first row reads without `threads`.
    "wz-capi-coop|hook|-default,std|engine::seat::tests::"
    "wz-capi-coop|hook|-default,std,threads|engine::seat::tests::"
    "wz-capi-coop|hook|-default,std,key-matching-listener,threads,tx-expiry-run,\
tx-fragment-credit,tx-held-wait,dial-in-flight,dial-address-reader,\
handshake-regions,ext-body-rules,scouting-ext-read-past,outbound-key-canon,multicast-locator-keys,\
query-replies-with-final,multicast-send-hold,accept-cookie,face-send-places,reassembly-router,engine-rows,\
listen,query,queryable|tests::listen_host::"
    # And with the lent-only receive the C library's final build selects (the session core's
    # `rx-lent-only`): a member's datagram is read where it lies and its records lent, its
    # declarations scoped by the member and its departure's retractions lent, and no table is handed
    # an owned record.
    "wz-capi-coop|hook|app-transport,group,wz-session-core/rx-lent-only|tests::group::"
    # And with the members' keyexprs read member by member (`multicast-declarations`,
    # `tests::group::member_keyexprs::`): two members that declare one keyexpr id for two keys each
    # put on, and declare a subscriber on, the key that member declared, and one that leaves takes
    # its keyexprs with it. The group still reads its records where the datagram lies, each under
    # its member's tag, so the module's other tests, a get and its answer among them, run there too.
    "wz-capi-coop|hook|app-transport,group,multicast-declarations,query,queryable|tests::group::"
    # The engine's own tests of a group, each in a build a row above makes: a member's departure
    # told once, the member that stood as its group's session ended among them, and every reader
    # of the members reading them in the order they came, each a peer row of the group's face
    # (`tests::group::watched::`, `connectivity`; the members are read off those rows, so the
    # member table and the member key these rows named before are gone); the receive buffer each
    # group is lent (`group`); and the
    # aliases of every member a group's face holds, in the pool and in the face's set
    # (`multicast-declarations`). The one a record still reads in, kept past its return, is the
    # session core's round's (`round::tests::`), which that crate runs over its default `alloc`,
    # named here so the leg refuses to run nothing.
    "wz-capi-coop|hook|app-transport,group,connectivity|\
tests::group::watched::each_members_departure_is_told_once"
    "wz-capi-coop|hook|app-transport,group,connectivity|\
tests::group::watched::every_reader_reads_the_members_in_the_order_they_came"
    "wz-capi-coop|hook|app-transport,group|tests::arena::a_session_that_joins_groups_is_lent_a_receive_buffer_for_each"
    "wz-session-core|hook|alloc|round::tests::a_given_back_group_buffer_is_kept_while_a_record_reads_in_it"
    # Every capability's policy admits `on` exactly where the build carries its code: the build
    # that carries them all, beside the default build, whose capability policies admit `off` alone.
    "wz-session-core|hook|\
        policy-selection,carries-multicast-declarations,carries-local-subscriber,\
        carries-local-queryable,carries-advanced-source-retention,carries-advanced-node-clock,\
        carries-advanced-time-grammar,carries-advanced-miss-self-retract,\
        carries-scout-group-socket,carries-scout-rx-verdicts,carries-scout-wildcard-ask,\
        carries-scouting-ext-read-past,\
        carries-tx-fragment-credit,carries-tx-held-wait,\
        carries-dial-in-flight,carries-dial-address-reader,carries-interest-future,\
        carries-interest-answer,carries-query-replies-with-final,carries-multicast-send-hold,\
        carries-link-admission,carries-handshake-regions,carries-ext-body-rules,\
        carries-outbound-key-canon,carries-listen-in-background,carries-accept-pending-close|\
policy::tests::a_capabilitys_policy_admits_on_only_where_the_build_carries_it"
    # A session of an ABI that stands in for an original opens at that original's own value of a
    # policy where the build's domain holds it, as a build that selects policies does.
    "wz-session-core|hook|policy-selection|\
policy::tests::a_session_of_an_original_opens_at_that_originals_own_values"
    # The process's one snapshot of its runtime limits (`process-runtime`): stated before its first
    # machine, refused after, and agreed with by an open (`process_limits::snapshot::`).
    "wz-session-core|hook|process-runtime|process_limits::snapshot::"
    # Decision D17: a sealed lifecycle command judged at both profiles' in-band entry points,
    # through a link that proved only a router no grant names (the heap queries and the fixed
    # node's verbs), and the verifier's echo after a start.
    "wz-session-core|hook|sealed-commands,session-unicast,session-close-ingress,secure-channel|lifecycle_query::tests::sealed::"
    # The entry points' own reading of a sealed command (`sealed_command::`): a sealed write held to
    # the value it carries before the monitor is asked, a test only `sealed-commands` compiles. The
    # build of the row above, on the module path.
    "wz-session-core|hook|sealed-commands,session-unicast,session-close-ingress,secure-channel|sealed_command::"
    "wz-session-mcu|hook|sealed-commands,alloc,adminspace-fixed,session-slot,lifecycle-close|admin_fixed::sealed_tests::"
    # The fixed verifier's slots, one for each commander an image's lists name, however many lists
    # name it (`admin_fixed::distinct_commander_tests`, `sealed-commands`). The build of the row
    # above, on that module.
    "wz-session-mcu|hook|sealed-commands,alloc,adminspace-fixed,session-slot,lifecycle-close|\
admin_fixed::distinct_commander_tests::"
    "wz-capi-coop|hook|app-transport,group,multicast-declarations,query,queryable|tests::arena::a_groups_face_counts_every_members_aliases_in_the_pool"
    "wz-capi-coop|hook|app-transport,group,multicast-declarations,query,queryable|engine::registry::tests::a_groups_face_holds_its_members_aliases_and_the_next_face_one_peers"
    # The tests of a group in the form whose read steps each face's link session itself
    # (`direct`), compiled in every build of the tests, the one-lock form's among them: the
    # engine's own module of a group (`engine::group::`: the receive half split out of a group's transport and the read
    # that waits in it to its deadline, a group's place in the session and its row, the wake a wait
    # on the group alone is answered in, and the replies queued behind a held place), the size of a
    # group row's send part (`engine::direct::parts_size_tests::`), the runtime of a read that steps
    # each group itself (`tests::direct_runtime::`), and the room a put behind a send on a group's
    # row is judged by (`engine::sending_on_tests::`). Each filter but the last is its module path,
    # so a test added there under `group` is claimed. Over the build of the `app-transport,group`
    # rows above; the three new filters ran 26, 2 and 3 passed through bx (2026-12-03).
    "wz-capi-coop|hook|app-transport,group|engine::group::"
    "wz-capi-coop|hook|app-transport,group|engine::direct::parts_size_tests::"
    "wz-capi-coop|hook|app-transport,group|tests::direct_runtime::"
    "wz-capi-coop|hook|app-transport,group|\
engine::sending_on_tests::a_droppable_put_is_judged_on_each_group_row_alone"
    # Each face's router keyed by its peer where a face may be a group's (`tests::face_routers::`,
    # a module of the form with no round that `listen` builds, its test of a group's face compiled
    # with `group` too): no row above builds `listen` beside `group` outside the round's form.
    # A build of its own, so the lane's: 6 passed in 21 s through bx on a 32-core host, the
    # build included (2026-12-03).
    "wz-capi-coop|lane|app-transport,group,listen|tests::face_routers::"
    # The node's message reading (`resource-snapshot`): what a link received, and what a group
    # received, kept across a join again and the close. One build for both rows.
    "wz-capi-coop|hook|app-transport,group,resource-snapshot|tests::congestion::the_sessions_message_reading_counts_what_its_link_received"
    "wz-capi-coop|hook|app-transport,group,resource-snapshot|tests::group::what_a_group_received_stays_in_the_message_reading_across_a_join_again_and_the_close"
    # A listener over the program's transport opened at the build's limits (`tests::app_listen::`,
    # compiled with `app-transport` and `listen`), and the program's links of the count the
    # session's lock takes, a stack the engine opens over (`form::tests::`). One build.
    "wz-capi-coop|hook|app-transport,listen|tests::app_listen::"
    "wz-capi-coop|hook|app-transport,listen|form::tests::a_stack_of_the_session_locks_count_is_an_engines_stack"
    # The groups joined on the host's own sockets (`host_group::`, compiled with `group-host`):
    # only a `udp/` endpoint that names a multicast group is joined, and the session's two link
    # policies reach its sockets. The group a real host joins is `#[ignore]`d and Layer M's.
    "wz-capi-coop|hook|group-host|host_group::"
    # The same module where two groups of a session may share a port (`group-shared-port`): the
    # joiner tells their datagrams apart where the host tells where each was sent. The two groups
    # a real host joins on one port are `#[ignore]`d and Layer M's.
    "wz-capi-coop|hook|group-host,group-shared-port|host_group::"
    # The same module with the `reth/` groups beside them (`raweth`, which re-exports the
    # joiner the pico ABI wraps the host's groups in): a `reth/` group is opened on a raw packet
    # socket and a `udp/` group still on the host's UDP sockets. The interface named is one no
    # host has, so the refusal is the kernel's with `CAP_NET_RAW` or without.
    "wz-capi-coop|hook|raweth|host_group::"
    # The word of a clock the program moves, which ends a read's wait (`clock_moves_tests::`, 2,
    # compiled with `time-base`): a wait for the next dial ends at the word, and the word joins a
    # wait on links and makes none where there was none.
    "wz-capi-coop|hook|time-base|clock_moves_tests::"
    # The session's clock and word over a time base the program supplies (`time_base::tests::`,
    # 3, compiled with `time-base`): the clock reads the program's time, the word is the session's
    # hold of it, and the word wakes the one watch the session keeps.
    "wz-capi-coop|hook|time-base|time_base::tests::"
    # The session's node clock the open builds from its config's ask and keeps in the engine's place
    # (`node-clock`, which gates `NodeClockAsk` and `CoopEngine::node_clock`): an ask stamps over
    # the session's zid and one clock, a config that asks for none leaves a clock that stamps
    # nothing, and a bound the build does not allow opens nothing. One build for the two tests.
    "wz-capi-coop|hook|node-clock|tests::the_open_builds_the_node_clock_its_config_asks_for_over_the_sessions_zid"
    "wz-capi-coop|hook|node-clock|tests::an_open_whose_clock_bound_is_refused_opens_nothing"
    # A document's `timestamping` made into the config's clock ask by the plan read for this engine
    # (`timestamping`, which turns on the clock that stamps; `open-plan` reads the document): the
    # roles it enables and the limits the plan resolved, and zenoh's default map when it states none.
    "wz-capi-coop|hook|open-plan,timestamping|open_plan::tests::a_documents_timestamping_is_the_clock_ask"
    # A bare Put the session receives, stamped off its node clock where the clock stamps for the
    # session's role and handed as it came where it does not (`stamp-received`).
    "wz-capi-coop|hook|stamp-received|tests::timestamps::a_bare_put_received_is_stamped_where_the_sessions_role_stamps"
    # The advanced publishers' and subscribers' places in the session's arena and the ring their
    # caches keep their samples in (`advanced`, which turns on `advanced-cache`): a plan with every
    # row lays out their places and the ring beside the key arena (`tests::arena::`), and an open
    # keeps a zeroed ring of its own (`tests::an_open_keeps_a_zeroed_ring_of_its_own_for_its_caches`).
    # One build for the two rows.
    "wz-capi-coop|hook|advanced|tests::arena::"
    "wz-capi-coop|hook|advanced|tests::an_open_keeps_a_zeroed_ring_of_its_own_for_its_caches"
    # The arena's own claim of that ring's span, as the table it was lent from lent it, in the same
    # build (`arena::tests::`, compiled with `advanced-cache`).
    "wz-capi-coop|hook|advanced|arena::tests::the_caches_span_is_claimed_as_its_table_lent_it"
    # The extension listener rows an advanced session holds of its own (`advanced`, which names the
    # port's `ext-listeners`): a fixed table written in place at the open, which grows by no block
    # and is the session's own (`tests::an_advanced_session_holds_a_fixed_table_of_listener_rows_`).
    "wz-capi-coop|hook|advanced|tests::an_advanced_session_holds_a_fixed_table_of_listener_rows_of_its_own"
    # The declaration watch (`decl_watch`, compiled with `remote-declaration-watch` or
    # `declarations-synced-event`): the router's declarations told to the watches of their kind,
    # what it held told first to a watch that came after, the end of its initial declarations told
    # once, and a watch undeclared or a session closed letting go of its sink; `liveliness` joins
    # for the watch of tokens. Without either feature the first row runs the refusal by name. Two
    # rows, one per module path (the engine's own and the host tests'), so a test added to either
    # module is claimed and a test merely named alike is not.
    "wz-capi-coop|hook|declarations-synced-event,liveliness,remote-declaration-watch|engine::decl_watch::"
    "wz-capi-coop|hook|declarations-synced-event,liveliness,remote-declaration-watch|tests::decl_watch::"
    # The engine's own module again with the queryables' plane and the plan laid out at the open
    # (`query`, `queryable`, `runtime-plan`): a link's event held for the watches of its kind
    # and none of a group's, and the observers going into and out of the application tables an
    # arena lent. The row above keeps the build without the plane, whose refusal it runs.
    "wz-capi-coop|hook|declarations-synced-event,liveliness,query,queryable,remote-declaration-watch,runtime-plan|engine::decl_watch::"
    # The receive in place on the cooperative engine (`tests::in_place::`, 2; the engine's one
    # receive): a Push and a get's reply read where the link's buffer holds them reach the
    # subscriber and the get. `query` is the get's.
    "wz-capi-coop|hook|query|tests::in_place::"
    # The same with the lent-only receive the C library's final build selects (the session core's
    # `rx-lent-only`): what the engine's links carry is delivered lent, with no owned projection to
    # fall back on.
    "wz-capi-coop|hook|query,wz-session-core/rx-lent-only|tests::in_place::"
    # The crate's whole suite in the C library's final receive and send (the session core's
    # `rx-lent-only` with `tx-lend-only`): the router stand-in lends its links send slots, so a
    # lend-only session answers it; 130 passed on a build host (2026-11-23).
    "wz-capi-coop|hook|wz-session-core/rx-lent-only,tx-lend-only|"
    # The engine whose tables take their memory at their first row (`tables-on-use`), each build's
    # whole suite: the form changes what every table of the session is made of, and its tests lie
    # in the modules of those tables (the region that holds the session's key budget, the registry
    # counted at the open with no row taken, the rows made at their first use, the lodging and the
    # arena's places) and in `tests::on_use::`, a session that counts a declaration's key against
    # its budget and receives what its subscriber is pushed. The suite is written for both forms
    # (`wz_on_use` / `not(wz_on_use)` on what differs), so the whole crate is what covers the form
    # by construction. Once with the crate's defaults, whose build answers no query, so the face's
    # Finals are counted none; once with the planes of a query and of the liveliness, whose counted
    # tables the registry and the session's own gets make. Not measured on a build host yet.
    "wz-capi-coop|hook|tables-on-use|"
    # What the peers add grows past the build's rows (`grow-with-peers`): chains to the session's
    # message bound, so the arena lays out no reassembly table (`tests::arena::`), and a group's
    # members let go of for a gap kept as many as its member table holds
    # (`engine::group::gap_asks_tests::the_kept_members_grow_with_the_member_table`).
    "wz-capi-coop|hook|grow-with-peers|tests::arena::"
    "wz-capi-coop|hook|grow-with-peers,group|engine::group::gap_asks_tests::the_kept_members_grow_with_the_member_table"
    # The read task as a team of threads that lead and follow each other (`read-team`, the zenoh-c
    # preset's), on a listening session that answers queries, as `tests::listen_host` is built:
    # two peers' callbacks at once, each peer's order, the stop and the start of the team, a
    # callback's refusal on any thread of it (every name holds `team`), and the seat's count of
    # the readers waiting for it.
    "wz-capi-coop|hook|listen,query,queryable,read-team|team"
    "wz-capi-coop|hook|listen,query,queryable,read-team|engine::seat::tests::"
    # The whole of `tests::listen_host` in the team's form, as it ships in the zenoh-c preset: the
    # passes on the kept set and a round trip's cost hold there too, and a thread of the team that
    # watches the face it stepped gives it back at its due, the stop and the close. The watches'
    # own record of who watches and who recalls is `engine::watch`.
    "wz-capi-coop|hook|listen,query,queryable,read-team|tests::listen_host::"
    "wz-capi-coop|hook|listen,query,queryable,read-team|engine::watch::"
    # The same team in the one-lock form, which keeps the read correct and steps no face in
    # parallel: two peers' callbacks in turn, both heard.
    "wz-capi-coop|hook|@env:WZ_COOP_VALUE_LOCKS=off,listen,query,queryable,read-team|in_the_one_lock_form_a_read_team"
    "wz-capi-coop|hook|liveliness,liveliness-get,local-queryable,query,queryable,tables-on-use|"
    # A build that names both `tables-on-use` and `runtime-plan` takes its tables' memory on use,
    # their counts laid out from its config (the crate's build script, `TablePolicy`), whatever
    # faces it takes beside its dial role's: its suite holds the test that reads its row policy and
    # its moment (`form_precedence_tests::`) and the on-use tests over the plan laid out from the
    # config. Not measured on a build host yet.
    "wz-capi-coop|hook|runtime-plan,tables-on-use|"
    # The same in a session that takes faces beside its dial role's (`listen`, whose tables are
    # lent from the arena whatever lays its plan out), with the liveliness that owes a departed face's tokens: the registry's
    # faces added, removed and given back with their sets counted as each first comes, the tokens of
    # the faces that went owed as a relation that bounds the faces admitted, the plan that lays out
    # no row of the faces' sets, their index or the tokens owed, each face's read slot made at its
    # place's first face (`once_rows`), and a listener's link past its faces
    # (`tests::on_use_listen::`). Not measured on a build host yet.
    "wz-capi-coop|hook|liveliness,listen,tables-on-use|"
    # The same where the session's links ask its admission (`link-admission`, which turns
    # `listen` on): the admission held in an allocation of its own, apart from the arena, which the
    # crate's all-features build compiles and no other on-use leg does. Not measured on a build
    # host yet.
    "wz-capi-coop|hook|link-admission,tables-on-use|"
    # The same tables on use beside the planes no on-use row above names: the ring of the advanced
    # publishers' caches, taken zeroed at its first use (`engine::cache_ring::`, `advanced`), a
    # group's face that counts every member's aliases (`engine::registry::counted::`,
    # `multicast-declarations`), and the plans of a session that joins groups and of one that
    # listens on a `udp/` port, each sized with no row laid out (`tests::arena::`, `group` and
    # `udp-listen`). One build for the three rows, the lane's; each filter is its module path.
    # 1, 4 and 49 passed in 19 s, 69 s and 20 s through bx on a 32-core host (2026-12-03).
    "wz-capi-coop|lane|advanced,app-transport,group,multicast-declarations,tables-on-use,udp-listen|\
engine::cache_ring::"
    "wz-capi-coop|lane|advanced,app-transport,group,multicast-declarations,tables-on-use,udp-listen|\
engine::registry::counted::"
    "wz-capi-coop|lane|advanced,app-transport,group,multicast-declarations,tables-on-use,udp-listen|\
tests::arena::"
    # The same tables on use in the form that keeps the round (`WZ_COOP_VALUE_LOCKS=off`, rows
    # below): the one build of a session that listens and keeps the publishes a held session
    # dropped for its other faces, whose table is then its own, counted at the open and taken as
    # publishes are kept, with no row of the arena. No other leg compiles that table on use; the
    # plan's tests read it (`tests::arena::`). Scope `lane`: not measured on a build host yet.
    "wz-capi-coop|lane|@env:WZ_COOP_VALUE_LOCKS=off,listen,tables-on-use|tests::arena::"
    # The crate's whole suite in the build form the C library ships: a domain of
    # `declaration-sync-pacing` without `on`, where a link is told the session's declarations in
    # one lap when it comes up and the engine holds no code of paced turns
    # (`ReplayPacing::REACHABLE`). The default test build reaches a pace, so only this leg runs
    # the lap, the refusal of a stated pace, and every reconnect and redeclare test over the lap.
    # Scope `lane`: the environment builds the session core and every crate over it again; its
    # seconds are not measured on a build host yet.
    "wz-capi-coop|lane|@env:WZ_POLICY_DECLARATION_SYNC_PACING_ALLOWS_ON=off|"
    # The constant that form is chosen by, in the same environment: no snapshot of it selects
    # `on`, and `ReplayPacing::REACHABLE` says so (`replay_pacing::`).
    "wz-session-core|lane|@env:WZ_POLICY_DECLARATION_SYNC_PACING_ALLOWS_ON=off|replay_pacing::"
    # The crate in the form of a `threads` image with no host lock: the environment withholds the
    # value locks a host would give (`WZ_COOP_VALUE_LOCKS=off`, the crate's build script), so the
    # read task steps each link under the session's one lock (`wz_one_lock`) and a link's values
    # stay under it. No feature reaches that form, since `std`, which the tests need, is what gives
    # the locks; without these rows no host build compiles the one-lock form or its tests
    # (`tests::one_lock::`). The features are those its tests are written under: a group's
    # buffers, the stacks of several links, tokens, a get's legs and the session's own subscribers,
    # over the defaults, whose `threads` the form is made of (a build without it has no read
    # task): each row compiles every test the one-lock form with `threads` builds. The first row
    # runs the one-lock tests before a push; the second the whole suite in that form, scope
    # `lane`: its seconds are not measured on a build host yet.
    "wz-capi-coop|hook|@env:WZ_COOP_VALUE_LOCKS=off,app-transport,group,listen,liveliness,local-subscriber,query,queryable|tests::one_lock::"
    "wz-capi-coop|lane|@env:WZ_COOP_VALUE_LOCKS=off,app-transport,group,listen,liveliness,local-subscriber,query,queryable|"
    # The engine in a build that keeps no process table of engines (`engine-rows` off, which the
    # defaults turn on): `tests/no_engine_rows.rs` is `#![cfg(not(feature = "engine-rows"))]`, so no
    # default or named build above compiles it. The smallest build that opens an engine on the
    # host: no defaults, `std` for the host's lock. Scope `lane`: its seconds are not measured yet.
    "wz-capi-coop|lane|-default,std|--test=no_engine_rows"
    # The crate over the host's own calls (`host-sys`: the port's `os-sys`, and the runtime's
    # critical sections taking no lock, `single-context`), the form the pico ABI's `os-host`
    # library runs in without `std`. Each value's lock is the host's one word (`wz-host-sync`) in
    # every host build; beside `std`, which the tests need, the session's lock keeps its mark
    # against a wait on a face, which `tests::face_order::` reads (2; the second is built with
    # `threads`, a default). The first row runs that module before a push; the second the whole
    # suite over those calls, the tests the default build runs, scope `lane`: its seconds are not
    # measured on a build host yet.
    "wz-capi-coop|hook|host-sys|tests::face_order::"
    "wz-capi-coop|lane|host-sys|"
    # The program's hold of every link's transmit admission (`transmit-hold`): the tests of
    # `tests::transmit_hold::` that only a `threads` build without the round compiles
    # (`wz_transmit_hold`), the form of the defaults; a build without it runs the refusal there.
    "wz-capi-coop|hook|transmit-hold|tests::transmit_hold::"
    # The process's table of engines grown on the host's pages (`host-pages`): a table that grows
    # with nothing of the allocator (`engine::reach::tests::`), and an open refused at its dials
    # that leaves nothing of the heap held (`tests::redial_heap::`). One build for the two rows.
    "wz-capi-coop|hook|host-pages|engine::reach::tests::"
    "wz-capi-coop|hook|host-pages|tests::redial_heap::"
    # What a link states apart from the session's (`link-settings`): an origin past the session's
    # ring is refused at the open, before anything is dialled (`tests::redial_heap::`).
    "wz-capi-coop|hook|link-settings|tests::redial_heap::"
    # The keep-alives of a session sent beside its read (`lease-beside-read`,
    # `CoopEngine::lease_turn`), whose module only that feature compiles (`tests::lease_turn::`):
    # a turn with no read sends each silent tick's KeepAlive, and a session that leaves them to
    # its read refuses the turn.
    "wz-capi-coop|hook|lease-beside-read,open-plan|tests::lease_turn::"
    # Links that run the RSA identity (`auth-pubkey`), alone and beside a password (`auth-usrpwd`).
    "wz-capi-coop|hook|auth-pubkey,auth-usrpwd,connectivity,listen|tests::rsa_identity::"
    # Links that run the multilink extension (`transport-multilink`) with a peer that does or not.
    "wz-capi-coop|hook|connectivity,listen,transport-multilink|tests::multilink_offer::"
    # A second link to a peer a face is up to joins that face, or is refused with why.
    "wz-capi-coop|hook|connectivity,listen,transport-multilink|tests::multilink_join::"
    # The same where each end admits its links (`link-admission`): a second link that ran the
    # extension is the join's, not the admission's.
    "wz-capi-coop|hook|connectivity,link-admission,listen,transport-multilink|tests::multilink_join::"
    # The same with the band an endpoint states (`session-extqos`): a send at a priority rides
    # the link whose settled band holds it, both ways.
    "wz-capi-coop|hook|connectivity,listen,session-extqos,transport-multilink|tests::multilink_join::"
    # The access control of a session's faces (`interceptors`): a put the ingress rules deny is
    # handed nowhere, a rule naming a peer governs that peer's face alone, a put the egress rules
    # deny leaves nothing on the link, and a key declared before the link is up is read by its gate.
    "wz-capi-coop|hook|connectivity,interceptors,listen|tests::access_rules::"
    # A get and a liveliness get the egress rules deny (`interceptors`, `liveliness-get`) end at
    # once with no reply, as a refused request is answered by its Final.
    "wz-capi-coop|hook|connectivity,interceptors,listen,liveliness-get|\
tests::access_rules::refused_asks::"
    # The rate and size limits and the QoS overwrite of a session's traffic policy
    # (`access-downsampling`, `access-quota`, `access-qos-overwrite`): each face and each link
    # limited on its own, a limit naming another link protocol leaving the face unlimited, a put
    # above a size limit refused both ways, and a put the overwrite governs heard on its band.
    "wz-capi-coop|hook|access-downsampling,access-qos-overwrite,access-quota,connectivity,listen|\
tests::traffic_rules::"
    # Links that negotiate shared memory (`transport-shm`) with a peer that does or not, a buffer
    # put to such a peer or another, the session's own subscriber handed the buffer, and the
    # document's key that turns it on.
    "wz-capi-coop|hook|connectivity,listen,transport-shm|tests::shared_memory::"
    "wz-capi-coop|hook|local-subscriber,transport-shm|tests::local::a_buffer_put_to_the_sessions_own_subscriber_is_handed_as_the_buffer"
    # The same buffer put by passes of an admission retry, a get whose value is one, to a peer, to
    # the session's own queryable and on a group of shared memory.
    "wz-capi-coop|hook|admission-retry,connectivity,listen,transport-shm|tests::shared_memory::a_buffer_put_by_passes_of_a_retry_goes_as_its_descriptor_where_the_peer_reads_it"
    "wz-capi-coop|hook|connectivity,listen,query,queryable,transport-shm|tests::shared_memory::a_get_whose_value_is_a_buffer_goes_with_its_descriptor_where_the_peer_reads_it"
    "wz-capi-coop|hook|local-queryable,transport-shm|tests::local_query::a_get_whose_value_is_a_buffer_hands_the_sessions_own_queryable_the_buffer"
    "wz-capi-coop|hook|app-transport,group,query,queryable,threads,transport-shm|tests::group::shared_memory::"
    # A group of shared memory in a build that asks no query: its puts go as their descriptor, and
    # the group's send part keeps nothing only a query's send reads (`GroupPush::is_shm`).
    "wz-capi-coop|hook|app-transport,group,transport-shm|tests::group::shared_memory::"
    "wz-capi-coop|hook|open-plan,transport-shm|open_plan::tests::the_documents_shared_memory_is_the_sessions"
    # The closed key set a session asks its declarations of (`key-set-closed`,
    # `CoopEngine::hold_key_set`), whose module only that feature compiles (`tests::key_set::`).
    "wz-capi-coop|hook|key-set-closed|tests::key_set::"
    # What a connectivity reader is told of one link (`link-facts`): two ends over loopback, each
    # stepped by its read task (`tests::link_facts::`, which the listening end needs `listen` for).
    "wz-capi-coop|hook|link-facts,listen|tests::link_facts::"
    # The same two ends over loopback, each stepped by its read task on a thread of its own
    # (`tests::link_facts_host::`, which a default's `threads` compiles). Same build as above.
    "wz-capi-coop|hook|link-facts,listen|tests::link_facts_host::"
    # Where a liveliness token stands with its peers under link sets (`engine::replay::tests::`,
    # whose told-places test needs `link-sets` and `liveliness`). The filter is the module path.
    "wz-capi-coop|hook|link-sets,liveliness|engine::replay::tests::"
    # A get addressed to one node (`get-to-peer`): the get asked in the listener's simulated world
    # (`tests::get_target::`, with `local-queryable` so the test of the session's own queryable is
    # built), the reach of an addressed get (`engine::filter_scope::query_tests::`), and the
    # refusals of a stated get that read the feature (`link_sets::`, the engine's and the tests').
    # One build for the three rows.
    "wz-capi-coop|hook|get-to-peer,listen,local-queryable,query,queryable|tests::get_target::"
    "wz-capi-coop|hook|get-to-peer,listen,local-queryable,query,queryable|engine::filter_scope::query_tests::"
    "wz-capi-coop|hook|get-to-peer,listen,local-queryable,query,queryable|link_sets::"
    # Each message names its link's peer (`link-peer`), in the listener's simulated world
    # (`tests::link_peer::`, with `local-queryable` as above).
    "wz-capi-coop|hook|link-peer,listen,local-queryable,query,queryable|tests::link_peer::"
    # A publish addressed to one node (`publish-target`): the reach of an addressed write and of a
    # filter's addressed row (`engine::filter_scope::tests::`), and a target the build sends where a
    # build without it refuses one (`engine::link_sets::target_tests::`). One build for the two.
    "wz-capi-coop|hook|publish-target|engine::filter_scope::tests::"
    "wz-capi-coop|hook|publish-target|engine::link_sets::target_tests::"
    # A publish that states a bounded retry (`admission-retry`), carried out where each face's legs
    # are sent apart (`listen` beside the default `threads`, `wz_face_places`): the retried
    # publishes of `tests::congestion::stalled_link::retried::`, and the retry a session carries
    # out passing its statements (`engine::link_sets::publish_refusals::`). One build for the two.
    "wz-capi-coop|hook|admission-retry,listen|tests::congestion::stalled_link::retried::"
    # The same retry under an egress rate limit (`access-downsampling`): a message offered on
    # several passes is asked of the limit once.
    "wz-capi-coop|hook|access-downsampling,admission-retry,listen|\
tests::congestion::stalled_link::retried::a_retried_publish_is_asked_of_its_rate_limit_once"
    "wz-capi-coop|hook|admission-retry,listen|engine::link_sets::publish_refusals::"
    # A write filter answered link by link (`filter-links`) and the set of an entity and of a write
    # filter read back off its row (`set-reads`), each over the `link-sets` it turns on: each build
    # runs the test of its own feature and the refusal of the other's (`tests::link_sets::`), with
    # the engine's tests of its sets (`engine::link_sets::`).
    "wz-capi-coop|hook|filter-links|link_sets::"
    "wz-capi-coop|hook|set-reads|link_sets::"
    # The host's locks in their form of one thread (`wz-host-sync`'s `one-thread`): a lock a flag, a
    # second take on its holder failing a debug build, a condition variable no notification
    # reaches and whose timed wait sleeps out its deadline, and a spawn refused: the module that
    # holds them (`tests::one_thread::`); the tests that start threads are left out of the build.
    "wz-host-sync|hook|one-thread|tests::one_thread::"
    # The pico ABI's single-threaded arm stated (`single-thread`), as the release client is built:
    # the feature reaches the host's locks, so a thread the library would start is refused. One
    # test, so the build's one-thread locks are never shared by the harness's threads. Scope
    # `lane`: its seconds are not measured on a build host yet.
    "wz-capi-pico|lane|-default,os-host,link-udp,single-thread|os::tests::the_single_threaded_arm_starts_no_thread_of_the_host"
    # wz's own doors of the pico ABI that are off by default, each built with its feature beside the
    # defaults and filtered on the module of its door, which only that feature compiles, so a test
    # added there is run without touching its row: `encoding-parts` (an encoding read as its id,
    # its text and its schema), `get-options` (how a get ended, told to the program, `get_end::`),
    # `key-set-closed` (the closed key set a config states, and the sessions it opens),
    # `link-peer` (the node at the far end of each message's link), `locality-check` (the two
    # predicates of a locality, `locality::`), `open-declared` (a session opened and closed with
    # its declarations), `publication-options` (what one write states beside upstream's options,
    # `publication::`), `publisher-settings` (a live publisher's settings, read and changed) and
    # `transmit-hold` (the hold of every link's transmit admission). `testing-doors`, wz's test
    # doors (`zext_testing.h`) without the engine's hold: the door there, answering unsupported.
    "wz-capi-pico|hook|encoding-parts|encoding_parts::"
    "wz-capi-pico|hook|get-options|get_end::"
    "wz-capi-pico|hook|key-set-closed|key_set::"
    "wz-capi-pico|hook|link-peer|link_peer::"
    "wz-capi-pico|hook|locality-check|locality::"
    "wz-capi-pico|hook|open-declared|open_declared::"
    "wz-capi-pico|hook|publication-options|publication::"
    "wz-capi-pico|hook|publisher-settings|publisher_settings::"
    "wz-capi-pico|hook|testing-doors|transmit_hold::"
    "wz-capi-pico|hook|transmit-hold|transmit_hold::"
    # Where a liveliness token stands with the peers of its links (`token-state`): with
    # `switch-doors`, the sets the sessions of `token_state::tests::sessions` declare on.
    "wz-capi-pico|hook|switch-doors,token-state|token_state::"
    # Which end opened each link and whether its declarations are synced (`link-facts`): the doors'
    # unit tests with those over the program's transport (`app-transport`, `world_tests`), and the
    # integration file over loopback, which the target `it` builds with `object-pool`. One build
    # for the two rows.
    "wz-capi-pico|hook|app-transport,link-facts,object-pool|link_facts::"
    "wz-capi-pico|hook|app-transport,link-facts,object-pool|files::link_facts_doors::"
    # What one link is opened with apart from the session's (`link-settings`): the door's unit
    # tests and the integration file that reads it on the wire (`files::link_settings::`), each
    # with the program's transport (`app-transport`) its stack and group tests need, and the
    # target `it` built with `object-pool`. The one filter names both.
    "wz-capi-pico|hook|app-transport,link-settings,object-pool|link_settings::"
    # What a hosted OS tells a node about its network, and the multicast sockets built from it,
    # which the tokio runtime and the cooperative host both open. The `#iface=` honor (the v4 and
    # v6 interface selectors and the tests that read them off the loopback) is compiled only with
    # `locator-iface`. MEASURED: 32 passed with default features, 41 with it, under 1 s.
    "wz-host-net|hook|locator-iface|"
    # The host's multicast sockets without `std`, which the cooperative engine scouts and joins a
    # group on in either form of the pico library (`host-multicast`): the interface table read on
    # tables made for it and on the host's, the group's keys resolved before any socket, a sender
    # bound and pinned as its keys say, the group transport's room and input over loopback, and a
    # scouting window's sockets asking, reading and waiting.
    "wz-runtime-posix|hook|host-multicast|"
    # The same with the group socket that asks where no other member can (`scout-group-socket`):
    # a scouting window's group plan and the group socket's ask (`multicast::tests`,
    # `scouting::tests`), which only that feature compiles. The whole crate, as the row above.
    "wz-runtime-posix|hook|host-multicast,scout-group-socket|"
    # Each group link's datagrams read with where they were sent (`group-destinations`), which a
    # build that lets groups share a port turns on: a link keeps its own group's datagram and
    # counts the one it drops, over unicast datagrams on the loopback address. The others of the
    # feature (two links on one port, a socket that joined another group) need a multicast route
    # and are ignored here (Layer M runs them). One build for the two rows.
    "wz-runtime-posix|hook|host-multicast,group-destinations|multicast::tests::a_link_"
    "wz-runtime-posix|hook|host-multicast,group-destinations|multicast::tests::two_group_links_"
    # The host's ttys as serial lines (`serial`): a pseudo-terminal set as zenoh-pico sets a tty,
    # bytes both ways without a blocking read, the queues discarded, and each refusal's kind.
    "wz-runtime-posix|hook|serial|"
    # The host's TCP as the cooperative engine's WebSocket links (`ws`): a dial and a listener
    # upgrade one loopback connection and carry a batch.
    "wz-runtime-posix|hook|ws|ws::"
    # The host's named FIFOs (`unixpipe`): one listener holding a request FIFO and a dial finding
    # it, a dedicated read end reading its peer and the end of the stream, the suffix drawn.
    "wz-runtime-posix|hook|unixpipe|"
    # The host's Unix-domain stream sockets (`unixsock-stream`): one listener holding a path by its
    # lock file and a dial reaching it, a stale socket file replaced, a path no address holds
    # refused, the name drawn.
    "wz-runtime-posix|hook|unixsock-stream|unixsock::"
    # The cooperative engine's vsock links (`vsock`): the locator read with the kernel's names and
    # written in numbers, a dial and a listener naming their ends by their addresses, the refusals.
    # The host's sockets need the kernel's loopback transport and run in `bx vsock-loopback`.
    "wz-runtime-coop|hook|vsock|vsock"
    # The host's raw packet sockets (`raweth`): a name no interface has refused before the socket,
    # and the open answering as the kernel answers a bare `socket(AF_PACKET)`.
    "wz-runtime-posix|hook|raweth|"
    # lwIP's TCP (`lwip-sys`'s `tcp`, which compiles the stack's TCP sources in): the raw API's
    # own smoke test, a loopback connection that carries bytes both ways and closes. The census
    # found it claimed by nothing when the feature arrived; the filter is its module.
    "lwip-sys|hook|tcp|tcp_smoke::"
    # The rules of the advanced plane that no runtime owns (the `@adv` grammar, the `_time` selector,
    # the cache ring and its answer, the publisher's composite). `transport-shm` makes a cached
    # sample hold a buffer of shared memory and a recovery reply send its descriptor again, and
    # the publisher's composite, its knobs and its beacon are compiled only with
    # `advanced-publisher` and the features the tokio runtime forwards (QoS, encoding, attachment,
    # miss detection). The subscriber's ordering machine, its plans and their tests are compiled
    # only with `advanced-subscriber`, `advanced-recovery` and `advanced-history`; the leg is the
    # crate's, with no filter. The subscriber hosted on an engine's port and its tests (a scripted
    # engine) are compiled only with `engine-host`. MEASURED: 64 passed with all of them.
    # `advanced-retention` joins: the sweep of the sources that went away and its tests.
    # `callback-outlet` joins: beside `engine-host` the machine links its callbacks only with it,
    # so without it the file that counts what the machine allocates as it hands samples on
    # (`advanced_delivery_allocations`, four tests) is compiled by no row; the census named all
    # four unclaimed. The crate's unit tests compile the outlet in either way.
    "wz-ext-pubsub|hook|transport-shm,advanced-publisher,advanced-history,advanced-retention,\
callback-outlet,engine-host,pubsub-qos,pubsub-encoding,pubsub-attachment,\
ext-pubsub-sample-miss-detection|"
    # The same crate without the sweep, as the zenoh-pico preset builds it (its
    # `advanced-source-retention` off): the hosted subscriber starts no retention job and keeps a
    # quiet source, and the host's tests read the events of that build. NOT YET MEASURED.
    "wz-ext-pubsub|hook|transport-shm,advanced-publisher,advanced-history,engine-host,pubsub-qos,\
pubsub-encoding,pubsub-attachment,ext-pubsub-sample-miss-detection|advanced_subscriber::host::tests::"
    # zenoh-ext's group membership: the union a C session reads one group as, and its tests (one
    # member seen through two copies, a copy gone, a retired copy, the leader, a callback that
    # reads the view, a waiter), compiled only with `group-membership`. NOT YET MEASURED.
    "wz-ext-pubsub|hook|group-membership|group::aggregate::tests::"
    # The node's time (the wall clock, the node HLC with its per-role switch, the stamper). The HLC,
    # the Push stamp and its tests are compiled only with the three features, which the tokio
    # runtime forwards; the leg is the crate's, with no filter. MEASURED: 6 passed with default
    # features, 20 with the three, under 1 s. `pubsub-ts-stack` joins: the clock a node records the
    # interceptions of a timestamp stack with, and its four tests (the identity of the stamp, a peer
    # that stamps no data, the `trusted-only` policy not refusing one, a node with no identity).
    # `event-ring` joins: the node's event log and its seven tests (a record's fields, a clock that
    # stamps and one that does not, the two full-ring policies, producers on four threads).
    # `time-base` joins: the time base a program supplies and its tests (among them a reading held
    # monotonic, a wait woken on the program's word, a wait already due, a dropped wait, the read
    # let go with the last hold, a thread let go by the word, a reference of an earlier lease, a
    # time base made of a C program's calls whose drop runs with the last hold).
    "wz-node-time|hook|clock-source,codec-push,event-ring,pubsub-timestamp,pubsub-ts-stack,time-base,time-hlc|"
    # Open-debt item 913 -- the in-memory group every group test of the workspace runs over
    # (`multicast_bus`) holds a member's place while a send half of its link lives, as a socket
    # does, which the departure test of the group face depends on. The module exists only with
    # `multicast`, so its own tests were compiled by no leg until this row. The filter is empty:
    # every test of the build runs.
    "wz-runtime-tokio-test-support|hook|multicast|"
    # R2524 — `dissect` -> `dissect,fixtures`, and the route here is the point.
    # R2520 added the `fixtures` feature (the shared item-713 captures, which a
    # `#[cfg(test)]` fixture cannot carry across a crate boundary) and did NOT
    # widen this row. The LEGS stayed green, because a leg only runs what its
    # own feature list builds; the CENSUS arm is what noticed, and it is the
    # half `--all-legs` does not cover:
    #
    #   nondefault-tests: FAIL -- wz-capture has 54 test(s) only a feature
    #     build reaches; legs run 52 and SKIPS excuses 0, leaving 2 claimed by
    #     NOTHING.
    #       unclaimed: fixtures::tests::both_fixtures_carry_the_shape_they_claim
    #       unclaimed: fixtures::tests::the_pair_resolves_in_opposite_directions
    #
    # ⚠ THE LESSON IS ABOUT THE LOCAL CHECK, not the table: running this script
    # (even with `--all-legs`) exercises the legs and NOT `--census`, so a
    # hand-run before a push reports green while Layer C1cn reds. Run
    # `--census` too when a crate gains a feature.
    # MEASURED before widening, per this block's own rule: `cargo test -p
    # wz-capture --features dissect,fixtures` = 700 passed / 0 failed / 3
    # ignored, exactly two more than `dissect` alone.
    # R3013 — `compression` joins. R3012 added the tracked compressed-session
    # capture and its four tests, which need the Lz4 arm that feature turns on
    # (without it BOTH batches read `undecompressible`, so the intact twin would
    # fail its own oracle). The leg stayed green because a leg only runs what its
    # own list builds, and the census arm is what said so, hosted, on the push
    # that added them:
    #
    #   nondefault-tests: FAIL -- wz-capture has 88 test(s) only a feature
    #     build reaches; legs run 84 and SKIPS excuses 0, leaving 4 claimed by
    #     NOTHING (all four in `compressed_capture_fixture`).
    "wz-capture|hook|compression,dissect,fixtures|"
    # A program's payload set field by field and the same values given as JSON write one message
    # (`proto_encode_tests::`): its one test needs `message-payload`, which no row above builds.
    "wz-capture|hook|message-payload|proto_encode_tests::"
    "wz-mcu-multicast-e2e|hook|fixed-memory,loopif-multicast|"
    "wz-mcu-session-acceptor|hook|buffer-pool-session-rx-slim,fixed-memory,reassembly|"
    "wz-packet-socket|hook|tap|"
    # R2680 — widened from `rest-sse-subscribe` alone when `wz-rest` gained
    # `adminspace-plugins-handlers` (the bridge's own `rest` plugin record + its
    # `status/plugins/rest/**` sub-tree). The R2524 lesson applied BEFORE the
    # census had to say so: a leg only runs what its own feature list builds, so
    # a crate that gains a non-default feature and keeps its old row reports
    # green over tests nothing compiled.
    # MEASURED before widening, per this block's own rule: `cargo test -p wz-rest
    # --features rest-sse-subscribe,adminspace-plugins-handlers` = 21 passed /
    # 0 failed, 11s. Ten of those seconds are one test: `rest_admin_plugin_e2e`
    # asks the bridge about itself, and the admin GET is also routed to the far
    # face, which has no matching queryable and never finals — so the query is
    # reaped at the bridge's own `QUERY_TIMEOUT_MS`. Upstream's plugin issues its
    # GET the same way; the cost is the shape of a REST admin GET, not a stall.
    "wz-rest|hook|rest-sse-subscribe,adminspace-plugins-handlers|"
    # `reassembly-slots` joins: B3 (runtime-zero-copy) added the MCU reassembly arena
    # over the generated `reassembly_pool_mcu` table and its six tests
    # (`reassembly_rx::in_place_tests`), which only that feature builds.
    # MEASURED before widening: this row's listing with it passes 29 of 29 in
    # 16s, where it ran 23 without it.
    #
    # `listen` and `resource-snapshot` join. The heap set made the census list the faces of a
    # session (`faces::tests`), and the ones that read a port, a node held by another face or
    # the dial role standing by are built with `listen`, as is the Router two links share
    # (`reassembly_rx::tests`); the reading a let-go link keeps is `resource-snapshot`'s. The
    # row already names what `listen` implies (`session-unicast-accept`, `udp-listen`); the two
    # add the faces' listening half and the links' counters, which those tests read.
    #
    # `accept-cookie` joins: the session core's accepting role mints its InitAck's cookie only with
    # it, which the session core's defaults hold and this crate takes the core without, so the
    # crate's tests over an acceptor run its stateless form as they did before it was a switch,
    # and the draw an acceptor asks of the session's source before its handshake is compiled.
    #
    # `posted-reads` joins: a read a socket posts into its link's buffer that completes there
    # later, which no stack of the workspace makes yet, is compiled only with it, and so are the
    # test sockets that post (`stream_link::tests`, `udp_link::tests`). NOT YET MEASURED.
    "wz-runtime-coop|hook|\
        accept-cookie,\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        held-sessions,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        keyexpr-wildcard-double,\
        keyexpr-wildcard-single,\
        listen,\
        posted-reads,\
        reassembly,\
        reassembly-slots,\
        resource-snapshot,\
        scouting-static,\
        serial,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        switchboard,\
        transport-batching,\
        transport-keepalive,\
        transport-qos,\
        udp-listen,\
        unixpipe,\
        unixsock-stream,\
        ws\
        |"
    # A dial made in the call that begins it (`dial-in-flight`, a default of the crate, left out,
    # as the zenoh-pico preset builds the cooperative engine): the IP stack's
    # stream dial connects and waits where it begins and places its link there, a dial past the
    # cells is refused as it begins, and a face's dial keeps no address of its host to pass to once
    # under way (the two tests gated `not(feature = "dial-in-flight")`). The row above, on each of
    # those tests. NOT YET MEASURED.
    "wz-runtime-coop|hook|\
        -default,\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        keyexpr-wildcard-double,\
        keyexpr-wildcard-single,\
        listen,\
        reassembly,\
        reassembly-slots,\
        resource-snapshot,\
        scouting-static,\
        serial,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        switchboard,\
        transport-batching,\
        transport-keepalive,\
        transport-qos,\
        udp-listen,\
        unixpipe,\
        ws\
        |faces::tests::a_dial_without_dials_in_flight_is_refused_by_the_address_it_was_under_way_to"
    # The faces of a session where the departures of their links are held for watchers
    # (`connectivity`): the dial role's face whose link was lost reads its departure told before
    # it dials again (`faces::tests`), which only that feature compiles. The heap profile's faces,
    # on their module path.
    "wz-runtime-coop|hook|alloc,connectivity,session-unicast|faces::"
    # A port the open could not listen on, kept apart and listened on again at its pace
    # (`listen-in-background`): its time, its place and its end with the links (`faces::tests`).
    "wz-runtime-coop|hook|alloc,connectivity,session-unicast,listen-in-background|faces::tests::"
    "wz-runtime-coop|hook|\
        -default,\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        keyexpr-wildcard-double,\
        keyexpr-wildcard-single,\
        listen,\
        reassembly,\
        reassembly-slots,\
        resource-snapshot,\
        scouting-static,\
        serial,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        switchboard,\
        transport-batching,\
        transport-keepalive,\
        transport-qos,\
        udp-listen,\
        unixpipe,\
        ws\
        |ip_stack::tests::a_stream_dial_without_dials_in_flight_is_made_where_it_is_begun"
    # A dial over a network that resolves without the reader of addresses (`dial-address-reader`,
    # the crate's third default, left out with the other two, as the zenoh-pico preset builds the
    # cooperative engine): every host the text names, an address as well as a name, is handed to
    # the resolver out of its brackets, and the first step of the dial asks for it (the two tests
    # gated `not(feature = "dial-address-reader")`). The row above, on each of those tests. NOT YET
    # MEASURED.
    "wz-runtime-coop|hook|\
        -default,\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        keyexpr-wildcard-double,\
        keyexpr-wildcard-single,\
        listen,\
        reassembly,\
        reassembly-slots,\
        resource-snapshot,\
        scouting-static,\
        serial,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        switchboard,\
        transport-batching,\
        transport-keepalive,\
        transport-qos,\
        udp-listen,\
        unixpipe,\
        ws\
        |locator_text::tests::a_dial_without_its_address_reader_hands_every_host_to_the_resolver"
    "wz-runtime-coop|hook|\
        -default,\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        keyexpr-wildcard-double,\
        keyexpr-wildcard-single,\
        listen,\
        reassembly,\
        reassembly-slots,\
        resource-snapshot,\
        scouting-static,\
        serial,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        switchboard,\
        transport-batching,\
        transport-keepalive,\
        transport-qos,\
        udp-listen,\
        unixpipe,\
        ws\
        |dial::tests::an_address_without_its_reader_is_the_resolvers_to_read"
    # The same build, where a dial over one of two stacks is planned by the chosen stack's network:
    # an address dialled over the program's transport beside the host's resolving sockets is that
    # stack's to dial, not a resolver's (`either_links::tests`). The row above, on that test.
    "wz-runtime-coop|hook|\
        -default,\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        keyexpr-wildcard-double,\
        keyexpr-wildcard-single,\
        listen,\
        reassembly,\
        reassembly-slots,\
        resource-snapshot,\
        scouting-static,\
        serial,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        switchboard,\
        transport-batching,\
        transport-keepalive,\
        transport-qos,\
        udp-listen,\
        unixpipe,\
        ws\
        |either_links::tests::a_dial_is_planned_by_the_chosen_stacks_network"
    # Fixed-memory step S6 -- the same crate under the SESSION-SLOT profile, a row of
    # its own because the selector swaps the task pool, the join handles, the local
    # set and the timer queue for their static forms (and drops the tests that build
    # a runtime with `CoopRuntime::new`). What only it reaches is `static_tests`: a
    # full task table refuses and counts, a finished task's cell is reused, what a
    # task held is dropped once, a full timer table makes the sleep wake itself.
    "wz-runtime-coop|hook|alloc,reassembly,session-slot,session-unicast|"
    # The WebSocket links of the slot profile (`ws` with `session-slot`, `ws_link::slot::`): a dial
    # that waits for the upgrade, refuses a server that will not give it, and claims nothing for an
    # end it cannot reach; an acceptor whose full handshake table leaves the next connection on the
    # port, and lets go of a handshake that runs out of time. The slot row above with the feature.
    "wz-runtime-coop|hook|alloc,reassembly,session-slot,session-unicast,ws|ws_link::slot::"
    # The QUIC locators of the cooperative engine (`quic`): a `quic/` text read with the streams its
    # keys choose and written back, a text naming what the link does not carry refused, a host name
    # handed on with its streams, and the widest text written whole; a connection's ends reported
    # under its protocol, and the link itself. One row per module that holds a test only `quic`
    # compiles, so a test added to one of them is run by its module's row.
    "wz-runtime-coop|hook|quic|locator_text::tests::"
    "wz-runtime-coop|hook|quic|session_drive::locator_kind_tests::"
    "wz-runtime-coop|hook|quic|stream_link::tests::"
    "wz-runtime-coop|hook|quic|quic_link::"
    "wz-runtime-coop|hook|quic|faces::tests::a_link_s_own_timer_bounds_the_read_s_wait"
    # The link of QUIC datagrams alone (`quic-datagram`): `rel=0` and `quic-datagram/` read as it
    # and written back with `rel=0`, and a link over a connection of datagrams carrying every frame
    # apart; the streamed rows above as well, one row per module as above.
    "wz-runtime-coop|hook|quic-datagram|locator_text::tests::"
    "wz-runtime-coop|hook|quic-datagram|session_drive::locator_kind_tests::"
    "wz-runtime-coop|hook|quic-datagram|stream_link::tests::"
    "wz-runtime-coop|hook|quic-datagram|quic_link::"
    # The lean transport's stream framing (`transport-lowlatency`): once lean, a link frames and
    # reads each batch behind a length of four bytes, and a length past its buffer ends it.
    "wz-runtime-coop|hook|alloc,session-unicast,transport-lowlatency|stream_link::tests::"
    # The user-password authentication a session's links run (`auth-usrpwd`): each side runs the
    # method of what the session states for it, and an empty dictionary asks nothing. Built with
    # the transport state that installs the methods (`reassembly`).
    "wz-runtime-coop|hook|alloc,auth-usrpwd,reassembly|auth::usrpwd_tests::"
    # The links over a transport the program supplies (`app_link::`): a dial, a listener and its
    # accepted streams and sources, a datagram that goes whole or not at all, a group joined, read
    # by member and left, and a group's room answered from the table, inside the loop and out.
    # `app-link` is a feature no row above names, so before this row none of these ran. On a host
    # the links' waits park the thread on the host's condition variable (`wz-host-sync`, which
    # every unix and Windows build of the runtime depends on).
    "wz-runtime-coop|hook|app-link|app_link::"
    # The critical section of an image that states one context (`single-context`): it takes no
    # lock, runs, nests and leaves the cells' own borrow rules (`cs::single_context_tests`).
    "wz-runtime-coop|hook|single-context|cs::"
    # The debug build's marks of the locks each thread holds (`std`): the lockset check's own cases
    # (`lockset::`), and the session's lock order read against the marks
    # (`sync::face_place_tests::`), whose verdicts a build without the marks does not reach. Two
    # filters, one build: the unicast heap profile with the feature.
    "wz-runtime-coop|hook|alloc,session-unicast,std|lockset::"
    "wz-runtime-coop|hook|alloc,session-unicast,std|sync::face_place_tests::"
    # The high-water mark of the task table on the slot profile (`pool-monitor`): the most cells held
    # at once, which a build without the feature reports as unknown. The slot profile's row above,
    # with the feature, on its own module.
    "wz-runtime-coop|hook|alloc,reassembly,session-slot,session-unicast,pool-monitor|static_tests::"
    # A face's lost frames, read with no lend of its place (`link-loss-count`), on the heap
    # profile's faces (`faces::`).
    "wz-runtime-coop|hook|alloc,link-loss-count,session-unicast|faces::"
    # Either stack and both at once (`link-settings`: the program's transport beside the system's
    # sockets), each link opened over the stack its endpoint states (`either_links::`).
    "wz-runtime-coop|hook|alloc,link-settings,session-unicast|either_links::"
    # A link's authentication methods, each alone (`auth-usrpwd`, `auth-pubkey`), at `auth::`.
    "wz-runtime-coop|hook|auth-pubkey,auth-usrpwd,reassembly|auth::"
    # The pubkey method and the key set its handshakes share, in the crate that holds them
    # (`wz-auth`'s `pubkey`): a responder's key admitted or refused by the initiator, a challenge
    # answered wrong, a key added at run time, and the set's own lookups.
    "wz-auth|hook|pubkey|pubkey::"
    # The multilink extension of a link's handshake (`transport-multilink`), at `peer_links::`,
    # with the transport state that builds and installs it (`reassembly`).
    "wz-runtime-coop|hook|reassembly,transport-multilink|peer_links::"
    # Two links to one node that both ran the multilink extension are no rivals of each other,
    # with the link admission too (`link-admission`).
    "wz-runtime-coop|hook|link-admission,transport-multilink|faces::tests::with_the_admission_links_that_both_ran"
    # The QoS band and class an IP endpoint states (`session-extqos`): read by every reader of an
    # endpoint's text, a value upstream refuses and a key beside them refused.
    "wz-runtime-coop|hook|session-extqos|locator_text::tests::"
    "wz-runtime-coop|hook|quic,session-extqos|locator_text::tests::a_quic_text"
    # A session's Router whose chains grow to its message bound (`growing-chains`, the zenoh-c
    # preset's), at `reassembly_rx::tests::`.
    "wz-runtime-coop|hook|growing-chains|reassembly_rx::tests::"
    # The fixed-memory profile's secure channel (decision D9): its tests run the channel, so they
    # link the Mbed TLS `vendored` builds from the pinned submodules, which is not a default.
    # `host-lock` serialises the library's calls for the tests that run two engines on two threads.
    "wz-tls-mbedtls|hook|host-lock,vendored|"
    # The same tests with the host's RSA beside the P-256 (`rsa`, step T4 of L6): a host's chain is
    # RSA, and the configuration that carries it adds signature algorithms to every handshake, so
    # the channel against rustls over P-256 is run again with it on. MEASURED: 33 passed, the 32
    # of the row above (`tests/arena_exhaustion.rs` among them: a handshake the arena has no room
    # for is counted and names the channel's out-of-memory; `tests/key_store_exhaustion.rs`: the
    # 256th handshake finds the key store full and is counted as the out-of-memory) and
    # `tests/rsa_key_forms.rs` (an RSA key in PKCS#1 and in PKCS#8 opens an
    # identity of the same zid), which only this row compiles. The row above is the build the
    # kit's image is, which never sets `rsa`.
    "wz-tls-mbedtls|hook|host-lock,rsa,vendored|"
    # ES256 over the library's PSA Crypto (`es256`, decision D17): a signature `ring` made verifies
    # and any change does not, two echoes drawn differ, and an identity's signer signs under the key
    # of its zid (`tests::es256::`), which only that feature compiles. The build of the first row
    # of this crate, the kit's, with it.
    "wz-tls-mbedtls|hook|es256,host-lock,vendored|tests::es256::"
    "wz-runtime-core|hook|alloc|"
    "wz-session-core|hook|\
        attachment-bytes,\
        clock-quality,\
        clock-source,\
        codec-close,\
        codec-declare,\
        codec-fragment,\
        codec-frame,\
        codec-hello,\
        codec-init-body,\
        codec-join,\
        codec-keep-alive,\
        codec-linkstate,\
        codec-open-body,\
        codec-push,\
        codec-request,\
        codec-response,\
        codec-response-final,\
        codec-scout,\
        declare-final,\
        declare-interest,\
        declare-keyexpr,\
        declare-queryable,\
        declare-subscriber,\
        declare-token,\
        declare-undeclare,\
        deferred-fire,\
        dissect,\
        dissect-serde,\
        e2e-supervision,\
        ext-pubsub-group-membership,\
        ext-pubsub-serde-codec,\
        keyexpr-prefix,\
        lifecycle-contract,\
        liveliness-get,\
        liveliness-subscriber,\
        liveliness-token,\
        multicast-declarations,\
        multicast-ingress-gate,\
        no_std,\
        pubsub-attachment,\
        pubsub-congestion-control,\
        pubsub-delete,\
        pubsub-encoding,\
        pubsub-express,\
        pubsub-priority,\
        pubsub-put,\
        pubsub-qos,\
        pubsub-source-info,\
        pubsub-timestamp,\
        pubsub-ts-stack,\
        query-attachment,\
        query-get,\
        query-queryable,\
        query-reply,\
        query-reply-err,\
        query-selector-parameters,\
        query-source-info,\
        query-value,\
        reassembly,\
        replay-cache,\
        reply-source-info,\
        resource-snapshot,\
        routing-namespace,\
        rx-shared-bytes,\
        scouting-active,\
        scouting-static,\
        secure-channel,\
        session-close-ingress,\
        session-extauth,\
        session-extcompression,\
        session-extqos,\
        session-extshm,\
        session-matching,\
        session-multicast,\
        session-reconnect,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        supervision,\
        switchboard,\
        transport-batching,\
        transport-compose,\
        transport-compression,\
        transport-fragmentation,\
        transport-keepalive,\
        transport-link-raweth,\
        transport-link-serial,\
        transport-link-ws,\
        transport-lowlatency,\
        transport-multilink,\
        transport-qos,\
        transport-shm,\
        transport-stats\
        |"
    # The FIXED bounded backing, a SEPARATE row on purpose. `bounded-heapless`
    # (44d76830) is a selector, not an addition: it switches the whole crate
    # build to hard `caps` bounds, compiles the growable-only tests out and the
    # fixed-backing refusals in. Added to the row above it would change what
    # every other test of that row means, so it gets its own build here. The
    # census lists each row at its OWN features, so a row is credited only with
    # what its build holds; no union of rows is formed. Hosted C1cn said:
    #
    #   nondefault-tests: FAIL -- wz-session-core has 1762 test(s) only a
    #     feature build reaches; legs run 1746 and SKIPS excuses 0, leaving 16
    #     claimed by NOTHING (every one gated on the fixed backing).
    #
    # The features are Layer C1g's observer union on that backing, VERBATIM:
    # that union is where the backing is proven, and it is green there. The
    # filter is EMPTY: at these features the crate is the lib suite, the
    # `bounded_heapless_backing` proof file and the doctests and nothing else,
    # so a fixed-backing test added later is claimed without touching this row.
    # MEASURED before adding: the census arithmetic replayed for this crate went
    # remainder 16 -> 0 (1762 of 1762). The leg ran 927 + 6 + 3 passed (1
    # ignored doctest); `hook`, because it is one crate at 15 features: 12s
    # once built, and 166s end to end for the listing run that compiled it.
    "wz-session-core|hook|\
        codec-push,\
        codec-declare,\
        codec-request,\
        codec-response,\
        codec-response-final,\
        query-queryable,\
        liveliness-token,\
        liveliness-subscriber,\
        liveliness-get,\
        declare-subscriber,\
        declare-queryable,\
        declare-undeclare,\
        pubsub-put,\
        pubsub-delete,\
        bounded-heapless\
        |"
    # S9b: the same fixed backing WITH the Err reply, a separate row because
    # `query-reply-err` adds the typed refusal. The admin surface it was run with
    # (the writers, the bounded answerer, the arena and the proof file
    # `tests/admin_reply_fits.rs`) is the wz-admin crate's since the server-layer
    # split, step 7, and its row there names this same core build.
    "wz-session-core|hook|\
        bounded-heapless,\
        codec-push,\
        codec-declare,\
        codec-request,\
        codec-response,\
        codec-response-final,\
        declare-queryable,\
        declare-subscriber,\
        declare-undeclare,\
        liveliness-get,\
        liveliness-subscriber,\
        liveliness-token,\
        pubsub-delete,\
        pubsub-put,\
        query-queryable,\
        query-reply-err\
        |"
    # The closed key set (the `key-set` policy), a row of its own because
    # `key-set-closed` ADDS modules (the table, the allowance, the closed gate) and the
    # tests of them: the three modules' unit tests, the lent and owned receive paths and
    # the reply registry under a closed gate, and the proof files `key_catalogue_model`
    # (the table against the matcher over generated corpora) and `key_set_cost`. A build
    # without the feature compiles none of them, so no row above reaches them. The features
    # are what those tests name, on the storage profile the in-place path needs, with the
    # receive of a Push (`rx-push`) the lent path's tests (`pubsub::in_place::tests`) are
    # built with; the filter is EMPTY so a test added later is claimed without touching this row.
    "wz-session-core|hook|\
        codec-push,\
        codec-declare,\
        codec-response,\
        codec-response-final,\
        key-set-closed,\
        pubsub-delete,\
        pubsub-put,\
        query-reply,\
        rx-push,\
        storage-profile\
        |"
    # Fixed-memory step S4 — the LEND-ONLY send profile, a SEPARATE row for the
    # reason the fixed bounded backing is one: `tx-lend-only` is a selector, not
    # an addition. It compiles the heap send paths out (the frame vector, the
    # batching stage, the fragment vectors, `encode_init`'s owned body, the
    # compressed copy) and the refusals in, so added to a row above it would
    # change what every test of that row means. The tests only it reaches are the
    # proof file `tests/it/files/tx_lend_only_encode.rs` (the lend-only encoders against an
    # oracle written from the codec's own facade) and the chain writer's two unit
    # tests in `ext_chain`. The features are the MCU unicast set the profile is
    # built with, named; the filter is EMPTY so a test added later is claimed
    # without touching this row.
    "wz-session-core|hook|\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |"
    # The lend-only send on the FIXED storage with no accepting role and none of the extensions a
    # handshake action adds (QoS, SHM, auth, multilink, low latency, compression): a build that
    # stages no handshake extension, the session core of the C library's client build. A SEPARATE
    # build from the lend-only row above, which accepts: here the session holds no handshake
    # chain, and its Init and Open are written from the parameters (`encode_init_patch_into`,
    # `encode_open_bound_into` in `handshake_encode`), which no other row compiles into the
    # session. Two filters, one build: the writers' own tests against the chain path
    # (`handshake_encode::`), and the lent handshake of a session
    # (`session_actions::bundle_tests::lent_handshake::`), whose
    # `a_lent_opening_handshake_writes_the_bytes_of_its_chains` holds the InitSyn and the OpenSyn
    # sent to the bytes the heap encoders write for the same chains. NOT YET MEASURED.
    "wz-session-core|hook|\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-fixed-storage,\
        session-unicast,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |handshake_encode::"
    "wz-session-core|hook|\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-fixed-storage,\
        session-unicast,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::lent_handshake::"
    # The same build's lent frame a link refuses (`session_actions::bundle_tests::lent_frame_refusal::`,
    # built with `tx-lend-only` and `codec-push`): no SN is taken for a frame whose slot is not lent.
    "wz-session-core|hook|\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-fixed-storage,\
        session-unicast,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::lent_frame_refusal::"
    # A group endpoint's keys zenoh-pico's multicast link does not read left out
    # (`multicast-locator-keys`, a default of the crate), as the zenoh-pico preset builds the session
    # core: the crate's defaults without it, spelled out. The filter is the endpoint reader's own
    # tests, which hold `#ttl=`, `#bind=` and `#dscp=` refused by name and `iface` and `join` read
    # (`a_build_without_the_locator_keys_refuses_them_by_name`). NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        tx-expiry-run,\
        tx-fragment-credit,\
        tx-held-wait,\
        link-wire-reports\
        |group_locator::"
    # The session core with no allocator (`-default`, without `alloc`), on the slot profile: the
    # reader of a unit that is not a `Frame` reads a refused JOIN to its own end, so the message
    # behind it in the unit is read next (`inbound::join_unit_tests`). The heap build reads it by
    # the same reader; this is the build in which no other leg runs it. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        session-slot,\
        session-unicast,\
        codec-frame,\
        codec-join,\
        codec-keep-alive,\
        codec-close,\
        session-multicast,\
        no_std\
        |inbound::join_unit_tests::"
    # The send's behaviours beyond zenoh-pico's transport left out (`tx-expiry-run`,
    # `tx-fragment-credit`, `tx-held-wait`, each a default of the crate), as the zenoh-pico preset
    # builds the session core: the crate's defaults without the three, spelled out, over the first
    # lend-only row's features above with fragmentation, the send of the C library's cooperative
    # engine. The stateless acceptor (`accept-cookie`, a default) is left out with them, as that
    # preset's peer leaves it, so the rows' acceptor holds each accept with an empty cookie.
    # Three filters, one build, each the test of what a behaviour's absence does: a chain its link
    # cuts ends where it was cut, a kept expiry never closes the session, and a stated count of
    # expiries is refused by name. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::chain_cut_without_a_stop_fragment::"
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::expiry_without_a_run::"
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |policy_document::tests::a_build_without_the_expiry_run_refuses_its_count"
    # The same build's acceptor without the stateless cookie (`accept-cookie` left out): an
    # InitAck that mints nothing and draws nothing, the accept marked pending and the OpenSyn
    # that echoes the configured cookie admitted, and a cookie key that is never drawn. Two
    # filters, the same build. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::an_acceptor_without_the_stateless_cookie_holds_its_accept"
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_init_params::cookie_key_tests::an_acceptor_that_mints_no_cookie_holds_and_draws_no_key"
    # The same build has no `link-wire-reports` (a default left out with the four: no driver of
    # the cooperative engine queues its writes or carries a class apart), so the line mark and the
    # keepalive's deadline are the inline driver's alone, which this filter holds. NOT YET
    # MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::link_stamps::every_frame_handed_to_a_link_that_writes_inline_marks_its_line"
    # The same build has no `declaration-sync-watch` either (a default no engine of the C library
    # names: only the tokio runtime notes the events a watch begins on), so the lease wakes for its
    # own expiry alone and an event noted moves nothing. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::link_stamps::a_build_without_the_declaration_watch_wakes_for_the_lease_alone"
    # The query plane's reply hold left out (`query-replies-with-final`, a default of the crate), as
    # the zenoh-pico preset builds the session core: the rows' features above with the batching
    # window the hold lives in. The hold raises nothing, so each reply leaves as it is made.
    # NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-batching,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::the_reply_hold_is_raised_only_with_its_switch"
    # The rules of an extension chain zenoh-pico's reader does not have left out (`ext-body-rules`,
    # contract switch C33, a default of the crate), as the zenoh-pico preset builds the session
    # core: the rows' features above. The chain is read as zenoh-pico's reader reads it, and the
    # module's tests hold that each rule is absent (`ext_admit::tests::without_the_added_rules::`)
    # and that the rest of the reading is the same. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-batching,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |ext_admit::"
    # The outbound key gate left out (`outbound-key-canon`, contract switch C32, a default of the
    # crate), in the same build as the row above, which the zenoh-pico preset's session core is: a
    # row keeps no judgement of its key and every key a send names passes as it is held
    # (`named_key::tests::without_the_outbound_gate_every_key_passes`,
    # `session_tables::tests::without_the_outbound_gate_a_rows_key_is_sent_as_held`), each
    # leg the whole test module of one, a module path covering its tests by construction.
    # NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-batching,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |named_key::tests::"
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-batching,\
        transport-fragmentation,\
        transport-keepalive,\
        tx-lend-only\
        |session_tables::tests::"
    # The handshake's region extensions left out (`handshake-regions`, a default of the crate, and
    # `south-subregions`, which needs it), every other default spelled out, so one behaviour is
    # what the two rows differ by from the lend-only rows above. The first is the accepting
    # lend-only row's build, whose readers of a chain read where it lies and of a held one answer
    # the region and the bound as none (`inbound::control_read_tests::`); the second the client's
    # build that stages no handshake extension, whose Open carries no chain whatever the facts
    # hold (`session_actions::bundle_tests::lent_handshake::`). NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        interest-answer,\
        policy-selection,\
        tx-expiry-run,\
        tx-fragment-credit,\
        tx-held-wait,\
        multicast-locator-keys,\
        link-wire-reports,\
        query-replies-with-final,\
        declaration-sync-watch,\
        link-admission,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |inbound::control_read_tests::"
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        interest-answer,\
        policy-selection,\
        tx-expiry-run,\
        tx-fragment-credit,\
        tx-held-wait,\
        multicast-locator-keys,\
        link-wire-reports,\
        query-replies-with-final,\
        declaration-sync-watch,\
        link-admission,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        session-fixed-storage,\
        session-unicast,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::lent_handshake::"
    # The link admission left out (`link-admission`, a default of the crate that the cooperative
    # engine names only with its capability of the same name), every other default spelled out,
    # over the accepting lend-only row's build: a peer's `MaxLinks` Close before the
    # establishment is a Close like any other, where the build with it reports the link refused
    # on a link with a lease (`session_actions::bundle_tests::unicast_transport::`). The test hands its Close to the
    # receive in place (`rx-in-place`), the one a link's datagram is read through. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        tx-expiry-run,\
        tx-fragment-credit,\
        tx-held-wait,\
        multicast-locator-keys,\
        link-wire-reports,\
        query-replies-with-final,\
        declaration-sync-watch,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        rx-in-place,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::unicast_transport::a_peers_max_links_close_is_a_refused_link_only_where_links_are_admitted"
    # The same build with the link admission: a peer's `MaxLinks` Close before the establishment
    # reports the link refused on a link that carries a lease of its node's admission, and is any
    # Close on one that carries none. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        interest-answer,\
        policy-selection,\
        tx-expiry-run,\
        tx-fragment-credit,\
        tx-held-wait,\
        multicast-locator-keys,\
        link-wire-reports,\
        link-admission,\
        query-replies-with-final,\
        declaration-sync-watch,\
        codec-close,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        pubsub-put,\
        rx-in-place,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |session_actions::bundle_tests::unicast_transport::a_peers_max_links_close_is_a_refused_link_only_where_links_are_admitted"
    # A session's outbound key gate as it states it (`SessionInitParams::key_gate`), over the bundle
    # with the token declaration (`declare-token`): a key refused only under `Canon`. NOT YET
    # MEASURED.
    "wz-session-core|hook|\
        session-unicast,\
        codec-init-body,\
        codec-open-body,\
        codec-close,\
        rx-in-place,\
        declare-token\
        |session_actions::bundle_tests::a_session_judges_the_keys_it_declares_only_under_its_canon_gate"
    # The same without the gate (`outbound-key-canon`), every other default spelled out: no key is
    # refused under either value. NOT YET MEASURED.
    "wz-session-core|hook|\
        -default,\
        alloc,\
        keyexpr-wildcard-single,\
        keyexpr-wildcard-double,\
        keyexpr-dollar-star,\
        keyexpr-includes,\
        request-put-del,\
        log,\
        south-subregions,\
        handshake-regions,\
        interest-answer,\
        interest-future,\
        accept-cookie,\
        policy-selection,\
        tx-expiry-run,\
        tx-fragment-credit,\
        tx-held-wait,\
        multicast-locator-keys,\
        link-wire-reports,\
        query-replies-with-final,\
        declaration-sync-watch,\
        link-admission,\
        publish-statements,\
        ext-body-rules,\
        scouting-ext-read-past,\
        key-matching-listener,\
        shared-application-half,\
        session-unicast,\
        codec-init-body,\
        codec-open-body,\
        codec-close,\
        rx-in-place,\
        declare-token\
        |session_actions::bundle_tests::a_session_judges_the_keys_it_declares_only_under_its_canon_gate"
    # The COMPACT initial-sequence-number derivation, a row of its own because
    # `initial-sn-compact` is a selector, not an addition: it swaps the SHAKE
    # derivation for the FNV-1a and SplitMix64 one and compiles the tests of the
    # SHAKE vectors out (`initial_sn::tests`, the ones gated `not(...)`). Added to a
    # row above it would change what those tests mean. The two tests only it reaches,
    # `the_compact_absorb_keeps_the_split_between_the_zids` and
    # `the_compact_derivation_spreads_over_a_narrow_ring`, were claimed by no leg,
    # which the census said, hosted:
    #
    #   nondefault-tests: FAIL -- wz-session-core has 2099 test(s) only a feature
    #     build reaches; legs run 2097 and SKIPS excuses 0, leaving 2 claimed by
    #     NOTHING.
    #
    # The module compiles only with `codec-open-body`, so the row names both: with
    # `initial-sn-compact` alone the leg ran no test (770 filtered out, none run). The
    # filter is the module's path, so a compact test added later is claimed without
    # touching this row.
    "wz-session-core|hook|codec-open-body,initial-sn-compact|initial_sn::"
    # The cookie MAC's SHA-256 compiled small (`sha256-compact`: `sha2`'s rolled compression in
    # place of its unrolled one and of the SHA-NI form it picks at run time), which the pico ABI's
    # `os-host` selects. It moves how the digest is computed and not its value, so no `cfg` of the
    # crate reads it; what holds it is the published vectors, run in its form: RFC 4231's
    # HMAC-SHA256 cases (`signing_key::tests::`, 17 of the module's 18, the one left being
    # `session-fixed-storage`'s; cases 6 and 7 hash a key longer than a block) and FIPS 180-2's
    # SHA-256 of the empty message and of "abc" (`credential_identity::tests::`, 5). The two rows
    # share one feature set so they share one build; each filter is its module's path. NOT YET
    # MEASURED.
    "wz-session-core|hook|sha256-compact|signing_key::tests::"
    "wz-session-core|hook|sha256-compact|credential_identity::tests::"
    # An address's text through the host C library (`host-address-text`, which the pico ABI's
    # `os-host` selects): its writer and reader held to the corpus the core's own are held to, and
    # the one address the two forms write apart. Its tests are gated on the feature, so no default
    # build reaches them; the two rows share one feature set and so one build, each filter its
    # module's path. NOT YET MEASURED.
    "wz-session-core|hook|host-address-text|address_text::tests::"
    "wz-session-core|hook|host-address-text|text_out::tests::"
    # Open-debt item 900 — `session-unicast-open` and `session-unicast-accept`
    # join. 88fe33b9 added both features and the four `two_session_tests::`
    # (gated on them with `transport-multicast` and `codec-push`) and widened
    # only Layer C1m, which this table cannot see. The census arm said so,
    # hosted:
    #
    #   nondefault-tests: FAIL -- wz-session-lwip has 20 test(s) only a feature
    #     build reaches; legs run 16 and SKIPS excuses 0, leaving 4 claimed by
    #     NOTHING (all four in `two_session_tests`).
    #
    # MEASURED before widening: this row's listing went 16 -> 20 of the 20, and
    # the whole leg ran green over one loopback lwIP instance (no network).
    # `transport-tx-lend` stays out: no test is reached only through it.
    #
    # `rx-hold` joins (with `reassembly-slots`). The held receive added
    # `driver::tests::the_in_place_receive_reads_a_lent_frame_in_the_macs_buffer`
    # behind it and no leg named the feature, which the census said, hosted:
    #
    #   nondefault-tests: FAIL -- wz-session-lwip has 24 test(s) only a feature
    #     build reaches; legs run 23 and SKIPS excuses 0, leaving 1 claimed by
    #     NOTHING.
    #
    # MEASURED before widening: the whole crate over this row's listing passes
    # without the feature (30 tests) and with it (31), so the feature adds that
    # one test and nothing else changes.
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        buffer-pool-session-rx-slim,\
        codec-push,\
        codec-response,\
        codec-response-final,\
        liveliness-token,\
        loopif-multicast,\
        pubsub-put,\
        query-queryable,\
        reassembly,\
        reassembly-slots,\
        rx-hold,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        transport-multicast\
        |"
    # Fixed-memory step S4 — the same crate under the LEND-ONLY send profile, a
    # separate row because `tx-lend-only` (forwarded to wz-session-core) turns the
    # heap fallback of every send into a counted refusal and so changes what the
    # row above's sessions would do if a pool ran dry. What only it reaches is
    # `tests/tx_allocations.rs`: the outbound path counted under a counting
    # allocator, the profile's zero per message and the refusals. Its features
    # are the file's own `required-features`, `codec-close` being this crate's
    # forward of the Close encoder (no other row names it), plus the profile.
    "wz-session-lwip|hook|\
        codec-close,\
        pubsub-put,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive,\
        tx-lend-only\
        |"
    # The heap profile without the slim pool, which the heap set lists and no row above builds: the
    # first row is slim and the second lends only. What only it reaches is the batching window that
    # leaves as its lent slot (`session_drive::`, which the slim socket is too short for) and
    # `tests/tx_allocations.rs` on the heap profile, where a ResponseFinal and a get with a QoS
    # still cost nothing. The first row's features with `codec-close`, which the file requires,
    # and without the two selectors; two filters over one build.
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        codec-push,\
        codec-response,\
        codec-response-final,\
        liveliness-token,\
        loopif-multicast,\
        pubsub-put,\
        query-queryable,\
        reassembly,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        transport-multicast\
        |session_drive::"
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        codec-push,\
        codec-response,\
        codec-response-final,\
        liveliness-token,\
        loopif-multicast,\
        pubsub-put,\
        query-queryable,\
        reassembly,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-fragmentation,\
        transport-keepalive,\
        transport-multicast\
        |--test=tx_allocations"
    # Round 3277 (fixed-memory step S7) -- the FIXED link storage, a SEPARATE row
    # on purpose, as `bounded-heapless` is for wz-session-core above:
    # `static-link-storage` is a selector, not an addition. It takes the
    # constructors that allocate out of wz-link-lwip and puts the pool-taking ones
    # in, so adding it to the row above would change what every test of that row
    # means. The filter names the one integration target that reads where a
    # session's link state lives (`--test=` selects the TARGET, so a test added to
    # the file is claimed without touching this row); the lib suite of the shell is
    # run on both profiles by the lane that owns it.
    "wz-session-lwip|hook|\
        pubsub-put,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage\
        |--test=link_state_allocations"
    # The link tier's own witness (`link_storage_allocations`, which needs the
    # lwIP init-once harness `test-support`), once on each profile: the default
    # profile is the instrument's control (the heap shape allocates and the count
    # sees it), and `static-link-storage` is the subject (it must not).
    "wz-link-lwip|hook|test-support|--test=link_storage_allocations"
    "wz-link-lwip|hook|static-link-storage,test-support|--test=link_storage_allocations"
    # WebSocket links over lwIP's TCP on the slot profile (`ws`): a session over `ws/` between two
    # nodes and an acceptor whose full handshake table leaves the next connection queued, counted by a
    # counting allocator, so the target is its own process. The file's `required-features`, a node's
    # real profile.
    "wz-session-lwip|hook|\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage,\
        transport-keepalive,\
        ws\
        |--test=session_ws_slot"
    # The TCP stream over lwIP's raw API (`tcp`): its connections, its listener's queue and
    # refusals, a buffer below the window. Once on each profile, as the row above: the default
    # makes a connection's state on the heap, `static-link-storage` in a cell of a pool, and
    # the tests reach both through the crate's `test_bind` binders.
    "wz-link-lwip|hook|tcp,test-support|tcp::"
    "wz-link-lwip|hook|tcp,static-link-storage,test-support|tcp::"
    # The stream link a node opens over that socket (`wz-session-lwip`'s `tcp`): a dial, a
    # refused dial, a peer that closes, and on the default profile the stream link framing a
    # batch over a dialled and an accepted end (those two hold a heap transmit buffer and are
    # compiled on that profile only). Once on each profile, as the link's rows above.
    "wz-session-lwip|hook|tcp|stream::"
    "wz-session-lwip|hook|tcp,static-link-storage|stream::"
    # The same stream under the slot profile (`session-slot` with `tcp`): the engine's slot stack
    # over lwIP's streams (`stream::`), a session opened over `tcp/` (`session_over_tcp`) and the
    # engine's admin node over it (`admin_node_over_tcp`). One feature set for the three, the
    # union of the two files' `required-features`, so they share a build; once on each profile,
    # `static-link-storage` with `session-slot` being a node's real one.
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        tcp,\
        transport-keepalive\
        |stream::"
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        tcp,\
        transport-keepalive\
        |--test=session_over_tcp"
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        tcp,\
        transport-keepalive\
        |--test=admin_node_over_tcp"
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage,\
        tcp,\
        transport-keepalive\
        |stream::"
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage,\
        tcp,\
        transport-keepalive\
        |--test=session_over_tcp"
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage,\
        tcp,\
        transport-keepalive\
        |--test=admin_node_over_tcp"
    # Fixed-memory step S5 — the same crate under the PER-SESSION SLOT profile, a
    # separate row because `session-slot` is a selector that CHANGES the types of
    # the session (its handle, its sink, its parameters, its extension chains) and
    # drops the tests that build sessions out of `Rc`s. What only it reaches is
    # `tests/session_slot_allocations.rs`: a session counted from its slot to its
    # close (zero under the slot, nonzero on the heap profile as the instrument's
    # control) and the slot table's own tests (a full table refuses and counts,
    # the last handle frees a slot, what it held is dropped once). The features
    # are the file's `required-features`; the profile implies the lend-only send
    # and the in-place receive.
    "wz-session-lwip|hook|\
        codec-close,\
        declare-subscriber,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive\
        |"
    # S9a: `declare-subscriber` joins the row above for `tests/it/files/session_peer_tables.rs`
    # (a peer's subscriber interests, answered from the session's own
    # subscriptions, filled through a slot's tables).
    # Fixed-memory step S6, the exhaustion cases of the N-session pool: the row above
    # also runs `tests/session_pool_exhaustion.rs` (the acceptor's side, which needs
    # the listener the slot profile compiles in). The dialler's side,
    # `tests/session_dial_exhaustion.rs`, needs the socket pool as well
    # (`static-link-storage`, whose own row above is a different profile), so it is a
    # row of its own: the file's `required-features`, and the target by name.
    "wz-session-lwip|hook|\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage\
        |--test=session_dial_exhaustion"
    # Decision D4 on the fixed-memory host (`tests/it/files/session_dial_for_a_node.rs`, Round
    # 3542): the same profile as the dialler's row above, which is the file's
    # `required-features`, and the target by name.
    "wz-session-lwip|hook|\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage\
        |--test=session_dial_for_a_node"
    # S9c: the multicast pump on the slot profile (`tests/multicast_slot.rs`): its
    # reply queue and its cell table, with the group socket out of the static pool.
    # The file's `required-features`; the group transport and a reply variant that
    # inhabits the queue are what it adds to the dialler's row above.
    "wz-session-lwip|hook|\
        codec-push,\
        codec-response-final,\
        session-slot,\
        static-link-storage,\
        transport-multicast\
        |--test=multicast_slot"
    # S9c: the admin node of the slot profile, whole (`tests/admin_node_slot.rs`): the
    # file's `required-features`, which add both halves of the admin surface to the
    # dialler's row above.
    "wz-session-lwip|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-close,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        static-link-storage\
        |--test=admin_node_slot"
    # R3080 — the MCU session shell, split out of the row above with its tests.
    # Seventeen of its twenty tests are feature-gated (the admin node and its host
    # and status documents need both adminspace features, the application layer
    # needs the Put arm and the queryable chain), and the first census after the
    # split found NO leg running them: the row above counts only what stayed in
    # the lwIP crate. `test-support` is the in-memory network, whose own tests run
    # at default features and which a sibling's tests turn on.
    "wz-session-mcu|hook|\
        adminspace-core,\
        adminspace-write,\
        codec-push,\
        codec-response,\
        codec-response-final,\
        lifecycle-close,\
        lifecycle-reset,\
        lifecycle-status,\
        lifecycle-verbs,\
        liveliness-token,\
        pubsub-put,\
        query-get,\
        query-queryable,\
        test-support,\
        transport-keepalive\
        |"
    # S9b: the shell on the slot profile with the admin surface, for
    # `tests/admin_reply_fits.rs` and the fixed admin node (`admin_fixed`): the
    # node's admin GET at zero allocations through its own queryable, status and
    # host, and the refusals of a leg, a status row and an identity. `session-slot`
    # is a selector that drops the tests built on `Rc` handles, so the row is its own.
    # `test-support` carries the lifecycle contract's table, which
    # `tests/admin_open_query.rs` holds the in-band open query to (D7): the file
    # compiles on exactly this profile, so no row above reaches that test. The three lifecycle verbs
    # add the in-band table of close, reset and status and the tests of what a build binds, which
    # exist only with all three beside the slot profile.
    "wz-session-mcu|hook|\
        adminspace-core,\
        adminspace-write,\
        lifecycle-close,\
        lifecycle-reset,\
        lifecycle-status,\
        session-slot,\
        test-support\
        |"
    # The client node on the slot profile written once for every platform
    # (`slot_node`): its round watch, its identity and handshake, and the
    # registration of its documents. The module needs `client-core` beside
    # `session-slot`, which no row above names; `query-get` compiles the wake an
    # application that asks gives the node, so the tests run over that build too. `group` is the
    # node as a member of a multicast group (`slot_group`: what a publisher offers each period and the
    # members the pump reports); it implies `client-slot` and names `transport-multicast` and
    # `codec-push`, which no row above selects together with the slot profile. `client-verbs` is the
    # node that binds the verbs it was declared with (`slot_node`'s test of their keys, which the
    # census found claimed by no row: the module's other features do not imply it).
    "wz-session-mcu|hook|\
        client-slot,\
        client-verbs,\
        group,\
        query-get\
        |"
    # The group pump and its queue on the heap profile (`group_drive::`): a datagram the socket
    # has no room for kept for the next step with the beacon behind it, the queue bounded by its
    # lanes, and the most urgent lane written first. `transport-multicast` builds the module and
    # `codec-push` the items; the row above is the slot profile, where none of this is built.
    "wz-session-mcu|hook|codec-push,transport-multicast|group_drive::"
    # And with `multicast-send-hold`: the datagram the socket has no room for is held for the
    # next step, where the row above drops it and says so (`group_drive::driver::tests::`).
    "wz-session-mcu|hook|codec-push,transport-multicast,multicast-send-hold|group_drive::"
    # And with `transport-batching`: the group's batch window holds the session's messages in one
    # frame until it is flushed (`group_drive::stage::tests`), and the rest of the group's suite
    # runs with the window built and closed, a JOIN and a Close each flushing what it holds first.
    "wz-session-mcu|hook|codec-push,transport-batching,transport-multicast|group_drive::"
    # The face departures held for the watchers of the session's faces (`face-departures`, off by
    # default since a build with no watcher holds none): the dial role's lost link waiting in
    # `Departing` until its owner tells it (`link_life::`). A group's members are told from the
    # face table's peer rows, so no group admission and no MCU group drive reads it. NOT YET MEASURED.
    "wz-session-core|hook|session-unicast,face-departures|link_life::"
    # A retry paced by the schedule its owner states (`retry-schedule`): its first wait, factor and
    # ceiling, and a session that dials again waiting longer each round until a link is up.
    "wz-session-core|hook|retry-schedule,session-unicast|link_life::"
    # A core built for a zenoh preset (`limits-zenoh`) takes zenoh's own unicast batch, read in the
    # integration target (`files::zenoh_preset_limits`), as `caps.rs` reads no stated limit.
    "wz-session-core|hook|limits-zenoh|--test=it"
    # And with `transport-stats`: what the pump receives and what it and the stage send are counted
    # into the counters the holder attached, as the socket takes or hands in each datagram. The
    # stage's replies join it (`group_drive::stage::tests`): a reply handed or written as its parts
    # is `codec-response`'s, with its final beside it as a group's reply always has, and a token's
    # `liveliness-token`'s. The heap set made the census list those tests, which no row built
    # before.
    "wz-session-mcu|hook|\
        codec-push,\
        codec-response,\
        codec-response-final,\
        liveliness-token,\
        transport-multicast,\
        transport-stats\
        |group_drive::"
    # A node that declares liveliness tokens (`declare-token`): its tokens are declared after its
    # documents, mirrors and subscriptions, and more of them than the node declares stop it; without
    # the feature a token is refused by name. `slot_node` is built with `client-slot`.
    "wz-session-mcu|hook|client-slot,declare-token|slot_node::"
    # The client on the heap profile (`client-node`, `client_node::`): what it registers is declared
    # once per session over the in-memory network, and a query on a registered key is answered.
    "wz-session-mcu|hook|client-node|client_node::"
    # The listener's lanes with the pool mark kept (`pool-monitor`): the most lanes that belonged to
    # a session at once is noted as each is reserved, and stays when they are let go
    # (`slot_listener::tests::the_lanes_mark_the_most_held_at_once`). `session-slot` builds it.
    "wz-session-mcu|hook|session-slot,pool-monitor|slot_listener::"
    # S9d: the receive path of the slot profile lends the control records (a
    # Declare, an Interest, a ResponseFinal) where their frame lies, and every
    # registry that consumes one reads the lent form and the owned form through one
    # body. Two things only this profile reaches: the walk of every record kind
    # (`network_message::record_walk_tests::control`, the lent walk against the
    # owned one, extension refusals included) and the registry-by-registry
    # equivalence (`declare::lent_tests`). `session-slot` is a selector, so the row
    # is its own; the features are the codecs and registries those tests name, and
    # the filter is EMPTY so a test added later is claimed without touching the row.
    "wz-session-core|hook|\
        codec-close,\
        codec-declare,\
        codec-frame,\
        codec-init-body,\
        codec-keep-alive,\
        codec-open-body,\
        codec-push,\
        codec-request,\
        codec-response,\
        codec-response-final,\
        declare-queryable,\
        declare-subscriber,\
        liveliness-get,\
        liveliness-subscriber,\
        liveliness-token,\
        pubsub-put,\
        query-queryable,\
        session-slot,\
        session-unicast,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive\
        |"
    # `pool-monitor` and `declarations-synced-event` each switch ONE test on in the crate
    # (`pool_gauge::tests::the_mark_only_rises_and_saturates`,
    # `decl_sink::tests::synced_sinks_tell_each_observer_in_install_order_and_forget_a_removed_one`),
    # and no row above names either, which the census said, hosted:
    #
    #   nondefault-tests: FAIL -- wz-session-core has 2175 test(s) only a feature
    #     build reaches; legs run 2173 and SKIPS excuses 0, leaving 2 claimed by
    #     NOTHING.
    #
    # Two rows, one per feature, because neither is a selector and neither changes what a
    # test of the other means. The filters are the modules' paths, so a test added to either
    # module later is claimed without touching the rows.
    "wz-session-core|hook|pool-monitor|pool_gauge::"
    # The links of a transport the program supplies: the table and its lifecycle machine
    # (`app_link_table::`) and the transport object both engines read (`app_transport::`), each
    # module gated on `app-link` alone.
    "wz-session-core|hook|app-link|app_link_table::"
    "wz-session-core|hook|app-link|app_transport::"
    # The cooperative engine's links over the program's transport (`app_link::`, `app-link`), with
    # the host's parked waits, which the open bounded by the session's clock is.
    "wz-runtime-coop|hook|app-link|app_link::"
    # The cooperative engine's groups over raw Ethernet (`raweth`): the joiner's choice of device,
    # a datagram framed for its entry and a frame read from a named source, and the route of a
    # fragment a full device left (`reassembly`). The filter is the module path. The mapping's
    # entries are keyexprs, and the tests route by a `**` entry, which only a build with the
    # double wildcard reads as one (`keyexpr-wildcard-double`).
    "wz-runtime-coop|hook|raweth,reassembly,keyexpr-wildcard-double|raweth_group::"
    "wz-session-core|hook|declarations-synced-event|decl_sink::"
    # The in-place receive that delivers only what it can lend (`rx-lent-only`, a selector): a
    # Push or a Response the lent form cannot carry is refused where it lies and counted, which the
    # tests of the two lent deliveries assert in this build where every other asserts the owned
    # projection. The filters are the two modules' paths. A Push and a Response are lent only by a
    # build that reads them off the wire (`rx-push`, `rx-response`), which their tests need.
    "wz-session-core|hook|rx-lent-only,pubsub-put,query-reply,rx-push,rx-response|pubsub::in_place::"
    "wz-session-core|hook|rx-lent-only,pubsub-put,query-reply,rx-push,rx-response|reply::in_place::"
    # The key ids every node of a deployment shares and the reader of a document's `zext/key-ids`
    # (`shared_key_ids`, a module built with `shared-key-ids` alone). Pure functions over a
    # dictionary and a parsed document; the filter is the module path. Its reply-frame tests also
    # need `codec-response` and its registry tests `pubsub-put`, so the leg builds both.
    "wz-session-core|hook|shared-key-ids,codec-response,pubsub-put|shared_key_ids::"
    # A reply whose key a deployment's shared ids name (`lent_response`'s mirrored key): written by
    # the direct writer as the codec's owned reply names it. Its test is built with
    # `shared-key-ids`; the filter is the module path.
    "wz-session-core|hook|shared-key-ids,codec-response|lent_response::"
    # A reply that mirrors its query's key, built and read back in either key space
    # (`response_build`'s aliased response, `shared-key-ids` beside `codec-response`). The build
    # of the row above, on the module path.
    "wz-session-core|hook|shared-key-ids,codec-response|response_build::"
    # The unicast receive's per-path counts (`rx-in-place`, which the cooperative runtime forwards):
    # a receive built in place starts with none, and each path is counted under its own name. The
    # filter is the module path. The module is built with `storage-profile` and `session-unicast`.
    "wz-session-core|hook|storage-profile,session-unicast,rx-in-place|unicast_rx::"
    # The one-face session's transport handed a datagram (`rx-in-place`), over a real session's
    # machine and actions: the application layer's deadline is raised before the datagram is read,
    # and the receive counts the path it took. The bundle's tests build with a handshake codec
    # (`codec-init-body`), and the kept datagram's test reads two KeepAlives over two lends, which
    # a build without their codec (`codec-keep-alive`) takes for a framing error. A lowlatency
    # peer's lean unit of data keeps its lease only where the lean receive is built
    # (`transport-lowlatency`), so that test needs the feature too; the filter is the test
    # module's path.
    "wz-session-core|hook|storage-profile,session-unicast,rx-in-place,codec-init-body,codec-keep-alive,\
transport-lowlatency|session_actions::bundle_tests::unicast_transport::"
    # The one record view of the receive: the record fan that hands a lent record to the planes its
    # kind names (`slot_observer::tests::the_record_fan_*`), and a Declare read as its view, its two
    # chains judged by the one chain hook (`ext_admit::tests::the_chain_hook_*`). Both are tests of
    # the build that lends its control records, which no default build is. The test module reads a
    # unicast session's frames (`codec-frame`, `session-unicast`).
    "wz-session-core|hook|\
        storage-profile,codec-push,codec-declare,pubsub-put,declare-subscriber,\
        codec-frame,session-unicast,rx-control|slot_observer::tests::the_record_fan"
    "wz-session-core|hook|\
        storage-profile,codec-frame,codec-declare,rx-control,\
        session-unicast|ext_admit::tests::the_chain_hook"
    # A face its own thread steps, its units read where they lie (`face_pump::tests::`).
    "wz-runtime-tokio|hook|session-unicast-accept|face_pump::tests::"
    # The limits a creator states to the tables it opens (`limits::enforcement::`): the bounds
    # read by the key-id dictionary and the link's noted requests (`shared-key-ids`) and by the
    # program's links (`app-link`) are tests no other row builds. The tables are handed frames,
    # so the build names the receive they are lent through (`codec-frame`, `session-unicast`).
    "wz-session-core|hook|shared-key-ids,app-link,codec-frame,session-unicast|limits::enforcement::"
    # The three request slots a build may or may not honour (`query-target`, `query-timeout`,
    # `query-consolidation`): each test of `query_options::` asserts the slot read and carried in
    # this build and dropped in one without it, which the crate's wide row above builds (`query-get`
    # without the three).
    "wz-session-core|hook|query-target,query-timeout,query-consolidation|query_options::"
    # The endpoint list a node dials (`connect_endpoints::`, a module built with `connect-endpoints`
    # alone): a group's count of its entries and the bounds that refuse on every backing.
    "wz-session-core|hook|connect-endpoints|connect_endpoints::"
    # An engine that lends a parameter's bytes at the open (`limits-lent-at-open`, a selector the C
    # library's cooperative engine names): the domain of such a parameter stops at the build's value
    # and a value past it is refused by the capacity's name. The one test that reads the selector
    # runs in the default build on the declared range; this row runs it on the lent one.
    "wz-session-core|hook|limits-lent-at-open|\
limits::tests::a_parameter_lent_at_the_open_stops_at_the_builds_value_where_it_is_lent"
    # The same selector over a bound an open counts (an entity table, the faces): its domain stops
    # at the build's value and the pico presets hold none past it.
    "wz-session-core|hook|limits-lent-at-open|\
limits::tests::a_bound_an_open_counts_stops_at_the_builds_value_where_it_is_lent"
    # The key expressions a session declared, kept on the session for every link
    # (`session-keeps-keyexprs`, a selector the C library's cooperative engine names): a link of such
    # a build has no room for a table and records nothing it is told, where the default build's link
    # records. `session-unicast` and the two declaration features are what a link's table is built
    # with. The filter is the module path.
    "wz-session-core|hook|session-keeps-keyexprs,session-unicast,declare-keyexpr,declare-undeclare|\
declared_keyexprs::"
    # Three switches of the session core that no row above turned on, which the feature-legs gate
    # (`nondefault_feature_legs_gate.py`) refuses; each row runs tests that read its switch.
    #
    # `action-trace`, the session machine's action counters: the action bundle over a runtime of
    # the crate's own runs actions through the machine's binding and reads each count back through
    # `trace_snapshot`. The crate's test build already turns the feature on through its
    # dev-dependency on itself, so this row is the one that names it; `session-unicast` is the
    # bundle's. The filter is the module path.
    "wz-session-core|hook|session-unicast,action-trace|session_actions::bundle_tests::action_trace::"
    # `lease-expiry-close`, the Close a session sends its peer when the peer's lease expires: the
    # bundle drives an established session to the expiry through its timers and reads what its link
    # was handed, a Close carrying EXPIRED with the switch and nothing without it, so the module runs
    # in both builds. `codec-close` is the Close's codec, `session-unicast` the bundle's. The filter
    # is the module path.
    "wz-session-core|hook|session-unicast,codec-close,lease-expiry-close|session_actions::bundle_tests::lease_expiry::"
    "wz-session-core|hook|session-unicast,codec-close|session_actions::bundle_tests::lease_expiry::"
    # `peer-row-pools`, the rows of the lent tables kept in pools the faces of a session share: its
    # own tests are in `peer_tables` and `id_map`, and it changes the backing of every lent table the
    # other tests build, so the filter is EMPTY. `declare-subscriber` is what the pooled interest and
    # declaration tests of `peer_tables` name beside it.
    "wz-session-core|hook|peer-row-pools,declare-subscriber|"
    # `reply-egress-gate`, the egress admission of the replies a session sends: a Response the
    # installed gate denies never reaches the link, one it admits is written, and with the gate
    # taken away it is written unasked. `codec-response` is the reply's codec, `session-unicast`
    # the bundle's. The filter is the module path.
    "wz-session-core|hook|session-unicast,codec-response,reply-egress-gate|\
session_actions::bundle_tests::reply_egress_gate::"
    # The egress gate a link's owner installs on everything the link sends
    # (`SessionLinkActions::set_egress_gate`, under the same `reply-egress-gate`): each kind of
    # send it refuses is not written and the same send it admits is, a key named by an id the link
    # declared is read as its literal, and a link with no gate of its own judges nothing but its
    # replies. The codecs and declarations are the sends the tests make.
    "wz-session-core|hook|session-unicast,codec-push,codec-request,codec-response,\
declare-subscriber,declare-keyexpr,declare-undeclare,declare-interest,reply-egress-gate|\
session_actions::bundle_tests::egress_gate::"
    # The QoS a link's egress gate gives what it admits (`egress-qos-overwrite`): each send of a
    # message it gives one writes what the same send of a message carrying it writes.
    "wz-session-core|hook|session-unicast,codec-push,codec-request,codec-response,\
declare-subscriber,declare-keyexpr,declare-undeclare,declare-interest,reply-egress-gate,\
egress-qos-overwrite|session_actions::bundle_tests::egress_gate::overwrite::"
    # The group session's core with the three declaration planes and no Put body op
    # (`session-multicast` and the peer-declare registries, without `pubsub-put` or
    # `pubsub-delete`). Every other row that compiles the observer's cross-talk tests has a Put
    # body op on, so the Push those tests drive was always delivered there; in this build the
    # Push is parsed and delivers no sample, which the tests assert, while the declaration planes
    # still resolve the same frame through both id spaces. The tests read a group's frames, which
    # a build reads with its Join and Close codecs (`wz_group_frames`). The filter is the module
    # path. NOT YET MEASURED.
    "wz-session-core|hook|\
        codec-close,\
        codec-declare,\
        codec-frame,\
        codec-join,\
        codec-push,\
        codec-response,\
        codec-response-final,\
        declare-final,\
        declare-queryable,\
        declare-subscriber,\
        declare-undeclare,\
        liveliness-token,\
        session-multicast,\
        transport-stats\
        |observer::tests::cross_talk::"
    # A group's batching send with no unicast session: the batch flush and the open batch's close
    # are `transport_tx`'s, which a group sends through too, so the frame reliability they read
    # must be built where a group batches (`frame_encode::frame_wire_reliability`). No row above
    # builds batching without `session-unicast`. The tests' dev-dependencies add the lending
    # transmit (`transport-tx-lend`), whose open batch's close reads it as well. The filter is the
    # group conduit tests' module path.
    "wz-session-core|hook|\
        alloc,\
        codec-close,\
        codec-frame,\
        codec-join,\
        codec-push,\
        session-multicast,\
        storage-profile,\
        transport-batching\
        |transport_tx::group_conduit_tests::"
    # A group member's declarations scoped by the member (`multicast_member_scope::`), with the
    # read whose sink a walk hands a lent payload through and stops where it says: that test is
    # built only with the in-place receive (`rx-in-place`) beside the multicast session's codecs,
    # which no row above names together. The filter is the module path.
    "wz-session-core|hook|\
        codec-close,\
        codec-declare,\
        codec-frame,\
        codec-join,\
        rx-in-place,\
        session-multicast\
        |multicast_member_scope::"
    # The storage plane is the wz-storage crate's (server-layer split, steps 2-4), and its
    # gated tests went with it: the plugins document reader's (step 3) and the history,
    # strip-prefix, replication, aligner, wildcard and garbage-collection subsets (step 4),
    # which the core's wide leg ran before under these same feature names. One leg with
    # every feature on, as the core's was; no filter, so a test added there later is
    # claimed without touching the row.
    "wz-storage|hook|\
adminspace-config-hotreload,\
storage-aligner,\
storage-history,\
storage-mgr-garbage-collection,\
storage-mgr-strip-prefix,\
storage-mgr-wildcard-updates,\
storage-replication|"
    # The admin space is the wz-admin crate's (server-layer split, steps 6 and 7), and its
    # tests went with it; the core's wide leg ran them before under these same feature names.
    # No filter, so a test added there later is claimed without touching the row.
    "wz-admin|hook|\
adminspace-config-hotreload,\
adminspace-core,\
adminspace-introspection-handlers,\
adminspace-metrics,\
adminspace-plugins-handlers,\
adminspace-router-linkstate,\
adminspace-write,\
session-unicast|"
    # S9b, row R7: the admin surface on the core's fixed backing with the Err reply, the build
    # the core's own row of that name ran it in, and the proof file `tests/admin_reply_fits.rs`,
    # whose `required-features` are this core build.
    "wz-admin|hook|\
adminspace-core,\
wz-session-core/bounded-heapless,\
wz-session-core/codec-push,\
wz-session-core/codec-declare,\
wz-session-core/codec-request,\
wz-session-core/codec-response,\
wz-session-core/codec-response-final,\
wz-session-core/declare-queryable,\
wz-session-core/declare-subscriber,\
wz-session-core/declare-undeclare,\
wz-session-core/liveliness-get,\
wz-session-core/liveliness-subscriber,\
wz-session-core/liveliness-token,\
wz-session-core/pubsub-delete,\
wz-session-core/pubsub-put,\
wz-session-core/query-queryable,\
wz-session-core/query-reply-err|"
    # S9d, the end-to-end half: `wz-session-lwip`'s `tests/slot_control_records.rs`
    # drives a real session pair on the host lwIP loopback and counts one acceptor
    # iteration per control record. It names `codec-response-final` beside the slot
    # row's features, so it is a row of its own, the file selected by name.
    "wz-session-lwip|hook|\
        codec-close,\
        codec-response-final,\
        declare-subscriber,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive\
        |--test=slot_control_records"
    # The same datagrams on the slot profile built with NO allocator: `-default` drops the
    # crate's default `alloc`, so no crate of the session tier links it, and the file's own
    # `cfg` is `not(alloc)`. The walk that reads a datagram on where it lies is compiled by no
    # other leg.
    "wz-session-lwip|hook|\
        -default,\
        codec-close,\
        codec-response-final,\
        declare-subscriber,\
        pubsub-put,\
        session-slot,\
        session-unicast-accept,\
        session-unicast-open,\
        transport-keepalive\
        |--test=slot_frames_without_alloc"
    # ── R2156 (item 543): wz-ap-demo's SECOND leg, and the HANDOFF ──────
    #
    # The row above runs the config surface at ONE feature, because the guard it
    # exists for needs a narrow build. Everything else this crate gates lives
    # across seven modules and four integration binaries -- MEASURED: a leg at
    # the five router/quic/adminspace features left 18 of the 65 unclaimed, so
    # "the modules a filter can name" was the wrong unit. This leg takes the
    # whole crate at every non-default feature instead.
    #
    # The fifth field is the HANDOFF: this leg does not run the zero-population
    # guard, because at 44 features no key is dropped, the guard has no subject
    # and fails BY DESIGN -- which is the same fact the header cites for refusing
    # `--all-features` legs. The narrow leg above runs it where it means
    # something. `--census` verifies the handoff rather than trusting it: a
    # per-leg skip whose test no OTHER leg runs is refused, so this field cannot
    # become a quiet way to drop a test.
    "wz-ap-demo|hook|\
        adminspace-config-hotreload,\
        adminspace-introspection-handlers,\
        adminspace-metrics,\
        adminspace-plugins-handlers,\
        adminspace-read,\
        adminspace-router-linkstate,\
        adminspace-write,\
        advanced,\
        group,\
        locator-iface,\
        namespace,\
        plugin-dynamic-loading,\
        preset-ap-full,\
        query-attachment,\
        quic,\
        quic-datagram,\
        router-connect-reconcile,\
        router-hat-router,\
        router-multicast-faces,\
        routing-interceptor-hotreload,\
        routing-interest-pending-gc,\
        routing-peer,\
        routing-router,\
        routing-router-hat,\
        routing-routes,\
        routing-token-tables,\
        scouting-active,\
        scouting-responder,\
        session-extcompression,\
        session-extqos,\
        session-extshm,\
        storage-backend,\
        storage-backend-filesystem,\
        storage-mgr-dynamic-volume-loading,\
        time-hlc,\
        tls,\
        transport-link-unixpipe,\
        transport-lowlatency,\
        transport-multilink,\
        transport-qos,\
        unixsock,\
        vsock,\
        ws,\
        zenoh-config\
        ||args::stock_config_tests::a_key_that_is_read_while_reaching_nothing_is_not_reported_as_applied"
    # ── R2156 (item 543): wz-runtime-tokio's WIDE leg ───────────────────
    #
    # The largest population in the workspace. `--all-features` is RED here, but
    # MEASURED: exactly TWO tests out of 1323. Excluding a whole FEATURE for two
    # tests would excuse hundreds of innocent ones, so the leg keeps every feature
    # and the two are named in SKIPS below -- the SET is pinned, not a count, and
    # each name carries what was measured about it.
    # `access-qos-overwrite` joins with the `qos/network` interceptor (`d87febab`): its fifteen
    # tests (`interceptor::qos_overwrite::tests`, and the document compile of a `qos/network`
    # item) are built by that feature alone, and the census of the hosted run of 017e3c71 named
    # all fifteen unclaimed.
    # `event-ring` joins for the snapshot service's test of the event log it is handed
    # (`resource_snapshot_host::tests`), which asks for that feature beside `resource-snapshot`;
    # the census of the hosted run of 549d294fa named it unclaimed.
    # `declarations-synced-event` and `remote-declaration-watch` join for the declaration
    # listener's synced event and the peer it names (`session::tests`, three tests); the census
    # of the hosted run of d7dc86a826 named all three unclaimed.
    "wz-runtime-tokio|lane|\
        access-acl,\
        access-acl-multicast,\
        access-downsampling,\
        access-extauth-pubkey,\
        access-extauth-usrpwd,\
        access-qos-overwrite,\
        access-quota,\
        adminspace-config-hotreload,\
        adminspace-core,\
        adminspace-introspection-handlers,\
        adminspace-metrics,\
        adminspace-plugins-handlers,\
        adminspace-read,\
        adminspace-router-linkstate,\
        adminspace-write,\
        config-mutate-runtime,\
        declarations-synced-event,\
        event-ring,\
        ext-pubsub-advanced-cache,\
        ext-pubsub-advanced-history,\
        ext-pubsub-advanced-publisher,\
        ext-pubsub-advanced-recovery,\
        ext-pubsub-advanced-subscriber,\
        ext-pubsub-group-membership,\
        ext-pubsub-sample-miss-detection,\
        ext-pubsub-serde-codec,\
        live-capture,\
        liveliness-get,\
        locator-iface,\
        multicast-declarations,\
        plugin-dynamic-loading,\
        pubsub-ts-stack,\
        reassembly,\
        remote-declaration-watch,\
        reply-source-info,\
        resource-snapshot,\
        router-connect-reconcile,\
        router-multicast-faces,\
        routing-accept,\
        routing-gossip,\
        routing-interceptor-hotreload,\
        routing-interest-pending-gc,\
        routing-namespace,\
        routing-peer,\
        routing-router-hat,\
        routing-routes,\
        routing-token-tables,\
        runtime-tokio-uring,\
        runtime-zero-copy,\
        scouting-active,\
        scouting-responder,\
        scouting-static,\
        session-extauth,\
        session-extcompression,\
        session-extqos,\
        session-extshm,\
        storage-aligner,\
        storage-backend,\
        storage-backend-filesystem,\
        storage-history,\
        storage-mgr-complete-flag,\
        storage-mgr-dynamic-volume-loading,\
        storage-mgr-garbage-collection,\
        storage-mgr-multi-storage-host,\
        storage-mgr-strip-prefix,\
        storage-mgr-wildcard-updates,\
        storage-replication,\
        switchboard,\
        time-hlc,\
        transport-compression,\
        transport-fragmentation,\
        transport-link-quic,\
        transport-link-quic-datagram,\
        transport-link-raweth,\
        transport-link-serial,\
        transport-link-tls,\
        transport-link-tls-keylog,\
        transport-link-udp-reliable,\
        transport-link-unixpipe,\
        transport-link-unixsock,\
        transport-link-vsock,\
        transport-link-ws,\
        transport-lowlatency,\
        transport-multicast,\
        transport-multilink,\
        transport-qos,\
        transport-shm,\
        transport-stats,\
        zenoh-config\
        |"
    # ── R2448 (open-debt items 695 / 374): the first COMBINATION leg ────
    #
    # Every row above names features to turn ON, and the widest of them turns on
    # ALL of them -- which is why the header lists "a defect that needs feature A
    # on and B off" as structurally out of reach (item 374). This row is the
    # first one whose POINT is a feature left OFF: `reassembly` without
    # `transport-fragmentation`. It is not a wider build, it is a DIFFERENT one,
    # and the wide leg above cannot reach it precisely because it is wide.
    #
    # MEASURED, and this leg exists because the measurement was a red: hosted
    # Layers C3 and C1q both died on
    # `error[E0425]: cannot find function 'build_fragment_wire'`, ONE defect in
    # two lanes, for fourteen consecutive completed runs. R2417 moved the
    # multicast fragment-RX fixture onto the production wire composer, which was
    # gated `transport-fragmentation`; the fixture's own module is gated
    # `reassembly`. Nothing local built that pair -- pre-push gate 3 is default
    # features (which has neither) and gate 7 is `--all-features` (which has
    # both), so the ONE combination that breaks sat between the two local gates
    # for the whole window.
    #
    # `hook`, not `lane`: the filter is one module and the whole leg is
    # MEASURED at 33 tests. The two features are named rather than derived
    # because a derived pair would drift into "all of them" -- the tautology the
    # header refuses `--all-features` for.
    #
    # ⚠ This does NOT close item 374. It pins ONE point of the combination
    # space, chosen because a red named it. The general instrument -- something
    # that DERIVES which pairs are worth building -- is still absent, and the
    # honest reading of this row is that the combination axis now has a
    # population of one where it had none.
    "wz-runtime-tokio|hook|transport-multicast,reassembly|multicast_glue"
    # Links over a transport the program supplies (`app_link::`, 13): the module is
    # `transport-link-app`'s, its datagram tests `transport-link-udp`'s (a default) and its group
    # test `transport-multicast`'s.
    "wz-runtime-tokio|hook|transport-link-app,transport-multicast|app_link::"
    # A `TokioTime` over a time base the program supplies (`program-time`): the integration file
    # `tests/it/files/session_program_time.rs` (its readings, waits, timeouts and bounds on the
    # program's time, a session's lease timed by it in the drive loop), whose target covers every
    # test of the file, and the session's own test of the wait for stable declarations on that
    # time, by its path. The two rows share one feature set, so they share one build.
    "wz-runtime-tokio|hook|program-time|--test=session_program_time"
    "wz-runtime-tokio|hook|program-time|session::tests::a_stable_declarations_wait_on_program_time_ends_only_when_that_time_passes"
    # The router's routing events (`router_forward::routing_spans`, the router core's `router` with
    # `tracing-spans`) and the span a spawned task runs in (`runtime_pool::span_tests`, whose
    # claim is the `tracing-instrument` arm). The wide legs name neither tracing feature, so the
    # census named one test of each unclaimed. Each filter is its module path.
    "wz-router-core|hook|router,tracing-spans|router_forward::routing_spans::"
    "wz-runtime-tokio|hook|routing-router-hat,tracing-instrument,tracing-spans|runtime_pool::span_tests::"
    # ── R2967 — wz-capi-c's no-unstable arm ──
    #
    # `zenoh-c-no-unstable-api` is the axis that makes the C ABI match a zenoh-c
    # built WITHOUT its unstable API, and it is non-default, so a test behind it
    # is compiled and run by nothing at default features. `--census` said so the
    # moment BlockFirst gave the crate its first one
    # (`publisher::congestion_tests::a_block_first_sample_reads_as_drop_without_the_unstable_api`,
    # added by 34470cfd on 2026-09-29): 1 test claimed by no leg, which is hosted
    # Layer C1cn's verdict, not a warning. The decision the table asks for is
    # "widen a leg or say why not", and there is nothing to say why not: it is a
    # pure mapping assertion, quick and network-free. The filter is the MODULE, so
    # a test added beside it is covered without touching this row.
    "wz-capi-c|hook|zenoh-c-no-unstable-api|publisher::congestion_tests::"
    # ── R3506 — zenoh-keyexpr, the family crate that carries upstream's feature names ──
    #
    # `internal` gates the doc-hidden items zenoh's own crates use (`chunks`, `is_wild`) and
    # `unstable` the set-relation API (`relation_to`); both are non-default, so the changed-crate
    # gate at default features compiles the tests behind them to nothing, and no lane turned either
    # on. `--census` said so on the hosted run of the crate's first slice: two tests, among them
    # `key_expr::tests::chunks_come_from_both_ends`, claimed by no leg. The crate's whole test
    # target runs in about a second and touches no network, so the leg is `hook` and its filter is
    # empty: a test added to the crate under either feature is covered without touching this row.
    # The two features are named, one per line, because the table refuses `--all-features` (the
    # header says why): a feature added to the crate later must come here by a decision.
    "zenoh-keyexpr|hook|\
        internal,\
        unstable|"
    # ── zenoh-config, the configuration crate of the family ──
    #
    # `unstable` is the feature that reads a configuration file in TOML (`Config::from_file` refuses
    # a `.toml` without it), so the one test of that reader, `tests::test_toml_config_format`, is
    # behind it and no default-feature build runs it. The crate's tests take a few milliseconds and
    # touch the temp directory only, so the leg is `hook` and its filter is empty.
    "zenoh-config|hook|unstable|"
    # ── the top crate `zenoh`, which carries upstream's feature names (docs/zenoh-api-on-the-engine.md) ──
    #
    # `unstable` gates the cancellation token, the priority conversions and the selector accessors
    # of the unstable arm, and `internal` the doc-hidden items the builders use; both are
    # non-default, so the changed-crate gate at default features compiles the tests behind them to
    # nothing. The hosted census said so: five tests, among them `api::cancellation::test::
    # concurrent_cancel`, claimed by no leg. The tests of the crate open sessions on the loopback
    # and run in a few seconds, so the leg is `hook` and its filter is empty: a test added under
    # either feature is covered without touching this row. `shared-memory` is not named here: it
    # changes the types of the protocol and its differential is held in its own package
    # (`conformance/differential-shm`); the tests of the crate that exist only with it (the provider
    # of a session and what the configuration decides about it, slice Z7a, in two modules) are
    # run by the row below, whose filter is empty so that a test added in a third is run too, and
    # every other test of the crate runs with the feature on as well. MEASURED: 164 passed, 21 s.
    "zenoh|hook|\
        internal,\
        unstable|"
    "zenoh|hook|shared-memory,unstable|"
    # The configuration's `zext/key-ids`, which an open hands its session (`shared-key-ids`, no item
    # of the surface): the one test of the reader behind it, and the tests of the tokio engine's
    # session it is handed to (a shared link, its literal control, a node's refusal), whose names
    # all begin `the_members_`.
    "zenoh|hook|shared-key-ids|api::config::tests::the_members_key_ids_are_read_as_a_documents"
    "zenoh|hook|shared-key-ids|api::session::tests::the_members_"
    # The crate's sessions on the cooperative engine (`engine-coop`), which a build that also names
    # `engine-tokio` does not run, so the leg builds without the default features: the open, the
    # entities the engine carries, the refusals of what it does not, a blocking wait inside its
    # callback, and the four wz-only doors it carries. Without the default features no other leg
    # and no `--all-features` build compiles the module, so the census never counts it; the filter
    # is the module, so a test added there is run.
    "zenoh|hook|-default,engine-coop,transport_tcp,transport_udp,\
        link-restriction,\
        admission-retry,\
        targeted-query,\
        atomic-publish,\
        open-policies,\
        shared-key-ids|api::session::coop_engine::"
    # The same module where the build's defaults turn on the four policies those doors state, so a
    # statement each refuses above is taken, and carried to the engine, here.
    "zenoh|hook|-default,engine-coop,transport_tcp,transport_udp,\
        link-restriction,\
        admission-retry,\
        targeted-query,\
        atomic-publish,\
        @env:WZ_POLICY_ENTITY_LINK_RESTRICTION=on,\
        @env:WZ_POLICY_PUBLISHER_ADMISSION_RETRY=on,\
        @env:WZ_POLICY_TARGETED_QUERY=on,\
        @env:WZ_POLICY_MULTI_ROUTE_ATOMIC_TX=on|api::session::coop_engine::"
    # A watch of the faces on the cooperative engine, a door of `unstable`.
    "zenoh|hook|-default,engine-coop,transport_tcp,unstable|api::session::coop_engine::tests::a_face_"
    # Where the session's ports are reached, a port named 0 among them, and its transports.
    "zenoh|hook|-default,engine-coop,transport_tcp,unstable|api::session::coop_engine::tests::a_port_"
    # The span an open and a close are called in, carried onto the engine's threads and the
    # facade's close exactly when `tracing-instrument` is on (`span_witness::`): on the
    # cooperative engine without the feature, the control, in the build of the two rows above, and
    # with it; and on the tokio engine with it, where its test and the faces' (`tests::`) both
    # name `_opened_in_a_span_`. The default build runs the tokio engine's control.
    "zenoh|hook|-default,engine-coop,transport_tcp,unstable|api::session::span_witness::"
    "zenoh|hook|-default,engine-coop,transport_tcp,unstable,tracing-instrument|api::session::span_witness::"
    "zenoh|hook|tracing-instrument|_opened_in_a_span_"
    # ── a router's relayed Push, written once from the bytes it came as ──
    #
    # `wz-session-core`'s `encoded_push` is `codec-push`'s, which is not a default feature, so the
    # crate's default tests compile its tests to nothing: they went red unseen. Its stamp test is
    # `pubsub-timestamp`'s too, hence the second row; the filter is the module, so a test added
    # there is run without touching these rows.
    "wz-session-core|hook|codec-push|encoded_push::"
    "wz-session-core|hook|codec-push,pubsub-timestamp|encoded_push::"
    # The node at the far end of a message's link, carried by the views (`link-peer`): the module's
    # tests (`link_peer::`), which only that feature compiles.
    "wz-session-core|hook|link-peer|link_peer::"
    # What one link is opened with apart from the session's (`link-settings`): its statements
    # (`link_settings::`) and the origin the Open announces in place of the derived one
    # (`session_actions::bundle_tests::facts_lock::`); and the frames a link did not write, counted
    # on it (`link-loss-count`, with `codec-push`, whose frame the test hands the link). The
    # bundle's tests need `session-unicast` and a handshake body, which `link-settings` turns on.
    # One build for the three rows.
    "wz-session-core|hook|codec-push,link-loss-count,link-settings,session-unicast|link_settings::"
    "wz-session-core|hook|codec-push,link-loss-count,link-settings,session-unicast|session_actions::bundle_tests::facts_lock::"
    "wz-session-core|hook|codec-push,link-loss-count,link-settings,session-unicast|session_actions::bundle_tests::a_frame_the_link_did_not_write_is_counted_lost_on_it"
    # The application machine on a session's subscribers (`session`): the session's own puts and a
    # peer's drive it through the switchboard, on loopback sessions of the cooperative engine.
    "wz-ap-demo-app|hook|session|--test=switchboard_on_session"
)

# package|test-path|reason
#
# Tests a leg must NOT run, each with what was MEASURED about it. This is the
# only escape hatch, and it is deliberately the narrowest one available: a NAME,
# not a count and not a whole feature. `--census` refuses a row whose test no
# longer exists, so a rename cannot leave a silent excuse behind.
#
# A SKIPS row does double duty: the leg run passes `--skip <path>`, and the
# census treats the name as claimed. Both readings come from this one table, so
# "what we do not run" and "what we do not count" cannot drift apart.
SKIPS=(
    # A pinned OpenMetrics body. `transport-stats` adds four counters (tx_bytes,
    # rx_bytes, wz_tx_batches, wz_rx_batches) that the pinned text does not
    # carry, so the equality fails on a body that is CORRECT for the wider build.
    # Not a defect and not a network risk -- the pin simply describes a narrower
    # build than this leg makes.
    "wz-runtime-tokio|session::tests::declare_adminspace_metrics_get_returns_openmetrics_text|\
the pinned OpenMetrics text describes a build without transport-stats' four counters"
    # The `tls/` link of the COOPERATIVE engine through the pico ABI
    # (`tests/it/files/tls_coop_roundtrip.rs`, `tls-mbedtls`; a module of the merged target `it`,
    # so a row names its test by the path `-- --list` reports there). Mbed TLS is built from the
    # pinned submodules, a build no leg of this table spells: those that name a secure channel name
    # rustls's (`transport-link-tls`), beside which `tls-mbedtls` is refused. `run-ci.sh` runs
    # them in the lane `C1co tls os-host`, with 12 passed guarded; a row for each.
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_that_trusts_the_listeners_certificate_opens_a_session_that_carries_a_put_each_way|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_that_trusts_another_certificate_does_not_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::the_path_keys_open_the_session_the_base64_keys_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_path_that_names_an_empty_file_or_none_refuses_the_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_that_states_no_name_check_checks_the_listeners_name|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_locators_own_tls_keys_stand_over_the_sessions|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_listen_locators_own_tls_keys_make_its_listener|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_whose_roots_only_its_locator_names_opens_and_checks_the_name|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_of_a_host_name_checks_the_certificate_against_that_name|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::two_dial_locators_of_one_address_each_take_their_own_keys|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::two_dial_locators_that_differ_only_in_their_config_each_take_their_own_keys|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_locators_mutual_tls_keys_present_its_client_certificate|\
an Mbed TLS build's test, run by lane C1co tls os-host (12 passed guarded); this table's builds that name a secure channel name rustls's, beside which tls-mbedtls is refused"
    # The listener's event for a dropped handshake (`tests/tls_handshake_drop_event.rs`, needs
    # `tls-mbedtls` and `event-ring`): the same cooperative engine, run by lane C1co tls handshake
    # drop event, with 2 passed guarded.
    "wz-capi-pico|a_client_that_is_not_speaking_tls_is_dropped_and_the_event_log_is_told|\
an Mbed TLS build's test, run by lane C1co tls handshake drop event; no build of this table names tls-mbedtls"
    "wz-capi-pico|a_client_that_never_speaks_is_dropped_as_a_stall_and_the_event_log_is_told|\
an Mbed TLS build's test, run by lane C1co tls handshake drop event; no build of this table names tls-mbedtls"
    # The C ABI's node beside a REAL zenohd (`tests/it/files/router_node_zenohd_interop.rs`, a
    # module of the merged target `it`, named by its path there; needs `router-node`; the last
    # three also need `advanced` and `group`): `#[ignore]` because it
    # spawns `target/zenohd/zenohd`, which only Layer Z provisions, so a leg of this table, which
    # never passes `--ignored`, would run none of them. Layer Z runs the six with `--ignored`,
    # 6 passed guarded.
    "wz-capi-c|files::router_node_zenohd_interop::a_router_node_and_a_zenohd_forward_between_the_clients_of_each|\
a test that spawns a real zenohd, run by Layer Z with --ignored (6 passed guarded); this table never passes --ignored"
    "wz-capi-c|files::router_node_zenohd_interop::a_peer_node_that_keeps_a_south_relays_between_its_client_and_zenohd|\
a test that spawns a real zenohd, run by Layer Z with --ignored (6 passed guarded); this table never passes --ignored"
    "wz-capi-c|files::router_node_zenohd_interop::a_node_below_a_zenohd_learns_of_the_subscriber_and_queryable_beyond_it|\
a test that spawns a real zenohd, run by Layer Z with --ignored (6 passed guarded); this table never passes --ignored"
    # The last three (`advanced_and_group::`) hold a row of no kind: the module is
    # `cfg(not(feature = "zenoh-c-no-unstable-api"))`, which `--all-features` turns on, so the
    # census never lists them and a row naming one fails as a test that no longer exists. They
    # are run by Layer Z all the same, which is what the count of six guards.
    # The pico ABI's stress run (`tests/stability.rs`, needs `app-transport`): `#[ignore]` because
    # each test runs for its seconds and threads, bounded by the environment its lane sets, so a
    # leg of this table, which never passes `--ignored`, would run none of them. Layer S runs the
    # three with `--ignored`, 3 passed guarded.
    "wz-capi-pico|calls_on_every_thread_over_a_stream_that_blocks_splits_and_cuts_neither_stall_nor_leak|\
a stress run of seconds, run by Layer S with --ignored (3 passed guarded); this table never passes --ignored"
    "wz-capi-pico|calls_on_every_thread_over_datagrams_that_are_lost_or_blocked_neither_stall_nor_leak|\
a stress run of seconds, run by Layer S with --ignored (3 passed guarded); this table never passes --ignored"
    "wz-capi-pico|sessions_opened_and_closed_in_sequence_leave_no_allocation_behind|\
a stress run of seconds, run by Layer S with --ignored (3 passed guarded); this table never passes --ignored"
    # The pico ABI's memory legs (`tests/allocation_faults.rs`, needs `app-transport`): `#[ignore]`
    # because each sweep starts a process for every point of its call, and the traffic counts read
    # the process's allocations, so a leg of this table would run none of them. Layer S runs the
    # ten with --ignored on each engine, 10 passed guarded each time.
    "wz-capi-pico|z_open_meets_a_failed_allocation_at_every_point_of_its_call|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|z_declare_subscriber_meets_a_failed_allocation_at_every_point_of_its_call|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|z_declare_queryable_meets_a_failed_allocation_at_every_point_of_its_call|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|z_declare_publisher_meets_a_failed_allocation_at_every_point_of_its_call|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|z_put_meets_a_failed_allocation_at_every_point_of_its_call|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|z_get_meets_a_failed_allocation_at_every_point_of_its_call|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|puts_between_open_sessions_are_counted_for_their_allocations|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|gets_between_open_sessions_are_counted_for_their_allocations|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|the_left_behind_reading_counts_the_blocks_a_window_made_and_kept|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    "wz-capi-pico|a_declaration_that_meets_a_failed_allocation_leaves_none_of_its_blocks|\
a memory leg of Layer S, run by it with --ignored on each engine (10 passed guarded); this table never passes --ignored"
    # The allocations after open counted per operation family (`tests/no_heap_after_open.rs`):
    # `#[ignore]` because it counts the process's allocations, which Layer C1nh reads with
    # --ignored; the leg of the target runs the test beside it.
    "wz-capi-pico|allocations_after_open_are_counted_per_operation_family|\
Layer C1nh's measurement of a process's allocations, run by it with --ignored; this table never passes --ignored"
    # A session that listens and joins a group on the host's sockets, read in one run of its read
    # task (`tests::host_group::`, behind `group-host`, `listen`, `query` and `queryable`):
    # `#[ignore]` because it needs a multicast route on its host. Layer M runs the ignored tests
    # of `host_group::` with `group-host` alone, a build without the three, so no lane runs this
    # one yet.
    "wz-capi-coop|tests::host_group::a_quiet_read_reads_a_face_and_a_group_in_one_run|\
an ignored test that needs a multicast route on its host; Layer M builds host_group without listen, query and queryable; this table never passes --ignored"
)

if [[ ${#LEGS[@]} -eq 0 ]]; then
    echo "nondefault-tests: FAIL -- the LEGS table is empty. A gate with no" >&2
    echo "  population reports green about nothing; either restore the legs or" >&2
    echo "  delete this gate and say so." >&2
    exit 1
fi

# Whitespace is what lets a feature list be written one name per line.
leg_feats() { local f="${1}"; echo "${f//[[:space:]]/}"; }

# The `cargo test` arguments of a leg's feature field, in the array `LEG_FEATURE_ARGS`. The token
# `-default` builds the package WITHOUT its default features (`--no-default-features`): the one way
# a leg reaches code that only such a build compiles, as a profile with no allocator is for a crate
# whose default is `alloc`. A token `@env:NAME=VALUE` goes to the array `LEG_ENV`, the words
# `env` is handed before cargo; one that is not a `WZ_` word set to a value fails, so a typo is no
# leg built in the default environment. Every other token is a feature name. One function for the
# run and the census, so the two cannot build a leg two ways.
leg_feature_args() {
    local feats="$1" f
    local -a parts=() names=()
    LEG_FEATURE_ARGS=()
    LEG_ENV=()
    IFS=',' read -r -a parts <<<"$feats"
    for f in "${parts[@]}"; do
        if [[ "$f" == "-default" ]]; then
            LEG_FEATURE_ARGS+=(--no-default-features)
        elif [[ "$f" == @env:* ]]; then
            if [[ ! "${f#@env:}" =~ ^WZ_[A-Z0-9_]+=[^=]+$ ]]; then
                echo "nondefault-tests: FAIL -- '$f' is no \`@env:WZ_NAME=VALUE\` token" >&2
                return 1
            fi
            LEG_ENV+=("${f#@env:}")
        elif [[ -n "$f" ]]; then
            names+=("$f")
        fi
    done
    if [[ ${#names[@]} -gt 0 ]]; then
        LEG_FEATURE_ARGS+=(--features "$(IFS=','; echo "${names[*]}")")
    fi
}

# The `cargo test` arguments of a leg's filter field, in the array `LEG_FILTER_ARGS`.
#
# `--test=<file>` names an integration test FILE of the package; it goes through `wz_test_args`, so
# it is right wherever the package keeps the file (`tests/<file>.rs`, an executable of its own, or a
# module of a merged executable, `--test <target> files::<file>::`: one filter, where `--test=`
# was one argument). Anything else is one argument, as the row wrote it.
# shellcheck source=scripts/lib/test_target.sh
source "$here/test_target.sh"
leg_filter_args() {
    local pkg="$1" filter="$2"
    LEG_FILTER_ARGS=()
    [[ -z "$filter" ]] && return 0
    if [[ "$filter" == --test=* ]]; then
        wz_test_args "$pkg" "${filter#--test=}" || return 1
        LEG_FILTER_ARGS=("${WZ_TEST_ARGS[@]}")
    elif [[ "$filter" == --test-target=* ]]; then
        # A whole test target, every file of a merged one.
        LEG_FILTER_ARGS=(--test "${filter#--test-target=}")
    else
        LEG_FILTER_ARGS=("$filter")
    fi
}

# The row checks every leg passes before any leg runs, one spelling for the run and `--plan`.
# Each refusal ends the gate: a row that fails one is a table to fix, not a leg to report.
leg_filter_check() {
    local pkg="$1" filter="$2" leg_target
    # R2714b — A FILTER'S COVERAGE MUST BE STRUCTURAL, NOT A HABIT.
    #
    # A leg's filter decides which tests the leg runs, so a filter whose
    # coverage rests on how someone NAMES the next test silently drops that
    # test: the leg still passes and still prints a count, and only comparing
    # the count against the file says so. MEASURED: the
    # `session-close-ingress` row filtered on the bare name
    # `session_close_ingress`, R2714 added a test to that file whose name did
    # not carry it, and the leg reported `-> 8 test(s)` over a file of 9. The
    # test was executed by nothing.
    #
    # Four spellings carry their coverage by construction and are the only
    # ones admitted:
    #   * `--test=<target>`  -- the whole integration-test binary;
    #   * `--test-target=<target>` -- a whole test target by its Cargo name,
    #     every file of a merged one; admitted only when the package declares
    #     that target (a `[[test]]` of that name, or `tests/<target>.rs`), so a
    #     misspelled target is refused here rather than run as nothing;
    #   * a path containing `::` -- a module path, and every test under a
    #     module has it as a prefix by construction;
    #   * a bare name that IS a module of the package, for the same reason
    #     (`multicast_glue` is `src/multicast_glue.rs`, so every test inside
    #     it has `multicast_glue::` in its path).
    # A bare name that is NOT a module is a name prefix, and that is the one
    # this refuses -- by shape, so the next row cannot reintroduce it.
    if [[ "$filter" == --test-target=* ]]; then
        leg_target="${filter#--test-target=}"
        if [[ ! -f "$repo/crates/$pkg/tests/$leg_target.rs" ]] \
            && ! grep -A4 -F '[[test]]' "$repo/crates/$pkg/Cargo.toml" \
                | grep -qE "^name *= *\"$leg_target\""; then
            echo "nondefault-tests: FAIL -- leg '$pkg' filters on '$filter', but" >&2
            echo "  '$pkg' declares no test target '$leg_target' (no [[test]] of that" >&2
            echo "  name and no tests/$leg_target.rs): the leg would run nothing." >&2
            exit 1
        fi
    elif [[ -n "$filter" && "$filter" != --test=* && "$filter" != *"::"* ]]; then
        if [[ ! -f "$repo/crates/$pkg/src/$filter.rs" \
              && ! -f "$repo/crates/$pkg/src/$filter/mod.rs" ]]; then
            echo "nondefault-tests: FAIL -- leg '$pkg' filters on '$filter', which is" >&2
            echo "  a NAME PREFIX: it covers whatever the next test happens to be" >&2
            echo "  called, and a test named otherwise is run by nothing while this" >&2
            echo "  leg still reports a count and still passes." >&2
            echo "  Use \`--test=$filter\` for an integration-test file, or a module" >&2
            echo "  path -- both cover their tests by construction." >&2
            exit 1
        fi
    fi
}

leg_all_features_check() {
    local pkg="$1" feats="$2"
    # Refused BY NAME, not merely absent. `--all-features` in a leg would make
    # `--census` vacuous -- the population is DEFINED as what all-features lists,
    # so such a leg covers it by construction and the check could never fire
    # again. The header carries the argument; this is the guard that enforces it.
    if [[ "$feats" == *"all-features"* ]]; then
        echo "nondefault-tests: FAIL -- leg '$pkg' asks for all-features." >&2
        echo "  Name the features instead. A leg built with every feature on" >&2
        echo "  covers the census population BY CONSTRUCTION, which turns the" >&2
        echo "  census into a check that can never fail again." >&2
        exit 1
    fi
}

# The feature names of a row that its package does not declare refuse the gate. Cargo refuses such
# a build before it compiles anything, so a leg whose feature was renamed or removed under it fails
# for the row, not for the code, and only when it runs; this says so for every row, a deferred one
# too. A name is declared when the package's `[features]` table names it or an optional dependency
# gives it; `<dep>/<feature>` is another package's feature and is not looked up here.
leg_feature_check() {
    local pkg="$1" feats="$2" manifest="" m f
    local -a parts=()
    local -A declared=()
    # A package's directory is not always its name (`crates/wz-zenoh` is `zenoh`).
    for m in "$repo/crates/$pkg/Cargo.toml" "$repo"/crates/*/Cargo.toml; do
        [[ -f "$m" ]] || continue
        if [[ "$(awk '/^\[/ { p = ($0 == "[package]"); next }
                p && /^name *=/ { gsub(/^name *= *"|"$/, ""); print; exit }' "$m")" == "$pkg" ]]; then
            manifest="$m"
            break
        fi
    done
    if [[ -z "$manifest" ]]; then
        echo "nondefault-tests: FAIL -- leg '$pkg' names no package of crates/*/Cargo.toml." >&2
        exit 1
    fi
    while IFS= read -r f; do
        [[ -n "$f" ]] && declared["$f"]=1
    done < <(awk '
        /^\[/ {
            infeat = ($0 == "[features]")
            dep = ""
            if (match($0, /dependencies\.[A-Za-z0-9_-]+\]$/)) {
                dep = substr($0, RSTART + 13, RLENGTH - 14)
            }
            next
        }
        infeat && /^[A-Za-z0-9_-]+ *=/ { sub(/ *=.*/, ""); print; next }
        /^[A-Za-z0-9_-]+ *= *\{.*optional *= *true/ { sub(/ *=.*/, ""); print; next }
        dep != "" && /^optional *= *true/ { print dep }
    ' "$manifest")
    IFS=',' read -r -a parts <<<"$feats"
    for f in "${parts[@]}"; do
        [[ -z "$f" || "$f" == "-default" || "$f" == @env:* || "$f" == */* ]] && continue
        if [[ -z "${declared[$f]+x}" ]]; then
            echo "nondefault-tests: FAIL -- leg '$pkg' builds with feature '$f', which" >&2
            echo "  ${manifest#"$repo"/} does not declare: cargo refuses the leg before it" >&2
            echo "  compiles anything. Drop or rename the feature in the row." >&2
            exit 1
        fi
    done
}

# The `--skip` arguments of a leg, in the array `LEG_SKIP_ARGS`.
leg_skip_args() {
    local pkg="$1" handoff="$2" row sp spath h
    LEG_SKIP_ARGS=()
    # What this leg must not run: the package's SKIPS (nothing runs these) plus
    # this leg's own handoffs (another leg runs these).
    for row in "${SKIPS[@]}"; do
        IFS='|' read -r sp spath _ <<<"$row"
        [[ "$sp" == "$pkg" ]] || continue
        LEG_SKIP_ARGS+=(--skip "$spath")
    done
    if [[ -n "$handoff" ]]; then
        while IFS= read -r h; do
            [[ -n "$h" ]] && LEG_SKIP_ARGS+=(--skip "$h")
        done < <(tr ',' '\n' <<<"$handoff")
    fi
}

# The line a leg is named by in the gate's output; `LEG_ENV` as `leg_feature_args` left it.
leg_label() {
    local pkg="$1" feats="$2" filter="$3"
    echo "${LEG_ENV[*]+${LEG_ENV[*]} }$pkg --features <$(awk -F, '{print NF}' <<<"$feats")> ${filter:-<whole crate>}"
}

# Each leg this invocation runs, as one line of tab-separated fields for `nondefault_legs.py`: its
# index in LEGS, its key (`leg_keys`), its scope and its package, then its `@env` words, its feature
# arguments, its filter arguments and its `--skip` arguments, each list joined by the unit separator
# (0x1f, which no argument of a row holds), and its label. A leg out of scope is named in
# `deferred` instead. A row check that refuses ends the gate; a leg whose arguments cannot be
# spelled is left out and the function returns 1, as the leg failed in the run loop.
legs_us_join() {
    local IFS=$'\x1f'
    printf '%s' "$*"
}
emit_leg_records() {
    local out="$1" all="$2" leg pkg scope feats filter handoff idx=-1 failed=0
    : >"$out" || return 1
    leg_keys
    for leg in "${LEGS[@]}"; do
        idx=$((idx + 1))
        IFS='|' read -r pkg scope feats filter handoff <<<"$leg"
        feats="$(leg_feats "$feats")"
        handoff="${handoff//[[:space:]]/}"
        if [[ -z "$pkg" || -z "$feats" ]]; then
            echo "nondefault-tests: FAIL -- malformed leg row: '$leg'" >&2
            exit 1
        fi
        leg_filter_check "$pkg" "$filter"
        leg_feature_check "$pkg" "$feats"
        if [[ $all -eq 0 && "$scope" != "hook" ]]; then
            deferred+=("$pkg ${filter:-<whole crate>}")
            continue
        fi
        leg_all_features_check "$pkg" "$feats"
        leg_skip_args "$pkg" "$handoff"
        leg_feature_args "$feats" || { failed=1; continue; }
        leg_filter_args "$pkg" "$filter" || { failed=1; continue; }
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$idx" "${LEG_KEYS[$idx]}" "$scope" "$pkg" \
            "$(legs_us_join ${LEG_ENV[@]+"${LEG_ENV[@]}"})" \
            "$(legs_us_join ${LEG_FEATURE_ARGS[@]+"${LEG_FEATURE_ARGS[@]}"})" \
            "$(legs_us_join ${LEG_FILTER_ARGS[@]+"${LEG_FILTER_ARGS[@]}"})" \
            "$(legs_us_join ${LEG_SKIP_ARGS[@]+"${LEG_SKIP_ARGS[@]}"})" \
            "$(leg_label "$pkg" "$feats" "$filter")" >>"$out" || return 1
    done
    return "$failed"
}

# Every row's scope must be one of two words. A typo would otherwise read as
# "not hook", i.e. it would silently REMOVE a leg from the push gate -- the one
# direction a mistake here must never take.
for leg in "${LEGS[@]}"; do
    IFS='|' read -r _p _s _f _r _h <<<"$leg"
    if [[ "$_s" != "hook" && "$_s" != "lane" ]]; then
        echo "nondefault-tests: FAIL -- leg '$_p' has scope '$_s'; it must be" >&2
        echo "  'hook' or 'lane'. An unrecognised scope would drop the leg from" >&2
        echo "  the push gate without saying so." >&2
        exit 1
    fi
done

# Each leg's KEY, the name its weight is kept by in `c1bnl_leg_weights.tsv`, which the weight of
# its build key a hosted C1bnl shard is planned by sums (`nondefault_legs.py`): its package, its filter (`*` for the whole crate) and the CRC of its
# feature field, `~<n>` after a key an earlier row already took. A position in the table is no
# name for a leg: a row inserted above would hand every row after it another row's weight. A key
# moves only when its own row's package, filter or features change, and a row whose key the table
# does not have is planned at the median and named, as an unmeasured census member is.
LEG_KEYS=()
leg_keys() {
    local leg p f r n key
    local -A seen=()
    LEG_KEYS=()
    for leg in "${LEGS[@]}"; do
        IFS='|' read -r p _ f r _ <<<"$leg"
        p="${p//[[:space:]]/}"
        r="${r//[[:space:]]/}"
        key="$p:${r:-*}:$(printf '%s' "$(leg_feats "$f")" | cksum | awk '{printf "%08x", $1}')"
        n="${seen[$key]:-0}"
        seen[$key]=$((n + 1))
        (( n == 0 )) || key="$key~$n"
        LEG_KEYS+=("$key")
    done
}

# The legs' keys, one a line in table order: what a shard plans, and the names
# `c1bnl_leg_weights.tsv` is written in.
if [[ "${1:-}" == "--list-legs" ]]; then
    leg_keys
    printf '%s\n' "${LEG_KEYS[@]}"
    exit 0
fi

if [[ "${1:-}" == "--list" ]]; then
    for leg in "${LEGS[@]}"; do
        IFS='|' read -r pkg scope feats filter handoff <<<"$leg"
        leg_feature_args "$(leg_feats "$feats")" || exit 1
        echo "  [$scope] ${LEG_ENV[*]+${LEG_ENV[*]} }$pkg ${LEG_FEATURE_ARGS[*]} ${filter:-<whole crate>}"
        [[ -n "$handoff" ]] && echo "          hands off to another leg: $handoff"
    done
    for row in "${SKIPS[@]}"; do
        IFS='|' read -r pkg spath _ <<<"$row"
        echo "  $pkg SKIPS $spath"
    done
    exit 0
fi

# ─── --plan: the build keys and their legs, running nothing ───
#
# `nondefault_legs.py` groups the legs by what cargo builds for them
# (docs/design/nondefault-build-once.md). This prints that plan for the whole table, as `--all-legs`
# reads it, with the shard each key falls to under `WZ_LEGS_SHARDS`. Its `leg` lines hold the legs'
# keys in table order, the lines `--list-legs` prints, and the `cargo test` each leg runs, so an old
# and a new table diff line by line.
if [[ "${1:-}" == "--plan" ]]; then
    deferred=()
    plan_records="$(mktemp)" || exit 1
    trap 'rm -f -- "$plan_records"' EXIT
    emit_leg_records "$plan_records" 1 || exit 1
    python3 "$here/nondefault_legs.py" plan --records "$plan_records" \
        --shards "${WZ_LEGS_SHARDS:-1}" --weights "$here/c1bnl_leg_weights.tsv" \
        --build-weights "$here/c1bnl_build_weights.tsv"
    exit $?
fi

# ─── --census (R2156, open-debt item 543) ───────────────────────────
#
# The LEGS table says what the hook RUNS. It does not say what the hook LEAVES,
# and item 542 shipped with a single leg precisely because nobody had counted the
# rest. This mode counts them, and then refuses the ones nothing claims.
#
# THE POPULATION IS DERIVED, not observed: per crate, the tests
# `cargo test -- --list` reports with `--all-features` minus the ones it reports
# at default features. Every member of that difference must be run by a leg or
# named in SKIPS. A crate whose difference is empty needs nothing.
#
# ⚠ LISTING at `--all-features` is not RUNNING at `--all-features`. `-- --list`
# compiles and enumerates; it never executes a test, so it is safe for crates
# whose all-features RUN is red (`wz-ap-demo` and `wz-runtime-tokio` both are).
# That distinction is what lets the population be defined this way while every
# leg is still built from a named feature set.
#
# It belongs in a LANE, not the hook: it builds every crate twice over. Layer
# C1cn already pays for the all-features side.
#
# ⚠ Two things measured while building this, so the next round does not
# re-derive them:
#   * `-- --list` INCLUDES `#[ignore]`d tests (wz-session-core lists 1646 and
#     runs 1645 + 1 ignored), so a listed count is not a run count;
#   * the difference is not one-way -- `wz-capi-c` LOSES a test under
#     `--all-features` -- so this counts only the "only with features" side and
#     says so rather than pretending all-features is a superset.
if [[ "${1:-}" == "--census" ]]; then
    members="$(bash "$here/nondefault-features-gate.sh" --list-members)" || {
        echo "nondefault-tests: FAIL -- could not read the member set from" \
             "nondefault-features-gate.sh --list-members" >&2
        exit 1
    }
    [[ -n "$members" ]] || {
        echo "nondefault-tests: FAIL -- the member set came back empty" >&2
        exit 1
    }

    tmp="$(mktemp -d)" || exit 1
    trap 'rm -rf "$tmp"' EXIT

    # `cargo test -- --list` for one package at one feature spelling, reduced to
    # sorted unique test paths. Never runs a test.
    #
    # A listing that cargo could not produce FAILS, and says what it ran. It used
    # to drop cargo's status and its stderr, so a build that did not compile listed
    # nothing, and nothing reads as a crate with nothing to claim: on a build host
    # the all-features listing of wz-runtime-tokio came back empty once and the
    # census skipped the crate without a word (only its SKIPS rows, reported as
    # never examined, said anything), and a leg that did not compile (Round 3579's
    # lifecycle row without a secure channel) was reported as two unclaimed tests
    # rather than as the refusal that emptied it.
    list_names() {
        local pkg="$1" feats="$2" filter="$3" out
        local -a argv=(test -p "$pkg")
        LEG_ENV=()
        if [[ "$feats" == "@all" ]]; then
            argv+=(--all-features)
        elif [[ "$feats" == @args:* ]]; then
            # A feature set a crate declares (`doc_feature_sets.py --tests`), as its cargo
            # arguments: the test selectors its targets build, then its features.
            local -a set_argv
            read -r -a set_argv <<<"${feats#@args:}"
            argv+=("${set_argv[@]}")
        elif [[ -n "$feats" ]]; then
            leg_feature_args "$feats" || return 1
            argv+=(${LEG_FEATURE_ARGS[@]+"${LEG_FEATURE_ARGS[@]}"})
        fi
        leg_filter_args "$pkg" "$filter" || return 1
        argv+=(${LEG_FILTER_ARGS[@]+"${LEG_FILTER_ARGS[@]}"})
        if ! out="$(cd "$repo/crates" &&
            env ${LEG_ENV[@]+"${LEG_ENV[@]}"} cargo "${argv[@]}" -- --list 2>"$tmp/list.err")"; then
            echo "nondefault-tests: FAIL -- cargo ${argv[*]} -- --list did not list:" >&2
            echo "  a census that cannot list a build cannot say what it holds." >&2
            wz_build_evidence "$tmp/list.err" 15 | sed 's/^/    /' >&2
            return 1
        fi
        grep -E ': test$' <<<"$out" | sed 's/: test$//' | sort -u
        return 0
    }

    # SHARDING (hosted C1cn). The census builds every crate twice and is the whole
    # clock of a census job, so hosted CI runs it as `WZ_CENSUS_SHARDS` jobs. Which
    # members a shard examines is `census_shard_plan.py`'s: the members dealt by
    # measured cost (`c1cn_census_weights.tsv`), heaviest first, to the least
    # loaded shard. A split by position put 1,047 s in one shard and 1,342 s in the
    # other on run 44778189472, because five members are 1,483 s of the 2,389 s.
    # Every shard computes the same plan from the same tree, so it is a partition.
    # Unset, the census examines every member, which is what a local run wants.
    # The partition covers every member only if ALL shards run, and this script
    # cannot see a missing one: `shard_matrix_binding.py` holds the workflow's
    # `shard` list to `WZ_CENSUS_SHARDS`.
    shards="${WZ_CENSUS_SHARDS:-1}"
    shard="${WZ_CENSUS_SHARD:-0}"
    if ! [[ "$shards" =~ ^[1-9][0-9]*$ && "$shard" =~ ^[0-9]+$ ]] ||
        (( shard >= shards )); then
        echo "nondefault-tests: FAIL -- WZ_CENSUS_SHARD=$shard of" \
             "WZ_CENSUS_SHARDS=$shards is not a shard of a positive count" >&2
        exit 1
    fi
    planned=""
    if [[ "$shards" -gt 1 ]]; then
        echo "  census: shard $shard of $shards"
        planned="$(python3 "$here/census_shard_plan.py" --shards "$shards" \
            --shard "$shard" <<<"$members")" || {
            echo "nondefault-tests: FAIL -- census_shard_plan.py could not plan" \
                 "shard $shard of $shards" >&2
            exit 1
        }
        planned=" $(tr '\n' ' ' <<<"$planned")"
    fi

    rc=0
    total=0
    crates_with=0
    checked_rows=""
    mine=" "
    while read -r pkg tier; do
        [[ -n "$pkg" ]] || continue
        [[ "$shards" -eq 1 || "$planned" == *" $pkg "* ]] || continue
        mine="$mine$pkg "
        # Each member's own census cost, printed after it so that
        # `c1cn_census_weights.tsv` can be refreshed from a run log.
        started=$SECONDS
        if [[ "$tier" == "excluded" ]]; then
            echo "  census: $pkg SKIPPED -- gate 7 excludes it from all-features"
            continue
        fi
        # Gate 7 checks a `lib-only` member's library alone because a test target of
        # it does not build with every feature on (nondefault-features-gate.sh says
        # which, measured). The census population is what `--all-features` lists, so
        # it cannot be derived for such a member, and it is said here: the listing
        # used to fail unseen and read as a crate with nothing to claim. Its legs
        # still run; what is not checked is that no test of it is claimed by none.
        if [[ "$tier" == "lib-only" ]]; then
            echo "  census: $pkg SKIPPED -- gate 7 checks it lib-only (its tests do not build" \
                 "with every feature on), so its feature-only tests are not derived"
            continue
        fi

        # A crate gate 7 checks once per feature set it declares (`sets`) cannot be listed with
        # every feature on: its population is the union of what each declared set lists, at the
        # targets the set declares (`doc_feature_sets.py --tests`), the ones gate 7 and Layer
        # C1bf build it at. A set narrowed to targets that build no test (its library alone) has
        # no test to list, and is named rather than built.
        listed_all() {
            local set_lines label set_args
            if [[ "$tier" != "sets" ]]; then
                list_names "$pkg" "@all" ""
                return
            fi
            set_lines="$(python3 "$here/doc_feature_sets.py" --tests "$pkg")" || return 1
            [[ -n "$set_lines" ]] || return 1
            while read -r label set_args; do
                [[ -n "$label" ]] || continue
                if [[ -z "$set_args" ]]; then
                    echo "  census: $pkg set $label builds no test target (its" \
                         "clippy-targets), so it adds no test to the population" >&2
                    continue
                fi
                list_names "$pkg" "@args:$set_args" "" || return 1
            done <<<"$set_lines" | sort -u
            return "${PIPESTATUS[0]}"
        }
        if ! list_names "$pkg" "" "" > "$tmp/d" ||
            ! listed_all > "$tmp/a"; then
            # Refused above with cargo's own words. Its SKIPS rows are not
            # reported a second time as never examined: the listing is the cause.
            for row in "${SKIPS[@]}"; do
                IFS='|' read -r sp spath _ <<<"$row"
                [[ "$sp" == "$pkg" ]] && checked_rows="$checked_rows $sp>$spath"
            done
            rc=1
            continue
        fi
        comm -13 "$tmp/d" "$tmp/a" > "$tmp/diff"
        n="$(grep -c . < "$tmp/diff" || true)"
        if [[ "$n" -eq 0 ]]; then
            echo "  census: $pkg 0 only-with-features ($((SECONDS - started))s)"
            continue
        fi
        total=$((total + n))
        crates_with=$((crates_with + 1))

        # What the legs actually RUN, intersected with the population. Two traps
        # here, both measured:
        #   * claiming the whole crate because it has a leg -- `wz-ap-demo` has
        #     two legs and each runs a different part of its population;
        #   * crediting a leg with every population name its FILTER matches. A
        #     leg builds at its own named feature set, which is NOT
        #     `--all-features`: 42 of ap-demo's population match the narrow leg's
        #     filter while that leg's own build holds only 35 of them.
        # So each leg is asked what it LISTS, and that is intersected with the
        # population. A filter is not a build.
        # Both scopes count as covered here. The census answers "does anything
        # RUN this test", and a `lane` leg runs it -- just not in front of every
        # push. Scoping this by `hook` would report the lane's work as a gap.
        # Every name this package's SKIPS rows remove, from EVERY leg of it.
        : > "$tmp/gskip"
        for row in "${SKIPS[@]}"; do
            IFS='|' read -r sp spath _ <<<"$row"
            [[ "$sp" == "$pkg" ]] && echo "$spath" >> "$tmp/gskip"
        done
        sort -u "$tmp/gskip" -o "$tmp/gskip"

        : > "$tmp/cov"
        : > "$tmp/handed"
        for leg in "${LEGS[@]}"; do
            IFS='|' read -r lp _lscope lfeats lfilter lhand <<<"$leg"
            [[ "$lp" == "$pkg" ]] || continue
            list_names "$lp" "$(leg_feats "$lfeats")" "$lfilter" > "$tmp/leg" || rc=1
            # LISTED is not RUN. Subtract what this leg is told to skip -- its
            # own handoffs and the package's SKIPS -- or the census would credit
            # a leg with tests it deliberately does not execute.
            : > "$tmp/legskip"
            cat "$tmp/gskip" >> "$tmp/legskip"
            if [[ -n "$lhand" ]]; then
                tr ',' '\n' <<<"${lhand//[[:space:]]/}" >> "$tmp/legskip"
                tr ',' '\n' <<<"${lhand//[[:space:]]/}" >> "$tmp/handed"
            fi
            grep -v '^$' "$tmp/legskip" | sort -u > "$tmp/legskip.s"
            comm -23 "$tmp/leg" "$tmp/legskip.s" > "$tmp/legruns"
            comm -12 "$tmp/diff" "$tmp/legruns" >> "$tmp/cov"
        done
        sort -u "$tmp/cov" -o "$tmp/cov"
        grep -v '^$' "$tmp/handed" | sort -u > "$tmp/handed.s"

        # A handoff is a CLAIM that another leg runs the test. Verify it: if the
        # name is not in what some leg actually runs, the field has quietly
        # dropped a test instead of moving it, which is the one thing it must
        # never be able to do.
        while read -r hname; do
            [[ -n "$hname" ]] || continue
            if ! grep -qxF -- "$hname" "$tmp/cov"; then
                echo "nondefault-tests: FAIL -- $pkg hands off $hname, but no" >&2
                echo "  other leg RUNS it. A handoff may move a test between" >&2
                echo "  legs; it may not remove it. Point a leg at it, or make" >&2
                echo "  it a SKIPS row with a reason." >&2
                rc=1
            fi
        done < "$tmp/handed.s"

        # A skipped name counts as claimed -- that is what a skip IS -- but only
        # for its own package, and only while the test still exists.
        : > "$tmp/exc"
        for row in "${SKIPS[@]}"; do
            IFS='|' read -r sp spath _ <<<"$row"
            [[ "$sp" == "$pkg" ]] || continue
            checked_rows="$checked_rows $sp>$spath"
            if ! grep -qxF -- "$spath" "$tmp/a"; then
                echo "nondefault-tests: FAIL -- SKIPS names $sp $spath, which" >&2
                echo "  no longer exists at --all-features. A renamed or deleted" >&2
                echo "  test must not leave its excuse behind. Drop the row." >&2
                rc=1
                continue
            fi
            grep -xF -- "$spath" "$tmp/diff" >> "$tmp/exc" || true
        done
        sort -u "$tmp/exc" -o "$tmp/exc"

        covered="$(grep -c . < "$tmp/cov" || true)"
        excused="$(grep -c . < "$tmp/exc" || true)"
        cat "$tmp/cov" "$tmp/exc" | sort -u > "$tmp/claimed"
        comm -13 "$tmp/claimed" "$tmp/diff" > "$tmp/rest"
        remainder="$(grep -c . < "$tmp/rest" || true)"

        if [[ "$remainder" -eq 0 ]]; then
            line="  census: $pkg $n only-with-features -- $covered run by a leg"
            [[ "$excused" -gt 0 ]] && line="$line, $excused skipped by name"
            echo "$line ($((SECONDS - started))s)"
        else
            echo "nondefault-tests: FAIL -- $pkg has $n test(s) only a feature" >&2
            echo "  build reaches; legs run $covered and SKIPS excuses $excused," >&2
            echo "  leaving $remainder claimed by NOTHING. Widen a leg's feature" >&2
            echo "  list, add a leg, or write a SKIPS row saying why not." >&2
            head -10 "$tmp/rest" | sed 's/^/    unclaimed: /' >&2
            [[ "$remainder" -gt 10 ]] &&
                echo "    ... and $((remainder - 10)) more" >&2
            rc=1
        fi
    done <<<"$members"

    # A population of zero would make every check above vacuously green.
    if [[ "$total" -eq 0 ]]; then
        echo "nondefault-tests: FAIL -- no crate has a test that only a feature" >&2
        echo "  build reaches. Either the derivation is dead or this workspace" >&2
        echo "  stopped gating tests on features; both make this census report" >&2
        echo "  a clean tree while measuring nothing." >&2
        exit 1
    fi

    # The mirror defect: an excuse kept for a package the loop never reached, so
    # the staleness check above never ran on it.
    # A row for a package another shard examines is that shard's to check; a row
    # for a package no shard examines (not a member at all) is nobody's, and is
    # refused here by every shard.
    for row in "${SKIPS[@]}"; do
        IFS='|' read -r sp spath _ <<<"$row"
        if [[ " $mine" != *" $sp "* ]] && grep -qE "^$sp([[:space:]]|\$)" <<<"$members"; then
            continue
        fi
        if [[ " $checked_rows " != *" $sp>$spath "* ]]; then
            echo "nondefault-tests: FAIL -- SKIPS names $sp $spath, but the" >&2
            echo "  census never examined that package, so nothing checked the" >&2
            echo "  row is still true. Drop it, or make the package a member." >&2
            rc=1
        fi
    done

    echo "  census: $crates_with crate(s) carry $total test(s) only a feature build reaches"
    exit $rc
fi

# `--all-legs` is Layer C1bnl's shape: hosted CI runs the whole table. With no
# argument this is the HOOK's shape and runs only the `hook` legs.
want_all=0
[[ "${1:-}" == "--all-legs" ]] && want_all=1

# SHARDING (hosted C1bnl). The table only grows, and one job read `elapsed 1727s of 1800s
# budget (95%)` with every leg green. Hosted CI therefore runs `--all-legs` as
# `WZ_LEGS_SHARDS` jobs. Unset, every leg runs, which is what a local run and the hook want. The
# partition covers the table only if ALL shards run, and this script cannot see a missing one:
# `scripts/lib/shard_matrix_binding.py` holds the workflow's list to the count.
#
# Which legs a shard runs is planned by their measured cost, as the census's members are
# (`census_shard_plan.py`, heaviest first to the least loaded shard), over the weights of
# `c1bnl_leg_weights.tsv`, keyed by each leg's key (`leg_keys`). It used to be the legs whose
# position was congruent to the shard, and a position says nothing about cost: run 45051019628
# read its four shards at 869, 1647, 810 and 995 s of legs, the one with the 543 s `wz-capture`
# leg and the 227 s `wz-runtime-tokio` one at 99 percent of its 1800 s budget, every leg green.
# Every shard computes the same plan from the same tree, so the plan is a partition whatever the
# weights say: they decide the balance, never which legs run.
#
# Since the build keys (docs/design/nondefault-build-once.md) a shard takes KEYS, not legs: the legs
# that one build serves run in one shard, so no key is compiled by two shards, and a key weighs the
# sum of its legs' weights. `nondefault_legs.py` plans, builds and runs; this file keeps the tables
# and the row checks, and hands it one record per leg.
legs_shards="${WZ_LEGS_SHARDS:-1}"
legs_shard="${WZ_LEGS_SHARD:-0}"
if ! [[ "$legs_shards" =~ ^[1-9][0-9]*$ && "$legs_shard" =~ ^[0-9]+$ ]] ||
    (( legs_shard >= legs_shards )); then
    echo "nondefault-tests: FAIL -- WZ_LEGS_SHARD=$legs_shard of" \
         "WZ_LEGS_SHARDS=$legs_shards is not a shard of a positive count" >&2
    exit 1
fi
[[ $want_all -eq 1 && "$legs_shards" -gt 1 ]] && echo "  legs: shard $legs_shard of $legs_shards"

rc=0
deferred=()
records="$(mktemp)" || exit 1
# The feature sets cargo resolves for the legs' spellings, asked once and read by both calls below.
resolved="$(mktemp)" || exit 1
trap 'rm -f -- "$records" "$resolved"' EXIT
emit_leg_records "$records" "$want_all" || rc=1
legs_plan=(--records "$records" --shards "$legs_shards" --shard "$legs_shard"
    --weights "$here/c1bnl_leg_weights.tsv" --build-weights "$here/c1bnl_build_weights.tsv"
    --resolved "$resolved")
shard_list="$(python3 "$here/nondefault_legs.py" shard "${legs_plan[@]}")" || {
    echo "nondefault-tests: FAIL -- nondefault_legs.py could not plan legs shard" \
         "$legs_shard of $legs_shards" >&2
    exit 1
}
declare -A shard_legs=()
while IFS= read -r key; do
    [[ -n "$key" ]] && shard_legs[$key]=1
done <<<"$shard_list"
# Whether the leg at table index $1 is this shard's.
in_shard() {
    [[ -n "${shard_legs[$1]:-}" ]]
}
# Whether this invocation runs the leg at table index $1, of scope $2.
leg_runs() {
    [[ $want_all -eq 1 || "$2" == "hook" ]] && in_shard "$1"
}

# ── R2163: PROVISION what a leg's features need, before running any leg ──
#
# `runtime-tokio-uring`'s registering tests pin the whole reassembly pool and
# the kernel charges those pages to RLIMIT_MEMLOCK. That precondition used to
# live only inside Layer C1br, so this gate -- which names the feature in its
# wide `wz-runtime-tokio` leg -- ran the same two tests with the limit a stock
# runner grants. MEASURED, hosted run 33059064203, ONE job: C1br `pass (41s)`,
# and this gate `1318 passed; 2 failed`, both `uring::tests::`, at
# `soft=8388608 hard=8388608`. The two lanes disagreed about the same tests on
# the same machine, and provisioning was the whole difference.
#
# ⚠ It runs in THIS shell, unconditionally on whether any leg is selected, and
# both of those are deliberate. `ulimit` is inherited by children, so a raise in
# a subshell would raise nothing the cargo runs below can see; and probing even
# when no uring leg is selected keeps the report the same on every invocation
# instead of appearing only in the mode that fails.
#
# ⛔ NOT a silent skip on failure. The verdict below mirrors Layer C1br's,
# because it is the same host capability being judged: an errno that is not
# ENOMEM is a DEFECT and fails everywhere; a genuine absence fails hosted (or
# under `WZ_URING_REQUIRE=1`) and is reported by name locally.
uring_legs=()
leg_idx=-1
for leg in "${LEGS[@]}"; do
    leg_idx=$((leg_idx + 1))
    IFS='|' read -r _p _s _f _r _h <<<"$leg"
    [[ "${_f//[[:space:]]/}" == *"runtime-tokio-uring"* ]] || continue
    leg_runs "$leg_idx" "$_s" || continue
    uring_legs+=("$_p")
done
if [[ ${#uring_legs[@]} -gt 0 ]]; then
    # shellcheck source=scripts/lib/uring-memlock.sh
    source "$here/uring-memlock.sh"
    uring_memlock_provision "$repo"
    uring_rc=$?
    if (( uring_rc != 0 )); then
        echo "nondefault-tests: ${uring_legs[*]} names runtime-tokio-uring, whose" >&2
        echo "  registering tests pin the reassembly pool: $URING_MEMLOCK_WHY" >&2
        if (( uring_rc == 4 )); then
            echo "nondefault-tests: FAIL -- that errno is a DEFECT, not provisioning." >&2
            exit 1
        fi
        if [[ "${WZ_URING_REQUIRE:-0}" == "1" || "${GITHUB_ACTIONS:-}" == "true" ]]; then
            echo "nondefault-tests: FAIL -- WZ_URING_REQUIRE/GITHUB_ACTIONS is set," >&2
            echo "  so a host that cannot register is a verdict, not a condition." >&2
            exit 1
        fi
        echo "nondefault-tests: the two uring::tests:: registrations will FAIL on" >&2
        echo "  this host for that reason. Raise RLIMIT_MEMLOCK (ulimit -l, or" >&2
        echo "  prlimit --memlock) and re-run; the leg is NOT being skipped." >&2
    else
        echo "  provisioned for runtime-tokio-uring: $URING_MEMLOCK_WHY"
    fi
fi

# The build keys of this shard, each built once in this process's target slot, then their legs.
python3 "$here/nondefault_legs.py" run "${legs_plan[@]}" --repo "$repo" \
    --target "${CARGO_TARGET_DIR:-$WZ_ARTIFACTS/crates/target}" \
    --slots "$WZ_ARTIFACTS/target/nondefault-legs" || rc=1

# An omission must never read as coverage. Whatever this invocation did NOT run
# is named here, with the reader pointed at where it does run -- the "print the
# breakdown, not the total" rule this project keeps relearning.
if [[ ${#deferred[@]} -gt 0 ]]; then
    echo "  nondefault-tests: ${#deferred[@]} leg(s) deferred to Layer C1bnl" \
         "(scope=lane; hosted CI runs them via --all-legs):"
    for d in "${deferred[@]}"; do
        echo "    deferred: $d"
    done
fi

exit $rc
