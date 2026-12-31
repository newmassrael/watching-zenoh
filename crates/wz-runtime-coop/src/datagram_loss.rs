// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which refused datagram send loses that one datagram and which leaves a socket that sends no
//! more: the one table of every stack a datagram link runs over, which each stack's datagram
//! socket reads its refused send against (`DatagramSocket::lost_datagram`).
//!
//! A refusal loses its own datagram and no more, whatever its code, as zenoh-pico's UDP send
//! loses it: a filter of the host's, a route that is not there now or a peer's host that answered
//! an earlier datagram says nothing of the next one. The rows name the codes that say more: one
//! too long (`EMSGSIZE`, `WSAEMSGSIZE`), of which a shorter one goes, one with no buffer for it
//! now (`EAGAIN`, `ENOBUFS`; `WSAEWOULDBLOCK`, `WSAENOBUFS`), which the socket takes once it has
//! room, and the codes of a socket that has ended, by their names, after which nothing it is
//! handed is sent ([`socket_rows`]). lwIP's raw UDP API has no code of its own for a datagram
//! too long: `udp_sendto` answers `ERR_MEM` both for a datagram too long to take UDP's header and
//! for no pbuf to put that header in (`vendor/lwip/src/core/udp.c` @ `packet too large to add a
//! UDP header`), so its rows lose the datagram alone as one with no room; a datagram longer than
//! the socket sends is the socket's own refusal by length, and its row is the one too long
//! ([`lwip_rows`]). No code of its raw UDP API
//! says a socket ended: a control block sends until its owner lets go of it.
//!
//! The rows name each code by what it says; the numbers are the stack's own (`EMSGSIZE` is 90 on
//! Linux and 122 on Zephyr), so a stack passes its own for the names, read from its own headers.

use wz_session_core::link::LinkDropCause;

use crate::group_transport::GroupSend;

/// Why a datagram socket's refused send lost that one datagram and not the socket: the next
/// datagram goes as it would have (`DatagramSocket::lost_datagram`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatagramLoss {
    /// The socket has no room for it now and takes the next once it has.
    NoRoom,
    /// It is longer than the socket sends in one datagram; a shorter one goes.
    Oversize,
    /// The stack refused it for a reason of its own (a filter, a route), which waiting for room
    /// does not answer and the next datagram may not meet.
    Refused,
}

impl DatagramLoss {
    /// The drop the session counts the datagram as. Neither closes the link's send gate, which
    /// a writer's end (`LinkDropCause::WriterGone`) does.
    pub const fn drop_cause(self) -> LinkDropCause {
        match self {
            Self::NoRoom => LinkDropCause::NoRoom,
            Self::Oversize => LinkDropCause::Oversize,
            Self::Refused => LinkDropCause::Refused,
        }
    }
}

/// What a group's socket made of a datagram it refused, by what the refusal lost: one with no room
/// for it is offered it again, and one that sends no more takes the group's link with it.
impl From<Option<DatagramLoss>> for GroupSend {
    fn from(lost: Option<DatagramLoss>) -> Self {
        match lost {
            Some(DatagramLoss::NoRoom) => Self::Full,
            Some(DatagramLoss::Oversize | DatagramLoss::Refused) => Self::Failed,
            None => Self::Lost,
        }
    }
}

/// One stack's codes that say more of a refused datagram than that it is lost: the `N` that say
/// why it alone is, and the `E` of a socket that has ended and sends no more. Any other code lost
/// the datagram alone ([`DatagramLoss::Refused`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LossRows<C, const N: usize, const E: usize> {
    lost: [(C, DatagramLoss); N],
    ended: [C; E],
}

impl<C: PartialEq, const N: usize, const E: usize> LossRows<C, N, E> {
    /// What a send refused with `code` lost: the datagram alone and why, or `None` for a socket
    /// that sends no more.
    pub fn lost(&self, code: C) -> Option<DatagramLoss> {
        if self.ended.contains(&code) {
            return None;
        }
        Some(
            self.lost
                .iter()
                .find(|(row, _)| *row == code)
                .map_or(DatagramLoss::Refused, |&(_, loss)| loss),
        )
    }
}

/// The rows of a stack of BSD sockets, given its numbers for the names: every POSIX host and
/// Zephyr's socket layer by `errno` (`EMSGSIZE`, `EAGAIN`, which is `EWOULDBLOCK` on each,
/// `ENOBUFS`), and Winsock by its own codes (`WSAEMSGSIZE`, `WSAEWOULDBLOCK`, `WSAENOBUFS`). `ended`
/// is the stack's codes of a socket that sends no more: a descriptor that is not open or no
/// socket, one shut down for its sends, and, on a stack that names it, one whose interface is no
/// longer the host's, which an interface of the same name that comes back is not.
pub const fn socket_rows<C, const E: usize>(
    too_long: C,
    would_block: C,
    no_buffers: C,
    ended: [C; E],
) -> LossRows<C, 3, E> {
    LossRows {
        lost: [
            (too_long, DatagramLoss::Oversize),
            (would_block, DatagramLoss::NoRoom),
            (no_buffers, DatagramLoss::NoRoom),
        ],
        ended,
    }
}

