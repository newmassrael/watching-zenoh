// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

mod groups;
mod links;
#[cfg(feature = "transport_quic")]
mod quic;
#[cfg(all(
    feature = "transport_serial",
    any(target_os = "linux", target_os = "macos")
))]
mod serial;
#[cfg(feature = "transport_tls")]
mod tls;
#[cfg(all(feature = "transport_unixpipe", unix))]
mod unixpipe;
