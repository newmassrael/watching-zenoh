// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Active scouting over one datagram socket of the stack the engine runs on, with no `std`.
//!
//! zenoh-pico scouts by opening a UDP unicast link to the scouting group and reading the Hellos
//! that answer off it (`vendor/zenoh-pico/src/session/scout.c` @
//! `_z_scout_add_link(scout, locator, NULL)`). Where its platform has an interface iterator (a
//! POSIX host, lwIP) it opens one such link per interface; where it has none, Zephyr's sockets
//! among them, it opens the one: a socket the stack binds on first send
//! (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @ `_z_udp_zephyr_open`), the Scout
//! written to the group from it, and the responders' unicast Hellos read back on it. That is this
//! window: the session's window (`wz_session_core::scouting_host::window`) run over any
//! [`DatagramSocket`], so an image scouts on the socket type its links already use. The host's
//! window with a socket for each interface is `scout`.
//!
//! The socket is of the group's family, as zenoh-pico's is of the family its scouting locator
//! resolved to: it is bound to the unspecified address of that family, on a port the stack picks,
//! so an IPv6 group (`udp/[ff02::1]:7446`) is asked from an IPv6 socket. A stack without the
//! family has no socket to give, and its window is one nobody answers.

use core::ffi::c_int;
use core::net::SocketAddr;

use wz_capi_port::ScoutAsk;
use wz_runtime_coop::udp_link::{unspecified_like, DatagramSocket};
use wz_runtime_coop::ClockSource;
use wz_session_core::scouting_host::hello_table::{HelloTable, TableHello};
use wz_session_core::scouting_host::window::{ScoutIo, ScoutWindow};
use wz_session_core::scouting_host::ScoutParams;

/// A window's one socket, the group its Scout goes to and the clock it is timed by, as its loop
/// reads them.
struct SocketIo<'c, U, C> {
    socket: U,
    group: SocketAddr,
    /// A read of the socket failed: the window has no socket left.
    lost: bool,
    clock: &'c C,
}

impl<U: DatagramSocket, C: ClockSource> ScoutIo for SocketIo<'_, U, C> {
    fn send(&mut self, scout: &[u8]) -> bool {
        self.socket.send_to(self.group, scout).is_ok()
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool {
        drain_socket(&self.socket, &mut self.lost, buffer, on_datagram)
    }

    fn gone(&self) -> bool {
        self.lost
    }

    fn wait(&mut self, ms: u32) {
        self.socket
            .wait_readable(c_int::try_from(ms).unwrap_or(c_int::MAX));
    }

    fn now_us(&self) -> u64 {
        self.clock.now_us()
    }
}

/// Read every datagram `socket` holds into `buffer`, handing each to `on_datagram`: whether one
/// arrived. A read that fails marks the socket `lost`.
fn drain_socket<U: DatagramSocket>(
    socket: &U,
    lost: &mut bool,
    buffer: &mut [u8],
    on_datagram: &mut dyn FnMut(&[u8]),
) -> bool {
    let mut any = false;
    loop {
        match socket.try_recv(buffer) {
            // A datagram longer than the buffer was read, and none of it is handed on.
            Ok(Some(got)) if got.cut => any = true,
            Ok(Some(got)) => {
                any = true;
                on_datagram(buffer.get(..got.len).unwrap_or_default());
            }
            Ok(None) => break,
            Err(_) => {
                *lost = true;
                break;
            }
        }
    }
    any
}

/// The one datagram socket of `U` a dial walk's lookup asks by (`crate::look_up`), bound as a
/// window's is: zenoh-pico's open-time lookup on a platform with no interface iterator, opened as
/// each look begins and let go of as it ends.
#[cfg(feature = "lookup-walk")]
pub struct LookSocket<U> {
    socket: U,
    group: SocketAddr,
    lost: bool,
}

#[cfg(feature = "lookup-walk")]
impl<U: DatagramSocket<Net = ()> + Send + 'static> crate::look_up::LookupSockets for LookSocket<U> {
    fn open(ask: &crate::look_up::LookAsk) -> Option<Self> {
        let group = SocketAddr::new(ask.scout.group, ask.scout.port);
        let socket = U::bind(&(), scout_bind(group)).ok()?;
        Some(Self {
            socket,
            group,
            lost: false,
        })
    }

    fn send(&mut self, scout: &[u8]) -> bool {
        self.socket.send_to(self.group, scout).is_ok()
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) {
        drain_socket(&self.socket, &mut self.lost, buffer, on_datagram);
    }

    fn gone(&self) -> bool {
        self.lost
    }
}

