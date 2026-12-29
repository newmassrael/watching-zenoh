// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the one table of refused datagram sends (`wz_runtime_coop::datagram_loss`) for
//! every host this crate runs on, each in the host's own numbers: the POSIX hosts' `errno` and
//! Winsock's codes. Each host's datagram socket answers its link with them
//! (`DatagramSocket::lost_datagram`).

use wz_runtime_coop::datagram_loss::{socket_rows, DatagramLoss, LossRows};
use wz_session_core::link::LostCause;

/// The POSIX host's numbers for the rows. `EWOULDBLOCK` is `EAGAIN` on every POSIX host this
/// crate builds for.
///
/// `ENODEV` is Linux's for a socket held to an interface that is no longer there: its index is
/// never given out again, so one of the same name that comes back is not the socket's.
#[cfg(unix)]
const ROWS: LossRows<core::ffi::c_int, 3, 4> = socket_rows(
    libc::EMSGSIZE,
    libc::EAGAIN,
    libc::ENOBUFS,
    [libc::EBADF, libc::ENOTSOCK, libc::EPIPE, NO_DEVICE],
);

/// The code of a socket whose interface is no longer there ([`of_group_send`]).
#[cfg(unix)]
const NO_DEVICE: core::ffi::c_int = libc::ENODEV;

/// See the POSIX form: Winsock has no code of its own for it, and this one, of the system's codes
/// below Winsock's, is no answer of its calls.
#[cfg(windows)]
const NO_DEVICE: core::ffi::c_int =
    windows_sys::Win32::Foundation::ERROR_DEV_NOT_EXIST as core::ffi::c_int;

/// Winsock's numbers for the rows.
#[cfg(windows)]
const ROWS: LossRows<core::ffi::c_int, 3, 4> = {
    use windows_sys::Win32::Networking::WinSock as ws;
    socket_rows(
        ws::WSAEMSGSIZE,
        ws::WSAEWOULDBLOCK,
        ws::WSAENOBUFS,
        [
            ws::WSANOTINITIALISED,
            ws::WSAENOTSOCK,
            ws::WSAESHUTDOWN,
            NO_DEVICE,
        ],
    )
};

/// What a send refused with the host's code `code` (`errno`, or Winsock's) lost: the datagram
/// alone and why, or `None` for a socket that sends no more.
pub(crate) fn lost_datagram(code: core::ffi::c_int) -> Option<DatagramLoss> {
    ROWS.lost(code)
}

/// What a socket bound to `from` tells of a send to a group its host refused with `code`: that its
/// interface is no longer there, which ends it, where no interface of the host holds `from` or
/// `left` says that the one it sends by is gone; `code` otherwise, a socket bound to the wildcard
/// and a host whose table is unread among them.
///
/// A host refuses such a send as it refuses one for want of a route, for as long as the address is
/// on no interface, and a route comes back where this does not: the group's membership went with
/// the interface, so the socket that joined it hears nothing even of an interface that comes back,
/// and one that comes back at another address never takes a send of this socket again. zenoh-pico
/// reads the interface's address anew each time it opens the group
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `unsigned long addrlen = __get_ip_from_iface(iface, rep._iptcp->ai_family, &lsockaddr);`).
// Out of line and cold: read at a refused send alone.
#[cfg(feature = "host-multicast")]
#[cold]
#[inline(never)]
pub(crate) fn of_group_send(
    code: core::ffi::c_int,
    from: core::net::IpAddr,
    left: impl FnOnce() -> bool,
) -> core::ffi::c_int {
    use crate::interfaces::{interface_indices_of_address, Kept};
    let on_none = || {
        !from.is_unspecified()
            && matches!(
                interface_indices_of_address(from, &mut [0]),
                Ok(Kept {
                    len: 0,
                    more: false
                })
            )
    };
    if lost_datagram(code) == Some(DatagramLoss::Refused) && (left() || on_none()) {
        NO_DEVICE
    } else {
        code
    }
}

/// The cause a link ends for at a send refused with the host's code `code`, where the socket sends
/// no more.
pub(crate) fn ended_by(code: core::ffi::c_int) -> Option<LostCause> {
    lost_datagram(code)
        .is_none()
        .then_some(LostCause::OsError(code))
}

