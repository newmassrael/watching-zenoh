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

#[cfg(test)]
use wz_test_panics as _;

#[cfg(feature = "std")]
extern crate std;

/// Why something failed, by its kind: one table for a link that ended, an endpoint that came to no
/// link (up to 63, and `Other`) and a call that failed (64 to 127; an endpoint a call adds to a
/// session that is closed or holds as many links as it may comes to no link for one of these), so
/// one number means one thing wherever it is told.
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
    /// This side's session closed the link in order, for a reason of its own, or gave up waiting
    /// for that close to end.
    ClosedHere = 7,
    /// A transport the program supplies said it wrote more bytes than the place it was lent holds, or
    /// sent more than it was offered: this side ended the link.
    Overread = 8,
    /// The stream ended inside a unit of its framing: some of the unit's bytes were read and not all.
    /// One that ends between two units is [`Self::ClosedByPeer`].
    MidFrame = 9,
    /// This side found its own record of the link in disagreement and ended the link: a defect of this
    /// side's, no act of the peer's.
    BrokenState = 10,
    /// The host name stands for no address, or the build has no resolver.
    NameNotFound = 11,
    /// The secure channel was not agreed: a certificate, a name or a key one side did not take. Or it
    /// failed on a link that stood, its peer's certificate running out among such ends.
    Secure = 12,
    /// The peer closed the handshake, holding as many sessions or links as it may.
    PeerFull = 13,
    /// The peer closed the handshake for another reason, which the number names.
    PeerRefused = 14,
    /// This side refused what the peer answered the handshake with.
    AnswerRefused = 15,
    /// The endpoint is none this build dials, listens on or joins.
    Endpoint = 16,
    /// The host gave no socket, port or memory for the link, or another socket holds its port, or the
    /// link of a group joined did not open.
    NoSocket = 17,
    /// This side ended a link that stood over what its peer sent: a message that does not read, one
    /// longer than its room, one or a priority the session did not agree to, or a number that leaves
    /// frames of the reliable channel out.
    Protocol = 18,
    /// The peer opened and its last answer to the handshake did not come: this side read a message of a
    /// session that stands where that answer was due, and ended the link.
    AnswerLost = 19,
    /// The peer held a session of a node before this one at this node's address, and passed over what
    /// opens a new one: this side read a message of that session, and its Close ended it.
    OldSession = 20,
    /// A call's: the system or the memory provided had no room.
    NoMemory = 64,
    /// A call's: a link or a group that stands had no room to send within the wait.
    SendRoom = 65,
    /// A call's: as many gets wait for their end as the session holds.
    PendingLimit = 66,
    /// A call's: as many entities of the kind are declared as the session holds.
    EntityLimit = 67,
    /// A call's: the session or the object is in a state the call cannot take.
    WrongState = 68,
    /// A call's: the handle names an entity undeclared before.
    StaleHandle = 69,
    /// A call's: the system gave no thread.
    NoThread = 70,
    /// A call's: what it states is longer than the library carries: a key past what the session
    /// holds, or bytes past what a message does.
    TooLong = 71,
    /// A call's, and an endpoint's: no random bytes were given to open a session or a link with.
    NoEntropy = 72,
    /// A call's: what the program stated, in its config, the config's document or the options of a call,
    /// is none this build or the open takes.
    Config = 73,
    /// A call's: a file the program named could not be read, or is empty where it may not be.
    File = 74,
    /// A call's: the storage the program lent for an object has fewer bytes than the object takes; the
    /// number is how many fewer, `i32::MAX` for more than it holds.
    ShortStorage = 75,
    /// Another failure; its number says which.
    Other = 255,
}

