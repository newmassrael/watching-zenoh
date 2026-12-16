// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a link went ([`LinkCause`]): what kind of end it was ([`LinkCauseKind`]) and the number the
//! stack that ended it gave, and the one reading of a host's own error numbers into those kinds
//! ([`LinkCause::of_os_error`]).
//!
//! A program's transport states the cause of the links it ends itself; the host's sockets give a
//! number, which is read here, once, for every engine: the cooperative engine reads the number its
//! host layer kept, the tokio engine the one a `std::io::Error` carries
//! (`LinkCause::of_io_error`). A link ended by the same failure is told alike whichever engine ran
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
    /// This side ended the link to tell its peer its declarations again: a change of them the
    /// link had no room for, made by a sender that could not wait for it, is told by the replay
    /// of the next link instead.
    Resync = 6,
    /// Another failure; its number says which.
    Other = 255,
}

impl LinkCauseKind {
    /// Every kind, in the order of their numbers.
    pub const ALL: [Self; 8] = [
        Self::Unstated,
        Self::Refused,
        Self::Reset,
        Self::Timeout,
        Self::Unreachable,
        Self::ClosedByPeer,
        Self::Resync,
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
            6 => Self::Resync,
            255 => Self::Other,
            _ => return None,
        })
    }

    /// The kind in words, as a record of the library's log names it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unstated => "no cause stated",
            Self::Refused => "refused",
            Self::Reset => "reset",
            Self::Timeout => "timed out",
            Self::Unreachable => "unreachable",
            Self::ClosedByPeer => "closed by the peer",
            Self::Resync => "ended to tell the peer again",
            Self::Other => "other",
        }
    }
}

/// The kind's [name](LinkCauseKind::name).
impl core::fmt::Display for LinkCauseKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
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

    /// Whether the word `bits` ([`Self::to_bits`], `0` for none) tells a cause of `kind`, by the
    /// one byte that names the kind, where [`Self::from_bits`] checks the word whole. A word of none
    /// reads as [`LinkCauseKind::Unstated`].
    pub const fn bits_tell(bits: u64, kind: LinkCauseKind) -> bool {
        (bits >> 32) as u8 == kind.code()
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

/// The cause as a record of the library's log names it: the kind in words, and the stack's number
/// after it where there is one (`refused (native 111)`).
impl core::fmt::Display for LinkCause {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.kind, f)?;
        if self.native != 0 {
            write!(f, " (native {})", self.native)?;
        }
        Ok(())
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
        let codes: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 255];
        for (kind, code) in LinkCauseKind::ALL.into_iter().zip(codes) {
            assert_eq!(kind.code(), code);
            assert_eq!(LinkCauseKind::from_code(code), Some(kind));
        }
        assert_eq!(LinkCauseKind::from_code(7), None);
        assert!(!LinkCause::UNSTATED.is_stated());
        assert_eq!(LinkCause::default(), LinkCause::UNSTATED);
    }

    /// A cause reads as its kind in words and the stack's number after it, none where the number
    /// is 0, and each kind has words of its own. Turned red by a number written for none, a kind
    /// read by another's words, or two kinds that read alike.
    #[test]
    fn a_cause_reads_as_its_kind_and_its_number() {
        extern crate std;
        use std::string::ToString;
        assert_eq!(
            LinkCause::new(LinkCauseKind::Refused, 111).to_string(),
            "refused (native 111)"
        );
        assert_eq!(
            LinkCause::new(LinkCauseKind::ClosedByPeer, 0).to_string(),
            "closed by the peer"
        );
        assert_eq!(LinkCause::UNSTATED.to_string(), "no cause stated");
        assert_eq!(
            LinkCause::new(LinkCauseKind::Other, -1).to_string(),
            "other (native -1)"
        );
        let names: std::vec::Vec<&str> = LinkCauseKind::ALL.iter().map(|k| k.name()).collect();
        for (at, name) in names.iter().enumerate() {
            assert!(
                !names[at + 1..].contains(name),
                "{name} is two kinds' words"
            );
        }
    }

    /// A cause reads back from its word whole, a negative number and `Unstated` among them, and
    /// `0` is no cause; the kind alone is told from the word as from the cause. Turned red by a word
    /// that loses the number's sign or the kind, or by a kind read off another byte.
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
            for kind in LinkCauseKind::ALL {
                assert_eq!(
                    LinkCause::bits_tell(cause.to_bits(), kind),
                    cause.kind == kind,
                    "the word of {cause:?} read for {kind}"
                );
            }
        }
        assert_eq!(LinkCause::from_bits(0), None);
        assert!(!LinkCause::bits_tell(0, LinkCauseKind::Timeout));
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
