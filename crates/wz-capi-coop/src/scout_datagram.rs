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
            Ok(Some((len, _from))) => {
                // Cut to the buffer, as the stack cuts a datagram longer than the read.
                let len = len.min(buffer.len());
                any = true;
                on_datagram(buffer.get(..len).unwrap_or_default());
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
    scout_window::<U, C>(clock, ask, false, table, buffer);
    table.deliver_in_upstream_order(on_hello)
}

/// Scout `group` for `budget_ms` and answer the FIRST node that replies, as `table` keeps it, or
/// `None` when none does in the window: zenoh-pico's open-time lookup, which `_z_open` runs when
/// its config names no locator. `table` is where the window records it and `buffer` what it
/// reads into, as [`run_scout`]'s.
pub fn scout_first<'t, U: DatagramSocket<Net = ()>, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &'t mut HelloTable,
    buffer: &mut [u8],
) -> Option<TableHello<'t>> {
    scout_window::<U, C>(clock, ask, true, table, buffer);
    table.first()
}

/// What the window's socket is bound to: the unspecified address of the group's family, on a port
/// the stack picks, so the stack chooses the interface and the source as it does for the first
/// send of zenoh-pico's unbound socket.
fn scout_bind(group: SocketAddr) -> SocketAddr {
    SocketAddr::new(unspecified_like(group.ip()), 0)
}

/// One window over a socket of `U` bound for `ask`'s group, recording in `table`, which it
/// clears, ending at the first Hello when `exit_on_first`: the one body a scout and an open's
/// lookup both run, as both of zenoh-pico's run `_z_scout_inner`. A socket that cannot be bound
/// is a window nobody answers. The window opens its own socket by the host's calls, so `U` is a
/// socket of a host whose network is no value (`()`).
pub fn scout_window<U: DatagramSocket<Net = ()>, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    exit_on_first: bool,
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
        exit_on_first,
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
