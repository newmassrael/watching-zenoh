// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links of one transport a program supplies: each handle, its kind, its
//! [`app_link`](crate::app_link) machine, the bytes the program handed in and not yet read, and
//! who waits on it.
//!
//! A program with a network stack of its own hands a session a transport: an `open`, a `send` and
//! a `close` the session calls, and the calls the program makes when bytes arrive or a link
//! changes state. This table is what both sides meet in. It performs no I/O and calls nothing:
//! every method takes what happened and answers what the host must do next ([`Effects`]), which
//! is to call the program's `close` for some links and to wake some tasks, both with no lock held.
//! An engine adapter keeps the table behind its own lock; the program's calls and the session's
//! are each a short critical section around one method.
//!
//! # Handles
//!
//! The table names every link: [`HeldTable::reserve`] gives the handle before the program is
//! asked to open anything, so a program that reports the link up (or hands in its first bytes)
//! from its own thread before its `open` call has returned finds the row already there. A handle
//! is never reused for the table's life, so a call naming a link that is gone is refused rather
//! than landing on a newer link; 0 never names one.
//!
//! # Sending
//!
//! A send is two steps around the program's call: [`HeldTable::begin_send`], which says
//! whether the link takes bytes now, and [`HeldTable::send_answered`] with what the program
//! answered. The bytes themselves are the caller's: a partial send answers how many were
//! written, and the caller sends the rest from that offset, as a writer over a socket does. A
//! would-block parks the writer until the program says the link is writable again. A writable
//! that the program reports between its would-block answer and the table hearing that answer is
//! not lost: the table marks a writable that comes while a send is out, and a would-block heard
//! after it is retried at once instead of parking.
//!
//! # One call at a time
//!
//! The table counts the calls of the program's it let through on a link and has not heard the
//! end of (an open, a send, a close, a drained), lets one through at a time, and frees no row
//! while one is out, so a call of the program's never overlaps another on its link and never
//! names a handle the transport no longer holds. A link the session lets go owes the program no
//! drained. The TLA+ model `docs/formal/app-transport/AppTransport.tla` states these rules and
//! the configuration that fails without each.
//!
//! # Destinations
//!
//! A program whose stack tells where each group datagram was sent says so once for its
//! transport ([`AppLinkTable::state_datagram_facts`]) and hands each one with its destination
//! ([`HeldTable::received_meta`]). Such a datagram goes to every open group link that keeps
//! that destination, whichever link it was handed on, so groups that share a port are each read
//! their own datagrams alone; one that no open group link keeps is dropped and counted. A group
//! link keeps the canonical text of its group and of each `join=` group on its port, written
//! when it is reserved ([`HeldTable::aim_group`]), and a destination is compared with them
//! byte for byte, so nothing is parsed per datagram.

use alloc::string::String;
use alloc::vec::Vec;
use core::hint::cold_path;
use core::marker::PhantomData;
use core::num::NonZeroU8;
use core::ptr::NonNull;
use core::task::Waker;

use sce_rust_runtime::helpers::session_id::SessionId;

use crate::app_link::{AppLinkActions, AppLinkEvent, AppLinkMachine, AppLinkPolicy, AppLinkState};
use crate::atomic::{AtomicU32, Ordering};
#[cfg(not(target_has_atomic = "ptr"))]
use crate::atomic_update::TryUpdate;
use crate::bounded::{push_heap_text, CapacityFull, PlacedText};

mod rows;
use crate::duty_outbox::DutyOutbox;
use crate::kept::KeptHold;
use crate::limit_binding::Quota;
use crate::link::HeapRefused;
use crate::text_out::{socket_addr_text, SOCKET_ADDR_TEXT_LEN};
use crate::transport_refusal::LinkOpenError;
use rows::{Mark, Place, Rows};
pub(crate) use rows::{ReadyWord, Retired, RunKeep};

/// The id every link's machine is built under (SCE ADR 0045: the host gives a machine its id). A
/// constant, so the generated constructor never refuses it.
const APP_LINK_SESSION_ID: SessionId = sce_rust_runtime::session_id!("app-link");

/// The name of a link in its transport's table. 0 never names a link.
pub type LinkHandle = u64;

/// What a link is. The first four are what the session asks the program to open; an accepted
/// stream is one the program opened itself on a listener and told the table of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AppLinkKind {
    /// A byte stream the session dials (a `tcp/` connect locator).
    StreamDial = 0,
    /// A listener for byte streams (a `tcp/` listen locator). It carries no bytes itself: the
    /// streams the program accepts on it do.
    StreamListen = 1,
    /// A unicast datagram link (a `udp/` connect locator). Each datagram is one batch.
    Datagram = 2,
    /// A multicast group the session joins (a `udp/` listen locator naming an interface). Each
    /// datagram is one batch, read with the locator it came from.
    Group = 3,
    /// A listener for unicast datagrams (a `udp/` listen locator naming no interface). It carries
    /// no datagram itself: the program tells each source that sends to it apart as a link of its
    /// own, which it accepts on the listener, as a stream.
    DatagramListen = 4,
    /// A stream the program accepted on a listener.
    StreamAccepted = 5,
    /// The datagrams of one source the program accepted on a datagram listener.
    DatagramAccepted = 6,
}

impl AppLinkKind {
    /// The kind whose number (`kind as u8`) is `code`, `None` for a number that names none.
    pub const fn of_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::StreamDial,
            1 => Self::StreamListen,
            2 => Self::Datagram,
            3 => Self::Group,
            4 => Self::DatagramListen,
            5 => Self::StreamAccepted,
            6 => Self::DatagramAccepted,
            _ => return None,
        })
    }

    /// Whether the link carries a byte stream (framed by the session), as against datagrams.
    pub const fn is_stream(self) -> bool {
        matches!(self, Self::StreamDial | Self::StreamAccepted)
    }

    /// Whether the link carries datagrams, each one batch.
    pub const fn is_datagram(self) -> bool {
        matches!(self, Self::Datagram | Self::Group | Self::DatagramAccepted)
    }

    /// Whether the link is a listener, which carries nothing itself and on which the program
    /// accepts links.
    pub const fn is_listener(self) -> bool {
        matches!(self, Self::StreamListen | Self::DatagramListen)
    }

    /// The longest locator the program is handed for a link of this kind: a group's endpoint,
    /// with the socket keys it is joined by, to the group's bound, any other kind's to a
    /// locator's.
    pub const fn longest_locator(self) -> usize {
        match self {
            Self::Group => crate::caps::MAX_GROUP_ENDPOINT_LEN,
            _ => crate::locator_directory::LOCATOR_TEXT_BYTES,
        }
    }

    /// The longest locator the program is handed for a link of any kind
    /// ([`Self::longest_locator`]): what a port that holds every locator it is handed in one row
    /// sizes the row by.
    pub const LONGEST_LOCATOR: usize = {
        let (group, other) = (
            Self::Group.longest_locator(),
            Self::StreamDial.longest_locator(),
        );
        if group > other {
            group
        } else {
            other
        }
    };

    /// The kind of the links the program accepts on a listener of this kind.
    const fn accepted(self) -> Option<Self> {
        match self {
            Self::StreamListen => Some(Self::StreamAccepted),
            Self::DatagramListen => Some(Self::DatagramAccepted),
            _ => None,
        }
    }
}

/// The kind of link a transport opens for `locator`, or `None` for a locator no kind carries
/// (any scheme but `tcp/` and `udp/`). A `udp/` listen naming an interface is a group, one naming
/// none a datagram listener. `listen` says whether the locator is a listen one.
pub fn kind_for_locator(locator: &str, listen: bool) -> Option<AppLinkKind> {
    let (address, metadata) = locator.split_once('#').unwrap_or((locator, ""));
    let names_interface = metadata.split(';').any(|pair| pair.starts_with("iface="));
    let (scheme, rest) = address.split_once('/')?;
    if rest.is_empty() {
        return None;
    }
    match (scheme, listen) {
        ("tcp", false) => Some(AppLinkKind::StreamDial),
        ("tcp", true) => Some(AppLinkKind::StreamListen),
        ("udp", false) => Some(AppLinkKind::Datagram),
        ("udp", true) if names_interface => Some(AppLinkKind::Group),
        ("udp", true) => Some(AppLinkKind::DatagramListen),
        _ => None,
    }
}

/// What the program's `open` answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramOpen {
    /// The link is up now.
    Up,
    /// The open is under way; the program reports `connected` or `closed` later.
    Pending,
    /// The program refused the open, or it failed.
    Refused,
}

/// What the program's `send` answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramSend {
    /// It took this many of the bytes, from the first.
    Wrote(usize),
    /// It took none, and says `writable` when it takes bytes again.
    WouldBlock,
    /// The link is closed.
    Closed,
    /// The send failed; the link is unusable.
    Failed,
}

/// What the program says happened to a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramEvent {
    /// The link the session asked it to open is up.
    Connected,
    /// The link is gone (or its open failed).
    Closed,
    /// A link whose send would block takes bytes again.
    Writable,
}

/// Why a call of the program's was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundRefusal {
    /// No link of this transport has that handle (it never did, or it has been released).
    NoSuchLink,
    /// The link is not up yet: bytes before `connected` are refused.
    NotOpen,
    /// The link is closing or closed.
    Closed,
    /// The call does not apply to the link's kind: bytes on a listener, an accept on a link that
    /// is not one.
    WrongKind,
    /// The link already queues its bound of bytes the session has not read, so nothing was
    /// taken. The program hands the same bytes in again once the session has read the queue
    /// down: the transport tells it so with `drained` ([`Due::Drained`]).
    Full,
    /// A group's datagram named no source: the session tells the members of a group apart by
    /// the locator each datagram came from.
    NoSource,
    /// The call hands in more than the link could ever hold at once: more bytes than its bound, a
    /// datagram longer than [`DATAGRAM_MAX`], or a locator longer than [`SOURCE_MAX`]. Handed in
    /// again it is refused again; a stream's bytes are taken in smaller calls.
    TooLarge,
    /// A group's datagram came without a fact the transport said each of its group datagrams
    /// carries ([`AppLinkTable::state_datagram_facts`]): nothing was taken.
    FactMissing,
    /// The session the link would be accepted for holds a link in every row it lent the table
    /// (`AppLinkTable::lend_rows`), and takes no storage past them: nothing was taken. A row is
    /// free again once a link of the session is closed.
    NoRoom,
    /// The call does not fit the loan of the link's place (`app-link-lend`): bytes handed in or a
    /// second loan asked while one is out, or a commit that names no loan of that link. Nothing
    /// was taken.
    Lent,
}

/// What a transport's program hands with every group datagram, stated once for the transport
/// ([`AppLinkTable::state_datagram_facts`]). None, the default, is a transport whose program
/// hands each group link its own group's datagrams alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DatagramFacts(u32);

impl DatagramFacts {
    /// The address each group datagram was sent to, its destination.
    pub const DESTINATION: Self = Self(1);
    /// The interface each group datagram arrived on.
    pub const INTERFACE: Self = Self(2);
    /// Every fact this build reads.
    const KNOWN: u32 = Self::DESTINATION.0 | Self::INTERFACE.0;

    /// The facts `bits` names, or `None` where it names one this build does not read: a
    /// program that hands a fact the session cannot use is told so rather than ignored.
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !Self::KNOWN == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    /// The facts as the bits [`Self::from_bits`] reads.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether every fact of `facts` is stated.
    pub const fn contains(self, facts: Self) -> bool {
        self.0 & facts.0 == facts.0
    }
}

/// What the program hands with one datagram ([`HeldTable::received_meta`]): the locator it
/// came from, the address it was sent to and the interface it arrived on, each when it names one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DatagramMeta<'a> {
    /// The locator the datagram came from, `udp/<address>:<port>`.
    pub source: Option<&'a str>,
    /// The address a group datagram was sent to, `udp/<group>:<port>` in its canonical text.
    pub destination: Option<&'a str>,
    /// The interface a group datagram arrived on, named as the program reads `iface=`.
    pub interface: Option<&'a str>,
}

/// The most bytes one datagram a link carries holds: the widest batch the wire can state.
pub const DATAGRAM_MAX: usize = u16::MAX as usize;

/// The longest locator a datagram is queued with: one less than a byte holds, as the record's
/// length byte keeps 0 for no locator.
pub const SOURCE_MAX: usize = 254;

/// The head of each queued datagram: its length (two bytes, little-endian) and the length of
/// the locator after it, one more than the locator's bytes, 0 for none.
const RECORD_HEAD: usize = 3;

/// A queued datagram copied out whole, for an engine that owns what it reads
/// ([`QueuedDatagram::to_received`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The bytes.
    pub bytes: Vec<u8>,
    /// The locator a datagram came from, when the program named one.
    pub source: Option<String>,
}

/// One datagram as [`HeldTable::read_datagram`] finds it, lent from its link's queue for the
/// read: its bytes, in at most two runs where the queue wraps, and the locator it came from.
#[derive(Debug, Clone, Copy)]
pub struct QueuedDatagram<'a> {
    parts: (&'a [u8], &'a [u8]),
    source: Option<&'a str>,
}

impl<'a> QueuedDatagram<'a> {
    /// How many bytes the datagram holds.
    pub fn len(&self) -> usize {
        self.parts.0.len().saturating_add(self.parts.1.len())
    }

    /// Whether the datagram holds no byte.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The locator the datagram came from, when the program named one.
    pub fn source(&self) -> Option<&'a str> {
        self.source
    }

    /// Copy the datagram into `buf`, cut to it: how many bytes were copied.
    pub fn copy_to(&self, buf: &mut [u8]) -> usize {
        let (first, second) = self.parts;
        copy_runs(buf, first, second)
    }

    /// The datagram and its locator copied onto the heap.
    pub fn to_received(&self) -> Received {
        let mut bytes = Vec::with_capacity(self.len());
        bytes.extend_from_slice(self.parts.0);
        bytes.extend_from_slice(self.parts.1);
        Received {
            bytes,
            source: self.source.map(String::from),
        }
    }
}

/// Whether a side that comes wakes its waiter at once, by the waker its slot keeps and goes on
/// keeping for the link's next wait: a build of one thread. A program's own thread may hand the
/// transport bytes there while a call of the library stands on another, and a waker let go of is a
/// count of its session given back, the last of which gives back the session's memory: both are
/// the library's calls' alone in such a build. The wakers of a link the library released are owed
/// to its host ([`Due::Wake`]), which lets them go ([`HeldTable::release`]).
const WAKES_IN_PLACE: bool = wz_own::ONE_THREAD_LETS_GO;

/// A side of a link a task waits on, each with one slot for its waker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Opener,
    Reader,
    Writer,
}

impl Side {
    const ALL: [Self; 3] = [Self::Opener, Self::Reader, Self::Writer];

    const fn bit(self) -> u8 {
        match self {
            Self::Opener => 1,
            Self::Reader => 2,
            Self::Writer => 4,
        }
    }
}

/// The sides of a link whose waiter was woken by the waker its slot still keeps, a bit each
/// ([`WAKES_IN_PLACE`]); no byte in any other build, whose slots are emptied by a wake.
#[derive(Debug)]
struct Woken([u8; WAKES_IN_PLACE as usize]);

impl Woken {
    const NONE: Self = Self([0; WAKES_IN_PLACE as usize]);

    /// Mark `side` woken; whether it was not.
    fn mark(&mut self, side: Side) -> bool {
        let fresh = !self.holds(side);
        if let Some(sides) = self.0.first_mut() {
            *sides |= side.bit();
        }
        fresh
    }

    fn clear(&mut self, side: Side) {
        if let Some(sides) = self.0.first_mut() {
            *sides &= !side.bit();
        }
    }

    fn holds(&self, side: Side) -> bool {
        self.0.first().is_some_and(|sides| sides & side.bit() != 0)
    }
}

/// The wakers a link's row owes its host ([`Due::Wake`]): its opener's, reader's and writer's in
/// place, and on the heap a fourth, which only a host that leaves its effects undone while the same
/// link is waited on again can leave.
#[derive(Debug, Default)]
struct Wakes {
    held: [Option<Waker>; 3],
    spill: Vec<Waker>,
}

impl Wakes {
    /// Keep `waker` to be woken, once: a waker that wakes the same task as one kept already is
    /// that one, and is let go of; where one thread alone may let go ([`WAKES_IN_PLACE`]), both are
    /// kept. Whether it was kept anew.
    fn push(&mut self, waker: Waker) -> bool {
        let mut kept = self.held.iter().flatten().chain(self.spill.iter());
        if kept.any(|held| !WAKES_IN_PLACE && held.will_wake(&waker)) {
            return false;
        }
        match self.held.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => *slot = Some(waker),
            None => self.spill.push(waker),
        }
        true
    }

    /// How many are kept.
    fn count(&self) -> u32 {
        let count = self
            .held
            .iter()
            .flatten()
            .count()
            .saturating_add(self.spill.len());
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    fn pop(&mut self) -> Option<Waker> {
        self.spill
            .pop()
            .or_else(|| self.held.iter_mut().find_map(Option::take))
    }
}

/// How many of what is due the table's rows hold: links whose close is due, links due to be told
/// they drained, and tasks due to be woken. The rows say which link owes what; these say whether
/// any does, so a question of what is due walks no row while none is, and stops at the row that
/// owes it. Each is written where a row's due is set or cleared, and nowhere else.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Owed {
    closes: u32,
    drains: u32,
    wakes: u32,
}

impl Owed {
    /// Nothing due.
    const NONE: Self = Self {
        closes: 0,
        drains: 0,
        wakes: 0,
    };

    /// What `gone` held is due no more.
    fn take_away(&mut self, gone: Self) {
        self.closes = self.closes.saturating_sub(gone.closes);
        self.drains = self.drains.saturating_sub(gone.drains);
        self.wakes = self.wakes.saturating_sub(gone.wakes);
    }
}

/// What a call on a link may leave due: the counts of what the rows hold due ([`Owed`]), and where
/// the link is marked as having something to read ([`Mark`]), which every wake of a side of it
/// raises, so no side that came is told to a waiter and left unmarked for its session's step.
struct Dues<'a> {
    owed: &'a mut Owed,
    mark: Mark<'a>,
}

/// What a table method left for the host to do, with no lock held: whether anything is due. What
/// is due is held by the table, link by link, and the host takes it one item at a time with
/// [`AppLinkTable::next_due`] until there is none, so no call collects a list of its own.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[must_use = "the program's close, its drained and the wakes are the host's to perform"]
pub struct Effects {
    due: bool,
}

impl Effects {
    /// Whether there is nothing to do.
    pub fn is_empty(&self) -> bool {
        !self.due
    }

    fn absorb(&mut self, other: Effects) {
        self.due |= other.due;
    }
}

/// One thing the host does for the table, in the order [`AppLinkTable::next_due`] hands them
/// out: every close first, then every drained, then every wake.
#[derive(Debug)]
pub enum Due {
    /// Call the program's `close` for the link, then report it with
    /// [`HeldTable::close_done`].
    Close(LinkHandle),
    /// Tell the program the link, which refused its bytes for being full
    /// ([`InboundRefusal::Full`]), has been read down to half its bound.
    Drained(LinkHandle),
    /// Wake the task.
    Wake(Waker),
}

/// Where a link the session waits to open stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenProgress {
    /// Not up yet; the waker given is woken when that changes.
    Opening,
    /// It came up, and may have ended since: that end is the link's, which its reads meet.
    Open,
    /// It never came up and will not.
    Closed,
}

/// What a read of a stream found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamRead {
    /// This many bytes were copied into the buffer.
    Bytes(usize),
    /// Nothing queued; the waker given is woken when bytes arrive or the link closes.
    Empty,
    /// The link is closed and everything it carried has been read.
    End,
}

/// A place of a stream link lent to the program's stack ([`HeldTable::lend_place`]): it may write
/// the `len` bytes from `at`, which nothing else reaches, until the loan named `loan` ends
/// ([`HeldTable::commit_place`]).
#[cfg(feature = "app-link-lend")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LentPlace {
    /// Where the stack writes.
    pub at: NonNull<u8>,
    /// How many bytes it may write there.
    pub len: usize,
    /// The loan's name, given to no other of the table.
    pub loan: u64,
}

/// What a commit that ended a loan answers ([`HeldTable::commit_place`]): the next place of the
/// link or none, or why nothing was taken.
#[cfg(feature = "app-link-lend")]
pub type Committed = Result<Option<LentPlace>, InboundRefusal>;

/// What a session that reads a stream's bytes where they lie found
/// ([`HeldTable::hold_stream`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamHold {
    /// The oldest unread bytes that lie in one piece: `len` from `at`, which nothing writes until
    /// the session lets go of them ([`HeldTable::let_go_stream`]).
    Bytes {
        /// Where they start.
        at: NonNull<u8>,
        /// How many they are.
        len: usize,
    },
    /// As [`StreamRead::Empty`].
    Empty,
    /// As [`StreamRead::End`].
    End,
}

/// What a read of a datagram link found: `T` is what the reader made of the datagram it was lent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatagramRead<T> {
    /// One datagram, whole, as the reader took it.
    Datagram(T),
    /// Nothing queued; the waker given is woken when one arrives or the link closes.
    Empty,
    /// The link is closed and every datagram it carried has been read.
    End,
}

/// What a listener's next accept found: `T` is what the reader made of the link and of the locator
/// the program named for its remote end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceptRead<T> {
    /// A link the program accepted, as the reader took it.
    Accepted(T),
    /// None waiting; the waker given is woken when one is accepted or the listener closes.
    Empty,
    /// The listener is closed.
    End,
}

/// Whether a send may go to the program now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendGate {
    /// Call the program's send, then report what it answered with this ticket.
    Go(SendTicket),
    /// The link would block; the waker given is woken when it is writable or closed.
    Blocked,
    /// The link is not up yet; the waker given is woken when it is.
    Opening,
    /// The link is closing or closed.
    Closed,
    /// Another call of the program's on this link has not been answered yet; the waker given is
    /// woken when it is.
    Busy,
    /// The link's session is driven on another thread than the caller's, which alone may call the
    /// program for it.
    NotHere,
}

/// A send that [`HeldTable::begin_send`] let through, to be answered once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendTicket {
    handle: LinkHandle,
}

impl SendTicket {
    /// The link the send is on.
    pub const fn handle(self) -> LinkHandle {
        self.handle
    }
}

/// What a send came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendStep {
    /// The program took this many bytes; the caller sends the rest from there.
    Wrote(usize),
    /// The program would block, and the link became writable before the answer was heard: send
    /// again now.
    Retry,
    /// The program would block; the writer waits for its waker.
    Blocked,
    /// The link is closed.
    Closed,
    /// The program's send failed, or it answered more bytes than it was given; the link is
    /// closed.
    Failed,
}

/// The duties a link's machine recorded.
struct LinkDuties {
    duties: DutyOutbox,
}

impl LinkDuties {
    const WAKE: u8 = 1 << 0;
    const CLOSE: u8 = 1 << 1;
}

impl AppLinkActions for LinkDuties {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn close_program(&mut self) {
        self.duties.record(Self::CLOSE);
    }

    fn wake_waiters(&mut self) {
        self.duties.record(Self::WAKE);
    }
}

/// What a link holds for the session to read, in storage taken when the link is made: a stream's
/// bytes as the program handed them in, or each datagram as a record (its head, its locator, its
/// bytes). A call of the program's copies into it and a read copies out of it, so neither
/// allocates; only a link with no bound grows it.
struct RxRing {
    /// The storage; its length is the ring's capacity.
    buf: Store,
    /// Where the oldest byte held is.
    head: usize,
    /// How many bytes are held, the records' heads and locators included.
    len: usize,
    /// Where the bytes behind the head go on at the storage's front: its end, but for a loan that
    /// passed the rest of it over for the front ([`Self::lend`]).
    #[cfg(feature = "app-link-lend")]
    end: usize,
    /// The run behind what is held that the program's stack writes.
    #[cfg(feature = "app-link-lend")]
    loan: Loan,
}

/// A run of a stream's storage lent to the program's stack: its name, and how many bytes it is.
#[cfg(feature = "app-link-lend")]
#[derive(Debug, Clone, Copy)]
struct Loan {
    /// 0 for none.
    id: u64,
    len: usize,
}

#[cfg(feature = "app-link-lend")]
impl Loan {
    const NONE: Self = Self { id: 0, len: 0 };
}

/// The bytes a ring lies in: the row's own, taken of the heap, or a run of the storage a session
/// lent the table for the rows of its links ([`LentQueues`]).
enum Store {
    Own(Vec<u8>),
    Lent { base: NonNull<u8>, len: usize },
}

// SAFETY: a lent run is reached only through the table, under its lock, and stays the table's until
// it retires, its lender withdrawn and its last link done (`AppLinkTable::withdraw`), which drops
// this store with its row first: it moves to another thread with the table as storage of the row's
// own does.
unsafe impl Send for Store {}

impl Store {
    /// How many bytes it is, read without reaching one: the program's stack may be writing them.
    fn len(&self) -> usize {
        match self {
            Self::Own(bytes) => bytes.len(),
            Self::Lent { len, .. } => *len,
        }
    }

    /// Where its bytes start. No reference to all of them is made: a session reads some where they
    /// lie, out of the table's lock ([`HeldTable::hold_stream`]).
    fn base(&mut self) -> *mut u8 {
        match self {
            Self::Own(bytes) => bytes.as_mut_ptr(),
            Self::Lent { base, .. } => base.as_ptr(),
        }
    }

    /// The `len` bytes from `at`, cut to the storage.
    fn run(&self, at: usize, len: usize) -> &[u8] {
        let at = at.min(self.len());
        let len = len.min(self.len().saturating_sub(at));
        let base = match self {
            Self::Own(bytes) => bytes.as_ptr(),
            Self::Lent { base, .. } => base.as_ptr().cast_const(),
        };
        // SAFETY: the run lies within the storage, cut to it above, every byte of it written when
        // it was made; a lent one is the table's alone until its lender withdraws it, which lets
        // go of this store first (`LentQueues::over`). Bytes held for a read are written by none.
        unsafe { core::slice::from_raw_parts(base.add(at), len) }
    }

    /// Write `bytes` from `at` on, as many as the storage holds from there: how many.
    fn write(&mut self, at: usize, bytes: &[u8]) -> usize {
        let at = at.min(self.len());
        let len = bytes.len().min(self.len().saturating_sub(at));
        // SAFETY: the run lies within the storage, cut to it above, and `bytes`, which the
        // program or the table lends for the call, lies in none of it: a program is handed no
        // reference to it. No session reads the bytes written, as the ring holds them for none.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.base().add(at), len) };
        len
    }
}

impl RxRing {
    /// Over no byte, which takes nothing of the heap.
    fn of_none() -> Self {
        Self::over(Store::Own(Vec::new()))
    }

    /// Over `capacity` bytes of the heap, or `None` where it has not the room.
    fn with_capacity(capacity: usize) -> Option<Self> {
        let mut own = Vec::new();
        own.try_reserve_exact(capacity).ok()?;
        own.resize(capacity, 0);
        Some(Self::over(Store::Own(own)))
    }

    /// Over the `len` bytes at `base` a session lent the table.
    fn lent(base: NonNull<u8>, len: usize) -> Self {
        Self::over(Store::Lent { base, len })
    }

    fn over(buf: Store) -> Self {
        Self {
            #[cfg(feature = "app-link-lend")]
            end: buf.len(),
            #[cfg(feature = "app-link-lend")]
            loan: Loan::NONE,
            buf,
            head: 0,
            len: 0,
        }
    }

    fn capacity(&self) -> usize {
        self.buf.len()
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Where the storage goes on at its front.
    fn lap(&self) -> usize {
        #[cfg(feature = "app-link-lend")]
        {
            self.end
        }
        #[cfg(not(feature = "app-link-lend"))]
        {
            self.capacity()
        }
    }

    fn free(&self) -> usize {
        self.lap().saturating_sub(self.len)
    }

    /// The free run behind what is held: where it starts, and its length. What the program hands
    /// in is copied there, and its stack is lent it.
    fn behind(&self) -> (usize, usize) {
        let at = self.around(self.len);
        (at, self.free().min(self.lap().saturating_sub(at)))
    }

    /// Lend the stack `least` bytes or more in one run, and `most` at the most, by the name `id`:
    /// behind what is held or, where less is left there, from the storage's front, the rest passed
    /// over until what is held before it is read. `None`, with nothing lent, where neither is that
    /// long.
    #[cfg(feature = "app-link-lend")]
    fn lend(&mut self, id: u64, least: usize, most: usize) -> Option<LentPlace> {
        let (mut at, run) = self.behind();
        let mut len = run.min(most);
        if len < least {
            // What is free and not behind lies before the head.
            len = self.free().saturating_sub(run).min(most);
            if len < least {
                return None;
            }
            self.end = at;
            at = 0;
        }
        let place = NonNull::new(self.buf.base().wrapping_add(at))?;
        self.loan = Loan { id, len };
        Some(LentPlace {
            at: place,
            len,
            loan: id,
        })
    }

    #[cfg(feature = "app-link-lend")]
    fn is_lent(&self) -> bool {
        self.loan.id != 0
    }

    /// Whether the loan named `id` is out.
    #[cfg(feature = "app-link-lend")]
    fn lent_as(&self, id: u64) -> bool {
        self.is_lent() && self.loan.id == id
    }

    /// End the loan out, `taken` of its bytes held from here: `false`, with none held, for more
    /// than were lent.
    #[cfg(feature = "app-link-lend")]
    fn end_loan(&mut self, taken: usize) -> bool {
        let within = taken <= core::mem::replace(&mut self.loan, Loan::NONE).len;
        if within {
            self.len = self.len.saturating_add(taken);
        }
        self.start_over();
        within
    }

    /// A ring that holds nothing takes its next bytes at the storage's front, but for one the
    /// stack writes, whose next bytes are where it writes them.
    fn start_over(&mut self) {
        #[cfg(feature = "app-link-lend")]
        if self.is_lent() {
            return;
        }
        if self.len == 0 {
            self.head = 0;
            #[cfg(feature = "app-link-lend")]
            {
                self.end = self.capacity();
            }
        }
    }

    /// Room for `more` bytes, for the one link whose storage could not be taken whole when it was
    /// made: a link with no bound.
    fn grow_for(&mut self, more: usize) {
        let need = self.len.saturating_add(more);
        if need <= self.capacity() {
            return;
        }
        let mut next = alloc::vec![0; need.checked_next_power_of_two().unwrap_or(need)];
        let (first, second) = self.front(self.len);
        copy_runs(&mut next, first, second);
        self.buf = Store::Own(next);
        self.head = 0;
        #[cfg(feature = "app-link-lend")]
        {
            self.end = self.capacity();
        }
    }

    /// [`Self::append`], for the pieces of a datagram's record.
    // Out of line, as `Self::take_into` is: a datagram is queued and read in three pieces.
    #[inline(never)]
    fn push(&mut self, bytes: &[u8]) {
        self.append(bytes);
    }

    /// Hold `bytes`, which the caller has found room for: one copy into the run behind what is
    /// held, and one from the storage's front for what that cuts off.
    #[inline(always)]
    fn append(&mut self, bytes: &[u8]) {
        debug_assert!(bytes.len() <= self.free(), "the caller found room");
        let (at, run) = self.behind();
        let (first, rest) = bytes.split_at(run.min(bytes.len()));
        let mut held = self.buf.write(at, first);
        if !rest.is_empty() {
            cold_path();
            held = held.saturating_add(self.buf.write(0, rest));
        }
        self.len = self.len.saturating_add(held);
    }

    /// Where the byte `n` past the oldest lies, for an `n` of at most the storage's length.
    fn around(&self, n: usize) -> usize {
        // `head` is within the storage: the sum cannot wrap, and is less than twice its length.
        let at = self.head.wrapping_add(n);
        at.checked_sub(self.lap()).unwrap_or(at)
    }

    /// The oldest `n` bytes held (all of them when fewer are), in at most two runs.
    fn front(&self, n: usize) -> (&[u8], &[u8]) {
        let n = n.min(self.len);
        let to_end = self
            .buf
            .run(self.head, n.min(self.lap().saturating_sub(self.head)));
        let from_front = self.buf.run(0, n.saturating_sub(to_end.len()));
        (to_end, from_front)
    }

    /// The oldest bytes that lie in one piece, for a reader that lets go of them before they are
    /// consumed: a push lands behind what is held.
    fn oldest(&mut self) -> Option<(NonNull<u8>, usize)> {
        let len = self.len.min(self.lap().saturating_sub(self.head));
        let at = NonNull::new(self.buf.base().wrapping_add(self.head))?;
        (len != 0).then_some((at, len))
    }

    /// Let go of the oldest `n` bytes.
    fn consume(&mut self, n: usize) {
        let n = n.min(self.len);
        self.len = self.len.saturating_sub(n);
        let head = self.around(n);
        // Past where the bytes went on at the front, the whole storage is the ring's again.
        #[cfg(feature = "app-link-lend")]
        if head < self.head {
            self.end = self.capacity();
        }
        self.head = head;
        self.start_over();
    }

    /// Move the oldest bytes into `out`, as many as it holds: how many were moved.
    #[inline(never)]
    fn take_into(&mut self, out: &mut [u8]) -> usize {
        let mut taken = 0usize;
        while !self.is_empty() {
            let rest = out.get_mut(taken..).unwrap_or_default();
            let (run, _) = self.front(rest.len());
            let n = run.len();
            let Some(to) = rest.get_mut(..n).filter(|to| !to.is_empty()) else {
                break;
            };
            to.copy_from_slice(run);
            taken = taken.saturating_add(n);
            self.consume(n);
        }
        taken
    }
}

/// Copy `first` and then `second` into the front of `out`, as far as it reaches: how many bytes
/// were copied.
fn copy_runs(out: &mut [u8], first: &[u8], second: &[u8]) -> usize {
    // Each run is one block copy: a copy byte by byte through the chained runs cost every byte of
    // a received message its own bounds and run checks.
    let from_first = first.len().min(out.len());
    let (to_first, rest) = out.split_at_mut(from_first);
    let from_second = second.len().min(rest.len());
    let (Some(first), Some(second), Some(to_second)) = (
        first.get(..from_first),
        second.get(..from_second),
        rest.get_mut(..from_second),
    ) else {
        return 0;
    };
    to_first.copy_from_slice(first);
    to_second.copy_from_slice(second);
    from_first.saturating_add(from_second)
}

/// The storage a link of `kind` held to `queue` takes when it is made: the bound, and room
/// beside it for one datagram's head and widest locator, so an empty queue takes any datagram up
/// to the bound. A bound of 0 is read as 1, as [`Link::admits`] reads it; a listener carries
/// nothing; a link with no bound starts empty and grows, but for a stream whose storage is lent
/// (`app-link-lend`), which does not move under the stack that writes it.
const fn rx_capacity(kind: AppLinkKind, queue: Quota) -> usize {
    match (kind.is_listener(), queue.most()) {
        #[cfg(feature = "app-link-lend")]
        (false, None) if kind.is_stream() => UNBOUNDED_STREAM,
        (true, _) | (false, None) => 0,
        (false, Some(most)) if kind.is_datagram() => at_least_one(most)
            .saturating_add(RECORD_HEAD)
            .saturating_add(SOURCE_MAX),
        (false, Some(most)) => at_least_one(most),
    }
}

/// What a stream link with no bound holds in a build that lends its storage: two of the longest
/// batch, each with its two length bytes.
#[cfg(feature = "app-link-lend")]
const UNBOUNDED_STREAM: usize = 2 * ((1 << 16) + 1);

/// A bound of 0 read as 1, as [`Link::admits`] reads it.
const fn at_least_one(most: usize) -> usize {
    if most == 0 {
        1
    } else {
        most
    }
}

/// A session's word of how it stands: the stage its close came to in its low bits
/// ([`Self::raise`]), whether something a door left is to be done ([`Self::leave`]), and above them
/// how many calls its links have out into the program. One word,
/// which every door of the session reads already to find the session closed, so one made from
/// inside such a call finds that by the same read, and one that finds the word clear knows neither
/// is so.
///
/// A call is counted by a read and a write apart, in the hold of the table its crossings take
/// already, so counting one takes no exclusive access of its own. Every other write is one exchange,
/// as threads that close a session at once write the word at once, and is made while no call is
/// counted, which its maker shows ([`CallsStill`]).
#[derive(Debug)]
pub struct LinkCallsWord(AtomicU32);

/// The word a call is counted in for no session: a link no session opened, and what a program's own
/// thread performs. Nothing reads it.
static NOBODY: LinkCallsWord = LinkCallsWord::new();

impl LinkCallsWord {
    /// How many stages the low bits tell apart.
    const STAGES: u32 = 16;
    /// Every bit above those that hold the stage.
    const PAST_STAGE: u32 = !(Self::STAGES - 1);
    /// Something a door made from inside such a call left for the session to do once it is out of
    /// it ([`Self::leave`]).
    const LEFT: u32 = Self::STAGES;
    /// One call, above the bits of the stage and of what is left.
    pub(crate) const CALL: u32 = 2 * Self::LEFT;

    /// A session that stands, no call of its links' out.
    pub const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// The word itself: 0 for a session that stands with no call of its links' out and nothing left
    /// to do.
    #[inline(always)]
    pub fn load(&self, order: Ordering) -> u32 {
        self.0.load(order)
    }

    /// The stage `word` holds.
    pub const fn stage(word: u32) -> u8 {
        (word % Self::STAGES) as u8
    }

    /// Whether `word` says something is left to do ([`Self::leave`]).
    pub const fn left(word: u32) -> bool {
        word & Self::LEFT != 0
    }

    /// Whether `word` holds a call out.
    pub const fn calls(word: u32) -> bool {
        word >= Self::CALL
    }

    /// Raise the stage to `stage`, below 16, where it stands lower: what is written before is there
    /// for whoever reads the word so with an acquire.
    pub fn raise(&self, stage: u8, _: &CallsStill<'_>) {
        let _ = self
            .0
            .try_update(Ordering::Release, Ordering::Relaxed, |word| {
                let raised = u32::from(Self::stage(word).max(stage)) % Self::STAGES;
                Some((word & Self::PAST_STAGE) | raised)
            });
    }

    /// Say that something is left to do, written before this for whoever takes it
    /// ([`Self::take_left`]).
    pub fn leave(&self, _: &CallsStill<'_>) {
        self.0.fetch_or(Self::LEFT, Ordering::Release);
    }

