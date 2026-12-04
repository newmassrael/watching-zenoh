// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which refused datagram send loses that one datagram and which leaves a socket that sends no
//! more, read from the host's error code: the one table of every host this crate runs on, the
//! POSIX hosts' `errno` and Winsock's codes, which each host's datagram socket answers its link
//! with (`DatagramSocket::lost_datagram`).
//!
//! A datagram longer than the socket sends in one (`EMSGSIZE`, `WSAEMSGSIZE`: past the 65,507
//! bytes an IPv4 datagram carries) is refused alone, and a shorter one goes. A socket that has no
//! buffer for a datagram now (`EAGAIN`, `ENOBUFS`; `WSAEWOULDBLOCK`, `WSAENOBUFS`) loses it
//! alone and takes the next once it has room. Any other code is a socket that sends no more, and
//! ends the link's writer.

use wz_runtime_coop::erased_socket::DatagramLoss;

/// What a send refused with `errno` `code` lost: the datagram alone and why, or `None` for a
/// socket that sends no more.
#[cfg(unix)]
pub(crate) fn lost_datagram(code: core::ffi::c_int) -> Option<DatagramLoss> {
    match code {
        libc::EMSGSIZE => Some(DatagramLoss::Oversize),
        // `EWOULDBLOCK` is `EAGAIN` on every POSIX host this crate builds for.
        libc::EAGAIN | libc::ENOBUFS => Some(DatagramLoss::NoRoom),
        _ => None,
    }
}

/// What a send refused with the Winsock code `code` lost: the datagram alone and why, or `None`
/// for a socket that sends no more.
#[cfg(windows)]
pub(crate) fn lost_datagram(code: i32) -> Option<DatagramLoss> {
    use windows_sys::Win32::Networking::WinSock as ws;
    match code {
        ws::WSAEMSGSIZE => Some(DatagramLoss::Oversize),
        ws::WSAEWOULDBLOCK | ws::WSAENOBUFS => Some(DatagramLoss::NoRoom),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of the table, and a code of a socket that sends no more (the CONTROL). Turned red
    /// by a row that reads a datagram too long as the socket's end, as every refused send was read
    /// before the table.
    #[cfg(unix)]
    #[test]
    fn a_refused_send_loses_the_datagram_alone_only_for_the_codes_that_say_so() {
        assert_eq!(lost_datagram(libc::EMSGSIZE), Some(DatagramLoss::Oversize));
        assert_eq!(lost_datagram(libc::EAGAIN), Some(DatagramLoss::NoRoom));
        assert_eq!(lost_datagram(libc::ENOBUFS), Some(DatagramLoss::NoRoom));
        assert_eq!(
            lost_datagram(libc::EBADF),
            None,
            "CONTROL: the socket is gone"
        );
    }

    /// Winsock's rows, as the POSIX test holds the POSIX ones.
    #[cfg(windows)]
    #[test]
    fn a_refused_send_loses_the_datagram_alone_only_for_the_codes_that_say_so() {
        use windows_sys::Win32::Networking::WinSock as ws;
        assert_eq!(lost_datagram(ws::WSAEMSGSIZE), Some(DatagramLoss::Oversize));
        assert_eq!(
            lost_datagram(ws::WSAEWOULDBLOCK),
            Some(DatagramLoss::NoRoom)
        );
        assert_eq!(lost_datagram(ws::WSAENOBUFS), Some(DatagramLoss::NoRoom));
        assert_eq!(
            lost_datagram(ws::WSAENOTSOCK),
            None,
            "CONTROL: the socket is gone"
        );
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
}
