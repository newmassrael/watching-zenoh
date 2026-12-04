// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the one table of refused datagram sends (`wz_runtime_coop::datagram_loss`) for
//! every host this crate runs on, each in the host's own numbers: the POSIX hosts' `errno` and
//! Winsock's codes. Each host's datagram socket answers its link with them
//! (`DatagramSocket::lost_datagram`).

use wz_runtime_coop::datagram_loss::{socket_rows, DatagramLoss, LossRows};

/// The POSIX host's numbers for the rows. `EWOULDBLOCK` is `EAGAIN` on every POSIX host this
/// crate builds for.
#[cfg(unix)]
const ROWS: LossRows<core::ffi::c_int, 3> =
    socket_rows(libc::EMSGSIZE, libc::EAGAIN, libc::ENOBUFS);

/// Winsock's numbers for the rows.
#[cfg(windows)]
const ROWS: LossRows<core::ffi::c_int, 3> = {
    use windows_sys::Win32::Networking::WinSock as ws;
    socket_rows(ws::WSAEMSGSIZE, ws::WSAEWOULDBLOCK, ws::WSAENOBUFS)
};

/// What a send refused with the host's code `code` (`errno`, or Winsock's) lost: the datagram
/// alone and why, or `None` for a socket that sends no more.
pub(crate) fn lost_datagram(code: core::ffi::c_int) -> Option<DatagramLoss> {
    ROWS.lost(code)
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
