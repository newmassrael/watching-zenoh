// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's sockets as the session shell's links on the heap profile.
//!
//! [`PosixLinks`] is `wz_runtime_coop::ip_stack`'s `IpLinks` at [`PosixUdpSocket`] and
//! [`PosixTcpDial`]: a dial to `udp/...` opens the datagram link, a dial to `tcp/...` the stream
//! link over a [`PosixTcpSocket`](crate::stream::PosixTcpSocket), and an accepting link is a
//! datagram link. Each link allocates
//! its buffers when it opens. It is the heap profile's twin of the slot profile's `PosixStack`,
//! and what a program with an allocator (the pico C ABI over the cooperative engine) gives the
//! session shell.

use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::link_cells::OneTask;
use wz_runtime_coop::stream_link::NoDial;

use crate::net::PosixUdpSocket;
use crate::stream::PosixTcpDial;

/// The host's sockets as the session shell's links, on the heap profile, made with
/// `PosixLinks::new(local, PosixTcpDial::DEFAULT)`.
pub type PosixLinks<N = OneTask> =
    wz_runtime_coop::ip_stack::IpLinks<PosixUdpSocket, PosixTcpDial, NoDial, NoGroups, N>;

/// [`PosixLinks`] in a build that links no datagram link: `tcp/` as there, every `udp/` dial and
/// listener refused as unsupported, and no link over a [`PosixUdpSocket`] made.
pub type PosixStreamLinks<N = OneTask> = wz_runtime_coop::ip_stack::IpLinks<
    wz_runtime_coop::udp_link::NoDatagramOf<PosixUdpSocket>,
    PosixTcpDial,
    NoDial,
    NoGroups,
    N,
>;
