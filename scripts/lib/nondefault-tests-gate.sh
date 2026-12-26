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
# predicate: a STATIC half that reads the tree (`unhonoured_kind_evidence_gate`,
# pre-push gate 2g) and a RUST half that owns the list shape
# (`#[test]`s in `wz-runtime-tokio`'s `zenoh_config`). Only the static half had a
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
# result. Adding a leg is rows in nondefault_test_legs.toml and both callers get it.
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
#   * (`nondefault-tests-census.sh`) a test that only a feature build reaches and that no leg runs.
#
# ## Why the feature set is NAMED and `--all-features` is refused
#
# R2156 (open-debt item 543). The obvious way to widen this table is one row per
# crate reading `--all-features`, and it is wrong twice over:
#
#  1. It makes the census VACUOUS. The census defines the population as the tests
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
#   bash scripts/lib/nondefault-tests-gate.sh --records  # each leg as the plan is
#                                                        # handed it, no cargo run
#   bash scripts/lib/nondefault-tests-gate.sh --all-legs # the whole table, Layer C1bnl
#
# What no leg claims is `nondefault-tests-census.sh`'s, which sources this file for the table.

set -uo pipefail

# The census decides set membership with `sort`/`comm`, and those two agree only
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

# The legs, each a row `package|scope|features|test-name-filter|handed-off-tests` with its features
# joined by commas, none for a package in its own default form. They are the row table
# `nondefault_test_legs.toml` (`scripts/lib/row_table.py`), whose header says what each field means,
# read through `leg_table.py`, the one reader every program of the legs shares and the one
# judge of a row's shape. `LEG_NAMES` holds each leg's name, which is its key (`leg_keys`).
LEGS_TABLE="$here/nondefault_test_legs.toml"
LEGS=()
LEG_NAMES=()
if ! legs_listed="$(python3 "$here/leg_table.py" "$LEGS_TABLE")"; then
    echo "nondefault-tests: FAIL -- $LEGS_TABLE does not read as a table of legs" >&2
    exit 1
fi
while IFS=$'\t' read -r leg_name leg_row; do
    [[ -n "$leg_name" ]] || continue
    LEG_NAMES+=("$leg_name")
    LEGS+=("$leg_row")
done <<<"$legs_listed"
unset legs_listed leg_name leg_row