/// The rows of lwIP's raw UDP API, given the refusal its caller makes of a datagram longer than
/// the socket sends (`too_long`, known by the length and never asked of lwIP), lwIP's `err_t`
/// numbers for the names, and the refusal its caller makes when lwIP's heap has no pbuf to copy
/// the datagram into (`no_pbuf`). `ERR_MEM` is
/// `udp_sendto`'s for a datagram too long to take UDP's header and for no pbuf to hold that
/// header (`vendor/lwip/src/core/udp.c` @ `could not allocate header`); `ERR_BUF` is IP's output
/// for a pbuf with no room for IP's header (`vendor/lwip/src/core/ipv4/ip4.c` @ `not enough room
/// for IP header in pbuf`).
pub const fn lwip_rows<C>(too_long: C, err_mem: C, err_buf: C, no_pbuf: C) -> LossRows<C, 4, 0> {
    LossRows {
        lost: [
            (too_long, DatagramLoss::Oversize),
            (err_mem, DatagramLoss::NoRoom),
            (err_buf, DatagramLoss::NoRoom),
            (no_pbuf, DatagramLoss::NoRoom),
        ],
        ended: [],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group's datagram refused for want of room alone is offered again, one refused otherwise is
    /// lost, and a socket that sends no more ends the link. Turned red by a refusal read as another.
    #[test]
    fn a_groups_refused_datagram_is_what_the_refusal_lost() {
        for (lost, made) in [
            (Some(DatagramLoss::NoRoom), GroupSend::Full),
            (Some(DatagramLoss::Oversize), GroupSend::Failed),
            (Some(DatagramLoss::Refused), GroupSend::Failed),
            (None, GroupSend::Lost),
        ] {
            assert_eq!(GroupSend::from(lost), made, "{lost:?}");
        }
    }

    /// A stack's numbers land in the rows of their names, a code of a socket that has ended loses
    /// no datagram alone, and every other code does. Turned red by a row that reads a datagram too
    /// long as no room, by a code outside the rows read as the socket's end, and by an ended code
    /// read as a lost datagram.
    #[test]
    fn a_refused_datagram_is_lost_alone_unless_its_code_names_an_ended_socket() {
        // Linux's numbers: EMSGSIZE, EAGAIN, ENOBUFS; EBADF and EPIPE of an ended socket.
        let rows = socket_rows(90, 11, 105, [9, 32]);
        assert_eq!(rows.lost(90), Some(DatagramLoss::Oversize));
        assert_eq!(rows.lost(11), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(105), Some(DatagramLoss::NoRoom));
        // EPERM, ENETDOWN, ENETUNREACH, ECONNREFUSED, EHOSTUNREACH.
        for code in [1, 100, 101, 111, 113] {
            assert_eq!(rows.lost(code), Some(DatagramLoss::Refused), "{code}");
        }
        for code in [9, 32] {
            assert_eq!(rows.lost(code), None, "{code}: the socket has ended");
        }
    }

    /// lwIP's codes of no room lose the datagram for want of it, a datagram the caller refused by
    /// its length is one too long, and any other refusal of `udp_sendto`, no route among them,
    /// loses the datagram alone. Turned red by a code outside the rows read as the socket's end.
    #[test]
    fn lwip_loses_the_datagram_alone_whatever_it_refuses_it_for() {
        // A caller's code for too long, ERR_MEM, ERR_BUF and a caller's code for no pbuf.
        let rows = lwip_rows(i8::MAX, -1i8, -2, i8::MIN);
        assert_eq!(rows.lost(i8::MAX), Some(DatagramLoss::Oversize));
        assert_eq!(rows.lost(-1), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(-2), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(i8::MIN), Some(DatagramLoss::NoRoom));
        assert_eq!(rows.lost(-4), Some(DatagramLoss::Refused), "ERR_RTE");
    }

    /// Each loss is a drop that leaves the send gate open.
    #[test]
    fn a_lost_datagram_is_never_the_writers_end() {
        for (loss, cause) in [
            (DatagramLoss::NoRoom, LinkDropCause::NoRoom),
            (DatagramLoss::Oversize, LinkDropCause::Oversize),
            (DatagramLoss::Refused, LinkDropCause::Refused),
        ] {
            assert_eq!(loss.drop_cause(), cause);
            assert_ne!(loss.drop_cause(), LinkDropCause::WriterGone);
        }
    }
}
