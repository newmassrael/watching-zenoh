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
//! window: the session's window (`wz_session_core::scouting_host::window`), driven by the one
//! stepped scout (`crate::scout_port`), over any [`DatagramSocket`], so an image scouts on the socket type its links already use. The host's
//! window with a socket for each interface is `scout`.
//!
//! The socket is of the group's family, as zenoh-pico's is of the family its scouting locator
//! resolved to: it is bound to the unspecified address of that family, on a port the stack picks,
//! so an IPv6 group (`udp/[ff02::1]:7446`) is asked from an IPv6 socket. A stack without the
//! family has no socket to give, and its window is one nobody answers.

use core::ffi::c_int;
use core::net::SocketAddr;

use wz_capi_port::ScoutAsk;
use wz_runtime_coop::udp_link::{unspecified_like, DatagramSocket, ReadDatagram};
use wz_runtime_coop::ClockSource;
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::hello_table::{HelloTable, TableHello};

use crate::scout_port::{AskSockets, LookupSockets, Taker};

/// Read the datagrams `socket` holds into `buffer`, handing each to `on_datagram` while it answers
/// `true`, one longer than the buffer as the head of it the buffer took, told cut. A read that
/// fails marks the socket `lost`.
fn drain_socket<U: DatagramSocket>(
    socket: &mut U,
    lost: &mut bool,
    buffer: &mut [u8],
    mut on_datagram: impl FnMut(ReadDatagram<'_>) -> bool,
) {
    loop {
        match socket.try_recv(buffer) {
            Ok(Some(got)) => {
                let bytes = buffer.get(..got.len).unwrap_or_default();
                let read = if got.cut {
                    ReadDatagram::Cut(bytes)
                } else {
                    ReadDatagram::Whole(bytes)
                };
                if !on_datagram(read) {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => {
                *lost = true;
                break;
            }
        }
    }
}

/// The one datagram socket of `U` a scout asks by (`crate::scout_port`), a window's and a dial
/// walk's lookup's, bound to the unspecified address of the group's family: zenoh-pico's scout and
/// open-time lookup on a platform with no interface iterator, opened as each begins and let go of
/// as it ends.
pub struct LookSocket<U> {
    socket: U,
    group: SocketAddr,
    lost: bool,
}

impl<U: DatagramSocket<Net = ()> + Send + 'static> LookupSockets for LookSocket<U> {
    fn open(ask: &ScoutAsk, _sockets: &AskSockets<'_>) -> Option<Self> {
        let group = SocketAddr::new(ask.group, ask.port);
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

    fn drain(&mut self, buffer: &mut [u8], taker: &mut Taker<'_>) {
        drain_socket(&mut self.socket, &mut self.lost, buffer, |read| {
            taker.take(read)
        });
    }

    fn gone(&self) -> bool {
        self.lost
    }

    fn wait(&mut self, ms: u32) {
        self.socket
            .wait_readable(c_int::try_from(ms).unwrap_or(c_int::MAX));
    }
}

/// Scout `group` for `budget_ms` over a socket of `U`, reading each datagram into the bytes of
/// `table`, the caller's, where it keeps the scout's state, after the peers recorded, record each
/// peer that answered there, and lend each to `on_hello` as the table holds it, in the order
/// upstream delivers them (after the window, last responder first). The number delivered; a socket that cannot be opened is a window nobody answers, `0`.
///
/// `ask.zid` is the asker the Scout names, `None` for none; a configured zid that is not one is
/// the ABI's to refuse before it scouts.
pub fn run_scout<U: DatagramSocket<Net = ()> + Send + 'static, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &mut HelloTable<'_>,
    on_hello: impl FnMut(TableHello<'_>),
) -> usize {
    let _ = scout_window::<U, C>(clock, ask, table);
    table.deliver_in_upstream_order(on_hello)
}

/// What the window's socket is bound to: the unspecified address of the group's family, on a port
/// the stack picks, so the stack chooses the interface and the source as it does for the first
/// send of zenoh-pico's unbound socket.
fn scout_bind(group: SocketAddr) -> SocketAddr {
    SocketAddr::new(unspecified_like(group.ip()), 0)
}

/// One window over a socket of `U` bound for `ask`'s group, recording in `table`, which it
/// clears and reads each datagram into, to the end of its budget, as zenoh-pico's scout runs `_z_scout_inner`, the socket held
/// on this call's frame and read by the one stepped scout (`crate::scout_port`). A socket that
/// cannot be bound is a window nobody answers. Whether it was bound. The window opens its own socket by the host's calls,
/// so `U` is a socket of a host whose network is no value (`()`).
pub fn scout_window<U: DatagramSocket<Net = ()> + Send + 'static, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &mut HelloTable<'_>,
) -> bool {
    table.clear();
    // The table reads each Hello's chain, and the window each datagram it does not take, as the
    // session's policies ask.
    table.read_chains_by(ask.chains, ask.chain_rules);
    // The socket asks by no interface and sets no option: the stack picks both, as it does for
    // zenoh-pico's unbound socket.
    let sockets = AskSockets {
        interface: None,
        ttl: None,
        loopback: MulticastLoopback::OsDefault,
    };
    crate::scout_port::scout_once::<LookSocket<U>>(clock, &ask, &sockets, table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::net::{Ipv4Addr, Ipv6Addr};
    use wz_runtime_coop::udp_link::Received;

    /// A socket that hands out what the test queued, each copied into the buffer it is given.
    #[derive(Default)]
    struct Queued(RefCell<VecDeque<Vec<u8>>>);

    impl DatagramSocket for Queued {
        type Error = ();
        type Carried = wz_runtime_coop::erased_socket::Present;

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

        fn recv_waiting_by(
            &self,
            right: wz_runtime_coop::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            self.try_recv_by(right, buf)
        }

        fn try_recv_by(
            &self,
            _right: wz_runtime_coop::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            let Some(bytes) = self.0.borrow_mut().pop_front() else {
                return Ok(None);
            };
            let got = Received::copied(bytes.len(), buf.len(), self.local());
            buf[..got.len].copy_from_slice(&bytes[..got.len]);
            Ok(Some(got))
        }

        fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    /// A datagram longer than the buffer, which the socket tells cut, is handed on as the head of
    /// it the buffer took, told cut, and the socket is not lost for it: the whole one behind it is
    /// handed on whole. Turned red by a drain that hands a cut datagram on as whole, drops it, or
    /// stops at it.
    #[test]
    fn a_cut_datagram_is_handed_on_told_cut() {
        let mut socket = Queued::default();
        socket.0.borrow_mut().push_back(b"longer".to_vec());
        socket.0.borrow_mut().push_back(b"ok".to_vec());
        let mut lost = false;
        let mut buffer = [0u8; 4];
        let mut seen = Vec::new();
        drain_socket(&mut socket, &mut lost, &mut buffer, |read| {
            seen.push(match read {
                ReadDatagram::Whole(bytes) => (false, bytes.to_vec()),
                ReadDatagram::Cut(head) => (true, head.to_vec()),
            });
            true
        });
        assert_eq!(seen, [(true, b"long".to_vec()), (false, b"ok".to_vec())]);
        assert!(!lost, "a cut datagram is no failed read");
    }

    /// A drain whose reader wants no more ends there: the buffer is left as that datagram was read
    /// and the one behind it stays in the socket. Turned red by a drain that reads on past a
    /// reader's `false`.
    #[test]
    fn a_drain_ends_at_the_datagram_its_reader_takes() {
        let mut socket = Queued::default();
        socket.0.borrow_mut().push_back(b"one".to_vec());
        socket.0.borrow_mut().push_back(b"two".to_vec());
        let mut lost = false;
        let mut buffer = [0u8; 4];
        drain_socket(
            &mut socket,
            &mut lost,
            &mut buffer,
            |_: ReadDatagram<'_>| false,
        );
        assert_eq!(&buffer[..3], b"one");
        assert_eq!(socket.0.borrow().len(), 1, "the one behind it stays");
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
