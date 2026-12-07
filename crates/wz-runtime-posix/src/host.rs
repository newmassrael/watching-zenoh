// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's seams by one name on every host this crate runs on: the POSIX half's on a POSIX
//! host, the `windows` module's on Windows. Code written once over a host (an engine's tests, a
//! program's open) names these and runs on either; what only one host has (a Unix-domain socket,
//! a named FIFO) is named by its own module.

#[cfg(unix)]
pub use crate::net::{PosixNetError as NetError, PosixUdpSocket as UdpSocket};
#[cfg(unix)]
pub use crate::stream::{
    PosixTcpDial as TcpDial, PosixTcpListener as TcpListener, PosixTcpSocket as TcpSocket,
};
#[cfg(unix)]
pub use crate::{PosixClock as Clock, PosixEntropy as Entropy, PosixEpoch as Epoch};

#[cfg(windows)]
pub use crate::windows::net::WindowsUdpSocket as UdpSocket;
#[cfg(windows)]
pub use crate::windows::stream::{
    WindowsTcpDial as TcpDial, WindowsTcpListener as TcpListener, WindowsTcpSocket as TcpSocket,
};
#[cfg(windows)]
pub use crate::windows::{
    WindowsClock as Clock, WindowsEntropy as Entropy, WindowsEpoch as Epoch,
    WindowsNetError as NetError,
};

// The heap profile's waits, links and WebSocket links (`ws`), where the runtime declares its heap link layer. A POSIX
// host's waits are a value of no state; a Windows host's hold the session's completion port, so
// code that waits makes one with `Waits::default()` and keeps it for the session.
wz_runtime_coop::with_heap_link_seams! {
    #[cfg(unix)]
    pub use crate::net::PosixWaits as Waits;
    #[cfg(all(windows, feature = "alloc"))]
    pub use crate::windows::WindowsWaits as Waits;
    #[cfg(all(unix, feature = "alloc"))]
    pub use crate::links::{PosixLinks as Links, PosixStreamLinks as StreamLinks};
    #[cfg(all(windows, feature = "alloc"))]
    pub use crate::windows::links::{WindowsLinks as Links, WindowsStreamLinks as StreamLinks};
    #[cfg(all(unix, feature = "ws"))]
    pub use crate::ws::{PosixWsLinks as WsLinks, PosixWsOpen as WsOpen};
    #[cfg(all(windows, feature = "ws"))]
    pub use crate::windows::ws::{WindowsWsLinks as WsLinks, WindowsWsOpen as WsOpen};
}
