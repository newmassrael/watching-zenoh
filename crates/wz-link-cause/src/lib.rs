// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a link went ([`LinkCause`]): what kind of end it was ([`LinkCauseKind`]) and the number the
//! stack that ended it gave, and the one reading of a host's own error numbers into those kinds
//! ([`LinkCause::of_os_error`]).
//!
//! A program's transport states the cause of the links it ends itself; the host's sockets give a
//! number, which is read here, once, for every engine: the cooperative engine reads the number its
//! host layer kept, the tokio engine the one a `std::io::Error` carries
//! ([`LinkCause::of_io_error`]). A link ended by the same failure is told alike whichever engine ran
//! it.
//!
//! The kinds' numbers are the C ABI's (`ZEXT_LINK_CAUSE_*` in `zext.h`), so a cause crosses it as it
//! is.

#![no_std]

#[cfg(feature = "std")]
extern crate std;

/// What kind of end a link came to.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkCauseKind {
    /// Nothing says why: no failure was reported, or none was told.
    #[default]
    Unstated = 0,
    /// The far end refused the connection.
    Refused = 1,
    /// The connection was reset or aborted under the link.
    Reset = 2,
    /// The link timed out: a connect, a send, or the peer gone quiet past its lease.
    Timeout = 3,
    /// The network or the host was not reachable.
    Unreachable = 4,
    /// The peer ended the link in order: the end of its stream, or its Close.
    ClosedByPeer = 5,
    /// Another failure; its number says which.
    Other = 255,
}

impl LinkCauseKind {
    /// Every kind, in the order of their numbers.
    pub const ALL: [Self; 7] = [
        Self::Unstated,
        Self::Refused,
        Self::Reset,
        Self::Timeout,
        Self::Unreachable,
        Self::ClosedByPeer,
        Self::Other,
    ];

    /// The kind's number, the C ABI's `ZEXT_LINK_CAUSE_*`.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The kind whose number is `code`; `None` for a number no kind has.
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Unstated,
            1 => Self::Refused,
            2 => Self::Reset,
            3 => Self::Timeout,
            4 => Self::Unreachable,
            5 => Self::ClosedByPeer,
            255 => Self::Other,
            _ => return None,
        })
    }
}

/// Why a link went: its kind and the number the stack that ended it gave (`errno`, a Winsock code,
/// a program's own), `0` when there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkCause {
    /// What kind of end it was.
    pub kind: LinkCauseKind,
    /// The stack's own number; `0` for none.
    pub native: i32,
}

impl LinkCause {
    /// No cause told.
    pub const UNSTATED: Self = Self::new(LinkCauseKind::Unstated, 0);

    /// A cause of `kind` and the stack's number `native`.
    pub const fn new(kind: LinkCauseKind, native: i32) -> Self {
        Self { kind, native }
    }

    /// Whether a cause is told.
    pub const fn is_stated(self) -> bool {
        !matches!(self.kind, LinkCauseKind::Unstated)
    }

    /// The cause in one word, `0` being none: what a holder that keeps a cause in an atomic stores
    /// ([`Self::from_bits`] reads it back).
    pub const fn to_bits(self) -> u64 {
        (1u64 << 63) | ((self.kind.code() as u64) << 32) | (self.native as u32 as u64)
    }

    /// The cause [`Self::to_bits`] wrote, `None` for `0` and for a word it never writes.
    pub const fn from_bits(bits: u64) -> Option<Self> {
        if bits >> 63 == 0 {
            return None;
        }
        let Some(kind) = LinkCauseKind::from_code((bits >> 32) as u8) else {
            return None;
        };
        Some(Self::new(kind, bits as u32 as i32))
    }

    /// The cause a host's error number `code` names (`errno` on a POSIX host, `WSAGetLastError`'s on
    /// Windows), the number kept: a refused connection, a reset or aborted one, a timeout, an
    /// unreachable network or host, and every other number as `Other`. A host this crate reads no
    /// numbers of reads every number as `Other`.
    pub fn of_os_error(code: i32) -> Self {
        Self::new(kind_of_os_error(code), code)
    }

    /// The cause a `std::io::Error` names: the host's number it carries, read as
    /// [`Self::of_os_error`] reads it; one with none, by its kind, the stream's orderly end as the
    /// peer's close.
    #[cfg(feature = "std")]
    pub fn of_io_error(error: &std::io::Error) -> Self {
        if let Some(code) = error.raw_os_error() {
            return Self::of_os_error(code);
        }
        use std::io::ErrorKind;
        let kind = match error.kind() {
            ErrorKind::ConnectionRefused => LinkCauseKind::Refused,
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
                LinkCauseKind::Reset
            }
            ErrorKind::TimedOut => LinkCauseKind::Timeout,
            ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable | ErrorKind::NetworkDown => {
                LinkCauseKind::Unreachable
            }
            ErrorKind::UnexpectedEof => LinkCauseKind::ClosedByPeer,
            _ => LinkCauseKind::Other,
        };
        Self::new(kind, 0)
    }
}