    /// Take the word that something is left to do back, before what is left is read: what is left
    /// from here on says so again.
    pub fn take_left(&self, _: &CallsStill<'_>) {
        self.0.fetch_and(!Self::LEFT, Ordering::Acquire);
    }
}

impl Default for LinkCallsWord {
    fn default() -> Self {
        Self::new()
    }
}

/// What the doors a program made from inside its transport's call left for the session to do
/// ([`LinkCallsWord::leave`]), in the order they did, each a `T` naming a row of the session's tables.
/// It takes memory as the first is left and gives it back as they are taken, so a session whose
/// program lets go of nothing there holds none.
#[derive(Debug)]
pub struct LeftInCall<T>(Vec<T>);

impl<T> LeftInCall<T> {
    /// Nothing left.
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Leave `one` after what was left before it: `false`, with nothing left, where there is no
    /// memory for it.
    pub fn leave(&mut self, one: T) -> bool {
        let room = self.0.try_reserve(1).is_ok();
        if room {
            self.0.push(one);
        }
        room
    }

    /// Take everything left, in order.
    pub fn take(&mut self) -> alloc::vec::IntoIter<T> {
        core::mem::take(&mut self.0).into_iter()
    }
}

impl<T> Default for LeftInCall<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// That no other thread counts a call in a session's word while this stands: what every write of the
/// word takes, so none is made beside a count, which would write the word as it stood before it. A
/// hold of the table the session's links lie in shows it ([`HeldTable::calls_still`]), and so does a
/// session whose links count none ([`Self::none_counted`]).
#[derive(Debug)]
pub struct CallsStill<'h>(PhantomData<&'h mut AppLinkTable>);

impl CallsStill<'_> {
    /// Of a session whose word no stack counts calls in: its links' stack lets the word it is lent
    /// go unread, as one that calls no program does.
    pub const fn none_counted() -> Self {
        Self(PhantomData)
    }
}

/// How a count of calls is stored: a reader finds the session's stage in the word a call left there,
/// so the store releases what the stage was raised with, where another thread reads it.
const COUNTED: Ordering = if NAMES_CALLER {
    Ordering::Release
} else {
    Ordering::Relaxed
};

/// Where the calls a link makes into the program are counted: the word of the session that opened
/// the link ([`LinkCallsWord`]), or nobody's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallsAt(NonNull<LinkCallsWord>);

// SAFETY: the word is an atomic, shared with every thread that makes a call of the session's.
unsafe impl Send for CallsAt {}
// SAFETY: as above.
unsafe impl Sync for CallsAt {}

impl CallsAt {
    /// No session's.
    pub const NOBODY: Self = Self(NonNull::from_ref(&NOBODY));

    /// The word `at`.
    ///
    /// # Safety
    /// `at` is a session's word, which stays where it is, valid for reads and writes as an atomic,
    /// until every link opened with it, or accepted on one, was released
    /// ([`HeldTable::release`]).
    pub const unsafe fn of(at: NonNull<LinkCallsWord>) -> Self {
        Self(at)
    }

    fn word(&self) -> &LinkCallsWord {
        // SAFETY: the maker's word (`Self::of`), or a static.
        unsafe { self.0.as_ref() }
    }

    /// A call is out from here until [`Self::end`].
    #[inline(always)]
    pub(crate) fn begin(self, _: &CallsStill<'_>) {
        let word = &self.word().0;
        let out = word.load(Ordering::Relaxed);
        word.store(out.wrapping_add(LinkCallsWord::CALL), COUNTED);
    }

    #[inline(always)]
    pub(crate) fn end(self, _: &CallsStill<'_>) {
        let word = &self.word().0;
        let out = word.load(Ordering::Relaxed);
        word.store(out.wrapping_sub(LinkCallsWord::CALL), COUNTED);
    }
}

/// A link's machine, entered: the W3C SCXML 3.3 entry of the initial `Opening` leaf records no
/// duty.
#[inline(never)]
fn new_machine() -> AppLinkMachine<LinkDuties> {
    let mut machine = AppLinkMachine::new(AppLinkPolicy::new_with_checked_session_id(
        APP_LINK_SESSION_ID,
        LinkDuties {
            duties: DutyOutbox::default(),
        },
    ));
    machine.initialize().unwrap_or_else(|never| match never {});
    let _ = machine.policy().actions().duties.take();
    machine
}

/// [`Link::calls_out`] of a call counted in the word of the link's own session.
const CALL_OF_ITS_SESSION: u8 = 1;
/// Of a close or a drained performed for another session than the link's: that session's word
/// counts it, and which one it is the row does not say.
const CALL_OF_ANOTHER: u8 = 2;
/// Of a call that was out as the link's session let the link go: counted nowhere since.
const CALL_LET_GO: u8 = 3;
/// Beside whose word counts the call out: a send was refused for it, or a task waits for its end
/// ([`Link::await_call`]).
const CALL_AWAITED: u8 = 1 << 7;

/// Whether a call out keeps the word of the thread it is made on: where one thread makes every call
/// of the library's, a call out is that thread's.
pub(crate) const NAMES_CALLER: bool = !wz_own::ONE_THREAD_LETS_GO;

struct Link {
    kind: AppLinkKind,
    machine: AppLinkMachine<LinkDuties>,
    /// What the program handed in and the session has not read.
    rx: RxRing,
    /// The session reads the ring's oldest bytes where they lie ([`HeldTable::hold_stream`]).
    being_read: bool,
    /// The bytes the program handed in and the session has not read: what the bound counts, the
    /// datagrams' heads and locators left out.
    queued: usize,
    /// The listener that accepted the link while the session has not taken it from there
    /// ([`HeldTable::next_accepted`]); 0 for any other link.
    accepted_by: LinkHandle,
    /// The order the link was accepted in, which a listener hands its links out by.
    accepted_order: u64,
    /// The locator the program named for the remote end of an accepted link, in the link's row.
    remote: PlacedText<SOURCE_MAX>,
    /// Whether the program named `remote`: the link was accepted.
    remote_named: bool,
    reader: Option<Waker>,
    writer: Option<Waker>,
    opener: Option<Waker>,
    /// The program said the link is writable since the send that is out began: a would-block
    /// that send answers is sent again at once ([`SendStep::Retry`]).
    writable_since_send: bool,
    /// Calls of the program's the table let through on the link and has not heard the end of:
    /// an open from [`HeldTable::reserve_open`] to [`HeldTable::opened`], a send from
    /// [`HeldTable::begin_send`] to [`HeldTable::send_answered`], a close or a drained
    /// from [`AppLinkTable::next_due`] to [`HeldTable::close_done`] or
    /// [`HeldTable::drained_done`]. The table lets one through at a time, and frees no row
    /// with one out (docs/formal/app-transport, `OneCallPerLink` and `FreeWhenNoCallOut`).
    /// 0 for none out, else whose word counts it ([`CALL_OF_ITS_SESSION`], read by
    /// [`Link::call_out`]), and whether its end is waited for ([`CALL_AWAITED`]).
    calls_out: u8,
    /// The word of the session that opened the link, or took it from its listener, where the calls
    /// made for it are counted; nobody's once the session let the link go.
    calls_at: CallsAt,
    /// The word of the thread the call out is made on, 0 while it was given none and in a build that
    /// names no caller ([`NAMES_CALLER`]). Of a link whose session the program drives, the thread it
    /// drives it on, which alone calls the program for the link, for as long as the row holds it.
    caller: usize,
    /// The link's session is driven by the program: `caller` is its drive thread.
    driven: bool,
    /// The session has let the link go; the row is free again once the link is closed.
    released: bool,
    /// The program's bytes were refused for the bound since the queue last drained: it is told
    /// when the session has read the queue down.
    refused_full: bool,
    /// The most bytes the link queues of what the program handed in and the session has not read:
    /// the `APP_LINK_QUEUE_BYTES` of the session that opened the link, or of the listener it was
    /// accepted on.
    queue: Quota,
    /// The program's close is due ([`Due::Close`]).
    close_due: bool,
    /// The program is due to be told the link drained ([`Due::Drained`]).
    drained_due: bool,
    /// The sides woken by the waker their slot still keeps.
    woken: Woken,
    /// The tasks due to be woken ([`Due::Wake`]).
    wake_due: Wakes,
    /// Why the program said the link failed ([`HeldTable::state_cause`]), `None` until it
    /// says: what the session tells of the link's end when the link ends. A statement of no kind
    /// is a statement still: the program's stack ended the link and said no more.
    cause: Option<crate::link::LinkCause>,
    /// Why the link ended, decided once by the event that ended it ([`end_of`]): `None` while
    /// it carries, and for a link the session closed itself. Every reach of the session that
    /// meets the end reads it here ([`AppLinkTable::end_cause`]), so the cause told does not
    /// depend on whether a read or a send met the end first.
    ended: Option<crate::link::LostCause>,
    /// The destinations a group link keeps ([`HeldTable::aim_group`]), each a canonical
    /// `udp/<address>:<port>` and a space after it; empty for any other link.
    aimed_at: String,
    /// The interface a group link's locator names (`iface=`), as written; empty for none.
    iface: String,
    /// The session whose lent rows the link took, and the links accepted on it take
    /// ([`HeldTable::reserve_lent`]); `None` for a link of a session that lent none.
    rows_of: Option<Lender>,
}

impl Link {
    /// No call is counted beside this reach of the link, made in a hold of its table.
    #[inline(always)]
    fn calls_still(&mut self) -> CallsStill<'_> {
        CallsStill(PhantomData)
    }

    /// A call is out for the link in its session's word, until [`Self::count_call_ended`].
    #[inline(always)]
    fn count_call(&mut self) {
        self.calls_at.begin(&self.calls_still());
    }

    #[inline(always)]
    fn count_call_ended(&mut self) {
        self.calls_at.end(&self.calls_still());
    }

    /// The call begun is made on the thread whose word is `thread`, one that may make it
    /// ([`Self::may_be_called_on`]).
    #[inline(always)]
    fn called_on(&mut self, thread: usize) {
        if NAMES_CALLER && !self.driven {
            self.caller = thread;
        }
    }

    /// Whether the thread whose word is `thread` may call the program for the link.
    #[inline(always)]
    const fn may_be_called_on(&self, thread: usize) -> bool {
        !self.driven || self.caller == thread
    }

    /// [`HeldTable::aim_group`] of this link, a group's, which keeps no destination yet.
    // Out of line: the read group is a value of its own, and the open of every kind of link would
    // hold room for it beside the locator the program is handed.
    #[inline(never)]
    fn aim(&mut self, locator: &str) -> Result<(), CapacityFull<()>> {
        let Ok(read) = crate::group_locator::parse_group_locator(
            locator,
            crate::locator_grammar::PairRule::OF_THE_BUILD,
        ) else {
            return Ok(());
        };
        let Some(udp) = read.udp() else {
            return Ok(());
        };
        let port = udp.group().port();
        for address in core::iter::once(udp.group().ip()).chain(udp.joins().iter().copied()) {
            // A scope is no part of the text a destination is handed in. Written by the core's
            // address writer, so the image carries no `core::net` text form for it.
            let mut text = [0; SOCKET_ADDR_TEXT_LEN];
            let address = socket_addr_text(core::net::SocketAddr::new(address, port), &mut text);
            for piece in ["udp/", address, " "] {
                push_heap_text(&mut self.aimed_at, piece)?;
            }
        }
        push_heap_text(&mut self.iface, udp.iface().unwrap_or_default())
    }

    /// A link with no handle yet over the storage `rx`, written at `at` field by field: no frame
    /// holds a copy of the whole link, which its locator makes hundreds of bytes.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Link` and holds no live value.
    #[inline(never)]
    unsafe fn write_over(at: *mut Self, rx: RxRing) {
        write_fields!(
            at,
            Link {
                kind: AppLinkKind::StreamDial,
                machine: new_machine(),
                rx: rx,
                being_read: false,
                queued: 0,
                accepted_by: 0,
                accepted_order: 0,
                remote: PlacedText::new(),
                remote_named: false,
                reader: None,
                writer: None,
                opener: None,
                writable_since_send: false,
                calls_out: 0,
                calls_at: CallsAt::NOBODY,
                caller: 0,
                driven: false,
                released: false,
                refused_full: false,
                queue: Quota::at_most(0),
                close_due: false,
                drained_due: false,
                woken: Woken::NONE,
                wake_due: Wakes::default(),
                cause: None,
                ended: None,
                aimed_at: String::new(),
                iface: String::new(),
                rows_of: None,
            } in_place {}
        );
    }

    /// The link, which is done, lets go of the storage a session lent it for its queue, which it
    /// answers for its lender to give back: it keeps none after. `None` where it held none.
    fn leave_queue(&mut self) -> Option<(NonNull<u8>, usize)> {
        let Store::Lent { base, len } = self.rx.buf else {
            return None;
        };
        self.rx = RxRing::of_none();
        self.queued = 0;
        Some((base, len))
    }

    /// Make the row a new link of `kind` held to `queue`, Opening, its storage kept. What is
    /// due of the link the row held before stays due: a wake still reaches its task.
    fn reset(&mut self, kind: AppLinkKind, queue: Quota) {
        self.kind = kind;
        self.machine = new_machine();
        self.rx.consume(usize::MAX);
        self.queued = 0;
        self.accepted_by = 0;
        self.accepted_order = 0;
        self.remote.clear();
        self.remote_named = false;
        self.reader = None;
        self.writer = None;
        self.opener = None;
        self.woken = Woken::NONE;
        self.writable_since_send = false;
        self.calls_out = 0;
        self.calls_at = CallsAt::NOBODY;
        self.caller = 0;
        self.driven = false;
        self.released = false;
        self.refused_full = false;
        self.queue = queue;
        self.cause = None;
        self.ended = None;
        self.aimed_at.clear();
        self.iface.clear();
        self.rows_of = None;
    }

    /// Whether a read of the link would answer now, `waiting` a link accepted on it or not.
    fn is_readable(&self, waiting: bool) -> bool {
        waiting || !self.holds_nothing() || self.is_gone()
    }

    /// Whether the link holds no byte and no datagram unread.
    fn holds_nothing(&self) -> bool {
        self.rx.is_empty()
    }

    /// The oldest bytes of a stream that lie in one piece, which stay where they are until
    /// [`Self::let_go`]; `None` where none is unread.
    fn hold(&mut self) -> Option<(NonNull<u8>, usize)> {
        debug_assert!(self.reads_in_place(), "a queue that may move");
        let oldest = self.rx.oldest()?;
        self.being_read = true;
        Some(oldest)
    }

    /// The session reads nothing of the stream where it lies any more, and read its oldest `n`
    /// bytes.
    fn let_go(&mut self, n: usize) {
        self.being_read = false;
        self.rx.consume(n);
    }

    /// Whether the session may read the link's bytes where they lie: a stream's, but for one with
    /// no bound, whose queue moves as it grows.
    fn reads_in_place(&self) -> bool {
        self.kind.is_stream() && (cfg!(feature = "app-link-lend") || self.queue.most().is_some())
    }

    /// The bytes the link may hold unread, `None` for a queue that grows. A bound of 0 is read as
    /// 1, as [`Self::admits`] reads it.
    fn most(&self) -> Option<usize> {
        match self.queue.most() {
            Some(most) => Some(most.max(1)),
            #[cfg(feature = "app-link-lend")]
            None if self.kind.is_stream() => Some(UNBOUNDED_STREAM),
            None => None,
        }
    }

    /// The bytes a stream that may hold `most` has room left for. Its storage may be longer: a
    /// row's is what the widest kind of link takes.
    fn room(&self, most: usize) -> usize {
        most.saturating_sub(self.queued).min(self.rx.free())
    }

    /// Hold `bytes` the program hands in on a stream behind what it holds, and wake the reader:
    /// refused past its bound at once ([`InboundRefusal::TooLarge`]), and past the room it has
    /// left ([`InboundRefusal::Full`]), when the program is told once it is read down. An empty
    /// stream takes any call within its bound.
    // Laid out in its one caller, so a batch handed in passes one body.
    #[inline(always)]
    fn take_in(&mut self, dues: &mut Dues<'_>, bytes: &[u8]) -> Result<Effects, InboundRefusal> {
        // The bytes would come before those the stack is receiving.
        #[cfg(feature = "app-link-lend")]
        if self.rx.is_lent() {
            cold_path();
            return Err(InboundRefusal::Lent);
        }
        if let Some(most) = self.most() {
            if bytes.len() > most {
                cold_path();
                return Err(InboundRefusal::TooLarge);
            }
            if bytes.len() > self.room(most) {
                cold_path();
                self.refused_full = true;
                return Err(InboundRefusal::Full);
            }
        } else {
            cold_path();
            self.rx.grow_for(bytes.len());
        }
        self.rx.append(bytes);
        Ok(self.brought(dues, bytes.len()))
    }

    /// Why the program's stack may receive no more on the link, where it may not.
    #[cfg(feature = "app-link-lend")]
    fn refuses_bytes(&self) -> Option<InboundRefusal> {
        match self.state() {
            AppLinkState::Opening => Some(InboundRefusal::NotOpen),
            AppLinkState::Open | AppLinkState::Blocked => None,
            // Its close returned: the row stays for the loan alone, and the program holds no link
            // of this name any more.
            state if self.released && has_ended(state) => Some(InboundRefusal::NoSuchLink),
            _ => Some(InboundRefusal::Closed),
        }
    }

    /// Lend the run the next bytes land in, by the name `loan`: a quarter of what the link may hold
    /// or more. None where no free run is that long, when the program is told once one is: a stream
    /// read down to half has one (`Self::note_read`).
    #[cfg(feature = "app-link-lend")]
    fn lend_next(&mut self, loan: u64) -> Option<LentPlace> {
        let most = self.most()?;
        let least = most.checked_div(4).unwrap_or(0).max(1);
        let place = self.rx.lend(loan, least, self.room(most));
        self.refused_full |= place.is_none();
        place
    }

    /// Lower the `mark` of a link once a read left it nothing more to read: `empty`, which the
    /// reader answers of the storage it read. Whether the mark stands, more being there.
    fn lower_if_read(&self, empty: bool, mark: Mark<'_>) -> bool {
        let read = empty && !self.is_gone();
        if read {
            mark.lower();
        }
        !read
    }

    /// Whether the program would take bytes sent on the link now, with no call of its out on the
    /// link, or the link has ended, which the send that follows meets.
    fn is_writable(&self) -> bool {
        let state = self.state();
        (state == AppLinkState::Open && self.calls_out == 0) || is_gone(state)
    }

    /// Whose word counts the call out on the link, 0 for none out.
    fn call_out(&self) -> u8 {
        self.calls_out & !CALL_AWAITED
    }

    /// Keep `waker` for the link's next room: its opener's while it opens, else its writer's, which
    /// the end of a call out on the link wakes too.
    fn keep_for_room(&mut self, waker: Option<&Waker>) {
        self.await_call();
        let side = if self.state() == AppLinkState::Opening {
            Side::Opener
        } else {
            Side::Writer
        };
        self.keep(side, waker);
    }

    /// Have the end of the call out on the link, where one is, wake the link's waiters.
    fn await_call(&mut self) {
        if self.calls_out != 0 {
            self.calls_out |= CALL_AWAITED;
        }
    }

    /// Where the waker of the task that waits on `side` is kept.
    fn slot(&mut self, side: Side) -> &mut Option<Waker> {
        match side {
            Side::Opener => &mut self.opener,
            Side::Reader => &mut self.reader,
            Side::Writer => &mut self.writer,
        }
    }

    /// Keep `waker` until `side` comes: the one its slot holds of it already, woken or not, with
    /// no count of its session taken, or a clone.
    fn keep(&mut self, side: Side, waker: Option<&Waker>) {
        let Some(waker) = waker else {
            return;
        };
        self.woken.clear(side);
        match self.slot(side) {
            Some(held) if held.will_wake(waker) => {}
            slot => *slot = Some(waker.clone()),
        }
    }

    /// Let go of the datagram at the front of the queue, its `len` bytes read and its head
    /// and locator taken before them.
    fn datagram_read(&mut self, dues: &mut Dues<'_>, len: usize) {
        self.rx.consume(len);
        self.queued = self.queued.saturating_sub(len);
        self.note_read(dues);
    }

    /// Whether the link takes what would leave `count` bytes queued in one direction. A quota of
    /// 0 is read as 1: a link always takes one byte.
    fn admits(&self, count: usize) -> bool {
        count <= 1 || self.queue.admits(count)
    }

    fn state(&self) -> AppLinkState {
        self.machine.get_current_state()
    }

    /// The bytes queued and not yet read.
    fn queued(&self) -> usize {
        self.queued
    }

    /// After a read: a link that refused the program for being full and is now read down to half
    /// of its bound is one the program is told of. A link with no bound refuses nothing.
    fn note_read(&mut self, dues: &mut Dues<'_>) {
        if !self.refused_full {
            return;
        }
        let read_down = self
            .most()
            .is_none_or(|most| self.queued() <= most.checked_div(2).unwrap_or(0));
        if read_down {
            self.refused_full = false;
            if !self.drained_due {
                dues.owed.drains = dues.owed.drains.saturating_add(1);
            }
            self.drained_due = true;
        }
    }

    /// What the link holds due, counted as the table counts it ([`Owed`]).
    fn owed(&self) -> Owed {
        Owed {
            closes: u32::from(self.close_due),
            drains: u32::from(self.drained_due),
            wakes: self.wake_due.count(),
        }
    }

    /// Whether the row holds a waker its host is to let go of.
    fn holds_owed_waker(&self) -> bool {
        self.wake_due.count() != 0
    }

    fn is_gone(&self) -> bool {
        is_gone(self.state())
    }

    /// Whether the link has gone and its row holds nothing due that names it, nor a call of the
    /// program's out on it.
    fn is_done(&self) -> bool {
        self.released
            && has_ended(self.state())
            && !self.close_due
            && !self.drained_due
            && self.calls_out == 0
            && self.is_reached_by_none()
    }

    /// Whether neither the program's stack nor the session's reader is in the link's storage
    /// outside the table's lock: the row, and what its storage stands by, stay while one is.
    fn is_reached_by_none(&self) -> bool {
        #[cfg(feature = "app-link-lend")]
        if self.rx.is_lent() {
            return false;
        }
        !self.being_read
    }

    /// Why a send on the link may not go to the program now, `waker` kept where it will later.
    // Out of line and cold: a send finds its link open, with no call out on it.
    #[cold]
    #[inline(never)]
    fn send_held(&mut self, waker: Option<&Waker>) -> SendGate {
        if self.kind.is_listener() {
            return SendGate::Closed;
        }
        match self.state() {
            AppLinkState::Opening => {
                self.keep(Side::Opener, waker);
                SendGate::Opening
            }
            AppLinkState::Blocked => {
                self.keep(Side::Writer, waker);
                SendGate::Blocked
            }
            // Another call of the program's is out on the link: a send, or the open the program
            // reported up from inside it.
            AppLinkState::Open => {
                self.await_call();
                self.keep(Side::Writer, waker);
                SendGate::Busy
            }
            AppLinkState::Closing
            | AppLinkState::Closed
            | AppLinkState::Withdrawing
            | AppLinkState::Refused => SendGate::Closed,
        }
    }

    /// A call the table let through on the link ended: a close or a drained left due for it is
    /// the host's to take now. Where a send was refused meanwhile, or a task waits for the end, the
    /// link's waiters are woken: the writer for its turn, and the reader, whose session's step
    /// makes the sends it owes.
    fn call_ended(&mut self, dues: &mut Dues<'_>) -> Effects {
        let awaited = self.calls_out & CALL_AWAITED != 0;
        self.calls_out = 0;
        let mut effects = Effects {
            due: self.close_due || self.drained_due,
        };
        if awaited {
            cold_path();
            effects.absorb(self.wake(dues, Side::Writer));
            effects.absorb(self.wake(dues, Side::Reader));
        }
        effects
    }

    /// `side` of the link came: its row is marked for its session's step, and the task that waits
    /// on it, when there is one, is owed a wake of its host, or is woken here
    /// ([`WAKES_IN_PLACE`]) by the waker its slot keeps for the link's next wait. A link the
    /// session let go has no next wait, so there the host is owed the waker beside.
    fn wake(&mut self, dues: &mut Dues<'_>, side: Side) -> Effects {
        // Marked whether or not anyone waits: a step reads its session's rows by their marks.
        dues.mark.raise();
        if WAKES_IN_PLACE {
            let fresh = self.woken.mark(side);
            if let Some(waker) = self.slot(side).as_ref().filter(|_| fresh) {
                waker.wake_by_ref();
            }
            if !self.released {
                return Effects::default();
            }
        }
        self.owe_waker(dues, side)
    }

    /// The waker `side`'s slot keeps, when it keeps one, is its host's to wake and let go of.
    fn owe_waker(&mut self, dues: &mut Dues<'_>, side: Side) -> Effects {
        self.woken.clear(side);
        match self.slot(side).take() {
            Some(waker) => {
                if self.wake_due.push(waker) {
                    dues.owed.wakes = dues.owed.wakes.saturating_add(1);
                }
                Effects { due: true }
            }
            None => Effects::default(),
        }
    }

    /// Whether the link takes a datagram of `len` bytes, queued in `stored` bytes of its
    /// storage: refused past its bound at once ([`InboundRefusal::TooLarge`]), and past what its
    /// queue holds now ([`InboundRefusal::Full`]), when the program is told once it is read down.
    /// An empty queue takes whatever is within the bound: the storage holds the bound.
    fn admit(&mut self, len: usize, stored: usize) -> Result<(), InboundRefusal> {
        let widest = self.most();
        if widest.is_some_and(|widest| len > widest) {
            cold_path();
            return Err(InboundRefusal::TooLarge);
        }
        if widest.is_none() {
            self.rx.grow_for(stored);
        }
        // A bounded link's storage takes the widest item whole, so this refuses only a link of a
        // row that holds no queue (a lent row of none, which a listener takes).
        if stored > self.rx.capacity() {
            cold_path();
            return Err(InboundRefusal::TooLarge);
        }
        if !self.rx.is_empty()
            && (!self.admits(self.queued().saturating_add(len)) || stored > self.rx.free())
        {
            cold_path();
            self.refused_full = true;
            return Err(InboundRefusal::Full);
        }
        Ok(())
    }

    /// Queue the datagram `bytes`, which [`Self::admit`] took, with the locator it came from, and
    /// wake the reader.
    fn push(&mut self, dues: &mut Dues<'_>, bytes: &[u8], source: Option<&str>) -> Effects {
        let name = source.map_or(&[][..], str::as_bytes);
        // Both fit their bytes: the lengths were checked against DATAGRAM_MAX and SOURCE_MAX.
        let [low, high] = u16::try_from(bytes.len()).unwrap_or(u16::MAX).to_le_bytes();
        let named = match source {
            Some(_) => u8::try_from(name.len())
                .unwrap_or(u8::MAX)
                .saturating_add(1),
            None => 0,
        };
        self.rx.push(&[low, high, named]);
        self.rx.push(name);
        self.rx.push(bytes);
        self.brought(dues, bytes.len())
    }

    /// The link holds `len` bytes more of the program's: they are counted and the reader woken.
    fn brought(&mut self, dues: &mut Dues<'_>, len: usize) -> Effects {
        self.queued = self.queued.saturating_add(len);
        self.wake(dues, Side::Reader)
    }

    /// Whether a group datagram sent to `destination`, arriving on `interface` where the program
    /// named one, is this link's: an open group link that keeps the destination, on the interface
    /// its locator names where both name one.
    fn is_sent_to(&self, destination: &str, interface: Option<&str>) -> bool {
        self.kind == AppLinkKind::Group
            && matches!(self.state(), AppLinkState::Open | AppLinkState::Blocked)
            && self
                .aimed_at
                .as_bytes()
                .split(|byte| *byte == b' ')
                .any(|kept| keeps_destination(kept, destination.as_bytes()))
            && (self.iface.is_empty() || interface.is_none_or(|named| named == self.iface))
    }

    /// Run `event` and keep what it asked of the host as due. The event that ends a link that
    /// carried decides why it ended.
    fn drive(&mut self, dues: &mut Dues<'_>, event: AppLinkEvent) -> Effects {
        let carried = !self.is_gone();
        self.machine.process_event(event);
        if carried && self.is_gone() {
            self.ended = end_of(event);
        }
        let duties = self.machine.policy().actions().duties.take();
        let mut effects = Effects::default();
        if duties.has(LinkDuties::WAKE) {
            for side in Side::ALL {
                effects.absorb(self.wake(dues, side));
            }
        }
        if duties.has(LinkDuties::CLOSE) {
            if !self.close_due {
                dues.owed.closes = dues.owed.closes.saturating_add(1);
            }
            self.close_due = true;
            effects.due = true;
        }
        effects
    }
}

/// Whether a link in `state` is gone or going: let go of by the session, or ended, whether or not
/// it came up first.
fn is_gone(state: AppLinkState) -> bool {
    matches!(
        state,
        AppLinkState::Closing
            | AppLinkState::Closed
            | AppLinkState::Withdrawing
            | AppLinkState::Refused
    )
}

/// Whether a link in `state` has ended, whether or not it came up first.
fn has_ended(state: AppLinkState) -> bool {
    matches!(state, AppLinkState::Closed | AppLinkState::Refused)
}

/// Why a link ended whose stack said it wrote more bytes than the place it was lent holds, or sent
/// more than it was offered: told as a failure with no number in a build that names no such kind.
#[cfg(any(test, feature = "call-cause", feature = "app-link-lend"))]
const OVERSTATED: crate::link::LinkCause = {
    use crate::link::{LinkCause, LinkCauseKind};
    #[cfg(feature = "call-cause")]
    let kind = LinkCauseKind::Overread;
    #[cfg(not(feature = "call-cause"))]
    let kind = LinkCauseKind::Other;
    LinkCause::new(kind, 0)
};

/// Why `event`, which ended a link, ended it. Each is the program's stack saying the link went,
/// which takes no more bytes over it, so it is told as a statement of that stack and the session
/// owes its peer no Close there, as upstream writes none over a link that died: the program's
/// close, and a send it answered closed, of the peer's close's kind; a send it failed as a failure
/// with no number, which `OVERSTATED` stands over where it answered with more than it was offered. The session's own close names
/// none: the session knows why it closed.
fn end_of(event: AppLinkEvent) -> Option<crate::link::LostCause> {
    use crate::link::{LinkCause, LinkCauseKind, LostCause};
    let kind = match event {
        AppLinkEvent::LinkClosed | AppLinkEvent::SendClosed => LinkCauseKind::ClosedByPeer,
        AppLinkEvent::SendFailed => LinkCauseKind::Other,
        _ => return None,
    };
    Some(LostCause::Stated(LinkCause::new(kind, 0)))
}

/// The bytes of a link's storage that the datagram `bytes` takes queued: its head and locator
/// beside it.
fn stored_len(bytes: &[u8], source: Option<&str>) -> usize {
    RECORD_HEAD
        .saturating_add(source.map_or(0, str::len))
        .saturating_add(bytes.len())
}

/// Whether a link that keeps `kept` reads a datagram sent to `destination`: the same text, or, for
/// a group named on port 0, whose port the program's stack chose, the same address with any port
/// in its canonical text (decimal, no leading zero, not 0).
fn keeps_destination(kept: &[u8], destination: &[u8]) -> bool {
    let Some(address) = kept.strip_suffix(b":0") else {
        return !kept.is_empty() && kept == destination;
    };
    destination
        .strip_prefix(address)
        .and_then(|rest| rest.strip_prefix(b":"))
        .is_some_and(|port| {
            port.first() != Some(&b'0')
                && crate::address_text::read_port(port).is_some_and(|port| port != 0)
        })
}

/// The handle of the link named by `count` (`Rows::count_from`), whose row lies at `place`,
/// `next` moved past it: the counts passed over name no link.
fn next_handle(next: &mut LinkHandle, count: LinkHandle, place: Place) -> LinkHandle {
    // A count of the links ever named, which no table lives long enough to carry past the bits
    // above a place.
    *next = count.wrapping_add(1);
    place.name(count)
}

/// What a wait on a link is for ([`HeldTable::wait_link`]): input to read, room to write, or
/// both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkInterest {
    /// Bytes or a datagram to read, a link waiting on a listener, or the link's end.
    pub input: bool,
    /// Room to write, or the link's end.
    pub room: bool,
}

/// A session's lend of storage for the rows of its links (`AppLinkTable::lend_rows`): what its
/// links take those rows by ([`HeldTable::reserve_lent`]), and what it gives them back by
/// (`AppLinkTable::withdraw`). It is the tag of its run's places, which no other linked run has,
/// so the run is named by the one byte its head keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lender(NonZeroU8);

/// What a session's storage for the rows of its links stands by, which the table keeps with the
/// rows from the lend until the last of their links is done, the session gone or not, and gives
/// back with no lock of its own held: a count of the memory the storage lies in.
pub trait KeepsStorage: Sized {
    /// The keep, handed over as one word: `None` for one that keeps nothing.
    fn into_word(self) -> Option<NonNull<()>>;

    /// Give back the keep `word` is, on any thread.
    ///
    /// # Safety
    /// `word` is what [`Self::into_word`] made of a keep of this type, given back once.
    unsafe fn let_go(word: NonNull<()>);
}

/// Storage its lender keeps itself: the table keeps nothing of it.
impl KeepsStorage for () {
    fn into_word(self) -> Option<NonNull<()>> {
        None
    }

    unsafe fn let_go(_: NonNull<()>) {}
}

/// A count of the memory a session's rows lie in, kept by the program's table with the rows until
/// the last of their links is done: given back on whatever thread retires them, as a count may be.
impl KeepsStorage for KeptHold {
    fn into_word(self) -> Option<NonNull<()>> {
        Some(self.into_raw().cast())
    }

    unsafe fn let_go(word: NonNull<()>) {
        // SAFETY: the word is a count `into_word` handed over, given back once, by the caller.
        drop(unsafe { KeptHold::of(word.cast()) });
    }
}

/// A memory that gives a link the block of its queue as the link takes its row
/// ([`HeldTable::reserve_lent`]) and takes it back when the row is free again: what a host's fresh
/// pages are, so a session reserves at its open the queue of its first link and none of a further
/// link it has not opened or been given ([`FurtherQueues::Taken`]).
pub trait LinkQueueMemory: Sync {
    /// A block of `bytes`, zero in every byte, or `None` when there is none to give. Never
    /// asked for no bytes.
    fn reserve(&self, bytes: usize) -> Option<NonNull<u8>>;

    /// Give back the block `base` of `bytes`.
    ///
    /// # Safety
    /// `base` is what [`Self::reserve`] gave for `bytes`, given back once, and nothing reaches
    /// it after.
    unsafe fn release(&self, base: NonNull<u8>, bytes: usize);
}

/// A [`LinkQueueMemory`] of any type, as a value: the memory's place, which its lender keeps for
/// good, and the one function that gives a block of it or takes one back. What a
/// `&'static dyn LinkQueueMemory` is, but for the table of the type's calls, which a library loaded
/// at any address holds for the loader to write.
#[derive(Clone, Copy)]
pub struct AnyQueueMemory {
    /// The memory ([`Self::of`]).
    at: NonNull<()>,
    /// [`Self::turn`] of the memory's type.
    turn: QueueTurn,
}

/// [`AnyQueueMemory::turn`]: the memory, a block that goes back to it or none, and the bytes.
type QueueTurn = unsafe fn(NonNull<()>, Option<NonNull<u8>>, usize) -> Option<NonNull<u8>>;

// SAFETY: the value is a shared reference to the memory (`Self::of`), which is `Sync`, and the
// address of a function.
unsafe impl Send for AnyQueueMemory {}
// SAFETY: as for `Send`.
unsafe impl Sync for AnyQueueMemory {}

impl AnyQueueMemory {
    /// `memory`, of a type its reader does not name.
    pub const fn of<M: LinkQueueMemory>(memory: &'static M) -> Self {
        Self {
            at: NonNull::from_ref(memory).cast(),
            turn: Self::turn::<M>,
        }
    }

    /// A block of `bytes` of the memory at `at`, or `back` given back to it.
    ///
    /// # Safety
    /// `at` is an `M` that is never moved nor dropped, and a `back` keeps the contract of
    /// [`LinkQueueMemory::release`].
    unsafe fn turn<M: LinkQueueMemory>(
        at: NonNull<()>,
        back: Option<NonNull<u8>>,
        bytes: usize,
    ) -> Option<NonNull<u8>> {
        // SAFETY: the caller's.
        let memory = unsafe { at.cast::<M>().as_ref() };
        match back {
            None => memory.reserve(bytes),
            Some(base) => {
                // SAFETY: the caller's.
                unsafe { memory.release(base, bytes) };
                None
            }
        }
    }

    /// See [`LinkQueueMemory::reserve`].
    pub fn reserve(self, bytes: usize) -> Option<NonNull<u8>> {
        // SAFETY: `turn` is that of the type of the memory `at` refers to for good (`Self::of`),
        // and nothing is given back.
        unsafe { (self.turn)(self.at, None, bytes) }
    }

    /// See [`LinkQueueMemory::release`].
    ///
    /// # Safety
    /// As that call's.
    pub unsafe fn release(self, base: NonNull<u8>, bytes: usize) {
        // SAFETY: as `Self::reserve`, and the block's contract is the caller's.
        let _ = unsafe { (self.turn)(self.at, Some(base), bytes) };
    }
}

/// Where the queues lie of the links past the first of a table whose queues are apart from its
/// rows ([`LentQueues::parted`]).
#[derive(Clone, Copy)]
pub enum FurtherQueues {
    /// One after another from here, in the storage the session lends.
    Here(NonNull<u8>),
    /// Each a block of this memory, which its link takes with its row.
    Taken(AnyQueueMemory),
}

/// The rows a session lends its links, as [`LentQueues`] is laid out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueRows {
    /// The rows that hold the queue of one link each.
    pub rows: usize,
    /// The rows that hold none, for the session's listeners, which carry no bytes.
    pub bare: usize,
    /// The bound each queue holds.
    pub queue: Quota,
}

impl QueueRows {
    /// `rows` rows of queues held to `queue` and `bare` rows of none.
    pub const fn of(rows: usize, bare: usize, queue: Quota) -> Self {
        Self { rows, bare, queue }
    }
}

/// Storage a session lends its transport's table for the rows of its links ([`QueueRows`]), each
/// queue as long as [`Self::row_bytes`]. A link the session opens or listens on takes
/// nothing of the heap. The queues lie past the rows ([`Self::over`]), or apart from them, where
/// a session writes the rows on other pages than the queues ([`Self::parted`]). Laid out with the
/// session's other tables, where a page of it no link writes stays unwritten: the lend writes the
/// head of the rows alone.
pub struct LentQueues {
    base: NonNull<u8>,
    links: QueueRows,
    /// Where the queues lie, for a storage that has them apart from its rows.
    parted: Option<rows::Parted>,
}

// SAFETY: the storage is handed to one table whole, which reaches it under its lock alone
// (`Self::over`); the descriptor itself writes nothing.
unsafe impl Send for LentQueues {}

// The storage starts on an arena's alignment, past which the rows are laid on their own.
const _: () = assert!(
    core::mem::align_of::<Row>() <= crate::bounded::ARENA_ALIGN
        && core::mem::align_of::<rows::Run>() <= crate::bounded::ARENA_ALIGN
);