/// Have the descriptor of `socket` name no socket, as that of one that has ended: every send of it
/// from here on is refused for `ENOTSOCK`.
#[cfg(all(test, unix))]
pub(crate) fn end_socket(socket: &crate::net::PosixUdpSocket) {
    use std::os::fd::AsRawFd;
    let device = std::fs::File::open("/dev/null").expect("the host's null device");
    // SAFETY: both descriptors are open; the socket's names the device from here on, and is closed
    // by the socket as its own.
    let put = unsafe { libc::dup2(device.as_raw_fd(), socket.fd()) };
    assert_eq!(put, socket.fd(), "the descriptor is the device's");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of the table: a datagram too long, one with no room, one the host refused for any
    /// other reason, each lost alone, and the codes of a socket that sends no more, each of which
    /// its link ends for. Turned red by a code that names no ended socket read as the socket's end,
    /// and by one that names it read as a lost datagram.
    #[cfg(unix)]
    #[test]
    fn a_refused_send_loses_the_datagram_alone_unless_its_code_names_an_ended_socket() {
        assert_eq!(lost_datagram(libc::EMSGSIZE), Some(DatagramLoss::Oversize));
        assert_eq!(lost_datagram(libc::EAGAIN), Some(DatagramLoss::NoRoom));
        assert_eq!(lost_datagram(libc::ENOBUFS), Some(DatagramLoss::NoRoom));
        for code in [
            libc::EPERM,
            libc::EACCES,
            libc::EINTR,
            libc::EINVAL,
            libc::ENETDOWN,
            libc::ENETUNREACH,
            libc::EHOSTUNREACH,
            libc::EADDRNOTAVAIL,
            libc::ECONNREFUSED,
        ] {
            assert_eq!(lost_datagram(code), Some(DatagramLoss::Refused), "{code}");
            assert_eq!(ended_by(code), None, "{code}");
        }
        for code in [libc::EBADF, libc::ENOTSOCK, libc::EPIPE, libc::ENODEV] {
            assert_eq!(lost_datagram(code), None, "{code}: the socket has ended");
            assert_eq!(ended_by(code), Some(LostCause::OsError(code)));
        }
    }

    /// Winsock's rows, as the POSIX test holds the POSIX ones.
    #[cfg(windows)]
    #[test]
    fn a_refused_send_loses_the_datagram_alone_unless_its_code_names_an_ended_socket() {
        use windows_sys::Win32::Networking::WinSock as ws;
        assert_eq!(lost_datagram(ws::WSAEMSGSIZE), Some(DatagramLoss::Oversize));
        assert_eq!(
            lost_datagram(ws::WSAEWOULDBLOCK),
            Some(DatagramLoss::NoRoom)
        );
        assert_eq!(lost_datagram(ws::WSAENOBUFS), Some(DatagramLoss::NoRoom));
        for code in [
            ws::WSAEACCES,
            ws::WSAEINTR,
            ws::WSAENETDOWN,
            ws::WSAENETUNREACH,
            ws::WSAEHOSTUNREACH,
            ws::WSAEADDRNOTAVAIL,
            ws::WSAECONNRESET,
        ] {
            assert_eq!(lost_datagram(code), Some(DatagramLoss::Refused), "{code}");
            assert_eq!(ended_by(code), None, "{code}");
        }
        for code in [
            ws::WSANOTINITIALISED,
            ws::WSAENOTSOCK,
            ws::WSAESHUTDOWN,
            NO_DEVICE,
        ] {
            assert_eq!(lost_datagram(code), None, "{code}: the socket has ended");
            assert_eq!(ended_by(code), Some(LostCause::OsError(code)));
        }
    }

    /// A send to a group its host refused for no reason of the datagram's tells that the socket's
    /// interface is gone where no interface holds the address it is bound to, or where the one it
    /// sends by left: the documentation addresses are on no host. Bound to an address the host
    /// holds, or to the wildcard, it tells the host's own code, and so does a send with no room,
    /// whatever the address. Turned red by a rule that reads the address of no refused send, and by
    /// one that ends a socket whose address stands.
    #[cfg(all(unix, feature = "host-multicast"))]
    #[test]
    fn a_group_send_refused_from_an_address_that_left_the_host_ends_its_socket() {
        use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

        let gone = [
            IpAddr::from(Ipv4Addr::new(192, 0, 2, 1)),
            IpAddr::from(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
        ];
        let stands = [
            IpAddr::from(Ipv4Addr::LOCALHOST),
            IpAddr::from(Ipv4Addr::UNSPECIFIED),
            IpAddr::from(Ipv6Addr::UNSPECIFIED),
        ];
        for from in gone {
            let told = of_group_send(libc::ENETUNREACH, from, || false);
            assert_eq!(lost_datagram(told), None, "{from}");
            let told = of_group_send(libc::ENOBUFS, from, || true);
            assert_eq!(told, libc::ENOBUFS, "{from}: no room");
        }
        for from in stands {
            let told = of_group_send(libc::ENETUNREACH, from, || false);
            assert_eq!(told, libc::ENETUNREACH, "{from}");
            let told = of_group_send(libc::ENETUNREACH, from, || true);
            assert_eq!(lost_datagram(told), None, "{from}: its interface left");
        }
    }

    /// A host's UDP socket refuses a datagram past the largest an IPv4 datagram carries and the
    /// socket reads that as the datagram's loss alone; a datagram of exactly that length, and a
    /// short one after the refusal, go (the CONTROL). Turned red by a socket whose
    /// `lost_datagram` does not read its send error through the table.
    #[cfg(unix)]
    #[test]
    fn a_datagram_past_the_largest_is_lost_alone_and_the_socket_sends_the_next() {
        use core::net::{Ipv4Addr, SocketAddr};
        use wz_runtime_coop::udp_link::DatagramSocket;

        use crate::net::PosixUdpSocket;

        const LARGEST: usize = 65_507;
        let socket = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("a socket on the loopback");
        let to = DatagramSocket::local(&socket);
        let bytes = std::vec![0x5Au8; LARGEST + 1];
        let refused = DatagramSocket::send_to(&socket, to, &bytes)
            .expect_err("a datagram past the largest is refused");
        assert_eq!(
            PosixUdpSocket::lost_datagram(&refused),
            Some(DatagramLoss::Oversize),
            "{refused:?}"
        );
        assert_eq!(
            DatagramSocket::send_to(&socket, to, &bytes[..LARGEST]),
            Ok(()),
            "CONTROL: the largest datagram goes"
        );
        assert_eq!(
            DatagramSocket::send_to(&socket, to, b"next"),
            Ok(()),
            "the socket sends the next datagram"
        );
    }

    /// A host's UDP socket the host refuses a datagram for a reason of its own, here one to the
    /// broadcast address from a socket that did not ask to broadcast (`EACCES`), loses it alone and
    /// sends the next; one whose descriptor is no socket any more ends its link for the host's
    /// number. Turned red by a refusal read as the socket's end, and by an ended socket whose cause
    /// is not told.
    #[cfg(unix)]
    #[test]
    fn a_datagram_the_host_refuses_is_lost_alone_and_an_ended_socket_ends_its_link() {
        use core::net::{Ipv4Addr, SocketAddr};
        use wz_runtime_coop::udp_link::DatagramSocket;

        use crate::net::PosixUdpSocket;

        let socket = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("a socket on the loopback");
        let to = DatagramSocket::local(&socket);
        let everyone = SocketAddr::from((Ipv4Addr::BROADCAST, to.port()));
        let refused = DatagramSocket::send_to(&socket, everyone, b"refused")
            .expect_err("a broadcast the socket did not ask for is refused");
        assert_eq!(
            PosixUdpSocket::lost_datagram(&refused),
            Some(DatagramLoss::Refused),
            "{refused:?}"
        );
        assert_eq!(PosixUdpSocket::lost_cause_of(&refused), None);
        assert_eq!(DatagramSocket::send_to(&socket, to, b"next"), Ok(()));

        end_socket(&socket);
        let ended =
            DatagramSocket::send_to(&socket, to, b"ended").expect_err("the device is no socket");
        assert_eq!(PosixUdpSocket::lost_datagram(&ended), None, "{ended:?}");
        assert_eq!(
            PosixUdpSocket::lost_cause_of(&ended),
            Some(LostCause::OsError(libc::ENOTSOCK))
        );
    }
}
