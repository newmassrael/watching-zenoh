// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The test files of the host itself, one module each, in order.

#[cfg(all(feature = "multicast-transport", target_os = "linux"))]
mod connect_group_roundtrip;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
mod link_settings;
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "liveliness",
    feature = "unstable-api",
    feature = "connectivity"
))]
mod pico_abi_option_layout;
mod region_pages;
#[cfg(feature = "link-tcp")]
mod teardown_after_the_peer;
