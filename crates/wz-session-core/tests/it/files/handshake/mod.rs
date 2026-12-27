// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast handshake of a session of the core, driven through the session's own receive with
//! no engine under it (`world`): what each role reads in an Init and an Open, what it answers,
//! and what it closes on. The bundle a test builds here is the heap profile's
//! (`SessionLinkActions::new_generic`), and both roles, the codecs of every message of the
//! handshake, each extension a test negotiates and the network messages an established session
//! reads are in the build: one form, which one leg of `scripts/lib/nondefault_test_legs.toml` runs
//! whole.

#![cfg(all(
    feature = "accept-cookie",
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-close",
    feature = "codec-declare",
    feature = "codec-frame",
    feature = "codec-init-body",
    feature = "codec-keep-alive",
    feature = "codec-open-body",
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "session-extcompression",
    feature = "session-extqos",
    feature = "session-extshm",
    feature = "session-unicast",
    feature = "session-unicast-accept",
    feature = "session-unicast-open",
    feature = "south-subregions",
    feature = "transport-batching",
    feature = "transport-fragmentation",
    feature = "transport-keepalive",
    feature = "transport-lowlatency",
    feature = "transport-multilink",
    feature = "transport-qos"
))]

mod world;

mod auth_methods;
mod close_scope;
mod handshake_cookie_fixed;
mod handshake_stray_message;
mod init_ack_patch_level;
mod init_multilink_reject;
mod init_qos_link_reject;
mod init_region_name;
mod init_syn_version;
mod joined_links;
mod joined_links_lent;
mod lean_unit_in_place;
mod open_origin;
mod open_remote_bound;
mod open_shm_reject;
mod reassembling_receive;
mod session_fsm_accepting_path;
mod session_fsm_driver_loop;
mod session_fsm_inbound_dispatch;
mod transport_mode_pairs_e2e;
