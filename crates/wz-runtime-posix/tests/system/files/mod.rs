// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A test here is written once over `wz_runtime_posix::host`, and names a host where what it asks
//! is that host's alone.
//!
//! A module that asks of a socket by the wait it names, or of the links the waits drive, is the heap
//! profile's: the slot profile's links have no owner's waits. The others run in every build.

#[cfg(not(feature = "session-slot"))]
mod datagram;
#[cfg(all(windows, not(feature = "session-slot")))]
mod group;
#[cfg(all(target_os = "linux", not(feature = "session-slot")))]
mod group_link;
#[cfg(not(feature = "session-slot"))]
mod links;
#[cfg(not(feature = "session-slot"))]
mod named;
#[cfg(all(windows, not(feature = "session-slot")))]
mod port;
mod process;
#[cfg(all(feature = "host-multicast", feature = "scout-group-socket"))]
mod scouting;
#[cfg(not(feature = "session-slot"))]
mod stream;
#[cfg(all(unix, not(feature = "session-slot")))]
mod waits;
#[cfg(all(feature = "ws", not(feature = "session-slot")))]
mod ws;