impl LentQueues {
    /// The bytes of one row's queue for a link of any kind held to `queue`: what the program
    /// hands in and the session has not read, with room beside it for one datagram's head and
    /// widest locator. `0` for a queue of no bound, whose links grow their storage as they need it.
    pub const fn row_bytes(queue: Quota) -> usize {
        rx_capacity(AppLinkKind::DatagramAccepted, queue)
    }

    /// The bytes of storage that lends the rows `links` counts, the queues past the rows: the head that links them into a table, the rows, then the
    /// queues. `0` for no row and for a queue of no bound, which lend none; `None` past the
    /// address space, or for a queue longer than the head counts.
    pub const fn bytes(links: QueueRows) -> Option<usize> {
        let (Some(at), Some(queues)) = (
            Self::rows_bytes(rows::Run::ROWS_AT, links),
            links.rows.checked_mul(Self::row_bytes(links.queue)),
        ) else {
            return None;
        };
        if at == 0 {
            return Some(0);
        }
        at.checked_add(queues)
    }

    /// [`Self::bytes`] of a storage whose queues are apart from its rows ([`Self::parted`]), which
    /// holds the head and the rows alone.
    pub const fn parted_bytes(links: QueueRows) -> Option<usize> {
        Self::rows_bytes(rows::Run::PARTED_ROWS_AT, links)
    }

    /// The bytes of a head of `head` bytes and the rows after it, as [`Self::bytes`] counts them.
    const fn rows_bytes(head: usize, links: QueueRows) -> Option<usize> {
        let Some(slots) = links.rows.checked_add(links.bare) else {
            return None;
        };
        if slots == 0 || Self::row_bytes(links.queue) == 0 {
            return Some(0);
        }
        if Self::row_bytes(links.queue) > u32::MAX as usize {
            return None;
        }
        match slots.checked_mul(core::mem::size_of::<Row>()) {
            Some(rows) => rows.checked_add(head),
            None => None,
        }
    }

    /// The rows `links` counts, from `base`, the queues past the rows.
    ///
    /// # Safety
    /// `base` is aligned to [`crate::bounded::ARENA_ALIGN`] and reaches [`Self::bytes`] of
    /// `links`, valid for reads and writes, the queues among them
    /// written (an arena's zeroed span is), which nothing reaches but the one table they are lent
    /// to from then until they are withdrawn: for a session, as long as what it keeps the storage
    /// by is held ([`Self::kept_by`]).
    pub const unsafe fn over(base: NonNull<u8>, links: QueueRows) -> Self {
        Self {
            base,
            links,
            parted: None,
        }
    }

    /// [`Self::over`] with the queues apart from the rows: the first link's at `first`, the others'
    /// where `further` says.
    ///
    /// # Safety
    /// As [`Self::over`], `base` reaching [`Self::parted_bytes`] of the rows, `first`
    /// [`Self::row_bytes`], and a [`FurtherQueues::Here`] as many for each queue past the
    /// first.
    pub const unsafe fn parted(
        base: NonNull<u8>,
        links: QueueRows,
        first: NonNull<u8>,
        further: FurtherQueues,
    ) -> Self {
        Self {
            base,
            links,
            parted: Some(rows::Parted { first, further }),
        }
    }

    /// The storage with `hold`, what it stands by: the one form a session lends it in
    /// (`SessionTransport::lend_rows`), whose table then keeps the hold until the last link of the
    /// rows is done after the lease withdrew them.
    ///
    /// # Safety
    /// The storage stands, as [`Self::over`] asks, for as long as `hold` is not dropped.
    pub const unsafe fn kept_by<K>(self, hold: K) -> KeptQueues<K> {
        KeptQueues { queues: self, hold }
    }

    /// The rows the storage holds.
    pub const fn links(&self) -> QueueRows {
        self.links
    }

    /// Where the rows and their queues lie, as a run states them: no row for a queue of no bound.
    /// Rows past what a place's index holds are not laid.
    fn laid(&self) -> rows::RowsLaid {
        let queue = Self::row_bytes(self.links.queue);
        let slots = match queue {
            0 => 0,
            _ => self.links.rows.saturating_add(self.links.bare),
        };
        rows::RowsLaid {
            len: u16::try_from(slots).unwrap_or(u16::MAX),
            bare: u16::try_from(self.links.bare).unwrap_or(u16::MAX),
            queue: queue as u32,
        }
    }
}

/// A session's storage for the rows of its links and what it stands by
/// ([`LentQueues::kept_by`]): the storage is there for as long as `hold` is, and the two are lent
/// together, so no table reaches rows whose memory went back.
pub struct KeptQueues<K> {
    pub(crate) queues: LentQueues,
    pub(crate) hold: K,
}

/// Storage a test lends a table as an arena's span is lent: aligned as one, zero, given back
/// when it drops, which the test keeps after every table it is lent to.
#[cfg(test)]
pub(crate) struct TestSpan {
    base: NonNull<u8>,
    layout: core::alloc::Layout,
    /// Where the queues start, and how many bytes they are.
    queues: (usize, usize),
}

#[cfg(test)]
impl TestSpan {
    /// A span of `rows` rows of queues held to `queue` and `bare` rows of none, and its lend.
    pub(crate) fn lend(rows: usize, bare: usize, queue: Quota) -> (Self, LentQueues) {
        let links = QueueRows::of(rows, bare, queue);
        let bytes = LentQueues::bytes(links).expect("within the address space");
        let queues = rows * LentQueues::row_bytes(queue);
        let layout =
            core::alloc::Layout::from_size_align(bytes.max(1), crate::bounded::ARENA_ALIGN)
                .expect("a layout");
        // SAFETY: the layout is of at least one byte.
        let base = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) }).expect("memory");
        let queues = (bytes - queues, queues);
        // SAFETY: the span is aligned to an arena's, of the bytes the lend reaches, zero, and
        // reached through the table it is lent to while the span lives.
        let lent = unsafe { LentQueues::over(base, links) };
        (
            Self {
                base,
                layout,
                queues,
            },
            lent,
        )
    }

    /// A span of `rows` rows of queues held to `queue` and `bare` rows of none, the first link's
    /// queue ahead of the rows' head and the further ones past the rows, or `memory`'s where it is
    /// one, and its lend.
    pub(crate) fn lend_parted(
        rows: usize,
        bare: usize,
        queue: Quota,
        memory: Option<AnyQueueMemory>,
    ) -> (Self, LentQueues) {
        let links = QueueRows::of(rows, bare, queue);
        let align = crate::bounded::ARENA_ALIGN;
        let len = LentQueues::row_bytes(queue);
        let head = len.next_multiple_of(align);
        let past = head + LentQueues::parted_bytes(links).expect("within the address space");
        let layout =
            core::alloc::Layout::from_size_align(past + (rows - 1) * len, align).expect("a layout");
        // SAFETY: the layout is of at least one byte.
        let base = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) }).expect("memory");
        let span = Self {
            base,
            layout,
            queues: (past, (rows - 1) * len),
        };
        // SAFETY: as `Self::lend`, the span holding the queues ahead of the rows' head and past
        // the rows.
        let lent = unsafe {
            let further = match memory {
                Some(memory) => FurtherQueues::Taken(memory),
                None => FurtherQueues::Here(base.add(past)),
            };
            LentQueues::parted(base.add(head), links, base, further)
        };
        (span, lent)
    }

    /// The first `len` bytes of the span, where a parted lend's first queue lies.
    pub(crate) fn front(&self, len: usize) -> &[u8] {
        assert!(len <= self.layout.size());
        // SAFETY: the bytes lie inside the span, zeroed when it was made and written as bytes.
        unsafe { core::slice::from_raw_parts(self.base.as_ptr(), len) }
    }

    /// The queues' bytes, written only as bytes.
    pub(crate) fn queues(&self) -> &[u8] {
        let (at, len) = self.queues;
        // SAFETY: the queues lie inside the span, zeroed when it was made and written as bytes.
        unsafe { core::slice::from_raw_parts(self.base.as_ptr().add(at), len) }
    }

    /// Write `byte` over the whole span, which no table reaches once its lender withdrew it.
    pub(crate) fn fill(&mut self, byte: u8) {
        // SAFETY: the span is `layout.size()` bytes from `base`, this span's alone.
        unsafe { self.base.as_ptr().write_bytes(byte, self.layout.size()) };
    }

    /// Whether every byte of the span is `byte`: read after [`Self::fill`], which wrote each.
    pub(crate) fn all(&self, byte: u8) -> bool {
        // SAFETY: as `Self::fill` wrote it, every byte of the span is written.
        let span = unsafe { core::slice::from_raw_parts(self.base.as_ptr(), self.layout.size()) };
        span.iter().all(|held| *held == byte)
    }
}

#[cfg(test)]
impl Drop for TestSpan {
    fn drop(&mut self) {
        // SAFETY: `base` was allocated with `layout` and is given back once.
        unsafe { alloc::alloc::dealloc(self.base.as_ptr(), self.layout) };
    }
}

/// A row of the table: a link and its storage. A row whose link has gone keeps the storage and
/// is free (handle 0) for the next link that fits it. Whose storage it is, a session's that lent
/// it or the heap's, is where it lies ([`Rows::free_row`]).
struct Row {
    handle: LinkHandle,
    link: Link,
}

impl Row {
    /// A free row whose link is a new one over the storage `rx`, written at `at` as
    /// [`Link::write_over`] writes the link.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Row` and holds no live value.
    unsafe fn write_over(at: *mut Self, rx: RxRing) {
        write_fields!(
            at,
            Row { handle: 0 } in_place {
                // SAFETY: the row's link field, as valid for writes as the row and as unwritten.
                link => |link| unsafe { Link::write_over(link, rx) },
            }
        );
    }
}

/// The links of one transport. The transport may carry the links of several sessions, so each
/// link keeps the queue bound of the session that opened it ([`HeldTable::reserve`]). A row and its
/// storage outlive the link in it: a link that comes later takes a free row that holds what it
/// needs, and only a link that finds none allocates.
pub struct AppLinkTable {
    rows: Rows,
    next: LinkHandle,
    /// The order the next link a listener accepts is given, and the count each loan of a place is
    /// named from (`HeldTable::next_loan`): one count, as a program's storage for a transport holds the
    /// table and no more.
    serial: u64,
    /// What the program hands with every group datagram ([`Self::state_datagram_facts`]).
    facts: DatagramFacts,
    /// Group datagrams handed with a destination no open group link keeps, since this was last
    /// taken.
    for_no_link: u32,
    /// What the rows hold due.
    owed: Owed,
    /// The links a listener accepted and its session has not taken ([`HeldTable::next_accepted`]).
    accepted_waiting: u32,
}

/// The table in a hold of its lock, with the word its links are marked in: what the program's
/// calls and the session's are made on ([`AppLinkTable`] reads the rest). The word is lent by
/// whoever holds the table, which is where it lies (`AppTransport::with`), so the table keeps no
/// address of it.
pub struct HeldTable<'h> {
    table: &'h mut AppLinkTable,
    word: &'h ReadyWord,
}

impl core::ops::Deref for HeldTable<'_> {
    type Target = AppLinkTable;

    #[inline]
    fn deref(&self) -> &AppLinkTable {
        self.table
    }
}

impl core::ops::DerefMut for HeldTable<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut AppLinkTable {
        self.table
    }
}

impl Default for AppLinkTable {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLinkTable {
    /// A table with no link.
    pub const fn new() -> Self {
        Self {
            rows: Rows::new(),
            next: 1,
            serial: 0,
            facts: DatagramFacts(0),
            for_no_link: 0,
            owed: Owed::NONE,
            accepted_waiting: 0,
        }
    }

    /// The program hands `facts` with every group datagram of this transport: from here a group
    /// datagram handed without one of them is refused ([`InboundRefusal::FactMissing`]), and one
    /// handed with its destination goes to the group links that keep it
    /// ([`HeldTable::received_meta`]).
    pub fn state_datagram_facts(&mut self, facts: DatagramFacts) {
        self.facts = facts;
    }

    /// What the program hands with every group datagram of this transport.
    pub fn datagram_facts(&self) -> DatagramFacts {
        self.facts
    }

    /// The group datagrams handed with a destination that no open group link kept, dropped since
    /// the last take, counted anew from here.
    pub fn take_datagrams_for_no_link(&mut self) -> u32 {
        core::mem::take(&mut self.for_no_link)
    }

    /// Whether the session of `handle` is driven by the program, on the one thread that may call
    /// the program for the link.
    pub fn is_driven(&self, handle: LinkHandle) -> bool {
        self.link(handle).is_some_and(|link| link.driven)
    }

    /// Whether what the thread whose word is `thread` sends on `handle` waits for a step of the
    /// program's, which drives the link's session on another; `None` of a link any thread calls the
    /// program for.
    pub fn left_to_step(&self, handle: LinkHandle, thread: usize) -> Option<bool> {
        let link = self.link(handle).filter(|link| link.driven)?;
        Some(!link.may_be_called_on(thread))
    }

    /// The sessions the thread whose word is `thread` drove are over with that thread gone: any
    /// thread may make what the program is still owed for the links they let go of.
    pub(crate) fn end_drive(&mut self, thread: usize) {
        for row in self.rows.iter_mut() {
            let link = &mut row.link;
            if link.released && link.caller == thread {
                link.driven = false;
            }
        }
    }

    /// Whether a call into the program is due (a close or a drained), which a thread that may not
    /// make it left for the drive thread of its link's session.
    pub fn owes_calls(&self) -> bool {
        self.owed.closes != 0 || self.owed.drains != 0
    }

    /// Take `queues`, a session's storage, as the rows of its links: one for each link it opens,
    /// the program accepts for it or the group it joins ([`HeldTable::reserve_lent`]), each holding
    /// what a link of any kind held to the session's bound takes. A link the session opens takes one
    /// of these rows and nothing of the heap, and none past them. The lender the session opens its
    /// links by, and withdraws the rows by once its links are let go ([`Self::withdraw`]). A
    /// session lends them by `SessionTransport::lend_rows` alone, whose lease withdraws them.
    pub(crate) fn lend_rows(
        &mut self,
        queues: LentQueues,
        keep: impl FnOnce() -> Option<RunKeep>,
    ) -> Option<Lender> {
        // SAFETY: as `LentQueues::over` and `LentQueues::parted` state, the storage is aligned to
        // an arena's span and reaches the head, the rows and the queues where they are laid; what
        // `keep` hands over keeps it.
        unsafe {
            self.rows
                .lend(queues.base, queues.laid(), queues.parted, keep)
        }
    }

    /// `lender` lets go of the rows it lent ([`Self::lend_rows`]): no link it opens takes one
    /// again, and the run retires once no link holds a row of it, at once where none does. A link
    /// still in one, which the program has not closed yet, keeps its row and its storage until it
    /// is done ([`HeldTable::free_if_done`]). What the run kept is given back by the next
    /// [`Self::take_retired`].
    pub(crate) fn withdraw(&mut self, lender: Lender) {
        self.rows.withdraw(lender);
        self.retire_if_done(lender);
    }

    /// [`Self::retire_if_done`] for a run whose rows hold no waker owed to the host: one that does
    /// retires with the take of the last of them ([`Self::next_due_of`]), as a run's rows are
    /// dropped where they lie, their wakers let go of there.
    fn retire_if_owed_none(&mut self, lender: Lender) -> bool {
        !(WAKES_IN_PLACE && self.rows.run_holds_owed_waker(lender)) && self.retire_if_done(lender)
    }

    /// Retire `lender`'s run where it is withdrawn and no link holds a row of it: what its rows
    /// held due goes with them (the wakes a link left in a free row). Whether it retired.
    fn retire_if_done(&mut self, lender: Lender) -> bool {
        let owed = &mut self.owed;
        self.rows
            .retire_if_done(lender, |row| owed.take_away(row.link.owed()))
    }

    /// The runs retired since the last take, whose keeps go back as what this answers drops,
    /// which its caller lets happen after the table's lock.
    pub(crate) fn take_retired(&mut self) -> Retired {
        self.rows.take_retired()
    }

    /// The table for one hold of it, its links marked in `word`: the one word every hold of this
    /// table lends (`AppTransport::with`).
    #[inline]
    pub(crate) fn held<'h>(&'h mut self, word: &'h ReadyWord) -> HeldTable<'h> {
        HeldTable { table: self, word }
    }

    /// The rows the table holds in storage sessions lent it (`Self::lend_rows`), free and held
    /// alike: none once every lender has withdrawn its own.
    pub fn lent_rows(&self) -> usize {
        self.rows.lent_len()
    }

    /// The rows of the heap the table has room for before it must grow, free and held alike.
    pub fn room(&self) -> usize {
        self.rows.heap_room()
    }

    /// Take now the room for every row a session's `links` links and `ports` ports (each
    /// endpoint it listens on, each group it joins) take, told at its open before its links' rows
    /// are provisioned (`Self::provision`), so no link or port it opens later grows the table
    /// and moves every row of it. Free rows count toward the room, so a session opened again over
    /// the transport takes no more.
    pub fn count_rows(&mut self, links: usize, ports: usize) {
        // A free row a session lent is that session's alone ([`HeldTable::reserve_lent`]).
        let free = self.rows.heap_free();
        self.rows
            .reserve_heap(links.saturating_add(ports).saturating_sub(free));
    }

    fn link(&self, handle: LinkHandle) -> Option<&Link> {
        self.rows.find(handle).map(|row| &row.link)
    }

    fn link_mut(&mut self, handle: LinkHandle) -> Option<&mut Link> {
        self.rows.find_mut(handle).map(|row| &mut row.link)
    }

    /// The next thing due for a host that drives no session on a thread of the program's, taken from
    /// the table: a close, then a drained, then a wake, until there is none. The host does each with
    /// no lock held.
    pub fn next_due(&mut self) -> Option<Due> {
        self.next_due_of(Some(0), true)
    }

    /// [`Self::next_due`] for the thread whose word is `caller`, which is handed the closes and
    /// the drained of the links it may call the program for, and `None` for a host that calls it
    /// for none: those left stay due, in their order, for one that may. One that may let go of no
    /// waker (`wakes`) leaves every wake due too ([`Dues`], `WAKES_IN_PLACE`).
    pub(crate) fn next_due_of(&mut self, caller: Option<usize>, wakes: bool) -> Option<Due> {
        let may_call =
            |link: &Link| link.calls_out == 0 && caller.is_some_and(|by| link.may_be_called_on(by));
        // A link with a call out keeps its close or drained due until that call's end is heard,
        // which hands it to the host then.
        if caller.is_some() && self.owed.closes != 0 {
            if let Some(row) = self
                .rows
                .iter_mut()
                .find(|row| row.link.close_due && may_call(&row.link))
            {
                row.link.close_due = false;
                row.link.calls_out = CALL_OF_ITS_SESSION;
                self.owed.closes = self.owed.closes.saturating_sub(1);
                return Some(Due::Close(row.handle));
            }
        }
        if caller.is_some() && self.owed.drains != 0 {
            if let Some(row) = self
                .rows
                .iter_mut()
                .find(|row| row.link.drained_due && may_call(&row.link))
            {
                row.link.drained_due = false;
                row.link.calls_out = CALL_OF_ITS_SESSION;
                self.owed.drains = self.owed.drains.saturating_sub(1);
                return Some(Due::Drained(row.handle));
            }
        }
        if !wakes || self.owed.wakes == 0 {
            return None;
        }
        let (waker, lender) = self.rows.iter_mut().find_map(|row| {
            let waker = row.link.wake_due.pop()?;
            Some((waker, row.link.rows_of))
        })?;
        self.owed.wakes = self.owed.wakes.saturating_sub(1);
        if WAKES_IN_PLACE {
            if let Some(lender) = lender {
                let _ = self.retire_if_owed_none(lender);
            }
        }
        Some(Due::Wake(waker))
    }

    /// Whether anything may be due for a host that calls the program for some link (`calls`) or for
    /// none, and may let go of a waker (`wakes`) or may not: with `wakes` a wake, or with `calls` a
    /// close or a drained, which [`Self::next_due_of`] hands out to the thread that may make it.
    pub(crate) fn has_due_of(&self, calls: bool, wakes: bool) -> bool {
        (wakes && self.owed.wakes != 0) || (calls && self.owes_calls())
    }

    /// Whether the table holds what a program's own thread may not let go of in a build of one
    /// thread: a wake due, or a run retired whose keep is still to be given back.
    pub(crate) fn owes_letting_go(&self) -> bool {
        self.owed.wakes != 0 || self.rows.has_retired()
    }

    /// Whether anything is due of the links read down: the host then tells the program of them
    /// ([`Due::Drained`]).
    pub fn take_drained(&mut self) -> Effects {
        Effects {
            due: self.owed.drains != 0,
        }
    }

    /// How many links the table holds.
    pub fn len(&self) -> usize {
        self.rows.iter().filter(|row| row.handle != 0).count()
    }

    /// Whether the table holds no link.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The state of a link, `None` for a handle the table does not hold.
    pub fn state(&self, handle: LinkHandle) -> Option<AppLinkState> {
        self.link(handle).map(Link::state)
    }

    /// The kind of a link, `None` for a handle the table does not hold.
    pub fn kind(&self, handle: LinkHandle) -> Option<AppLinkKind> {
        self.link(handle).map(|link| link.kind)
    }

    /// The locator the program named for the remote end of an accepted link.
    pub fn remote(&self, handle: LinkHandle) -> Option<&str> {
        let link = self.link(handle)?;
        link.remote_named.then_some(link.remote.as_str())
    }

    /// How many bytes are queued on a link and not yet read.
    pub fn queued_bytes(&self, handle: LinkHandle) -> usize {
        self.link(handle).map_or(0, Link::queued)
    }

    /// Why `handle`'s link ended, as its session tells it: the cause the program stated
    /// ([`HeldTable::state_cause`]) when it stated one, of no kind included, else the one the event
    /// that ended the link decided. `None` while the link carries and nothing was stated, for a
    /// link the session closed itself, and for a handle the table does not hold. Every reach that
    /// meets the end (a read, a send, a wait) reads this one answer.
    pub fn end_cause(&self, handle: LinkHandle) -> Option<crate::link::LostCause> {
        let link = self.link(handle)?;
        link.cause
            .map(crate::link::LostCause::Stated)
            .or(link.ended)
    }