/// The kind a POSIX host's `errno` names.
#[cfg(unix)]
fn kind_of_os_error(code: i32) -> LinkCauseKind {
    match code {
        libc::ECONNREFUSED => LinkCauseKind::Refused,
        libc::ECONNRESET | libc::ECONNABORTED | libc::EPIPE => LinkCauseKind::Reset,
        libc::ETIMEDOUT => LinkCauseKind::Timeout,
        libc::ENETUNREACH | libc::EHOSTUNREACH | libc::ENETDOWN => LinkCauseKind::Unreachable,
        _ => LinkCauseKind::Other,
    }
}

/// The kind a Winsock code names.
#[cfg(windows)]
fn kind_of_os_error(code: i32) -> LinkCauseKind {
    use windows_sys::Win32::Networking::WinSock::{
        WSAECONNABORTED, WSAECONNREFUSED, WSAECONNRESET, WSAEHOSTDOWN, WSAEHOSTUNREACH,
        WSAENETDOWN, WSAENETRESET, WSAENETUNREACH, WSAETIMEDOUT,
    };
    match code {
        WSAECONNREFUSED => LinkCauseKind::Refused,
        WSAECONNRESET | WSAECONNABORTED | WSAENETRESET => LinkCauseKind::Reset,
        WSAETIMEDOUT => LinkCauseKind::Timeout,
        WSAENETUNREACH | WSAEHOSTUNREACH | WSAENETDOWN | WSAEHOSTDOWN => LinkCauseKind::Unreachable,
        _ => LinkCauseKind::Other,
    }
}

/// A host whose error numbers this crate does not read: every number is `Other`, kept as given.
#[cfg(not(any(unix, windows)))]
fn kind_of_os_error(_code: i32) -> LinkCauseKind {
    LinkCauseKind::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each kind's number is the C ABI's and reads back as the kind; a number no kind has is none.
    /// Turned red by a kind renumbered.
    #[test]
    fn each_kind_keeps_the_abis_number() {
        let codes: [u8; 7] = [0, 1, 2, 3, 4, 5, 255];
        for (kind, code) in LinkCauseKind::ALL.into_iter().zip(codes) {
            assert_eq!(kind.code(), code);
            assert_eq!(LinkCauseKind::from_code(code), Some(kind));
        }
        assert_eq!(LinkCauseKind::from_code(6), None);
        assert!(!LinkCause::UNSTATED.is_stated());
        assert_eq!(LinkCause::default(), LinkCause::UNSTATED);
    }

    /// A cause reads back from its word whole, a negative number and `Unstated` among them, and
    /// `0` is no cause. Turned red by a word that loses the number's sign or the kind.
    #[test]
    fn a_cause_reads_back_from_its_word() {
        for cause in [
            LinkCause::UNSTATED,
            LinkCause::new(LinkCauseKind::Refused, 111),
            LinkCause::new(LinkCauseKind::Other, -1),
            LinkCause::new(LinkCauseKind::Other, i32::MIN),
            LinkCause::new(LinkCauseKind::ClosedByPeer, i32::MAX),
        ] {
            assert_ne!(cause.to_bits(), 0);
            assert_eq!(LinkCause::from_bits(cause.to_bits()), Some(cause));
        }
        assert_eq!(LinkCause::from_bits(0), None);
    }

    /// The host's numbers of each kind are read as that kind with the number kept, and another
    /// number as `Other`. Turned red by a number the table reads as the wrong kind.
    #[cfg(unix)]
    #[test]
    fn a_hosts_numbers_are_read_by_their_names() {
        for (code, kind) in [
            (libc::ECONNREFUSED, LinkCauseKind::Refused),
            (libc::ECONNRESET, LinkCauseKind::Reset),
            (libc::ECONNABORTED, LinkCauseKind::Reset),
            (libc::EPIPE, LinkCauseKind::Reset),
            (libc::ETIMEDOUT, LinkCauseKind::Timeout),
            (libc::ENETUNREACH, LinkCauseKind::Unreachable),
            (libc::EHOSTUNREACH, LinkCauseKind::Unreachable),
            (libc::ENETDOWN, LinkCauseKind::Unreachable),
            (libc::EBADF, LinkCauseKind::Other),
        ] {
            assert_eq!(
                LinkCause::of_os_error(code),
                LinkCause::new(kind, code),
                "{code}"
            );
        }
    }

    /// An `io::Error` is read by the host's number it carries, and one without by its kind.
    #[cfg(all(unix, feature = "std"))]
    #[test]
    fn an_io_error_is_read_by_its_number_or_its_kind() {
        use std::io::{Error, ErrorKind};
        let refused = Error::from_raw_os_error(libc::ECONNREFUSED);
        assert_eq!(
            LinkCause::of_io_error(&refused),
            LinkCause::new(LinkCauseKind::Refused, libc::ECONNREFUSED)
        );
        let eof = Error::from(ErrorKind::UnexpectedEof);
        assert_eq!(
            LinkCause::of_io_error(&eof),
            LinkCause::new(LinkCauseKind::ClosedByPeer, 0)
        );
        let other = Error::other("no number");
        assert_eq!(LinkCause::of_io_error(&other).kind, LinkCauseKind::Other);
    }
}