# package|test-path|reason
#
# Tests a leg must NOT run, each with what was MEASURED about it. This is the
# only escape hatch, and it is deliberately the narrowest one available: a NAME,
# not a count and not a whole feature. The census refuses a row whose test no
# longer exists, so a rename cannot leave a silent excuse behind.
#
# A SKIPS row does double duty: the leg run passes `--skip <path>`, and the
# census treats the name as claimed. Both readings come from this one table, so
# "what we do not run" and "what we do not count" cannot drift apart.
SKIPS=(
    # The tests that start an io_uring ring, which a machine of the legs may refuse (ENOSYS): Layer
    # C1br asks its machine for one before it runs them. The rest of these modules start none.
    "wz-runtime-tokio|stream_link::ring_selection::a_descriptor_bearing_half_is_read_through_the_ring|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|stream_link::ring_selection::a_half_with_no_descriptor_keeps_the_framed_body|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|stream_link::ring_selection::an_expiring_link_keeps_the_framed_body|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|udp_pipeline::ring_selection::a_dialed_link_reads_its_datagrams_through_the_ring|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|udp_pipeline::ring_selection::an_unconnected_socket_stays_on_the_tokio_read|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|the_window_counts_an_allocation_on_the_ring_worker|\
counts what an io_uring ring's worker allocates, run by lane C1br datagram receive allocation"
    "wz-runtime-tokio|uring::tests::a_frame_split_across_two_completions_is_assembled_on_the_second|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::a_short_read_narrows_the_frame_to_what_the_kernel_wrote|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::a_spilled_frame_is_refused_because_it_is_not_in_the_registration|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::an_empty_completion_is_reported_as_eof_and_frames_nothing|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::one_completion_carrying_two_frames_is_framed_inside_the_slot|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::registration_covers_every_link_rx_slot|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::the_kernel_writes_into_the_frames_own_link_rx_slot|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring::tests::the_registered_table_outlives_the_callers_handle|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_cancelled_poll_does_not_lose_its_frame|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_datagram_read_through_the_ring_takes_the_class_its_size_picks|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_detached_links_read_is_cancelled_and_its_slot_comes_home|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_dry_table_still_delivers_frames_the_ordinary_way|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_frame_split_across_two_completions_arrives_on_the_second|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_second_link_is_served_while_the_first_read_never_completes|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_width_flip_at_a_frame_boundary_is_honoured|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::a_width_flip_between_two_frames_of_one_completion_is_honoured|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::an_attached_link_holds_room_for_its_ask_until_it_detaches|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::an_ended_stream_loses_the_link_and_keeps_it_lost|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::an_oversize_lowlatency_prefix_loses_the_link|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::datagrams_on_a_connected_socket_arrive_one_frame_each|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::dropping_the_reactor_ends_a_worker_with_a_read_outstanding|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::every_slot_goes_home_when_the_links_do|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::one_completion_carrying_two_frames_yields_two_events|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::two_frames_of_one_completion_are_ranges_of_its_slot|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::two_links_on_one_ring_each_get_their_own_bytes|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    "wz-runtime-tokio|uring_reactor::tests::with_every_slot_out_a_datagram_is_consumed_counted_and_the_link_reads_on|\
starts an io_uring ring, run by lane C1br uring, which probes the machine for one"
    # A session over the kernel's loopback vsock transport (`vsock_loopback`), which the machines of
    # the legs do not load: `bx --require module:vsock_loopback --command vsock-loopback` runs it.
    "wz-capi-c|files::links::a_client_reaches_a_peer_over_vsock|\
needs the vsock_loopback kernel module, run by the bx command vsock-loopback"
    # The `tls/` link of the COOPERATIVE engine through the pico ABI
    # (`tests/system/files/tls_coop_roundtrip.rs`, `tls-mbedtls`; a module of the target `system`,
    # so a row names its test by the path `-- --list` reports there). `run-ci.sh` runs the file
    # whole in the lane `C1co tls os-host`, with 14 passed guarded; a row for each.
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_that_trusts_the_listeners_certificate_opens_a_session_that_carries_a_put_each_way|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_that_trusts_another_certificate_does_not_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::the_path_keys_open_the_session_the_base64_keys_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_path_that_names_an_empty_file_or_none_refuses_the_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_whose_roots_hold_no_certificate_does_not_open|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_that_states_no_name_check_checks_the_listeners_name|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_locators_own_tls_keys_stand_over_the_sessions|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_listen_locators_own_tls_keys_make_its_listener|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_whose_roots_only_its_locator_names_opens_and_checks_the_name|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_of_a_host_name_checks_the_certificate_against_that_name|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::two_dial_locators_of_one_address_each_take_their_own_keys|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::two_dial_locators_that_differ_only_in_their_config_each_take_their_own_keys|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_locators_mutual_tls_keys_present_its_client_certificate|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    "wz-capi-pico|files::tls_coop_roundtrip::a_dial_locator_of_long_material_paths_presents_its_client_certificate|\
an Mbed TLS build's test, run by lane C1co tls os-host (14 passed guarded)"
    # The `quic/` listen (`tests/system/files/quic_listen_cert.rs`), whose link needs a `host-std`
    # build: a listening link of the lane C1bm, which reads its features off `pico-listen-links`.
    "wz-capi-pico|files::quic_listen_cert::z_open_listen_quic_with_cert_config_binds|\
a host-std build's test, run by lane C1bm quic_listen_cert under transport-link-quic"
    # The listener's event for a dropped handshake (`tests/system/tls_handshake_drop_event.rs`, needs
    # `tls-mbedtls` and `event-ring`): the same cooperative engine, run by lane C1co tls handshake
    # drop event, with 2 passed guarded.
    "wz-capi-pico|a_client_that_is_not_speaking_tls_is_dropped_and_the_event_log_is_told|\
an Mbed TLS build's test, run by lane C1co tls handshake drop event"
    "wz-capi-pico|a_client_that_never_speaks_is_dropped_as_a_stall_and_the_event_log_is_told|\
an Mbed TLS build's test, run by lane C1co tls handshake drop event"
    # The memory the TLS library starts on (`tests/tls_memory_door.rs`,
    # `tests/memory_provider_tls_door.rs`, `tls-mbedtls` and `memory-provider`): the library
    # starts once for its process, so each test is a target of its own, and lane C1co tls memory
    # runs each in a leg of its own.
    "wz-capi-pico|the_library_starts_on_the_placed_memory_and_keeps_it|\
a test that starts the TLS library's memory once for its process, run by lane C1co tls memory tls_memory_door"
    "wz-capi-pico|the_library_starts_on_the_memory_a_program_provides|\
a test that starts the TLS library's memory once for its process, run by lane C1co tls memory memory_provider_tls_door"
    # The C ABI's node beside a REAL zenohd (`tests/system/files/router_node_zenohd_interop.rs`, a
    # module of the target `wz_capi_c_system`, named by its path there; needs `router-node`; the last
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
    # The pico ABI's memory legs (`tests/allocation_faults.rs`, needs `app-transport` and
    # `thread-names`): `#[ignore]`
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
    # The pico C ABI's sessions under the model checker (`tests/model_sessions.rs`, behind `model`),
    # the reply channel's waits and the session's time under it, the instruments of the observation
    # plane on its clock and the stream supervisor's task under it: Layer C1mc runs them, each search
    # a part of its own; the doors of the program's transport under it, Layer C1mq, bounded, at
    # every landing that moves them. A leg here would run them again.
    "wz-capi-pico|placed_channel::tests::replies::a_receive_waits_until_its_deadline|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|placed_channel::tests::replies::a_waiting_receive_takes_what_another_thread_puts|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|placed_channel::tests::replies::a_receive_with_no_deadline_wakes_at_the_close|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|last_timestamp::tests::threads_reading_one_instant_together_are_given_distinct_increasing_times|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|pubsub::one_session_time_tests::programs_and_publishers_on_threads_are_given_distinct_increasing_times|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|pubsub::one_session_time_tests::a_history_clock_set_beside_a_stamping_program_keeps_one_order|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|a_checkpoint_fed_in_time_stays_healthy_and_one_that_is_not_runs_the_hook_once|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|a_snapshot_is_taken_on_its_period_and_read_as_bytes|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|the_instruments_are_linked_through_the_doors|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|files::stream_supervision_doors::a_task_of_the_library_polls_until_it_is_stopped|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::two_sessions_joined_by_the_programs_transport_carry_a_put_a_sequence_and_a_query|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::an_open_over_the_transport_refuses_what_it_does_not_carry_by_name|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_dial_the_program_refuses_fails_the_open_and_leaves_no_link|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_transport_the_program_drops_waits_for_the_events_its_threads_still_tell|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_transport_drop_waits_for_the_call_still_inside_it|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::the_programs_calls_are_refused_by_name|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_client_session_opens_over_the_programs_transport_on_the_builds_engine|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_get_between_two_open_sessions_over_the_programs_transport_ends_at_once|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_datagram_pair_carries_a_put_and_a_get|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_two_member_group_carries_a_put_and_a_get|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_group_member_admits_a_pico_join_of_its_batch_and_refuses_one_of_another|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::a_session_stated_at_the_groups_batch_up_to_the_capacity_joins_that_group|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::living::a_peers_liveliness_interest_is_answered_with_the_listeners_token|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::link_cause::each_end_of_a_failed_stream_is_told_why_it_went|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::link_cause::each_end_of_a_failed_datagram_link_is_told_why_it_went|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::lent::a_sequence_and_a_get_are_received_into_the_places_the_sessions_lend|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::lent::receives_that_end_after_the_sessions_and_the_references_give_each_transport_back|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|files::app_transport_doors::time_base::a_dial_the_program_reports_up_later_opens_while_its_time_stands_still|\
Layer C1mq's, presubmit and bounded; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_subscriber_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::the_subscriber_probes_window_carries_what_a_live_subscriber_receives|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_queryable_callback_that_undeclares_its_own_queryable_returns_in_every_schedule|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::the_queryable_probes_window_carries_what_a_live_queryable_receives|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_liveliness_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::the_liveliness_probes_window_carries_what_a_live_subscriber_receives|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::an_advanced_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::the_advanced_probes_window_carries_what_a_live_subscriber_receives|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_matching_callback_that_reenters_its_session_returns_in_every_schedule|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::undeclaring_a_matching_listener_waits_for_its_running_callback_and_its_drop|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::dropping_a_publisher_waits_for_its_background_listeners_callback_and_its_drop|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_burst_of_small_puts_before_a_close_is_not_left_in_the_open_frame|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::an_idle_close_returns_without_waiting_on_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_listening_sessions_get_ends_at_its_timeout_when_its_peer_never_answers|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_dialling_sessions_get_ends_at_its_timeout_when_its_peer_never_answers|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::liveliness_gets::a_liveliness_get_behind_a_run_of_tokens_finds_its_peers_token_in_every_schedule|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::liveliness_gets::a_liveliness_get_its_peer_answers_too_late_ends_at_its_deadline_with_no_token|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_get_on_a_time_base_ends_only_when_the_programs_time_passes_its_timeout|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_callback_that_blocks_briefly_keeps_the_session_and_its_delivery|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_callback_that_blocks_past_the_lease_stops_the_keep_alives_with_the_read|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_round_trip_comes_back_without_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_peers_round_trip_comes_back_without_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_round_trip_over_pools_of_two_comes_back_without_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_batched_round_trip_comes_back_without_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::round_trips_after_an_answer_held_past_its_timeout_come_back|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::batched_round_trips_after_an_answer_held_past_its_timeout_come_back|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::round_trips_after_a_ping_held_past_its_timeout_come_back|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::batched_round_trips_after_a_ping_held_past_its_timeout_come_back|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_write_made_once_the_close_has_begun_is_refused_as_on_a_closed_session|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_session_whose_dials_are_refused_tears_down_without_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::a_session_whose_dial_is_never_answered_tears_down_without_the_clock|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::puts_behind_a_peer_that_stopped_reading_all_arrive_before_a_close_ends|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    "wz-capi-pico|models::an_open_its_peer_never_answers_fails_as_its_time_passes|\
Layer C1mc's, in its part quick; a run of the model this table would run again"
    "wz-capi-pico|models::a_session_opened_without_its_read_task_is_stepped_by_the_program|\
Layer C1mc's, a part of its own; a search of the model checker this table would run again"
    # The allocations after open counted per operation family (`tests/no_heap_after_open.rs`):
    # `#[ignore]` because it counts the process's allocations, which Layer C1nh reads with
    # --ignored; the leg of the target runs the test beside it.
    "wz-capi-pico|allocations_after_open_are_counted_per_operation_family|\
Layer C1nh's measurement of a process's allocations, run by it with --ignored; this table never passes --ignored"
    # Two group links on one port (`multicast::tests`, needs `group-destinations`): `#[ignore]`
    # because a group's datagram needs a multicast route, so a leg that listed these two alone
    # would run none. Layer M runs them in the network it makes, with --ignored.
    "wz-runtime-posix|multicast::tests::two_group_links_on_one_port_read_their_own_groups_alone|\
a test that needs a multicast route, run by Layer M with --ignored; this table never passes --ignored"
    "wz-runtime-posix|multicast::tests::two_group_links_on_one_port_read_unjudged_report_the_hosts_crossing|\
a test that needs a multicast route, run by Layer M with --ignored; this table never passes --ignored"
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
    # the census vacuous -- the population is DEFINED as what all-features lists,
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
#
# A manifest is read once a package, into `PKG_MANIFEST` (its path) and `PKG_DECLARED` (its names,
# a space on both sides of each).
declare -A PKG_MANIFEST=() PKG_DECLARED=()
pkg_declared_read() {
    local pkg="$1" manifest="" m f
    [[ -z "${PKG_MANIFEST[$pkg]+x}" ]] || return 0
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
    PKG_DECLARED["$pkg"]=" "
    while IFS= read -r f; do
        PKG_DECLARED["$pkg"]+="$f "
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
    PKG_MANIFEST["$pkg"]="$manifest"
}
leg_feature_check() {
    local pkg="$1" feats="$2" f
    local -a parts=()
    pkg_declared_read "$pkg"
    IFS=',' read -r -a parts <<<"$feats"
    for f in "${parts[@]}"; do
        [[ -z "$f" || "$f" == "-default" || "$f" == @env:* || "$f" == */* ]] && continue
        if [[ "${PKG_DECLARED[$pkg]}" != *" $f "* ]]; then
            echo "nondefault-tests: FAIL -- leg '$pkg' builds with feature '$f', which" >&2
            echo "  ${PKG_MANIFEST[$pkg]#"$repo"/} does not declare: cargo refuses the leg before it" >&2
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

# Each leg's KEY, the name its time is recorded by, which the weight of its build key a hosted
# C1bnl shard is planned by sums (`nondefault_legs.py`): the leg's name in the table. A position in
# the table is no name for a leg, and neither is its feature list: the name stays when the leg's
# rows change, so a leg keeps its measured time, and a leg no run has timed is planned at the
# median of its package's.
LEG_KEYS=()
leg_keys() {
    LEG_KEYS=("${LEG_NAMES[@]}")
}

# A script that sources this one (`nondefault-tests-census.sh`) reads what is above, and runs nothing.
[[ "${BASH_SOURCE[0]}" == "$0" ]] || return 0

# The legs' keys, one a line in table order: what a shard plans, and the names their times are
# recorded by.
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

# ─── --records: what every leg is planned and run from, with no cargo asked ───
#
# The row checks and the spelling of the whole table's legs (`emit_leg_records`), printed.
# `nondefault_records.py --check` holds it to the table, so a row this script refuses is found by the
# commit that adds it, where the lane would meet it first and run no leg.
if [[ "${1:-}" == "--records" ]]; then
    deferred=()
    listed_records="$(mktemp)" || exit 1
    trap 'rm -f -- "$listed_records"' EXIT
    emit_leg_records "$listed_records" 1 || exit 1
    cat -- "$listed_records"
    exit $?
fi

# ─── --plan: the build keys and their legs, running nothing ───
#
# `nondefault_legs.py` groups the legs by what cargo builds for them
# (docs/design/nondefault-build-once.md). This prints that plan for the whole table, as `--all-legs`
# reads it, with the shard each key falls to under `WZ_LEGS_SHARDS`. Its `leg` lines hold the legs'
# keys in table order, the lines `--list-legs` prints, and the `cargo test` each leg runs, so an old
# and a new table diff line by line.
#
# The times a plan of shards weighs by are the file `WZ_LEGS_SECONDS` names, `<key> <seconds>` lines
# (`test_sets.py --timed C1bnl`: the layer's record of times and its pending files folded). The record
# moves with every run that files a time, so this gate reads it only through the file its caller
# names, as the census does (`WZ_CENSUS_TIMES`): read here from the tree, each filing would move this
# lane's digest and run the lane again for weights that judge nothing. Unset, every piece weighs one.
legs_seconds=()
if [[ -n "${WZ_LEGS_SECONDS:-}" ]]; then
    if [[ ! -r "$WZ_LEGS_SECONDS" ]]; then
        echo "nondefault-tests: FAIL -- WZ_LEGS_SECONDS=$WZ_LEGS_SECONDS names no file to read" >&2
        exit 1
    fi
    legs_seconds=(--seconds "$WZ_LEGS_SECONDS")
fi
if [[ "${1:-}" == "--plan" ]]; then
    deferred=()
    plan_records="$(mktemp)" || exit 1
    trap 'rm -f -- "$plan_records"' EXIT
    emit_leg_records "$plan_records" 1 || exit 1
    python3 "$here/leg_run.py" plan --records "$plan_records" \
        --shards "${WZ_LEGS_SHARDS:-1}" "${legs_seconds[@]}"
    exit $?
fi

# `--all-legs` is Layer C1bnl's shape: hosted CI runs the whole table. With no
# argument this is the HOOK's shape and runs only the `hook` legs.
want_all=0
case "${1:-}" in
    "") ;;
    --all-legs) want_all=1 ;;
    *)
        echo "nondefault-tests: FAIL -- $1 is no mode of this script" >&2
        exit 2
        ;;
esac

# SHARDING (hosted C1bnl). The table only grows, and one job read `elapsed 1727s of 1800s
# budget (95%)` with every leg green. Hosted CI therefore runs `--all-legs` as
# `WZ_LEGS_SHARDS` jobs. Unset, every leg runs, which is what a local run and the hook want. The
# partition covers the table only if ALL shards run, and this script cannot see a missing one:
# `scripts/lib/shard_matrix_binding.py` holds the workflow's list to the count.
#
# Which legs a shard runs is planned by their measured cost, as the census's members are
# (`census_shard_plan.py`, heaviest first to the least loaded shard), over the times above, keyed
# by each leg's key (`leg_keys`). It used to be the legs whose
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
    "${legs_seconds[@]}" --resolved "$resolved")
# ONE BUILD (a part of Layer C1bnl, `WZ_LEGS_PART`, which run-ci.sh sets from the part key
# `runci_plan.py` gives a unit of the lane, `WZ_C1BNL_PART`): the legs `row_table.legs_by_part` puts in the part, run alone because the
# change moved their inputs (`lane_digest.py` keys the part by their rows and their package's closure).
if [[ $want_all -eq 1 && -n "${WZ_LEGS_PART:-}" ]]; then
    if (( legs_shards != 1 )); then
        echo "nondefault-tests: FAIL -- WZ_LEGS_PART=$WZ_LEGS_PART is one build and comes with" \
             "WZ_LEGS_SHARDS=$legs_shards; a part is never sharded" >&2
        exit 1
    fi
    legs_plan+=(--only-part "$WZ_LEGS_PART")
    echo "  legs: the part $WZ_LEGS_PART alone"
fi
shard_list="$(python3 "$here/leg_run.py" shard "${legs_plan[@]}")" || {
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

# The build keys of this shard, each built once in this process's target slot, then their legs.
# `WZ_LEGS_NAMES_DIR` (relative to the checkout) names where the run writes the tests each leg lists,
# one file a shard, which the census of the tests no leg runs joins to what the crates hold (`nondefault-tests-census.sh`).
names=()
if [[ -n "${WZ_LEGS_NAMES_DIR:-}" ]]; then
    names_dir="$WZ_LEGS_NAMES_DIR"
    [[ "$names_dir" == /* ]] || names_dir="$repo/$names_dir"
    names=(--names "$names_dir/shard-$legs_shard-of-$legs_shards.names")
fi
# The record of times is of the hosted machines alone: their shards are what the weights balance, and
# a row a machine of the fleet for each leg would hold it to no use.
tier=()
if [[ "${GITHUB_ACTIONS:-}" == true ]]; then
    # shellcheck source=scripts/lib/host-tier.sh
    source "$here/host-tier.sh"
    tier=(--timed-tier "$(wz_host_tier)")
fi
python3 "$here/leg_run.py" run "${legs_plan[@]}" --repo "$repo" \
    --target "${CARGO_TARGET_DIR:-$WZ_ARTIFACTS/target}" \
    --slots "$WZ_ARTIFACTS/target/nondefault-legs" "${tier[@]}" "${names[@]}" || rc=1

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