    /// Whether the table owes nothing to a reader: no link holds bytes or a datagram its session
    /// has not read, and no link a listener accepted waits for its session to take it. With the
    /// sessions' own input held, what a simulated world whose program is the table reads as its
    /// rest, rather than a count of steps that carried nothing.
    pub fn rests(&self) -> bool {
        self.rows
            .iter()
            .filter(|row| row.handle != 0)
            .all(|row| row.link.holds_nothing() && row.link.accepted_by == 0)
    }
}

impl HeldTable<'_> {
    /// No call into the program is counted while this hold of the table stands ([`CallsStill`]).
    #[inline(always)]
    pub fn calls_still(&mut self) -> CallsStill<'_> {
        CallsStill(PhantomData)
    }

    /// The link of `handle` and what a call on it may leave due ([`Dues`]), for a call that may
    /// make or clear a due or wake a side of it.
    fn link_owed(&mut self, handle: LinkHandle) -> Option<(&mut Link, Dues<'_>)> {
        let owed = &mut self.table.owed;
        self.table
            .rows
            .find_marked(self.word, handle)
            .map(|(row, mark)| (&mut row.link, Dues { owed, mark }))
    }

    /// A new link of `kind`, Opening, before the program is asked to open it, which queues at most
    /// `queue` bytes in each direction: the `APP_LINK_QUEUE_BYTES` of the session that opens it.
    /// Its row's storage holds the bound, and a call of the program's that hands in more than the
    /// bound at once is refused ([`InboundRefusal::TooLarge`]); a quota of 0 holds one byte at a
    /// time. The links accepted on a listener keep the listener's bound.
    ///
    /// The row is a free one of the heap that holds what the link takes, the smallest, else a new
    /// one: the link of a session that lent the table no rows. A row a session lent is taken by
    /// that session's links alone ([`Self::reserve_lent`]).
    pub fn reserve(&mut self, kind: AppLinkKind, queue: Quota) -> LinkHandle {
        // Refused by a heap with no room for a new row alone, with the handle of no link.
        self.take_row(kind, queue, None).unwrap_or_default()
    }

    /// The row of a new link of `kind` held to `queue`: one of `lender`'s for the link of a
    /// session that lent the table rows ([`Self::reserve_lent`]), `None` when each holds a link,
    /// else the heap's ([`Self::reserve`]), `None` when it has no room for a new one.
    #[inline(never)]
    fn take_row(
        &mut self,
        kind: AppLinkKind,
        queue: Quota,
        lender: Option<Lender>,
    ) -> Option<LinkHandle> {
        let table = &mut *self.table;
        // Read before the row is: the walk of every row's link is the rows' own borrow.
        let count = table.rows.count_from(table.next);
        let free = table.rows.free_row(lender, rx_capacity(kind, queue));
        let (place, row) = match free {
            Some(free) => free,
            None if lender.is_some() => return None,
            None => {
                let rx = RxRing::with_capacity(rx_capacity(kind, queue))?;
                table.rows.push_with(|row| {
                    // SAFETY: `Rows::push_with` hands the new row's place once, unwritten.
                    unsafe { Row::write_over(row, rx) }
                })?
            }
        };
        let handle = next_handle(&mut table.next, count, place);
        row.handle = handle;
        row.link.reset(kind, queue);
        row.link.rows_of = lender;
        Mark::of(self.word, handle).anew();
        Some(handle)
    }

    /// A row for the link a host asks the program to open now for `locator`
    /// ([`Self::reserve_open`], [`Self::reserve_open_lent`] for a session's of `lender`), where
    /// the datagrams of a group are sent kept with it before the program is asked, which may hand
    /// it one from its own thread before its open returns. Refused, no row is taken: as exhausted
    /// where each of the lender's holds a link, and as out of memory where the heap has no room.
    pub(crate) fn open_row(
        &mut self,
        kind: AppLinkKind,
        queue: Quota,
        lender: Option<Lender>,
        locator: &str,
        calls_at: CallsAt,
        caller: usize,
    ) -> Result<LinkHandle, LinkOpenError> {
        let handle = self
            .take_row(kind, queue, lender)
            .ok_or(match lender.is_some() {
                true => LinkOpenError::Exhausted,
                false => LinkOpenError::NoMemory,
            })?;
        // A group whose destinations are not kept hears of no datagram, so its link is none.
        if self.aim_group(handle, locator).is_err() {
            self.table.rows.free(handle);
            return Err(LinkOpenError::NoMemory);
        }
        if let Some(link) = self.link_mut(handle) {
            link.calls_at = calls_at;
            link.called_on(caller);
        }
        self.mark_open_asked(handle);
        Ok(handle)
    }

    /// The program drives the session of `handle`, just taken, on the thread whose word is `thread`:
    /// that one alone calls the program for the link, and for those accepted on it.
    pub(crate) fn drive_on(&mut self, handle: LinkHandle, thread: usize) {
        if let Some(link) = self.link_mut(handle) {
            link.caller = thread;
            link.driven = true;
        }
    }

    /// [`Self::reserve`] for a link of the session that lent the table rows as `lender`
    /// (`AppLinkTable::lend_rows`): the link takes a free row of those and nothing of the heap, and
    /// `None`, with nothing taken, when every one of them holds a link. A listener carries no
    /// bytes and takes a row with no storage of its own, as [`Self::reserve`] does; the links the
    /// program accepts on it take the lender's rows.
    pub fn reserve_lent(
        &mut self,
        kind: AppLinkKind,
        queue: Quota,
        lender: Lender,
    ) -> Option<LinkHandle> {
        self.take_row(kind, queue, Some(lender))
    }

    /// [`Self::reserve`] for a link the host asks the program to open now: the open is a call of
    /// the program's out on the link until [`Self::opened`] hears what it answered, so nothing
    /// else is called on the link meanwhile and its row is not freed under the call.
    pub fn reserve_open(&mut self, kind: AppLinkKind, queue: Quota) -> LinkHandle {
        let handle = self.reserve(kind, queue);
        self.mark_open_asked(handle);
        handle
    }

    /// [`Self::reserve_open`] of a link of the session that lent the table rows as `lender`
    /// ([`Self::reserve_lent`]): `None`, with nothing taken and nothing to ask the program, when
    /// every one of its rows holds a link.
    pub fn reserve_open_lent(
        &mut self,
        kind: AppLinkKind,
        queue: Quota,
        lender: Lender,
    ) -> Option<LinkHandle> {
        let handle = self.reserve_lent(kind, queue, lender)?;
        self.mark_open_asked(handle);
        Some(handle)
    }

    /// The program is about to be asked to open `handle`: a call of its out on the link.
    fn mark_open_asked(&mut self, handle: LinkHandle) {
        if let Some(link) = self.link_mut(handle) {
            link.calls_out = CALL_OF_ITS_SESSION;
            link.count_call();
        }
    }

    /// Keep, for group link `handle`, where its datagrams are sent, read from its `locator`: the
    /// canonical text of its group and of each `join=` group on its port (an IPv6 address in the
    /// RFC 5952 form, in brackets), and the interface it names. A locator that is no UDP group
    /// keeps none, and no destination reaches its link; any other kind of link keeps none. Refused
    /// where the heap has no room for the texts, some of which may then be kept.
    pub fn aim_group(&mut self, handle: LinkHandle, locator: &str) -> Result<(), HeapRefused> {
        let Some(link) = self.link_mut(handle) else {
            return Ok(());
        };
        link.aimed_at.clear();
        link.iface.clear();
        if link.kind == AppLinkKind::Group {
            link.aim(locator).map_err(|CapacityFull(())| HeapRefused)?;
        }
        Ok(())
    }

    /// What the program's `open` of `handle` answered.
    pub fn opened(&mut self, handle: LinkHandle, answer: ProgramOpen) -> Effects {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return Effects::default();
        };
        let mut effects = link.call_ended(&mut dues);
        link.count_call_ended();
        // A report the program made from its own thread before its open returned stands.
        if link.state() == AppLinkState::Opening {
            effects.absorb(match answer {
                ProgramOpen::Up => link.drive(&mut dues, AppLinkEvent::LinkConnected),
                ProgramOpen::Pending => Effects::default(),
                ProgramOpen::Refused => link.drive(&mut dues, AppLinkEvent::LinkClosed),
            });
        }
        effects.absorb(self.free_if_done(handle));
        effects
    }

    /// Where a link the session waits to open stands; `waker` is kept while it is Opening. A link
    /// that came up answers `Open` whatever happened to it since, so the answer does not depend
    /// on when the session looks: its end is the link's, which its reads meet.
    pub fn poll_open(&mut self, handle: LinkHandle, waker: Option<&Waker>) -> OpenProgress {
        let Some((link, dues)) = self.link_owed(handle) else {
            return OpenProgress::Closed;
        };
        match link.state() {
            AppLinkState::Opening => {
                dues.mark.lower();
                link.keep(Side::Opener, waker);
                OpenProgress::Opening
            }
            AppLinkState::Open
            | AppLinkState::Blocked
            | AppLinkState::Closing
            | AppLinkState::Closed => OpenProgress::Open,
            AppLinkState::Withdrawing | AppLinkState::Refused => OpenProgress::Closed,
        }
    }

    /// The program says why `handle` failed: `cause`, which the session tells of the link's end
    /// when the link ends. A second statement replaces the first; one made before the link closes
    /// is kept past its close. Refused for a handle the table does not hold
    /// (`InboundRefusal::NoSuchLink`) and for a link already closed (`InboundRefusal::Closed`),
    /// whose end the session may have read already.
    pub fn state_cause(
        &mut self,
        handle: LinkHandle,
        cause: crate::link::LinkCause,
    ) -> Result<(), InboundRefusal> {
        let link = self.link_mut(handle).ok_or(InboundRefusal::NoSuchLink)?;
        if has_ended(link.state()) {
            return Err(InboundRefusal::Closed);
        }
        link.cause = Some(cause);
        Ok(())
    }

    /// The program says `handle` failed for `cause`: the cause is stated and the link closed in
    /// one step, so no reach of the session finds the link ended without the cause. Refused, with
    /// nothing stated and the link as it was, as [`Self::state_cause`] refuses.
    pub fn fail(
        &mut self,
        handle: LinkHandle,
        cause: crate::link::LinkCause,
    ) -> Result<Effects, InboundRefusal> {
        self.state_cause(handle, cause)?;
        self.event(handle, ProgramEvent::Closed)
    }

    /// The program says `event` happened to `handle`.
    pub fn event(
        &mut self,
        handle: LinkHandle,
        event: ProgramEvent,
    ) -> Result<Effects, InboundRefusal> {
        let (link, mut dues) = self.link_owed(handle).ok_or(InboundRefusal::NoSuchLink)?;
        if has_ended(link.state()) {
            return Err(InboundRefusal::Closed);
        }
        Ok(match event {
            ProgramEvent::Connected => match link.state() {
                AppLinkState::Opening => link.drive(&mut dues, AppLinkEvent::LinkConnected),
                // Said again of a link that is up: nothing changes.
                _ => Effects::default(),
            },
            ProgramEvent::Closed => {
                let mut effects = link.drive(&mut dues, AppLinkEvent::LinkClosed);
                effects.absorb(self.close_accepted_of(handle));
                effects.absorb(self.free_if_done(handle));
                effects
            }
            ProgramEvent::Writable => {
                // A send out now hears a would-block as one to send again.
                link.writable_since_send = true;
                link.drive(&mut dues, AppLinkEvent::LinkWritable)
            }
        })
    }

    /// The program accepted a link on `listener`, whose remote end it names `remote`: a new
    /// link, Open, which the session takes with [`Self::next_accepted`]. A locator longer than
    /// [`SOURCE_MAX`] is refused ([`InboundRefusal::TooLarge`]).
    pub fn accepted(
        &mut self,
        listener: LinkHandle,
        remote: &str,
    ) -> Result<(LinkHandle, Effects), InboundRefusal> {
        let link = self.link(listener).ok_or(InboundRefusal::NoSuchLink)?;
        let Some(accepted_kind) = link.kind.accepted() else {
            return Err(InboundRefusal::WrongKind);
        };
        match link.state() {
            AppLinkState::Opening => return Err(InboundRefusal::NotOpen),
            AppLinkState::Closing
            | AppLinkState::Closed
            | AppLinkState::Withdrawing
            | AppLinkState::Refused => return Err(InboundRefusal::Closed),
            AppLinkState::Open | AppLinkState::Blocked => {}
        }
        if remote.len() > SOURCE_MAX {
            return Err(InboundRefusal::TooLarge);
        }
        let (queue, rows_of) = (link.queue, link.rows_of);
        let drive = link.driven.then_some(link.caller);
        let handle = self
            .take_row(accepted_kind, queue, rows_of)
            .ok_or(InboundRefusal::NoRoom)?;
        let order = self.serial;
        // A count of the links ever accepted, which no table lives long enough to wrap.
        self.serial = self.serial.wrapping_add(1);
        let (stream, mut dues) = self.link_owed(handle).ok_or(InboundRefusal::NoSuchLink)?;
        // A new row's link names none, and a longer one was refused above.
        let named = stream.remote.push_str(remote).is_ok();
        debug_assert!(named, "a locator past the row's room");
        stream.remote_named = true;
        stream.accepted_by = listener;
        stream.accepted_order = order;
        // Its session is the listener's, taken from it or not: a close it is owed first is made
        // where the listener's calls are.
        if let Some(thread) = drive {
            stream.caller = thread;
            stream.driven = true;
        }
        // Nobody waits on the new link yet, so its entry wakes nobody.
        let _ = stream.drive(&mut dues, AppLinkEvent::LinkAccepted);
        self.accepted_waiting = self.accepted_waiting.saturating_add(1);
        let (listener_link, mut dues) =
            self.link_owed(listener).ok_or(InboundRefusal::NoSuchLink)?;
        Ok((handle, listener_link.wake(&mut dues, Side::Reader)))
    }

    /// The program hands in `bytes` that arrived on `handle` (with the locator a datagram came
    /// from, if it names one). They are copied, so the program's buffer is its own again when
    /// this returns.
    pub fn received(
        &mut self,
        handle: LinkHandle,
        bytes: &[u8],
        source: Option<&str>,
    ) -> Result<Effects, InboundRefusal> {
        self.received_meta(
            handle,
            bytes,
            DatagramMeta {
                source,
                ..DatagramMeta::default()
            },
        )
    }

    /// [`Self::received`] with what the program hands with the datagram. On a group link a fact
    /// the transport states ([`AppLinkTable::state_datagram_facts`]) is required, and a datagram
    /// with a destination goes to every open group link that keeps it, on the interface it arrived on
    /// where both name one, whichever group link it was handed on: refused whole when one of
    /// them refuses it, dropped and counted when none keeps it
    /// ([`AppLinkTable::take_datagrams_for_no_link`]).
    /// On any other link the destination and interface are not read.
    pub fn received_meta(
        &mut self,
        handle: LinkHandle,
        bytes: &[u8],
        meta: DatagramMeta<'_>,
    ) -> Result<Effects, InboundRefusal> {
        let facts = self.facts;
        // The arms said cold (`cold_path`) lie behind the body, so that the lines a call passes hold
        // what it runs.
        let Some((link, mut dues)) = self.link_owed(handle) else {
            cold_path();
            return Err(InboundRefusal::NoSuchLink);
        };
        if link.kind.is_listener() {
            cold_path();
            return Err(InboundRefusal::WrongKind);
        }
        if link.kind == AppLinkKind::Group {
            cold_path();
            let missing = (facts.contains(DatagramFacts::DESTINATION)
                && meta.destination.is_none())
                || (facts.contains(DatagramFacts::INTERFACE) && meta.interface.is_none());
            if missing {
                return Err(InboundRefusal::FactMissing);
            }
            if let Some(destination) = meta.destination {
                return self.received_sent_to(destination, bytes, meta);
            }
        }
        match link.state() {
            AppLinkState::Opening => {
                cold_path();
                return Err(InboundRefusal::NotOpen);
            }
            AppLinkState::Closing
            | AppLinkState::Closed
            | AppLinkState::Withdrawing
            | AppLinkState::Refused => {
                cold_path();
                return Err(InboundRefusal::Closed);
            }
            AppLinkState::Open | AppLinkState::Blocked => {}
        }
        if link.kind == AppLinkKind::Group && meta.source.is_none() {
            cold_path();
            return Err(InboundRefusal::NoSource);
        }
        if link.kind.is_stream() {
            // An empty stream chunk carries nothing; an empty datagram is a datagram.
            if bytes.is_empty() {
                cold_path();
                return Ok(Effects::default());
            }
            // A stream's bytes carry no locator: a source the program names with them is dropped.
            return link.take_in(&mut dues, bytes);
        }
        let source = meta.source;
        if bytes.len() > DATAGRAM_MAX || source.is_some_and(|named| named.len() > SOURCE_MAX) {
            cold_path();
            return Err(InboundRefusal::TooLarge);
        }
        link.admit(bytes.len(), stored_len(bytes, source))?;
        Ok(link.push(&mut dues, bytes, source))
    }

    /// A group datagram sent to `destination`, queued on every link that keeps it once each of
    /// them has taken it ([`Link::is_sent_to`]).
    fn received_sent_to(
        &mut self,
        destination: &str,
        bytes: &[u8],
        meta: DatagramMeta<'_>,
    ) -> Result<Effects, InboundRefusal> {
        let source = meta.source.ok_or(InboundRefusal::NoSource)?;
        if bytes.len() > DATAGRAM_MAX || source.len() > SOURCE_MAX {
            return Err(InboundRefusal::TooLarge);
        }
        let stored = stored_len(bytes, Some(source));
        let mut kept = false;
        for row in self.rows.iter_mut() {
            if row.handle != 0 && row.link.is_sent_to(destination, meta.interface) {
                row.link.admit(bytes.len(), stored)?;
                kept = true;
            }
        }
        if !kept {
            self.for_no_link = self.for_no_link.saturating_add(1);
            return Ok(Effects::default());
        }
        let mut effects = Effects::default();
        let owed = &mut self.table.owed;
        for (row, mark) in self.table.rows.iter_marked_mut(self.word) {
            if row.handle != 0 && row.link.is_sent_to(destination, meta.interface) {
                let mut dues = Dues {
                    owed: &mut *owed,
                    mark,
                };
                effects.absorb(row.link.push(&mut dues, bytes, Some(source)));
            }
        }
        Ok(effects)
    }

    /// Copy what is queued on stream `handle` into `buf`, as much as fits.
    pub fn read_stream(
        &mut self,
        handle: LinkHandle,
        buf: &mut [u8],
        waker: Option<&Waker>,
    ) -> StreamRead {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return StreamRead::End;
        };
        let copied = link.rx.take_into(buf);
        link.queued = link.queued.saturating_sub(copied);
        if copied > 0 {
            link.note_read(&mut dues);
        }
        link.lower_if_read(link.holds_nothing(), dues.mark);
        if copied > 0 || buf.is_empty() {
            return StreamRead::Bytes(copied);
        }
        if link.is_gone() {
            return StreamRead::End;
        }
        link.keep(Side::Reader, waker);
        StreamRead::Empty
    }

    /// Whether the session may read the bytes of `handle` where they lie
    /// ([`Self::hold_stream`]): a stream's, but for one with no bound, whose queue moves as it
    /// grows and is read by [`Self::read_stream`].
    pub fn reads_in_place(&mut self, handle: LinkHandle) -> bool {
        self.link_mut(handle)
            .is_some_and(|link| link.reads_in_place())
    }

    /// The oldest unread bytes of stream `handle` that lie in one piece, for its session to read
    /// where they are until [`Self::let_go_stream`]: they are written over, and the row is let go
    /// of, only after it. Asked again before then, it answers the same bytes, and what landed
    /// behind them since. Of a link that is read where it lies alone ([`Self::reads_in_place`]).
    pub fn hold_stream(&mut self, handle: LinkHandle, waker: Option<&Waker>) -> StreamHold {
        let Some((link, dues)) = self.link_owed(handle) else {
            return StreamHold::End;
        };
        if let Some((at, len)) = link.hold() {
            return StreamHold::Bytes { at, len };
        }
        if link.is_gone() {
            return StreamHold::End;
        }
        dues.mark.lower();
        link.keep(Side::Reader, waker);
        StreamHold::Empty
    }

    /// The session reads no byte of `handle` it held ([`Self::hold_stream`]) any more, and read
    /// the oldest `read` of them. The room they lay in is free from here, which the program is
    /// told of where it found none; the row of a link that ended meanwhile goes. Beside what is due,
    /// whether the link holds more for the session to read now: its unread bytes, or its end.
    pub fn let_go_stream(&mut self, handle: LinkHandle, read: usize) -> (Effects, bool) {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return (Effects::default(), true);
        };
        link.let_go(read);
        link.queued = link.queued.saturating_sub(read);
        link.note_read(&mut dues);
        let more = link.lower_if_read(link.holds_nothing(), dues.mark);
        let mut effects = Effects {
            due: link.drained_due,
        };
        // Asked of the link found, so the row is looked for again only where it goes.
        if link.is_done() {
            effects.absorb(self.free_if_done(handle));
        }
        (effects, more)
    }

    /// Lend the program's stack the place the next bytes of stream `handle` are received into: a
    /// quarter of what the link may hold, or more.
    /// The loan lasts until [`Self::commit_place`], past the link's close and its session's, whose
    /// row and storage stay for it. Refused while a loan of the link is out
    /// ([`InboundRefusal::Lent`]), and where no free run is that long
    /// ([`InboundRefusal::Full`]), when the program is told once one is.
    #[cfg(feature = "app-link-lend")]
    pub fn lend_place(&mut self, handle: LinkHandle) -> Result<LentPlace, InboundRefusal> {
        let loan = self.next_loan();
        let link = self.link_mut(handle).ok_or(InboundRefusal::NoSuchLink)?;
        if !link.kind.is_stream() {
            return Err(InboundRefusal::WrongKind);
        }
        if let Some(refusal) = link.refuses_bytes() {
            return Err(refusal);
        }
        if link.rx.is_lent() {
            return Err(InboundRefusal::Lent);
        }
        link.lend_next(loan).ok_or(InboundRefusal::Full)
    }

    /// The stack wrote `taken` bytes from the start of the place lent of `handle` as `loan`, and
    /// writes there no more: the loan ends, whatever the answer. `None`, with nothing changed, for a
    /// loan that is not out. The next place, or none where [`Self::lend_place`] finds none, when the
    /// program is told once it would; `taken` 0 gives the place back and lends none, on a link that ended as on
    /// one that is up. Refused, with nothing taken, for another link's loan
    /// ([`InboundRefusal::Lent`]), for a link that ended, and for more than was lent
    /// ([`InboundRefusal::TooLarge`]), which fails the link: the stack wrote past the place.
    ///
    /// No call of the program's is left due by it, so its host makes none
    /// (`AppTransport::commit_place`).
    #[cfg(feature = "app-link-lend")]
    pub fn commit_place(
        &mut self,
        handle: LinkHandle,
        loan: u64,
        taken: usize,
    ) -> (Option<Committed>, Effects) {
        let next = self.next_loan();
        let named = self
            .link_owed(handle)
            .filter(|(link, _)| link.rx.lent_as(loan));
        let Some((link, mut dues)) = named else {
            return match self.end_misnamed(loan) {
                Some(effects) => (Some(Err(InboundRefusal::Lent)), effects),
                None => (None, Effects::default()),
            };
        };
        if taken == 0 {
            let _ = link.rx.end_loan(0);
            return (Some(Ok(None)), self.free_if_done(handle));
        }
        if let Some(refusal) = link.refuses_bytes() {
            let _ = link.rx.end_loan(0);
            return (Some(Err(refusal)), self.free_if_done(handle));
        }
        if !link.rx.end_loan(taken) {
            let effects = self.fail(handle, OVERSTATED).unwrap_or_default();
            return (Some(Err(InboundRefusal::TooLarge)), effects);
        }
        let effects = link.brought(&mut dues, taken);
        (Some(Ok(link.lend_next(next))), effects)
    }

    /// End the loan named `loan` of whichever link holds it, the program having named another;
    /// `None` where none does.
    #[cfg(feature = "app-link-lend")]
    fn end_misnamed(&mut self, loan: u64) -> Option<Effects> {
        let row = self.rows.iter_mut().find(|row| row.link.rx.lent_as(loan))?;
        let _ = row.link.rx.end_loan(0);
        let handle = row.handle;
        Some(self.free_if_done(handle))
    }

    /// The name of the loan that may follow: 0 names none.
    #[cfg(feature = "app-link-lend")]
    fn next_loan(&mut self) -> u64 {
        // A count of the loans ever asked and the links ever accepted, which no table lives long
        // enough to wrap.
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// Whether a read of `handle` would answer now: bytes or a datagram are queued, a link is
    /// waiting on the listener, or the link is closing or closed. `waker` is kept when it would
    /// not, and woken when it would.
    pub fn poll_readable(&mut self, handle: LinkHandle, waker: Option<&Waker>) -> bool {
        self.wait_link(
            handle,
            LinkInterest {
                input: true,
                room: false,
            },
            waker,
        )
    }

    /// Whether what `interest` asks of `handle` is there now: input to read ([`Self::poll_readable`])
    /// or room to write ([`Self::poll_writable`]). A handle that names no link any more answers
    /// `true` at once and keeps nothing: a handle is never reused, so its waiter finds the link gone
    /// when it looks again, and the link that took its row never wakes it. Otherwise `waker` is
    /// kept for each side asked and woken when that side would answer, and the answer is `false`.
    /// A wait that asks for neither side answers `true`.
    ///
    /// The answer is a hint, as every wake is: the waiter looks again under its own lock.
    pub fn wait_link(
        &mut self,
        handle: LinkHandle,
        interest: LinkInterest,
        waker: Option<&Waker>,
    ) -> bool {
        let LinkInterest { input, room } = interest;
        let waiting = input
            && self.accepted_waiting != 0
            && self.rows.iter().any(|row| row.link.accepted_by == handle);
        let Some(link) = self.link_mut(handle) else {
            return true;
        };
        if (!input && !room) || (input && link.is_readable(waiting)) || (room && link.is_writable())
        {
            return true;
        }
        if input {
            link.keep(Side::Reader, waker);
        }
        if room {
            link.keep_for_room(waker);
        }
        false
    }

    /// The next datagram queued on `handle`, lent to `take` where the queue holds it and let go
    /// of once `take` returns: what `take` made of it.
    pub fn read_datagram<T>(
        &mut self,
        handle: LinkHandle,
        waker: Option<&Waker>,
        take: impl FnOnce(QueuedDatagram<'_>) -> T,
    ) -> DatagramRead<T> {
        let mut name = [0u8; SOURCE_MAX];
        let (link, mut dues, len, source) = match self.front_datagram(handle, waker, &mut name) {
            DatagramRead::Datagram(front) => front,
            DatagramRead::Empty => return DatagramRead::Empty,
            DatagramRead::End => return DatagramRead::End,
        };
        let taken = take(QueuedDatagram {
            parts: link.rx.front(len),
            source,
        });
        link.datagram_read(&mut dues, len);
        link.lower_if_read(link.rx.is_empty(), dues.mark);
        DatagramRead::Datagram(taken)
    }

    /// The datagram at the front of `handle`'s queue, its head and locator taken: the link, what
    /// the rows hold due, how many bytes the datagram holds and the locator, read into `name`. The one body of
    /// [`Self::read_datagram`], whatever its reader takes of the datagram.
    #[inline(never)]
    fn front_datagram<'t, 'n>(
        &'t mut self,
        handle: LinkHandle,
        waker: Option<&Waker>,
        name: &'n mut [u8; SOURCE_MAX],
    ) -> DatagramRead<(&'t mut Link, Dues<'t>, usize, Option<&'n str>)> {
        let Some((link, dues)) = self.link_owed(handle) else {
            return DatagramRead::End;
        };
        // A stream's bytes are no datagrams; a listener holds none.
        if !link.kind.is_datagram() {
            return DatagramRead::End;
        }
        if link.rx.is_empty() {
            if link.is_gone() {
                return DatagramRead::End;
            }
            dues.mark.lower();
            link.keep(Side::Reader, waker);
            return DatagramRead::Empty;
        }
        let mut head = [0u8; RECORD_HEAD];
        link.rx.take_into(&mut head);
        let [low, high, named_byte] = head;
        let len = usize::from(u16::from_le_bytes([low, high]));
        let named = name
            .get_mut(..usize::from(named_byte).saturating_sub(1))
            .map_or(0, |slot| link.rx.take_into(slot));
        // The locator was a `str` when it was queued.
        let source = match named_byte {
            0 => None,
            _ => core::str::from_utf8(name.get(..named).unwrap_or_default()).ok(),
        };
        DatagramRead::Datagram((link, dues, len, source))
    }

    /// The next link accepted on `listener`, the oldest first, lent to `take` with the locator
    /// the program named for its remote end: what `take` made of them. The session owns the link
    /// from here, and releases it as it releases any link.
    pub fn next_accepted<T>(
        &mut self,
        listener: LinkHandle,
        waker: Option<&Waker>,
        take: impl FnOnce(LinkHandle, &str) -> T,
    ) -> AcceptRead<T> {
        // With no accepted link waiting, the listener's own row is all there is to read.
        if self.accepted_waiting == 0 {
            let Some((link, dues)) = self.link_owed(listener) else {
                return AcceptRead::End;
            };
            if link.is_gone() {
                return AcceptRead::End;
            }
            dues.mark.lower();
            link.keep(Side::Reader, waker);
            return AcceptRead::Empty;
        }
        if listener == 0 {
            return AcceptRead::End;
        }
        // One walk finds the listener's row, the oldest link accepted on it and whether another
        // waits behind that one.
        let mut own: Option<(&mut Row, Mark<'_>)> = None;
        let mut oldest: Option<&mut Row> = None;
        let mut behind = false;
        for (row, mark) in self.table.rows.iter_marked_mut(self.word) {
            if row.handle == listener {
                own = Some((row, mark));
            } else if row.link.accepted_by == listener {
                match &oldest {
                    Some(first) if first.link.accepted_order <= row.link.accepted_order => {
                        behind = true;
                    }
                    Some(_) => {
                        behind = true;
                        oldest = Some(row);
                    }
                    None => oldest = Some(row),
                }
            }
        }
        let Some((own, mark)) = own else {
            return AcceptRead::End;
        };
        let Some(row) = oldest else {
            if own.link.is_gone() {
                return AcceptRead::End;
            }
            mark.lower();
            own.link.keep(Side::Reader, waker);
            return AcceptRead::Empty;
        };
        row.link.accepted_by = 0;
        // The link is the listener's session's from here, and its calls count as the listener's do.
        row.link.calls_at = own.link.calls_at;
        self.table.accepted_waiting = self.table.accepted_waiting.saturating_sub(1);
        // A link accepted behind it, or the listener's end, is still to read.
        if !own.link.is_readable(behind) {
            mark.lower();
        }
        AcceptRead::Accepted(take(row.handle, row.link.remote.as_str()))
    }

    /// Whether the program would take bytes sent on `handle` now: the link is open, its last send
    /// not answered with a would-block since the program said it is writable. `waker` is kept
    /// when it would not, and woken when the program reports
    /// the link writable, up or closed. A link that is closing, closed or unknown answers `true`:
    /// the send that follows meets its end and reports it. Nothing is begun, unlike
    /// [`Self::begin_send`]: this is the room a writer waits for before it builds what it sends.
    pub fn poll_writable(&mut self, handle: LinkHandle, waker: Option<&Waker>) -> bool {
        let Some(link) = self.link_mut(handle) else {
            return true;
        };
        let writable = link.is_writable();
        if !writable {
            link.keep_for_room(waker);
        }
        writable
    }

    /// Whether a send on `handle` may go to the program now. `waker` is kept when it may not and
    /// will later.
    pub fn begin_send(&mut self, handle: LinkHandle, waker: Option<&Waker>) -> SendGate {
        self.begin_send_by(handle, || 0, waker)
    }

    /// [`Self::begin_send`] of the thread whose word `caller` answers, which the call is made on
    /// ([`Self::calls_for`]): nothing of the link is marked where its session is driven on another
    /// ([`SendGate::NotHere`]). A build that names no caller asks for the word only then.
    #[inline(always)]
    pub(crate) fn begin_send_by(
        &mut self,
        handle: LinkHandle,
        caller: impl Fn() -> usize,
        waker: Option<&Waker>,
    ) -> SendGate {
        let Some(link) = self.link_mut(handle) else {
            return SendGate::Closed;
        };
        if link.driven && !link.may_be_called_on(caller()) {
            return SendGate::NotHere;
        }
        if link.kind.is_listener() || link.state() != AppLinkState::Open || link.calls_out > 0 {
            return link.send_held(waker);
        }
        link.calls_out = CALL_OF_ITS_SESSION;
        if NAMES_CALLER {
            link.called_on(caller());
        }
        link.count_call();
        link.writable_since_send = false;
        // Kept now, so a writable that comes while the program's answer is on its way wakes this
        // writer.
        link.keep(Side::Writer, waker);
        SendGate::Go(SendTicket { handle })
    }

    /// What the program's send of `offered` bytes, let through by `ticket`, answered.
    pub fn send_answered(
        &mut self,
        ticket: SendTicket,
        offered: usize,
        answer: ProgramSend,
    ) -> (SendStep, Effects) {
        // A link that stands and took some of it goes on as it was, and is not done.
        if let ProgramSend::Wrote(written @ 1..) = answer {
            if let Some((link, mut dues)) = self.link_owed(ticket.handle) {
                if written <= offered && !link.is_gone() {
                    link.count_call_ended();
                    return (SendStep::Wrote(written), link.call_ended(&mut dues));
                }
            }
        }
        self.send_turned(ticket.handle, answer)
    }

    /// [`Self::send_answered`] of an answer that is not some of what was offered, or of a link that
    /// went.
    // Out of line and cold: the program takes what it is offered on a link that stands.
    #[cold]
    #[inline(never)]
    fn send_turned(&mut self, handle: LinkHandle, answer: ProgramSend) -> (SendStep, Effects) {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return (SendStep::Closed, Effects::default());
        };
        let mut effects = link.call_ended(&mut dues);
        link.count_call_ended();
        let step = if link.is_gone() {
            // The program closed the link from its own thread while the send was out.
            SendStep::Closed
        } else {
            match answer {
                // More than it was offered: what it took of it was answered above.
                ProgramSend::Wrote(1..) => {
                    #[cfg(feature = "call-cause")]
                    {
                        link.cause = Some(OVERSTATED);
                    }
                    effects.absorb(link.drive(&mut dues, AppLinkEvent::SendFailed));
                    SendStep::Failed
                }
                // Nothing written of something offered is a send that would block.
                ProgramSend::Wrote(_) | ProgramSend::WouldBlock => {
                    if link.writable_since_send {
                        SendStep::Retry
                    } else {
                        effects.absorb(link.drive(&mut dues, AppLinkEvent::SendBlocked));
                        SendStep::Blocked
                    }
                }
                ProgramSend::Closed => {
                    effects.absorb(link.drive(&mut dues, AppLinkEvent::SendClosed));
                    SendStep::Closed
                }
                ProgramSend::Failed => {
                    effects.absorb(link.drive(&mut dues, AppLinkEvent::SendFailed));
                    SendStep::Failed
                }
            }
        };
        // Asked of the link found, so the row is looked for again only where it goes.
        if link.is_done() {
            effects.absorb(self.free_if_done(handle));
        }
        (step, effects)
    }

    /// The session lets `handle` go. A link that is not closed is closed: its close is due
    /// ([`Due::Close`]), for the host to call the program's close and then report it with
    /// [`Self::close_done`]. The row is free again once the link is closed. A listener's accepted
    /// links that the session never took go with it.
    pub fn release(&mut self, handle: LinkHandle) -> Effects {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return Effects::default();
        };
        link.released = true;
        // The session's word goes with the session: what is still made for the link is counted by
        // whoever performs it, and a call another thread has out on it is the session's no more.
        let calls_at = core::mem::replace(&mut link.calls_at, CallsAt::NOBODY);
        if link.call_out() == CALL_OF_ITS_SESSION {
            calls_at.end(&link.calls_still());
            link.calls_out = CALL_LET_GO | (link.calls_out & CALL_AWAITED);
        }
        // A link the session lets go is no longer the listener's to hand out, and owes the
        // program no drained: the program's next call on it is refused, and a drained told after
        // its close would name a link the program has let go.
        let was_waiting = core::mem::take(&mut link.accepted_by) != 0;
        if core::mem::take(&mut link.drained_due) {
            dues.owed.drains = dues.owed.drains.saturating_sub(1);
        }
        link.refused_full = false;
        let mut effects = link.drive(&mut dues, AppLinkEvent::SessionClose);
        for side in Side::ALL {
            // Woken already and no longer waited by: only letting it go is left.
            if link.woken.holds(side) {
                effects.absorb(link.owe_waker(&mut dues, side));
            }
        }
        if was_waiting {
            self.accepted_waiting = self.accepted_waiting.saturating_sub(1);
        }
        effects.absorb(self.close_accepted_of(handle));
        effects.absorb(self.free_if_done(handle));
        effects
    }

    /// Whether the call out on `handle` is made on the thread whose word is `caller`, which would
    /// wait for itself behind it. Where a call names no thread ([`NAMES_CALLER`]) it is.
    pub(crate) fn is_calling(&self, handle: LinkHandle, caller: usize) -> bool {
        !NAMES_CALLER
            || self
                .link(handle)
                .is_some_and(|link| link.calls_out != 0 && link.caller == caller)
    }

    /// Whether the thread whose word is `caller` is inside a call into the program, of any link's,
    /// for a caller that read one out. Where a call names no thread ([`NAMES_CALLER`]) it is.
    pub(crate) fn is_calling_any(&self, caller: usize) -> bool {
        !NAMES_CALLER
            || self
                .rows
                .iter()
                .any(|row| row.link.calls_out != 0 && row.link.caller == caller)
    }

    /// Where the calls made for `handle` are counted: nobody's for a link the table does not hold.
    pub(crate) fn calls_at(&self, handle: LinkHandle) -> CallsAt {
        self.link(handle)
            .map_or(CallsAt::NOBODY, |link| link.calls_at)
    }

    /// The close or the drained of `handle` that [`AppLinkTable::next_due`] handed out is made on
    /// the thread whose word is `caller`, for the session of `calls_at`, which holds what it called
    /// the library with; its end is [`Self::due_ended`], in the hold that reports the call done.
    pub(crate) fn due_begun(&mut self, handle: LinkHandle, caller: usize, calls_at: CallsAt) {
        calls_at.begin(&self.calls_still());
        if let Some(link) = self.link_mut(handle) {
            link.called_on(caller);
            if link.calls_at != calls_at {
                link.calls_out = CALL_OF_ANOTHER;
            }
        }
    }

    /// The close or the drained of `handle` begun for the session of `calls_at`
    /// ([`Self::due_begun`]) returned: counted out no more, where the word that counts it was not
    /// told so as its link was let go. The row stands, as one with a call out does.
    pub(crate) fn due_ended(&mut self, handle: LinkHandle, calls_at: CallsAt) {
        match self.link(handle).map(Link::call_out) {
            Some(CALL_LET_GO) => {}
            _ => calls_at.end(&self.calls_still()),
        }
    }

    /// The program's open or send of `handle` ended with no answer, an unwind: none is out on it,
    /// and what its end would have made due stays as it stands.
    pub(crate) fn call_lost(&mut self, handle: LinkHandle) {
        if let Some((link, mut dues)) = self.link_owed(handle) {
            link.count_call_ended();
            let _ = link.call_ended(&mut dues);
        }
    }

    /// [`Self::call_lost`] of a close or a drained begun for the session of `calls_at`.
    pub(crate) fn due_lost(&mut self, handle: LinkHandle, calls_at: CallsAt) {
        self.due_ended(handle, calls_at);
        if let Some((link, mut dues)) = self.link_owed(handle) {
            let _ = link.call_ended(&mut dues);
        }
    }

    /// Whether the thread whose word is `caller` is inside a call into the program made for the
    /// session whose calls `calls_at` counts, for a caller that read one counted there. A call made
    /// for another session than its link's names no session, so one of the thread's own answers for
    /// each.
    pub(crate) fn calls_for(&self, calls_at: CallsAt, caller: usize) -> bool {
        if !NAMES_CALLER {
            return true;
        }
        // No word on either side, on a transport given no reader, is the same word: a door refused
        // beside another thread's call is safe, and one that waits on its own is not.
        self.rows.iter().any(|row| {
            let link = &row.link;
            link.caller == caller
                && match link.call_out() {
                    CALL_OF_ITS_SESSION => link.calls_at == calls_at,
                    CALL_OF_ANOTHER => true,
                    _ => false,
                }
        })
    }

    /// The program's close of `handle` returned.
    pub fn close_done(&mut self, handle: LinkHandle) -> Effects {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return Effects::default();
        };
        // The close is done, whoever called it: one still due names a close that happened.
        if core::mem::take(&mut link.close_due) {
            dues.owed.closes = dues.owed.closes.saturating_sub(1);
        }
        let mut effects = link.call_ended(&mut dues);
        effects.absorb(link.drive(&mut dues, AppLinkEvent::CloseDone));
        effects.absorb(self.free_if_done(handle));
        effects
    }

    /// The program's drained of `handle`, which [`AppLinkTable::next_due`] handed out, returned.
    pub fn drained_done(&mut self, handle: LinkHandle) -> Effects {
        let Some((link, mut dues)) = self.link_owed(handle) else {
            return Effects::default();
        };
        let mut effects = link.call_ended(&mut dues);
        effects.absorb(self.free_if_done(handle));
        effects
    }

    /// Release every link accepted on `listener` that the session never took.
    fn close_accepted_of(&mut self, listener: LinkHandle) -> Effects {
        let mut effects = Effects::default();
        while self.accepted_waiting != 0 {
            let Some(handle) = self
                .rows
                .iter_mut()
                .find(|row| row.link.accepted_by == listener)
                .map(|row| {
                    row.link.accepted_by = 0;
                    row.handle
                })
            else {
                break;
            };
            self.accepted_waiting = self.accepted_waiting.saturating_sub(1);
            effects.absorb(self.release(handle));
        }
        effects
    }

    /// Free the row of `handle` once its link is gone and nothing due names it, a queue that was
    /// the link's own given back ([`Rows::free`]): the run of a lender that withdrew retires with its
    /// last link. Due, for the host's perform to give back what the run kept
    /// ([`AppLinkTable::take_retired`]), where it retired.
    fn free_if_done(&mut self, handle: LinkHandle) -> Effects {
        let Some(row) = self.rows.find(handle).filter(|row| row.link.is_done()) else {
            return Effects::default();
        };
        // A link in a row a session lent is of that session (`Self::take_row`), so its lender is
        // the row's.
        let lender = row.link.rows_of;
        self.rows.free(handle);
        Effects {
            due: lender.is_some_and(|lender| self.retire_if_owed_none(lender)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::sync::Arc;
    use alloc::task::Wake;
    use core::sync::atomic::{AtomicUsize, Ordering};

    struct Counter(AtomicUsize);

    impl Wake for Counter {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn counter() -> (Arc<Counter>, Waker) {
        let counter = Arc::new(Counter(AtomicUsize::new(0)));
        (counter.clone(), Waker::from(counter))
    }

    /// What a host did for what the table held due: the links it would close, the links it told
    /// were drained, and how many tasks it woke.
    #[derive(Debug, Default)]
    struct Performed {
        close: Vec<LinkHandle>,
        drained: Vec<LinkHandle>,
        wakes: usize,
    }

    /// A table no transport holds, the word its links are marked in beside it as a transport's is,
    /// and the storage a test keeps for the rows it lent, which goes after the table over it.
    struct Alone {
        table: AppLinkTable,
        word: ReadyWord,
        /// Kept for its drop alone.
        _storage: Option<TestSpan>,
    }

    impl Alone {
        fn new() -> Self {
            Self {
                table: AppLinkTable::new(),
                word: ReadyWord::new(),
                _storage: None,
            }
        }

        fn held(&mut self) -> HeldTable<'_> {
            self.parts().0
        }

        /// The table held, and the word a look reads.
        fn parts(&mut self) -> (HeldTable<'_>, &ReadyWord) {
            (self.table.held(&self.word), &self.word)
        }
    }

    /// Do what `effects` says is due, as a transport's perform does it, without a program: a
    /// close is noted and not reported done.
    fn perform(table: &mut HeldTable<'_>, effects: Effects) -> Performed {
        assert_counted(table);
        let mut done = Performed::default();
        if effects.is_empty() {
            return done;
        }
        while let Some(due) = table.next_due() {
            match due {
                Due::Close(link) => done.close.push(link),
                Due::Drained(link) => done.drained.push(link),
                Due::Wake(waker) => {
                    waker.wake();
                    done.wakes += 1;
                }
            }
        }
        assert_counted(table);
        done
    }

    /// What the rows hold due and the accepted links that wait, counted row by row.
    fn counted(table: &AppLinkTable) -> (Owed, u32) {
        let mut owed = Owed::NONE;
        let mut waiting = 0u32;
        for row in table.rows.iter() {
            let here = row.link.owed();
            owed.closes += here.closes;
            owed.drains += here.drains;
            owed.wakes += here.wakes;
            waiting += u32::from(row.link.accepted_by != 0);
        }
        (owed, waiting)
    }

    /// The table's counts read what its rows hold, and no waker lies where the counts do not tell
    /// of it: one woken already is a link's its session holds, and a free row keeps none.
    fn assert_counted(table: &AppLinkTable) {
        for row in table.rows.iter() {
            let link = &row.link;
            let kept = [&link.opener, &link.reader, &link.writer];
            assert!(
                row.handle != 0 || kept.iter().all(|slot| slot.is_none()),
                "a free row keeps a waiter"
            );
            assert!(
                !link.released || Side::ALL.iter().all(|side| !link.woken.holds(*side)),
                "a waker woken already on a link the session let go"
            );
        }
        assert_eq!(
            (table.owed, table.accepted_waiting),
            counted(table),
            "the table's counts against its rows"
        );
    }

    /// How many wakes a call that ends one task's wait leaves its host to make: none where it makes
    /// them itself ([`WAKES_IN_PLACE`]).
    const HANDED: usize = !WAKES_IN_PLACE as usize;

    /// How many tasks `call` made due to be woken, woken.
    fn wakes(table: &mut HeldTable<'_>, call: impl FnOnce(&mut HeldTable<'_>) -> Effects) -> usize {
        let effects = call(table);
        perform(table, effects).wakes
    }

    /// The links the table is due to tell the program were drained, told.
    fn drained(table: &mut HeldTable<'_>) -> Vec<LinkHandle> {
        let effects = table.take_drained();
        perform(table, effects).drained
    }

    /// A link a listener accepted and the locator the program named for it, as a reader takes them.
    fn taken_link(handle: LinkHandle, remote: &str) -> (LinkHandle, String) {
        (handle, String::from(remote))
    }

    /// The queue bound of a link whose test does not reach it.
    const QUEUE: Quota = Quota::at_most(1 << 16);

    /// A dialled stream, reported up by the program.
    fn open_stream(table: &mut HeldTable<'_>) -> LinkHandle {
        open_stream_under(table, QUEUE)
    }

    /// [`open_stream`] of a link that queues at most `queue` bytes.
    fn open_stream_under(table: &mut HeldTable<'_>, queue: Quota) -> LinkHandle {
        let handle = table.reserve(AppLinkKind::StreamDial, queue);
        assert!(table.opened(handle, ProgramOpen::Pending).is_empty());
        let _ = table.event(handle, ProgramEvent::Connected).expect("up");
        handle
    }

    #[test]
    fn the_locators_a_transport_carries_name_their_kind() {
        assert_eq!(
            kind_for_locator("tcp/192.0.2.7:7447", false),
            Some(AppLinkKind::StreamDial)
        );
        assert_eq!(
            kind_for_locator("tcp/192.0.2.7:7447", true),
            Some(AppLinkKind::StreamListen)
        );
        assert_eq!(
            kind_for_locator("udp/192.0.2.7:7447", false),
            Some(AppLinkKind::Datagram)
        );
        assert_eq!(
            kind_for_locator("udp/239.1.2.3:7447#iface=lan7", true),
            Some(AppLinkKind::Group)
        );
        assert_eq!(
            kind_for_locator("udp/192.0.2.7:7447", true),
            Some(AppLinkKind::DatagramListen)
        );
        // Refused: other schemes, a scheme with no address.
        for locator in [
            "tls/192.0.2.7:7447",
            "quic/192.0.2.7:7447",
            "serial//dev/ttyX",
            "tcp/",
            "tcp",
        ] {
            assert_eq!(kind_for_locator(locator, false), None, "{locator}");
            assert_eq!(kind_for_locator(locator, true), None, "{locator}");
        }
    }

    /// A wait on a handle that names no link any more answers at once and keeps nothing: the link
    /// that took its row later wakes no waiter of the old handle. Turned red by a wait that finds a
    /// row by its storage and not by its handle, or one that keeps a waker for a stale handle.
    #[test]
    fn a_wait_on_a_stale_handle_answers_at_once_and_the_rows_next_link_wakes_no_one() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let old = open_stream(&mut table);
        let _ = table.release(old);
        let _ = table.close_done(old);
        assert_eq!(table.state(old), None, "the old link is gone");
        let (count, waker) = counter();
        let both = LinkInterest {
            input: true,
            room: true,
        };
        assert!(
            table.wait_link(old, both, Some(&waker)),
            "a stale handle answers at once"
        );
        let new = open_stream(&mut table);
        assert_ne!(new, old);
        assert_eq!(rows(&table), 1, "the new link took the old link's row");
        let _ = wakes(&mut table, |table| {
            table.received(new, b"data", None).expect("taken")
        });
        assert_eq!(
            count.0.load(Ordering::SeqCst),
            0,
            "the old handle's waiter is not woken"
        );
    }

    /// A wait on a live link answers at once when its side is there, and otherwise keeps the waker
    /// and wakes it when that side comes: input when the program hands bytes in. A wait for
    /// nothing answers at once. Turned red by a wait that keeps no waker, or answers `true` with
    /// nothing to read.
    #[test]
    fn a_wait_on_a_live_link_is_woken_when_its_side_comes() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream(&mut table);
        let (count, waker) = counter();
        let input = LinkInterest {
            input: true,
            room: false,
        };
        assert!(
            !table.wait_link(link, input, Some(&waker)),
            "nothing to read yet"
        );
        assert_eq!(
            wakes(&mut table, |table| table
                .received(link, b"data", None)
                .expect("taken")),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert!(
            table.wait_link(link, input, Some(&waker)),
            "input is there now"
        );
        let nothing = LinkInterest {
            input: false,
            room: false,
        };
        assert!(table.wait_link(link, nothing, Some(&waker)));
    }

    /// What the program says of why a link failed is kept until the link's row is made anew: a
    /// second statement replaces the first, one made before the link closes is still told once
    /// it has, and a handle the table does not hold is refused. Turned red by a cause a closed link
    /// drops, or one a new link of the same row keeps.
    #[test]
    fn a_stated_cause_is_kept_for_the_links_end() {
        use crate::link::{LinkCause, LinkCauseKind, LostCause};
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert_eq!(table.end_cause(handle), None, "CONTROL: nothing said");
        let _ = table.opened(handle, ProgramOpen::Up);
        let refused = LinkCause::new(LinkCauseKind::Refused, 111);
        let reset = LinkCause::new(LinkCauseKind::Reset, -104);
        assert_eq!(table.state_cause(handle, refused), Ok(()));
        assert_eq!(table.state_cause(handle, reset), Ok(()));
        let _ = table.event(handle, ProgramEvent::Closed);
        assert_eq!(
            table.end_cause(handle),
            Some(LostCause::Stated(reset)),
            "the last said, kept past the close"
        );
        assert_eq!(
            table.state_cause(handle, refused),
            Err(InboundRefusal::Closed),
            "said of a closed link: refused"
        );
        assert_eq!(table.end_cause(handle), Some(LostCause::Stated(reset)));
        assert_eq!(
            table.state_cause(0, refused),
            Err(InboundRefusal::NoSuchLink)
        );
        let _ = table.release(handle);
        let _ = table.close_done(handle);
        let next = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert_eq!(table.end_cause(next), None, "a new link says nothing yet");
    }

    /// A link's end is told as the event that ended it, to every reach that asks, and each is a
    /// statement of the program's stack that owes the peer no Close: the program's close and a
    /// send it answered closed of the peer's close's kind, a send it failed as a failure with no
    /// number, one it answered with more than it was offered as that (`OVERSTATED`), and a cause the program stated over each,
    /// one of no kind among them. A send the program answers after it closed the link from its
    /// own thread leaves the end as the close. A link that carries, one the session closed itself
    /// and a handle the table does not hold tell none. Turned red by an end left undecided
    /// (`end_of`), told as an end the stack's link could still carry a Close over, or decided
    /// again by an event that came after it (`Link::drive` writing `ended` of a gone link).
    #[test]
    fn a_links_end_is_told_as_the_event_that_ended_it() {
        use crate::link::{LinkCause, LinkCauseKind, LostCause};
        fn ticket(table: &mut HeldTable<'_>, link: LinkHandle) -> SendTicket {
            match table.begin_send(link, None) {
                SendGate::Go(ticket) => ticket,
                other => panic!("an open link sends, not {other:?}"),
            }
        }
        let peers = LostCause::Stated(LinkCause::new(LinkCauseKind::ClosedByPeer, 0));
        let unnumbered = LostCause::Stated(LinkCause::new(LinkCauseKind::Other, 0));
        let mut alone = Alone::new();
        let mut table = alone.held();
        for (answer, end) in [
            (ProgramSend::Closed, peers),
            (ProgramSend::Failed, unnumbered),
            (ProgramSend::Wrote(5), LostCause::Stated(OVERSTATED)),
        ] {
            let link = open_stream(&mut table);
            assert_eq!(table.end_cause(link), None, "CONTROL: a link that carries");
            let sent = ticket(&mut table, link);
            let _ = table.send_answered(sent, 4, answer);
            assert_eq!(table.end_cause(link), Some(end), "{answer:?}");
            assert!(
                !table.end_cause(link).is_some_and(LostCause::may_tell_peer),
                "{answer:?}: the program's stack ended the link, which takes no Close"
            );
        }
        let closed = open_stream(&mut table);
        let out = ticket(&mut table, closed);
        let _ = table.event(closed, ProgramEvent::Closed).expect("open");
        assert_eq!(table.end_cause(closed), Some(peers));
        assert!(
            !table
                .end_cause(closed)
                .is_some_and(LostCause::may_tell_peer),
            "a link the program closed takes no Close"
        );
        let _ = table.send_answered(out, 4, ProgramSend::Failed);
        assert_eq!(
            table.end_cause(closed),
            Some(peers),
            "a send answered after the close does not end the link again"
        );
        let reset = LinkCause::new(LinkCauseKind::Reset, 104);
        let failed = open_stream(&mut table);
        assert!(table.fail(failed, reset).is_ok());
        assert_eq!(table.state(failed), Some(AppLinkState::Closed));
        assert_eq!(table.end_cause(failed), Some(LostCause::Stated(reset)));
        // A failure the program states with no kind is its stack's end still: told as no cause
        // stated, not as the peer's close, so no Close is owed over a link that takes nothing.
        let unsaid = open_stream(&mut table);
        assert!(table.fail(unsaid, LinkCause::UNSTATED).is_ok());
        assert_eq!(
            table.end_cause(unsaid),
            Some(LostCause::Stated(LinkCause::UNSTATED))
        );
        assert!(!LostCause::Stated(LinkCause::UNSTATED).may_tell_peer());
        let refused = LinkCause::new(LinkCauseKind::Refused, 111);
        assert_eq!(
            table.fail(failed, refused).err(),
            Some(InboundRefusal::Closed),
            "a closed link takes no cause"
        );
        assert_eq!(table.end_cause(failed), Some(LostCause::Stated(reset)));
        assert_eq!(table.fail(0, reset).err(), Some(InboundRefusal::NoSuchLink));
        let own = open_stream(&mut table);
        let _ = table.release(own);
        assert_eq!(table.state(own), Some(AppLinkState::Closing));
        assert_eq!(table.end_cause(own), None, "the session's own close");
        let _ = table.event(own, ProgramEvent::Closed).expect("closing");
        assert_eq!(
            table.end_cause(own),
            None,
            "a close the program reports of a link the session was closing"
        );
    }

    #[test]
    fn a_handle_is_never_zero_and_never_reused() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let first = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert_ne!(first, 0);
        let _ = table.release(first);
        let _ = table.close_done(first);
        assert_eq!(table.state(first), None, "released and closed: forgotten");
        let second = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert_ne!(second, first);
        assert_eq!(
            table.state(first),
            None,
            "the row's next link does not answer for the old handle"
        );
    }

    /// A handle names its row's place: a link of the heap and one of a lent run are each reached
    /// by their own handle, the heap's first row at place 0 and a run's under a tag of its own; a
    /// link of a run its lender withdrew is still found by its handle in that run, until it is
    /// done, and the run's place answers for no handle after. Turned red by a place that names
    /// another row (`Place::at` or `Place::of` taking the wrong bits), or a reach that does not
    /// check that the row there holds the handle.
    #[test]
    fn a_handle_reaches_its_row_by_its_place_in_a_run_withdrawn_or_not() {
        const PLACE: LinkHandle = (1 << 24) - 1;
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(2, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let heap = table.reserve(AppLinkKind::StreamDial, queue);
        let lent = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let _ = table.opened(heap, ProgramOpen::Up);
        let _ = table.opened(lent, ProgramOpen::Up);
        assert_eq!(heap & PLACE, 0, "the heap's first row");
        assert_ne!(lent & PLACE, 0, "a run's row, under its tag");
        assert_ne!(heap >> 24, lent >> 24, "two links, two counts");
        let _ = table.received(heap, b"h", None).unwrap();
        let _ = table.received(lent, b"ll", None).unwrap();
        assert_eq!(table.queued_bytes(heap), 1);
        assert_eq!(table.queued_bytes(lent), 2, "each handle its own row");
        table.withdraw(lender);
        assert_eq!(
            table.state(lent),
            Some(AppLinkState::Open),
            "the withdrawn run's link is found by its handle"
        );
        assert_eq!(table.queued_bytes(lent), 2, "in its own row");
        assert_eq!(table.state(heap), Some(AppLinkState::Open));
        let effects = table.release(lent);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(lent);
        drop(table.take_retired());
        assert_eq!(table.state(lent), None, "done: no row answers for it");
        assert_eq!(
            table.state(lent & PLACE),
            None,
            "a place alone names no link"
        );
    }

    /// A session dropped before the program closed its link: its withdraw leaves the link's row,
    /// and the storage it lies in, in the table, so the close owed to the program is made once and
    /// the row answers for the handle until the close is done; what the storage stands by is given
    /// back once, after the last close done and outside the table, never before. Turned red by a
    /// withdraw that retires a run a link still holds (`Rows::retire_if_done`), which gives the
    /// storage back under the open link, by a close done that never retires the run
    /// (`HeldTable::free_if_done`), and by a keep given back where it is retired rather than
    /// by the take that follows.
    #[test]
    fn a_link_the_program_has_not_closed_outlives_its_sessions_storage() {
        let queue = Quota::at_most(64);
        let gone = Arc::new(AtomicUsize::new(0));
        let (_storage, queues) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table
            .lend_rows(queues, || RunKeep::of(Keep(Arc::clone(&gone))))
            .expect("a tag");
        let link = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let _ = table.opened(link, ProgramOpen::Up);
        let _ = table.received(link, b"ab", None).unwrap();
        let effects = table.release(link);
        table.withdraw(lender);
        drop(table.take_retired());
        assert_eq!(gone.load(Ordering::SeqCst), 0, "the open link keeps it");
        assert!(on_lent_storage(&table, link), "and its row over it");
        let performed = perform(&mut table, effects);
        assert_eq!(performed.close, [link], "the owed close is made once");
        drop(table.take_retired());
        assert_eq!(gone.load(Ordering::SeqCst), 0, "the close is not done yet");
        let done = table.close_done(link);
        assert!(!done.is_empty(), "the run retired: due, for the perform");
        assert_eq!(table.state(link), None, "the row is free");
        assert_eq!(gone.load(Ordering::SeqCst), 0, "nothing given back inside");
        drop(table.take_retired());
        assert_eq!(gone.load(Ordering::SeqCst), 1, "given back after the close");
        assert_eq!(table.lent_rows(), 0, "the run left the table");
        drop(alone);
        assert_eq!(gone.load(Ordering::SeqCst), 1, "once");
    }

    /// What is due is counted where it is made and where it is taken: a wake, a drained and a
    /// close each move their count, and `owes_calls`, `take_drained` and `next_due` answer by
    /// the counts, none once all is taken. Turned red by a due set or cleared without its count
    /// (`Link::drive`'s close, `Link::wake`, `Link::note_read`, `next_due_of`, `release`,
    /// `close_done`), which the recount finds, or a question that reads a count that does not
    /// come down.
    #[test]
    fn what_is_due_is_counted_where_it_is_made_and_where_it_is_taken() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(4));
        assert!(!table.owes_calls(), "CONTROL: nothing due");
        assert!(table.next_due().is_none());
        let (woken, waker) = counter();
        let mut buf = [0u8; 8];
        assert_eq!(
            table.read_stream(link, &mut buf, Some(&waker)),
            StreamRead::Empty
        );
        let effects = table.received(link, b"abcd", None).unwrap();
        let handed = u32::from(!WAKES_IN_PLACE);
        assert_eq!(table.owed.wakes, handed, "the reader is due a wake");
        assert!(!table.owes_calls(), "a wake is no call of the program's");
        assert_eq!(perform(&mut table, effects).wakes, HANDED);
        assert_eq!(woken.0.load(Ordering::SeqCst), 1);
        assert_eq!(table.owed, Owed::NONE, "the wake is taken");
        assert_eq!(
            table.received(link, b"e", None),
            Err(InboundRefusal::Full),
            "CONTROL: full"
        );
        assert!(table.take_drained().is_empty(), "nothing read down yet");
        assert_eq!(
            table.read_stream(link, &mut buf, None),
            StreamRead::Bytes(4)
        );
        assert_eq!(table.owed.drains, 1, "read down: a drained is due");
        assert!(table.owes_calls());
        assert_eq!(drained(&mut table), [link]);
        let _ = table.drained_done(link);
        assert!(!table.owes_calls(), "the drained is taken");
        let effects = table.release(link);
        assert_eq!(table.owed.closes, 1, "let go of: its close is due");
        assert!(table.owes_calls());
        assert_eq!(perform(&mut table, effects).close, [link]);
        let _ = table.close_done(link);
        assert_eq!(table.owed, Owed::NONE, "nothing due once all is taken");
        assert!(!table.owes_calls());
        assert!(table.next_due().is_none());
        assert_counted(&table);
    }

    /// A listener is readable while a link accepted on it waits, by the table's count of those
    /// links, which comes down when the session takes one, lets one go before taking it, or lets
    /// the listener go; a wait on a link no listener has accepted anything for is not readable.
    /// Turned red by a count that does not come down (`next_accepted`, `release`,
    /// `close_accepted_of`), which leaves the listener readable, or one that never goes up
    /// (`accepted`), which leaves the accepted link unseen.
    #[test]
    fn a_listener_is_readable_while_a_link_accepted_on_it_waits() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let _ = table.opened(listener, ProgramOpen::Up);
        assert!(
            !table.poll_readable(listener, None),
            "CONTROL: none accepted"
        );
        let (first, _) = table.accepted(listener, "tcp/198.51.100.9:40001").unwrap();
        assert_eq!(table.accepted_waiting, 1);
        assert!(table.poll_readable(listener, None), "one waits");
        assert_eq!(
            table.next_accepted(listener, None, taken_link),
            AcceptRead::Accepted((first, String::from("tcp/198.51.100.9:40001")))
        );
        assert_eq!(table.accepted_waiting, 0);
        assert!(!table.poll_readable(listener, None), "taken");
        let (second, _) = table.accepted(listener, "tcp/198.51.100.9:40002").unwrap();
        let effects = table.release(second);
        let _ = perform(&mut table, effects);
        assert_eq!(table.accepted_waiting, 0, "let go of before it was taken");
        assert!(!table.poll_readable(listener, None));
        let _ = table.accepted(listener, "tcp/198.51.100.9:40003").unwrap();
        assert_eq!(table.accepted_waiting, 1);
        let effects = table.release(listener);
        let _ = perform(&mut table, effects);
        assert_eq!(
            table.accepted_waiting, 0,
            "the listener's waiting links go with it"
        );
        assert_counted(&table);
    }

    #[test]
    fn an_open_the_program_answers_up_is_open_and_wakes_the_opener() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let (count, waker) = counter();
        assert_eq!(table.poll_open(handle, Some(&waker)), OpenProgress::Opening);
        assert_eq!(
            wakes(&mut table, |table| table.opened(handle, ProgramOpen::Up)),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert_eq!(table.state(handle), Some(AppLinkState::Open));
        assert_eq!(table.poll_open(handle, None), OpenProgress::Open);
    }

    #[test]
    fn a_pending_open_comes_up_on_connected() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert!(table.opened(handle, ProgramOpen::Pending).is_empty());
        assert_eq!(table.state(handle), Some(AppLinkState::Opening));
        let (count, waker) = counter();
        let _ = table.poll_open(handle, Some(&waker));
        assert_eq!(
            wakes(&mut table, |table| table
                .event(handle, ProgramEvent::Connected)
                .unwrap()),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1, "the opener is woken");
        assert_eq!(table.state(handle), Some(AppLinkState::Open));
        // Said again: nothing changes.
        assert!(table
            .event(handle, ProgramEvent::Connected)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_report_from_the_program_before_its_open_returned_stands() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let _ = table.event(handle, ProgramEvent::Connected).unwrap();
        // Then the open returns, answering pending: the link stays up.
        assert!(table.opened(handle, ProgramOpen::Pending).is_empty());
        assert_eq!(table.state(handle), Some(AppLinkState::Open));
    }

    #[test]
    fn a_refused_open_is_closed_and_the_opener_hears_it() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let (count, waker) = counter();
        let _ = table.poll_open(handle, Some(&waker));
        assert_eq!(
            wakes(&mut table, |table| table
                .opened(handle, ProgramOpen::Refused)),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1, "the opener is woken");
        assert_eq!(table.poll_open(handle, None), OpenProgress::Closed);
        // A pending open the program later reports closed is the same.
        let other = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let _ = table.opened(other, ProgramOpen::Pending);
        let _ = table.event(other, ProgramEvent::Closed).unwrap();
        assert_eq!(table.poll_open(other, None), OpenProgress::Closed);
    }

    #[test]
    fn bytes_before_connected_are_refused() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert_eq!(
            table.received(handle, b"early", None).unwrap_err(),
            InboundRefusal::NotOpen
        );
    }

    #[test]
    fn received_bytes_are_copied_and_read_across_chunk_boundaries() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let (count, waker) = counter();
        let mut buf = [0u8; 4];
        assert_eq!(
            table.read_stream(handle, &mut buf, Some(&waker)),
            StreamRead::Empty
        );
        let mut program_buffer = *b"abc";
        assert_eq!(
            wakes(&mut table, |table| table
                .received(handle, &program_buffer, None)
                .unwrap()),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        // The program reuses its buffer at once; what was queued is a copy.
        program_buffer.copy_from_slice(b"xyz");
        let _ = table.received(handle, b"defg", None).unwrap();
        assert_eq!(table.queued_bytes(handle), 7);
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(4)
        );
        assert_eq!(&buf, b"abcd");
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(3)
        );
        assert_eq!(&buf[..3], b"efg");
        assert_eq!(table.read_stream(handle, &mut buf, None), StreamRead::Empty);
    }

    #[test]
    fn bytes_queued_before_a_close_are_read_and_then_the_stream_ends() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let _ = table.received(handle, b"tail", None).unwrap();
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(4)
        );
        assert_eq!(table.read_stream(handle, &mut buf, None), StreamRead::End);
    }

    #[test]
    fn receive_after_close_is_refused() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        assert_eq!(
            table.received(handle, b"late", None).unwrap_err(),
            InboundRefusal::Closed
        );
        assert_eq!(
            table.event(handle, ProgramEvent::Writable).unwrap_err(),
            InboundRefusal::Closed
        );
        // Released by the session, the row is gone and the handle names nothing.
        let _ = table.release(handle);
        assert_eq!(
            table.received(handle, b"later", None).unwrap_err(),
            InboundRefusal::NoSuchLink
        );
    }

    #[test]
    fn a_reader_waiting_on_a_closing_link_is_woken_and_ends() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let (count, waker) = counter();
        let mut buf = [0u8; 2];
        assert_eq!(
            table.read_stream(handle, &mut buf, Some(&waker)),
            StreamRead::Empty
        );
        assert_eq!(
            wakes(&mut table, |table| table
                .event(handle, ProgramEvent::Closed)
                .unwrap()),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert_eq!(table.read_stream(handle, &mut buf, None), StreamRead::End);
    }

    /// A side that comes leaves its waiter's wake due for the host, or, where one thread alone lets
    /// go of counts ([`WAKES_IN_PLACE`]), makes it at once and owes the host nothing: the row keeps
    /// the waker, hands it to the next wait, and owes it to be let go of once, at the session's
    /// release. The table counts what its rows owe at each step (`assert_counted`). Turned red by a
    /// wake in place that leaves something due, one that is not made, a waker kept twice or lost
    /// between two waits, or a release that does not owe the row's.
    #[test]
    fn a_wake_is_the_hosts_to_make_but_where_one_thread_lets_go() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let (count, waker) = counter();
        let mut buf = [0u8; 2];
        for turn in 1..=2 {
            assert_eq!(
                table.read_stream(handle, &mut buf, Some(&waker)),
                StreamRead::Empty
            );
            assert_eq!(Arc::strong_count(&count), 3, "the row holds one");
            let effects = table.received(handle, b"ab", None).expect("room");
            assert_eq!(effects.is_empty(), WAKES_IN_PLACE, "what the host owes");
            assert_eq!(
                count.0.load(Ordering::SeqCst),
                turn - usize::from(!WAKES_IN_PLACE),
                "woken in the hold"
            );
            let made = perform(&mut table, effects).wakes;
            assert_eq!(made, usize::from(!WAKES_IN_PLACE));
            assert_eq!(count.0.load(Ordering::SeqCst), turn, "CONTROL: woken once");
            assert_eq!(
                table.read_stream(handle, &mut buf, None),
                StreamRead::Bytes(2)
            );
        }
        let kept = Arc::strong_count(&count);
        assert_eq!(kept, 2 + usize::from(WAKES_IN_PLACE), "what the row keeps");
        let effects = table.release(handle);
        let made = perform(&mut table, effects).wakes;
        assert_eq!(made, usize::from(WAKES_IN_PLACE), "owed at the release");
        assert_eq!(Arc::strong_count(&count), 2, "the row holds none");
    }

    /// The wakers of a link its session let go come back to the host, whatever another link's row
    /// keeps beside it: the reader's, woken before the release, at the release, and the writer's,
    /// woken by the end of the program's close, there. The other link, its session's still, keeps
    /// what it had and is woken again. Turned red by a wake of a released link that the table does
    /// not count, a release that leaves a waker with the row, and a take of what is due that hands
    /// out a waker of a link still held in its place: each keeps a session's memory for as long as
    /// the transport lives.
    #[test]
    fn a_link_let_go_gives_its_wakers_back_beside_one_still_held() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let (held, gone) = (open_stream(&mut table), open_stream(&mut table));
        let ((kept, keeps), (left, leaves)) = (counter(), counter());
        let mut buf = [0u8; 2];
        for (link, waker) in [(held, &keeps), (gone, &leaves)] {
            let _ = table.read_stream(link, &mut buf, Some(waker));
            let effects = table.received(link, b"ab", None).expect("room");
            assert_eq!(perform(&mut table, effects).wakes, HANDED);
        }
        let SendGate::Go(ticket) = table.begin_send(gone, Some(&leaves)) else {
            panic!("an open link takes a send");
        };
        let _ = table.send_answered(ticket, 8, ProgramSend::WouldBlock);
        let rest = Arc::strong_count(&kept);
        assert_eq!(rest, 3 - HANDED, "CONTROL: what the row held keeps");
        let effects = table.release(gone);
        assert_eq!(perform(&mut table, effects).close, [gone]);
        assert_eq!(Arc::strong_count(&left), 3, "the writer's alone");
        let effects = table.close_done(gone);
        assert_eq!(perform(&mut table, effects).wakes, 1);
        assert_eq!(Arc::strong_count(&left), 2, "none is left");
        assert_eq!(Arc::strong_count(&kept), rest, "the other link's stays");
        assert_eq!(kept.0.load(Ordering::SeqCst), 1);
        assert_eq!(
            table.read_stream(held, &mut buf, None),
            StreamRead::Bytes(2)
        );
        let _ = table.read_stream(held, &mut buf, Some(&keeps));
        let effects = table.received(held, b"c", None).expect("room");
        let _ = perform(&mut table, effects);
        assert_eq!(kept.0.load(Ordering::SeqCst), 2, "and is woken again");
    }

    #[test]
    fn a_partial_send_leaves_the_link_open_and_answers_the_count() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let (step, effects) = table.send_answered(ticket, 10, ProgramSend::Wrote(4));
        assert_eq!(step, SendStep::Wrote(4));
        assert!(effects.is_empty());
        assert_eq!(table.state(handle), Some(AppLinkState::Open));
        // The rest goes in the next send.
        assert!(matches!(table.begin_send(handle, None), SendGate::Go(_)));
    }

    #[test]
    fn a_second_send_before_the_first_is_answered_is_busy() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        assert_eq!(table.begin_send(handle, None), SendGate::Busy);
        let _ = table.send_answered(ticket, 1, ProgramSend::Wrote(1));
        assert!(matches!(table.begin_send(handle, None), SendGate::Go(_)));
    }

    #[test]
    fn a_would_block_parks_the_writer_until_writable() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let (count, waker) = counter();
        let SendGate::Go(ticket) = table.begin_send(handle, Some(&waker)) else {
            panic!("an open link takes a send");
        };
        let (step, _) = table.send_answered(ticket, 8, ProgramSend::WouldBlock);
        assert_eq!(step, SendStep::Blocked);
        assert_eq!(table.state(handle), Some(AppLinkState::Blocked));
        assert_eq!(table.begin_send(handle, Some(&waker)), SendGate::Blocked);
        // Bytes still arrive while the write side is blocked.
        let _ = table.received(handle, b"in", None).unwrap();
        assert_eq!(
            wakes(&mut table, |table| table
                .event(handle, ProgramEvent::Writable)
                .unwrap()),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert_eq!(table.state(handle), Some(AppLinkState::Open));
        assert!(matches!(table.begin_send(handle, None), SendGate::Go(_)));
    }

    /// A link takes bytes when it is open. A blocked one does not, keeps the waiter and wakes it
    /// with the program's writable, which nothing the poll did begins; a closed one answers that it
    /// does, so the send that follows meets its end.
    #[test]
    fn a_link_is_writable_when_it_is_open_and_holds_nothing() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        assert!(
            table.poll_writable(handle, None),
            "an open link with nothing held"
        );
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let (step, _) = table.send_answered(ticket, 8, ProgramSend::WouldBlock);
        assert_eq!(step, SendStep::Blocked);
        let (count, waker) = counter();
        assert!(
            !table.poll_writable(handle, Some(&waker)),
            "a blocked link takes nothing"
        );
        assert_eq!(
            wakes(&mut table, |table| table
                .event(handle, ProgramEvent::Writable)
                .unwrap()),
            HANDED
        );
        assert_eq!(count.0.load(Ordering::SeqCst), 1, "the waiter is woken");
        assert!(table.poll_writable(handle, None), "writable again");
        assert!(
            matches!(table.begin_send(handle, None), SendGate::Go(_)),
            "the poll began no send"
        );
        let mut closed_alone = Alone::new();
        let mut closed = closed_alone.held();
        let gone = open_stream(&mut closed);
        let _ = closed.event(gone, ProgramEvent::Closed).expect("closed");
        assert!(
            closed.poll_writable(gone, None),
            "a closed link answers at once"
        );
    }

    /// A link with a call of the program's out on it takes no send of another thread's, so it has no
    /// room for one until that call's end is heard, which wakes the task that waits: by the poll
    /// ([`HeldTable::poll_writable`]) and by the wait over a link's sides
    /// ([`HeldTable::wait_link`]) alike. A link that ended answers at once, a call out on it or not.
    /// The CONTROL is a call nobody waited behind, whose end wakes none. Turned red by a link that
    /// answers room its send is then refused (`Link::is_writable`), at which the waiter looks again
    /// and again without sleeping, or by a call whose end wakes no one (`Link::call_ended`).
    #[test]
    fn a_link_with_a_call_out_has_room_once_that_call_ends() {
        let room = LinkInterest {
            input: false,
            room: true,
        };
        for by_poll in [true, false] {
            let mut alone = Alone::new();
            let mut table = alone.held();
            let handle = open_stream(&mut table);
            let (count, waker) = counter();
            let asks = |table: &mut HeldTable<'_>| {
                if by_poll {
                    table.poll_writable(handle, Some(&waker))
                } else {
                    table.wait_link(handle, room, Some(&waker))
                }
            };
            let woken = || count.0.load(Ordering::SeqCst);
            let SendGate::Go(ticket) = table.begin_send(handle, None) else {
                panic!("an open link takes a send");
            };
            assert_eq!(table.begin_send(handle, None), SendGate::Busy);
            assert!(!asks(&mut table), "a send is out ({by_poll})");
            assert_eq!(woken(), 0, "the call is out yet");
            assert_eq!(
                wakes(&mut table, |table| {
                    let (step, effects) = table.send_answered(ticket, 1, ProgramSend::Wrote(1));
                    assert_eq!(step, SendStep::Wrote(1));
                    effects
                }),
                HANDED
            );
            assert_eq!(woken(), 1, "the call's end wakes the waiter ({by_poll})");
            assert!(asks(&mut table), "the call ended");
            let SendGate::Go(ticket) = table.begin_send(handle, None) else {
                panic!("the poll began no send");
            };
            let (step, _) = table.send_answered(ticket, 1, ProgramSend::Wrote(1));
            assert_eq!(step, SendStep::Wrote(1));
            assert_eq!(woken(), 1, "CONTROL: nobody waited behind this call");
            let SendGate::Go(_ticket) = table.begin_send(handle, None) else {
                panic!("an open link takes a send");
            };
            let _ = table.event(handle, ProgramEvent::Closed).expect("closed");
            assert!(asks(&mut table), "the send that follows meets the end");
        }
    }

    #[test]
    fn nothing_written_of_something_offered_is_a_would_block() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let (step, _) = table.send_answered(ticket, 3, ProgramSend::Wrote(0));
        assert_eq!(step, SendStep::Blocked);
        assert_eq!(table.state(handle), Some(AppLinkState::Blocked));
    }

    #[test]
    fn a_writable_between_the_would_block_and_its_answer_is_not_lost() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        // The program's send returns would-block, and before the session records it the
        // program's own thread reports the link writable.
        let _ = table.event(handle, ProgramEvent::Writable).unwrap();
        let (step, _) = table.send_answered(ticket, 5, ProgramSend::WouldBlock);
        assert_eq!(
            step,
            SendStep::Retry,
            "the writable came after the send began"
        );
        assert_eq!(table.state(handle), Some(AppLinkState::Open));
    }

    #[test]
    fn a_program_that_answers_more_than_it_was_given_fails_the_link() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let (step, _) = table.send_answered(ticket, 4, ProgramSend::Wrote(5));
        assert_eq!(step, SendStep::Failed);
        assert_eq!(table.state(handle), Some(AppLinkState::Closed));
    }

    #[test]
    fn a_send_answered_closed_or_failed_closes_the_link() {
        for (answer, step) in [
            (ProgramSend::Closed, SendStep::Closed),
            (ProgramSend::Failed, SendStep::Failed),
        ] {
            let mut alone = Alone::new();
            let mut table = alone.held();
            let handle = open_stream(&mut table);
            let (count, waker) = counter();
            let mut buf = [0u8; 1];
            let _ = table.read_stream(handle, &mut buf, Some(&waker));
            let SendGate::Go(ticket) = table.begin_send(handle, None) else {
                panic!("an open link takes a send");
            };
            let (got, effects) = table.send_answered(ticket, 2, answer);
            assert_eq!(got, step);
            assert_eq!(perform(&mut table, effects).wakes, HANDED);
            assert_eq!(
                count.0.load(Ordering::SeqCst),
                1,
                "the reader hears the close"
            );
            assert_eq!(table.state(handle), Some(AppLinkState::Closed));
            assert_eq!(table.begin_send(handle, None), SendGate::Closed);
        }
    }

    #[test]
    fn a_link_closed_while_its_send_was_out_answers_closed() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        let (step, _) = table.send_answered(ticket, 2, ProgramSend::Wrote(2));
        assert_eq!(step, SendStep::Closed);
    }

    #[test]
    fn close_while_blocked_wakes_the_writer_and_closes_the_program_side() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let (count, waker) = counter();
        let SendGate::Go(ticket) = table.begin_send(handle, Some(&waker)) else {
            panic!("an open link takes a send");
        };
        let _ = table.send_answered(ticket, 8, ProgramSend::WouldBlock);
        let effects = table.release(handle);
        assert_eq!(
            perform(&mut table, effects).close,
            [handle],
            "the program is asked to close it"
        );
        assert_eq!(table.state(handle), Some(AppLinkState::Closing));
        assert!(table.received(handle, b"x", None).is_err());
        let done = table.close_done(handle);
        assert_eq!(perform(&mut table, done).wakes, 1);
        // Woken where its side comes, and by the host as it lets the waker go.
        assert_eq!(count.0.load(Ordering::SeqCst), 2 - HANDED);
        assert_eq!(Arc::strong_count(&count), 2, "the row holds none");
        assert_eq!(table.state(handle), None, "released and closed: forgotten");
    }

    #[test]
    fn a_link_the_program_closed_is_forgotten_when_released_without_closing_it_again() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        let effects = table.release(handle);
        assert!(
            perform(&mut table, effects).close.is_empty(),
            "the program's side is already closed"
        );
        assert_eq!(table.state(handle), None);
    }

    #[test]
    fn releasing_an_opening_link_closes_it_on_the_program() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let _ = table.opened(handle, ProgramOpen::Pending);
        let effects = table.release(handle);
        assert_eq!(perform(&mut table, effects).close, [handle]);
        // The program reporting closed while its close runs closes the link; the row holds the
        // handle until the close returns, so no call of the program's names a freed handle.
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        assert_eq!(table.state(handle), Some(AppLinkState::Refused));
        assert!(table.close_done(handle).is_empty());
        assert_eq!(table.state(handle), None);
    }

    /// An open the session waits on answers the same whenever it looks: a link that came up
    /// answers up after the program said it is gone, and after the session let it go, its end
    /// read then as a closed stream; a link that never came up answers refused, whether the
    /// program refused it, said it is gone first, or the session let it go first and the program
    /// reported it up after. Turned red by an end that turns a link that came up into one that
    /// will not come up, which a session that looks late reads as a refused dial.
    #[test]
    fn an_open_answers_up_for_a_link_that_came_up_whenever_it_is_asked() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let up = open_stream(&mut table);
        let _ = table.event(up, ProgramEvent::Closed).expect("held");
        assert_eq!(table.state(up), Some(AppLinkState::Closed));
        assert_eq!(table.poll_open(up, None), OpenProgress::Open);
        let mut buf = [0u8; 4];
        assert_eq!(table.read_stream(up, &mut buf, None), StreamRead::End);

        let let_go = open_stream(&mut table);
        let _ = table.release(let_go);
        assert_eq!(table.state(let_go), Some(AppLinkState::Closing));
        assert_eq!(table.poll_open(let_go, None), OpenProgress::Open);

        let refused = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let _ = table.opened(refused, ProgramOpen::Refused);
        assert_eq!(table.state(refused), Some(AppLinkState::Refused));
        assert_eq!(
            table.poll_open(refused, None),
            OpenProgress::Closed,
            "CONTROL"
        );

        let withdrawn = table.reserve(AppLinkKind::StreamDial, QUEUE);
        let _ = table.opened(withdrawn, ProgramOpen::Pending);
        let _ = table.release(withdrawn);
        assert_eq!(table.state(withdrawn), Some(AppLinkState::Withdrawing));
        let _ = table
            .event(withdrawn, ProgramEvent::Connected)
            .expect("held");
        assert_eq!(
            table.state(withdrawn),
            Some(AppLinkState::Withdrawing),
            "an up after the session let go is not heard"
        );
        assert_eq!(table.poll_open(withdrawn, None), OpenProgress::Closed);
    }

    #[test]
    fn a_listener_queues_the_streams_the_program_accepts() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, QUEUE);
        // Not listening yet.
        assert_eq!(
            table
                .accepted(listener, "tcp/198.51.100.9:40001")
                .unwrap_err(),
            InboundRefusal::NotOpen
        );
        let _ = table.opened(listener, ProgramOpen::Up);
        let (count, waker) = counter();
        assert_eq!(
            table.next_accepted(listener, Some(&waker), taken_link),
            AcceptRead::Empty
        );
        let (stream, effects) = table.accepted(listener, "tcp/198.51.100.9:40001").unwrap();
        assert_eq!(perform(&mut table, effects).wakes, HANDED);
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert_eq!(table.kind(stream), Some(AppLinkKind::StreamAccepted));
        assert_eq!(table.state(stream), Some(AppLinkState::Open));
        assert_eq!(table.remote(stream), Some("tcp/198.51.100.9:40001"));
        // An accepted stream takes bytes at once.
        let _ = table.received(stream, b"hi", None).unwrap();
        assert_eq!(
            table.next_accepted(listener, None, taken_link),
            AcceptRead::Accepted((stream, String::from("tcp/198.51.100.9:40001")))
        );
        assert_eq!(
            table.next_accepted(listener, None, taken_link),
            AcceptRead::Empty
        );
        // A listener carries no bytes and takes no send.
        assert_eq!(
            table.received(listener, b"x", None).unwrap_err(),
            InboundRefusal::WrongKind
        );
        assert_eq!(table.begin_send(listener, None), SendGate::Closed);
    }

    #[test]
    fn a_datagram_listener_accepts_each_source_as_a_datagram_link() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::DatagramListen, QUEUE);
        let _ = table.opened(listener, ProgramOpen::Up);
        let (link, _) = table.accepted(listener, "udp/198.51.100.7:40000").unwrap();
        assert_eq!(table.kind(link), Some(AppLinkKind::DatagramAccepted));
        let _ = table
            .received(link, b"d", Some("udp/198.51.100.7:40000"))
            .unwrap();
        assert!(matches!(
            table.read_datagram(link, None, |datagram| datagram.to_received()),
            DatagramRead::Datagram(_)
        ));
        // The listener itself carries nothing and sends nothing.
        assert_eq!(
            table.received(listener, b"x", None).unwrap_err(),
            InboundRefusal::WrongKind
        );
        assert_eq!(table.begin_send(listener, None), SendGate::Closed);
    }

    #[test]
    fn only_a_listener_accepts() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let stream = open_stream(&mut table);
        assert_eq!(
            table
                .accepted(stream, "tcp/198.51.100.9:40002")
                .unwrap_err(),
            InboundRefusal::WrongKind
        );
        assert_eq!(
            table.accepted(999, "tcp/198.51.100.9:40002").unwrap_err(),
            InboundRefusal::NoSuchLink
        );
    }

    #[test]
    fn a_released_listener_takes_its_untaken_streams_with_it() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let _ = table.opened(listener, ProgramOpen::Up);
        let (stream, _) = table.accepted(listener, "tcp/198.51.100.9:40003").unwrap();
        let effects = table.release(listener);
        let performed = perform(&mut table, effects);
        assert!(performed.close.contains(&listener));
        assert!(
            performed.close.contains(&stream),
            "the untaken stream is closed too"
        );
        for handle in performed.close {
            let _ = table.close_done(handle);
        }
        assert!(table.is_empty());
    }

    #[test]
    fn a_datagram_is_read_whole_with_the_locator_it_came_from() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::Group, QUEUE);
        let _ = table.opened(handle, ProgramOpen::Up);
        let _ = table
            .received(handle, b"one", Some("udp/198.51.100.4:7447"))
            .unwrap();
        let _ = table
            .received(handle, b"", Some("udp/198.51.100.5:7447"))
            .unwrap();
        // A group's datagram that names no source is refused: the members are told apart by it.
        assert_eq!(
            table.received(handle, b"anon", None).unwrap_err(),
            InboundRefusal::NoSource
        );
        assert_eq!(
            table.read_datagram(handle, None, |datagram| datagram.to_received()),
            DatagramRead::Datagram(Received {
                bytes: b"one".to_vec(),
                source: Some(String::from("udp/198.51.100.4:7447")),
            })
        );
        assert_eq!(
            table.read_datagram(handle, None, |datagram| datagram.to_received()),
            DatagramRead::Datagram(Received {
                bytes: Vec::new(),
                source: Some(String::from("udp/198.51.100.5:7447")),
            }),
            "an empty datagram is a datagram"
        );
        assert_eq!(
            table.read_datagram(handle, None, |datagram| datagram.to_received()),
            DatagramRead::Empty
        );
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        assert_eq!(
            table.read_datagram(handle, None, |datagram| datagram.to_received()),
            DatagramRead::End
        );
    }

    #[test]
    fn a_stream_drops_the_source_the_program_named() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let _ = table
            .received(handle, b"ab", Some("tcp/198.51.100.4:1"))
            .unwrap();
        assert_eq!(table.queued_bytes(handle), 2);
    }

    #[test]
    fn bytes_past_the_bound_are_refused_and_change_nothing() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(handle, b"abcdef", None).unwrap();
        assert_eq!(
            table.received(handle, b"ghi", None).unwrap_err(),
            InboundRefusal::Full
        );
        assert_eq!(
            table.queued_bytes(handle),
            6,
            "nothing of the refused call was taken"
        );
        // What fits is still taken.
        let _ = table.received(handle, b"gh", None).unwrap();
        assert_eq!(table.queued_bytes(handle), 8);
    }

    /// Receive `bytes` into the place lent as `place`, as the program's stack does.
    #[cfg(feature = "app-link-lend")]
    fn receive_into(place: LentPlace, bytes: &[u8]) {
        assert!(bytes.len() <= place.len);
        // SAFETY: the place is lent to this stack alone, for `place.len` bytes.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), place.at.as_ptr(), bytes.len()) };
    }

    /// The bytes a session holds of `handle` where they lie.
    fn held(table: &mut HeldTable<'_>, handle: LinkHandle) -> Vec<u8> {
        match table.hold_stream(handle, None) {
            // SAFETY: the run is held for this reader until it lets go of it.
            StreamHold::Bytes { at, len } => unsafe {
                core::slice::from_raw_parts(at.as_ptr(), len).to_vec()
            },
            StreamHold::Empty | StreamHold::End => Vec::new(),
        }
    }

    /// Bytes received into a lent place are read where they were written, wake the reader and mark
    /// the link, and the place is lent again once they are read. Turned red by a commit that wakes
    /// no one or marks nothing, by a copy between the two, and by a place let go of late.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn bytes_received_into_a_lent_place_are_read_where_they_lie() {
        let mut alone = Alone::new();
        let (mut table, word) = alone.parts();
        let link = open_stream_under(&mut table, Quota::at_most(16));
        let (count, waker) = counter();
        assert_eq!(table.hold_stream(link, Some(&waker)), StreamHold::Empty);
        assert!(!word.marked(link));
        let first = table.lend_place(link).expect("lent");
        assert_eq!(first.len, 16, "all of an empty stream");
        receive_into(first, b"abc");
        let (next, effects) = table.commit_place(link, first.loan, 3);
        assert_eq!(perform(&mut table, effects).wakes, 1);
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert!(word.marked(link), "a step's look finds it");
        let next = next.expect("out").expect("taken").expect("the rest");
        assert_ne!(next.loan, first.loan);
        assert_eq!(next.at.addr().get(), first.at.addr().get() + 3);
        assert_eq!(next.len, 13, "behind what is held");
        assert_eq!(
            table.hold_stream(link, None),
            StreamHold::Bytes {
                at: first.at,
                len: 3
            }
        );
        assert_eq!(held(&mut table, link), b"abc");
        assert_eq!(table.queued_bytes(link), 3, "held bytes are unread");
        assert!(table.let_go_stream(link, 3).0.is_empty());
        assert_eq!(table.queued_bytes(link), 0);
        assert!(!word.marked(link));
        receive_into(next, b"de");
        let (again, _) = table.commit_place(link, next.loan, 2);
        let again = again.expect("out").expect("taken").expect("free");
        assert_eq!(held(&mut table, link), b"de");
        let _ = table.let_go_stream(link, 2).0;
        let _ = table.commit_place(link, again.loan, 0);
        let whole = table.lend_place(link).expect("free");
        assert_eq!((whole.at, whole.len), (first.at, 16), "read, so free");
    }

    /// A commit that finds no place owes one drained, told at the read that frees one, and no
    /// place goes free with the program owed nothing. Turned red by a commit that answers no place
    /// and leaves no mark of it, and by a let go that tells no one.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_commit_that_finds_no_place_is_told_once_one_is_free() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(16));
        let first = table.lend_place(link).unwrap();
        receive_into(first, b"abcdefgh");
        let (second, _) = table.commit_place(link, first.loan, 8);
        let second = second.expect("out").expect("taken").expect("the rest");
        assert_eq!(second.len, 8);
        receive_into(second, b"ijklmnop");
        assert_eq!(table.commit_place(link, second.loan, 8).0, Some(Ok(None)));
        assert_eq!(table.lend_place(link), Err(InboundRefusal::Full));
        assert_eq!(held(&mut table, link), b"abcdefghijklmnop");
        let effects = table.let_go_stream(link, 5).0;
        assert!(effects.is_empty(), "more than half is unread");
        assert_eq!(held(&mut table, link), b"fghijklmnop");
        let effects = table.let_go_stream(link, 3).0;
        assert_eq!(perform(&mut table, effects).drained, [link]);
        let _ = table.drained_done(link);
        assert_eq!(table.lend_place(link).unwrap().at, first.at);
        assert_eq!(held(&mut table, link), b"ijklmnop");
    }

    /// A loan is one at a time, for a stream that is up; the old call is refused beside it and
    /// takes nothing. Turned red by any of the refusals let through.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_place_is_lent_once_and_only_of_a_stream_that_is_up() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream(&mut table);
        let place = table.lend_place(link).unwrap();
        assert_eq!(table.lend_place(link), Err(InboundRefusal::Lent));
        assert_eq!(
            table.received(link, b"x", None).unwrap_err(),
            InboundRefusal::Lent
        );
        let (given_back, effects) = table.commit_place(link, place.loan, 0);
        assert_eq!((given_back, effects.is_empty()), (Some(Ok(None)), true));
        assert!(table.take_drained().is_empty(), "given back, owed nothing");
        let _ = table.received(link, b"x", None).unwrap();

        assert_eq!(table.lend_place(0), Err(InboundRefusal::NoSuchLink));
        let opening = table.reserve(AppLinkKind::StreamDial, QUEUE);
        assert_eq!(table.lend_place(opening), Err(InboundRefusal::NotOpen));
        for kind in [
            AppLinkKind::StreamListen,
            AppLinkKind::DatagramListen,
            AppLinkKind::Datagram,
            AppLinkKind::Group,
        ] {
            let other = table.reserve(kind, QUEUE);
            let _ = table.opened(other, ProgramOpen::Up);
            assert_eq!(table.lend_place(other), Err(InboundRefusal::WrongKind));
        }
        let _ = table.event(link, ProgramEvent::Closed).unwrap();
        assert_eq!(table.lend_place(link), Err(InboundRefusal::Closed));
    }

    /// A commit for another link takes nothing, and the loan it names ends, so its place is lent
    /// again; one of a loan that is not out says so and changes nothing. Turned red by bytes
    /// counted on either link, a loan left out for good, or a commit that names none answered as
    /// one that ended a loan, whose hold its caller would let go of twice.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_commit_that_names_the_wrong_loan_or_link_takes_nothing() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream(&mut table);
        let other = open_stream(&mut table);
        let place = table.lend_place(link).unwrap();
        assert_eq!(
            table.commit_place(link, place.loan + 100, 1),
            (None, Effects::default())
        );
        assert_eq!(
            table.lend_place(link),
            Err(InboundRefusal::Lent),
            "it stands"
        );
        assert_eq!(
            table.commit_place(other, place.loan, 1).0,
            Some(Err(InboundRefusal::Lent))
        );
        assert_eq!(
            table.commit_place(link, place.loan, 1).0,
            None,
            "ended by the commit that named another link"
        );
        assert_eq!(
            (table.queued_bytes(link), table.queued_bytes(other)),
            (0, 0)
        );
        assert_eq!(table.lend_place(link).unwrap().at, place.at);
    }

    /// More bytes than were lent fail the link, the loan ended and nothing taken. Turned red by a
    /// count cut to the place, which would read bytes the stack put elsewhere.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_commit_past_the_place_fails_the_link() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream(&mut table);
        let place = table.lend_place(link).unwrap();
        let (answer, _) = table.commit_place(link, place.loan, place.len + 1);
        assert_eq!(answer, Some(Err(InboundRefusal::TooLarge)));
        assert_eq!(table.queued_bytes(link), 0);
        assert_eq!(table.state(link), Some(AppLinkState::Closed));
        assert_eq!(
            table.end_cause(link),
            Some(crate::link::LostCause::Stated(OVERSTATED))
        );
        #[cfg(feature = "call-cause")]
        assert_eq!(OVERSTATED.kind, crate::link::LinkCauseKind::Overread);
    }

    /// A loan outlives its link's close and its session's storage's withdrawal: the row and the
    /// storage stay until its commit, which gives them back. A place given back is answered as on a
    /// link that is up, bytes for the link that is gone are not taken. Turned red by a row done with
    /// a loan out (`Link::is_done`), whose storage goes back under the stack's receive, and by a
    /// place given back that is refused.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_loan_keeps_its_row_and_the_storage_past_every_close() {
        for (taken, expected) in [(32, Err(InboundRefusal::NoSuchLink)), (0, Ok(None))] {
            let queue = Quota::at_most(64);
            let (mut storage, lent) = lent_storage(1, 0, queue);
            let mut alone = Alone::new();
            let mut table = alone.held();
            let lender = table.lend_rows(lent, || None).expect("lent");
            let link = table
                .reserve_lent(AppLinkKind::StreamDial, queue, lender)
                .expect("a row");
            let _ = table.opened(link, ProgramOpen::Up);
            let place = table.lend_place(link).unwrap();
            let effects = table.release(link);
            assert_eq!(perform(&mut table, effects).close, [link]);
            let _ = table.close_done(link);
            table.withdraw(lender);
            assert_eq!(table.lent_rows(), 1, "the loan's");
            receive_into(place, &[7; 32]);
            let (answer, _) = table.commit_place(link, place.loan, taken);
            assert_eq!(answer, Some(expected));
            assert_eq!(table.lent_rows(), 0);
            assert_eq!(table.state(link), None);
            storage.fill(0);
        }
    }

    /// Where less than a quarter is left behind what is held, the storage's front is lent and the
    /// rest passed over: the bytes there are read once those before the rest are, and the rest is
    /// lent again after. Turned red by a sliver lent, by a reader that reads the bytes passed over,
    /// and by a rest passed over for good.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_sliver_behind_is_passed_over_for_the_front() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(16));
        let front = table.lend_place(link).unwrap();
        receive_into(front, b"abcdefghijklm");
        let (next, _) = table.commit_place(link, front.loan, 13);
        assert_eq!(next, Some(Ok(None)), "three bytes are no quarter");
        assert_eq!(held(&mut table, link).len(), 13);
        let effects = table.let_go_stream(link, 12).0;
        assert_eq!(perform(&mut table, effects).drained, [link]);
        let _ = table.drained_done(link);
        let again = table.lend_place(link).expect("the front");
        assert_eq!((again.at, again.len), (front.at, 12));
        receive_into(again, b"no");
        let (next, _) = table.commit_place(link, again.loan, 2);
        let next = next.expect("out").expect("taken").expect("behind them");
        assert_eq!(next.len, 10);
        let _ = table.commit_place(link, next.loan, 0);
        assert_eq!(held(&mut table, link), b"m");
        let _ = table.let_go_stream(link, 1).0;
        assert_eq!(held(&mut table, link), b"no");
        let rest = table.lend_place(link).expect("behind them");
        assert_eq!(rest.len, 14, "the storage's end is the ring's again");
        let _ = table.commit_place(link, rest.loan, 0);
        let _ = table.let_go_stream(link, 2).0;
        assert_eq!(table.hold_stream(link, None), StreamHold::Empty);
    }

    /// Bytes handed in past the storage's end are held in the two runs they lie in, one after the
    /// other. Turned red by a hold that reaches past the end, or by a second run read first.
    #[test]
    fn bytes_cut_at_the_storages_end_are_held_in_two_runs() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(link, b"abcdef", None).unwrap();
        assert_eq!(held(&mut table, link), b"abcdef");
        let _ = table.received(link, b"gh", None).unwrap();
        let _ = table.let_go_stream(link, 5).0;
        let _ = table.received(link, b"ijk", None).unwrap();
        assert_eq!(table.queued_bytes(link), 6);
        let first = held(&mut table, link);
        let _ = table.let_go_stream(link, first.len()).0;
        let second = held(&mut table, link);
        let _ = table.let_go_stream(link, second.len()).0;
        assert_eq!([first, second].concat(), b"fghijk");
        assert_eq!(table.hold_stream(link, None), StreamHold::Empty);
    }

    /// The bytes a session holds outlive the link it lets go of meanwhile, from the callback that
    /// was handed them, and the row goes when it lets go of them. Turned red by a row done under a
    /// reader.
    #[test]
    fn held_bytes_outlive_the_link_let_go_of_under_them() {
        let queue = Quota::at_most(64);
        let (_storage, lent) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(lent, || None).expect("lent");
        let link = table
            .reserve_lent(AppLinkKind::StreamDial, queue, lender)
            .expect("a row");
        let _ = table.opened(link, ProgramOpen::Up);
        let _ = table.received(link, b"payload", None).unwrap();
        assert_eq!(held(&mut table, link), b"payload");
        let _ = table.release(link);
        let _ = table.close_done(link);
        table.withdraw(lender);
        assert_eq!(table.lent_rows(), 1, "the reader's");
        let _ = table.let_go_stream(link, 7).0;
        assert_eq!(table.lent_rows(), 0);
    }

    /// What a session holds stays as it was while the program hands more in, which lands behind it,
    /// and is read next. Turned red by a push at the held bytes, by a hold that consumes them, and
    /// by a let go that consumes what came since.
    #[test]
    fn what_a_session_holds_stays_while_more_is_handed_in() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(link, b"abcd", None).unwrap();
        let StreamHold::Bytes { at, len } = table.hold_stream(link, None) else {
            panic!("bytes lie there");
        };
        assert_eq!(len, 4);
        let _ = table.received(link, b"efgh", None).unwrap();
        assert_eq!(table.queued_bytes(link), 8, "held bytes are unread");
        // SAFETY: the run is held for this reader until it lets go of it.
        assert_eq!(
            unsafe { core::slice::from_raw_parts(at.as_ptr(), len) },
            b"abcd"
        );
        let (due, more) = table.let_go_stream(link, 4);
        assert!(due.is_empty());
        assert!(more, "what came in beside the hold");
        assert_eq!(held(&mut table, link), b"efgh");
        assert!(!table.let_go_stream(link, 4).1, "read to the last byte");
        assert_eq!(table.hold_stream(link, None), StreamHold::Empty);
        assert_eq!(table.queued_bytes(link), 0);
    }

    /// A let go tells of a link's end as of input, so its reader comes back for it, whether the row
    /// stands yet or went with the end. Turned red by a let go that says nothing is left of a link
    /// that is gone (`Link::lower_if_read`), and by one that says so of a handle no row has.
    #[test]
    fn a_let_go_of_a_link_that_ended_says_more_is_to_be_read() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(link, b"abcd", None).unwrap();
        assert_eq!(held(&mut table, link), b"abcd");
        let _ = table.event(link, ProgramEvent::Closed);
        assert!(table.let_go_stream(link, 4).1, "its end is unread");
        assert_eq!(table.hold_stream(link, None), StreamHold::End);
        assert!(table.let_go_stream(0, 0).1, "no link");
    }

    /// Bytes held count against the bound until they are let go of: a call refused beside them is
    /// owed one drained, told by the let go that reads the queue down to half. Turned red by room
    /// made as the bytes are held, which a push would write over, and by a let go that tells no one.
    #[test]
    fn a_call_refused_beside_held_bytes_is_told_as_they_are_let_go_of() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(link, b"abcdefgh", None).unwrap();
        assert_eq!(held(&mut table, link), b"abcdefgh");
        assert_eq!(
            table.received(link, b"i", None).unwrap_err(),
            InboundRefusal::Full
        );
        let effects = table.let_go_stream(link, 3).0;
        assert!(effects.is_empty(), "five are unread");
        assert_eq!(held(&mut table, link), b"defgh");
        let effects = table.let_go_stream(link, 1).0;
        assert_eq!(perform(&mut table, effects).drained, [link]);
        let _ = table.drained_done(link);
        let _ = table.received(link, b"ijkl", None).unwrap();
        assert_eq!(held(&mut table, link), b"efgh", "to the storage's end");
        let _ = table.let_go_stream(link, 4).0;
        assert_eq!(held(&mut table, link), b"ijkl", "and from its front");
    }

    /// A stream with no bound grows as it did, and is not read where it lies, as its queue moves.
    /// Turned red by a hold of a queue that a later push may move.
    #[cfg(not(feature = "app-link-lend"))]
    #[test]
    fn a_stream_with_no_bound_is_not_read_where_it_lies() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::UNBOUNDED);
        assert!(!table.reads_in_place(link));
        for _ in 0..3 {
            let _ = table.received(link, &[7; 1000], None).unwrap();
        }
        let mut buf = [0u8; 4000];
        assert_eq!(
            table.read_stream(link, &mut buf, None),
            StreamRead::Bytes(3000)
        );
        let bounded = open_stream_under(&mut table, Quota::at_most(8));
        assert!(table.reads_in_place(bounded), "CONTROL");
        let datagrams = table.reserve(AppLinkKind::Datagram, QUEUE);
        assert!(!table.reads_in_place(datagrams));
        assert!(!table.reads_in_place(0), "no link");
    }

    /// A stream with no bound holds two of the longest batch and no more. Turned red by a storage
    /// that grows under a run lent of it.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_stream_with_no_bound_does_not_grow() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let link = open_stream_under(&mut table, Quota::UNBOUNDED);
        assert_eq!(table.lend_place(link).unwrap().len, UNBOUNDED_STREAM);
        let link = open_stream_under(&mut table, Quota::UNBOUNDED);
        let whole = alloc::vec![1u8; UNBOUNDED_STREAM];
        let _ = table.received(link, &whole, None).unwrap();
        assert_eq!(
            table.received(link, b"x", None).unwrap_err(),
            InboundRefusal::Full
        );
        let past = alloc::vec![1u8; whole.len() + 1];
        assert_eq!(
            table.received(link, &past, None).unwrap_err(),
            InboundRefusal::TooLarge
        );
    }

    #[test]
    fn a_refused_program_is_told_once_the_queue_is_read_down_to_half() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(handle, b"abcdefgh", None).unwrap();
        assert!(table.received(handle, b"i", None).is_err());
        let mut buf = [0u8; 3];
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(3)
        );
        assert!(
            drained(&mut table).is_empty(),
            "five bytes still queued: above half the bound"
        );
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(3)
        );
        assert_eq!(drained(&mut table), [handle], "two queued: at most half");
        assert!(drained(&mut table).is_empty(), "told once");
        // The retry is taken.
        let _ = table.received(handle, b"i", None).unwrap();
        assert_eq!(table.queued_bytes(handle), 3);
    }

    #[test]
    fn a_link_never_refused_is_never_reported_drained() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(handle, b"abc", None).unwrap();
        let mut buf = [0u8; 8];
        let _ = table.read_stream(handle, &mut buf, None);
        assert!(drained(&mut table).is_empty());
    }

    #[test]
    fn a_datagram_up_to_the_bound_is_taken_and_one_past_it_is_too_large() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve(AppLinkKind::Datagram, Quota::at_most(4));
        let _ = table.opened(handle, ProgramOpen::Up);
        assert_eq!(
            table.received(handle, b"longer", None).unwrap_err(),
            InboundRefusal::TooLarge,
            "no queue of this link could take it"
        );
        let _ = table
            .received(handle, b"four", Some("udp/198.51.100.4:7447"))
            .unwrap();
        assert_eq!(
            table.received(handle, b"x", None).unwrap_err(),
            InboundRefusal::Full
        );
        assert!(matches!(
            table.read_datagram(handle, None, |datagram| datagram.to_received()),
            DatagramRead::Datagram(_)
        ));
        assert_eq!(drained(&mut table), [handle]);
    }
    #[test]
    fn each_link_is_held_to_the_bound_it_was_opened_with() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let narrow = open_stream_under(&mut table, Quota::at_most(4));
        let wide = open_stream_under(&mut table, Quota::at_most(8));
        let _ = table.received(narrow, b"abc", None).unwrap();
        let _ = table.received(wide, b"abc", None).unwrap();
        assert_eq!(
            table.received(narrow, b"de", None).unwrap_err(),
            InboundRefusal::Full
        );
        let _ = table.received(wide, b"de", None).unwrap();
        assert_eq!(table.queued_bytes(narrow), 3, "the refusal took nothing");
        assert_eq!(table.queued_bytes(wide), 5);
    }

    #[test]
    fn an_accepted_link_keeps_the_bound_of_its_listener() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, Quota::at_most(4));
        let _ = table.opened(listener, ProgramOpen::Up);
        let (stream, _) = table.accepted(listener, "tcp/198.51.100.9:40004").unwrap();
        let _ = table.received(stream, b"abcd", None).unwrap();
        assert_eq!(
            table.received(stream, b"e", None).unwrap_err(),
            InboundRefusal::Full
        );
        assert_eq!(table.queued_bytes(stream), 4);
    }

    /// A link of no bound takes every byte, in a build whose storage grows; a fixed build
    /// (`bounded-heapless`) sizes a link's storage by `APP_LINK_QUEUE_BYTES` when the session opens,
    /// so no bound is a value its limit refuses to select, and no such link is opened. Turned red by
    /// a fixed build that lets a session state no bound, whose receive queue would grow after open.
    #[test]
    fn a_link_with_no_bound_takes_every_byte_where_storage_grows() {
        let mut limits = crate::limits::SessionLimits::defaults();
        let unbounded = limits.select_app_link_queue_bytes(Quota::UNBOUNDED);
        if crate::bounded::ENFORCES_CAPACITY {
            assert!(unbounded.is_err(), "a fixed build holds no unbounded link");
            return;
        }
        if <crate::limits::AppLinkQueueBytes as crate::limit_binding::LimitSpec>::HELD == 1 {
            assert!(unbounded.is_ok(), "a growable build may state no bound");
        }
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::UNBOUNDED);
        for _ in 0..4 {
            let _ = table.received(handle, &[0u8; 1024], None).unwrap();
        }
        assert_eq!(table.queued_bytes(handle), 4096);
    }

    #[test]
    fn a_link_of_no_bytes_holds_one_byte_at_a_time() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(0));
        assert_eq!(
            table.received(handle, b"ab", None).unwrap_err(),
            InboundRefusal::TooLarge
        );
        let _ = table.received(handle, b"a", None).unwrap();
        assert_eq!(
            table.received(handle, b"c", None).unwrap_err(),
            InboundRefusal::Full
        );
    }

    /// A datagram link opened under `queue`, up.
    fn open_datagram_under(table: &mut HeldTable<'_>, queue: Quota) -> LinkHandle {
        let handle = table.reserve(AppLinkKind::Datagram, queue);
        let _ = table.opened(handle, ProgramOpen::Up);
        handle
    }

    /// `len` bytes that differ from their neighbours, so a run read from the wrong place shows.
    fn pattern(len: usize, seed: u8) -> Vec<u8> {
        (0..len).map(|at| (at as u8).wrapping_add(seed)).collect()
    }

    #[test]
    fn datagrams_are_read_whole_where_the_queue_wraps() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_datagram_under(&mut table, Quota::at_most(60_000));
        let source = Some("udp/198.51.100.4:7447");
        let read = |table: &mut HeldTable<'_>| {
            table.read_datagram(handle, None, |datagram| datagram.to_received())
        };
        // Two held at a time, so each one queued after the first lands where the last left off
        // and the storage, a little over one widest datagram, wraps under them.
        let mut held = alloc::collections::VecDeque::new();
        for seed in 0..6u8 {
            let datagram = pattern(25_000, seed);
            let _ = table.received(handle, &datagram, source).unwrap();
            held.push_back(datagram);
            if held.len() == 2 {
                let oldest = held.pop_front().unwrap();
                assert_eq!(
                    read(&mut table),
                    DatagramRead::Datagram(Received {
                        bytes: oldest,
                        source: source.map(String::from),
                    }),
                    "datagram {seed}"
                );
            }
        }
        let last = held.pop_front().unwrap();
        assert_eq!(
            read(&mut table),
            DatagramRead::Datagram(Received {
                bytes: last,
                source: source.map(String::from),
            })
        );
        assert_eq!(table.queued_bytes(handle), 0);
    }

    #[test]
    fn stream_bytes_are_read_in_order_where_the_queue_wraps() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(60_000));
        let first = pattern(40_000, 1);
        let second = pattern(40_000, 2);
        let _ = table.received(handle, &first, None).unwrap();
        let mut buf = alloc::vec![0u8; 30_000];
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(30_000)
        );
        assert_eq!(buf[..], first[..30_000]);
        // Ten thousand bytes still held near the middle: the next forty thousand wrap.
        let _ = table.received(handle, &second, None).unwrap();
        let mut rest = alloc::vec![0u8; 50_000];
        assert_eq!(
            table.read_stream(handle, &mut rest, None),
            StreamRead::Bytes(50_000)
        );
        assert_eq!(rest[..10_000], first[30_000..]);
        assert_eq!(rest[10_000..], second[..]);
        assert_eq!(table.queued_bytes(handle), 0);
    }

    #[test]
    fn a_ring_moves_bytes_in_order_wherever_its_end_cuts_them() {
        const ROOM: usize = 5;
        for head in 0..ROOM {
            for (held, more, most) in (0..=ROOM)
                .flat_map(|held| (0..=ROOM - held).map(move |more| (held, more)))
                .flat_map(|(held, more)| (0..=ROOM + 1).map(move |most| (held, more, most)))
            {
                let case = alloc::format!("head {head}, {held} held, {more} more, {most} read");
                let mut ring = RxRing::with_capacity(ROOM).expect("room");
                ring.head = head;
                let bytes = pattern(held + more, 1);
                ring.push(&bytes[..held]);
                ring.push(&bytes[held..]);
                assert_eq!(ring.len, held + more, "{case}");
                let mut out = [0u8; ROOM + 1];
                let first = ring.take_into(&mut out[..most]);
                assert_eq!(first, most.min(held + more), "{case}");
                assert_eq!(out[..first], bytes[..first], "{case}");
                // What the first read left, and a byte the reads never reach.
                let mut rest = [0xEEu8; ROOM + 1];
                let left = ring.take_into(&mut rest);
                assert_eq!(first + left, held + more, "{case}");
                assert_eq!(rest[..left], bytes[first..], "{case}");
                assert!(rest[left..].iter().all(|byte| *byte == 0xEE), "{case}");
                assert!(ring.is_empty(), "{case}");
            }
        }
    }

    /// Whatever loans, reads and calls came before, in any order, the run lent lies behind what is
    /// held and over none of it, what is held keeps its order, and a ring that holds half of its
    /// bound or less lends a quarter of it: every state a small storage reaches is looked at, held
    /// to all of it and to less. Turned red by a rest passed over that is not taken back or is taken
    /// back early, by a ring that starts over under a loan, and by a run lent short of a quarter.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_run_lent_lies_behind_what_is_held_after_any_calls() {
        const ROOM: usize = 9;
        /// Head, length and end of a ring, and where its loan is and how long.
        type Seen = (usize, usize, usize, Option<(usize, usize)>);
        fn made((head, len, end, loan): Seen) -> RxRing {
            let mut ring = RxRing::with_capacity(ROOM).expect("room");
            (ring.head, ring.len, ring.end) = (head, len, end);
            if let Some((_, len)) = loan {
                ring.loan = Loan { id: 7, len };
            }
            ring
        }
        /// Where each byte held lies, the oldest first.
        fn held(ring: &RxRing) -> Vec<usize> {
            (0..ring.len).map(|n| ring.around(n)).collect()
        }
        for most in [ROOM, ROOM - 2] {
            let least = (most / 4).max(1);
            let mut reached = alloc::collections::BTreeSet::new();
            let mut left = alloc::vec![(0, 0, ROOM, None)];
            while let Some(at) = left.pop() {
                if !reached.insert(at) {
                    continue;
                }
                let ring = made(at);
                let lies = held(&ring);
                assert!(ring.len <= most && ring.end <= ROOM, "{at:?}");
                assert!(lies.iter().all(|place| *place < ring.end), "{at:?}");
                let mut once = lies.clone();
                once.sort_unstable();
                once.dedup();
                assert_eq!(once.len(), ring.len, "each its own place: {at:?}");
                if let Some((from, len)) = at.3 {
                    assert_eq!(ring.behind().0, from, "{at:?}");
                    assert!(from + len <= ROOM, "{at:?}");
                    assert!(lies.iter().all(|n| !(from..from + len).contains(n)));
                    for taken in 0..=len {
                        let mut ring = made(at);
                        assert!(ring.end_loan(taken));
                        let mut then = lies.clone();
                        then.extend(from..from + taken);
                        assert_eq!(held(&ring), then, "{at:?} took {taken}");
                        left.push((ring.head, ring.len, ring.end, None));
                    }
                    let mut ring = made(at);
                    assert!(!ring.end_loan(len + 1));
                    assert_eq!((ring.len, ring.is_lent()), (lies.len(), false));
                } else {
                    let mut ring = made(at);
                    let room = (most - ring.len).min(ring.free());
                    let base = ring.buf.base().addr();
                    let lent = ring.lend(7, least, room);
                    assert!(lent.is_some() || ring.len > most / 2, "{at:?}");
                    if let Some(lent) = lent {
                        assert!(lent.len >= least, "{at:?}");
                        let from = lent.at.addr().get() - base;
                        left.push((ring.head, ring.len, ring.end, Some((from, lent.len))));
                    }
                    for n in 0..=room {
                        let mut ring = made(at);
                        ring.append(&[7; ROOM][..n]);
                        assert_eq!(held(&ring)[..lies.len()], lies[..], "{at:?}");
                        assert_eq!(ring.len, lies.len() + n);
                        left.push((ring.head, ring.len, ring.end, None));
                    }
                }
                for n in 0..=lies.len() {
                    let mut ring = made(at);
                    ring.consume(n);
                    assert_eq!(held(&ring), lies[n..], "{at:?} let go of {n}");
                    left.push((ring.head, ring.len, ring.end, at.3));
                }
            }
            assert!(reached.len() > 100, "CONTROL: {} states", reached.len());
        }
    }

    #[test]
    fn a_ring_of_no_storage_moves_nothing() {
        let mut ring = RxRing::of_none();
        ring.push(b"");
        let mut out = [7u8; 2];
        assert_eq!(ring.take_into(&mut out), 0);
        assert_eq!(out, [7, 7]);
        assert_eq!((ring.head, ring.len), (0, 0));
    }

    #[test]
    fn two_runs_are_copied_in_order_as_far_as_the_buffer_reaches() {
        let (first, second) = (b"abcd".as_slice(), b"efg".as_slice());
        // Past both runs, at their seam, inside the first, and an empty buffer.
        for (room, copied) in [(9, 7), (7, 7), (4, 4), (6, 6), (2, 2), (0, 0)] {
            let mut out = alloc::vec![0u8; room];
            assert_eq!(copy_runs(&mut out, first, second), copied, "room {room}");
            assert_eq!(out[..copied], b"abcdefg"[..copied], "room {room}");
            assert!(out[copied..].iter().all(|byte| *byte == 0), "room {room}");
        }
        // One run empty: the other is the whole of it.
        let mut out = [0u8; 5];
        assert_eq!(copy_runs(&mut out, b"", second), 3);
        assert_eq!(out, *b"efg\0\0");
        assert_eq!(copy_runs(&mut out, first, b""), 4);
        assert_eq!(out, *b"abcd\0");
    }

    #[test]
    fn a_stream_read_short_of_the_wrap_leaves_the_rest_in_order() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(16));
        let older = pattern(12, 0);
        let _ = table.received(handle, &older, None).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(
            table.read_stream(handle, &mut buf, None),
            StreamRead::Bytes(8)
        );
        // Four held at the storage's end; the next ten lie four after them and six from its
        // front.
        let newer = pattern(10, 40);
        let _ = table.received(handle, &newer, None).unwrap();
        let whole: Vec<u8> = older[8..].iter().chain(&newer).copied().collect();
        let mut part = [0u8; 3];
        assert_eq!(
            table.read_stream(handle, &mut part, None),
            StreamRead::Bytes(3)
        );
        assert_eq!(part[..], whole[..3]);
        // Five before the end and two from the front, the buffer full before the second run is.
        let mut across = [0u8; 7];
        assert_eq!(
            table.read_stream(handle, &mut across, None),
            StreamRead::Bytes(7)
        );
        assert_eq!(across[..], whole[3..10]);
        let mut rest = [0u8; 8];
        assert_eq!(
            table.read_stream(handle, &mut rest, None),
            StreamRead::Bytes(4)
        );
        assert_eq!(rest[..4], whole[10..]);
        assert_eq!(table.queued_bytes(handle), 0);
    }

    #[test]
    fn a_datagram_is_copied_cut_to_the_buffer() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_datagram_under(&mut table, QUEUE);
        let _ = table.received(handle, b"abcdef", None).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(
            table.read_datagram(handle, None, |datagram| {
                let source = datagram.source().map(String::from);
                (datagram.len(), datagram.copy_to(&mut buf), source)
            }),
            DatagramRead::Datagram((6, 4, None))
        );
        assert_eq!(&buf, b"abcd");
        assert_eq!(
            table.queued_bytes(handle),
            0,
            "the whole datagram was let go"
        );
    }

    #[test]
    fn an_empty_locator_is_read_back_as_named() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_datagram_under(&mut table, QUEUE);
        let _ = table.received(handle, b"x", Some("")).unwrap();
        assert_eq!(
            table.read_datagram(handle, None, |datagram| datagram.to_received()),
            DatagramRead::Datagram(Received {
                bytes: b"x".to_vec(),
                source: Some(String::new()),
            })
        );
    }

    #[test]
    fn what_no_storage_could_hold_is_refused_as_too_large() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let datagrams = open_datagram_under(&mut table, QUEUE);
        assert_eq!(
            table
                .received(datagrams, &alloc::vec![0u8; DATAGRAM_MAX + 1], None)
                .unwrap_err(),
            InboundRefusal::TooLarge
        );
        let long = "u".repeat(SOURCE_MAX + 1);
        assert_eq!(
            table
                .received(datagrams, b"x", Some(long.as_str()))
                .unwrap_err(),
            InboundRefusal::TooLarge
        );
        // At the edges both are taken.
        let edge = "u".repeat(SOURCE_MAX);
        let _ = table
            .received(
                datagrams,
                &alloc::vec![0u8; DATAGRAM_MAX],
                Some(edge.as_str()),
            )
            .unwrap();
        let stream = open_stream_under(&mut table, Quota::at_most(4));
        assert_eq!(
            table.received(stream, b"fives", None).unwrap_err(),
            InboundRefusal::TooLarge
        );
        assert_eq!(table.queued_bytes(stream), 0, "nothing of it was taken");
        let _ = table.received(stream, b"four", None).unwrap();
        // A link with no bound grows to what it is handed.
        let open = open_stream_under(&mut table, Quota::UNBOUNDED);
        let _ = table
            .received(open, &alloc::vec![0u8; 2 * DATAGRAM_MAX], None)
            .unwrap();
        assert_eq!(table.queued_bytes(open), 2 * DATAGRAM_MAX);
    }

    #[test]
    fn a_queue_whose_storage_is_full_refuses_under_the_bound_and_says_when_it_drains() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let bound = 2 * DATAGRAM_MAX;
        let handle = open_datagram_under(&mut table, Quota::at_most(bound));
        let source = "s".repeat(SOURCE_MAX);
        let mut taken = 0;
        while table.received(handle, b"d", Some(source.as_str())).is_ok() {
            taken += 1;
        }
        assert_eq!(
            taken,
            (bound + RECORD_HEAD + SOURCE_MAX) / (RECORD_HEAD + SOURCE_MAX + 1),
            "each datagram's head and locator take storage the bound does not count"
        );
        assert!(table.queued_bytes(handle) < bound / 2);
        assert_eq!(
            table
                .received(handle, b"d", Some(source.as_str()))
                .unwrap_err(),
            InboundRefusal::Full
        );
        assert!(matches!(
            table.read_datagram(handle, None, |_| ()),
            DatagramRead::Datagram(())
        ));
        assert_eq!(drained(&mut table), [handle]);
        let _ = table.received(handle, b"d", Some(source.as_str())).unwrap();
    }

    #[test]
    fn a_stream_link_lends_no_datagram() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let _ = table.received(handle, b"ab", None).unwrap();
        assert!(matches!(
            table.read_datagram(handle, None, |_| ()),
            DatagramRead::End
        ));
        assert_eq!(table.queued_bytes(handle), 2, "the stream's bytes stay");
    }

    /// A task due to be woken is due once: its second waker is let go of where it is kept. Where a
    /// thread of the program's may be the one that keeps it ([`WAKES_IN_PLACE`]) nothing is let go
    /// of there, and both are the host's to.
    #[test]
    fn a_task_due_to_be_woken_is_woken_once_however_many_wait() {
        let times = 2 - HANDED;
        let mut wakes = Wakes::default();
        let counters: Vec<_> = (0..5).map(|_| counter()).collect();
        for (count, waker) in &counters {
            wakes.push(waker.clone());
            // The same task again.
            wakes.push(waker.clone());
            assert_eq!(Arc::strong_count(count), 2 + times);
        }
        let mut woken = 0;
        while let Some(waker) = wakes.pop() {
            waker.wake();
            woken += 1;
        }
        assert_eq!(
            woken,
            5 * times,
            "past one link's three the rest are kept too"
        );
        for (count, _) in &counters {
            assert_eq!(count.0.load(Ordering::SeqCst), times);
            assert_eq!(Arc::strong_count(count), 2, "none is left");
        }
    }

    /// The rows the table holds, free or not, the lent ones no link has taken among them.
    fn rows(table: &AppLinkTable) -> usize {
        table.lent_rows() + table.rows.heap_len()
    }

    /// A row written in its place over memory that held other bytes is a free row of a new link,
    /// over the storage it was handed: no field keeps what the memory held.
    #[test]
    fn a_row_written_in_its_place_is_a_free_row_of_a_new_link() {
        let mut place = core::mem::MaybeUninit::<Row>::uninit();
        // SAFETY: the place's bytes, none of them a live value.
        unsafe {
            place
                .as_mut_ptr()
                .cast::<u8>()
                .write_bytes(0xA5, core::mem::size_of::<Row>());
        }
        // SAFETY: the place is a `Row`'s, valid for writes, holding no live value.
        unsafe { Row::write_over(place.as_mut_ptr(), RxRing::with_capacity(48).expect("room")) };
        // SAFETY: written whole above.
        let row = unsafe { place.assume_init() };
        assert_eq!(row.handle, 0, "the row is free");
        let link = &row.link;
        assert_eq!(link.kind, AppLinkKind::StreamDial);
        assert_eq!(link.rx.capacity(), 48, "over the storage it was handed");
        assert!(link.rx.is_empty());
        assert_eq!(
            (link.queued, link.accepted_by, link.accepted_order),
            (0, 0, 0)
        );
        assert_eq!(link.remote.as_str(), "");
        assert!(!link.remote_named);
        assert!(link.reader.is_none() && link.writer.is_none() && link.opener.is_none());
        assert!(!link.writable_since_send && !link.released && !link.refused_full);
        assert_eq!(link.calls_out, 0);
        assert_eq!(link.calls_at, CallsAt::NOBODY);
        assert_eq!((link.caller, link.driven), (0, false));
        assert_eq!(link.queue, Quota::at_most(0));
        assert!(!link.close_due && !link.drained_due);
        assert!(link.wake_due.held.iter().all(Option::is_none) && link.wake_due.spill.is_empty());
        assert!(link.cause.is_none() && link.ended.is_none());
        assert!(link.aimed_at.is_empty() && link.iface.is_empty());
        assert!(link.rows_of.is_none());
    }

    /// A lent row of queues is written over its queue in the storage, and a row of no queue
    /// over none.
    #[test]
    fn a_lent_row_is_written_over_its_queue_or_none() {
        let queue = Quota::at_most(64);
        let (_span, lent) = TestSpan::lend(1, 1, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(lent, || None).expect("a tag");
        let bytes = |table: &AppLinkTable, link| table.link(link).map(|link| link.rx.capacity());
        let bare = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .expect("the row of no queue");
        assert_eq!(bytes(&table, bare), Some(0), "a row of no queue holds none");
        let queued = table
            .reserve_lent(AppLinkKind::StreamDial, queue, lender)
            .expect("the row of a queue");
        assert_eq!(bytes(&table, queued), Some(LentQueues::row_bytes(queue)));
        assert!(on_lent_storage(&table, queued), "in the storage");
    }

    /// What a test's storage stands by: a count of the keeps given back, which goes up as this
    /// one is.
    struct Keep(Arc<AtomicUsize>);

    impl KeepsStorage for Keep {
        fn into_word(self) -> Option<NonNull<()>> {
            NonNull::new(Arc::into_raw(self.0).cast_mut().cast())
        }

        unsafe fn let_go(word: NonNull<()>) {
            // SAFETY: the word is the count `into_word` handed over, given back once.
            let gone = unsafe { Arc::from_raw(word.as_ptr().cast::<AtomicUsize>()) };
            gone.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Storage for `rows` rows of queues held to `queue` and `bare` of none, and the lend of it.
    fn lent_storage(rows: usize, bare: usize, queue: Quota) -> (TestSpan, LentQueues) {
        TestSpan::lend(rows, bare, queue)
    }

    /// Whether the link `handle` reads and holds its bytes in storage a session lent.
    fn on_lent_storage(table: &AppLinkTable, handle: LinkHandle) -> bool {
        table
            .link(handle)
            .is_some_and(|link| matches!(link.rx.buf, Store::Lent { .. }))
    }

    /// A table told the rows of a session's links and ports at its open takes their room once:
    /// neither the lent rows of the session's links, group and listener, nor the links accepted
    /// on the listener grow it, and once the session's rows leave with its last link, a session
    /// opened again over it takes the room that was there. A table told no row takes no room.
    /// Turned red by a count that takes no room (`AppLinkTable::count_rows` reserving nothing),
    /// one that leaves the ports out, which the listener's row then grows past, or a run that
    /// stays past its last link.
    #[test]
    fn rows_counted_at_the_open_take_their_room_once() {
        let mut idle_alone = Alone::new();
        let mut idle = idle_alone.held();
        idle.count_rows(0, 0);
        assert_eq!(idle.room(), 0, "no row counted, no room taken");

        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(3, 1, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        table.count_rows(2, 2);
        let room = table.room();
        assert!(room >= 4, "room for two links and two ports: {room}");
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .unwrap();
        let group = table
            .reserve_lent(AppLinkKind::Group, queue, lender)
            .unwrap();
        let _ = table.opened(listener, ProgramOpen::Up);
        let (first, _) = table.accepted(listener, "tcp/198.51.100.9:40005").unwrap();
        let (second, _) = table.accepted(listener, "tcp/198.51.100.9:40006").unwrap();
        assert_eq!(
            rows(&table),
            4,
            "CONTROL: two links and two ports, a row each"
        );
        assert_eq!(table.room(), room, "no row of them grew the table");
        for link in [first, second] {
            let effects = table.release(link);
            let _ = perform(&mut table, effects);
            let _ = table.close_done(link);
        }
        table.withdraw(lender);
        assert_eq!(rows(&table), 4, "the listener and the group keep the run");
        for link in [listener, group] {
            let effects = table.release(link);
            let _ = perform(&mut table, effects);
            let _ = table.close_done(link);
        }
        assert_eq!(rows(&table), 0, "the run left with its last link");
        table.count_rows(2, 0);
        assert_eq!(
            table.room(),
            room,
            "a session opened again takes the room the rows given back left"
        );
    }

    /// The rows a session lent are taken by its dial, by the link the program accepts on its
    /// listener and by its group, each reading its bytes in the lent storage, and kept for the
    /// session's next link; the listener takes the lent row of no queue. None of them takes a row
    /// of the heap. Turned red by a lent link that allocates its row (`reserve_lent` falling back
    /// to `reserve`, or `Rows::lend` laying the rows in the heap), a listener that takes a row
    /// of queues, or a link whose bytes land elsewhere than the lent storage.
    #[test]
    fn a_lent_row_is_taken_by_a_dial_an_accept_and_a_group_and_kept_for_the_next() {
        let queue = Quota::at_most(64);
        let (storage, queues) = lent_storage(3, 1, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        assert_eq!(rows(&table), 4);
        assert!(table.is_empty(), "a lent row holds no link");
        let dial = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let group = table
            .reserve_lent(AppLinkKind::Group, queue, lender)
            .unwrap();
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .unwrap();
        assert_eq!(rows(&table), 4, "the listener takes the row of no queue");
        let _ = table.opened(listener, ProgramOpen::Up);
        let (accepted, _) = table.accepted(listener, "tcp/198.51.100.9:40005").unwrap();
        assert_eq!(rows(&table), 4, "the accepted link takes the last lent row");
        assert_eq!(table.room(), 0, "no row of the heap is taken");
        assert_eq!(table.remote(accepted), Some("tcp/198.51.100.9:40005"));
        for link in [dial, group, accepted] {
            assert!(
                on_lent_storage(&table, link),
                "link {link} is on lent storage"
            );
        }
        assert!(
            !on_lent_storage(&table, listener),
            "the listener's row holds no queue"
        );
        // The accepted link's storage holds the whole bound, in the lent storage.
        let _ = table.opened(dial, ProgramOpen::Up);
        let _ = table.received(accepted, &[7u8; 64], None).unwrap();
        assert_eq!(
            storage.queues().iter().filter(|&&byte| byte == 7).count(),
            64,
            "the bytes handed in lie in the storage the session lent"
        );
        for link in [dial, accepted] {
            let effects = table.release(link);
            let _ = perform(&mut table, effects);
            let _ = table.close_done(link);
        }
        assert_eq!(table.len(), 2, "the listener and the group are left");
        let again = table
            .reserve_lent(AppLinkKind::Datagram, queue, lender)
            .unwrap();
        assert!(
            again > accepted,
            "a handle is never reused, though its row is"
        );
        assert_eq!(rows(&table), 4);
        assert_eq!(
            table.queued_bytes(again),
            0,
            "nothing of the row's last link is left"
        );
        assert!(on_lent_storage(&table, again));
        assert_eq!(table.room(), 0, "still no row of the heap");
    }

    /// A session that lent its rows takes none past them: with every one holding a link, a dial,
    /// a listener and an accept are refused with nothing taken and no row grown, until a link of
    /// the session closes. Turned red by a lent session's link that allocates a row when its own
    /// are taken.
    #[test]
    fn a_session_that_lent_rows_takes_no_row_past_them() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(1, 1, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .unwrap();
        let _ = table.opened(listener, ProgramOpen::Up);
        let dial = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let held = rows(&table);
        assert_eq!(
            table.reserve_open_lent(AppLinkKind::StreamDial, queue, lender),
            None,
            "no row left to dial in"
        );
        assert_eq!(
            table.reserve_lent(AppLinkKind::StreamListen, queue, lender),
            None,
            "no row left to listen in"
        );
        assert_eq!(
            table.accepted(listener, "tcp/198.51.100.9:40005"),
            Err(InboundRefusal::NoRoom),
            "no row left to accept in"
        );
        assert_eq!(rows(&table), held, "a refusal takes no row");
        assert_eq!(table.room(), 0, "nor a row of the heap");
        assert_eq!(table.len(), 2, "the listener and the dial alone");
        let _ = table.opened(dial, ProgramOpen::Up);
        let effects = table.release(dial);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(dial);
        let (accepted, _) = table.accepted(listener, "tcp/198.51.100.9:40006").unwrap();
        assert!(
            on_lent_storage(&table, accepted),
            "the freed row is taken again"
        );
        assert_eq!(rows(&table), held);
    }

    /// The rows one session lent are no other session's: a session that lent none takes a row
    /// of the heap beside them, and one that lent its own is refused when its own are taken,
    /// though another's lie free. Turned red by `reserve` or `reserve_lent` taking a free row of
    /// another lender, whose withdraw would then take the storage from under a live link.
    #[test]
    fn a_lent_row_is_taken_by_its_lenders_links_alone() {
        let queue = Quota::at_most(64);
        let (_first_storage, first) = lent_storage(1, 0, queue);
        let (_second_storage, second) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let first = table.lend_rows(first, || None).expect("a tag");
        let second = table.lend_rows(second, || None).expect("a tag");
        assert_ne!(first, second, "each lend is its own lender");
        let heap = table.reserve(AppLinkKind::StreamDial, queue);
        assert_eq!(rows(&table), 3, "the heap's link takes a row of its own");
        assert!(!on_lent_storage(&table, heap));
        assert!(table
            .reserve_lent(AppLinkKind::StreamDial, queue, second)
            .is_some_and(|link| on_lent_storage(&table, link)));
        assert_eq!(
            table.reserve_lent(AppLinkKind::StreamDial, queue, second),
            None,
            "the other lender's free row is not this one's"
        );
        assert!(table
            .reserve_lent(AppLinkKind::StreamDial, queue, first)
            .is_some_and(|link| on_lent_storage(&table, link)));
    }

    /// A row a link left is taken by the next, whose handle is new: the handle of the link that
    /// left names nothing, though it names the same place, and the new one is the row's. Turned red
    /// by a reach that takes the row at a handle's place without asking that it holds the handle,
    /// and by a handle named twice.
    #[test]
    fn a_vacated_row_is_the_next_links_and_the_old_handle_names_nothing() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let old = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let _ = table.opened(old, ProgramOpen::Up);
        let effects = table.release(old);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(old);
        let new = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        assert!(
            on_lent_storage(&table, new),
            "the vacated row is taken again"
        );
        assert_ne!(new, old, "no handle is named twice");
        let _ = table.opened(new, ProgramOpen::Up);
        assert_eq!(
            table.received(old, b"x", None),
            Err(InboundRefusal::NoSuchLink),
            "the old handle names nothing at the place it shares"
        );
        assert!(table.received(new, b"x", None).is_ok());
    }

    /// Two runs linked at once take two tags, whatever lends came and went between: each link is
    /// reached in its own run. The lends between are withdrawn at once, so the second's count of
    /// lends is the first's past every tag. Turned red by a tag taken from the count of lends,
    /// whose second run hides the first's rows from a reach by place.
    #[test]
    fn two_runs_whose_counts_name_one_tag_are_reached_apart() {
        let queue = Quota::at_most(64);
        let (between, queues): (Vec<_>, Vec<_>) =
            (0..253).map(|_| lent_storage(1, 0, queue)).unzip();
        let (_first_storage, first) = lent_storage(1, 0, queue);
        let (_second_storage, second) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let first = table.lend_rows(first, || None).expect("a tag");
        for queues in queues {
            let lender = table.lend_rows(queues, || None).expect("a tag");
            table.withdraw(lender);
        }
        drop(between);
        let second = table.lend_rows(second, || None).expect("a tag");
        let open = |table: &mut HeldTable<'_>, lender| {
            let link = table
                .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
                .expect("a row of its own");
            let _ = table.opened(link, ProgramOpen::Up);
            link
        };
        let (a, b) = (open(&mut table, first), open(&mut table, second));
        let _ = table.received(a, b"first", None).unwrap();
        let _ = table.received(b, b"second", None).unwrap();
        assert_eq!(table.queued_bytes(a), 5);
        assert_eq!(table.queued_bytes(b), 6);
    }

    /// Every tag a linked run's, the next lend lays no rows and asks nothing kept; a run withdrawn
    /// keeps its tag while a link holds a row of it, and frees it for the lend after once that
    /// link is done. Turned red by a run linked under a tag another linked run has, which then
    /// reaches that run's rows, or a withdrawn run's tag taken while its link still holds a row.
    #[test]
    fn a_lend_past_every_tag_is_refused_until_a_run_is_done() {
        let queue = Quota::at_most(64);
        let (_storages, queues): (Vec<_>, Vec<_>) =
            (0..257).map(|_| lent_storage(1, 0, queue)).unzip();
        let mut alone = Alone::new();
        let mut table = alone.held();
        let mut queues = queues.into_iter();
        let lenders: Vec<_> = queues
            .by_ref()
            .take(254)
            .map(|queues| table.lend_rows(queues, || None).expect("a tag"))
            .collect();
        let links: Vec<_> = lenders
            .iter()
            .map(|&lender| {
                table
                    .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
                    .expect("CONTROL: each of the first lenders has its row")
            })
            .collect();
        let mut next = || queues.next().expect("a storage");
        assert!(
            table
                .lend_rows(next(), || unreachable!("no tag: nothing kept"))
                .is_none(),
            "no tag left: no rows laid"
        );
        let first = links.first().copied().expect("a link");
        table.withdraw(lenders.first().copied().expect("a lender"));
        assert!(
            table.lend_rows(next(), || None).is_none(),
            "the withdrawn run's link holds its tag"
        );
        let _ = table.opened(first, ProgramOpen::Up);
        let effects = table.release(first);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(first);
        let after = table.lend_rows(next(), || None).expect("the freed tag");
        assert!(
            table
                .reserve_open_lent(AppLinkKind::StreamDial, queue, after)
                .is_some_and(|link| on_lent_storage(&table, link)),
            "the done run's tag is the next lend's"
        );
    }

    /// A run's head is the run before it, the word its storage stands by and where its rows lie,
    /// the count of the written ones, the tag and the marks in the room those leave, so a storage
    /// that holds every queue past its rows is no larger for the keep or for the form that has
    /// them apart. Turned red by a mark of a word, or by the places of [`rows::Parted`] in the head.
    #[test]
    fn a_run_head_is_two_words_and_where_its_rows_lie() {
        assert!(core::mem::size_of::<rows::Run>() <= 2 * core::mem::size_of::<usize>() + 16);
    }

    /// A lender's withdraw lends no row of its run again and leaves the rows its links still hold,
    /// each over its storage, until the last of them is done, when the run leaves the table: the
    /// held link reads what the program hands in, the heap's link is as it was, and the run's free
    /// row is taken by no link. Turned red by a withdraw that retires a run a link holds, a
    /// withdrawn run whose free row a new link takes (`Rows::free_row`), or a run that stays
    /// past its last link.
    #[test]
    fn a_withdraw_keeps_the_rows_its_links_hold_and_lends_none_again() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(2, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let heap = table.reserve(AppLinkKind::StreamDial, queue);
        let held = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let _ = table.opened(held, ProgramOpen::Up);
        let _ = table.opened(heap, ProgramOpen::Up);
        let _ = table.received(held, b"abc", None).unwrap();
        assert_eq!(rows(&table), 3, "CONTROL: two lent rows and the heap's");
        table.withdraw(lender);
        assert_eq!(rows(&table), 3, "the run stays while a link holds a row");
        assert!(on_lent_storage(&table, held), "over its storage");
        assert_eq!(table.queued_bytes(held), 3, "what it held stays");
        assert!(
            table.received(held, b"d", None).is_ok(),
            "the held link still reads"
        );
        assert_eq!(
            table.reserve_open_lent(AppLinkKind::StreamDial, queue, lender),
            None,
            "its free row is lent no more"
        );
        assert!(
            table.received(heap, b"d", None).is_ok(),
            "the heap's link is as it was"
        );
        let effects = table.release(held);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(held);
        drop(table.take_retired());
        assert_eq!(rows(&table), 1, "the run left with its last link");
    }

    /// One row's storage holds what a link of any kind queues; the storage is the head, the rows
    /// and their queues, refused past the address space; and a queue of no bound lends no row.
    /// Turned red by a row sized for one kind's queue alone, which a datagram's head then writes
    /// past, or a storage that leaves out the rows laid in it.
    #[test]
    fn a_lent_row_holds_what_a_link_of_any_kind_takes() {
        let queue = Quota::at_most(64);
        let row = LentQueues::row_bytes(queue);
        assert_eq!(row, rx_capacity(AppLinkKind::DatagramAccepted, queue));
        for kind in [
            AppLinkKind::StreamDial,
            AppLinkKind::StreamListen,
            AppLinkKind::Datagram,
            AppLinkKind::Group,
            AppLinkKind::DatagramListen,
            AppLinkKind::StreamAccepted,
            AppLinkKind::DatagramAccepted,
        ] {
            assert!(rx_capacity(kind, queue) <= row, "{kind:?}");
        }
        assert_eq!(
            LentQueues::bytes(QueueRows::of(2, 1, queue)),
            Some(rows::Run::ROWS_AT + 3 * core::mem::size_of::<Row>() + 2 * row)
        );
        assert_eq!(
            LentQueues::bytes(QueueRows::of(0, 0, queue)),
            Some(0),
            "no row"
        );
        assert_eq!(LentQueues::bytes(QueueRows::of(usize::MAX, 1, queue)), None);
        assert_eq!(LentQueues::row_bytes(Quota::UNBOUNDED), 0);
        assert_eq!(
            LentQueues::bytes(QueueRows::of(2, 1, Quota::UNBOUNDED)),
            Some(0)
        );
        let (_storage, queues) = lent_storage(2, 0, Quota::UNBOUNDED);
        assert_eq!(queues.laid().len, 0, "no row of no bound");
        let mut alone = Alone::new();
        let mut table = alone.held();
        assert_eq!(
            table.lend_rows(queues, || unreachable!("no row: nothing kept")),
            None,
            "no row laid, no lender"
        );
        assert_eq!(rows(&table), 0);
    }

    /// A row is written by the first link that takes it, so a lend writes the head of its storage
    /// alone, and a row given back is taken before one no link had. Turned red by a lend that writes
    /// the rows (`Rows::lend`), or a link that takes a fresh row beside a free one
    /// (`Rows::free_row`).
    #[test]
    fn a_lent_row_is_written_by_the_first_link_that_takes_it() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(3, 1, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        assert_eq!((table.lent_rows(), table.rows.lent_made()), (4, 0));
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .expect("the row of no queue");
        assert_eq!(table.rows.lent_made(), 1, "the listener's");
        let _ = table.opened(listener, ProgramOpen::Up);
        let (first, _) = table.accepted(listener, "tcp/198.51.100.9:40005").unwrap();
        assert_eq!(table.rows.lent_made(), 2, "and the accepted link's");
        let effects = table.release(first);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(first);
        let (_again, _) = table.accepted(listener, "tcp/198.51.100.9:40006").unwrap();
        assert_eq!(
            table.rows.lent_made(),
            2,
            "the row given back is taken again"
        );
        let (_next, _) = table.accepted(listener, "tcp/198.51.100.9:40007").unwrap();
        assert_eq!(table.rows.lent_made(), 3);
    }

    /// A storage whose queues are apart from its rows holds the first link's where the lend states
    /// it and the further links' past the rows, each filled past its end and round, and a listener
    /// takes the row of no queue. Turned red by a further link's queue laid over the first's, or a
    /// first link's laid among the further ones (`Run::queue_at`).
    #[test]
    fn a_parted_storage_holds_each_links_queue_where_the_lend_states_it() {
        let queue = Quota::at_most(64);
        let (storage, queues) = TestSpan::lend_parted(3, 1, queue, None);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .expect("the row of no queue");
        let _ = table.opened(listener, ProgramOpen::Up);
        let mut links = alloc::vec::Vec::new();
        for _ in 0..3 {
            let (link, _) = table.accepted(listener, "tcp/198.51.100.9:40005").unwrap();
            links.push(link);
        }
        assert_eq!(
            table.reserve_open_lent(AppLinkKind::StreamDial, queue, lender),
            None,
            "each row holds a link"
        );
        let mut read = [0_u8; 64];
        for (link, byte) in links.iter().copied().zip(1_u8..) {
            // Past the queue's end and round to its front.
            for _ in 0..8 {
                let _ = table.received(link, &[byte; 48], None).unwrap();
                assert_eq!(
                    table.read_stream(link, &mut read, None),
                    StreamRead::Bytes(48)
                );
                assert!(read[..48].iter().all(|held| *held == byte), "link {link}");
            }
            let _ = table.received(link, &[byte; 64], None).unwrap();
            assert_eq!(table.queued_bytes(link), 64, "the whole bound is held");
        }
        let len = LentQueues::row_bytes(queue);
        let of = |queue: &[u8], byte| {
            queue.contains(&byte) && queue.iter().all(|held| [0, byte].contains(held))
        };
        assert!(of(storage.front(len), 1), "the first link's");
        for (queue, byte) in storage.queues().chunks(len).zip(2_u8..) {
            assert!(of(queue, byte), "the further link's of {byte}");
        }
        for link in links.into_iter().chain([listener]) {
            let effects = table.release(link);
            let _ = perform(&mut table, effects);
            let _ = table.close_done(link);
        }
        table.withdraw(lender);
        assert_eq!(rows(&table), 0, "the run left with its last link");
    }

    /// A memory that gives each further link its queue of the allocator, zeroed, and counts the
    /// blocks it holds out; or one that refuses every block.
    struct Blocks {
        refuses: bool,
        out: AtomicUsize,
    }

    impl Blocks {
        const fn new(refuses: bool) -> Self {
            Self {
                refuses,
                out: AtomicUsize::new(0),
            }
        }

        fn out(&self) -> usize {
            self.out.load(Ordering::SeqCst)
        }
    }

    impl LinkQueueMemory for Blocks {
        fn reserve(&self, bytes: usize) -> Option<NonNull<u8>> {
            if self.refuses {
                return None;
            }
            let layout = core::alloc::Layout::from_size_align(bytes, 1).ok()?;
            // SAFETY: the memory is never asked for no bytes.
            let base = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) })?;
            self.out.fetch_add(1, Ordering::SeqCst);
            Some(base)
        }

        unsafe fn release(&self, base: NonNull<u8>, bytes: usize) {
            self.out.fetch_sub(1, Ordering::SeqCst);
            // SAFETY: the caller's: `reserve` took `base` for this layout, given back once.
            unsafe {
                alloc::alloc::dealloc(
                    base.as_ptr(),
                    core::alloc::Layout::from_size_align_unchecked(bytes, 1),
                )
            };
        }
    }

    /// Where a memory gives the further links their queues, the first link takes the one the
    /// storage holds and no block, a listener none, and each link past the first a block it reads
    /// its bytes in, given back when its close frees the row, the withdraw come before it or not.
    /// Turned red by a first link that asks the memory (`Run::queue_at`), or a freed row that keeps
    /// its block (`Run::queue_back`).
    #[test]
    fn each_link_past_the_first_takes_a_block_of_the_queues_memory_and_gives_it_back() {
        static MEMORY: Blocks = Blocks::new(false);
        let queue = Quota::at_most(64);
        let (_storage, queues) =
            TestSpan::lend_parted(3, 1, queue, Some(AnyQueueMemory::of(&MEMORY)));
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .expect("the row of no queue");
        let _ = table.opened(listener, ProgramOpen::Up);
        let (first, _) = table.accepted(listener, "tcp/198.51.100.9:40005").unwrap();
        assert_eq!(MEMORY.out(), 0, "the first link's queue is in the storage");
        let (second, _) = table.accepted(listener, "tcp/198.51.100.9:40006").unwrap();
        let (third, _) = table.accepted(listener, "tcp/198.51.100.9:40007").unwrap();
        assert_eq!(MEMORY.out(), 2, "a block a further link");
        for link in [first, second, third] {
            let _ = table.received(link, &[7u8; 64], None).unwrap();
            assert_eq!(table.queued_bytes(link), 64, "the whole bound is held");
        }
        let close = |table: &mut HeldTable<'_>, link| {
            let effects = table.release(link);
            let _ = perform(table, effects);
            let _ = table.close_done(link);
        };
        close(&mut table, second);
        assert_eq!(MEMORY.out(), 1, "the closed link's block went back");
        let (again, _) = table.accepted(listener, "tcp/198.51.100.9:40008").unwrap();
        assert_eq!(MEMORY.out(), 2, "the row taken again takes a block again");
        close(&mut table, first);
        assert_eq!(MEMORY.out(), 2, "the first link's queue is the storage's");
        table.withdraw(lender);
        assert_eq!(MEMORY.out(), 2, "the held links keep their blocks");
        for link in [third, again, listener] {
            close(&mut table, link);
        }
        assert_eq!(MEMORY.out(), 0, "each went back with its link");
        assert_eq!(rows(&table), 0, "the run left with its last link");
    }

    /// A further link whose memory has no block for its queue is refused as one that finds every
    /// row held, with nothing taken: no handle and no row of the heap, the first link and the
    /// listener as they were. Turned red by a link let in with no storage, or one that falls back to
    /// a row of the heap.
    #[test]
    fn a_link_its_memory_has_no_block_for_is_refused_with_nothing_taken() {
        static MEMORY: Blocks = Blocks::new(true);
        let queue = Quota::at_most(64);
        let (_storage, queues) =
            TestSpan::lend_parted(2, 1, queue, Some(AnyQueueMemory::of(&MEMORY)));
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .unwrap();
        let _ = table.opened(listener, ProgramOpen::Up);
        let _first = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .expect("the storage's queue");
        assert_eq!(
            table.reserve_open_lent(AppLinkKind::StreamDial, queue, lender),
            None,
            "a dial with no block"
        );
        assert_eq!(
            table.accepted(listener, "tcp/198.51.100.9:40005"),
            Err(InboundRefusal::NoRoom),
            "an accept with no block"
        );
        assert_eq!(table.len(), 2, "the listener and the first link");
        assert_eq!(table.room(), 0, "no row of the heap");
        assert_eq!(MEMORY.out(), 0);
    }

    /// A table that goes while a link holds a block of its memory gives the block back. Turned
    /// red by `Drop for Rows` dropping the row where it lies and leaving its block out.
    #[test]
    fn a_table_that_goes_gives_back_the_blocks_its_links_hold() {
        static MEMORY: Blocks = Blocks::new(false);
        let queue = Quota::at_most(64);
        let (_storage, queues) =
            TestSpan::lend_parted(2, 0, queue, Some(AnyQueueMemory::of(&MEMORY)));
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        for _ in 0..2 {
            let _dial = table
                .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
                .unwrap();
        }
        assert_eq!(MEMORY.out(), 1);
        drop(alone);
        assert_eq!(MEMORY.out(), 0);
    }

    /// A table that goes gives back once what each run kept, a run still linked or one retired
    /// and not yet taken, and a lend of no tag asks for no keep. Turned red by `Drop for Rows`
    /// leaving a keep out, which keeps the session's memory counted, or giving one back twice.
    #[test]
    fn a_table_that_goes_gives_back_what_each_run_kept() {
        let queue = Quota::at_most(64);
        let gone = Arc::new(AtomicUsize::new(0));
        let (_linked_storage, linked) = lent_storage(1, 0, queue);
        let (_retired_storage, retired) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let keep = || RunKeep::of(Keep(Arc::clone(&gone)));
        let linked = table.lend_rows(linked, keep).expect("a tag");
        let retired = table.lend_rows(retired, keep).expect("a tag");
        let _held = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, linked)
            .unwrap();
        table.withdraw(retired);
        assert_eq!(gone.load(Ordering::SeqCst), 0, "CONTROL: none taken yet");
        drop(alone);
        assert_eq!(gone.load(Ordering::SeqCst), 2, "each given back once");
    }

    /// A run that keeps nothing is listed by no retirement: its lender may let its storage go as
    /// soon as the run retires, so the table lists only a run whose keep it still gives back. The
    /// CONTROL is a run lent with a keep, listed until its keep is taken. Turned red by a
    /// retirement that lists a run that keeps nothing (`Rows::retire_if_done`), whose head the
    /// table then reads in storage given back.
    #[test]
    fn a_run_that_keeps_nothing_is_listed_by_no_retirement() {
        let queue = Quota::at_most(64);
        let gone = Arc::new(AtomicUsize::new(0));
        let (kept_storage, kept) = lent_storage(1, 0, queue);
        let (bare_storage, bare) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let kept = table
            .lend_rows(kept, || RunKeep::of(Keep(Arc::clone(&gone))))
            .expect("a tag");
        let bare = table.lend_rows(bare, || None).expect("a tag");
        table.withdraw(bare);
        assert_eq!(table.rows.retired_runs(), 0, "the run that keeps nothing");
        drop(bare_storage);
        table.withdraw(kept);
        assert_eq!(table.rows.retired_runs(), 1, "CONTROL: the run that keeps");
        drop(table.take_retired());
        assert_eq!(gone.load(Ordering::SeqCst), 1, "its keep given back once");
        assert_eq!(table.rows.retired_runs(), 0, "taken");
        drop(kept_storage);
    }

    /// A table that goes while a session's rows are still lent to it drops each row where it
    /// lies, and with it what the row kept: a reader's waker is let go once. A run that retires
    /// drops its rows the same way. Turned red by a table whose drop leaves the lent rows
    /// undropped (`Drop for Rows`), which keeps the waker's task alive.
    #[test]
    fn the_rows_left_lent_are_dropped_with_the_table() {
        let queue = Quota::at_most(64);
        let (counter, waker) = counter();
        let (_storage, queues) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let link = table
            .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
            .unwrap();
        let _ = table.opened(link, ProgramOpen::Up);
        assert!(!table.poll_readable(link, Some(&waker)), "nothing to read");
        drop(waker);
        assert_eq!(Arc::strong_count(&counter), 2, "the row keeps the waker");
        drop(alone);
        assert_eq!(
            Arc::strong_count(&counter),
            1,
            "the row went with the table"
        );
    }

    /// A locator the program names for an accepted link is held in the link's row whole, up to
    /// [`SOURCE_MAX`] bytes, and goes with the link: the next one the row holds names its own.
    /// Turned red by a row whose room is a byte short of the bound, or by a row taken again with the
    /// name of its last link still in it.
    #[test]
    fn a_remote_locator_is_held_in_place_up_to_its_bound() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let _ = table.opened(listener, ProgramOpen::Up);
        let whole = "l".repeat(SOURCE_MAX);
        let (first, _) = table.accepted(listener, &whole).unwrap();
        assert_eq!(table.remote(first), Some(whole.as_str()));
        let row = table.link(first).map(core::ptr::from_ref);
        let _ = table.next_accepted(listener, None, taken_link);
        let effects = table.event(first, ProgramEvent::Closed).unwrap();
        perform(&mut table, effects);
        let effects = table.release(first);
        perform(&mut table, effects);
        let (second, _) = table.accepted(listener, "tcp/198.51.100.9:2").unwrap();
        assert_eq!(
            table.link(second).map(core::ptr::from_ref),
            row,
            "CONTROL: the row is taken again"
        );
        assert_eq!(table.remote(second), Some("tcp/198.51.100.9:2"));
    }

    /// A table rests only once its session has taken every link its listener accepted and read
    /// every byte handed in, and the program has taken every byte held for it. CONTROL: an open
    /// listener alone rests. Turned red by a rest that leaves out a link accepted and not taken,
    /// one taken with bytes unread, or bytes held for the program.
    #[test]
    fn a_table_rests_once_every_link_is_taken_and_read() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let _ = table.opened(listener, ProgramOpen::Up);
        assert!(table.rests(), "CONTROL: an open listener alone");
        let (accepted, _) = table.accepted(listener, "tcp/198.51.100.9:1").unwrap();
        assert!(!table.rests(), "a link accepted and not taken");
        let _ = table.next_accepted(listener, None, taken_link);
        assert!(table.rests(), "taken, with nothing to read");
        let _ = table.received(accepted, b"syn", None).unwrap();
        assert!(!table.rests(), "taken, with bytes unread");
        let mut buf = [0u8; 8];
        assert_eq!(
            table.read_stream(accepted, &mut buf, None),
            StreamRead::Bytes(3)
        );
        assert!(table.rests(), "read through");
    }

    #[test]
    fn a_listener_hands_out_its_links_oldest_first() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let listener = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let _ = table.opened(listener, ProgramOpen::Up);
        let (first, _) = table.accepted(listener, "tcp/198.51.100.9:1").unwrap();
        let (second, _) = table.accepted(listener, "tcp/198.51.100.9:2").unwrap();
        assert!(table.poll_readable(listener, None));
        assert_eq!(
            table.next_accepted(listener, None, taken_link),
            AcceptRead::Accepted((first, String::from("tcp/198.51.100.9:1")))
        );
        assert_eq!(
            table.next_accepted(listener, None, taken_link),
            AcceptRead::Accepted((second, String::from("tcp/198.51.100.9:2")))
        );
        assert!(!table.poll_readable(listener, None));
        let long = "t".repeat(SOURCE_MAX + 1);
        assert_eq!(
            table.accepted(listener, &long).unwrap_err(),
            InboundRefusal::TooLarge
        );
    }

    #[test]
    fn what_is_due_is_handed_out_closes_first_then_drained_then_wakes() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let full = open_stream_under(&mut table, Quota::at_most(2));
        let _ = table.received(full, b"ab", None).unwrap();
        assert!(table.received(full, b"c", None).is_err());
        let (count, waker) = counter();
        let closing = open_stream(&mut table);
        let mut buf = [0u8; 2];
        let _ = table.read_stream(closing, &mut buf, Some(&waker));
        let _ = table.read_stream(full, &mut buf, None);
        let _ = table.event(closing, ProgramEvent::Closed).unwrap();
        let third = open_stream(&mut table);
        let _ = table.release(third);
        let mut order = Vec::new();
        while let Some(due) = table.next_due() {
            order.push(match due {
                Due::Close(_) => "close",
                Due::Drained(_) => "drained",
                Due::Wake(waker) => {
                    waker.wake();
                    "wake"
                }
            });
        }
        // The program's own close of a link may or may not leave a close of the table's due; the
        // order is what is asserted.
        order.dedup();
        assert_eq!(order, ["close", "drained", "wake"][..2 + HANDED]);
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert!(table.next_due().is_none());
    }

    /// A host that may not call the program is handed the wakes alone; the close it was not handed
    /// stays due, and a host that may is handed it next. The CONTROL is the release leaving a close
    /// due. Turned red by a close handed to a host that may not call, or one lost when skipped.
    #[test]
    fn a_host_that_may_not_call_the_program_is_handed_the_wakes_alone() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let (count, waker) = counter();
        let read = open_stream(&mut table);
        let mut buf = [0u8; 2];
        let _ = table.read_stream(read, &mut buf, Some(&waker));
        let _ = table
            .received(read, b"ab", None)
            .expect("an open link takes bytes");
        let released = open_stream(&mut table);
        let _ = table.release(released);
        assert!(table.owes_calls(), "CONTROL: the release left a close due");
        let mut handed = Vec::new();
        while let Some(due) = table.next_due_of(None, true) {
            match due {
                Due::Wake(waker) => {
                    waker.wake();
                    handed.push("wake");
                }
                Due::Close(_) | Due::Drained(_) => handed.push("call"),
            }
        }
        assert_eq!(handed, ["wake"; HANDED], "the wakes alone");
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert!(table.owes_calls(), "the close is still due");
        assert!(matches!(table.next_due(), Some(Due::Close(link)) if link == released));
        assert!(!table.owes_calls());
    }

    /// Whose thread calls the program is each link's own: a send, a close and a drained of a link
    /// of a session driven on one thread are that thread's, those of a link beside it driven on
    /// another are that other's, and those of a link the library drives any thread's; a link
    /// accepted on a driven listener is driven as it is, before its session takes it too. A link
    /// taken into a row a driven one left is the library's again. What a thread may not call the
    /// program with waits for a step (`HeldTable::left_to_step`), and nothing of the library's does.
    #[test]
    fn each_link_is_called_for_on_its_own_sessions_thread() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let (mine, theirs, library) = (
            open_stream(&mut table),
            open_stream(&mut table),
            open_stream(&mut table),
        );
        table.drive_on(mine, 7);
        table.drive_on(theirs, 9);
        for (link, thread, goes) in [
            (mine, 7, true),
            (mine, 9, false),
            (theirs, 9, true),
            (theirs, 7, false),
            (library, 7, true),
            (library, 9, true),
        ] {
            let gate = table.begin_send_by(link, || thread, None);
            assert_eq!(
                gate,
                if goes {
                    SendGate::Go(SendTicket { handle: link })
                } else {
                    SendGate::NotHere
                },
                "{link} on {thread}"
            );
            assert_eq!(
                table.left_to_step(link, thread),
                (link != library).then_some(!goes),
                "what {thread} sends on {link}"
            );
            if let SendGate::Go(ticket) = gate {
                assert!(table.is_calling(link, thread));
                let _ = table.send_answered(ticket, 1, ProgramSend::Wrote(1));
            }
        }
        let listener = table.reserve(AppLinkKind::StreamListen, Quota::at_most(64));
        table.drive_on(listener, 9);
        let _ = table.event(listener, ProgramEvent::Connected).expect("up");
        let (accepted, _) = table.accepted(listener, "tcp/192.0.2.9:1").expect("room");
        assert_eq!(
            table.begin_send_by(accepted, || 7, None),
            SendGate::NotHere,
            "accepted on another thread's listener"
        );

        for link in [mine, theirs, library, listener] {
            let _ = table.release(link);
        }
        let closed_on = |table: &mut HeldTable<'_>, thread| {
            let mut closed = Vec::new();
            while let Some(due) = table.next_due_of(Some(thread), true) {
                if let Due::Close(link) = due {
                    closed.push(link);
                    let _ = table.close_done(link);
                }
            }
            closed.sort_unstable();
            closed
        };
        assert_eq!(closed_on(&mut table, 7), [mine, library]);
        assert!(table.owes_calls(), "the other thread's stay due");
        assert_eq!(closed_on(&mut table, 9), [theirs, listener, accepted]);
        assert!(!table.owes_calls());

        let next = open_stream(&mut table);
        assert!(!table.is_driven(next), "a row a driven link left");
    }

    /// Once a session's drive thread is gone, any thread may make what the program is owed for the
    /// links the session let go of there, and for no other: a link still held stays the drive
    /// thread's, and so does one let go of on another drive thread.
    #[test]
    fn what_a_gone_drive_thread_left_due_is_any_threads() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let (left, held, theirs) = (
            open_stream(&mut table),
            open_stream(&mut table),
            open_stream(&mut table),
        );
        for (link, thread) in [(left, 7), (held, 7), (theirs, 9)] {
            table.drive_on(link, thread);
        }
        let _ = table.release(left);
        let _ = table.release(theirs);
        assert!(table.next_due_of(Some(1), true).is_none(), "CONTROL");
        table.end_drive(7);
        assert!(matches!(table.next_due_of(Some(1), true), Some(Due::Close(link)) if link == left));
        let _ = table.close_done(left);
        assert!(table.next_due_of(Some(1), true).is_none());
        assert!(table.is_driven(held));
    }

    /// A send is not let through while the open the program reported up from inside it is still
    /// out: one call of the program's at a time on a link (THREADS). Turned red by a table that
    /// lets a send through on an open link whatever is out on it
    /// (docs/formal/app-transport, AppTransport_without_one_call_per_link.cfg).
    #[test]
    fn a_send_waits_for_the_open_the_program_reported_up_from_inside() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve_open(AppLinkKind::StreamDial, QUEUE);
        let _ = table.event(handle, ProgramEvent::Connected).unwrap();
        assert_eq!(table.begin_send(handle, None), SendGate::Busy);
        let _ = table.opened(handle, ProgramOpen::Pending);
        assert!(matches!(table.begin_send(handle, None), SendGate::Go(_)));
    }

    /// A link the session lets go while a call of the program's is out on it keeps its row until
    /// that call's end is heard, so the call never names a handle the transport no longer holds.
    /// Turned red by a table that frees the row of a closed, released link with a call out
    /// (AppTransport_without_free_when_no_call_out.cfg).
    #[test]
    fn a_released_link_keeps_its_row_while_a_call_is_out_on_it() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = table.reserve_open(AppLinkKind::StreamDial, QUEUE);
        // The program says the link is gone from inside its open; the session lets it go.
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        let _ = table.release(handle);
        assert_eq!(
            table.received(handle, b"x", None),
            Err(InboundRefusal::Closed),
            "held: refused as closed, not unknown"
        );
        let _ = table.opened(handle, ProgramOpen::Refused);
        assert_eq!(
            table.state(handle),
            None,
            "forgotten once the open's end is heard"
        );
    }

    /// A close falls due on a link whose send is out: it is handed out only once the send's
    /// answer is heard. Turned red by a next_due that hands a close out over a call
    /// (AppTransport_without_one_call_per_link.cfg).
    #[test]
    fn a_close_waits_for_the_send_out_on_its_link() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let effects = table.release(handle);
        assert!(
            perform(&mut table, effects).close.is_empty(),
            "the send is out"
        );
        let (_, effects) = table.send_answered(ticket, 2, ProgramSend::Wrote(2));
        assert_eq!(perform(&mut table, effects).close, [handle]);
    }

    /// The answer of a send frees the row of a link that ended and was let go while the send was out:
    /// nothing else is left to. The CONTROL is the row before the answer, which the call out keeps.
    /// Turned red by an answer that does not ask whether the link it found is done.
    #[test]
    fn an_answer_frees_the_row_of_a_link_that_went_while_its_send_was_out() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let _ = table.event(handle, ProgramEvent::Closed).unwrap();
        let effects = table.release(handle);
        assert!(
            perform(&mut table, effects).close.is_empty(),
            "the program closed it"
        );
        assert!(table.state(handle).is_some(), "CONTROL: the send is out");
        let (step, _) = table.send_answered(ticket, 2, ProgramSend::Wrote(2));
        assert_eq!(step, SendStep::Closed);
        assert_eq!(table.state(handle), None, "forgotten");
    }

    /// A link is let go between the program answering its send closed or failed and the table
    /// hearing that answer: the program told the end before the release and is asked to close the
    /// link all the same, once. The CONTROL is the answer heard first, which owes no close. Turned
    /// red by an answer heard after the release that takes the close back, and by a close owed for
    /// an end heard before it.
    #[test]
    fn an_answer_that_ends_a_link_already_let_go_leaves_its_close_due() {
        for answer in [ProgramSend::Closed, ProgramSend::Failed] {
            for heard_first in [false, true] {
                let mut alone = Alone::new();
                let mut table = alone.held();
                let handle = open_stream(&mut table);
                let SendGate::Go(ticket) = table.begin_send(handle, None) else {
                    panic!("an open link takes a send");
                };
                let mut closes = Vec::new();
                if heard_first {
                    let (_, effects) = table.send_answered(ticket, 2, answer);
                    closes.extend(perform(&mut table, effects).close);
                    let effects = table.release(handle);
                    closes.extend(perform(&mut table, effects).close);
                    assert!(closes.is_empty(), "CONTROL: {answer:?} was heard first");
                } else {
                    let effects = table.release(handle);
                    closes.extend(perform(&mut table, effects).close);
                    let (_, effects) = table.send_answered(ticket, 2, answer);
                    closes.extend(perform(&mut table, effects).close);
                    assert_eq!(closes, [handle], "{answer:?} was heard after the release");
                    let _ = table.close_done(handle);
                }
                assert_eq!(table.state(handle), None, "forgotten");
            }
        }
    }

    /// A link the session lets go owes the program no drained: a refusal for full read down
    /// before the release is not told after the link's close. Turned red by a release that leaves
    /// the drained due (AppTransport_without_release_owes_no_drained.cfg).
    #[test]
    fn a_link_let_go_owes_no_drained() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream_under(&mut table, Quota::at_most(2));
        let _ = table.received(handle, b"ab", None).unwrap();
        assert_eq!(
            table.received(handle, b"c", None),
            Err(InboundRefusal::Full)
        );
        let mut buf = [0u8; 2];
        let _ = table.read_stream(handle, &mut buf, None);
        let effects = table.release(handle);
        let performed = perform(&mut table, effects);
        assert_eq!(performed.close, [handle]);
        assert!(performed.drained.is_empty(), "no drained for a link let go");
        let done = table.close_done(handle);
        assert!(perform(&mut table, done).drained.is_empty());
    }

    /// A writable that comes while a send is out makes its would-block a retry, however many
    /// writables the program reported before: a mark, not a count that could wrap to equal its
    /// copy (AppTransport_counter_wraps.cfg).
    #[test]
    fn a_writable_during_the_send_is_seen_whatever_came_before() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let handle = open_stream(&mut table);
        for _ in 0..3 {
            let _ = table.event(handle, ProgramEvent::Writable).unwrap();
        }
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("an open link takes a send");
        };
        let (step, _) = table.send_answered(ticket, 2, ProgramSend::WouldBlock);
        assert_eq!(
            step,
            SendStep::Blocked,
            "the writables came before the send"
        );
        let _ = table.event(handle, ProgramEvent::Writable).unwrap();
        let SendGate::Go(ticket) = table.begin_send(handle, None) else {
            panic!("writable again");
        };
        let _ = table.event(handle, ProgramEvent::Writable).unwrap();
        let (step, _) = table.send_answered(ticket, 2, ProgramSend::WouldBlock);
        assert_eq!(step, SendStep::Retry);
    }
    /// A member's locator, as a group datagram names where it came from.
    const MEMBER: &str = "udp/192.0.2.9:7000";

    /// A group link the heap has no room for is refused as that, and takes no row: neither a new one,
    /// nor the free one it found, where its destinations need more room than the last link's took.
    /// CONTROL: the same open with room, in that row. Turned red by a text grown with no answer,
    /// which ends the program, and by a row left taken.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_group_link_a_full_heap_has_no_room_for_takes_no_row() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let open = |table: &mut HeldTable<'_>, locator: &str| {
            table.open_row(AppLinkKind::Group, QUEUE, None, locator, CallsAt::NOBODY, 0)
        };
        let refused =
            crate::test_heap::refused(|| open(&mut table, "udp/239.10.0.1:7450#iface=lo"));
        assert_eq!(refused, Err(LinkOpenError::NoMemory), "a new row");
        assert_eq!(table.rows.heap_free(), 0, "none was made");

        let handle = open(&mut table, "udp/239.10.0.1:7450#iface=lo").expect("CONTROL: room");
        table.rows.free(handle);
        let joining = "udp/239.10.0.1:7450#iface=lo;join=239.10.0.8|239.10.0.9|239.10.0.10";
        let refused = crate::test_heap::refused(|| open(&mut table, joining));
        assert_eq!(refused, Err(LinkOpenError::NoMemory), "its destinations");
        assert_eq!(table.rows.heap_free(), 1, "the row is free again");
        assert!(open(&mut table, joining).is_ok(), "CONTROL: room");
        assert_eq!(table.rows.heap_free(), 0, "in that row");
    }

    /// A group link the program reports up, which keeps the destinations `locator` names and
    /// queues at most `queue` bytes.
    fn open_group_under(table: &mut HeldTable<'_>, locator: &str, queue: Quota) -> LinkHandle {
        let handle = table.reserve(AppLinkKind::Group, queue);
        assert_eq!(table.aim_group(handle, locator), Ok(()));
        let _ = table.opened(handle, ProgramOpen::Up);
        handle
    }

    /// [`open_group_under`] of a link whose test does not reach its bound.
    fn open_group(table: &mut HeldTable<'_>, locator: &str) -> LinkHandle {
        open_group_under(table, locator, QUEUE)
    }

    /// What `meta` hands with a datagram sent to `destination` by [`MEMBER`], arriving on
    /// `interface` where it names one.
    fn sent_to<'a>(destination: &'a str, interface: Option<&'a str>) -> DatagramMeta<'a> {
        DatagramMeta {
            source: Some(MEMBER),
            destination: Some(destination),
            interface,
        }
    }

    /// The next datagram queued on `handle`, its bytes alone, or `None` for none.
    fn next_bytes(table: &mut HeldTable<'_>, handle: LinkHandle) -> Option<Vec<u8>> {
        match table.read_datagram(handle, None, |datagram| datagram.to_received()) {
            DatagramRead::Datagram(received) => Some(received.bytes),
            _ => None,
        }
    }

    /// The facts are read from their bits, and a bit this build does not read is refused. Turned
    /// red by a fact constant moved off its ABI value or a bits reader that drops an unknown bit.
    #[test]
    fn the_datagram_facts_are_read_from_their_bits() {
        assert_eq!(DatagramFacts::DESTINATION.bits(), 1);
        assert_eq!(DatagramFacts::INTERFACE.bits(), 2);
        let both = DatagramFacts::from_bits(3).expect("both are read");
        assert!(
            both.contains(DatagramFacts::DESTINATION) && both.contains(DatagramFacts::INTERFACE)
        );
        let none = DatagramFacts::from_bits(0).expect("none is read");
        assert_eq!(none, DatagramFacts::default());
        assert!(!none.contains(DatagramFacts::DESTINATION));
        assert_eq!(
            DatagramFacts::from_bits(4),
            None,
            "a fact this build does not read"
        );
        assert_eq!(DatagramFacts::from_bits(5), None);
        let mut alone = Alone::new();
        let mut table = alone.held();
        assert_eq!(
            table.datagram_facts(),
            DatagramFacts::default(),
            "a new table states none"
        );
        table.state_datagram_facts(both);
        assert_eq!(table.datagram_facts(), both);
    }

    /// A group link keeps its group's canonical text and each `join=` group's on its port, an
    /// IPv6 address lower case and compressed in brackets; any other link, and a locator that is
    /// no group, keep none. Turned red by a kept text in another form than a destination is
    /// handed in, or a join left out.
    #[test]
    fn a_group_link_keeps_the_canonical_text_of_each_group_it_joins() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let v4 = open_group(&mut table, "udp/239.10.0.1:7450#iface=lo;join=239.10.0.8");
        let v6 = open_group(&mut table, "udp/[FF02::AB]:7451#iface=lo");
        let held = |table: &AppLinkTable, handle| {
            let link = table.link(handle).expect("held");
            (link.aimed_at.clone(), link.iface.clone())
        };
        assert_eq!(
            held(&table, v4),
            (
                String::from("udp/239.10.0.1:7450 udp/239.10.0.8:7450 "),
                String::from("lo")
            )
        );
        assert_eq!(
            held(&table, v6),
            (String::from("udp/[ff02::ab]:7451 "), String::from("lo"))
        );
        let stream = open_stream(&mut table);
        let aimed = table.aim_group(stream, "udp/239.10.0.1:7450#iface=lo");
        assert_eq!(aimed, Ok(()));
        assert_eq!(
            held(&table, stream),
            (String::new(), String::new()),
            "no group's"
        );
        let unread = open_group(&mut table, "udp/192.0.2.1:7450#iface=lo");
        assert_eq!(
            held(&table, unread),
            (String::new(), String::new()),
            "no group"
        );
    }

    /// Over a transport that hands destinations, a datagram handed on one group's link reaches
    /// the link of the group it was sent to alone; one for no group, one in another text than the
    /// canonical, and one for a group whose link is closing are dropped and counted, the call
    /// answering as taken; one handed with no destination is refused, through either door.
    /// Turned red by a datagram queued on the link it was handed on, a count that misses a drop,
    /// or a destination parsed rather than compared.
    #[test]
    fn a_datagram_goes_to_the_group_link_it_was_sent_to_alone() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        table.state_datagram_facts(DatagramFacts::DESTINATION);
        let g1 = open_group(&mut table, "udp/239.10.0.1:7450#iface=lo");
        let g2 = open_group(&mut table, "udp/239.10.0.2:7450#iface=lo");
        let _ = table
            .received_meta(g1, b"to g2", sent_to("udp/239.10.0.2:7450", None))
            .expect("taken");
        assert_eq!(next_bytes(&mut table, g2), Some(b"to g2".to_vec()));
        assert_eq!(
            next_bytes(&mut table, g1),
            None,
            "nothing on the link it was handed on"
        );
        let _ = table
            .received_meta(g1, b"to g1", sent_to("udp/239.10.0.1:7450", None))
            .expect("taken");
        assert_eq!(
            next_bytes(&mut table, g1),
            Some(b"to g1".to_vec()),
            "CONTROL"
        );
        assert_eq!(
            table.take_datagrams_for_no_link(),
            0,
            "CONTROL: nothing dropped"
        );

        assert_eq!(
            table.received_meta(
                g1,
                b"anon",
                DatagramMeta {
                    source: Some(MEMBER),
                    ..DatagramMeta::default()
                }
            ),
            Err(InboundRefusal::FactMissing)
        );
        assert_eq!(
            table.received(g1, b"anon", Some(MEMBER)),
            Err(InboundRefusal::FactMissing),
            "the door with no destination is refused alike"
        );
        for elsewhere in [
            "udp/239.10.0.3:7450",
            "udp/239.010.0.2:7450",
            "udp/239.10.0.2:07450",
            "udp/239.10.0.2:7451",
        ] {
            assert_eq!(
                table.received_meta(g1, b"x", sent_to(elsewhere, None)),
                Ok(Effects::default())
            );
        }
        assert_eq!(table.take_datagrams_for_no_link(), 4);
        assert_eq!(table.take_datagrams_for_no_link(), 0, "counted anew");
        assert_eq!(
            (next_bytes(&mut table, g1), next_bytes(&mut table, g2)),
            (None, None)
        );

        let _ = table.event(g2, ProgramEvent::Closed).expect("closed");
        assert_eq!(
            table.received_meta(g1, b"late", sent_to("udp/239.10.0.2:7450", None)),
            Ok(Effects::default())
        );
        assert_eq!(
            table.take_datagrams_for_no_link(),
            1,
            "a closing link is no target"
        );
        assert_eq!(next_bytes(&mut table, g1), None);
    }

    /// A destination reaches every link that keeps it: a `join=` group's, and one group joined on
    /// two interfaces, told apart by the interface where the program names one. Refused whole when
    /// one of its links is full, which is then told when it drains, and queued on none. Turned red
    /// by an interface that is not read, a join left out, or a datagram queued on some links of a
    /// refused one.
    #[test]
    fn a_destination_reaches_each_link_that_keeps_it_or_none() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        table.state_datagram_facts(DatagramFacts::from_bits(3).expect("both"));
        let joined = open_group(&mut table, "udp/239.10.0.1:7450#iface=eth0;join=239.10.0.8");
        let small = Quota::at_most(4);
        let other = open_group_under(&mut table, "udp/239.10.0.8:7450#iface=eth1", small);
        assert_eq!(
            table.received_meta(joined, b"x", sent_to("udp/239.10.0.8:7450", None)),
            Err(InboundRefusal::FactMissing),
            "the interface is a stated fact"
        );
        let _ = table
            .received_meta(joined, b"one", sent_to("udp/239.10.0.8:7450", Some("eth0")))
            .expect("taken");
        assert_eq!(
            next_bytes(&mut table, joined),
            Some(b"one".to_vec()),
            "the join's"
        );
        assert_eq!(
            next_bytes(&mut table, other),
            None,
            "not on the other interface"
        );
        let _ = table
            .received_meta(
                joined,
                b"full",
                sent_to("udp/239.10.0.8:7450", Some("eth1")),
            )
            .expect("taken");
        assert_eq!(table.queued_bytes(other), 4);

        // Without the fact stated, a destination with no interface reaches every link that keeps
        // it, as where only one of them names one.
        table.state_datagram_facts(DatagramFacts::DESTINATION);
        assert_eq!(
            table.received_meta(joined, b"both", sent_to("udp/239.10.0.8:7450", None)),
            Err(InboundRefusal::Full)
        );
        assert_eq!(
            table.queued_bytes(joined),
            0,
            "nothing of a refused datagram is queued"
        );
        assert_eq!(next_bytes(&mut table, other), Some(b"full".to_vec()));
        assert_eq!(
            drained(&mut table),
            [other],
            "the full link is told once it drains"
        );
        let _ = table
            .received_meta(joined, b"both", sent_to("udp/239.10.0.8:7450", None))
            .expect("taken");
        assert_eq!(next_bytes(&mut table, joined), Some(b"both".to_vec()));
        assert_eq!(next_bytes(&mut table, other), Some(b"both".to_vec()));
        assert_eq!(table.take_datagrams_for_no_link(), 0);
    }

    /// A transport that states no fact is read as before: a group datagram with no destination is
    /// its own link's, and needs a source; one with a destination still goes by it; a unicast
    /// link reads no destination. A group named on port 0 keeps its address on any port in its
    /// canonical text. Turned red by a refusal where no fact is stated, a destination read on a
    /// unicast link, or a port-0 group that no destination reaches.
    #[test]
    fn a_transport_that_states_no_fact_hands_each_link_its_own() {
        let mut alone = Alone::new();
        let mut table = alone.held();
        let g1 = open_group(&mut table, "udp/239.10.0.1:7450#iface=lo");
        let g2 = open_group(&mut table, "udp/239.10.0.2:7450#iface=lo");
        let _ = table.received(g1, b"own", Some(MEMBER)).expect("taken");
        assert_eq!(next_bytes(&mut table, g1), Some(b"own".to_vec()));
        assert_eq!(
            table.received(g1, b"anon", None),
            Err(InboundRefusal::NoSource)
        );
        assert_eq!(
            table.received_meta(
                g1,
                b"anon",
                DatagramMeta {
                    destination: Some("udp/239.10.0.2:7450"),
                    ..DatagramMeta::default()
                }
            ),
            Err(InboundRefusal::NoSource)
        );
        let _ = table
            .received_meta(g1, b"to g2", sent_to("udp/239.10.0.2:7450", None))
            .expect("taken");
        assert_eq!(next_bytes(&mut table, g2), Some(b"to g2".to_vec()));

        let dial = table.reserve(AppLinkKind::Datagram, QUEUE);
        let _ = table.opened(dial, ProgramOpen::Up);
        let _ = table
            .received_meta(dial, b"unicast", sent_to("udp/239.10.0.2:7450", None))
            .expect("taken");
        assert_eq!(next_bytes(&mut table, dial), Some(b"unicast".to_vec()));
        assert_eq!(next_bytes(&mut table, g2), None);

        let any_port = open_group(&mut table, "udp/239.10.0.4:0#iface=lo");
        let _ = table
            .received_meta(g1, b"chosen", sent_to("udp/239.10.0.4:40000", None))
            .expect("taken");
        assert_eq!(next_bytes(&mut table, any_port), Some(b"chosen".to_vec()));
        for elsewhere in [
            "udp/239.10.0.4:040000",
            "udp/239.10.0.4:0",
            "udp/239.10.0.4:",
            "udp/239.10.0.4:70000",
        ] {
            let _ = table.received_meta(g1, b"x", sent_to(elsewhere, None));
        }
        assert_eq!(table.take_datagrams_for_no_link(), 4);
        assert_eq!(next_bytes(&mut table, any_port), None);
    }

    /// A table whose session lent it `rows` rows of queues and one of none, a dial of the session's
    /// for each that came up and was read empty, its storage kept past it.
    fn lent_dials(rows: usize) -> (Alone, Lender, Vec<LinkHandle>) {
        let queue = Quota::at_most(64);
        let (storage, queues) = lent_storage(rows, 1, queue);
        let mut alone = Alone::new();
        alone._storage = Some(storage);
        let mut table = alone.held();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let dials: Vec<LinkHandle> = (0..rows)
            .map(|_| {
                let dial = table
                    .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
                    .unwrap();
                let _ = table.opened(dial, ProgramOpen::Up);
                let empty = table.read_stream(dial, &mut [0u8; 4], None);
                assert_eq!(empty, StreamRead::Empty);
                dial
            })
            .collect();
        (alone, lender, dials)
    }

    /// The answer to an open and the bytes that came each mark the link they came to and no
    /// other, the mark stands however often it is looked at, and the read that finds the link
    /// with nothing more lowers it. Turned red by a wake that marks nothing (`Link::wake`), a bit
    /// of another link (`ReadyWord::bit_of`), or a look that lowers what it finds
    /// (`ReadyWord::marked`).
    #[test]
    fn a_row_is_marked_from_what_the_program_brings_until_it_is_read_empty() {
        let (mut alone, _, dials) = lent_dials(2);
        let (mut table, word) = alone.parts();
        let [fed, quiet] = dials[..] else {
            unreachable!("two dials")
        };
        assert!(!word.marked(fed), "CONTROL: read empty");
        let _ = table.received(fed, b"abc", None).unwrap();
        for _ in 0..2 {
            assert!(word.marked(fed), "a look lowers nothing");
            assert!(!word.marked(quiet));
        }
        let mut buf = [0u8; 8];
        assert_eq!(table.read_stream(fed, &mut buf, None), StreamRead::Bytes(3));
        assert!(!word.marked(fed), "read empty");
    }

    /// Of three links that came, a read of one leaves the other two marked: what one read passes
    /// over is found by the next. Turned red by a read that lowers a link it did not read
    /// (`Mark::lower`).
    #[test]
    fn a_read_of_one_row_leaves_the_others_that_came_marked() {
        let (mut alone, _, dials) = lent_dials(3);
        let (mut table, word) = alone.parts();
        for &dial in &dials {
            let _ = table.received(dial, b"in", None).unwrap();
        }
        let mut buf = [0u8; 8];
        for (read, &dial) in dials.iter().enumerate() {
            assert_eq!(
                table.read_stream(dial, &mut buf, None),
                StreamRead::Bytes(2)
            );
            for (at, &other) in dials.iter().enumerate() {
                assert_eq!(word.marked(other), at > read, "link {at}");
            }
        }
    }

    /// Every link open at once takes a bit of its own, whichever rows hold them, the heap's or a
    /// run's, up to one fewer than the word has: what comes to each marks it alone. The next link
    /// takes the shared bit, which marks it from its open whatever it holds and stays raised past
    /// the read that leaves it nothing, so each look at it asks the table. Turned red by two links
    /// open at once on one bit (`Rows::count_from`), a link named on the shared bit while another is
    /// free, or a read that lowers the shared bit (`Mark::lower`).
    #[test]
    fn every_link_open_at_once_takes_a_bit_of_its_own_until_the_shared_one() {
        let (mut alone, _, lent) = lent_dials(16);
        let (mut table, word) = alone.parts();
        let heap: Vec<LinkHandle> = (0..15)
            .map(|_| {
                let dial = table.reserve_open(AppLinkKind::StreamDial, QUEUE);
                let _ = table.opened(dial, ProgramOpen::Up);
                let _ = table.read_stream(dial, &mut [0u8; 4], None);
                dial
            })
            .collect();
        let links: Vec<LinkHandle> = lent.iter().chain(&heap).copied().collect();
        assert_eq!(
            links.len(),
            31,
            "CONTROL: one link for each bit but the shared one"
        );
        for &link in &links {
            let _ = table.received(link, b"in", None).unwrap();
            for &other in &links {
                assert_eq!(word.marked(other), other == link);
            }
            let read = table.read_stream(link, &mut [0u8; 8], None);
            assert_eq!(read, StreamRead::Bytes(2));
        }

        let shared = table.reserve_open(AppLinkKind::StreamDial, QUEUE);
        let _ = table.opened(shared, ProgramOpen::Up);
        assert_eq!(
            table.read_stream(shared, &mut [0u8; 4], None),
            StreamRead::Empty
        );
        assert!(word.marked(shared), "marked with nothing to read");
        assert!(!table.poll_readable(shared, None), "CONTROL: nothing came");
        let _ = table.received(shared, b"in", None).unwrap();
        let read = table.read_stream(shared, &mut [0u8; 8], None);
        assert_eq!(read, StreamRead::Bytes(2));
        assert!(word.marked(shared), "a read leaves the shared bit");
        assert!(
            links.iter().all(|&link| !word.marked(link)),
            "CONTROL: the shared bit is no other link's"
        );
    }

    /// A link stays on its bit while others come and go beside it, as many as the word has bits
    /// and more: none of them is named on its bit, so none lowers its mark as it is named. Turned
    /// red by a count that does not pass over the bits of the links open
    /// (`ReadyWord::count_from`).
    #[test]
    fn a_link_named_beside_one_marked_never_takes_its_bit() {
        let mut alone = Alone::new();
        let (mut table, word) = alone.parts();
        let held = table.reserve_open(AppLinkKind::StreamDial, QUEUE);
        let _ = table.opened(held, ProgramOpen::Up);
        let _ = table.received(held, b"in", None).unwrap();
        for at in 0..2 * u32::BITS {
            let passing = table.reserve_open(AppLinkKind::StreamDial, QUEUE);
            assert!(word.marked(held), "named {at} after it");
            assert!(!word.marked(passing), "{at}: named with nothing to read");
            let _ = table.opened(passing, ProgramOpen::Refused);
            assert!(word.marked(passing), "CONTROL: its end marks it");
            let _ = table.release(passing);
        }
    }

    /// The count a link is named by is the first from the next whose bit no open link holds, the
    /// shared bit passed over while another is free and taken where none is. Turned red by a count
    /// that reads its bit off another place than its low five bits (`ReadyWord::bit_of`) or a
    /// count that lands on a held bit (`ReadyWord::count_from`).
    #[test]
    fn a_count_lands_on_the_first_bit_no_open_link_holds() {
        let shared = 1u32 << (u32::BITS - 1);
        assert_eq!(ReadyWord::count_from(1, 0), 1);
        assert_eq!(ReadyWord::count_from(1, 0b110), 3);
        assert_eq!(
            ReadyWord::count_from(31, 0),
            32,
            "the shared bit passed over"
        );
        assert_eq!(
            ReadyWord::count_from(33, !shared & !1),
            64,
            "the one free bit"
        );
        assert_eq!(
            ReadyWord::count_from(33, !shared),
            63,
            "none free: the shared one"
        );
        for count in [1u64, 31, 32, 95] {
            let handle = Place::at(0, 7).name(count);
            assert_eq!(
                ReadyWord::bit_of(handle),
                1 << (count % 32),
                "count {count}"
            );
        }
    }

    /// A read that leaves something queued does not lower its row's mark, so the next step reads
    /// the rest; one that reads the queue empty does. A stream read past its buffer and a datagram
    /// with another behind it alike. Turned red by a read that lowers the mark over what it left
    /// (`Link::lower_if_read`), or leaves it on the row it read empty.
    #[test]
    fn a_read_that_leaves_something_queued_leaves_its_row_marked() {
        let (mut alone, _, dials) = lent_dials(2);
        let (mut table, word) = alone.parts();
        let stream = dials[0];
        let _ = table.received(stream, &[1u8; 10], None).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(
            table.read_stream(stream, &mut buf, None),
            StreamRead::Bytes(4)
        );
        assert!(word.marked(stream), "six bytes are left");
        let mut rest = [0u8; 64];
        assert_eq!(
            table.read_stream(stream, &mut rest, None),
            StreamRead::Bytes(6)
        );
        assert!(!word.marked(stream), "read empty");

        let queue = Quota::at_most(64);
        let (_lent, queues) = lent_storage(1, 0, queue);
        let mut alone = Alone::new();
        let (mut table, word) = alone.parts();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let datagram = table
            .reserve_open_lent(AppLinkKind::Datagram, queue, lender)
            .unwrap();
        let _ = table.opened(datagram, ProgramOpen::Up);
        let _ = table.received(datagram, b"one", None).unwrap();
        let _ = table.received(datagram, b"two", None).unwrap();
        let read = |table: &mut HeldTable<'_>| table.read_datagram(datagram, None, |_| ());
        assert!(matches!(read(&mut table), DatagramRead::Datagram(_)));
        assert!(word.marked(datagram), "a datagram is left");
        assert!(matches!(read(&mut table), DatagramRead::Datagram(_)));
        assert!(!word.marked(datagram), "read empty");
        let _ = table.event(datagram, ProgramEvent::Writable).unwrap();
        assert!(matches!(read(&mut table), DatagramRead::Empty));
        assert!(!word.marked(datagram), "found empty");
    }

    /// A datagram of no bytes is one to read: its link is marked and readable until it is read, and
    /// one behind it keeps the mark. Turned red by a link asked what it holds by the count of its
    /// bytes alone (`Link::holds_nothing`, `HeldTable::read_datagram`).
    #[test]
    fn a_datagram_of_no_bytes_is_input_until_it_is_read() {
        let mut alone = Alone::new();
        let (mut table, word) = alone.parts();
        let link = open_datagram_under(&mut table, Quota::at_most(64));
        let _ = table.received(link, b"", None).unwrap();
        let _ = table.received(link, b"", None).unwrap();
        assert_eq!(table.queued_bytes(link), 0, "CONTROL: no byte is counted");
        for behind in [true, false] {
            assert!(word.marked(link) && table.poll_readable(link, None));
            let read = table.read_datagram(link, None, |datagram| datagram.len());
            assert!(matches!(read, DatagramRead::Datagram(0)));
            assert_eq!(word.marked(link), behind);
        }
        assert!(!table.poll_readable(link, None));
    }

    /// A listener is marked while a link it accepted waits to be taken, of two accepted until the
    /// second is, and the link accepted marks its own row with its bytes. Turned red by a take of
    /// an accepted link that lowers its listener's mark over the one behind (`next_accepted`), or
    /// leaves it with none behind.
    #[test]
    fn a_listener_is_marked_until_its_last_accepted_link_is_taken() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(2, 1, queue);
        let mut alone = Alone::new();
        let (mut table, word) = alone.parts();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let listener = table
            .reserve_lent(AppLinkKind::StreamListen, queue, lender)
            .unwrap();
        let _ = table.opened(listener, ProgramOpen::Up);
        let next = |table: &mut HeldTable<'_>| table.next_accepted(listener, None, |link, _| link);
        assert_eq!(next(&mut table), AcceptRead::Empty);
        assert!(!word.marked(listener), "none accepted");
        let (first, _) = table.accepted(listener, "tcp/198.51.100.9:40005").unwrap();
        let (second, _) = table.accepted(listener, "tcp/198.51.100.9:40006").unwrap();
        assert!(word.marked(listener));
        assert_eq!(next(&mut table), AcceptRead::Accepted(first));
        assert!(word.marked(listener), "the second waits");
        assert_eq!(next(&mut table), AcceptRead::Accepted(second));
        assert!(!word.marked(listener), "none left");
    }

    /// The end of a link is something to read: a close the program reports, its answer closed or
    /// failed to a send, and the close of a link accepted and not taken, each with no byte beside
    /// it, marks the link, and a read that finds the end leaves it so. Turned red by an end that
    /// wakes no side of the link (`Link::drive`), or a read that lowers the mark of a link that
    /// ended (`Link::is_readable`).
    #[test]
    fn an_end_alone_marks_the_row_and_stays() {
        let (mut alone, _, dials) = lent_dials(3);
        let (mut table, word) = alone.parts();
        let [closed, refuses, fails] = dials[..] else {
            unreachable!("three dials")
        };
        let _ = table.event(closed, ProgramEvent::Closed).unwrap();
        for (link, answer) in [(refuses, ProgramSend::Closed), (fails, ProgramSend::Failed)] {
            let SendGate::Go(ticket) = table.begin_send(link, None) else {
                unreachable!("the link is up")
            };
            let _ = table.send_answered(ticket, 1, answer);
        }
        for link in [closed, refuses, fails] {
            assert!(word.marked(link));
            let end = table.read_stream(link, &mut [0u8; 4], None);
            assert_eq!(end, StreamRead::End);
            assert!(word.marked(link), "an end is never read off");
        }
    }

    /// The program's answer to a dial marks the dial whichever it is and whenever it comes: up in
    /// the open's call, up later, refused. A dial taking the row of a link that ended marked is not
    /// marked by it. Turned red by an answer that wakes no side of the link and so marks nothing
    /// (`HeldTable::opened`, `HeldTable::event`).
    #[test]
    fn an_answer_to_a_dial_marks_its_row_and_a_row_taken_anew_is_unmarked() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = lent_storage(3, 0, queue);
        let mut alone = Alone::new();
        let (mut table, word) = alone.parts();
        let lender = table.lend_rows(queues, || None).expect("a tag");
        let dial = |table: &mut HeldTable<'_>| {
            table
                .reserve_open_lent(AppLinkKind::StreamDial, queue, lender)
                .unwrap()
        };
        let (now, later, refused) = (dial(&mut table), dial(&mut table), dial(&mut table));
        let _ = table.opened(now, ProgramOpen::Up);
        let _ = table.opened(later, ProgramOpen::Pending);
        let _ = table.opened(refused, ProgramOpen::Refused);
        assert!(word.marked(now) && word.marked(refused));
        assert!(!word.marked(later), "an open still under way");
        assert_eq!(table.poll_open(later, None), OpenProgress::Opening);
        let _ = table.event(later, ProgramEvent::Connected).unwrap();
        assert!(word.marked(later));

        let _ = table.release(refused);
        let again = dial(&mut table);
        assert!(!word.marked(again), "the row's last link ended");
    }

    /// A row a look finds marked shows it what the program wrote before the mark, in every
    /// schedule and every store each read may take that the model checker searches. Turned red by
    /// a mark with no release (`Mark::raise`) or a look with no acquire (`ReadyWord::marked`).
    #[cfg(feature = "model")]
    #[test]
    fn a_row_found_marked_shows_what_was_written_before_its_mark() {
        use wz_host_sync::atomic::{AtomicU32, Ordering as Order};
        use wz_host_sync::{model, spawn_fn};
        model::check(|| {
            let shared = Arc::new((AtomicU32::new(0), ReadyWord::new()));
            let program = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    shared.0.store(42, Order::Relaxed);
                    mark_in(&shared.1).raise();
                })
                .expect("a thread of the model")
            };
            if shared.1.marked(in_row_3()) {
                assert_eq!(
                    shared.0.load(Order::Relaxed),
                    42,
                    "the row was found marked and what came before the mark was not"
                );
            }
            program.join();
        });
    }

    /// Two stages raised at once, with no lock held, leave the higher one in every schedule the
    /// model checker searches: a session whose links count no calls raises its stages so, from each
    /// thread that closes it, and a stage lost there is a close that is never seen to end. Turned
    /// red by a raise that reads the word and writes it apart ([`LinkCallsWord::raise`]).
    #[cfg(feature = "model")]
    #[test]
    fn two_stages_raised_at_once_leave_the_higher() {
        use wz_host_sync::{model, spawn_fn};
        model::check(|| {
            let word = Arc::new(LinkCallsWord::new());
            let still = CallsStill::none_counted();
            word.raise(1, &still);
            let first = {
                let word = Arc::clone(&word);
                spawn_fn(move || {
                    let still = CallsStill::none_counted();
                    word.raise(4, &still);
                    word.raise(6, &still);
                })
                .expect("a thread of the model")
            };
            word.raise(3, &still);
            first.join();
            let stands = word.load(Ordering::Acquire);
            assert_eq!(
                LinkCallsWord::stage(stands),
                6,
                "the stage the first came to"
            );
        });
    }

    /// Of a session whose links count no calls, what one thread leaves to do stands beside the stage
    /// another raises at once, with no lock held, and is taken back beside one raised at once, in
    /// every schedule the model checker searches. Turned red by any of the three writes made as a
    /// read and a write apart.
    #[cfg(feature = "model")]
    #[test]
    fn what_is_left_and_a_stage_written_at_once_both_stand() {
        use wz_host_sync::{model, spawn_fn};
        model::check(|| {
            let word = Arc::new(LinkCallsWord::new());
            let still = CallsStill::none_counted();
            let raises = |stage: u8| {
                let word = Arc::clone(&word);
                spawn_fn(move || word.raise(stage, &CallsStill::none_counted()))
                    .expect("a thread of the model")
            };
            let closer = raises(2);
            word.leave(&still);
            closer.join();
            let stands = word.load(Ordering::Acquire);
            assert!(LinkCallsWord::left(stands), "what is left");
            assert_eq!(LinkCallsWord::stage(stands), 2, "the stage");

            let closer = raises(3);
            word.take_left(&still);
            closer.join();
            assert_eq!(word.load(Ordering::Acquire), 3, "the stage alone");
        });
    }

    /// The link the model checker's searches mark: the one in row 3 of a run.
    #[cfg(feature = "model")]
    fn in_row_3() -> LinkHandle {
        Place::at(1, 3).name(1)
    }

    #[cfg(feature = "model")]
    fn mark_in(word: &ReadyWord) -> Mark<'_> {
        Mark::of(word, in_row_3())
    }

    /// Bytes the program brings while a step reads the row empty, in every schedule the model
    /// checker searches: whichever comes first, the row is left marked where it holds bytes.
    /// `raised_within` and `lowered_within` say whether each side moves the mark inside the hold of
    /// the table it moved the bytes in, the program after it wrote them, as `Link::wake` and
    /// `Link::lower_if_read` do.
    #[cfg(feature = "model")]
    fn search_a_read_beside_a_write(raised_within: bool, lowered_within: bool) {
        use wz_host_sync::{model, spawn_fn, Mutex};
        model::check(move || {
            let shared = Arc::new((Mutex::new(1u32), ReadyWord::new()));
            mark_in(&shared.1).raise();
            let program = {
                let shared = Arc::clone(&shared);
                spawn_fn(move || {
                    let (queued, word) = &*shared;
                    if !raised_within {
                        mark_in(word).raise();
                    }
                    let mut queued = queued.lock();
                    *queued += 1;
                    if raised_within {
                        mark_in(word).raise();
                    }
                })
                .expect("a thread of the model")
            };
            let (queued, word) = &*shared;
            if word.marked(in_row_3()) {
                let mut left = queued.lock();
                *left = 0;
                if lowered_within {
                    mark_in(word).lower();
                }
                drop(left);
                if !lowered_within {
                    mark_in(word).lower();
                }
            }
            program.join();
            assert!(
                *queued.lock() == 0 || word.marked(in_row_3()),
                "bytes are queued and no mark says so"
            );
        });
    }

    /// No schedule loses input: the mark moves with the bytes, in one hold of the table.
    #[cfg(feature = "model")]
    #[test]
    fn a_row_left_holding_bytes_is_left_marked_in_every_schedule() {
        search_a_read_beside_a_write(true, true);
    }

    /// CONTROL: a mark lowered once the hold that read the row empty is let go of lowers what came
    /// since.
    #[cfg(feature = "model")]
    #[test]
    #[should_panic(expected = "bytes are queued and no mark says so")]
    fn a_mark_lowered_outside_the_hold_loses_input() {
        search_a_read_beside_a_write(true, false);
    }

    /// CONTROL: a mark raised before the bytes are written is lowered by a read that finds none.
    #[cfg(feature = "model")]
    #[test]
    #[should_panic(expected = "bytes are queued and no mark says so")]
    fn a_mark_raised_before_the_write_loses_input() {
        search_a_read_beside_a_write(false, true);
    }

    /// A listener takes its accepted links oldest first wherever their rows lie, none of another
    /// listener's; with none of its own waiting it keeps its waker, which the next accept wakes,
    /// whether or not another listener's link waits. A handle of no listener, 0 among them, ends
    /// it. Turned red by a walk that takes the first row it meets (`next_accepted`'s order), one
    /// that takes another listener's link, or a listener with none waiting answered as ended.
    #[test]
    fn a_listener_takes_its_own_accepted_links_oldest_first_in_one_walk() {
        const QUEUE: Quota = Quota::at_most(64);
        let mut alone = Alone::new();
        let mut table = alone.held();
        let first = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let second = table.reserve(AppLinkKind::StreamListen, QUEUE);
        let _ = table.opened(first, ProgramOpen::Up);
        let _ = table.opened(second, ProgramOpen::Up);
        let next = |table: &mut HeldTable<'_>, listener, waker: Option<&Waker>| {
            table.next_accepted(listener, waker, |link, _| link)
        };
        let accept = |table: &mut HeldTable<'_>, listener, remote: &str| {
            table.accepted(listener, remote).unwrap().0
        };
        let a = accept(&mut table, first, "tcp/198.51.100.9:40001");
        let b = accept(&mut table, first, "tcp/198.51.100.9:40002");
        let c = accept(&mut table, first, "tcp/198.51.100.9:40003");
        assert_eq!(next(&mut table, first, None), AcceptRead::Accepted(a));
        assert_eq!(next(&mut table, first, None), AcceptRead::Accepted(b));
        // The row `a` held is free again, ahead of `c`'s: the link accepted next takes it.
        let effects = table.release(a);
        let _ = perform(&mut table, effects);
        let _ = table.close_done(a);
        let d = accept(&mut table, first, "tcp/198.51.100.9:40004");
        let other = accept(&mut table, second, "tcp/198.51.100.9:40005");
        assert_eq!(
            next(&mut table, first, None),
            AcceptRead::Accepted(c),
            "the oldest"
        );
        assert_eq!(next(&mut table, first, None), AcceptRead::Accepted(d));

        let (count, waker) = counter();
        assert_eq!(
            next(&mut table, first, Some(&waker)),
            AcceptRead::Empty,
            "another listener's link waits, none of its own"
        );
        let effects = table.accepted(first, "tcp/198.51.100.9:40006").unwrap().1;
        assert_eq!(perform(&mut table, effects).wakes, HANDED);
        assert_eq!(
            count.0.load(Ordering::SeqCst),
            1,
            "the accept woke the waiting listener"
        );
        assert_eq!(next(&mut table, second, None), AcceptRead::Accepted(other));
        for unknown in [0, a] {
            assert_eq!(next(&mut table, unknown, None), AcceptRead::End);
        }
    }
}
