// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_whatami_t`, the role bitmask a hello and a transport's peer both carry.
//!
//! Its own module, not part of
#![cfg_attr(
    any(feature = "scout", feature = "scout-mcu"),
    doc = "[`crate::scout`],"
)]
#![cfg_attr(
    not(any(feature = "scout", feature = "scout-mcu")),
    doc = "`crate::scout` (a module of the builds with `scout` or `scout-mcu`),"
)]
//! because the connectivity plane reports the role of the peer a session holds a link to: a
//! build without scouting still needs the type. Its rendering is the scout's, as zenoh-pico
//! declares it under `Z_FEATURE_SCOUTING` alone.

/// pico `z_whatami_t` (`api/constants.h:50-54`) — a C enum, so `u32` on every
/// platform this crate targets. A BITMASK, not an ordinal: the values are
/// `1 << role`.
pub type z_whatami_t = u32;