/// Scout `group` for `budget_ms` over a socket of `U`, reading each datagram into `buffer`
/// (zenoh-pico reads a scout into one of its multicast batch size), record each peer that answered
/// in `table`, both the caller's, where it keeps the scout's state, and lend each to `on_hello` as
/// the table holds it, in the order upstream delivers them (after the window, last responder
/// first). The number delivered; a socket that cannot be opened is a window nobody answers, `0`.
///
/// `ask.zid` is the asker the Scout names, `None` for none; a configured zid that is not one is
/// the ABI's to refuse before it scouts.
pub fn run_scout<U: DatagramSocket<Net = ()>, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &mut HelloTable,
    buffer: &mut [u8],
    on_hello: impl FnMut(TableHello<'_>),
) -> usize {
    scout_window::<U, C>(clock, ask, table, buffer);
    table.deliver_in_upstream_order(on_hello)
}

/// What the window's socket is bound to: the unspecified address of the group's family, on a port
/// the stack picks, so the stack chooses the interface and the source as it does for the first
/// send of zenoh-pico's unbound socket.
fn scout_bind(group: SocketAddr) -> SocketAddr {
    SocketAddr::new(unspecified_like(group.ip()), 0)
}

/// One window over a socket of `U` bound for `ask`'s group, recording in `table`, which it
/// clears, to the end of its budget, as zenoh-pico's scout runs `_z_scout_inner`. A socket that cannot be bound
/// is a window nobody answers. The window opens its own socket by the host's calls, so `U` is a
/// socket of a host whose network is no value (`()`).
pub fn scout_window<U: DatagramSocket<Net = ()>, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &mut HelloTable,
    buffer: &mut [u8],
) {
    table.clear();
    let group = SocketAddr::new(ask.group, ask.port);
    let Ok(socket) = U::bind(&(), scout_bind(group)) else {
        return;
    };
    let params = ScoutParams {
        what: ask.what,
        zid: ask.zid,
        timeout_ms: ask.budget_ms,
        exit_on_first: false,
    };
    let mut io = SocketIo {
        socket,
        group,
        lost: false,
        clock,
    };
    // The table reads each Hello's chain, and the window each datagram it does not take, as the
    // session's policies ask.
    table.read_chains_by(ask.chains, ask.chain_rules);
    let mut window = ScoutWindow::new(params);
    window.read_verdicts(ask.rx_verdicts);
    window.run(&mut io, table, buffer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{Ipv4Addr, Ipv6Addr};
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::vec::Vec;
    use wz_runtime_coop::udp_link::Received;

    /// A socket that hands out what the test queued, each copied into the buffer it is given.
    #[derive(Default)]
    struct Queued(RefCell<VecDeque<Vec<u8>>>);

    impl DatagramSocket for Queued {
        type Error = ();

        type Waits = wz_runtime_coop::session_drive::NoWaits;

        type Net = ();

        fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
            Ok(Self::default())
        }

        fn local(&self) -> SocketAddr {
            SocketAddr::from((Ipv4Addr::LOCALHOST, 7446))
        }

        fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
            Ok(())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn times_out(&self) -> bool {
            false
        }

        fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
            self.try_recv(buf)
        }

        fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
            let Some(bytes) = self.0.borrow_mut().pop_front() else {
                return Ok(None);
            };
            let got = Received::copied(bytes.len(), buf.len(), self.local());
            buf[..got.len].copy_from_slice(&bytes[..got.len]);
            Ok(Some(got))
        }
    }

    /// A datagram longer than the buffer, which the socket tells cut, is read and handed to
    /// nobody, and the socket is not lost for it: the whole one behind it is handed on. Turned red
    /// by a drain that hands on the head of a cut datagram, or stops at it.
    #[test]
    fn a_cut_datagram_is_read_and_handed_to_nobody() {
        let socket = Queued::default();
        socket.0.borrow_mut().push_back(b"longer".to_vec());
        socket.0.borrow_mut().push_back(b"ok".to_vec());
        let mut lost = false;
        let mut buffer = [0u8; 4];
        let mut seen = Vec::new();
        assert!(drain_socket(
            &socket,
            &mut lost,
            &mut buffer,
            &mut |datagram| { seen.push(datagram.to_vec()) }
        ));
        assert_eq!(seen, [b"ok".to_vec()]);
        assert!(!lost, "a cut datagram is no failed read");
    }

    /// The window's socket is of the group's family, unbound to any one address of it, and on a
    /// port the stack picks.
    #[test]
    fn the_window_binds_the_unspecified_address_of_the_groups_family() {
        assert_eq!(
            scout_bind(SocketAddr::from(([224, 0, 0, 224], 7446))),
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
        );
        assert_eq!(
            scout_bind(SocketAddr::from((
                Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1),
                7446
            ))),
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
        );
    }
}
