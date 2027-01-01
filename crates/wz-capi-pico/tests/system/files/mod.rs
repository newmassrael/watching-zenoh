// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The test files of the host itself, one module each, in order. Those that open sessions on its
//! links need what `links` shares.

#[cfg(feature = "call-cause")]
mod call_cause;
#[cfg(all(feature = "multicast-transport", target_os = "linux"))]
mod connect_group_roundtrip;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "link-dtls"
))]
mod dtls_coop_roundtrip;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "peer",
    feature = "link-tcp",
    feature = "call-cause"
))]
mod endpoint_door;
#[cfg(all(feature = "multicast-transport", target_os = "linux"))]
mod group_device_returns;
#[cfg(all(
    feature = "session-groups",
    feature = "link-settings",
    target_os = "linux"
))]
mod group_sockets_sized;
#[cfg(all(feature = "session-groups", target_os = "linux"))]
mod groups_on_one_port;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "app-transport",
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
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "transport-link-quic"
))]
mod quic_listen_cert;
mod region_pages;
// A program written for a door that has a new name does not compile: the C compiler answers.
mod renamed_doors;
#[cfg(all(feature = "scout", target_os = "linux"))]
mod scout_device_down;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "transport-link-serial"
))]
mod serial_link_roundtrip;
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp",
    feature = "multi-thread"
))]
mod storage_of_the_programs;
#[cfg(feature = "link-tcp")]
mod teardown_after_the_peer;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    any(feature = "tls-mbedtls", feature = "transport-link-tls")
))]
mod tls_coop_roundtrip;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "tls-mbedtls",
    feature = "link-accessors"
))]
mod tls_link_auth_identifier;

#[cfg(feature = "call-cause")]
mod told_doors;

#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "link-tls-psk"
))]
mod tls_psk_roundtrip;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "transport-link-unixpipe"
))]
mod unixpipe_link_roundtrip;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "transport-link-ws"
))]
mod ws_link_roundtrip;
#[cfg(all(
    any(target_os = "linux", target_os = "windows"),
    feature = "link-tcp",
    feature = "link-times"
))]
mod zenohd_relays_fragments;
