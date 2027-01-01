// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#[cfg(feature = "config-verdict")]
mod config_verdict_zenohd_interop;
mod groups;
mod links;
#[cfg(all(unix, feature = "auth_usrpwd", feature = "transport_unixsock-stream"))]
mod listener_auth_zenohd_interop;
#[cfg(feature = "transport_quic")]
mod quic;
#[cfg(all(unix, feature = "transport_unixsock-stream"))]
mod redial_zenohd_interop;
#[cfg(all(
    unix,
    feature = "router-node",
    feature = "transport_unixsock-stream",
    feature = "group",
    not(feature = "zenoh-c-no-unstable-api")
))]
mod router_node_zenoh_ext_group_interop;
#[cfg(all(unix, feature = "router-node", feature = "transport_unixsock-stream"))]
mod router_node_zenohd_interop;
#[cfg(all(
    feature = "transport_serial",
    any(target_os = "linux", target_os = "macos")
))]
mod serial;
#[cfg(all(feature = "app-transport", feature = "time-base", feature = "peer"))]
mod storage_of_the_programs;
#[cfg(feature = "transport_tls")]
mod tls;
#[cfg(all(feature = "transport_unixpipe", unix))]
mod unixpipe;
