// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast handshake of a session of the core, driven through the session's own receive with
//! no engine under it (`world`): what each role reads in an Init and an Open, what it answers,
//! and what it closes on. The bundle a test builds here is the heap profile's
//! (`SessionLinkActions::new_generic`), and both roles, the codecs of every message of the
//! handshake and each extension a test negotiates are in the build: one form, which one leg of
//! `scripts/lib/nondefault_test_legs.toml` runs whole.

#![cfg(all(
    feature = "accept-cookie",
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "session-unicast",
    feature = "session-unicast-open",
    feature = "session-unicast-accept",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "codec-frame",
    feature = "codec-keep-alive",
    feature = "session-extqos",
    feature = "south-subregions"
))]

mod world;

mod handshake_cookie_fixed;
mod handshake_stray_message;
mod init_ack_patch_level;
mod init_qos_link_reject;
mod init_region_name;
mod init_syn_version;
mod open_remote_bound;
