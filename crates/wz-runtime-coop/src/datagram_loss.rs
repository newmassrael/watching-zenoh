// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which refused datagram send loses that one datagram and which leaves a socket that sends no
//! more: the one table of every stack a datagram link runs over, which each stack's datagram
//! socket reads its refused send against (`DatagramSocket::lost_datagram`).
//!
//! A stack of BSD sockets refuses a datagram longer than it sends in one (`EMSGSIZE`,
//! `WSAEMSGSIZE`) alone, and a shorter one goes; one with no buffer for a datagram now
//! (`EAGAIN`, `ENOBUFS`; `WSAEWOULDBLOCK`, `WSAENOBUFS`) loses it alone and takes the next
//! once it has room ([`socket_rows`]). lwIP's raw UDP API has no code of its own for a datagram
//! too long: `udp_sendto` answers `ERR_MEM` both for a datagram too long to take UDP's header and
//! for no pbuf to put that header in (`vendor/lwip/src/core/udp.c` @ `packet too large to add a
//! UDP header`), so its rows lose the datagram alone as one with no room; a datagram longer than
//! the socket sends is the socket's own refusal by length, and its row is the one too long
//! ([`lwip_rows`]). Any other code is a socket that sends no more, and ends the link's writer.
//!
//! The rows name each code by what it says; the numbers are the stack's own (`EMSGSIZE` is 90 on
//! Linux and 122 on Zephyr), so a stack passes its own for the names, read from its own headers.

use wz_session_core::link::LinkDropCause;

/// Why a datagram socket's refused send lost that one datagram and not the socket: the next
/// datagram goes as it would have (`DatagramSocket::lost_datagram`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatagramLoss {
    /// The socket has no room for it now and takes the next once it has.
    NoRoom,
    /// It is longer than the socket sends in one datagram; a shorter one goes.
    Oversize,
}

impl DatagramLoss {
    /// The drop the session counts the datagram as. Neither closes the link's send gate, which
    /// a writer's end (`LinkDropCause::WriterGone`) does.
    pub const fn drop_cause(self) -> LinkDropCause {
        match self {
            Self::NoRoom => LinkDropCause::NoRoom,
            Self::Oversize => LinkDropCause::Oversize,
        }
    }
}

/// One stack's codes that lose a refused datagram alone, each with the loss it is. A code not
/// among them is a socket that sends no more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LossRows<C, const N: usize>([(C, DatagramLoss); N]);

impl<C: PartialEq, const N: usize> LossRows<C, N> {
    /// What a send refused with `code` lost: the datagram alone and why, or `None` for a socket
    /// that sends no more.
    pub fn lost(&self, code: C) -> Option<DatagramLoss> {
        self.0
            .iter()
            .find(|(row, _)| *row == code)
            .map(|&(_, loss)| loss)
    }
}

/// The rows of a stack of BSD sockets, given its numbers for the names: every POSIX host and
/// Zephyr's socket layer by `errno` (`EMSGSIZE`, `EAGAIN`, which is `EWOULDBLOCK` on each,
/// `ENOBUFS`), and Winsock by its own codes (`WSAEMSGSIZE`, `WSAEWOULDBLOCK`, `WSAENOBUFS`).
pub const fn socket_rows<C>(too_long: C, would_block: C, no_buffers: C) -> LossRows<C, 3> {
    LossRows([
        (too_long, DatagramLoss::Oversize),
        (would_block, DatagramLoss::NoRoom),
        (no_buffers, DatagramLoss::NoRoom),
    ])
}

/// The rows of lwIP's raw UDP API, given the refusal its caller makes of a datagram longer than
/// the socket sends (`too_long`, known by the length and never asked of lwIP), lwIP's `err_t`
/// numbers for the names, and the refusal its caller makes when lwIP's heap has no pbuf to copy
/// the datagram into (`no_pbuf`). `ERR_MEM` is
/// `udp_sendto`'s for a datagram too long to take UDP's header and for no pbuf to hold that
/// header (`vendor/lwip/src/core/udp.c` @ `could not allocate header`); `ERR_BUF` is IP's output
/// for a pbuf with no room for IP's header (`vendor/lwip/src/core/ipv4/ip4.c` @ `not enough room
/// for IP header in pbuf`).
pub const fn lwip_rows<C>(too_long: C, err_mem: C, err_buf: C, no_pbuf: C) -> LossRows<C, 4> {
    LossRows([
        (too_long, DatagramLoss::Oversize),
        (err_mem, DatagramLoss::NoRoom),
        (err_buf, DatagramLoss::NoRoom),
        (no_pbuf, DatagramLoss::NoRoom),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stack's numbers land in the rows of their names, and a code of a socket that sends no
    /// more is none of them (the CONTROL). Turned red by a row that reads a datagram too long as
    /// no room, or a code outside the rows as a lost datagram.
    #[test]
    fn a_socket_stack_loses_the_datagram_alone_only_for_the_codes_of_its_names() {
        // Linux's numbers: EMSGSIZE, EAGAIN, ENOBUFS; EBADF is the CONTROL.
        let rows = socket_rows(90, 11, 105);
        assert_eq!(rows.lost(90), Some(DatagramLoss::Oversize));
        assert_eq!(rows.lost(11), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(105), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(9), None, "CONTROL: the socket is gone");
    }

    /// lwIP's codes of no room lose the datagram alone, a datagram the caller refused by its
    /// length is lost alone as one too long, and a routing failure ends the writer (the CONTROL).
    #[test]
    fn lwip_loses_the_datagram_alone_only_for_its_codes_of_no_room_or_length() {
        // A caller's code for too long, ERR_MEM, ERR_BUF and a caller's code for no pbuf;
        // ERR_RTE is the CONTROL.
        let rows = lwip_rows(i8::MAX, -1i8, -2, i8::MIN);
        assert_eq!(rows.lost(i8::MAX), Some(DatagramLoss::Oversize));
        assert_eq!(rows.lost(-1), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(-2), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(i8::MIN), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(-4), None, "CONTROL: no route");
    }

    /// Each loss is a drop that leaves the send gate open.
    #[test]
    fn a_lost_datagram_is_never_the_writers_end() {
        assert_eq!(DatagramLoss::NoRoom.drop_cause(), LinkDropCause::NoRoom);
        assert_eq!(DatagramLoss::Oversize.drop_cause(), LinkDropCause::Oversize);
        assert_ne!(
            DatagramLoss::Oversize.drop_cause(),
            LinkDropCause::WriterGone
        );
    }
}
