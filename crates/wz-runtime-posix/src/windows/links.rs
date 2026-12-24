// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's sockets as the session shell's links on the heap profile.
//!
//! [`WindowsLinks`] is `wz_runtime_coop::ip_stack`'s `IpLinks` at [`WindowsUdpSocket`] and
//! [`WindowsTcpDial`], as the POSIX half's `PosixLinks` is at its sockets: a dial to `udp/...`
//! opens the datagram link, a dial to `tcp/...` the stream link over a
//! [`WindowsTcpSocket`](super::stream::WindowsTcpSocket), and a
//! `tcp/` listener takes connections as faces. What a program with an allocator (the pico C ABI
//! over the cooperative engine) gives the session shell on Windows.

use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::link_cells::OneTask;
use wz_runtime_coop::stream_link::NoDial;

use super::net::WindowsUdpSocket;
use super::stream::WindowsTcpDial;

/// The host's sockets as the session shell's links, on the heap profile, made with
/// `WindowsLinks::new(local, WindowsTcpDial::DEFAULT)`.
pub type WindowsLinks<N = OneTask> =
    wz_runtime_coop::ip_stack::IpLinks<WindowsUdpSocket, WindowsTcpDial, NoDial, NoGroups, N>;

/// [`WindowsLinks`] in a build that links no datagram link: `tcp/` as there, every `udp/` dial
/// and listener refused as unsupported, and no link over a [`WindowsUdpSocket`] made.
pub type WindowsStreamLinks<N = OneTask> = wz_runtime_coop::ip_stack::IpLinks<
    wz_runtime_coop::udp_link::NoDatagramOf<WindowsUdpSocket>,
    WindowsTcpDial,
    NoDial,
    NoGroups,
    N,
>;