impl LinkCauseKind {
    /// Every kind, in the order of their numbers.
    pub const ALL: [Self; 34] = [
        Self::Unstated,
        Self::Refused,
        Self::Reset,
        Self::Timeout,
        Self::Unreachable,
        Self::ClosedByPeer,
        Self::Resync,
        Self::ClosedHere,
        Self::Overread,
        Self::MidFrame,
        Self::BrokenState,
        Self::NameNotFound,
        Self::Secure,
        Self::PeerFull,
        Self::PeerRefused,
        Self::AnswerRefused,
        Self::Endpoint,
        Self::NoSocket,
        Self::Protocol,
        Self::AnswerLost,
        Self::OldSession,
        Self::NoMemory,
        Self::SendRoom,
        Self::PendingLimit,
        Self::EntityLimit,
        Self::WrongState,
        Self::StaleHandle,
        Self::NoThread,
        Self::TooLong,
        Self::NoEntropy,
        Self::Config,
        Self::File,
        Self::ShortStorage,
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
            7 => Self::ClosedHere,
            8 => Self::Overread,
            9 => Self::MidFrame,
            10 => Self::BrokenState,
            11 => Self::NameNotFound,
            12 => Self::Secure,
            13 => Self::PeerFull,
            14 => Self::PeerRefused,
            15 => Self::AnswerRefused,
            16 => Self::Endpoint,
            17 => Self::NoSocket,
            18 => Self::Protocol,
            19 => Self::AnswerLost,
            20 => Self::OldSession,
            64 => Self::NoMemory,
            65 => Self::SendRoom,
            66 => Self::PendingLimit,
            67 => Self::EntityLimit,
            68 => Self::WrongState,
            69 => Self::StaleHandle,
            70 => Self::NoThread,
            71 => Self::TooLong,
            72 => Self::NoEntropy,
            73 => Self::Config,
            74 => Self::File,
            75 => Self::ShortStorage,
            255 => Self::Other,
            _ => return None,
        })
    }

    /// The kind whose number is `code`, stated of a link by the stack of the program that carries it:
    /// `None` for a number no kind has, and for one that is this side's own finding or a call's.
    pub const fn stated(code: u8) -> Option<Self> {
        match Self::from_code(code) {
            Some(
                Self::Overread
                | Self::MidFrame
                | Self::BrokenState
                | Self::PeerFull
                | Self::PeerRefused
                | Self::AnswerRefused
                | Self::Endpoint
                | Self::Protocol
                | Self::AnswerLost
                | Self::OldSession,
            ) => None,
            Some(kind) if code < 64 || code == Self::Other.code() => Some(kind),
            _ => None,
        }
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
            Self::ClosedHere => "closed here",
            Self::Overread => "read past its room",
            Self::MidFrame => "ended inside a frame",
            Self::BrokenState => "this end's record of it is broken",
            Self::NameNotFound => "name not found",
            Self::Secure => "secure channel not agreed",
            Self::PeerFull => "the peer is full",
            Self::PeerRefused => "refused by the peer",
            Self::AnswerRefused => "the peer's answer refused",
            Self::Endpoint => "no endpoint of this build",
            Self::NoSocket => "no socket",
            Self::Protocol => "ended over what the peer sent",
            Self::AnswerLost => "the peer's last answer did not come",
            Self::OldSession => "the peer held an earlier session of this address",
            Self::NoMemory => "no memory",
            Self::SendRoom => "no room to send",
            Self::PendingLimit => "too many gets waiting",
            Self::EntityLimit => "too many entities",
            Self::WrongState => "wrong state",
            Self::StaleHandle => "stale handle",
            Self::NoThread => "no thread",
            Self::TooLong => "too long",
            Self::NoEntropy => "no random bytes",
            Self::Config => "stated what is not taken",
            Self::File => "a file is not read",
            Self::ShortStorage => "short of the storage it takes",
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

    /// The host's number for a local address another socket holds: what a stack that told that in a
    /// word of its own stands for. None on a host this crate reads no numbers of.
    #[cfg(any(unix, windows))]
    pub const ADDRESS_IN_USE: i32 = host_numbers::EADDRINUSE;
    /// None: the host's numbers are not read.
    #[cfg(not(any(unix, windows)))]
    pub const ADDRESS_IN_USE: i32 = 0;

    /// The host's number for a send on a stream that is over, which says nothing of why. None on a
    /// host this crate reads no numbers of.
    #[cfg(any(unix, windows))]
    const BROKEN_PIPE: i32 = host_numbers::EPIPE;
    /// None: the host's numbers are not read.
    #[cfg(not(any(unix, windows)))]
    const BROKEN_PIPE: i32 = 0;

    /// A cause of `kind` and the stack's number `native`.
    pub const fn new(kind: LinkCauseKind, native: i32) -> Self {
        Self { kind, native }
    }

    /// Whether a cause is told.
    pub const fn is_stated(self) -> bool {
        !matches!(self.kind, LinkCauseKind::Unstated)
    }

    /// Why a link that ended for this cause did not take a send whose stack said `said` of it: this
    /// cause, but where it is the bare end of a stream and `said` is how its connection failed. A
    /// host tells that failure once, to whichever call asks first, and a read behind the send that was
    /// told finds an end in order.
    #[must_use]
    pub const fn met_by_a_send(self, said: Self) -> Self {
        let bare_end = matches!(self.kind, LinkCauseKind::ClosedByPeer) && self.native == 0;
        let failed = matches!(
            said.kind,
            LinkCauseKind::Reset | LinkCauseKind::Timeout | LinkCauseKind::Unreachable
        ) && said.native != 0
            && said.native != Self::BROKEN_PIPE;
        if bare_end && failed {
            said
        } else {
            self
        }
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

/// The host's own numbers of the failures [`kind_of_os_error`] reads, under one name each on every
/// host, so that one table reads them all and a failure is one kind wherever it happens.
#[cfg(any(unix, windows))]
mod host_numbers {
    #[cfg(unix)]
    pub(crate) use libc::{
        EADDRINUSE, ECONNABORTED, ECONNREFUSED, ECONNRESET, EHOSTDOWN, EHOSTUNREACH, ENETDOWN,
        ENETRESET, ENETUNREACH, EPIPE, ETIMEDOUT,
    };
    // Winsock says `WSAESHUTDOWN` of a send on a connection already shut, where a POSIX host says
    // `EPIPE`.
    #[cfg(windows)]
    pub(crate) use windows_sys::Win32::Networking::WinSock::{
        WSAEADDRINUSE as EADDRINUSE, WSAECONNABORTED as ECONNABORTED,
        WSAECONNREFUSED as ECONNREFUSED, WSAECONNRESET as ECONNRESET, WSAEHOSTDOWN as EHOSTDOWN,
        WSAEHOSTUNREACH as EHOSTUNREACH, WSAENETDOWN as ENETDOWN, WSAENETRESET as ENETRESET,
        WSAENETUNREACH as ENETUNREACH, WSAESHUTDOWN as EPIPE, WSAETIMEDOUT as ETIMEDOUT,
    };
}

/// The kind the socket error number `$code` names, by the numbers of the module `$os`: the one
/// table of the kinds, which a stack that numbers its errors as no host does (an RTOS's sockets) is
/// read by as a host is.
#[macro_export]
macro_rules! kind_of_socket_error {
    ($os:ident, $code:expr) => {
        match $code {
            $os::ECONNREFUSED => $crate::LinkCauseKind::Refused,
            $os::ECONNRESET | $os::ECONNABORTED | $os::EPIPE | $os::ENETRESET => {
                $crate::LinkCauseKind::Reset
            }
            $os::ETIMEDOUT => $crate::LinkCauseKind::Timeout,
            $os::ENETUNREACH | $os::EHOSTUNREACH | $os::ENETDOWN | $os::EHOSTDOWN => {
                $crate::LinkCauseKind::Unreachable
            }
            _ => $crate::LinkCauseKind::Other,
        }
    };
}

/// The kind a host's error number names.
#[cfg(any(unix, windows))]
fn kind_of_os_error(code: i32) -> LinkCauseKind {
    kind_of_socket_error!(host_numbers, code)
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
        let codes = (0..=20).chain(64..=74).chain([255u8]);
        assert_eq!(codes.clone().count(), LinkCauseKind::ALL.len());
        for (kind, code) in LinkCauseKind::ALL.into_iter().zip(codes) {
            assert_eq!(kind.code(), code);
            assert_eq!(LinkCauseKind::from_code(code), Some(kind));
        }
        for none in [21, 63, 75, 127, 128, 254] {
            assert_eq!(LinkCauseKind::from_code(none), None, "{none}");
        }
        assert!(!LinkCause::UNSTATED.is_stated());
        assert_eq!(LinkCause::default(), LinkCause::UNSTATED);
    }

    /// The program's stack states what it alone knows of its link, and none of this side's own
    /// findings nor a call's cause. Turned red by a kind above the first eight taken but the name
    /// not found, the channel not agreed and the socket not given.
    #[test]
    fn a_programs_stack_states_no_finding_of_this_sides() {
        extern crate std;
        let taken: std::vec::Vec<u8> = (0..=255)
            .filter(|&code| LinkCauseKind::stated(code).is_some())
            .collect();
        assert_eq!(taken, [0, 1, 2, 3, 4, 5, 6, 7, 11, 12, 17, 255]);
        assert_eq!(LinkCauseKind::stated(12), Some(LinkCauseKind::Secure));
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

    /// A send that was told how the connection failed says so over the bare end the read behind it
    /// found, and no other end gives way: not one that names a cause, and not to a send that found the
    /// pipe broken, which says nothing of why. Turned red by either cause told whatever the other is.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_send_told_of_the_failure_says_more_than_the_bare_end_behind_it() {
        let end = LinkCause::new(LinkCauseKind::ClosedByPeer, 0);
        let reset = LinkCause::of_os_error(host_numbers::ECONNRESET);
        let late = LinkCause::of_os_error(host_numbers::ETIMEDOUT);
        let broken = LinkCause::of_os_error(host_numbers::EPIPE);
        let room = LinkCause::new(LinkCauseKind::SendRoom, 11);
        let reason = LinkCause::new(LinkCauseKind::ClosedByPeer, 3);
        for (ended, said, told) in [
            (end, reset, reset),
            (end, late, late),
            (end, broken, end),
            (end, room, end),
            (end, LinkCause::UNSTATED, end),
            (reason, reset, reason),
            (reset, broken, reset),
            (late, reset, late),
        ] {
            assert_eq!(ended.met_by_a_send(said), told, "{ended}, {said}");
        }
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
    /// number as `Other`. The one table is read on every host, by that host's
    /// numbers. Turned red by a number the table reads as the wrong kind.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_hosts_numbers_are_read_by_their_names() {
        use host_numbers as os;
        for (code, kind) in [
            (os::ECONNREFUSED, LinkCauseKind::Refused),
            (os::ECONNRESET, LinkCauseKind::Reset),
            (os::ECONNABORTED, LinkCauseKind::Reset),
            (os::EPIPE, LinkCauseKind::Reset),
            (os::ENETRESET, LinkCauseKind::Reset),
            (os::ETIMEDOUT, LinkCauseKind::Timeout),
            (os::ENETUNREACH, LinkCauseKind::Unreachable),
            (os::EHOSTUNREACH, LinkCauseKind::Unreachable),
            (os::ENETDOWN, LinkCauseKind::Unreachable),
            (os::EHOSTDOWN, LinkCauseKind::Unreachable),
            (os::EADDRINUSE, LinkCauseKind::Other),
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
