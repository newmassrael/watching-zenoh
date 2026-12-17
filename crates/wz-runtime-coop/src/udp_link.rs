// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over UDP datagrams, written once for every stack that has BSD-style
//! sockets under a cooperative loop.
//!
//! A platform supplies a [`DatagramSocket`]: bind, send, and the three ways of taking a datagram
//! (wait for one, take one that is queued, wait and take in one call). Everything above the socket
//! is the same on every platform and is here: [`DatagramFlow`] is the datagram flow of the one
//! link body every stack opens (`crate::link_body::LinkBody`), which answers the session's outbound
//! [`BoxedLinkDriver`] and the drive loop's [`SessionDatagramLink`] over one socket through it.
//!
//! Zephyr's sockets (`wz-runtime-zephyr`) and the host's (`wz-runtime-posix`) are the two sockets
//! that exist. They were one copy of this code each until the host needed it: a stack brings a
//! socket, not a link, because a second copy of a 400-line piece that decides is the shape the
//! session host rejects: it is written once, over the stack's driver and pump link.
//!
//! The driver holds its socket erased ([`ErasedSocket`]), so it is one type whatever the platform,
//! and its receive buffer and the buffer outbound frames are encoded into are an `RxRegion` and a
//! `TxRegion`, of the heap on the heap profile and of the image's byte tables on the slot one, where
//! a datagram costs no allocation either way.

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::fmt::Debug;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

// The heap profile's forms (a port's `Vec`s) exist only in the heap profile: under `session-slot`
// the crate does not link `alloc` at all, which `lib.rs` keeps so that a use creeping back into the
// slot profile is a compile error and not a silent allocation.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use crate::link_cells::{CellRc, CountKind, OneTask};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use alloc::vec::Vec;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use core::sync::atomic::Ordering;

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::bounded::{BoundedVec, Lent, OnUse, SeqsGrow, Storage};
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::byte_cells::ByteBuf;
use wz_session_core::byte_cells::CellFlag;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::byte_cells::LentByteCells;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::datagram_peer::is_init_syn;
use wz_session_core::datagram_peer::{ForeignCounts, PeerBinding};
#[cfg(feature = "fragment-pacing")]
use wz_session_core::fragment_pacing::FragmentPacer;
use wz_session_core::link::records::TxLane;
use wz_session_core::link::{
    LinkDropCause, LinkEnds, LinkSendOutcome, LostCause, TxLent, TxSlot, DEFAULT_LINK_MTU,
    UDP_LINK_MTU,
};
#[cfg(any(feature = "session-unicast-accept", feature = "fragment-pacing"))]
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::runtime_cell::FlagCell;

use crate::datagram_loss::DatagramLoss;
use crate::erased_socket::{DatagramSide, ErasedSocket, HoldsSocket, PlacedSockets, SocketFault};
use crate::link_storage::{RxRegion, TxRegion};
#[cfg(test)]
use crate::session_drive::Locator;
use crate::session_drive::{
    IpLocator, LinkProto, OnUnit, PostedRead, LONGEST_IPV4_LOCATOR_LEN, LONGEST_IP_LOCATOR_LEN,
};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::{LinkWaits, NoWaits, WaitOn};
// The traits the docs name: a flow answers them through the link body it is a variant of.
#[cfg(doc)]
use crate::session_drive::SessionDatagramLink;
#[cfg(doc)]
use wz_session_core::link::BoxedLinkDriver;

/// The receive buffer of a datagram link no preset sizes: the zenoh preset's, its link's declared
/// MTU ([`UDP_MAX_MTU`](wz_session_core::link::UDP_MAX_MTU)). A datagram longer than a link's
/// buffer is told cut by the receive ([`Received::cut`]) and refused whole; a preset that declares
/// another size gives it to the links it opens (`IpLinks::with_rx_capacity`).
pub const UDP_RX_CAPACITY: usize = wz_session_core::link::UDP_MAX_MTU as usize;

/// How long one pass of the drive loop waits for its link's socket to have a datagram. It bounds
/// the loop's timers (the lease, the keep-alive, the retransmissions), which are looked at once
/// per pass, so it is as long as the loop has always slept between passes: a quiet link costs the
/// same, a datagram costs none of it. A socket bounds its blocking reads by it
/// ([`DatagramSocket::times_out`]).
pub const SERVICE_WAIT_MS: c_int = 1;

/// A datagram a socket took into the caller's buffer: how many bytes it wrote there, the address
/// and port it came from, and whether those bytes are all of it.
///
/// A datagram longer than the buffer is cut to it ([`Self::cut`]). The socket learns so from what
/// its stack's receive answers (POSIX `recvmsg`'s `MSG_TRUNC`, Winsock's `WSAEMSGSIZE`, the length
/// Zephyr's `recvfrom` gives when asked with `MSG_TRUNC`), never by reading the datagram twice:
/// a link reads none of a cut datagram's bytes, and counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Received {
    /// How many bytes of the buffer it wrote.
    pub len: usize,
    /// The address and port it came from.
    pub from: SocketAddr,
    /// Whether the datagram was longer than the buffer, so the bytes written are only its head.
    pub cut: bool,
}

impl Received {
    /// A datagram of `len` bytes from `from`, all of it in the buffer.
    pub const fn whole(len: usize, from: SocketAddr) -> Self {
        Self {
            len,
            from,
            cut: false,
        }
    }

    /// A datagram from `from` longer than the buffer, of which the buffer's `len` bytes were
    /// written.
    pub const fn cut_to(len: usize, from: SocketAddr) -> Self {
        Self {
            len,
            from,
            cut: true,
        }
    }

    /// A datagram of `datagram` bytes from `from` copied into a buffer of `room` bytes: whole
    /// when it fits, else cut to the buffer.
    pub const fn copied(datagram: usize, room: usize, from: SocketAddr) -> Self {
        if datagram > room {
            Self::cut_to(room, from)
        } else {
            Self::whole(datagram, from)
        }
    }
}

/// What a read of one datagram into a room hands on: all of it, which fit the room, or the head
/// of one longer than the room, all the room took of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadDatagram<'a> {
    /// The whole datagram.
    Whole(&'a [u8]),
    /// The head of a datagram longer than the room it was read into.
    Cut(&'a [u8]),
}

/// One UDP socket of a platform's network stack, IPv4 or IPv6 as the address it is bound to is,
/// bound to an explicit local address (the one the link's locator names). Only the one thread
/// that drives the link touches it.
///
/// The family is the address's, as zenoh-pico opens a socket of the family its locator resolved
/// to (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @
/// `socket(endpoint._iptcp->ai_family`): a socket bound to an IPv6 address sends to and receives
/// from IPv6 addresses, and a stack without the family refuses the bind.
pub trait DatagramSocket: Sized {
    /// Why a call failed, as the platform reports it. `Copy`, because the driver keeps the last
    /// receive failure for the deploy to report.
    type Error: Copy + Debug;

    /// The network a socket of this type is opened in, a value the stack of these sockets holds
    /// and hands each bind, as a stack holds the dial its streams are opened by: `()` for a
    /// platform whose sockets are opened by a call that needs nothing more (a POSIX host's,
    /// Zephyr's), the handle of the one stack instance where a socket is made inside that
    /// instance's state (lwIP's).
    type Net: Clone + 'static;

    /// Open a socket of `at`'s family in `net` and bind it to `at`; port 0 has the stack choose
    /// one, as a dialling link needs, and [`Self::local`] then names the port it chose, never the 0.
    fn bind(net: &Self::Net, at: SocketAddr) -> Result<Self, Self::Error>;

    /// The address and port this socket is bound to.
    fn local(&self) -> SocketAddr;

    /// The address and port this socket's end is named by toward `peer`: [`Self::local`], the
    /// provided answer, unless the socket is bound on every address of a node of several, where a
    /// stack that routes can name the address it reaches `peer` from. Asked for the link of each
    /// peer that reads a socket a listener holds (`crate::udp_lanes::LaneSocket`), whose ends are
    /// that peer's and the address the node answers it from.
    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        let _ = peer;
        self.local()
    }

    /// Name to `each` the NICs that hold `address`, the end a link over this socket is named
    /// by, as the stack the socket lives in knows them, and answer whether the stack could say:
    /// asked once, when the link is made, for the subject the link reports (`link-interfaces`).
    /// A stack that answers `true` and names none says no NIC holds the address; `false` is
    /// undetermined, which a rule narrowed by `interfaces` reads as matching. A socket over
    /// another names its own's answer. The provided answer is `false`.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        let _ = (address, each);
        false
    }

    /// Send one datagram to `to`, an address of the socket's family. A short or refused send is
    /// an error: UDP either takes the whole datagram or none of it.
    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Block until a datagram is queued or `timeout_ms` has passed, and return at once when one
    /// already is. A failed wait is the same as a quiet socket here: the receive that follows
    /// reads and reports the error.
    fn wait_readable(&self, timeout_ms: c_int);

    /// Whether [`Self::recv_waiting`] can wait: a blocking read of this socket gives up after
    /// [`SERVICE_WAIT_MS`].
    fn times_out(&self) -> bool;

    /// Whether [`Self::set_receive_timeout`] can take a value. A constant, so that a link over a
    /// socket that cannot compiles the loop's deadline arithmetic out
    /// ([`SessionDatagramLink::uses_wake_budget`]) and an image over it is the image it was.
    const CAN_SET_RECEIVE_TIMEOUT: bool = false;

    /// Bound every blocking read of this socket by `ms` milliseconds from now on, in place of the
    /// [`SERVICE_WAIT_MS`] it was opened with. `true` when the socket took it.
    ///
    /// The provided form takes none, so a socket that cannot is waited on for the one tick it
    /// always was. A socket that can lets the link sleep until the session's next deadline
    /// ([`SessionDatagramLink::service_within`]) instead of waking every tick.
    fn set_receive_timeout(&self, ms: c_int) -> bool {
        let _ = ms;
        false
    }

    /// Whether [`Self::hold_for`] holds its caller. A constant, so a build can refuse at its open
    /// a session whose senders would wait in place on a link over a socket that cannot
    /// (`fragment-pacing`).
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = false;

    /// Hold the caller up to `timeout_us` microseconds, and answer whether the socket could and
    /// how many microseconds the hold took, measured on the socket's platform: the wait of a
    /// sender that waits in place for room on a link that paces its fragments, whose ring frees at
    /// the due of the fragment it keeps first (`fragment-pacing`). The same contract as a
    /// stream's wait for its room (`StreamSocket::wait_writable`): the socket waits and measures,
    /// and the link reads the time only as what the hold took. The provided answer is
    /// `(false, 0)`, a socket that cannot hold, over which a full ring answers congestion at once.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (false, 0)
    }

    /// Whether `error`, from a receive, says the link over the socket ended, and why: what
    /// [`SessionDatagramLink::lost`] tells the session. A socket of the platform's has no
    /// connection to lose, so the provided answer is no and its peer's silence is the lease's to
    /// judge; a socket over a transport that ends its links (the program's) says so, as the
    /// stream twin does (`StreamSocket::lost_cause_of`).
    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        let _ = error;
        None
    }

    /// Whether `error`, from a send, lost that datagram alone, and why: the socket had no room
    /// for it now and takes the next once it has ([`LinkDropCause::NoRoom`]), or it was longer
    /// than the socket sends in one ([`LinkDropCause::Oversize`]). `None` is a send after which
    /// the socket sends no more, which ends the link's writer ([`LinkDropCause::WriterGone`]). The
    /// provided answer is `None`, as a socket that cannot tell the two apart answers.
    fn lost_datagram(error: &Self::Error) -> Option<DatagramLoss> {
        let _ = error;
        None
    }

    /// Wait up to the socket's receive timeout for a datagram and take it into `buf` in the same
    /// call: `Ok(None)` when the timeout ran out, else what it took ([`Received`], cut where it was
    /// longer than `buf`). Only for a socket whose [`Self::times_out`] is true: without the timeout
    /// the read would block for ever.
    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error>;

    /// Take one queued datagram into `buf` without blocking: `Ok(None)` when nothing is queued,
    /// else what it took ([`Received`], cut where it was longer than `buf`).
    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error>;

    /// Whether a receive of this socket by its link is posted into the buffer it is given and
    /// completes there after the call returns, as a socket on a completion port does
    /// (docs/size/win-budget/win-io-structure.md section 4.1): the link then receives through
    /// [`Self::recv_posted`], keeps its buffer where it is while a receive is posted
    /// ([`Self::posted_read`]), takes a completed datagram as the one a wait kept for the next
    /// receive, and makes no receive of its own while it waits. The provided answer is no; a build
    /// whose sockets all answer so leaves out the `posted-reads` feature and compiles none of it,
    /// and such a build refuses a socket that says yes.
    ///
    /// A stack whose sockets say so lends its links receive buffers that lie apart from the link
    /// (a table's, the heap's), so that no move of the link moves the bytes a posted receive writes.
    const COMPLETES_INTO_BUFFER: bool = false;

    /// Take the datagram a receive posted into `buf` completed with, or post one: its length and
    /// source, at the front of `buf` (a receive that completed, in the call that posted it or
    /// since), or `Ok(None)` while a receive of `buf` is posted and has not completed. A call that
    /// answers otherwise leaves no receive posted: the next call posts the next one. Asked only of
    /// a socket that completes into the buffer ([`Self::COMPLETES_INTO_BUFFER`]); the provided form
    /// is [`Self::try_recv`].
    ///
    /// # Safety
    ///
    /// After a call that answers `Ok(None)`, the socket may write `buf` until a later call
    /// answers otherwise or the socket is dropped. Until then the caller hands the next call the
    /// same `buf`, the same address and length, reads and writes none of its bytes, keeps them
    /// where they lie and lets them go only after the socket is dropped; the socket's drop ends a
    /// receive still posted before it returns.
    unsafe fn recv_posted(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        self.try_recv(buf)
    }

    /// Where the receive the socket last posted ([`Self::recv_posted`]) stands. The provided
    /// answer is that none is, which a socket whose receives complete in the call answers always.
    fn posted_read(&self) -> PostedRead {
        PostedRead::None
    }

    /// The longest datagram a socket that lends each datagram where it queued it holds whole
    /// ([`Self::lend_recv`]): a link over such a socket holds no receive buffer of its own and
    /// names this as the batch it receives. `None` for a socket that receives into the buffer
    /// its link hands it, the provided answer. A constant, so a link over a socket that does not
    /// lend compiles none of the lending.
    const LENT_CAPACITY: Option<usize> = None;

    /// What a link over a socket of this type is ([`DatagramLink`]): a `udp/` link, the provided
    /// answer, or one whose datagrams cross a layer of the socket's own (a `dtls/` link's
    /// records), which names its kind and the longest frame one of its datagrams carries.
    #[cfg(feature = "dtls")]
    const LINK: DatagramLink = DatagramLink::UDP;

    /// Lend the oldest datagram queued to `f` where the socket holds it (a stack's own buffer,
    /// a frame the network interface wrote), with its source: `f` answers whether its reader is
    /// done with it, which takes it off the queue, or not, which leaves it at the head for the
    /// next lend, unchanged (a datagram its session kept). `Ok(false)` when nothing is queued.
    /// Asked only of a socket that lends ([`Self::LENT_CAPACITY`]); the provided form lends
    /// nothing. `f` may send through the socket while it reads.
    fn lend_recv(&self, f: &mut dyn FnMut(&[u8], SocketAddr) -> bool) -> Result<bool, Self::Error> {
        let _ = f;
        Ok(false)
    }

    /// The waits of this platform's sockets ([`LinkWaits`]), which a stack of them waits on its
    /// links with ([`crate::session_drive::SessionLinks::waits`]): one value, made when the stack
    /// is asked for it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Waits: LinkWaits + Clone + Default + 'static;

    /// What a thread other than the link's waits on for this socket's input
    /// ([`SessionDatagramLink::input_wait`]); `None` when the platform gives none, and then a
    /// link over the socket waits in its own loop whatever it was asked.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// How long, in milliseconds, until the socket is to be read whatever input comes: when a
    /// layer of its own keeps a timer that no datagram wakes its owner for (a DTLS port's
    /// handshakes under way, each sending its lost flight again once its timer falls due), `None`
    /// for a socket with none. A read that follows runs what came due; the port over the socket
    /// bounds its owner's wait by it (`LinkListener::step_due_ms`). The provided answer is none.
    #[cfg(all(feature = "dtls", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// The link over `peer` that this socket's port handed up is gone: a socket that keeps a
    /// session of each peer (a DTLS port) tells the peer the session's end and frees its place,
    /// so a peer whose link closed holds none. The provided answer keeps nothing to free.
    #[cfg(all(feature = "dtls", not(feature = "session-slot")))]
    fn forget_peer(&self, peer: SocketAddr) {
        let _ = peer;
    }

    /// Whether a datagram for this socket's link was taken off the stack already, by another
    /// reader of a socket the link shares (a listener's, `PortPeer`), and waits to be read: the
    /// link's owner then steps it at once, where a wait on the stack would not end for it. The
    /// provided answer is no, for a socket that is its link's alone.
    fn holds_datagram(&self) -> bool {
        false
    }

    /// Have `waker` woken as another reader of a socket the link shares with its port (a
    /// listener's, `PortPeer`) takes a datagram for this socket's link off it, where the link had
    /// none waiting: no wait on the socket ends for it. Woken at once where one waits already. The
    /// provided form wakes none, for a socket that is its link's alone.
    #[cfg(feature = "udp-listen")]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        let _ = waker;
    }

    /// Whether a read of this socket's link took a new source off a socket the link shares with
    /// its port (a listener's, `PortPeer`), which waits in the port's book for the port to take
    /// it: no wait on the socket ends for it, so the link's owner asks the port. The provided
    /// answer is no, for a socket that is its link's alone.
    #[cfg(feature = "udp-listen")]
    fn holds_port_source(&self) -> bool {
        false
    }

    /// Whether the platform opens datagram sockets at all. A stack asks before it claims any
    /// buffer, so a `udp/` locator on a stack with none is `LinkOpenError::Unsupported`
    /// (permanent) and never `LinkOpenError::Exhausted` (retried): the stream twin is
    /// `StreamDial::CARRIED`.
    const CARRIED: bool = true;

    /// Whether the platform opens IPv6 sockets: `false` on a stack built without IPv6, whose bind
    /// of an IPv6 address is refused for its family ([`Self::refuses_address`]). A constant, so
    /// that a stack of these sockets says so where an endpoint is read (`Bind::IPV6`,
    /// `SessionLinks::IPV6`) and an image of one carries no reader of IPv6 text.
    const IPV6: bool = true;

    /// Whether `error`, from a [`Self::bind`], says the stack can never open a socket for the
    /// address (the stack has no such family, as an IPv6 address on a stack without IPv6, or the
    /// stack cannot name it): a dial that meets it is `LinkOpenError::Unsupported` and not
    /// retried, where any other failed bind is a socket the stack had none of now. The provided
    /// answer is that it never says so, for a platform whose error does not tell.
    fn refuses_address(error: &Self::Error) -> bool {
        let _ = error;
        false
    }

    /// Whether `error`, from a [`Self::bind`], says another socket holds the address: the open
    /// is `LinkOpenError::AddressInUse`, kept apart from a stack with no socket to give. The
    /// provided answer is that it never says so, for a platform whose error does not tell.
    fn address_in_use(error: &Self::Error) -> bool {
        let _ = error;
        false
    }

    /// Whether the platform answers a host name with the addresses it stands for
    /// ([`Self::resolve`]). A constant, so that the dial of a name over a platform without a
    /// resolver is refused where the endpoint is read, and an image over one carries no resolver.
    const RESOLVES: bool = false;

    /// The addresses the host `name` stands for on the platform's network, each at its port,
    /// written to the front of `found` in the order the platform's resolver answers them: how
    /// many. `0` when the resolver answers none or fails, and on a platform without one
    /// ([`Self::RESOLVES`]). The name is one `crate::locator_text::read_dial_target` read, so a
    /// resolver is handed it whole, with no byte a C string would end at. It blocks for as long
    /// as the resolver takes, so a link's dial asks it as it begins and nothing on a link's way
    /// does.
    fn resolve(name: &crate::locator_text::NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
        let _ = (name, found);
        0
    }

    /// Hands this socket to `keep`, which keeps it in what it makes: every link over a socket is
    /// made through this ([`DatagramFlow`]'s constructors). The provided form calls `keep`; a socket
    /// type of which no value exists answers with no body ([`NoDatagram`], [`NoDatagramOf`]),
    /// so no image compiles the making of a link over it. That making declares a link written in
    /// its place, and an unoptimised build keeps, for a type with no value, the compiler's message
    /// naming the type by its crate's path.
    fn kept_by<R>(self, keep: impl FnOnce(Self) -> R) -> R {
        keep(self)
    }
}

/// A failed [`DatagramSocket::bind`] as the stack's refusal to open the link: permanent for an
/// address the socket can never have ([`DatagramSocket::refuses_address`]), an address another
/// socket holds ([`DatagramSocket::address_in_use`]), and otherwise a stack with no socket to
/// give; the last two are retried.
pub fn bind_refused<S: DatagramSocket>(
    error: S::Error,
) -> wz_session_core::transport_refusal::LinkOpenError {
    if S::refuses_address(&error) {
        wz_session_core::transport_refusal::LinkOpenError::Unsupported
    } else if S::address_in_use(&error) {
        wz_session_core::transport_refusal::LinkOpenError::AddressInUse
    } else {
        wz_session_core::transport_refusal::LinkOpenError::Exhausted
    }
}

/// The datagram socket of a stack that carries none: an image whose links are all streams names it
/// for the `U` of `IpStack`, and every `udp/` dial is `LinkOpenError::Unsupported`. There is no
/// value of it, as there is none of `NoStream`.
#[derive(Debug, Clone, Copy)]
pub enum NoDatagram {}

impl DatagramSocket for NoDatagram {
    type Error = ();

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Waits = NoWaits;

    const CARRIED: bool = false;

    // A socket that opens nothing opens no IPv6 address either.
    const IPV6: bool = false;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Err(())
    }

    fn kept_by<R>(self, _keep: impl FnOnce(Self) -> R) -> R {
        match self {}
    }

    fn local(&self) -> SocketAddr {
        match *self {}
    }

    fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
        match *self {}
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        match *self {}
    }

    fn times_out(&self) -> bool {
        match *self {}
    }

    fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match *self {}
    }

    fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match *self {}
    }
}

/// The datagram socket of a stack on a platform whose sockets are `U`, in a build that links no
/// datagram link: every `udp/` dial and listener is `LinkOpenError::Unsupported`, as on a stack
/// that carries none ([`NoDatagram`]), and no link over `U` is made, while the stack's other
/// links are waited on with `U`'s waits. There is no value of it.
pub struct NoDatagramOf<U> {
    never: core::convert::Infallible,
    _socket: core::marker::PhantomData<fn() -> U>,
}

impl<U: DatagramSocket> DatagramSocket for NoDatagramOf<U> {
    type Error = ();

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Waits = U::Waits;

    const CARRIED: bool = false;

    // A socket that opens nothing opens no IPv6 address either.
    const IPV6: bool = false;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Err(())
    }

    // No address is ever opened, so a refused bind is never one to try again.
    fn refuses_address(_error: &()) -> bool {
        true
    }

    // The platform resolves a name for the stack's other links, as its waits wait on them.
    const RESOLVES: bool = U::RESOLVES;

    fn resolve(name: &crate::locator_text::NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
        U::resolve(name, found)
    }

    fn kept_by<R>(self, _keep: impl FnOnce(Self) -> R) -> R {
        match self.never {}
    }

    fn local(&self) -> SocketAddr {
        match self.never {}
    }

    fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
        match self.never {}
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        match self.never {}
    }

    fn times_out(&self) -> bool {
        match self.never {}
    }

    fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match self.never {}
    }

    fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match self.never {}
    }
}

/// The unspecified address of `ip`'s family: `0.0.0.0` or `::`.
pub const fn unspecified_like(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    }
}

/// What a socket that dials `peer` is bound to, on a node whose own address is `local`: `local`
/// when it is of the peer's family, else the unspecified address of the peer's family, and port
/// 0 either way, so the stack chooses the port and, for the unspecified address, the source too.
/// A node bound to one family still dials the other where its stack carries it, as zenoh-pico's
/// Zephyr link binds nothing before it sends and its stack picks the source of the peer's family
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @ `_z_udp_zephyr_open`).
pub const fn dial_bind(local: IpAddr, peer: SocketAddr) -> SocketAddr {
    let ip = match (local, peer.ip()) {
        (IpAddr::V4(_), IpAddr::V4(_)) | (IpAddr::V6(_), IpAddr::V6(_)) => local,
        (_, other) => unspecified_like(other),
    };
    SocketAddr::new(ip, 0)
}

/// Whether a link of `proto` from `local` to `peer` names both its ends in the pair of locators a
/// reader of the build keeps them in, held to
/// [`LinkEndpoints::BOUND`](wz_session_core::link::LinkEndpoints::BOUND): this engine refuses a
/// link that does not where it admits it, so no link stands with an end its reports would refuse.
/// A face's row holds an IP end as its address, so a build whose pair is of `String`s admits
/// every IP link.
pub fn ends_fit(proto: LinkProto, local: SocketAddr, peer: SocketAddr) -> bool {
    ends_fit_within(
        wz_session_core::link::LinkEndpoints::BOUND,
        proto,
        local,
        peer,
    )
}

/// Whether both ends of a link of `proto` from `local` to `peer` are written in at most `bound`
/// bytes each, every pair when there is no bound. Every IPv4 end fits a bound the build admits; a
/// bound that holds the longest IPv6 end answers at compile time, and only a shorter one writes the
/// ends to measure them.
fn ends_fit_within(
    bound: Option<usize>,
    proto: LinkProto,
    local: SocketAddr,
    peer: SocketAddr,
) -> bool {
    bound.is_none_or(|bound| {
        bound >= LONGEST_IP_LOCATOR_LEN
            || [local, peer]
                .into_iter()
                .all(|at| IpLocator { proto, at }.text().demanded() <= bound)
    })
}

/// Whether a datagram link over `socket` to `peer` names both its ends in the rows of the build
/// ([`ends_fit`]), asked of what the link is made of before it is made; `true` while the peer is
/// not known yet (an accepting link, which takes a peer only when its ends fit). A socket of a stack
/// without IPv6 ([`DatagramSocket::IPV6`]) has IPv4 ends alone, which every bound a build admits
/// holds, so its answer writes no end to measure it.
pub fn datagram_ends_fit<S: DatagramSocket>(socket: &S, peer: Option<SocketAddr>) -> bool {
    // A kind of a longer scheme than `udp` writes longer ends than every bound above admits.
    #[cfg(feature = "dtls")]
    if S::LINK.kind != wz_session_core::link::LinkKind::Udp {
        return peer.is_none_or(|peer| kind_ends_fit(S::LINK.kind, socket.local(), peer));
    }
    match peer {
        Some(peer) if !S::IPV6 => {
            socket.local().is_ipv4()
                && peer.is_ipv4()
                && wz_session_core::link::LinkEndpoints::BOUND
                    .is_none_or(|bound| bound >= LONGEST_IPV4_LOCATOR_LEN)
        }
        Some(peer) => ends_fit(LinkProto::Udp, socket.local(), peer),
        None => true,
    }
}

/// What a link over a datagram socket is ([`DatagramSocket::LINK`]): the kind it reports, which
/// names its locators' scheme, and the longest frame one of its datagrams carries.
#[cfg(feature = "dtls")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramLink {
    /// The kind of link.
    pub kind: wz_session_core::link::LinkKind,
    /// The longest frame one datagram carries.
    pub mtu: usize,
}

#[cfg(feature = "dtls")]
impl DatagramLink {
    /// A `udp/` link: a frame is one datagram of UDP's link MTU.
    pub const UDP: Self = Self {
        kind: wz_session_core::link::LinkKind::Udp,
        mtu: UDP_LINK_MTU,
    };
}

/// Whether a link of `kind` from `local` to `peer` names both its ends in the pair of locators a
/// reader of the build keeps them in, each end written under the kind's scheme and measured.
#[cfg(feature = "dtls")]
fn kind_ends_fit(
    kind: wz_session_core::link::LinkKind,
    local: SocketAddr,
    peer: SocketAddr,
) -> bool {
    wz_session_core::link::LinkEndpoints::BOUND.is_none_or(|bound| {
        [local, peer].into_iter().all(|at| {
            let mut text = wz_session_core::text_out::FixedText::<
                { crate::session_drive::LONGEST_LOCATOR_LEN },
            >::new();
            LinkEnds::ip(kind, at, at).write_src(&mut text);
            text.demanded() <= bound
        })
    })
}

/// A link's receive: hands each datagram it reads to the closure, and answers whether it read one.
type ReceiveOf<L> = fn(&L, OnUnit<'_>) -> bool;

/// The session's link over one datagram socket, held as an [`ErasedSocket`] whatever its platform,
/// with its receive buffer and its outbound frames in regions of flags `C`: regions of the heap on
/// the heap profile, of the image's byte tables on the fixed one (`crate::ip_stack::IpStack`).
///
/// The link has one peer, fixed once known ([`PeerBinding`]): an initiator's from its dial, an
/// acceptor's from the first `InitSyn` it takes. Every send goes to it, and the session reads its
/// datagrams only; what anyone else sends is discarded and counted ([`Self::foreign`]). UDP is
/// connectionless, so `open_blocking` / `close_blocking` are no-ops: the zenoh handshake and Close
/// frame are the session's open and close. A session reads it as the datagram flow of its link
/// ([`LinkBody::Datagram`](crate::link_body::LinkBody::Datagram)).
///
/// Who waits for the link's input is a fact of the link, set where the stack made it
/// (`Self::wait_by_owner`, on the heap profile): a link its owner waits for has no wait of its
/// own, and its service reads what is queued and nothing else.
///
/// The socket is held in the place `P` its composer states ([`crate::erased_socket`]).
pub struct DatagramFlow<P, C: CellFlag = Cell<bool>> {
    /// Dropped before the receive buffer (`rx_buf`): a receive the socket posted into the buffer
    /// ([`DatagramSocket::recv_posted`]) ends in the socket's drop, before its bytes go.
    socket: ErasedSocket<P, C, DatagramSide>,
    binding: PeerBinding<SocketAddr>,
    /// No bytes over a socket that lends each datagram where it queued it
    /// ([`DatagramSocket::LENT_CAPACITY`]).
    rx_buf: RefCell<RxRegion<C>>,
    /// The largest datagram the link receives whole: the length of `rx_buf`, or what a socket that
    /// lends in place queues.
    rx_len: usize,
    /// The receive of the socket's kind (`Self::recv_lent` or `Self::recv_copied`), chosen
    /// where the link is made over a socket of a known type: the table it reaches its socket
    /// through answers only at run time whether it lends, which would link the lending receive
    /// into every build whose sockets lend nothing.
    recv: ReceiveOf<Self>,
    /// The memory the session encodes its frames into, and which of it is out.
    tx: TxRegion<C>,
    /// The length of a datagram the binding admitted already that the next receive lends before
    /// any other, with no call into the stack and unjudged: one [`SessionDatagramLink::service`]
    /// read into `rx_buf` while it waited, or one its session asked the link to keep
    /// ([`SessionDatagramLink::keep`]), at the front of `rx_buf` either way, or on a socket that
    /// lends in place at the head of its queue. A link holds one datagram ahead at most: a wait
    /// reads none while one is, and a datagram is kept only as it is lent. Only its length is held:
    /// one the binding does not admit is discarded where it is read and holds nothing.
    ahead: Cell<Option<usize>>,
    /// Whether the session asked, while a datagram is lent, to keep it.
    keeping: Cell<bool>,
    /// The last receive failure, kept for the deploy to report: the loop's
    /// seam returns a frame or nothing, and a socket that fails must not
    /// read as a quiet one.
    rx_error: Cell<Option<SocketFault>>,
    /// The longest this link may wait for a datagram when its session has nothing due sooner, in
    /// milliseconds. [`SERVICE_WAIT_MS`] (the default) is the tick the loop has always slept:
    /// the image raises it ([`Self::with_idle_wait_ms`]) only when this link is the one thing its
    /// loop waits on, because another session's socket is not looked at while this one blocks.
    idle_wait_ms: u32,
    /// The receive timeout the socket is armed with now, in milliseconds.
    armed_wait_ms: Cell<c_int>,
    /// Whether the link's owner waits on its socket ([`Self::wait_by_owner`]), so its loop does
    /// not.
    owner_waits: bool,
    /// What the link reports of itself, read once where it was made, so a rule reads a field and
    /// not the stack (`link-interfaces`): the NICs that hold the address the link answers its
    /// peer from (`DatagramSocket::local_toward`), or the socket's own for a link with no peer
    /// yet.
    #[cfg(feature = "link-interfaces")]
    subject: wz_session_core::link::LinkSubject,
    /// What a link over the socket's type is, read where it was made ([`DatagramSocket::LINK`]).
    #[cfg(feature = "dtls")]
    link: DatagramLink,
    /// The frames the link keeps for the pacing of its fragments (`fragment-pacing`).
    #[cfg(feature = "fragment-pacing")]
    paced: Paced,
}

/// How many frames a link that paces its fragments keeps at once, at most: as many as its ring
/// holds records, each kept frame lying in the record it was lent, so the ring is the writer's
/// queue and a sender waits for room only while the ring is full (`fragment-pacing`).
#[cfg(feature = "fragment-pacing")]
pub const PACED_FRAMES: usize = wz_session_core::tx_ring::RING_RECORDS;

/// A frame a link that paces its fragments keeps: the slot it lies in and where in it.
#[cfg(feature = "fragment-pacing")]
#[derive(Clone, Copy)]
struct KeptFrame {
    slot: TxSlot,
    start: u32,
    len: u32,
}

/// The queue of a datagram link's writer under the `datagram-fragment-pacing` policy: the frames
/// handed to it that are not due yet, in the order they were handed, each still in the slot it
/// was encoded in, and the time its session told it last. The link reads no clock: a frame comes
/// due by the time its session tells it (`BoxedLinkDriver::pace_to`), or that a hold of its
/// socket took.
#[cfg(feature = "fragment-pacing")]
struct Paced {
    /// The pacer, where the link's session paces; `None` paces nothing.
    pacer: Cell<Option<FragmentPacer>>,
    /// The time the session told last, in its microseconds, moved on by each hold.
    told_us: Cell<u64>,
    kept: [Cell<Option<KeptFrame>>; PACED_FRAMES],
    /// Where the first kept frame lies in `kept`, and how many there are.
    first: Cell<usize>,
    count: Cell<usize>,
    /// Whether a kept frame's write ended the link's writer: every later send is answered so.
    gone: Cell<bool>,
}

#[cfg(feature = "fragment-pacing")]
impl Paced {
    const fn new() -> Self {
        Self {
            pacer: Cell::new(None),
            told_us: Cell::new(0),
            kept: [const { Cell::new(None) }; PACED_FRAMES],
            first: Cell::new(0),
            count: Cell::new(0),
            gone: Cell::new(false),
        }
    }

    fn front(&self) -> Option<KeptFrame> {
        if self.count.get() == 0 {
            return None;
        }
        self.kept.get(self.first.get()).and_then(Cell::get)
    }

    fn pop(&self) {
        if let Some(cell) = self.kept.get(self.first.get()) {
            cell.set(None);
        }
        self.first
            .set(self.first.get().wrapping_add(1) % PACED_FRAMES);
        self.count.set(self.count.get().saturating_sub(1));
    }

    /// Keep `frame` behind the others; `false` where the queue is full.
    fn push(&self, frame: KeptFrame) -> bool {
        let count = self.count.get();
        if count >= PACED_FRAMES {
            return false;
        }
        if let Some(cell) = self
            .kept
            .get(self.first.get().wrapping_add(count) % PACED_FRAMES)
        {
            cell.set(Some(frame));
        }
        self.count.set(count.saturating_add(1));
        true
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<P: PlacedSockets> DatagramFlow<P> {
    /// An acceptor's link: no peer until the first `InitSyn` it takes names one.
    pub fn acceptor<S: DatagramSocket + 'static>(socket: S) -> Self {
        Self::acceptor_with_capacity(socket, UDP_RX_CAPACITY)
    }

    /// An initiator's link: replies and first sends go to `peer`.
    pub fn initiator<S: DatagramSocket + 'static>(socket: S, peer: SocketAddr) -> Self {
        Self::initiator_with_capacity(socket, peer, UDP_RX_CAPACITY)
    }

    /// [`Self::acceptor_with_capacity`] that also lends the session the slots of `tx` to encode its
    /// frames into.
    pub fn acceptor_with_buffers<S: DatagramSocket + 'static>(
        socket: S,
        rx_capacity: usize,
        tx: TxRegion,
    ) -> Self {
        Self::acceptor_in(socket, RxRegion::own(vec![0u8; rx_capacity]), tx)
    }

    /// [`Self::initiator_with_capacity`] that also lends the session the slots of `tx` to encode
    /// its frames into.
    pub fn initiator_with_buffers<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
        rx_capacity: usize,
        tx: TxRegion,
    ) -> Self {
        Self::initiator_in(socket, peer, RxRegion::own(vec![0u8; rx_capacity]), tx)
    }

    /// An acceptor's link whose receive buffer holds `rx_capacity` bytes: what a
    /// node that runs several links at once sizes to the batch it negotiates,
    /// rather than to the zenoh preset's MTU ([`UDP_RX_CAPACITY`]).
    /// A datagram longer than that is told cut by the socket and refused whole
    /// ([`ForeignCounts::cut`]). It lends its session the slots it needs, each of the
    /// receive buffer's length ([`TxRegion::for_link`]).
    pub fn acceptor_with_capacity<S: DatagramSocket + 'static>(
        socket: S,
        rx_capacity: usize,
    ) -> Self {
        Self::acceptor_in(
            socket,
            RxRegion::own(vec![0u8; rx_capacity]),
            TxRegion::for_link(0, 0, rx_capacity),
        )
    }

    /// [`Self::initiator`] with a receive buffer of `rx_capacity` bytes.
    pub fn initiator_with_capacity<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
        rx_capacity: usize,
    ) -> Self {
        Self::initiator_in(
            socket,
            peer,
            RxRegion::own(vec![0u8; rx_capacity]),
            TxRegion::for_link(0, 0, rx_capacity),
        )
    }
}

impl<P: PlacedSockets, C: CellFlag> DatagramFlow<P, C> {
    /// An acceptor's link over the receive buffer `rx_buf`, building its frames in `tx`: no peer
    /// until the first `InitSyn` it takes names one.
    pub fn acceptor_in<S: DatagramSocket + 'static>(
        socket: S,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Self
    where
        C: HoldsSocket<S>,
    {
        Self::with_peer(socket, None, rx_buf, tx)
    }

    /// An initiator's link over the receive buffer `rx_buf`, building its frames in `tx`: replies
    /// and first sends go to `peer`.
    pub fn initiator_in<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Self
    where
        C: HoldsSocket<S>,
    {
        Self::with_peer(socket, Some(peer), rx_buf, tx)
    }
}

impl<P: PlacedSockets, C: CellFlag> DatagramFlow<P, C> {
    /// [`DatagramFlow::initiator_in`] when `peer` is known, [`DatagramFlow::acceptor_in`] when it is
    /// not: what a stack that opens both from one body asks.
    pub(crate) fn with_peer<S: DatagramSocket + 'static>(
        socket: S,
        peer: Option<SocketAddr>,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Self
    where
        C: HoldsSocket<S>,
    {
        S::kept_by(socket, |socket| {
            let mut place = core::mem::MaybeUninit::uninit();
            Self::write_in(&mut place, socket, peer, rx_buf, tx);
            // SAFETY: `write_in` wrote every field of the driver in `place`.
            unsafe { place.assume_init() }
        })
    }

    /// [`Self::with_peer`] written field by field in `place`, where the link stays: a stack that
    /// opens the link in a cell writes it there, and no whole driver is built in its frame and
    /// moved into the cell.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn with_peer_in<S: DatagramSocket + 'static>(
        place: &mut core::mem::MaybeUninit<Self>,
        socket: S,
        peer: Option<SocketAddr>,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> &mut Self
    where
        C: HoldsSocket<S>,
    {
        S::kept_by(socket, move |socket| {
            Self::write_in(place, socket, peer, rx_buf, tx)
        })
    }

    /// The driver over `socket` written field by field in `place`: only through
    /// [`DatagramSocket::kept_by`], so never over a socket type with no value.
    fn write_in<S: DatagramSocket + 'static>(
        place: &mut core::mem::MaybeUninit<Self>,
        socket: S,
        peer: Option<SocketAddr>,
        mut rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> &mut Self
    where
        C: HoldsSocket<S>,
    {
        // A field added to the driver and not written below would be read uninitialised. This
        // names every field with no `..`, so adding one without naming it here (and so without
        // writing it below) does not compile.
        let _every_field_is_written = |driver: &Self| {
            let Self {
                socket: _,
                binding: _,
                rx_buf: _,
                rx_len: _,
                recv: _,
                tx: _,
                ahead: _,
                keeping: _,
                rx_error: _,
                idle_wait_ms: _,
                armed_wait_ms: _,
                owner_waits: _,
                #[cfg(feature = "link-interfaces")]
                    subject: _,
                #[cfg(feature = "dtls")]
                    link: _,
                #[cfg(feature = "fragment-pacing")]
                    paced: _,
            } = driver;
        };
        #[cfg(feature = "link-interfaces")]
        let subject = {
            // The socket's type names its kind where a build has more than `udp/`
            // ([`DatagramSocket::LINK`]); a build without `dtls` has `udp/` alone.
            #[cfg(feature = "dtls")]
            let kind = S::LINK.kind;
            #[cfg(not(feature = "dtls"))]
            let kind = LinkProto::Udp.kind();
            let local = match peer {
                Some(peer) => socket.local_toward(peer),
                None => socket.local(),
            };
            // Held to the build's bounds, which a stack lowers to the runtime's
            // (`DatagramFlow::hold_interfaces_to`).
            wz_session_core::link::LinkSubject::ip(
                kind,
                wz_session_core::link::InterfaceNames::collect(
                    wz_session_core::link::InterfaceBounds::BUILD,
                    |each| socket.interfaces_of(local.ip(), each),
                ),
            )
        };
        // A socket that lends each datagram where it queued it is read there, so the link keeps no
        // receive memory: a buffer a stack handed it goes back to where it came from here.
        let (rx_buf, rx_len) = match S::LENT_CAPACITY {
            Some(lent) => (RxRegion::absent(), lent),
            None => {
                let len = rx_buf.capacity();
                (rx_buf, len)
            }
        };
        // A condition the compiler reads as a constant, so the receive a socket of this type does
        // not use is not compiled for it.
        let recv: ReceiveOf<Self> = if const { S::LENT_CAPACITY.is_some() } {
            Self::recv_lent
        } else {
            Self::recv_copied
        };
        let binding = match peer {
            Some(peer) => PeerBinding::dialled(peer),
            None => PeerBinding::accepting(),
        };
        let at = place.as_mut_ptr();
        // SAFETY: `at` is the place, aligned for the driver and this call's alone; each field is
        // written once, in place.
        unsafe {
            core::ptr::addr_of_mut!((*at).socket).write(ErasedSocket::datagram(socket));
            core::ptr::addr_of_mut!((*at).binding).write(binding);
            core::ptr::addr_of_mut!((*at).rx_buf).write(RefCell::new(rx_buf));
            core::ptr::addr_of_mut!((*at).rx_len).write(rx_len);
            core::ptr::addr_of_mut!((*at).recv).write(recv);
            core::ptr::addr_of_mut!((*at).tx).write(tx);
            core::ptr::addr_of_mut!((*at).ahead).write(Cell::new(None));
            core::ptr::addr_of_mut!((*at).keeping).write(Cell::new(false));
            core::ptr::addr_of_mut!((*at).rx_error).write(Cell::new(None));
            core::ptr::addr_of_mut!((*at).idle_wait_ms).write(SERVICE_WAIT_MS as u32);
            core::ptr::addr_of_mut!((*at).armed_wait_ms).write(Cell::new(SERVICE_WAIT_MS));
            core::ptr::addr_of_mut!((*at).owner_waits).write(false);
            #[cfg(feature = "link-interfaces")]
            core::ptr::addr_of_mut!((*at).subject).write(subject);
            #[cfg(feature = "dtls")]
            core::ptr::addr_of_mut!((*at).link).write(S::LINK);
            #[cfg(feature = "fragment-pacing")]
            core::ptr::addr_of_mut!((*at).paced).write(Paced::new());
        }
        // SAFETY: every field of the driver was written above.
        unsafe { place.assume_init_mut() }
    }

    /// The same link, waited on by its owner when its socket can be
    /// ([`SessionDatagramLink::input_wait`]): its loop then reads what is queued and does not
    /// wait, and its owner waits on the socket with nothing of the session held. A socket that
    /// gives no such wait keeps the link waiting in its loop.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.wait_by_owner();
        self
    }

    /// [`Self::waited_by_owner`] where the link lies: a stack that makes a link sets it there,
    /// so the link is not moved through a second value of its whole size.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn wait_by_owner(&mut self) {
        self.owner_waits = self.socket.input_wait().is_some();
    }

    /// Whether the link's owner waits on its socket, so its loop does not: as the link was set
    /// when it was made (`wait_by_owner`).
    fn owner_waits_input(&self) -> bool {
        self.owner_waits
    }

    /// Let this link wait up to `ms` milliseconds for a datagram when its session has nothing due
    /// sooner (see [`SessionDatagramLink::service_within`]). Said by the image, and only when this
    /// link is the one thing its loop waits on: a loop that serves several sessions would not look
    /// at the others' sockets for that long. A value below the tick is the tick.
    #[must_use]
    pub fn with_idle_wait_ms(mut self, ms: u32) -> Self {
        // Half of `c_int`'s range, so that rounding down to a power of two stays inside it.
        self.idle_wait_ms = ms.clamp(SERVICE_WAIT_MS as u32, (c_int::MAX / 2) as u32);
        self
    }

    /// Arm the socket's receive timeout at `ms` if it is not already. `false` when the socket
    /// cannot be armed at that value.
    fn arm(&self, ms: c_int) -> bool {
        if self.armed_wait_ms.get() == ms {
            return true;
        }
        let took = self.socket.set_receive_timeout(ms);
        if took {
            self.armed_wait_ms.set(ms);
        }
        took
    }

    /// Whether the session reads `datagram`, taken from `from`. What the binding does not admit (a
    /// stranger's datagram, another source's `InitSyn`, anything before an accepting link's first
    /// `InitSyn`) is counted ([`Self::foreign`]) and the caller discards it; the socket is this
    /// link's alone, so nothing it discards is anyone else's.
    // Out of line: the one body of both reads that take a datagram, the receive's
    // (`Self::next_admitted`) and the wait's that reads as it waits (`Self::wait_for_datagram`).
    #[inline(never)]
    fn admit(&self, from: SocketAddr, datagram: &[u8]) -> bool {
        // An accepting link takes the first `InitSyn`'s source as its peer: one whose locator the
        // build's pair of locators does not hold is not taken, so no session stands on a link it
        // cannot name.
        if self.binding.peer().is_none() && !ends_fit(LinkProto::Udp, self.local(), from) {
            return false;
        }
        self.binding.admit(from, datagram).is_taken()
    }

    /// The next datagram the stack has queued that the binding admits, in `buf`, a buffer of a
    /// pool where `pooled`: its length, or `Ok(None)` when nothing the session reads is queued.
    fn next_admitted(&self, buf: &mut [u8], pooled: bool) -> Result<Option<usize>, SocketFault> {
        loop {
            let Some(got) = self.recv_room(buf, pooled)? else {
                return Ok(None);
            };
            if self.admit_whole(got, buf) {
                return Ok(Some(got.len));
            }
        }
    }

    /// Whether the session reads `got`, just received into `buf`: a datagram cut to the buffer is
    /// counted and none of it is read (a frame cut short would be read as another), and a whole
    /// one is the binding's to judge ([`Self::admit`]).
    fn admit_whole(&self, got: Received, buf: &[u8]) -> bool {
        if got.cut {
            self.binding.count_cut();
            return false;
        }
        self.admit(got.from, datagram_of(buf, got.len))
    }

    /// Receive one datagram into `buf`, the link's receive buffer, as its stack receives: one
    /// queued now, or, for a socket whose receives complete into the buffer, one a receive posted
    /// there completed with. A buffer of a pool (`pooled`) is received into in the call: a
    /// receive posted into it would keep it the link's for as long as its peer is quiet, so a pool
    /// smaller than its links would leave the rest none to receive with.
    #[inline(always)]
    fn recv_room(&self, buf: &mut [u8], pooled: bool) -> Result<Option<Received>, SocketFault> {
        if self.socket.completes_into_buffer() && !pooled {
            // SAFETY: a receive is posted only here, into a buffer of the link's own, which it never
            // gives back, and the receive that made the call then ends with nothing in the buffer,
            // so the next receive comes back here with the same buffer whole: nothing is kept in it (a datagram is kept
            // only once one was lent, which leaves none posted) and the wait reads nothing into it
            // (`Self::wait_for_datagram`). The receive buffer is dropped after the socket (the
            // field order of `DatagramFlow`), and the stack that made the link lent a buffer that lies
            // apart from it (`DatagramSocket::COMPLETES_INTO_BUFFER`).
            unsafe { self.socket.recv_posted(buf) }
        } else {
            self.socket.try_recv(buf)
        }
    }

    /// The receive of a link whose socket lends each datagram where it queued it
    /// ([`DatagramSocket::lend_recv`]): the head of the queue is lent to `f` there when the
    /// binding admits it, passed over and taken off the queue when it does not, and left at the
    /// head when the session keeps it, to be lent again whole, unjudged, by the next receive.
    fn recv_lent(&self, mut f: OnUnit<'_>) -> bool {
        // The receive memory the link does not hold still marks a receive under way: a receive
        // asked for from inside `f` finds it taken and reads nothing, as the copying form's does.
        let Ok(_lending) = self.rx_buf.try_borrow_mut() else {
            return false;
        };
        loop {
            let mut lent = false;
            let read = self.socket.lend_recv(&mut |datagram, from| {
                if self.ahead.take().is_none() && !self.admit(from, datagram) {
                    return true;
                }
                lent = true;
                self.keeping.set(false);
                f.call(datagram);
                let keep = self.keeping.replace(false);
                if keep {
                    self.ahead.set(Some(datagram.len()));
                }
                !keep
            });
            match read {
                Ok(true) if lent => return true,
                Ok(true) => {}
                Ok(false) => return false,
                Err(fault) => {
                    self.rx_error.set(Some(fault));
                    return false;
                }
            }
        }
    }

    /// The receive of a link whose socket receives into the buffer the link hands it: the datagram
    /// is lent out of that buffer, which the stack has just written, with no heap copy of it. The
    /// buffer stays borrowed while `f` runs; the session's sends go through the socket, not
    /// through it, and a receive from inside `f` finds it lent and reads nothing.
    fn recv_copied(&self, mut f: OnUnit<'_>) -> bool {
        let Ok(mut buf) = self.rx_buf.try_borrow_mut() else {
            return false;
        };
        // A link of a pool that holds no buffer and finds none free reads nothing: its datagrams
        // wait in the stack (`SessionDatagramLink::waits_for_buffer`).
        let pooled = buf.is_pooled();
        let Some(bytes) = buf.bytes() else {
            return false;
        };
        let len = match self.ahead.take() {
            Some(len) => len,
            None => match self.next_admitted(bytes, pooled) {
                Ok(Some(len)) => len,
                // A pooled buffer goes back: no receive is posted into one (`Self::recv_room`).
                Ok(None) => {
                    buf.idle();
                    return false;
                }
                Err(e) => {
                    self.rx_error.set(Some(e));
                    buf.idle();
                    return false;
                }
            },
        };
        self.keeping.set(false);
        f.call(datagram_of(bytes, len));
        if self.keeping.replace(false) {
            self.ahead.set(Some(len));
        } else {
            // A datagram is whole: once lent and not kept, nothing of the link's own is left.
            buf.idle();
        }
        true
    }

    /// The peer every send goes to, once one is known.
    pub fn peer(&self) -> Option<SocketAddr> {
        self.binding.peer()
    }

    /// The datagrams this link has discarded, by why: not its peer's, or cut to its receive buffer.
    pub fn foreign(&self) -> ForeignCounts {
        self.binding.foreign()
    }

    /// The most recent receive failure, if the socket has failed.
    pub fn rx_error(&self) -> Option<SocketFault> {
        self.rx_error.get()
    }

    /// The address the socket is bound to. A driver holds a datagram socket alone (its
    /// constructors take one), whose table always names its address; the unspecified address
    /// stands for none.
    fn local(&self) -> SocketAddr {
        self.socket
            .local()
            .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
    }

    /// Wait on the socket for a datagram, for as long as it is armed to wait.
    ///
    /// On a socket whose reads time out, the wait is the read: the datagram is taken into
    /// `rx_buf` in the same call that waited for it and held for the receive that follows, so
    /// a datagram crosses the stack once, as it does for zenoh-pico. Otherwise `poll` waits and
    /// the receive reads.
    fn wait_for_datagram(&self) {
        // A socket whose receives complete into the buffer is not read here: the buffer may hold a
        // receive it posted, which the next receive takes.
        // Nor is one that lends its datagrams where it queued them: the link has no buffer to read
        // into, and the next receive reads the queue.
        if self.socket.completes_into_buffer()
            || self.socket.lends_in_place()
            || !self.socket.times_out()
        {
            self.socket.wait_readable(SERVICE_WAIT_MS);
            return;
        }
        // A datagram ahead lies where a read would be written.
        if self.ahead.get().is_some() {
            return;
        }
        // The buffer is lent out while a receive callback runs; a wait asked for from inside one
        // (the loop does not) falls back to `poll`, which needs no buffer.
        let Ok(mut buf) = self.rx_buf.try_borrow_mut() else {
            self.socket.wait_readable(SERVICE_WAIT_MS);
            return;
        };
        // A link of a pool that holds no buffer and finds none free waits by `poll` too.
        let Some(bytes) = buf.bytes() else {
            self.socket.wait_readable(SERVICE_WAIT_MS);
            return;
        };
        match self.socket.recv_waiting(bytes) {
            Ok(Some(got)) => {
                if self.admit_whole(got, bytes) {
                    self.ahead.set(Some(got.len));
                }
            }
            Ok(None) => {}
            Err(e) => self.rx_error.set(Some(e)),
        }
        // A wait that left no datagram for the next receive leaves the buffer to its pool.
        if buf.is_pooled() && self.ahead.get().is_none() {
            buf.idle();
        }
    }

    /// The socket's send of `bytes` to the peer, as the outcome the session counts: a send with no
    /// peer yet, or one the stack refuses, is REPORTED (R2371's rule for the lwIP driver), not
    /// swallowed.
    fn send_datagram(&self, bytes: &[u8]) -> LinkSendOutcome {
        let Some(peer) = self.binding.peer() else {
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        };
        match self.socket.send_to(peer, bytes) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(fault) => LinkSendOutcome::Dropped(
                fault
                    .lost_datagram
                    .map_or(LinkDropCause::WriterGone, DatagramLoss::drop_cause),
            ),
        }
    }
}

// The entries of the link this flow is a variant of (`crate::link_body::LinkBody`), which answers
// each call through them and is the one link type: each entry with more than a field to read is out
// of line on the heap profile, so the body's tag test calls it and copies none of it in.
impl<P: PlacedSockets, C: CellFlag> DatagramFlow<P, C> {
    // The bytes are copied into a slot the link lends and sent as one, so the socket's send has
    // one caller. UDP is unreliable, and a datagram its receiver's socket has no room for is lost:
    // the reliable channel numbers its frames and retransmits none, as upstream's does not
    // (`io/zenoh-transport/src/common/seq_num.rs` @ `once reliability is implemented`), so the
    // receiver reads the drop as numbers missing. The heap profile's link sends through its own
    // type's slot entries instead (`LinkBody::send_blocking`).
    #[cfg(any(test, not(all(feature = "alloc", not(feature = "session-slot")))))]
    pub(crate) fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        crate::link_storage::send_copied(self, bytes, reliability, Priority::DEFAULT)
    }

    // The session encodes a frame straight into the link's ring, and the socket reads it from
    // there: the frame is written once and no buffer is allocated for it. The socket takes a
    // datagram whole and synchronously, so a frame leaves as it is handed back, out of the ring's
    // turn; a session that batches holds one open beside the message it encodes next, which is
    // why the ring holds two. An ask the ring has no room for is refused, which the lend-only
    // profile counts rather than answering from the heap.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
        // The socket writes the datagram's own headers, so the frame starts at the record's front.
        self.tx.lend_for(want, 0, TxLane::of(priority))
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        _reliability: Reliability,
        _priority: Priority,
    ) -> LinkSendOutcome {
        #[cfg(feature = "fragment-pacing")]
        if let Some(outcome) = self.keep_paced(slot, start, len) {
            return outcome;
        }
        self.tx
            .send_now(slot, start, len, |frame| self.send_datagram(frame))
            .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize))
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx.abort(slot);
    }

    // The socket takes a datagram whole and at once, so the link's ring holds only the frames the
    // session holds lent, which the session's own sends settle: the link always has room, and never
    // waits under the session's lock. A link that paces its fragments keeps a fragment not due yet
    // in the record it was lent: its sender waits only while those fill the ring.
    #[cfg(any(feature = "session-unicast-accept", feature = "fragment-pacing"))]
    pub(crate) fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        #[cfg(feature = "fragment-pacing")]
        if self.paced.pacer.get().is_some() {
            return self.wait_paced(wait, || self.tx.has_room());
        }
        let _ = wait;
        RoomAnswer::at_once(LinkRoom::Free)
    }

    // The room is the reservation itself where the ring has one now; where the session's own lends
    // fill it, the room is still there, and the frame is lent once the session settles them.
    #[cfg(any(feature = "session-unicast-accept", feature = "fragment-pacing"))]
    pub(crate) fn wait_for_room_lent(
        &self,
        _class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        #[cfg(feature = "fragment-pacing")]
        if self.paced.pacer.get().is_some() {
            let answer = self.wait_paced(wait, || self.tx.has_room());
            if answer.room != LinkRoom::Free {
                return (answer, None);
            }
            return (answer, self.tx_lend(usize::MAX, priority));
        }
        let _ = wait;
        (
            RoomAnswer::at_once(LinkRoom::Free),
            self.tx_lend(usize::MAX, priority),
        )
    }

    // A datagram is the batch whole, with no head of the link's own: a link whose records are lanes
    // takes the queue's shape there, each block a datagram of the batch.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    pub(crate) fn shape_tx_queue(&self, shape: wz_session_core::link::TxQueueShape) {
        self.tx.shape(&shape, Some(shape.batch_bytes));
    }

    /// Pace the link's fragments as `pacer` says (`BoxedLinkDriver::pace_fragments`): a datagram
    /// link does, as its session tells it the time.
    #[cfg(feature = "fragment-pacing")]
    pub(crate) fn pace_fragments(&self, pacer: FragmentPacer) -> bool {
        self.paced.pacer.set(Some(pacer));
        true
    }

    /// The session's time is `now_us` (`BoxedLinkDriver::pace_to`): the frames kept that are due
    /// by then are written. A time earlier than one told before moves nothing back.
    #[cfg(feature = "fragment-pacing")]
    pub(crate) fn pace_to(&self, now_us: u64) {
        let told_us = self.paced.told_us.get().max(now_us);
        self.paced.told_us.set(told_us);
        self.write_due();
    }

    /// When the first frame kept is due (`BoxedLinkDriver::paced_due_us`).
    #[cfg(feature = "fragment-pacing")]
    pub(crate) fn paced_due_us(&self) -> Option<u64> {
        let mut pacer = self.paced.pacer.get()?;
        let first = self.paced.front()?;
        let head = self.kept_head(first);
        let told_us = self.paced.told_us.get();
        Some(told_us.saturating_add(pacer.wait_before(&head, told_us)))
    }

    /// The first byte of the kept frame `frame`, the header that names it a fragment or not:
    /// none for a frame of no bytes, which is no fragment.
    #[cfg(feature = "fragment-pacing")]
    fn kept_head(&self, frame: KeptFrame) -> [u8; 1] {
        let at = usize::try_from(frame.start).unwrap_or(usize::MAX);
        [self.tx.byte(frame.slot, at).unwrap_or(0)]
    }

    /// Write the kept frames due by the time told, in the order they were handed: the first one
    /// not due yet stops the walk, and every frame behind it waits for it, as a writer's queue
    /// keeps its order.
    #[cfg(feature = "fragment-pacing")]
    fn write_due(&self) {
        let Some(mut pacer) = self.paced.pacer.get() else {
            return;
        };
        let told_us = self.paced.told_us.get();
        while let Some(first) = self.paced.front() {
            let mut asked = pacer;
            if asked.wait_before(&self.kept_head(first), told_us) > 0 {
                break;
            }
            pacer = asked;
            self.paced.pop();
            self.write_kept(first);
            pacer.wrote(told_us);
        }
        self.paced.pacer.set(Some(pacer));
    }

    /// Write every kept frame now, the pacing set aside: what a link does before its Close, after
    /// which no time is told it.
    #[cfg(feature = "fragment-pacing")]
    pub(crate) fn write_kept_now(&self) {
        while let Some(first) = self.paced.front() {
            self.paced.pop();
            self.write_kept(first);
        }
    }

    /// Write the kept frame `frame` to the socket. The session was answered when it handed the
    /// frame over; a write that ends the link's writer is answered to its next send instead.
    #[cfg(feature = "fragment-pacing")]
    fn write_kept(&self, frame: KeptFrame) {
        let (start, len) = (frame.start as usize, frame.len as usize);
        let written = self
            .tx
            .send_now(frame.slot, start, len, |bytes| self.send_datagram(bytes));
        if written == Some(LinkSendOutcome::Dropped(LinkDropCause::WriterGone)) {
            self.paced.gone.set(true);
        }
    }

    /// The answer to a frame handed back in slot `slot` at `start .. start + len`, on a link
    /// that paces its fragments: `None` to write it now, as a link that paces nothing does, where
    /// nothing is kept and the frame is due; else it is kept behind what is, and answered as
    /// sent, or refused as a frame outside its slot is.
    #[cfg(feature = "fragment-pacing")]
    fn keep_paced(&self, slot: TxSlot, start: usize, len: usize) -> Option<LinkSendOutcome> {
        let mut pacer = self.paced.pacer.get()?;
        if self.paced.gone.get() {
            self.tx.abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::WriterGone));
        }
        let (Ok(at), Ok(long)) = (u32::try_from(start), u32::try_from(len)) else {
            self.tx.abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        };
        let frame = KeptFrame {
            slot,
            start: at,
            len: long,
        };
        let told_us = self.paced.told_us.get();
        if self.paced.front().is_none() && pacer.wait_before(&self.kept_head(frame), told_us) == 0 {
            // Written now: the pacer's run counts it.
            pacer.wrote(told_us);
            self.paced.pacer.set(Some(pacer));
            return None;
        }
        // A frame past its slot would be refused only at its write, after the session was told
        // it was sent: it is refused now, as a frame written at once is.
        let fits = start
            .checked_add(len)
            .and_then(|end| end.checked_sub(1))
            .is_some_and(|last| self.tx.byte(slot, last).is_some());
        if !fits {
            self.tx.abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        }
        if !self.paced.push(frame) {
            // Each kept frame lies in a record of the ring, which holds no more than the queue,
            // so a frame handed back finds room; one that does not is written now, not lost.
            return None;
        }
        Some(LinkSendOutcome::Sent)
    }

    /// The room `room` says the link has, waited for within `wait` on a link that paces its
    /// fragments: the first kept frame's due ends a wait for room its write frees, and the socket
    /// holds the sender until then (`DatagramSocket::hold_for`), each hold moving the time told
    /// on by what it took. A ring full of frames the session holds lent waits for none of its own:
    /// the session's own sends settle them. A socket that cannot hold answers congestion at once.
    #[cfg(feature = "fragment-pacing")]
    fn wait_paced(&self, wait: RoomWait, room: impl Fn() -> bool) -> RoomAnswer {
        let budget_us = match wait {
            RoomWait::Drop { wait_us } | RoomWait::Block { wait_us } => wait_us,
        };
        let mut waited_us = 0u64;
        loop {
            self.write_due();
            if self.paced.gone.get() {
                return RoomAnswer {
                    room: LinkRoom::Gone,
                    waited_us,
                };
            }
            if room() {
                return RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us,
                };
            }
            let Some(due_us) = self.paced_due_us() else {
                return RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us,
                };
            };
            let left_us = budget_us.saturating_sub(waited_us);
            let step_us = left_us.min(due_us.saturating_sub(self.paced.told_us.get()));
            if step_us == 0 {
                return RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us,
                };
            }
            let (held, took_us) = self.socket.hold_for(step_us);
            if !held {
                return RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us,
                };
            }
            // A hold that took no time is counted a microsecond, so the wait always ends.
            let took_us = took_us.max(1);
            waited_us = waited_us.saturating_add(took_us);
            self.paced
                .told_us
                .set(self.paced.told_us.get().saturating_add(took_us));
        }
    }

    pub(crate) fn open_blocking(&self) {}

    pub(crate) fn close_blocking(&self) {}

    // None until the peer is known: a dialled link's from its construction, an accepting one's
    // from the `InitSyn` that binds it. The addresses are lent as they are; a reader that reports
    // the link writes its locators, so a node that reports none writes no locator's text.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn link_ends(&self) -> Option<LinkEnds<'_>> {
        let peer = self.binding.peer()?;
        Some(LinkEnds::ip(self.kind(), self.local(), peer))
    }

    /// The kind of link this is: `udp/`, or the kind of the layer its socket's datagrams cross.
    fn kind(&self) -> wz_session_core::link::LinkKind {
        #[cfg(feature = "dtls")]
        let kind = self.link.kind;
        #[cfg(not(feature = "dtls"))]
        let kind = LinkProto::Udp.kind();
        kind
    }

    #[cfg(all(feature = "alloc", not(feature = "link-interfaces")))]
    pub(crate) fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        #[cfg(feature = "dtls")]
        if self.link.kind == wz_session_core::link::LinkKind::Dtls {
            static DTLS: wz_session_core::link::LinkSubject = wz_session_core::link::LinkSubject {
                kind: Some(wz_session_core::link::LinkKind::Dtls),
                ..wz_session_core::link::LinkSubject::UNKNOWN
            };
            return Some(&DTLS);
        }
        Some(LinkProto::Udp.subject())
    }

    #[cfg(feature = "link-interfaces")]
    pub(crate) fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        Some(&self.subject)
    }

    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    pub(crate) fn link_kind(&self) -> Option<wz_session_core::link::LinkKind> {
        Some(self.kind())
    }

    /// Holds what the link tells of the interfaces it sits on to `bounds`, the runtime's, which
    /// its stack was told (`crate::session_drive::SessionLinks::hold_interfaces_to`): a set past
    /// them is no longer told. A heap stack's alone: a fixed image binds the bounds at its build,
    /// which a link holds from its making.
    #[cfg(all(
        feature = "link-interfaces",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    pub(crate) fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.subject.hold_interfaces_to(bounds);
    }

    // A driver whose buffers are declared is bounded by them: the frame it sends is at most the
    // storage it lends, and the batch it advertises is at most the datagram it receives whole, as
    // lwIP's session socket declares its slot (`link_mtu` bounds the session's send budget, so a
    // message past it fragments instead of being encoded into a slot too short for it).
    //
    // Whatever its storage, a frame is one datagram, so it is held to UDP's link MTU as
    // zenoh-pico's is: storage sized to the batch (65,535 bytes at zenoh-pico's host value) would
    // let a full batch past what the socket sends, and a refused send ends the link's writer.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn link_mtu(&self) -> usize {
        let storage = if self.tx.lends() {
            self.tx.slot_len()
        } else {
            DEFAULT_LINK_MTU
        };
        // A layer over the datagrams takes its own part of each (a `dtls/` record's header and
        // tag), which the socket's type states.
        #[cfg(feature = "dtls")]
        let mtu = self.link.mtu;
        #[cfg(not(feature = "dtls"))]
        let mtu = UDP_LINK_MTU;
        storage.min(mtu)
    }

    // The batch it advertises is bounded by its receive buffer whether or not it lends frame
    // storage: a buffer sized below the largest datagram (`IpLinks::with_rx_capacity`) must not
    // invite a peer's batch it would cut short.
    pub(crate) fn link_rx_capacity(&self) -> usize {
        self.rx_len
    }
}

// The slot entries the copying send writes a frame through (`crate::link_storage::send_copied`),
// answered as the flow answers them for its link.
impl<P: PlacedSockets, C: CellFlag> crate::link_storage::SlotLink for DatagramFlow<P, C> {
    fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
        self.tx_lend(want, priority)
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx_slot_abort(slot);
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        self.tx_slot_send(slot, start, len, reliability, priority)
    }
}

impl<P: PlacedSockets, C: CellFlag> DatagramFlow<P, C> {
    // The last receive's failure, where the socket reads it as the link's end
    // (`DatagramSocket::lost_cause_of`); asked once a step finds nothing to receive, so what
    // was queued before the end is read first.
    pub(crate) fn lost(&self) -> Option<LostCause> {
        self.rx_error.get().and_then(|fault| fault.lost)
    }

    pub(crate) fn service(&self) {
        // A link its owner waits on reads what is queued and does not wait here.
        if self.owner_waits_input() {
            return;
        }
        // The loop's thread owes the network stack the CPU while it has nothing to do. It gives
        // it by waiting for the socket, so a datagram is taken the moment it is queued, and a
        // quiet socket costs one millisecond, which is what bounds the loop's timers.
        //
        // A longer wait armed by `service_within` is put back to the tick first: whoever asks for
        // `service` asks for the tick.
        if !self.arm(SERVICE_WAIT_MS) {
            self.socket.wait_readable(SERVICE_WAIT_MS);
            return;
        }
        self.wait_for_datagram();
    }

    pub(crate) fn uses_wake_budget(&self) -> bool {
        // A socket that cannot be armed waits the tick whatever the budget says, and an image
        // that has not raised the idle wait asked for the tick.
        self.socket.can_set_receive_timeout() && self.idle_wait_ms > SERVICE_WAIT_MS as u32
    }

    pub(crate) fn service_within(&self, max_wait_us: u64) {
        // Something is due now (a deadline, a query left for the application's layer): a wait
        // of the tick would be the whole of what the thing costs. The receive that follows reads
        // what is queued without waiting. A link its owner waits on never waits here.
        if max_wait_us == 0 || self.owner_waits_input() {
            return;
        }
        // The most this link may wait: what its session has due, and what its image allows. At
        // or below the tick it is the tick, which is every link that has not been given more.
        // The socket's receive timeout is said in milliseconds, so the time due is rounded down
        // to them here, where it is armed: the wait never ends after what is due.
        let want = (max_wait_us / 1000).min(u64::from(self.idle_wait_ms));
        if want > SERVICE_WAIT_MS as u64 && self.socket.times_out() {
            // The timeout is armed at the largest power of two not above `want`, so a wait never
            // ends after the deadline it was computed from, and re-arming (a system call) happens
            // only when the deadline moves to another power of two: a link whose deadlines are
            // seconds away arms once, and the approach to a deadline costs one wake per halving,
            // not one per tick.
            let armed = power_of_two_within(want);
            // `idle_wait_ms` is at most half of `c_int`'s range, so the power of two is inside it.
            if self.arm(armed as c_int) {
                self.wait_for_datagram();
                return;
            }
        }
        // A wait of the tick, and the fallback of a socket that would not be armed for longer:
        // one call of the tick's wait serves both.
        self.service();
    }

    pub(crate) fn holds_input(&self) -> bool {
        self.ahead.get().is_some()
            || self.socket.holds_datagram()
            || (self.socket.completes_into_buffer()
                && self.socket.posted_read() == PostedRead::Done)
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn waits_for_buffer(&self) -> bool {
        let starved = self.rx_buf.try_borrow().is_ok_and(|buf| buf.starved());
        // A source the read took off a socket the link shares with its port waits for the port,
        // which no wait on the socket finds (`SessionDatagramLink::waits_for_buffer`).
        #[cfg(feature = "udp-listen")]
        let starved = starved || self.socket.holds_port_source();
        starved
    }

    #[cfg(feature = "udp-listen")]
    pub(crate) fn wake_on_input(&self, waker: &core::task::Waker) {
        self.socket.wake_on_input(waker);
    }

    // The datagram lies in the link's own receive buffer, which nothing writes until the link
    // reads the next one: a datagram kept is lent from where it lies, and costs no copy.
    pub(crate) fn keeps_input(&self) -> bool {
        true
    }

    pub(crate) fn keep(&self) {
        self.keeping.set(true);
    }

    // The receive buffer is written by a receive (`recv_with`) and by the wait of a
    // service (`wait_for_datagram`) alone, so what a receive lent lies there until the link is next
    // asked for either.
    pub(crate) fn lends_until_next_receive(&self) -> bool {
        true
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn input_wait(&self) -> Option<WaitOn> {
        if self.owner_waits_input() {
            self.socket.input_wait()
        } else {
            None
        }
    }

    // The receive the link was made with for its socket's type (its `recv`).
    pub(crate) fn lend(&self, f: OnUnit<'_>) -> bool {
        (self.recv)(self, f)
    }

    /// [`Self::lend`] into a closure, as the tests read a link.
    #[cfg(test)]
    pub(crate) fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.lend(OnUnit::new(&mut |unit: &[u8]| f(unit)))
    }
}

/// How many datagrams one peer of a listener may have waiting for its link to read them: past it
/// a datagram is dropped and counted ([`UdpPort::overflows`]), so a peer that sends faster than
/// its session reads cannot take the listener's memory. Dropped, where a port with no slot free
/// leaves a datagram on the socket: the socket is one queue of every peer's datagrams, and one
/// left at its head holds back every peer's behind it, so a flood of one peer past its backlog
/// would stall the others. Only a port whose slots hold more datagrams than this reaches it.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub const PORT_PEER_BACKLOG: usize = 64;

/// The one socket a `udp/` listener is bound to, shared by the link of every peer it took.
///
/// UDP has no connections: every peer that opens a session sends its `InitSyn` to the one port,
/// so the node reads them all from one socket and tells the peers apart by the address each
/// datagram came from, as upstream's UDP listener keeps a link per source address
/// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `A new peers has sent data to this socket`)
/// and as the lwIP listener of the slot profile does (`wz_session_lwip::listener`). Whoever reads
/// first (the listener looking for a new peer, or any peer's link) takes what the socket holds,
/// while the port has room for it, and sorts it: a datagram from a peer that has a link waits for
/// that link
/// ([`PortPeer`]); an `InitSyn` from a source with none opens one, which the listener hands out
/// ([`UdpPort::take_fresh`]); anything else is a stray, dropped and counted, which costs no link.
/// A link that is let go of frees its source, whose next `InitSyn` opens a new link.
///
/// The port and the links of its peers are shared as the sessions of its stack count a link's
/// handles (`N`): by one task, through cells; across threads, through handles counted atomically
/// and the profile's lock around the book and the reads ([`CountKind::Local`]), so a link of the
/// port moves to whichever thread holds it. The peers it took and the datagrams it sorted for
/// them are kept in rows the stack's ports share ([`PortRows`]), in the memory the source `P`
/// gives ([`PortSource`]): what the session lent, or the heap's, counted to what the session
/// stated. `P` is the source of the links' kind ([`CountKind::Ports`]), named apart from `N`
/// because a kind that takes its links' memory on use counts what they share as the kind it wraps
/// does.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct UdpPort<
    S: DatagramSocket,
    N: CountKind = OneTask,
    P: PortSource<N::Flag> = <N as CountKind>::Ports,
> {
    socket: S,
    /// The number this port's rows carry in the book its stack's ports share.
    id: u32,
    /// Whether a source this port's reads sorted may wait in the book for the listener
    /// ([`Self::holds_fresh`]): what the port and its peers' links answer of it, with nothing of
    /// the book held.
    fresh: N::Flag,
    book: SharedBook<N, P>,
    /// What each datagram is read into, what the datagrams sorted for a peer are held in, and
    /// what the reads dropped: one reader at a time, whichever link reads.
    reads: N::Local<PortReads<P::Rx>>,
}

/// What the reads of a [`UdpPort`] keep: `R` is where it reads and holds its datagrams.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
struct PortReads<R> {
    rx: R,
    /// Datagrams from a source with no link that were not an `InitSyn`.
    strays: u32,
    /// Datagrams dropped for a full backlog, for no row of the queue, or for no memory to hold
    /// them in.
    overflows: u32,
    /// Datagrams longer than the read, which the socket cut to it and no link reads.
    cut: u32,
}

/// One peer a stack's udp ports took, while its link lasts: the port it came in on, its address,
/// and whether the listener has handed its link out yet. One row for each link a session may hold.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Debug, Clone)]
pub struct PortPeerRow {
    port: u32,
    peer: SocketAddr,
    /// What wakes the reader of the peer's link ([`DatagramSocket::wake_on_input`]).
    waker: Option<core::task::Waker>,
    fresh: bool,
    /// How many datagrams wait in the queue for this peer, so the backlog and the reads ask the
    /// row and not the queue. At most [`PORT_PEER_BACKLOG`]; it lies in the row's padding.
    queued: u16,
}

/// A datagram one of a stack's udp ports sorted for a peer, held in `H` until the peer's link
/// reads it. One row for each datagram the ports may hold at once.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct QueuedDatagram<H = LentHeld> {
    port: u32,
    peer: SocketAddr,
    held: H,
}

/// The rows a stack's udp ports keep their peers and the datagrams sorted for them in, which every
/// port of the stack shares: rows a session lent from the memory it reserved when it opened
/// (`P` [`Lent`], [`LentPorts`]), or rows the heap gives at the first peer and the first
/// datagram, counted to what the session stated (`P` [`OnUse`], [`HeapPorts`]); each datagram
/// held in `H`. A peer past the peers' rows is dropped and counted; a datagram past the queue's
/// rows is left on its socket by its port (`UdpPort::pump`). A peer's datagrams are read in the
/// order they were sorted, from the one queue of all the ports.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct PortRows<P: Storage = Lent, H = LentHeld> {
    peers: BoundedVec<PortPeerRow, { usize::MAX }, P>,
    queue: BoundedVec<QueuedDatagram<H>, { usize::MAX }, P>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<H> PortRows<Lent, H> {
    /// The rows a session lent: `peers` for the peers its ports take, `queue` for the datagrams
    /// they sort.
    pub fn over(
        peers: BoundedVec<PortPeerRow, { usize::MAX }, Lent>,
        queue: BoundedVec<QueuedDatagram<H>, { usize::MAX }, Lent>,
    ) -> Self {
        Self { peers, queue }
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<H> PortRows<OnUse, H> {
    /// Rows for `peers` peers and `datagrams` datagrams waiting at once, which take their memory
    /// at the first peer and the first datagram, all of each count at once.
    fn counted(peers: usize, datagrams: usize) -> Self {
        Self {
            peers: BoundedVec::counted(peers),
            queue: BoundedVec::counted(datagrams),
        }
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<P: SeqsGrow, H> PortRows<P, H> {
    fn row_mut(&mut self, port: u32, peer: SocketAddr) -> Option<&mut PortPeerRow> {
        self.peers
            .iter_mut()
            .find(|row| row.port == port && row.peer == peer)
    }

    /// How many datagrams wait for `peer` of `port`, `None` for a peer the port did not take.
    fn queued_for(&self, port: u32, peer: SocketAddr) -> Option<usize> {
        self.peers
            .iter()
            .find(|row| row.port == port && row.peer == peer)
            .map(|row| usize::from(row.queued))
    }

    /// Queue for `peer` of `port` the datagram `keep` holds, while fewer than
    /// [`PORT_PEER_BACKLOG`] wait for the peer: `Some(false)`, the datagram let go of, past the
    /// backlog (`keep` not called), when `keep` holds nothing, or when the queue is full or the
    /// heap refuses its rows; `None`, `keep` not called, for a peer the port did not take. One
    /// look at the peer's row serves its backlog and its count.
    fn queue_for(
        &mut self,
        port: u32,
        peer: SocketAddr,
        keep: impl FnOnce() -> Option<H>,
    ) -> Option<bool> {
        let Self { peers, queue } = self;
        let row = peers
            .iter_mut()
            .find(|row| row.port == port && row.peer == peer)?;
        Some(
            usize::from(row.queued) < PORT_PEER_BACKLOG
                && keep().is_some_and(|held| {
                    let queued = queue.push(QueuedDatagram { port, peer, held }).is_ok();
                    if queued {
                        row.queued = row.queued.saturating_add(1);
                    }
                    queued
                }),
        )
    }

    /// What wakes the reader of the link of `peer` of `port`, where the datagram just queued for it
    /// is the one it has waiting: a link with more is told of the first, and reads on while it
    /// holds one.
    fn woken_by_first(&self, port: u32, peer: SocketAddr) -> Option<core::task::Waker> {
        self.peers
            .iter()
            .find(|row| row.port == port && row.peer == peer)
            .filter(|row| row.queued == 1)?
            .waker
            .clone()
    }

    /// Take `peer` of `port`, whose `InitSyn` opened a link, with `held` its first datagram;
    /// `false`, nothing taken, when the peers' or the queue's rows are all held or the heap refuses
    /// them. Both tables' room is made before either is written, so a peer is never taken without
    /// its first datagram.
    fn take(&mut self, port: u32, peer: SocketAddr, held: H) -> bool {
        if !(self.peers.make_room() && self.queue.make_room()) {
            return false;
        }
        // The row counts its first datagram as it is written: the room made, neither push fails.
        let row = PortPeerRow {
            port,
            peer,
            waker: None,
            fresh: true,
            queued: 1,
        };
        self.peers.push(row).is_ok() && self.queue.push(QueuedDatagram { port, peer, held }).is_ok()
    }

    fn take_fresh(&mut self, port: u32) -> Option<SocketAddr> {
        let row = self
            .peers
            .iter_mut()
            .find(|row| row.port == port && row.fresh)?;
        row.fresh = false;
        Some(row.peer)
    }

    // The queue is read only for a peer that has a datagram in it, which its row tells.
    fn take_for(&mut self, port: u32, peer: SocketAddr) -> Option<H> {
        let row = self.row_mut(port, peer)?;
        row.queued = row.queued.checked_sub(1)?;
        let at = self
            .queue
            .iter()
            .position(|row| row.port == port && row.peer == peer)?;
        Some(self.queue.remove(at).held)
    }

    fn holds_for(&self, port: u32, peer: SocketAddr) -> bool {
        self.queued_for(port, peer).is_some_and(|queued| queued > 0)
    }

    /// Whether the queue has a row for one more datagram, of any peer.
    fn has_room(&self) -> bool {
        self.queue.free_slots() > 0
    }

    /// `held`, taken for `peer` of `port` and kept by its session, back ahead of every other
    /// datagram waiting for that peer, so the peer's next read is lent it again. `held` handed back
    /// when the port no longer has the peer or the queue no row for it.
    fn put_back(&mut self, port: u32, peer: SocketAddr, held: H) -> Result<(), H> {
        if self.row_mut(port, peer).is_none() {
            return Err(held);
        }
        let at = self
            .queue
            .iter()
            .position(|row| row.port == port && row.peer == peer)
            .unwrap_or(self.queue.len());
        self.queue
            .push(QueuedDatagram { port, peer, held })
            .map_err(|full| full.0.held)?;
        if let Some(behind) = self.queue.get_mut(at..) {
            behind.rotate_right(1);
        }
        if let Some(row) = self.row_mut(port, peer) {
            row.queued = row.queued.saturating_add(1);
        }
        Ok(())
    }

    fn forget(&mut self, port: u32, peer: SocketAddr) {
        self.peers
            .retain(|row| !(row.port == port && row.peer == peer));
        self.queue
            .retain(|row| !(row.port == port && row.peer == peer));
    }

    fn forget_port(&mut self, port: u32) {
        self.peers.retain(|row| row.port != port);
        self.queue.retain(|row| row.port != port);
    }
}

/// Where a [`UdpPort`] reads each datagram and holds those it sorted for a peer until the peer's
/// link reads them: one store for each port, made by its stack's source ([`PortSource::rx`]).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub trait PortStore {
    /// A datagram sorted for a peer, held until its link reads it: its bytes, exactly as long as
    /// the datagram the socket reported, cut to what it was read into.
    type Held: AsRef<[u8]>;

    /// What the next datagram is read into.
    fn read_into(&mut self) -> &mut [u8];

    /// The `len` bytes the last read reported, cut to what was read into.
    fn read(&self, len: usize) -> &[u8];

    /// The datagram of `len` bytes just read, held for a peer; `None` when there is no memory to
    /// hold it in, and the datagram is dropped.
    fn keep(&mut self, len: usize) -> Option<Self::Held>;

    /// Whether [`Self::keep`] has memory to hold the next datagram in, taking nothing: a port
    /// reads no datagram it has no room for.
    fn has_room(&self) -> bool;

    /// `held`, read by its link, back to the store.
    fn give_back(&mut self, held: Self::Held);
}

/// The first `len` bytes of a slot a session lent: a datagram a port over lent slots holds
/// ([`LentRx`]), which gives the slot back to its table as it is dropped.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct LentHeld<F: CellFlag = Cell<bool>>(ByteBuf<F>, usize);

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> AsRef<[u8]> for LentHeld<F> {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice().get(..self.1).unwrap_or_default()
    }
}

/// A port's reads over a table of slots its session lent: a slot read into, which a datagram
/// sorted for a peer keeps while the next read takes another. With none free the port reads no
/// further (`UdpPort::pump`); a datagram read as another port took the last one is dropped and
/// counted, and the slot is read into again.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct LentRx<F: CellFlag = Cell<bool>> {
    table: LentByteCells<F>,
    read: ByteBuf<F>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> PortStore for LentRx<F> {
    type Held = LentHeld<F>;

    fn read_into(&mut self) -> &mut [u8] {
        self.read.as_mut_slice()
    }

    fn read(&self, len: usize) -> &[u8] {
        datagram_of(self.read.as_slice(), len)
    }

    /// The datagram keeps the slot it was read into, and another is taken for the next read.
    fn keep(&mut self, len: usize) -> Option<LentHeld<F>> {
        let next = self.table.claim()?;
        let slot = core::mem::replace(&mut self.read, next);
        let len = len.min(slot.as_slice().len());
        Some(LentHeld(slot, len))
    }

    /// The slot goes back to its table as `_held` is dropped.
    fn give_back(&mut self, _held: LentHeld<F>) {}

    /// The slot the next datagram keeps: the one read into is the port's already.
    fn has_room(&self) -> bool {
        self.table.has_free()
    }
}

/// A port's reads in memory of its own: a read buffer, and the buffers a peer's link gave back
/// once it read the datagram held in them, which the next datagram sorted is held in. A port whose
/// peers keep sending holds each datagram in a buffer it already has, and asks the heap only while
/// its backlog grows past any it held; a datagram the heap has no room for is dropped and counted.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct OwnRx {
    read: Vec<u8>,
    spare: Vec<Vec<u8>>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl PortStore for OwnRx {
    type Held = Vec<u8>;

    fn read_into(&mut self) -> &mut [u8] {
        &mut self.read
    }

    fn read(&self, len: usize) -> &[u8] {
        datagram_of(&self.read, len)
    }

    /// The datagram copied into a buffer a link gave back, or a new one, exactly as long.
    fn keep(&mut self, len: usize) -> Option<Vec<u8>> {
        let datagram = datagram_of(&self.read, len);
        let mut held = self.spare.pop().unwrap_or_default();
        held.clear();
        held.try_reserve_exact(datagram.len()).ok()?;
        held.extend_from_slice(datagram);
        Some(held)
    }

    /// Kept for the next datagram sorted, up to as many as one peer's backlog, so a burst that is
    /// over leaves no more buffers than a backlog holds.
    fn give_back(&mut self, held: Vec<u8>) {
        if self.spare.len() < PORT_PEER_BACKLOG && self.spare.try_reserve(1).is_ok() {
            self.spare.push(held);
        }
    }

    /// The heap is asked at the keep: how many datagrams wait is counted by the queue's rows
    /// (`PortRows::has_room`), and a heap that refuses the keep has the datagram dropped.
    fn has_room(&self) -> bool {
        true
    }
}

/// What a source gives the book of a stack's ports ([`PortSource::book`]): the rows the ports
/// share, stored as `S`, each datagram held in what the reads `R` hold it in, and `Reads`, what
/// makes each port's reads.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub type BookParts<S, R, Reads> = (PortRows<S, <R as PortStore>::Held>, Reads);

/// Where the udp ports of a stack whose links count their handles as a kind does keep their peers
/// and the datagrams sorted for them ([`CountKind::Ports`]), which a session hands the stack
/// once (`SessionLinks::lend_ports`): what it lent, or the heap, counted to what it stated. A
/// type, not only a value, so a kind whose sessions lend nothing makes its ports over the heap's
/// memory and names no lent table, and a kind whose sessions lend makes them over the lent one
/// and names no row of the heap. A source that gives no book (a session that lent nothing, or
/// sized nothing) refuses every port, so a port's memory is always bounded by its session's
/// statement.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub trait PortSource<F: CellFlag> {
    /// The storage of the book's rows.
    type Rows: SeqsGrow;

    /// What each port reads into and holds its peers' datagrams in.
    type Rx: PortStore;

    /// What the book keeps to make each port's reads ([`Self::rx`]).
    type Reads: Copy;

    /// The rows of the book the stack's ports share, and what makes each port's reads; `None`
    /// for a source that gives no port.
    fn book(self) -> Option<BookParts<Self::Rows, Self::Rx, Self::Reads>>;

    /// The reads of a port opened now; `None` when there is no memory for them, and the port is
    /// not opened.
    fn rx(reads: Self::Reads) -> Option<Self::Rx>;
}

/// The rows and the slots a session lent its udp ports from the memory it reserved when it opened:
/// a row for each peer and for each datagram held at once, and a slot for each datagram read or
/// held, which the ports share. What a kind whose sessions lend their links tables gives its
/// ports, `None` while nothing was lent.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct LentPorts<F: CellFlag = Cell<bool>> {
    rows: PortRows<Lent, LentHeld<F>>,
    slots: LentByteCells<F>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> LentPorts<F> {
    /// The ports' `rows` and the `slots` each datagram is read into and held in.
    pub fn new(rows: PortRows<Lent, LentHeld<F>>, slots: LentByteCells<F>) -> Self {
        Self { rows, slots }
    }

    /// The slots the ports read their datagrams into.
    pub fn slots(&self) -> LentByteCells<F> {
        self.slots
    }
}

/// What a session lent, while it lent something: each port claims a slot to read into, and a port
/// the table has no slot free for is not opened; nothing lent, no port.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> PortSource<F> for Option<LentPorts<F>> {
    type Rows = Lent;
    type Rx = LentRx<F>;
    type Reads = LentByteCells<F>;

    fn book(self) -> Option<(PortRows<Lent, LentHeld<F>>, LentByteCells<F>)> {
        self.map(|lent| (lent.rows, lent.slots))
    }

    fn rx(table: LentByteCells<F>) -> Option<LentRx<F>> {
        let read = table.claim()?;
        Some(LentRx { table, read })
    }
}

/// The ports' memory taken from the heap as they use it, counted to what the session stated
/// (`Self::sized`): the rows of the peers and of the datagrams waiting at once, taken at the
/// first of each, and for each port a read buffer of the session's batch and the buffers its
/// datagrams are held in. What a kind whose sessions take their links' memory on use gives its
/// ports ([`OnHeap`](crate::link_cells::OnHeap)); unsized, as a stack holds it before a session
/// sizes it, no port.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapPorts {
    /// The peers, the datagrams waiting at once, and the bytes of a port's read buffer.
    sized: Option<(usize, usize, usize)>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl HeapPorts {
    /// Rows for `peers` peers and `datagrams` datagrams waiting at once, and each port a read
    /// buffer of `bytes`, the largest datagram a link of the port receives whole: the counts a
    /// session's lent ports would have.
    pub const fn sized(peers: usize, datagrams: usize, bytes: usize) -> Self {
        Self {
            sized: Some((peers, datagrams, bytes)),
        }
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> PortSource<F> for HeapPorts {
    type Rows = OnUse;
    type Rx = OwnRx;
    type Reads = usize;

    fn book(self) -> Option<(PortRows<OnUse, Vec<u8>>, usize)> {
        let (peers, datagrams, bytes) = self.sized?;
        Some((PortRows::counted(peers, datagrams), bytes))
    }

    fn rx(bytes: usize) -> Option<OwnRx> {
        Some(OwnRx {
            read: crate::link_storage::zeroed_bytes(bytes)?,
            spare: Vec::new(),
        })
    }
}

/// The rows a stack's udp ports share, what makes each port's reads, and the number the next port
/// takes.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) struct PortBook<F: CellFlag, P: PortSource<F>> {
    rows: PortRows<P::Rows, <P::Rx as PortStore>::Held>,
    reads: P::Reads,
    next: u32,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag, P: PortSource<F>> PortBook<F, P> {
    /// The reads of a port opened now and the number it carries; `None`, no number taken, when
    /// the source has no memory for them.
    fn open_port(&mut self) -> Option<(u32, P::Rx)> {
        let rx = P::rx(self.reads)?;
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        Some((id, rx))
    }
}

/// The book a stack's ports share, as the sessions of the stack count a link's handles (`N`),
/// over the memory of the source `P`.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) type SharedBook<N, P> =
    CellRc<<N as CountKind>::Local<PortBook<<N as CountKind>::Flag, P>>, N>;

/// The book of the ports of a stack whose sessions count a link's handles as `N` does, over what
/// `source` gives: `None` for a source that gives no port, and the bytes of the book's cell when
/// the heap refuses it, what the source gave let go of.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) fn shared_book<N: CountKind, P: PortSource<N::Flag>>(
    source: P,
) -> Result<Option<SharedBook<N, P>>, usize> {
    let Some((rows, reads)) = source.book() else {
        return Ok(None);
    };
    <SharedBook<N, P>>::in_cells_of(
        &crate::link_cells::HeapCells,
        N::new_local(PortBook {
            rows,
            reads,
            next: 0,
        }),
    )
    .map(Some)
    .map_err(|_| <SharedBook<N, P>>::cell_bytes_of())
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, P: PortSource<Cell<bool>>> UdpPort<S, OneTask, P> {
    /// The port of `socket` over a book of its own, made of what `source` gives: a program's one
    /// port, outside a stack. `None` when the source gives no port, the heap has no room for the
    /// book, or the source no memory for the port's reads.
    pub fn new(socket: S, source: P) -> Option<Self> {
        let book = shared_book::<OneTask, P>(source).ok().flatten()?;
        Self::in_book(socket, &book)
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind, P: PortSource<N::Flag>> UdpPort<S, N, P> {
    /// The port of `socket`, keeping its peers and their datagrams in `book`, which the stack's
    /// ports share, and reading through what the book's source gives it: `None` when the source
    /// has nothing for the port (a lent table with no slot free, a heap with no room for the read
    /// buffer).
    pub(crate) fn in_book(socket: S, book: &SharedBook<N, P>) -> Option<Self> {
        let (id, rx) = N::with_local::<PortBook<N::Flag, P>, _>(book, PortBook::open_port)?;
        Some(Self {
            socket,
            id,
            fresh: <N::Flag as FlagCell>::new(false),
            book: book.clone(),
            reads: N::new_local(PortReads {
                rx,
                strays: 0,
                overflows: 0,
                cut: 0,
            }),
        })
    }

    /// Run `f` on the book the stack's ports share.
    fn with_book<U>(&self, f: impl FnOnce(&mut PortBook<N::Flag, P>) -> U) -> U {
        N::with_local::<PortBook<N::Flag, P>, U>(&self.book, f)
    }

    /// [`Self::with_book`] unless a holder has the book now: `None` then, and `f` has not run.
    fn try_with_book<U>(&self, f: impl FnOnce(&mut PortBook<N::Flag, P>) -> U) -> Option<U> {
        N::try_with_local::<PortBook<N::Flag, P>, U>(&self.book, f)
    }

    /// Run `f` on what the port's reads keep.
    fn with_reads<U>(&self, f: impl FnOnce(&mut PortReads<P::Rx>) -> U) -> U {
        N::with_local::<PortReads<P::Rx>, U>(&self.reads, f)
    }

    /// [`Self::with_reads`] unless a holder has them now: `None` then, and `f` has not run.
    fn try_with_reads<U>(&self, f: impl FnOnce(&mut PortReads<P::Rx>) -> U) -> Option<U> {
        N::try_with_local::<PortReads<P::Rx>, U>(&self.reads, f)
    }

    /// The address and port the socket is bound to.
    pub fn local(&self) -> SocketAddr {
        self.socket.local()
    }

    /// What another thread waits on for the socket's input, when the platform gives one.
    pub fn input_wait(&self) -> Option<WaitOn> {
        self.socket.input_wait()
    }

    /// When the socket's own layer is next to be read whatever input comes
    /// ([`DatagramSocket::step_due_ms`]).
    #[cfg(feature = "dtls")]
    pub(crate) fn step_due_ms(&self) -> Option<u64> {
        self.socket.step_due_ms()
    }

    /// Whether a source whose `InitSyn` opened a link may wait for the listener to take it: told
    /// as a read sorts one, whichever read, and cleared by a take that finds none
    /// ([`Self::take_fresh`]).
    pub(crate) fn holds_fresh(&self) -> bool {
        self.fresh.load(Ordering::Acquire)
    }

    /// Datagrams from a source with no link that were not an `InitSyn`.
    pub fn strays(&self) -> u32 {
        self.with_reads(|reads| reads.strays)
    }

    /// Datagrams longer than the port reads, which the socket cut to the read: none reaches a
    /// link or opens one.
    pub fn cut(&self) -> u32 {
        self.with_reads(|reads| reads.cut)
    }

    /// Datagrams dropped because their peer had [`PORT_PEER_BACKLOG`] waiting already, because no
    /// row of the queue was free, or because there was no memory to hold them in or to read the
    /// next one into.
    pub fn overflows(&self) -> u32 {
        self.with_reads(|reads| reads.overflows)
    }

    /// The share of the port of the next source whose `InitSyn` opened a link, after the socket
    /// was read: what a listener takes. `Ok(None)` when no new source waits; the socket's error
    /// when the read failed and no new source waits either.
    pub fn take_fresh(port: &CellRc<Self, N>) -> Result<Option<PortPeer<S, N, P>>, S::Error> {
        let pumped = port.pump(None);
        let next = port.with_book(|book| {
            let next = book.rows.take_fresh(port.id);
            // Cleared under the book's hold, which a read that sorts a new source holds as it
            // tells it, so a source sorted after this take stays told.
            if next.is_none() {
                port.fresh.store(false, Ordering::Release);
            }
            next
        });
        match next {
            Some(peer) => Ok(Some(PortPeer {
                port: port.clone(),
                peer,
            })),
            None => pumped.map(|()| None),
        }
    }

    /// Take what the socket holds and sort it, in a read of the link of the peer `reader` or, with
    /// `None`, the listener's look for a new source, while the port has room to hold one more datagram
    /// (`Self::has_room`). What it has no room for stays on the socket, in the stack's receive
    /// buffer, until a link's read gives a slot back, as upstream's listener leaves the socket
    /// unread while the link of the datagram it read last has not taken it
    /// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `link.received(buff, n).await;`): a
    /// port that read past its room would drop what the stack still had room to hold. Nothing
    /// waits for the slot: the socket stays readable while it holds a datagram, so every wait on
    /// it ends at once, and the link whose datagrams hold the slots is stepped at once
    /// (`DatagramSocket::holds_datagram`). A read that is already sorting (a link read from
    /// inside another's receive, or one on another thread) leaves the socket to it.
    fn pump(&self, reader: Option<SocketAddr>) -> Result<(), S::Error> {
        self.try_with_reads(|reads| -> Result<(), S::Error> {
            if S::LENT_CAPACITY.is_some() {
                // A socket that lends each datagram where it queued it has no copying receive:
                // the port copies what it lends into its reads, to sort it as it sorts a read.
                while self.has_room(reads)
                    && self.socket.lend_recv(&mut |datagram, from| {
                        let room = reads.rx.read_into();
                        let got = Received::copied(datagram.len(), room.len(), from);
                        if let (Some(to), Some(bytes)) =
                            (room.get_mut(..got.len), datagram.get(..got.len))
                        {
                            to.copy_from_slice(bytes);
                        }
                        self.sort(got, reads, reader);
                        true
                    })?
                {}
                return Ok(());
            }
            while self.has_room(reads) {
                let Some(got) = self.socket.try_recv(reads.rx.read_into())? else {
                    break;
                };
                self.sort(got, reads, reader);
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
    }

    /// Whether the port can hold one more datagram: a slot for its bytes and a row of the queue.
    /// Another port of the book may take the last of either between this look and the sort, which
    /// then drops and counts the datagram (`Self::sort`).
    fn has_room(&self, reads: &PortReads<P::Rx>) -> bool {
        reads.rx.has_room() && self.with_book(|book| book.rows.has_room())
    }

    /// Hand the datagram the reads just read (`got`) to the link of its peer, open a link for the
    /// source of an `InitSyn` that has none, and drop and count anything else: a datagram cut to
    /// the read is counted as cut and reaches no link, nor opens one. The reader of a link other
    /// than `reader`'s, whose read this is, is woken for the first datagram that waits for it: its
    /// wait is on the socket, which the datagram is no longer on.
    fn sort(&self, got: Received, reads: &mut PortReads<P::Rx>, reader: Option<SocketAddr>) {
        let id = self.id;
        let PortReads {
            rx,
            strays,
            overflows,
            cut,
        } = reads;
        let Received {
            len,
            from,
            cut: was_cut,
        } = got;
        if was_cut {
            *cut = cut.saturating_add(1);
            return;
        }
        let mut woken = None;
        let kept = self.with_book(|book| {
            let rows = &mut book.rows;
            if let Some(kept) = rows.queue_for(id, from, || rx.keep(len)) {
                if kept && reader != Some(from) {
                    woken = rows.woken_by_first(id, from);
                }
                kept
            } else if is_init_syn(rx.read(len)) {
                let taken = rx.keep(len).is_some_and(|held| rows.take(id, from, held));
                // No wait on the socket finds the source now: the port names none and is asked at
                // every step until a take finds none, and its links wait as for a buffer
                // (`PortPeer::holds_port_source`).
                if taken {
                    self.fresh.store(true, Ordering::Release);
                }
                taken
            } else {
                *strays = strays.saturating_add(1);
                true
            }
        });
        if !kept {
            *overflows = overflows.saturating_add(1);
        }
        // With the book let go of: the link's reader asks it as it wakes.
        if let Some(waker) = woken {
            waker.wake();
        }
    }

    /// `held`, read by its link, back to the port's reads ([`PortStore::give_back`]). A port that
    /// is reading meanwhile lets it go instead, which gives a slot back to its table as well.
    fn give_back(&self, held: <P::Rx as PortStore>::Held) {
        self.try_with_reads(|reads| reads.rx.give_back(held));
    }

    /// The next datagram taken for `peer`.
    fn take_for(&self, peer: SocketAddr) -> Option<<P::Rx as PortStore>::Held> {
        self.with_book(|book| book.rows.take_for(self.id, peer))
    }

    /// `held`, lent to `peer`'s link and kept by its session, back where that link reads first
    /// ([`PortRows::put_back`]); back to the port's reads when the peer is gone or the queue has
    /// no row for it.
    fn put_back(&self, peer: SocketAddr, held: <P::Rx as PortStore>::Held) {
        if let Err(held) = self.with_book(|book| book.rows.put_back(self.id, peer, held)) {
            self.give_back(held);
        }
    }

    /// Whether a datagram taken for `peer` waits to be read.
    fn holds_for(&self, peer: SocketAddr) -> bool {
        self.with_book(|book| book.rows.holds_for(self.id, peer))
    }

    /// Keep `waker`, what wakes the reader of `peer`'s link ([`DatagramSocket::wake_on_input`]).
    fn wake_for(&self, peer: SocketAddr, waker: &core::task::Waker) {
        let waits = self.with_book(|book| {
            book.rows.row_mut(self.id, peer).is_some_and(|row| {
                row.waker = Some(waker.clone());
                row.queued > 0
            })
        });
        if waits {
            waker.wake_by_ref();
        }
    }

    /// `peer`'s link is gone: what was taken for it goes, and its next `InitSyn` opens a link.
    fn forget(&self, peer: SocketAddr) {
        self.try_with_book(|book| book.rows.forget(self.id, peer));
        #[cfg(feature = "dtls")]
        self.socket.forget_peer(peer);
    }
}

/// A port that goes takes its peers' rows and their datagrams with it, so the rows it held serve
/// the stack's next port.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind, P: PortSource<N::Flag>> Drop for UdpPort<S, N, P> {
    fn drop(&mut self) {
        self.try_with_book(|book| book.rows.forget_port(self.id));
    }
}

/// Why a [`PortPeer`] failed: the port's socket said so, or the share was asked to bind, which
/// only a port does.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortPeerError<E> {
    /// The port's socket failed.
    Socket(E),
    /// A share of a port is made by its listener and never bound.
    Unbound,
}

/// One peer's share of a [`UdpPort`]: the socket of the link a listener took for that peer. It
/// reads the datagrams that peer sent, whoever took them off the socket, and sends through the
/// port's socket; dropping it frees the peer's source on the port.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct PortPeer<
    S: DatagramSocket,
    N: CountKind = OneTask,
    P: PortSource<N::Flag> = <N as CountKind>::Ports,
> {
    port: CellRc<UdpPort<S, N, P>, N>,
    peer: SocketAddr,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind, P: PortSource<N::Flag>> PortPeer<S, N, P> {
    /// The peer this share reads and sends for.
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind, P: PortSource<N::Flag>> Drop for PortPeer<S, N, P> {
    fn drop(&mut self) {
        self.port.forget(self.peer);
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind, P: PortSource<N::Flag>> DatagramSocket for PortPeer<S, N, P> {
    type Error = PortPeerError<S::Error>;

    type Waits = S::Waits;

    const CARRIED: bool = S::CARRIED;

    const IPV6: bool = S::IPV6;

    // Over a socket that lends, the port reads by lending and its share lends what was sorted
    // for it (`Self::lend_recv`), so a link over the share holds no receive buffer either.
    const LENT_CAPACITY: Option<usize> = S::LENT_CAPACITY;

    // A share's link is the port's socket's kind of link.
    #[cfg(feature = "dtls")]
    const LINK: DatagramLink = S::LINK;

    // A failure of the port's socket is the port's: read as that socket reads it.
    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        match error {
            PortPeerError::Socket(error) => S::lost_cause_of(error),
            PortPeerError::Unbound => None,
        }
    }

    fn lost_datagram(error: &Self::Error) -> Option<DatagramLoss> {
        match error {
            PortPeerError::Socket(error) => S::lost_datagram(error),
            PortPeerError::Unbound => None,
        }
    }

    type Net = S::Net;

    fn bind(_net: &S::Net, _at: SocketAddr) -> Result<Self, Self::Error> {
        Err(PortPeerError::Unbound)
    }

    fn local(&self) -> SocketAddr {
        self.port.local()
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.port.socket.interfaces_of(address, each)
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        self.port
            .socket
            .send_to(to, bytes)
            .map_err(PortPeerError::Socket)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        if !self.holds_datagram() {
            self.port.socket.wait_readable(timeout_ms);
        }
    }

    // A blocking read would take another peer's datagram as well as this one's: the link waits
    // and then reads what was sorted for it.
    fn times_out(&self) -> bool {
        false
    }

    // A hold takes nothing off the port's socket, so a share holds as that socket does.
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = S::HOLDS;

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.port.socket.hold_for(timeout_us)
    }

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        self.try_recv(buf)
    }

    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        let pumped = self.port.pump(Some(self.peer));
        if let Some(held) = self.port.take_for(self.peer) {
            let datagram = held.as_ref();
            // Cut to the buffer and told so, as the stack tells a datagram longer than the read.
            let got = Received::copied(datagram.len(), buf.len(), self.peer);
            if let (Some(to), Some(from)) = (buf.get_mut(..got.len), datagram.get(..got.len)) {
                to.copy_from_slice(from);
            }
            self.port.give_back(held);
            return Ok(Some(got));
        }
        pumped.map(|()| None).map_err(PortPeerError::Socket)
    }

    // The datagram is lent where the port holds it; one the session keeps goes back ahead of the
    // peer's others, to be lent again first, as a lending socket leaves it at the queue's head.
    fn lend_recv(&self, f: &mut dyn FnMut(&[u8], SocketAddr) -> bool) -> Result<bool, Self::Error> {
        let pumped = self.port.pump(Some(self.peer));
        if let Some(held) = self.port.take_for(self.peer) {
            if f(held.as_ref(), self.peer) {
                self.port.give_back(held);
            } else {
                self.port.put_back(self.peer, held);
            }
            return Ok(true);
        }
        pumped.map(|()| false).map_err(PortPeerError::Socket)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.port.input_wait()
    }

    fn holds_datagram(&self) -> bool {
        self.port.holds_for(self.peer)
    }

    fn wake_on_input(&self, waker: &core::task::Waker) {
        self.port.wake_for(self.peer, waker);
    }

    // A source the port's book holds for its listener, whichever read took it off the socket.
    fn holds_port_source(&self) -> bool {
        self.port.holds_fresh()
    }
}

/// The socket of a datagram link of a stack that listens on `udp/`: a socket of the link's own (a
/// dial's, an acceptor's bound to its port) or its peer's share of a port ([`PortPeer`]), over
/// the memory `P` the port's kind keeps ([`PortSource`]). Every
/// datagram link of such a stack holds one, so a link of either kind holds one type of socket in
/// its words ([`DatagramFlow`] holds its socket erased, by the table of that type); each call is a
/// match on the kind, and none adds a call.
///
/// The constants are the platform socket's: a share has no receive timeout of its own and says so
/// when asked (`set_receive_timeout`), and the link then waits the tick as it would over the share.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub enum LinkSocket<
    S: DatagramSocket,
    N: CountKind = OneTask,
    P: PortSource<N::Flag> = <N as CountKind>::Ports,
> {
    /// A socket of the link's own.
    Own(S),
    /// The link's peer's share of a port.
    Port(PortPeer<S, N, P>),
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind, P: PortSource<N::Flag>> DatagramSocket
    for LinkSocket<S, N, P>
{
    type Error = PortPeerError<S::Error>;

    type Waits = S::Waits;

    const CARRIED: bool = S::CARRIED;

    const IPV6: bool = S::IPV6;

    const CAN_SET_RECEIVE_TIMEOUT: bool = S::CAN_SET_RECEIVE_TIMEOUT;

    const RESOLVES: bool = S::RESOLVES;

    // A socket of its own posts its receives as the platform's does; a share is lent what its
    // port read, in the call (`recv_posted`).
    const COMPLETES_INTO_BUFFER: bool = S::COMPLETES_INTO_BUFFER;

    // Both kinds lend over a socket that lends: the own socket its queue, a share what its port
    // sorted (`PortPeer`).
    const LENT_CAPACITY: Option<usize> = S::LENT_CAPACITY;

    // Either kind is a link of its socket's kind.
    #[cfg(feature = "dtls")]
    const LINK: DatagramLink = S::LINK;

    type Net = S::Net;

    /// A socket of its own: a share is made by its port's listener and never bound.
    fn bind(net: &S::Net, at: SocketAddr) -> Result<Self, Self::Error> {
        S::bind(net, at)
            .map(Self::Own)
            .map_err(PortPeerError::Socket)
    }

    fn refuses_address(error: &Self::Error) -> bool {
        match error {
            PortPeerError::Socket(error) => S::refuses_address(error),
            PortPeerError::Unbound => false,
        }
    }

    fn address_in_use(error: &Self::Error) -> bool {
        match error {
            PortPeerError::Socket(error) => S::address_in_use(error),
            PortPeerError::Unbound => false,
        }
    }

    fn resolve(name: &crate::locator_text::NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
        S::resolve(name, found)
    }

    fn local(&self) -> SocketAddr {
        match self {
            Self::Own(socket) => socket.local(),
            Self::Port(share) => share.local(),
        }
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        match self {
            Self::Own(socket) => socket.send_to(to, bytes).map_err(PortPeerError::Socket),
            Self::Port(share) => share.send_to(to, bytes),
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        match self {
            Self::Own(socket) => socket.wait_readable(timeout_ms),
            Self::Port(share) => share.wait_readable(timeout_ms),
        }
    }

    fn times_out(&self) -> bool {
        match self {
            Self::Own(socket) => socket.times_out(),
            Self::Port(share) => share.times_out(),
        }
    }

    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = S::HOLDS;

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        match self {
            Self::Own(socket) => socket.hold_for(timeout_us),
            Self::Port(share) => share.hold_for(timeout_us),
        }
    }

    fn set_receive_timeout(&self, ms: c_int) -> bool {
        match self {
            Self::Own(socket) => socket.set_receive_timeout(ms),
            Self::Port(share) => share.set_receive_timeout(ms),
        }
    }

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        match self {
            Self::Own(socket) => socket.recv_waiting(buf).map_err(PortPeerError::Socket),
            Self::Port(share) => share.recv_waiting(buf),
        }
    }

    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        match self {
            Self::Own(socket) => socket.try_recv(buf).map_err(PortPeerError::Socket),
            Self::Port(share) => share.try_recv(buf),
        }
    }

    unsafe fn recv_posted(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        match self {
            // SAFETY: the caller's contract for this socket is the platform socket's, passed on.
            Self::Own(socket) => unsafe { socket.recv_posted(buf) }.map_err(PortPeerError::Socket),
            Self::Port(share) => share.try_recv(buf),
        }
    }

    fn posted_read(&self) -> PostedRead {
        match self {
            Self::Own(socket) => socket.posted_read(),
            Self::Port(_) => PostedRead::None,
        }
    }

    fn lend_recv(&self, f: &mut dyn FnMut(&[u8], SocketAddr) -> bool) -> Result<bool, Self::Error> {
        match self {
            Self::Own(socket) => socket.lend_recv(f).map_err(PortPeerError::Socket),
            Self::Port(share) => share.lend_recv(f),
        }
    }

    fn input_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Own(socket) => socket.input_wait(),
            Self::Port(share) => share.input_wait(),
        }
    }

    fn holds_datagram(&self) -> bool {
        match self {
            Self::Own(socket) => socket.holds_datagram(),
            Self::Port(share) => share.holds_datagram(),
        }
    }

    fn wake_on_input(&self, waker: &core::task::Waker) {
        match self {
            Self::Own(socket) => socket.wake_on_input(waker),
            Self::Port(share) => share.wake_on_input(waker),
        }
    }

    fn holds_port_source(&self) -> bool {
        match self {
            Self::Own(socket) => socket.holds_port_source(),
            Self::Port(share) => share.holds_port_source(),
        }
    }
}

/// The rows and the slots of a stack's ports over memory leaked for a test, as a session's arena
/// lends them: `peers` peer rows, `slots` slots of `bytes` and as many queue rows, and the table
/// of the slots, to read which are held.
#[cfg(all(test, feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) fn leaked_ports(peers: usize, slots: usize, bytes: usize) -> (LentPorts, LentByteCells) {
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    let size = Arena::byte_cells_bytes(bytes, slots)
        .and_then(|cells| Arena::table_bytes::<PortPeerRow>(peers).map(|rows| cells + rows))
        .and_then(|lent| Arena::table_bytes::<QueuedDatagram>(slots).map(|queue| lent + queue))
        .expect("within the address space");
    let region: &'static mut [Block] =
        alloc::vec![Block([0; ARENA_ALIGN]); size.div_ceil(ARENA_ALIGN)].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `size` bytes, and is leaked,
    // so nothing else uses it and it outlives every slot and row lent from it.
    let mut arena = unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), size) };
    let table = arena
        .lend_byte_cells(bytes, slots)
        .expect("the ports' slots");
    let rows = PortRows::over(
        arena.lend(peers).expect("the peers' rows"),
        arena.lend(slots).expect("the queue's rows"),
    );
    (LentPorts::new(rows, table), table)
}

/// The first `len` bytes of `buf`, as a socket reports a datagram it read into it: a length past
/// the buffer reads as the whole buffer, as the stack cuts a datagram longer than the read.
fn datagram_of(buf: &[u8], len: usize) -> &[u8] {
    buf.get(..len).unwrap_or(buf)
}

/// The largest power of two not above `want`, and `1` for `0`: a wait armed at it never ends
/// after the deadline it was computed from.
fn power_of_two_within(want: u64) -> u64 {
    want.checked_ilog2().map_or(1, |exp| 1 << exp)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::vec::Vec;
    use wz_session_core::link::LinkEndpoints;

    /// The place of the tests' links: each socket they hold one in, as a composer states it.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    type Tested =
        crate::erased_socket::OneOf<Loop, crate::erased_socket::OneOf<PostingUdp, Lending>>;
    /// See the heap profile's form with posted reads, which has a posting socket beside the loop
    /// and the lender.
    #[cfg(any(
        feature = "session-slot",
        all(feature = "alloc", not(feature = "posted-reads"))
    ))]
    type Tested = crate::erased_socket::OneOf<Loop, Lending>;

    /// The link the tests make, over the sockets of [`Tested`].
    type DatagramFlow = super::DatagramFlow<Tested>;

    /// A datagram sorted for a peer's link is held in a buffer the port keeps once the link read
    /// it, so a peer that keeps sending datagrams of one length is held in the same buffer each
    /// time and costs no allocation after its first. The datagram the listener's look takes off
    /// the socket waits there for the link, as it did before.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_holds_each_datagram_in_a_buffer_a_read_gave_back() {
        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 4, 64)).expect("the heap has room"),
        );
        queued(&port.socket, SYN);
        let peer = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the peer whose InitSyn came");
        let mut buf = [0u8; 64];
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        assert_eq!(spare(&port).len(), 1, "the read gave its buffer back");
        let mut held = None;
        for round in 0..3 {
            queued(&port.socket, b"put");
            // The listener's look takes the datagram off the socket and holds it for the link.
            assert!(UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .is_none());
            assert!(
                spare(&port).is_empty(),
                "round {round}: the datagram is held in the spare buffer"
            );
            assert_eq!(peer.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
            assert_eq!(&buf[..3], b"put");
            let at = spare(&port)[0];
            assert_eq!(
                *held.get_or_insert(at),
                at,
                "round {round}: the same buffer"
            );
        }
    }

    /// An `InitSyn` longer than the port's read (64 bytes here) arrives cut: the port counts it as
    /// cut and opens no link for it, nor counts it a stray; the whole one after it opens the link.
    /// A share whose link reads into a buffer shorter than a datagram sorted for it says the
    /// datagram is cut, so the link counts it in turn. Turned red by a port that sorts the head of
    /// a cut datagram, or a share that hands a datagram's head as all of it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_opens_no_link_for_a_cut_init_syn_and_a_share_tells_a_cut() {
        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 4, 64)).expect("the heap has room"),
        );
        let mut long = SYN.to_vec();
        long.resize(65, 0);
        queued(&port.socket, &long);
        assert!(
            UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .is_none(),
            "a cut InitSyn opens no link"
        );
        assert_eq!((port.cut(), port.strays()), (1, 0));
        queued(&port.socket, SYN);
        let peer = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the peer whose InitSyn came whole");
        let mut buf = [0u8; 64];
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        queued(&port.socket, b"longer");
        let mut short = [0u8; 4];
        assert_eq!(
            peer.try_recv(&mut short),
            Ok(Some(Received::cut_to(4, PEER))),
            "the share tells its link the datagram was cut"
        );
    }

    /// A link's socket of its own posts its receives into the buffer as its platform socket does,
    /// and a share of a port, which its port reads, is lent the datagram in the call and posts
    /// nothing. CONTROL: the receive posted finds nothing before it completes. Turned red by a
    /// link socket that reads its own socket in the call (`COMPLETES_INTO_BUFFER` left to the
    /// provided `false`, or `recv_posted` left to the provided `try_recv`, which this platform
    /// socket refuses), or a share that says a receive stands.
    #[cfg(all(
        feature = "udp-listen",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    #[test]
    fn a_link_socket_of_its_own_posts_as_its_platform_socket_and_a_share_does_not() {
        const { assert!(<LinkSocket<PostingUdp> as DatagramSocket>::COMPLETES_INTO_BUFFER) };
        let own = LinkSocket::<PostingUdp>::Own(PostingUdp::default());
        let LinkSocket::Own(platform) = &own else {
            unreachable!("made as its own");
        };
        let mut buf = [0u8; 16];
        // SAFETY: the same buffer at each call, untouched between them, outliving the socket.
        assert_eq!(unsafe { own.recv_posted(&mut buf) }, Ok(None), "CONTROL");
        assert_eq!(own.posted_read(), PostedRead::Pending);
        platform
            .inbound
            .borrow_mut()
            .push_back((b"own".to_vec(), PEER));
        platform.complete();
        assert_eq!(own.posted_read(), PostedRead::Done);
        // SAFETY: as above.
        assert_eq!(
            unsafe { own.recv_posted(&mut buf) },
            Ok(Some(Received::whole(3, PEER)))
        );
        assert_eq!(&buf[..3], b"own");
        assert_eq!(own.posted_read(), PostedRead::None);

        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 4, 64)).expect("the heap has room"),
        );
        queued(&port.socket, SYN);
        let share = LinkSocket::Port(
            UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .expect("the share of the peer whose InitSyn came"),
        );
        let mut buf = [0u8; 64];
        // SAFETY: a share posts nothing, so the buffer is free after the call.
        assert_eq!(
            unsafe { share.recv_posted(&mut buf) },
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        assert_eq!(share.posted_read(), PostedRead::None);
    }

    /// A port of the test's socket over a source the test lent.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    type LentPort = UdpPort<Loop, OneTask, Option<LentPorts>>;

    /// A port of the test's socket over the heap's memory.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    type HeapPort = UdpPort<Loop, OneTask, HeapPorts>;

    /// The buffers of its own a port keeps for the next datagram, by where each lies.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn spare(port: &HeapPort) -> Vec<*const u8> {
        port.with_reads(|reads| {
            reads
                .rx
                .spare
                .iter()
                .map(|buffer| buffer.as_ptr())
                .collect()
        })
    }

    /// A heap with no room for the book a port keeps its peers in is answered: the book is the
    /// bytes of its cell, and a port of its own is none, and the program goes on. Turned red by a
    /// book made over a cell the heap cannot refuse, which ends the process, or by a refusal
    /// that names other bytes than the book's cell.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_book_the_heap_has_no_room_for_is_refused_and_named() {
        let source = HeapPorts::sized(1, 1, 64);
        let refused =
            crate::table_tests::refused(|| shared_book::<OneTask, HeapPorts>(source).err());
        assert_eq!(
            refused,
            Some(<SharedBook<OneTask, HeapPorts>>::cell_bytes_of())
        );
        let socket = Loop::default();
        let port = crate::table_tests::refused(|| HeapPort::new(socket, source).is_none());
        assert!(port, "a port with no book is no port");
        assert!(
            matches!(shared_book::<OneTask, HeapPorts>(source), Ok(Some(_))),
            "CONTROL: a heap with room makes the book"
        );
    }

    /// A source no session sized, and one a session lent nothing, give no book and no port, so a
    /// port's memory is always what a session stated. Turned red by a book made for an unsized
    /// source, which would hold rows and buffers no session counted. The CONTROL is the heap's
    /// source sized, which gives a port.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_source_no_session_sized_or_lent_gives_no_port() {
        assert!(matches!(
            shared_book::<OneTask, HeapPorts>(HeapPorts::default()),
            Ok(None)
        ));
        assert!(HeapPort::new(Loop::default(), HeapPorts::default()).is_none());
        assert!(matches!(
            shared_book::<OneTask, Option<LentPorts>>(None),
            Ok(None)
        ));
        assert!(LentPort::new(Loop::default(), None).is_none());
        assert!(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 1, 64)).is_some(),
            "CONTROL: a sized source gives a port"
        );
    }

    /// `port` behind its first handle, as a listener holds it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn shared<S: DatagramSocket, P: PortSource<Cell<bool>>>(
        port: UdpPort<S, OneTask, P>,
    ) -> CellRc<UdpPort<S, OneTask, P>> {
        CellRc::try_on_heap(port).expect("the heap has room")
    }

    /// A port whose stack counts a link's handles across threads is shared, with the links of its
    /// peers, by handles another thread may hold, given a socket another thread may use, over
    /// lent memory and the heap's alike. Turned red by a port whose book or reads are cells
    /// whatever its count (an `Rc<RefCell<..>>`), or whose slots are flagged as cells.
    #[cfg(all(
        feature = "udp-listen",
        not(feature = "session-slot"),
        target_has_atomic = "8"
    ))]
    #[test]
    fn a_port_counted_across_threads_is_shared_by_handles_that_cross_threads() {
        use crate::link_cells::Atomic;
        fn crosses<T: Send + Sync>() {}
        crosses::<CellRc<UdpPort<NoDatagram, Atomic>, Atomic>>();
        crosses::<PortPeer<NoDatagram, Atomic>>();
        crosses::<SharedBook<Atomic, <Atomic as CountKind>::Ports>>();
        crosses::<CellRc<UdpPort<NoDatagram, Atomic, HeapPorts>, Atomic>>();
        crosses::<PortPeer<NoDatagram, Atomic, HeapPorts>>();
        crosses::<SharedBook<Atomic, HeapPorts>>();
    }

    /// A port over slots its session lent reads each datagram into one and holds it there for its
    /// peer's link, the next read taking another slot. With none free it reads no further: the
    /// datagram stays on the socket, and the first read after the link gave a slot back takes it,
    /// so a datagram past the slots is late and not lost. A slot the link read goes back to the
    /// table, and a port the table has no slot free for is not opened. The CONTROL is the same
    /// datagrams over the heap's memory, which holds both. Turned red by a port that reads past
    /// its slots (`UdpPort::has_room` left out of `UdpPort::pump`), which drops the second
    /// datagram and counts it, so the link never reads it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_over_lent_slots_leaves_a_datagram_it_has_no_slot_for_on_the_socket() {
        let mut buf = [0u8; 64];

        let own = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 2, 64)).expect("the heap has room"),
        );
        queued(&own.socket, SYN);
        let peer = UdpPort::take_fresh(&own)
            .expect("the socket reads")
            .expect("the share of the peer");
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        queued(&own.socket, b"one");
        queued(&own.socket, b"two");
        assert!(UdpPort::take_fresh(&own)
            .expect("the socket reads")
            .is_none());
        assert!(own.socket.inbound.borrow().is_empty(), "CONTROL: both held");
        assert_eq!(peer.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
        assert_eq!(&buf[..3], b"one");
        assert_eq!(peer.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
        assert_eq!(&buf[..3], b"two", "CONTROL: held in buffers of the heap");
        assert_eq!(own.overflows(), 0);

        let (ports, table) = leaked_ports(1, 2, 64);
        let book = shared_book::<OneTask, Option<LentPorts>>(Some(ports))
            .expect("the heap has room")
            .expect("a book over what was lent");
        let lent = shared(LentPort::in_book(Loop::default(), &book).expect("a slot to read into"));
        assert_eq!(table.in_use(), 1, "the slot read into");
        queued(&lent.socket, SYN);
        let peer = UdpPort::take_fresh(&lent)
            .expect("the socket reads")
            .expect("the share of the peer");
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        assert_eq!(
            table.in_use(),
            1,
            "the slot the InitSyn was held in went back"
        );
        queued(&lent.socket, b"one");
        queued(&lent.socket, b"two");
        assert!(UdpPort::take_fresh(&lent)
            .expect("the socket reads")
            .is_none());
        assert_eq!(table.in_use(), 2, "one held, one read into");
        assert_eq!(
            lent.socket.inbound.borrow().len(),
            1,
            "no slot was free to hold the second: it waits on the socket"
        );
        assert_eq!(peer.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
        assert_eq!(&buf[..3], b"one");
        assert_eq!(table.in_use(), 1, "the slot read went back");
        assert_eq!(peer.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
        assert_eq!(
            &buf[..3],
            b"two",
            "the read after the slot came back takes the second off the socket"
        );
        assert!(lent.socket.inbound.borrow().is_empty());
        assert_eq!(lent.overflows(), 0, "nothing was dropped");
        assert_eq!(peer.try_recv(&mut buf), Ok(None));

        let _last = table.claim().expect("the table's last slot");
        assert!(
            LentPort::in_book(Loop::default(), &book).is_none(),
            "a table with no slot free gives no port"
        );
    }

    /// A port whose queue has no row free reads no further, whoever the next datagram is for: one
    /// peer's datagrams that hold every row keep another's on the socket until a read of theirs
    /// gives a row back, as upstream's listener holds every peer behind the one whose link has not
    /// read. The other peer's datagram is late, not lost: nothing is dropped, and each link reads
    /// its own in the order they came. Turned red by a port that reads past its rows
    /// (`PortRows::has_room` left out of `UdpPort::has_room`), which drops the other peer's
    /// datagram and counts it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_with_no_row_free_leaves_the_next_datagram_on_the_socket_until_a_read() {
        let mut buf = [0u8; 64];
        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(2, 2, 64)).expect("the heap has room"),
        );
        queued(&port.socket, SYN);
        let first = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the first peer");
        assert_eq!(
            first.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        queued_from(&port.socket, SYN, Sender::Stranger);
        let second = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the second peer");
        assert_eq!(
            second.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), STRANGER)))
        );

        queued(&port.socket, b"a-1");
        queued(&port.socket, b"a-2");
        queued_from(&port.socket, b"b-1", Sender::Stranger);
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_none());
        assert_eq!(
            port.socket.inbound.borrow().len(),
            1,
            "the first peer's two hold both rows; the second's waits on the socket"
        );
        assert_eq!(
            second.try_recv(&mut buf),
            Ok(None),
            "nothing sorted for the second peer while no row is free"
        );
        assert_eq!(first.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
        assert_eq!(&buf[..3], b"a-1");
        assert_eq!(
            second.try_recv(&mut buf),
            Ok(Some(Received::whole(3, STRANGER)))
        );
        assert_eq!(
            &buf[..3],
            b"b-1",
            "read once the first peer's read gave a row back"
        );
        assert_eq!(first.try_recv(&mut buf), Ok(Some(Received::whole(3, PEER))));
        assert_eq!(&buf[..3], b"a-2");
        assert!(port.socket.inbound.borrow().is_empty());
        assert_eq!(port.overflows(), 0, "nothing was dropped");
    }

    /// A peer's row counts the datagrams that wait for it: each one queued, a peer the port took
    /// or not, and each one read, in the order they came; the reads and the backlog ask the row.
    /// Turned red by a count the queue does not move, or a read that takes another peer's.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_peers_row_counts_what_waits_for_it() {
        let other = SocketAddr::from(([192, 0, 2, 9], 7447));
        let mut rows = PortRows::<OnUse, Vec<u8>>::counted(2, 4);
        assert_eq!(
            rows.queued_for(0, PEER),
            None,
            "CONTROL: a peer the port did not take"
        );
        assert!(!rows.holds_for(0, PEER));
        assert!(rows.take(0, PEER, b"syn".to_vec()));
        assert!(rows.take(0, other, b"theirs".to_vec()));
        assert_eq!(
            rows.queue_for(0, PEER, || Some(b"two".to_vec())),
            Some(true)
        );
        assert_eq!(rows.queued_for(0, PEER), Some(2));
        assert_eq!(
            rows.queued_for(1, PEER),
            None,
            "the same peer on another port"
        );
        assert_eq!(rows.take_for(0, PEER).as_deref(), Some(&b"syn"[..]));
        assert_eq!(rows.take_for(0, PEER).as_deref(), Some(&b"two"[..]));
        assert_eq!(rows.queued_for(0, PEER), Some(0));
        assert!(!rows.holds_for(0, PEER));
        assert_eq!(rows.take_for(0, PEER), None);
        assert!(
            rows.holds_for(0, other),
            "the other peer's datagram waits still"
        );
        rows.forget(0, other);
        assert_eq!(rows.queued_for(0, other), None);
        assert_eq!(rows.take_for(0, other), None);
    }

    /// A datagram for a peer the port took is queued while the peer's backlog has room, and kept
    /// only then: a peer the port did not take, and one whose backlog is full, have nothing kept
    /// (`keep` not called), and a keep that holds nothing queues nothing. Turned red by a
    /// `PortRows::queue_for` that keeps past the backlog or for a peer the port did not take,
    /// or that counts a datagram it did not queue.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_is_kept_only_for_a_taken_peer_with_room_in_its_backlog() {
        let mut rows = PortRows::<OnUse, Vec<u8>>::counted(1, PORT_PEER_BACKLOG + 1);
        let kept = core::cell::Cell::new(0);
        let keep = || {
            kept.set(kept.get() + 1);
            Some(b"d".to_vec())
        };
        assert_eq!(rows.queue_for(0, PEER, keep), None, "a peer not taken");
        assert_eq!(kept.get(), 0, "and nothing kept for it");
        assert!(rows.take(0, PEER, b"syn".to_vec()));
        assert_eq!(rows.queue_for(0, PEER, || None), Some(false));
        assert_eq!(
            rows.queued_for(0, PEER),
            Some(1),
            "a keep that holds nothing queues nothing"
        );
        for _ in 1..PORT_PEER_BACKLOG {
            assert_eq!(rows.queue_for(0, PEER, keep), Some(true));
        }
        assert_eq!(rows.queued_for(0, PEER), Some(PORT_PEER_BACKLOG));
        let before = kept.get();
        assert_eq!(
            rows.queue_for(0, PEER, keep),
            Some(false),
            "the backlog is full"
        );
        assert_eq!(kept.get(), before, "and nothing kept past it");
        assert_eq!(rows.queued_for(0, PEER), Some(PORT_PEER_BACKLOG));
    }

    /// Rows counted for the heap take no memory until the first peer, then all of each count at
    /// once, and refuse a peer or a datagram past it as lent rows past theirs do. Turned red by
    /// rows that take their memory with the book, or that grow past what the session stated.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn heap_rows_take_their_counts_at_the_first_peer_and_no_more() {
        let other = SocketAddr::from(([192, 0, 2, 9], 7447));
        let mut rows = PortRows::<OnUse, Vec<u8>>::counted(1, 2);
        assert!(
            !rows.peers.holds_rows() && !rows.queue.holds_rows(),
            "no memory before a peer"
        );
        assert!(rows.take(0, PEER, b"syn".to_vec()));
        assert!(rows.peers.holds_rows() && rows.queue.holds_rows());
        assert!(
            !rows.take(0, other, b"theirs".to_vec()),
            "a peer past the count"
        );
        assert_eq!(
            rows.queue_for(0, PEER, || Some(b"two".to_vec())),
            Some(true)
        );
        assert_eq!(
            rows.queue_for(0, PEER, || Some(b"three".to_vec())),
            Some(false),
            "a datagram past the count"
        );
        assert_eq!(rows.queued_for(0, PEER), Some(2));
    }

    /// A heap that refuses the memory to hold a datagram in has the port drop it and count it,
    /// and the program goes on: the next `InitSyn`, with room, opens the link. Turned red by a
    /// buffer the heap cannot refuse, which ends the process.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_the_heap_has_no_room_for_is_dropped_and_counted() {
        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 2, 64)).expect("the heap has room"),
        );
        queued(&port.socket, SYN);
        let taken =
            crate::table_tests::refused(|| UdpPort::take_fresh(&port).map(|peer| peer.is_none()));
        assert_eq!(taken, Ok(true), "no memory to hold the InitSyn in");
        assert_eq!(port.overflows(), 1);
        queued(&port.socket, SYN);
        assert!(
            UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .is_some(),
            "CONTROL: the heap has room again"
        );
    }

    /// The allocations each of three rounds makes in which a peer sends two datagrams that its
    /// port sorts and its link reads, after the peer's `InitSyn` was taken and read.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn rounds_made<P: PortSource<Cell<bool>>>(
        port: &CellRc<UdpPort<Loop, OneTask, P>>,
    ) -> [usize; 3] {
        use crate::table_tests::allocations;

        let mut buf = [0u8; 64];
        queued(&port.socket, SYN);
        let peer = UdpPort::take_fresh(port)
            .expect("the socket reads")
            .expect("the share of the peer whose InitSyn came");
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        let mut made = [0; 3];
        for (round, made) in made.iter_mut().enumerate() {
            // The test's socket keeps what it is given on the heap: queued outside the count.
            queued(&port.socket, b"one");
            queued(&port.socket, b"two");
            let (fresh, sorted) = allocations(|| UdpPort::take_fresh(port).map(|p| p.is_none()));
            assert_eq!(fresh, Ok(true), "round {round}: no new peer");
            let (first, read_first) = allocations(|| peer.try_recv(&mut buf));
            assert_eq!(first, Ok(Some(Received::whole(3, PEER))));
            assert_eq!(&buf[..3], b"one", "round {round}: in the order they came");
            let (second, read_second) = allocations(|| peer.try_recv(&mut buf));
            assert_eq!(second, Ok(Some(Received::whole(3, PEER))));
            assert_eq!(&buf[..3], b"two", "round {round}: in the order they came");
            *made = sorted + read_first + read_second;
        }
        assert_eq!(port.overflows(), 0, "every datagram was held");
        made
    }

    /// A port over the slots and the rows its session lent reads, sorts and hands a peer's link its
    /// datagrams with no allocation, every round from the first after the peer's `InitSyn`: each
    /// datagram is read into a slot and held there, its row is a row of the lent queue, and the
    /// slot goes back to the table as the link reads it. The CONTROL is the same rounds over the
    /// heap's memory, whose first round allocates while the peer's backlog grows past the one
    /// buffer the `InitSyn`'s read gave back, so the count sees what a port allocates.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_over_lent_memory_sorts_a_peers_datagrams_without_the_heap() {
        let (ports, table) = leaked_ports(1, 3, 64);
        let book = shared_book::<OneTask, Option<LentPorts>>(Some(ports))
            .expect("the heap has room")
            .expect("a book over what was lent");
        let lent = shared(LentPort::in_book(Loop::default(), &book).expect("a slot to read into"));
        assert_eq!(
            rounds_made(&lent),
            [0; 3],
            "a port over lent slots and rows costs the heap nothing"
        );
        assert_eq!(table.in_use(), 1, "only the slot the next read goes into");

        let own = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(1, 4, 64)).expect("the heap has room"),
        );
        assert!(
            rounds_made(&own)[0] > 0,
            "CONTROL: a backlog past the buffers a port of its own kept allocates"
        );
    }

    /// Two ports of one stack over `source`, which holds one peer: a peer of the second port is
    /// not taken while the first port's peer holds the row, its `InitSyn` counted as an overflow,
    /// and is taken once that peer's link goes.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn one_peer_row_serves_two_ports<P: PortSource<Cell<bool>>>(source: P) {
        let book = shared_book::<OneTask, P>(source)
            .expect("the heap has room")
            .expect("a book");
        let first =
            shared(UdpPort::<Loop, OneTask, P>::in_book(Loop::default(), &book).expect("reads"));
        let second =
            shared(UdpPort::<Loop, OneTask, P>::in_book(Loop::default(), &book).expect("reads"));
        let mut buf = [0u8; 64];

        queued(&first.socket, SYN);
        let peer = UdpPort::take_fresh(&first)
            .expect("the socket reads")
            .expect("the one peer the rows hold");
        queued_from(&second.socket, SYN, Sender::Stranger);
        assert!(
            UdpPort::take_fresh(&second)
                .expect("the socket reads")
                .is_none(),
            "no row left for a peer of the other port"
        );
        assert_eq!(second.overflows(), 1);
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        drop(peer);
        queued_from(&second.socket, SYN, Sender::Stranger);
        assert!(
            UdpPort::take_fresh(&second)
                .expect("the socket reads")
                .is_some(),
            "the row the first peer held"
        );
    }

    /// The ports of one stack share the rows of its book, lent or counted on the heap, and take no
    /// peer past them, the row a peer held serving the next once its link goes. The CONTROL is a
    /// book of two peers, which takes the second.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn ports_share_their_rows_and_take_no_peer_past_them() {
        let (ports, _slots) = leaked_ports(1, 4, 64);
        one_peer_row_serves_two_ports(Some(ports));
        one_peer_row_serves_two_ports(HeapPorts::sized(1, 4, 64));

        let own = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(2, 4, 64)).expect("the heap has room"),
        );
        queued(&own.socket, SYN);
        let _first = UdpPort::take_fresh(&own)
            .expect("the socket reads")
            .expect("a peer");
        queued_from(&own.socket, SYN, Sender::Stranger);
        assert!(
            UdpPort::take_fresh(&own)
                .expect("the socket reads")
                .is_some(),
            "CONTROL: rows of two peers take a second"
        );
    }

    /// A source a peer's read took off the port's socket waits in the book, where no wait on the
    /// socket finds it: the port answers it may hold one until a take finds none, so the session
    /// asks it at every step meanwhile (`DatagramPort::asked_when_ready`), and each peer's link
    /// over the port tells its owner of it (`PortPeer::holds_port_source`), from the same word.
    /// Turned red by a sort that leaves the word untold (`UdpPort::sort`), by a take that clears
    /// it while it found a source or keeps it once it found none (`UdpPort::take_fresh`), or by a
    /// share that answers another word than its port's.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_source_a_peers_read_took_is_held_fresh_until_the_listener_takes_it() {
        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(2, 4, 64)).expect("the heap has room"),
        );
        assert!(!port.holds_fresh(), "nothing sorted yet");
        queued(&port.socket, SYN);
        let peer = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the peer whose InitSyn came");
        assert!(
            port.holds_fresh(),
            "a take that found a source may leave another"
        );
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_none());
        assert!(
            !port.holds_fresh(),
            "a take that found none clears the word"
        );
        assert!(!peer.holds_port_source(), "nor does the share tell of one");

        queued_from(&port.socket, SYN, Sender::Stranger);
        let mut buf = [0u8; 64];
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        assert!(
            port.holds_fresh(),
            "the source the peer's read took waits for the listener"
        );
        assert!(
            peer.holds_port_source(),
            "and the peer's link tells its owner of it"
        );
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_some());
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_none());
        assert!(!port.holds_fresh(), "the listener took it");
        assert!(!peer.holds_port_source(), "and the link tells of none");
    }

    /// What wakes a reader, counted.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[derive(Default)]
    struct Wakes(core::sync::atomic::AtomicUsize);

    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    impl std::task::Wake for Wakes {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
    }

    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    impl Wakes {
        fn made(&self) -> usize {
            self.0.load(core::sync::atomic::Ordering::Relaxed)
        }
    }

    /// The links of a port's peers share its one socket, so a read of one takes another's datagram
    /// off it, and no wait on the socket ends for that other link: its reader is woken by the sort,
    /// for the first datagram that waits and not for those behind it, by another link's read and by
    /// the listener's look alike, and not for a datagram its own read took. A reader that gives its
    /// waker with a datagram already waiting is woken at once. Turned red by a sort that wakes
    /// nobody (`UdpPort::sort`), by one that wakes for every datagram
    /// (`PortRows::woken_by_first`) or its own reader, and by a waker kept without a look at the
    /// queue (`UdpPort::wake_for`).
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_another_read_sorts_wakes_the_reader_of_its_link() {
        let port = shared(
            HeapPort::new(Loop::default(), HeapPorts::sized(2, 4, 64)).expect("the heap has room"),
        );
        let take = |from| {
            queued_at(&port.socket, SYN, from);
            UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .expect("the share of the source")
        };
        let peer = take(PEER);
        let stranger = take(STRANGER);
        let mut buf = [0u8; 64];
        let wakes = std::sync::Arc::new(Wakes::default());
        let waker = core::task::Waker::from(wakes.clone());

        stranger.wake_on_input(&waker);
        assert_eq!(wakes.made(), 1, "its InitSyn waits already");
        assert_eq!(
            stranger.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), STRANGER)))
        );
        assert!(peer.try_recv(&mut buf).is_ok_and(|got| got.is_some()));

        queued_at(&port.socket, b"one", STRANGER);
        queued_at(&port.socket, b"two", STRANGER);
        assert_eq!(peer.try_recv(&mut buf), Ok(None), "none of its own");
        assert!(stranger.holds_datagram(), "CONTROL: the read sorted them");
        assert_eq!(wakes.made(), 2, "once for the two");

        assert!(stranger.try_recv(&mut buf).is_ok_and(|got| got.is_some()));
        assert!(stranger.try_recv(&mut buf).is_ok_and(|got| got.is_some()));
        queued_at(&port.socket, b"three", STRANGER);
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_none());
        assert_eq!(wakes.made(), 3, "the listener's look tells it too");
        assert!(stranger.try_recv(&mut buf).is_ok_and(|got| got.is_some()));

        queued_at(&port.socket, b"four", STRANGER);
        queued_at(&port.socket, b"five", STRANGER);
        assert!(stranger.try_recv(&mut buf).is_ok_and(|got| got.is_some()));
        assert_eq!(wakes.made(), 3, "its own read wakes nobody");
    }

    /// A link over a socket of its own and one over a port's peer's share are one driver type
    /// (`LinkSocket`), each kind reading its own datagrams: the own socket's off the socket, the
    /// share's as its port sorted them. A share answers for itself where the port's socket would
    /// answer otherwise: it has no blocking read and no receive timeout of its own, so its link
    /// waits the tick and the port's socket is never armed for it. Turned red by a kind that reads
    /// through the other's path, or by a share that forwards a timeout to its port's socket.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn one_driver_reads_a_socket_of_its_own_and_a_ports_share_alike() {
        fn link(
            socket: LinkSocket<Loop>,
        ) -> super::DatagramFlow<crate::erased_socket::OneDatagram<LinkSocket<Loop>>> {
            super::DatagramFlow::initiator_with_buffers(socket, PEER, 64, TxRegion::heap(2, 32))
        }

        fn armable() -> Loop {
            Loop::from(LoopState {
                timeouts: true,
                can_arm: true,
                ..LoopState::default()
            })
        }

        let socket = armable();
        queued(&socket, b"own");
        let own = link(LinkSocket::Own(socket));
        assert_eq!(received(&own).as_deref(), Some(&b"own"[..]));
        assert!(
            own.held::<LinkSocket<Loop>>().times_out(),
            "the socket's own answer"
        );
        assert!(
            own.held::<LinkSocket<Loop>>().set_receive_timeout(8),
            "the socket's own answer"
        );

        let (ports, _slots) = leaked_ports(1, 4, 64);
        let book = shared_book::<OneTask, Option<LentPorts>>(Some(ports))
            .expect("the heap has room")
            .expect("a book over what was lent");
        let port = shared(LentPort::in_book(armable(), &book).expect("a slot to read into"));
        queued(&port.socket, SYN);
        let share = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the peer whose InitSyn came");
        let shared_link = link(LinkSocket::Port(share));
        assert_eq!(received(&shared_link).as_deref(), Some(SYN));
        queued(&port.socket, b"put");
        assert_eq!(received(&shared_link).as_deref(), Some(&b"put"[..]));
        assert!(
            !shared_link.held::<LinkSocket<Loop>>().times_out(),
            "a share reads what was sorted"
        );
        assert!(!shared_link
            .held::<LinkSocket<Loop>>()
            .set_receive_timeout(8));
        assert!(
            !port.socket.arms.borrow().contains(&8),
            "the port's socket is not armed for one peer"
        );
    }

    /// A link over a socket that lends each datagram where it queued it is lent its datagrams
    /// whichever kind of link socket holds it, and holds no receive buffer for either
    /// (`LinkSocket` answers the socket's `LENT_CAPACITY`): a socket of its own lends its
    /// queue's bytes, and a port over the socket copies what it lends into its reads to sort it,
    /// its share lending what was sorted for its peer, a datagram the session keeps lent again
    /// before the one behind it. The CONTROL is a link socket over a socket that copies, which
    /// lends nothing. Turned red by a `LinkSocket` or a share that answers no `LENT_CAPACITY` or
    /// lends nothing, by a port that reads a lending socket through its copying receive (which
    /// fails), and by a share that takes a kept datagram off its queue.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_link_socket_over_a_lending_socket_lends_whichever_its_kind() {
        fn link(
            socket: LinkSocket<Lending>,
        ) -> super::DatagramFlow<crate::erased_socket::OneDatagram<LinkSocket<Lending>>> {
            super::DatagramFlow::initiator_in(
                socket,
                PEER,
                RxRegion::absent(),
                TxRegion::heap(2, 32),
            )
        }

        assert_eq!(
            <LinkSocket<Lending> as DatagramSocket>::LENT_CAPACITY,
            Some(LENT)
        );
        assert_eq!(
            <LinkSocket<Loop> as DatagramSocket>::LENT_CAPACITY,
            None,
            "CONTROL: over a socket that copies"
        );

        let socket = Lending::default();
        socket
            .inbound
            .borrow_mut()
            .push_back((b"own".to_vec(), PEER));
        let queued_at = socket.inbound.borrow()[0].0.as_ptr();
        let own = link(LinkSocket::Own(socket));
        assert_eq!(own.link_rx_capacity(), LENT);
        let mut lent = None;
        assert!(own.recv_with(&mut |bytes| lent = Some((bytes.as_ptr(), bytes.to_vec()))));
        assert_eq!(
            lent,
            Some((queued_at, b"own".to_vec())),
            "a socket of its own lends the bytes where it queued them"
        );

        let (ports, _slots) = leaked_ports(1, 4, 64);
        let book = shared_book::<OneTask, Option<LentPorts>>(Some(ports))
            .expect("the heap has room")
            .expect("a book over what was lent");
        let port = shared(
            UdpPort::<Lending, OneTask, Option<LentPorts>>::in_book(Lending::default(), &book)
                .expect("a slot to read into"),
        );
        {
            let mut queue = port.socket.inbound.borrow_mut();
            queue.push_back((SYN.to_vec(), PEER));
            queue.push_back((b"put".to_vec(), PEER));
        }
        let share = UdpPort::take_fresh(&port)
            .expect("the socket lends")
            .expect("the share of the peer whose InitSyn came");
        assert!(
            port.socket.inbound.borrow().is_empty(),
            "the port took both off the socket"
        );
        let shared_link = link(LinkSocket::Port(share));
        assert_eq!(shared_link.link_rx_capacity(), LENT);
        assert!(shared_link.recv_with(&mut |_| shared_link.keep()));
        assert_eq!(
            received(&shared_link).as_deref(),
            Some(SYN),
            "a kept datagram is lent again first"
        );
        assert_eq!(received(&shared_link).as_deref(), Some(&b"put"[..]));
        assert_eq!(received(&shared_link), None);
        assert!(shared_link.rx_error().is_none());
        assert_eq!(port.overflows(), 0);
    }

    /// A datagram is the bytes the socket reported, cut to the buffer it was read into.
    #[test]
    fn a_datagram_is_cut_to_the_buffer_it_was_read_into() {
        assert_eq!(datagram_of(&[1, 2, 3], 2), &[1, 2][..]);
        assert_eq!(datagram_of(&[1, 2, 3], 3), &[1, 2, 3][..]);
        assert_eq!(datagram_of(&[1, 2, 3], 5), &[1, 2, 3][..]);
    }

    /// A wait is armed at the largest power of two not above it, and at `1` for none.
    #[test]
    fn a_wait_is_armed_at_the_largest_power_of_two_within_it() {
        assert_eq!(power_of_two_within(0), 1);
        assert_eq!(power_of_two_within(1), 1);
        assert_eq!(power_of_two_within(5), 4);
        assert_eq!(power_of_two_within(1024), 1024);
        assert_eq!(power_of_two_within(u64::MAX), 1 << 63);
    }

    /// The text a link names its ends by is zenoh's locator, the `Display` of the address behind
    /// the scheme, on either family; the longest IPv6 one still fits the default bound.
    #[test]
    fn a_locator_is_what_zenoh_prints_for_it() {
        use core::net::SocketAddrV6;
        for at in [
            SocketAddr::from(([0, 0, 0, 0], 0)),
            SocketAddr::from(([10, 0, 0, 1], 7447)),
            SocketAddr::from(([255, 255, 255, 255], 65535)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)),
            SocketAddr::from((Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1), 7446)),
            SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(
                    0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
                ),
                65535,
                0,
                u32::MAX,
            )),
        ] {
            for proto in [LinkProto::Udp, LinkProto::Tcp, LinkProto::Tls] {
                let locator = Locator::ip(proto, at);
                let printed = std::format!("{}/{at}", proto.scheme());
                assert_eq!(locator.text().finish(), Ok(printed.as_str()));
                assert_eq!(std::format!("{locator}"), printed);
            }
        }
        let ends = LinkEnds::ip(
            LinkProto::Udp.kind(),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 4000)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)),
        )
        .endpoints()
        .expect("a short IPv6 pair is held");
        assert_eq!(ends.src.as_str(), "udp/[::1]:4000");
        assert_eq!(ends.dst.as_str(), "udp/[::1]:7447");
    }

    /// The floor the locator bound is held to (at compile time, beside [`Locator::text`]) is the
    /// text of the widest IPv4 end, and the longest IP locator is the widest IPv6 end with a
    /// scope, for every scheme; so every IPv4 end is named whole.
    #[test]
    fn the_locator_floor_is_the_widest_ipv4_end_and_every_ipv4_end_fits() {
        use crate::session_drive::{LONGEST_IPV4_LOCATOR_LEN, LONGEST_IP_LOCATOR_LEN};
        use core::net::SocketAddrV6;
        let widest_v4 = SocketAddr::from(([255, 255, 255, 255], 65535));
        let widest_v6 = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            65535,
            0,
            u32::MAX,
        ));
        for proto in [LinkProto::Udp, LinkProto::Tcp, LinkProto::Tls] {
            let v4 = std::format!("{}", Locator::ip(proto, widest_v4));
            let v6 = std::format!("{}", Locator::ip(proto, widest_v6));
            assert_eq!(v4.len(), LONGEST_IPV4_LOCATOR_LEN, "{v4}");
            assert_eq!(v6.len(), LONGEST_IP_LOCATOR_LEN, "{v6}");
            assert_eq!(
                Locator::ip(proto, widest_v4).text().finish(),
                Ok(v4.as_str())
            );
        }
        let ends = LinkEnds::ip(LinkProto::Udp.kind(), widest_v4, widest_v4)
            .endpoints()
            .expect("every IPv4 pair is held");
        assert_eq!(ends.dst.as_str(), "udp/255.255.255.255:65535");
    }

    /// The text of every IP locator is written whole, the longest IPv6 end too, and a link is
    /// admitted exactly when the bound of the build's pair of locators holds both its ends: every
    /// link where the pair states no bound, and under a bound every IPv4 link and an IPv6 one as
    /// its text's length says (the widest one refused under a bound below it). Turned red by a
    /// text that cuts an end, by a bound applied where the pair states none (a build of a short
    /// `MAX_LOCATOR_LEN` without `session-slot` refusing the widest IPv6 link), or by an
    /// admission that answers otherwise than the length.
    #[test]
    fn a_link_is_admitted_exactly_when_its_pairs_bound_holds_both_ends() {
        use crate::session_drive::LONGEST_IP_LOCATOR_LEN;
        use core::net::SocketAddrV6;
        let widest_v4 = SocketAddr::from(([255, 255, 255, 255], 65535));
        let widest_v6 = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            65535,
            0,
            u32::MAX,
        ));
        let short_v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, 7447));
        for proto in [LinkProto::Udp, LinkProto::Tcp, LinkProto::Tls] {
            let v6 = Locator::ip(proto, widest_v6).text();
            assert_eq!(v6.finish().map(str::len), Ok(LONGEST_IP_LOCATOR_LEN));
            assert!(
                ends_fit_within(None, proto, widest_v6, widest_v6),
                "no bound"
            );
            let short = Some(LONGEST_IP_LOCATOR_LEN - 1);
            assert!(
                ends_fit_within(short, proto, widest_v4, widest_v4),
                "every IPv4 link"
            );
            assert!(ends_fit_within(short, proto, short_v6, short_v6));
            assert!(!ends_fit_within(short, proto, widest_v4, widest_v6));
            assert!(!ends_fit_within(short, proto, widest_v6, widest_v4));
            assert!(ends_fit_within(
                Some(LONGEST_IP_LOCATOR_LEN),
                proto,
                widest_v6,
                widest_v6
            ));
            let fits = wz_session_core::link::LinkEndpoints::BOUND
                .is_none_or(|bound| LONGEST_IP_LOCATOR_LEN <= bound);
            assert!(ends_fit(proto, widest_v4, widest_v4), "every IPv4 link");
            assert_eq!(ends_fit(proto, widest_v4, widest_v6), fits);
            assert_eq!(ends_fit(proto, widest_v6, widest_v4), fits);
        }
    }

    /// A dial binds the node's own address when the peer is of its family, and the unspecified
    /// address of the peer's family when it is not, on a port the stack picks either way.
    #[test]
    fn a_dial_binds_the_nodes_address_of_the_peers_family_or_the_unspecified_one() {
        let v4_node = IpAddr::from([10, 0, 0, 2]);
        let v6_node = IpAddr::from(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2));
        let v4_peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        let v6_peer = SocketAddr::from((Ipv6Addr::LOCALHOST, 7447));
        assert_eq!(dial_bind(v4_node, v4_peer), SocketAddr::new(v4_node, 0));
        assert_eq!(dial_bind(v6_node, v6_peer), SocketAddr::new(v6_node, 0));
        assert_eq!(
            dial_bind(v4_node, v6_peer),
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
        );
        assert_eq!(
            dial_bind(v6_node, v4_peer),
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
        );
    }

    /// A datagram the test queues for the driver to receive: its bytes and its source.
    type Datagram = (Vec<u8>, SocketAddr);
    /// A datagram the driver sent: where it went and its bytes.
    type Sent = (SocketAddr, Vec<u8>);

    /// A socket that is two queues: what the test queues for the driver to receive, and what the
    /// driver sent. The datagram a `recv_waiting` takes is the same one `try_recv` would, so the
    /// driver's two receive paths are told apart by which method was called.
    #[derive(Default)]
    struct Loop(Box<LoopState>);

    /// What a [`Loop`] holds, boxed so the socket fits the words a link holds its socket in.
    #[derive(Default)]
    struct LoopState {
        inbound: core::cell::RefCell<VecDeque<Datagram>>,
        sent: core::cell::RefCell<Vec<Sent>>,
        waits: Cell<u32>,
        waiting_reads: Cell<u32>,
        timeouts: bool,
        /// Whether `set_receive_timeout` takes a value, and the values it was asked to take.
        can_arm: bool,
        arms: core::cell::RefCell<Vec<c_int>>,
        /// The address the socket names as its own; `None` is [`LOCAL`].
        local: Option<SocketAddr>,
        /// What every send is refused with while set.
        refusing: Cell<Option<Refused>>,
        /// Whether the socket holds its caller (`hold_for`), and each hold it was asked for.
        #[cfg(feature = "fragment-pacing")]
        can_hold: bool,
        #[cfg(feature = "fragment-pacing")]
        holds: core::cell::RefCell<Vec<u64>>,
    }

    impl From<LoopState> for Loop {
        fn from(state: LoopState) -> Self {
            Self(Box::new(state))
        }
    }

    impl core::ops::Deref for Loop {
        type Target = LoopState;

        fn deref(&self) -> &LoopState {
            &self.0
        }
    }

    /// Why the test socket refused a call: a send it had no room for at that moment
    /// (`Full`), a datagram longer than it sends (`TooLong`), or any other.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Refused {
        Failed,
        Full,
        TooLong,
    }

    impl<P: crate::erased_socket::PlacedSockets> super::DatagramFlow<P> {
        /// The socket the link holds, read as the type `S` it was made over.
        fn held<S: 'static>(&self) -> &S {
            self.socket.peek::<S>()
        }

        /// The test's socket the link holds.
        fn looped(&self) -> &Loop {
            self.held::<Loop>()
        }
    }

    impl Loop {
        fn take(&self, buf: &mut [u8]) -> Option<Received> {
            let (bytes, from) = self.inbound.borrow_mut().pop_front()?;
            let got = Received::copied(bytes.len(), buf.len(), from);
            buf[..got.len].copy_from_slice(&bytes[..got.len]);
            Some(got)
        }
    }

    impl DatagramSocket for Loop {
        type Error = Refused;

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;

        type Net = ();

        fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Refused> {
            Ok(Loop::default())
        }

        fn local(&self) -> SocketAddr {
            self.local.unwrap_or(LOCAL)
        }

        fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Refused> {
            if let Some(why) = self.refusing.get() {
                return Err(why);
            }
            self.sent.borrow_mut().push((to, bytes.to_vec()));
            Ok(())
        }

        fn lost_datagram(error: &Refused) -> Option<DatagramLoss> {
            match error {
                Refused::Full => Some(DatagramLoss::NoRoom),
                Refused::TooLong => Some(DatagramLoss::Oversize),
                Refused::Failed => None,
            }
        }

        fn wait_readable(&self, _timeout_ms: c_int) {
            self.waits.set(self.waits.get() + 1);
        }

        fn times_out(&self) -> bool {
            self.timeouts
        }

        const CAN_SET_RECEIVE_TIMEOUT: bool = true;

        fn set_receive_timeout(&self, ms: c_int) -> bool {
            self.arms.borrow_mut().push(ms);
            self.can_arm
        }

        fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            self.waiting_reads.set(self.waiting_reads.get() + 1);
            Ok(self.take(buf))
        }

        fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            Ok(self.take(buf))
        }

        #[cfg(feature = "fragment-pacing")]
        const HOLDS: bool = true;

        // A hold takes exactly what it was asked, on no clock: the test tells the time.
        #[cfg(feature = "fragment-pacing")]
        fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
            if !self.can_hold {
                return (false, 0);
            }
            self.holds.borrow_mut().push(timeout_us);
            (true, timeout_us)
        }
    }

    /// A socket whose receives are posted into the buffer they are given and complete there
    /// later, as a socket's on a completion port do: a datagram the test queues lands in a receive
    /// posted only when the test completes it ([`PostingUdp::complete`]), or in the call that
    /// posts it when it is queued already. Its reads time out, so a wait of the link's loop would
    /// receive in the wait (`recv_waiting`), which it counts, as it counts a receive in the call.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    #[derive(Default)]
    struct PostingUdp {
        inbound: core::cell::RefCell<VecDeque<Datagram>>,
        /// The receive posted: where its buffer lies, its length, and what it completed with.
        posted: Cell<Option<(*mut u8, usize, Option<Received>)>>,
        /// The receives posted.
        posts: Cell<u32>,
        /// The calls handed a buffer other than the one a receive is posted into.
        moved_under: Cell<u32>,
        waiting_reads: Cell<u32>,
        /// The receives in the call.
        in_call: Cell<u32>,
    }

    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    impl PostingUdp {
        fn take(&self, buf: &mut [u8]) -> Option<Received> {
            let (bytes, from) = self.inbound.borrow_mut().pop_front()?;
            let got = Received::copied(bytes.len(), buf.len(), from);
            buf[..got.len].copy_from_slice(&bytes[..got.len]);
            Some(got)
        }

        /// Complete the receive posted with the datagram queued, as the stack does once one
        /// arrives.
        fn complete(&self) {
            let Some((at, len, None)) = self.posted.get() else {
                panic!("no receive is posted");
            };
            // SAFETY: the link handed this buffer to the receive posted, by the newest borrow of
            // it, and touches none of it until the receive is taken; the test completes it between
            // the link's receives.
            let room = unsafe { core::slice::from_raw_parts_mut(at, len) };
            let got = self.take(room).expect("a datagram to complete with");
            self.posted.set(Some((at, len, Some(got))));
        }
    }

    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    impl DatagramSocket for PostingUdp {
        type Error = Refused;

        type Waits = crate::session_drive::NoWaits;

        const COMPLETES_INTO_BUFFER: bool = true;

        type Net = ();

        fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Refused> {
            Ok(PostingUdp::default())
        }

        fn local(&self) -> SocketAddr {
            LOCAL
        }

        fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), Refused> {
            Ok(())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn times_out(&self) -> bool {
            true
        }

        fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            self.waiting_reads.set(self.waiting_reads.get() + 1);
            Ok(self.take(buf))
        }

        fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            self.in_call.set(self.in_call.get() + 1);
            Ok(self.take(buf))
        }

        unsafe fn recv_posted(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            let (at, len) = (buf.as_mut_ptr(), buf.len());
            if let Some((posted_at, posted_len, done)) = self.posted.get() {
                if posted_at != at || posted_len != len {
                    self.moved_under.set(self.moved_under.get() + 1);
                }
                let Some(got) = done else {
                    // The completion writes through the newest borrow of the buffer.
                    self.posted.set(Some((at, len, None)));
                    return Ok(None);
                };
                self.posted.set(None);
                return Ok(Some(got));
            }
            self.posts.set(self.posts.get() + 1);
            if let Some(got) = self.take(buf) {
                return Ok(Some(got));
            }
            self.posted.set(Some((at, len, None)));
            Ok(None)
        }

        fn posted_read(&self) -> PostedRead {
            match self.posted.get() {
                None => PostedRead::None,
                Some((_, _, None)) => PostedRead::Pending,
                Some((_, _, Some(_))) => PostedRead::Done,
            }
        }
    }

    /// A receive posted into the buffer and completed later is the datagram the next receive
    /// lends, as the one a wait kept is. While it is posted the link posts no second receive,
    /// hands every receive the same buffer and holds no input, and the wait of its loop receives
    /// nothing into the buffer; once it has completed the link holds input before any receive.
    /// Turned red by `holds_input` not asking the socket, or by a wait that receives into the
    /// buffer a receive is posted into (`wait_for_datagram` not asking
    /// `COMPLETES_INTO_BUFFER`).
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    #[test]
    fn a_completed_datagram_is_the_stash_the_next_receive_lends() {
        let link: DatagramFlow = DatagramFlow::initiator_with_buffers(
            PostingUdp::default(),
            PEER,
            64,
            TxRegion::heap(2, 32),
        );
        assert_eq!(received(&link), None, "nothing arrived");
        assert_eq!(
            link.held::<PostingUdp>().posts.get(),
            1,
            "the receive posted one"
        );
        assert_eq!(link.held::<PostingUdp>().posted_read(), PostedRead::Pending);
        assert!(!link.holds_input());
        link.held::<PostingUdp>()
            .inbound
            .borrow_mut()
            .push_back((b"early".to_vec(), PEER));
        link.wait_for_datagram();
        assert_eq!(
            link.held::<PostingUdp>().waiting_reads.get(),
            0,
            "the wait receives nothing into the buffer"
        );
        assert_eq!(received(&link), None, "the receive is posted still");
        assert_eq!(
            link.held::<PostingUdp>().posts.get(),
            1,
            "and not posted twice"
        );

        link.held::<PostingUdp>().complete();
        assert!(
            link.holds_input(),
            "a completed receive is input the link holds"
        );
        assert_eq!(received(&link).as_deref(), Some(&b"early"[..]));
        assert_eq!(link.held::<PostingUdp>().posted_read(), PostedRead::None);
        assert!(!link.holds_input());
        assert_eq!(
            link.held::<PostingUdp>().moved_under.get(),
            0,
            "every receive handed a posted receive its own buffer"
        );
    }

    /// A pool of `buffers` receive buffers of 64 bytes, lent from an arena of its own that the
    /// test process leaks, as a session's arena lends its links' pool.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads",
        feature = "session-unicast-accept"
    ))]
    fn pool(buffers: usize) -> wz_session_core::byte_cells::CountedByteCells {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let bytes = Arena::counted_cells_bytes(64, buffers).expect("a test's pool fits");
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every buffer.
        let mut arena = unsafe {
            Arena::over(
                core::ptr::NonNull::from(region).cast::<u8>(),
                blocks * ARENA_ALIGN,
            )
        };
        arena
            .lend_counted_cells_of(64, buffers)
            .expect("the arena holds the pool")
    }

    /// A pooled buffer is received into in the call, never posted into, so it goes back to the
    /// pool when nothing came and a second link of a pool of one receives its peer's datagram
    /// through it. CONTROL: a link over the same socket with a buffer of its own posts its
    /// receive. Turned red by a pooled receive that posts (`!pooled` dropped from `recv_room`),
    /// which keeps the pool's one buffer the first link's while its peer is quiet and leaves the
    /// second none to receive with.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads",
        feature = "session-unicast-accept"
    ))]
    #[test]
    fn a_pooled_buffer_is_received_into_in_the_call_and_goes_back_when_nothing_came() {
        let own: DatagramFlow = DatagramFlow::initiator_with_buffers(
            PostingUdp::default(),
            PEER,
            64,
            TxRegion::heap(2, 32),
        );
        assert_eq!(received(&own), None);
        assert_eq!(
            (
                own.held::<PostingUdp>().posts.get(),
                own.held::<PostingUdp>().in_call.get()
            ),
            (1, 0),
            "CONTROL: a buffer of the link's own is posted into"
        );

        let pool = pool(1);
        let quiet: DatagramFlow = DatagramFlow::initiator_in(
            PostingUdp::default(),
            PEER,
            RxRegion::pooled(pool),
            TxRegion::heap(2, 32),
        );
        let talking: DatagramFlow = DatagramFlow::initiator_in(
            PostingUdp::default(),
            PEER,
            RxRegion::pooled(pool),
            TxRegion::heap(2, 32),
        );
        assert_eq!(received(&quiet), None, "nothing arrived");
        assert_eq!(quiet.held::<PostingUdp>().posts.get(), 0, "nothing posted");
        assert_eq!(
            quiet.held::<PostingUdp>().in_call.get(),
            1,
            "received in the call"
        );
        assert_eq!(quiet.held::<PostingUdp>().posted_read(), PostedRead::None);
        assert_eq!(pool.in_use(), 0, "the buffer went back");

        talking
            .held::<PostingUdp>()
            .inbound
            .borrow_mut()
            .push_back((b"one".to_vec(), PEER));
        assert_eq!(
            received(&talking).as_deref(),
            Some(&b"one"[..]),
            "the second link receives through the pool's one buffer"
        );
        assert_eq!(talking.held::<PostingUdp>().posts.get(), 0);
        assert_eq!(pool.in_use(), 0, "and gives it back");
    }

    const fn v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, d)), port)
    }

    /// The address the test socket names as its own.
    const LOCAL: SocketAddr = v4(10, 0, 0, 2, 4000);

    const PEER: SocketAddr = v4(10, 0, 0, 1, 7447);

    /// Another end than [`PEER`], on the peer's port.
    const STRANGER: SocketAddr = v4(10, 0, 0, 9, 7447);

    /// An `InitSyn` header and a byte of body: what binds an accepting link. Only its first byte
    /// is read, by the binding.
    const SYN: &[u8] = &[0x01, 0x09];

    fn queued(socket: &Loop, bytes: &[u8]) {
        queued_from(socket, bytes, Sender::Peer);
    }

    /// Who a datagram the test queues comes from.
    enum Sender {
        Peer,
        Stranger,
    }

    fn queued_from(socket: &Loop, bytes: &[u8], from: Sender) {
        let from = match from {
            Sender::Peer => PEER,
            Sender::Stranger => STRANGER,
        };
        queued_at(socket, bytes, from);
    }

    fn queued_at(socket: &Loop, bytes: &[u8], from: SocketAddr) {
        socket
            .inbound
            .borrow_mut()
            .push_back((bytes.to_vec(), from));
    }

    /// The driver the tests of the wait and of the link's behaviour are made over, a link that
    /// dialled [`PEER`]: the heap profile's, with two outbound slots...
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn driver(socket: Loop) -> DatagramFlow {
        DatagramFlow::initiator_with_buffers(socket, PEER, 64, TxRegion::heap(2, 32))
    }

    /// ...or the slot profile's, whose two buffers are claimed from tables the test declares
    /// (more cells than tests run at once) and go back when the driver is dropped.
    #[cfg(feature = "session-slot")]
    fn driver(socket: Loop) -> DatagramFlow {
        let (rx, tx) = slot_buffers();
        DatagramFlow::initiator_in(socket, PEER, RxRegion::table(rx), TxRegion::whole(tx))
    }

    /// An accepting link, of the heap profile...
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn acceptor(socket: Loop) -> DatagramFlow {
        DatagramFlow::acceptor_with_buffers(socket, 64, TxRegion::heap(2, 32))
    }

    /// ...or of the slot profile.
    #[cfg(feature = "session-slot")]
    fn acceptor(socket: Loop) -> DatagramFlow {
        let (rx, tx) = slot_buffers();
        DatagramFlow::acceptor_in(socket, RxRegion::table(rx), TxRegion::whole(tx))
    }

    #[cfg(feature = "session-slot")]
    fn slot_buffers() -> (
        wz_session_core::byte_cells::ByteBuf,
        wz_session_core::byte_cells::ByteBuf,
    ) {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};
        static RX: ByteCells<64, 64> = ByteCells::new();
        static TX: ByteCells<32, 64> = ByteCells::new();
        (
            RX.claim().expect("a receive buffer"),
            TX.claim().expect("a frame buffer"),
        )
    }

    /// The locator pair a reader of the link writes its ends as, `None` while it names none.
    fn endpoints<P: PlacedSockets, C: CellFlag>(
        link: &super::DatagramFlow<P, C>,
    ) -> Option<LinkEndpoints> {
        link.link_ends()?.endpoints().ok()
    }

    /// What `recv_with` hands the session, or `None` when it hands nothing.
    fn received<P: PlacedSockets, C: CellFlag>(
        link: &super::DatagramFlow<P, C>,
    ) -> Option<Vec<u8>> {
        let mut got = None;
        link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
        got
    }

    /// The longest datagram a [`Lending`] socket queues.
    const LENT: usize = 48;

    /// A socket that lends each datagram where it queued it, as a stack that keeps what it
    /// received in buffers of its own does, and whose receive fails while it is told to. It has
    /// no copying receive: a link that asks it for one is answered with a failure.
    #[derive(Default)]
    struct Lending {
        inbound: core::cell::RefCell<VecDeque<Datagram>>,
        failing: Cell<bool>,
    }

    impl DatagramSocket for Lending {
        type Error = Refused;

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;

        type Net = ();

        const LENT_CAPACITY: Option<usize> = Some(LENT);

        fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Refused> {
            Ok(Self::default())
        }

        fn local(&self) -> SocketAddr {
            LOCAL
        }

        fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), Refused> {
            Ok(())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn times_out(&self) -> bool {
            false
        }

        fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            Err(Refused::Failed)
        }

        fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            Err(Refused::Failed)
        }

        fn lend_recv(&self, f: &mut dyn FnMut(&[u8], SocketAddr) -> bool) -> Result<bool, Refused> {
            if self.failing.get() {
                return Err(Refused::Failed);
            }
            let done = {
                let queue = self.inbound.borrow();
                let Some((bytes, from)) = queue.front() else {
                    return Ok(false);
                };
                f(bytes, *from)
            };
            if done {
                self.inbound.borrow_mut().pop_front();
            }
            Ok(true)
        }

        fn holds_datagram(&self) -> bool {
            !self.inbound.borrow().is_empty()
        }
    }

    /// A link that dialled [`PEER`] over a [`Lending`] socket, handed no receive memory: the
    /// heap profile's...
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn lent_driver(socket: Lending) -> DatagramFlow {
        DatagramFlow::initiator_in(socket, PEER, RxRegion::absent(), TxRegion::heap(2, 32))
    }

    /// ...or the slot profile's.
    #[cfg(feature = "session-slot")]
    fn lent_driver(socket: Lending) -> DatagramFlow {
        let (_, tx) = slot_buffers();
        DatagramFlow::initiator_in(socket, PEER, RxRegion::absent(), TxRegion::whole(tx))
    }

    /// A link over a socket that lends each datagram where it queued it reads it there: the
    /// session is lent the socket's own bytes, a stranger's datagram is passed over and taken off
    /// the queue, a datagram the session keeps stays at the head and is lent again whole, a
    /// receive from inside the lend reads nothing, and a failed lend is the link's receive
    /// failure. The link names the socket's longest datagram as what it receives. Turned red by a
    /// link that reads a lending socket through a buffer (its copying receive fails), by one that
    /// takes a kept datagram off the queue, and by one that hands the session a stranger's.
    #[test]
    fn a_link_over_a_lending_socket_reads_each_datagram_where_it_was_queued() {
        let link = lent_driver(Lending::default());
        assert_eq!(link.link_rx_capacity(), LENT);
        let socket = link.held::<Lending>();
        {
            let mut queue = socket.inbound.borrow_mut();
            queue.push_back((b"stray".to_vec(), STRANGER));
            queue.push_back((b"one".to_vec(), PEER));
            queue.push_back((b"two".to_vec(), PEER));
        }
        let queued_at = socket.inbound.borrow()[1].0.as_ptr();
        let mut lent = None;
        assert!(link.recv_with(&mut |bytes| lent = Some((bytes.as_ptr(), bytes.to_vec()))));
        assert_eq!(
            lent,
            Some((queued_at, b"one".to_vec())),
            "the session is lent the bytes where the socket queued them"
        );
        assert_eq!(
            socket.inbound.borrow().len(),
            1,
            "the stranger's and the lent are taken"
        );
        assert_eq!(link.foreign().strays, 1);

        let mut inner = None;
        assert!(link.recv_with(&mut |_| {
            inner = Some(received(&link));
            link.keep();
        }));
        assert_eq!(
            inner,
            Some(None),
            "a receive from inside the lend reads nothing"
        );
        assert_eq!(
            socket.inbound.borrow().len(),
            1,
            "a kept datagram stays queued"
        );
        assert!(link.holds_input());
        assert_eq!(
            received(&link).as_deref(),
            Some(&b"two"[..]),
            "and is lent again"
        );
        assert!(socket.inbound.borrow().is_empty());
        assert_eq!(
            link.foreign().strays,
            1,
            "a kept datagram is not judged again"
        );
        assert_eq!(received(&link), None);
        assert!(link.rx_error().is_none());

        socket.failing.set(true);
        assert_eq!(received(&link), None);
        assert!(
            link.rx_error().is_some(),
            "a failed lend is the link's receive failure"
        );
    }

    /// A send the socket had no room for, or refused as longer than it sends, loses that datagram
    /// alone: the driver answers it as `LinkDropCause::NoRoom` or `LinkDropCause::Oversize`,
    /// neither of which closes the session's send gate, and the next datagram goes; any other
    /// refused send is the writer's end. The CONTROL is the send before the refusal. Turned red by
    /// a `send_datagram` that answers every refused send as `WriterGone`, by one that reads a
    /// failed send as a lost datagram, and by one that reads a datagram too long as a full buffer.
    #[test]
    fn a_datagram_the_socket_has_no_room_for_is_lost_and_the_link_goes_on() {
        let link = driver(Loop::default());
        assert_eq!(
            link.send_blocking(b"first", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "CONTROL: a send the socket takes"
        );
        link.looped().refusing.set(Some(Refused::Full));
        assert_eq!(
            link.send_blocking(b"full", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
        );
        link.looped().refusing.set(None);
        assert_eq!(
            link.send_blocking(b"after", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "the link goes on once the socket has room"
        );
        link.looped().refusing.set(Some(Refused::TooLong));
        assert_eq!(
            link.send_blocking(b"too long", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        link.looped().refusing.set(None);
        assert_eq!(
            link.send_blocking(b"shorter", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "the link goes on after a datagram too long"
        );
        link.looped().refusing.set(Some(Refused::Failed));
        assert_eq!(
            link.send_blocking(b"failed", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        let sent: Vec<Vec<u8>> = link
            .looped()
            .sent
            .borrow()
            .iter()
            .map(|(_, bytes)| bytes.clone())
            .collect();
        assert_eq!(
            sent,
            [b"first".to_vec(), b"after".to_vec(), b"shorter".to_vec()]
        );
    }

    #[test]
    fn the_test_syn_is_an_init_syn() {
        assert!(wz_session_core::datagram_peer::is_init_syn(SYN));
    }

    #[test]
    fn an_acceptor_is_bound_by_the_first_init_syn_and_answers_its_source() {
        let link = acceptor(Loop::default());
        assert_eq!(link.peer(), None);
        assert!(endpoints(&link).is_none());
        assert_eq!(
            link.send_blocking(b"early", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
            "a send with no peer is reported, not swallowed"
        );

        // Before a session opens, what opens none is not the session's and binds nothing.
        queued_from(link.looped(), b"hello", Sender::Stranger);
        assert_eq!(received(&link), None);
        assert_eq!(link.peer(), None);
        assert!(endpoints(&link).is_none());

        queued(link.looped(), SYN);
        assert_eq!(received(&link).as_deref(), Some(SYN));
        assert_eq!(link.peer(), Some(PEER));
        let ends = endpoints(&link).expect("endpoints once the peer is known");
        assert_eq!(ends.src.as_str(), "udp/10.0.0.2:4000");
        assert_eq!(ends.dst.as_str(), "udp/10.0.0.1:7447");

        assert_eq!(
            link.send_blocking(b"reply", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.looped().sent.borrow().as_slice(),
            &[(PEER, b"reply".to_vec())]
        );
        assert_eq!(
            link.foreign(),
            ForeignCounts {
                strays: 1,
                refused: 0,
                cut: 0
            }
        );
    }

    /// The same binding over IPv6: an accepting link is bound by the first `InitSyn` from an IPv6
    /// end, names both ends in zenoh's bracketed text, answers that end, and passes over an IPv6
    /// stranger on the same port as it passes over an IPv4 one.
    #[test]
    fn an_ipv6_acceptor_is_bound_by_its_first_init_syn_and_names_its_ends_in_brackets() {
        let peer = SocketAddr::from((Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1), 7447));
        let stranger = SocketAddr::from((Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 9), 7447));
        let link = acceptor(Loop::from(LoopState {
            local: Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 4000))),
            ..LoopState::default()
        }));
        queued_at(link.looped(), SYN, peer);
        assert_eq!(received(&link).as_deref(), Some(SYN));
        assert_eq!(link.peer(), Some(peer));
        let ends = endpoints(&link).expect("endpoints once the peer is known");
        assert_eq!(ends.src.as_str(), "udp/[::1]:4000");
        assert_eq!(ends.dst.as_str(), "udp/[fd00::1]:7447");

        queued_at(link.looped(), b"stray", stranger);
        queued_at(link.looped(), b"peer", peer);
        assert_eq!(received(&link).as_deref(), Some(&b"peer"[..]));
        assert_eq!(
            link.send_blocking(b"reply", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.looped().sent.borrow().as_slice(),
            &[(peer, b"reply".to_vec())]
        );
        assert_eq!(link.foreign().strays, 1);
    }

    /// A receive asked from inside the lend finds the buffer lent and reads nothing, and the next
    /// datagram waits for the next receive. Turned red by a receive that borrows its buffer with
    /// `borrow_mut`, which panics there.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_receive_from_inside_the_lend_reads_nothing() {
        let link = driver(Loop::default());
        queued(link.looped(), b"first");
        queued(link.looped(), b"second");
        let mut inner = None;
        assert!(link.recv_with(&mut |_| inner = Some(received(&link))));
        assert_eq!(inner, Some(None), "the inner receive reads nothing");
        assert_eq!(received(&link).as_deref(), Some(&b"second"[..]));
    }

    /// The defect this rule exists for: one datagram from another address used to point the
    /// session's replies and keep-alives at that address until the peer next spoke. Now the
    /// session never sees it, on either receive, and every send still goes to the peer.
    #[test]
    fn a_strangers_datagram_reaches_no_session_and_moves_no_reply() {
        for accepted in [false, true] {
            let link = if accepted {
                let link = acceptor(Loop::default());
                queued(link.looped(), SYN);
                assert_eq!(received(&link).as_deref(), Some(SYN));
                link
            } else {
                driver(Loop::default())
            };
            queued_from(link.looped(), b"stray", Sender::Stranger);
            queued_from(link.looped(), SYN, Sender::Stranger);
            queued(link.looped(), b"peer");
            assert_eq!(
                received(&link).as_deref(),
                Some(&b"peer"[..]),
                "what the stranger sent is passed over, not handed to the session"
            );
            assert_eq!(link.peer(), Some(PEER));
            assert_eq!(
                link.send_blocking(b"keep-alive", Reliability::Reliable),
                LinkSendOutcome::Sent
            );
            assert_eq!(
                link.looped().sent.borrow().last().map(|sent| sent.0),
                Some(PEER),
                "the reply goes to the peer, accepted={accepted}"
            );
            assert_eq!(
                link.foreign(),
                ForeignCounts {
                    strays: 1,
                    refused: 1,
                    cut: 0
                },
                "accepted={accepted}"
            );
        }
    }

    /// A datagram the wait already took into the buffer is judged as one the receive takes.
    #[test]
    fn a_strangers_datagram_the_wait_took_is_passed_over_too() {
        let socket = Loop::from(LoopState {
            timeouts: true,
            ..LoopState::default()
        });
        let link = driver(socket);
        queued_from(link.looped(), b"stray", Sender::Stranger);
        link.service();
        assert_eq!(link.looped().waiting_reads.get(), 1, "the wait read it");
        assert_eq!(received(&link), None);
        assert_eq!(link.foreign().strays, 1);
    }

    /// An `InitSyn` longer than the link's receive buffer (64 bytes here) arrives cut: it is
    /// counted as cut, binds nothing and is handed to nobody, and the whole one after it binds the
    /// link. Turned red by a link that judges or lends the head of a cut datagram.
    #[test]
    fn a_cut_init_syn_binds_nothing_and_is_counted_as_cut() {
        let link = acceptor(Loop::default());
        let mut long = SYN.to_vec();
        long.resize(65, 0);
        queued(link.looped(), &long);
        assert_eq!(received(&link), None, "none of a cut datagram is read");
        assert_eq!(link.peer(), None, "and it binds nothing");
        queued(link.looped(), SYN);
        assert_eq!(received(&link).as_deref(), Some(SYN));
        assert_eq!(link.peer(), Some(PEER));
        assert_eq!(
            link.foreign(),
            ForeignCounts {
                strays: 0,
                refused: 0,
                cut: 1
            }
        );
    }

    /// An `InitSyn` one byte past the zenoh preset's MTU, at an accepting link of that preset's
    /// buffer, is refused as cut and binds nothing, as zenoh's listener reads none of it past its
    /// MTU; the `InitSyn` after it binds the link (the CONTROL). Turned red by an acceptor whose
    /// buffer is not the MTU, or one that judges the head of a datagram cut to it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_handshake_past_the_zenoh_mtu_is_refused_as_zenoh_refuses_it() {
        let link: DatagramFlow = DatagramFlow::acceptor(Loop::default());
        assert_eq!(link.link_rx_capacity(), UDP_RX_CAPACITY);
        let mut long = SYN.to_vec();
        long.resize(UDP_RX_CAPACITY + 1, 0);
        queued(link.looped(), &long);
        assert_eq!(received(&link), None, "none of it is read");
        assert_eq!(link.peer(), None, "and it binds nothing");
        assert_eq!(link.foreign().cut, 1);
        queued(link.looped(), SYN);
        assert_eq!(received(&link).as_deref(), Some(SYN));
        assert_eq!(link.peer(), Some(PEER));
    }

    /// The peer's datagram longer than the buffer is passed over in the receive that took it,
    /// counted as cut, and the receive reads on to the whole one behind it; one exactly as long as
    /// the buffer is whole. The same holds of one the wait took into the buffer. Turned red by a
    /// receive that lends a cut datagram or stops at it.
    #[test]
    fn the_peers_cut_datagram_is_passed_over_and_counted() {
        let link = driver(Loop::default());
        queued(link.looped(), &[7; 65]);
        queued(link.looped(), &[8; 64]);
        assert_eq!(
            received(&link),
            Some([8u8; 64].to_vec()),
            "the whole one behind it"
        );
        assert_eq!(link.foreign().cut, 1);

        let waiting = driver(Loop::from(LoopState {
            timeouts: true,
            ..LoopState::default()
        }));
        queued(waiting.looped(), &[7; 65]);
        waiting.service();
        assert_eq!(waiting.looped().waiting_reads.get(), 1, "the wait read it");
        assert_eq!(received(&waiting), None, "and kept none of it");
        assert_eq!(waiting.foreign().cut, 1);
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn an_initiator_sends_to_its_peer_before_it_has_heard_from_it() {
        let link = DatagramFlow::initiator_with_capacity(Loop::default(), PEER, 64);
        assert_eq!(link.peer(), Some(PEER));
        assert_eq!(
            link.send_blocking(b"init", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn the_session_encodes_into_a_lent_slot_and_the_slot_returns_at_the_send() {
        let link =
            DatagramFlow::initiator_with_buffers(Loop::default(), PEER, 64, TxRegion::heap(2, 32));
        assert_eq!(
            link.link_mtu(),
            32,
            "the bound is the slot the driver lends"
        );
        assert_eq!(link.link_rx_capacity(), 64);

        let first = link.tx_lend(32, Priority::Data).expect("a first frame");
        let second = link.tx_lend(32, Priority::Data).expect("a second frame");
        assert_ne!(first.grant.slot.0, second.grant.slot.0);
        assert!(
            link.tx_lend(32, Priority::Data).is_none(),
            "a ring the frames out fill is a refusal"
        );

        assert_eq!(first.len, 32);
        // SAFETY: the slot was lent to this test alone and is 32 bytes long.
        unsafe { core::slice::from_raw_parts_mut(first.base, 3) }.copy_from_slice(b"abc");
        assert_eq!(
            link.tx_slot_send(
                first.grant.slot,
                0,
                3,
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Sent
        );
        assert_eq!(link.looped().sent.borrow()[0].1, b"abc");
        assert!(
            link.tx_lend(32, Priority::Data).is_some(),
            "the frame's room is back once it is sent"
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_send_past_the_slot_is_dropped_oversize_and_gives_the_slot_back() {
        let link =
            DatagramFlow::initiator_with_buffers(Loop::default(), PEER, 64, TxRegion::heap(1, 8));
        let grant = link.tx_lend(4, Priority::Data).expect("a slot").grant;
        assert_eq!(
            link.tx_slot_send(grant.slot, 4, 5, Reliability::Reliable, Priority::Data),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        assert!(link.looped().sent.borrow().is_empty());
        assert!(link.tx_lend(4, Priority::Data).is_some());
    }

    /// The pacing of a datagram link's fragments (`fragment-pacing`), on the time the test tells
    /// the link and the holds its socket is asked for.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "fragment-pacing"
    ))]
    mod paced {
        use super::*;
        use wz_session_core::fragment_pacing::FragmentPacer;
        use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};

        /// The header of a transport Fragment (its message id), and of a Frame.
        const FRAGMENT: u8 = 0x06;
        const FRAME: u8 = 0x05;

        /// A link over a socket of `state` whose ring holds `records` slots, pacing `burst`
        /// fragments then `gap_us`, told the time 10 000 us.
        fn paced(state: LoopState, records: usize, burst: u32, gap_us: u64) -> DatagramFlow {
            let link = DatagramFlow::initiator_with_buffers(
                Loop::from(state),
                PEER,
                64,
                TxRegion::heap(records, 32),
            );
            assert!(link.pace_fragments(FragmentPacer::new(burst, gap_us)));
            link.pace_to(10_000);
            link
        }

        /// Write a datagram of `header` and `tag` into the slot `lent` and hand it back.
        fn hand_in(link: &DatagramFlow, lent: TxLent, header: u8, tag: u8) -> LinkSendOutcome {
            // SAFETY: the slot was lent to this test alone and is 32 bytes long.
            unsafe { core::slice::from_raw_parts_mut(lent.base, 2) }
                .copy_from_slice(&[header, tag]);
            link.tx_slot_send(lent.grant.slot, 0, 2, Reliability::Reliable, Priority::Data)
        }

        /// Hand the link a datagram of `header` and `tag` in a slot it lends.
        fn hand(link: &DatagramFlow, header: u8, tag: u8) -> LinkSendOutcome {
            let lent = link.tx_lend(32, Priority::Data).expect("a slot");
            hand_in(link, lent, header, tag)
        }

        /// The tags of the datagrams on the wire, in the order they were written.
        fn tags(link: &DatagramFlow) -> Vec<u8> {
            link.looped()
                .sent
                .borrow()
                .iter()
                .map(|(_, bytes)| bytes[1])
                .collect()
        }

        /// Of a run of fragments, a burst leaves back to back and the next is answered sent and
        /// kept until the gap has passed since the last write: no fragment is on the wire before
        /// the time the link is told reaches its due. Turned red by a link that writes a fragment
        /// whose wait is not 0 (`keep_paced`'s test of the pacer), or one that writes it before
        /// its due (`write_due`'s).
        #[test]
        fn a_burst_leaves_at_once_and_the_next_fragment_waits_for_the_gap() {
            let link = paced(LoopState::default(), 4, 2, 1_000);
            assert_eq!(hand(&link, FRAGMENT, 1), LinkSendOutcome::Sent);
            assert_eq!(hand(&link, FRAGMENT, 2), LinkSendOutcome::Sent);
            assert_eq!(
                hand(&link, FRAGMENT, 3),
                LinkSendOutcome::Sent,
                "answered sent, and kept"
            );
            assert_eq!(
                tags(&link),
                [1, 2],
                "no fragment past the burst before the gap"
            );
            assert_eq!(link.paced_due_us(), Some(11_000));
            link.pace_to(10_999);
            assert_eq!(tags(&link), [1, 2], "a microsecond before its due");
            link.pace_to(11_000);
            assert_eq!(tags(&link), [1, 2, 3], "written at its due");
            assert_eq!(link.paced_due_us(), None, "nothing kept");
        }

        /// A frame handed behind a kept fragment waits for it, as a writer's queue keeps its order,
        /// and leaves with it at its due; a frame that is not a fragment, with nothing kept, leaves
        /// at once and ends the run of fragments before it. Turned red by a link that writes a
        /// frame past a kept one (`keep_paced`'s `front().is_none()`), or that holds a
        /// frame that is not a fragment.
        #[test]
        fn a_frame_behind_a_kept_fragment_leaves_after_it() {
            let link = paced(LoopState::default(), 4, 1, 1_000);
            assert_eq!(hand(&link, FRAGMENT, 1), LinkSendOutcome::Sent);
            assert_eq!(hand(&link, FRAME, 2), LinkSendOutcome::Sent);
            assert_eq!(hand(&link, FRAGMENT, 3), LinkSendOutcome::Sent);
            assert_eq!(tags(&link), [1, 2, 3], "a frame ends the run before it");
            assert_eq!(hand(&link, FRAGMENT, 4), LinkSendOutcome::Sent);
            assert_eq!(hand(&link, FRAME, 5), LinkSendOutcome::Sent);
            assert_eq!(
                tags(&link),
                [1, 2, 3],
                "the frame waits behind the kept fragment"
            );
            link.pace_to(11_000);
            assert_eq!(
                tags(&link),
                [1, 2, 3, 4, 5],
                "both in the order they were handed"
            );
        }

        /// A sender asks for room: answered at once while the ring has a slot beside the kept
        /// fragment, with no hold; held by the socket until the kept fragment's due once the ring
        /// is full, which writes it and frees its slot, the wait it took answered. Turned red by
        /// a link that holds its sender while it has room (`wait_paced`'s `room()` first), or
        /// that answers a full ring with room before its due.
        #[test]
        fn a_sender_waits_only_while_the_paced_ring_is_full() {
            let link = paced(
                LoopState {
                    can_hold: true,
                    ..LoopState::default()
                },
                2,
                1,
                1_000,
            );
            assert_eq!(hand(&link, FRAGMENT, 1), LinkSendOutcome::Sent);
            assert_eq!(hand(&link, FRAGMENT, 2), LinkSendOutcome::Sent);
            assert_eq!(tags(&link), [1]);
            let (answer, lent) = link.wait_for_room_lent(
                Reliability::Reliable,
                Priority::Data,
                RoomWait::Block { wait_us: 5_000 },
            );
            assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Free));
            assert!(
                link.looped().holds.borrow().is_empty(),
                "no hold while there is room"
            );
            let lent = lent.expect("the ring's second slot");
            assert_eq!(hand_in(&link, lent, FRAGMENT, 3), LinkSendOutcome::Sent);
            assert!(
                link.tx_lend(32, Priority::Data).is_none(),
                "both slots hold kept fragments"
            );
            let answer = link.wait_for_room(Priority::Data, RoomWait::Block { wait_us: 5_000 });
            assert_eq!(
                answer,
                RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us: 1_000,
                }
            );
            assert_eq!(*link.looped().holds.borrow(), [1_000], "held until the due");
            assert_eq!(
                tags(&link),
                [1, 2],
                "the first kept fragment left at its due"
            );
            assert!(
                link.tx_lend(32, Priority::Data).is_some(),
                "its slot is free"
            );
        }

        /// A full ring whose first kept frame is due past the sender's wait holds the sender for
        /// the wait and answers congestion, nothing written; over a socket that cannot hold, it
        /// answers congestion at once. Turned red by a wait past its budget (`wait_paced`'s
        /// `left_us`), or one that answers room on a socket that did not hold.
        #[test]
        fn a_full_ring_past_the_wait_or_over_a_socket_that_cannot_hold_is_congested() {
            for can_hold in [true, false] {
                let link = paced(
                    LoopState {
                        can_hold,
                        ..LoopState::default()
                    },
                    2,
                    1,
                    1_000,
                );
                assert_eq!(hand(&link, FRAGMENT, 1), LinkSendOutcome::Sent);
                assert_eq!(hand(&link, FRAGMENT, 2), LinkSendOutcome::Sent);
                assert_eq!(hand(&link, FRAGMENT, 3), LinkSendOutcome::Sent);
                let answer = link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us: 400 });
                let (waited_us, holds) = if can_hold {
                    (400, std::vec![400])
                } else {
                    (0, Vec::new())
                };
                assert_eq!(
                    answer,
                    RoomAnswer {
                        room: LinkRoom::Congested,
                        waited_us,
                    },
                    "a socket that can hold: {can_hold}"
                );
                assert_eq!(*link.looped().holds.borrow(), holds);
                assert_eq!(tags(&link), [1], "nothing written before the due");
            }
        }

        /// A paced link keeps a fragment not due yet in the record it was lent, so its ring is its
        /// writer's queue: once the kept fragments fill it no slot is lent; and its Close writes all
        /// it keeps, in order, the pacing set aside, which gives the records back. Turned red by a
        /// link that keeps a frame outside its record, or a close that leaves kept frames behind
        /// (`write_kept_now`).
        #[test]
        fn a_paced_links_kept_fragments_fill_its_ring_and_its_close_writes_them_all() {
            let link = paced(LoopState::default(), PACED_FRAMES, 1, 1_000);
            assert_eq!(hand(&link, FRAGMENT, 0), LinkSendOutcome::Sent);
            let mut tag = 1u8;
            while let Some(lent) = link.tx_lend(32, Priority::Data) {
                assert!(
                    usize::from(tag) <= PACED_FRAMES,
                    "no more kept than the ring holds records"
                );
                assert_eq!(hand_in(&link, lent, FRAGMENT, tag), LinkSendOutcome::Sent);
                tag += 1;
            }
            assert!(tag > 1, "CONTROL: a fragment was kept");
            assert_eq!(tags(&link), [0], "every later fragment kept");
            link.write_kept_now();
            assert_eq!(
                tags(&link),
                (0..tag).collect::<Vec<u8>>(),
                "all written at the close, in order"
            );
            assert!(
                link.tx_lend(32, Priority::Data).is_some(),
                "their records are given back"
            );
        }
    }

    /// A datagram handed over as bytes is copied into a slot the link lends and sent from there:
    /// refused as one the link lends no slot for while the session holds every slot, refused as
    /// oversize past a slot with the slot given back, and sent once a slot is free. Turned red by a
    /// byte send that writes to the socket without a slot, or keeps the slot of an oversize one.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_of_bytes_is_sent_from_a_slot_the_link_lends() {
        let link =
            DatagramFlow::initiator_with_buffers(Loop::default(), PEER, 64, TxRegion::heap(1, 8));
        let held = link.tx_lend(8, Priority::Data).expect("the whole ring");
        assert_eq!(
            link.send_blocking(b"init", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
        );
        link.tx_slot_abort(held.grant.slot);
        assert_eq!(
            link.send_blocking(b"nine bytes", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        assert!(link.looped().sent.borrow().is_empty(), "nothing sent yet");
        assert_eq!(
            link.send_blocking(b"init", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.looped().sent.borrow().as_slice(),
            &[(PEER, b"init".to_vec())]
        );
        assert!(
            link.tx_lend(4, Priority::Data).is_some(),
            "the slot is back once it is sent"
        );
    }

    /// A driver given no storage lends its session the slots it needs, each as long as what its
    /// buffer receives, and none past them while they are out. Turned red by a driver that lends
    /// fewer (`TxRegion::for_link` without its `max`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_driver_given_no_storage_lends_its_sessions_slots_of_what_its_buffer_receives() {
        let link = DatagramFlow::acceptor_with_capacity(Loop::default(), 64);
        let held = [(); wz_session_core::link::SESSION_TX_SLOTS].map(|()| {
            link.tx_lend(64, Priority::Data)
                .expect("a frame its session needs")
        });
        for lent in &held {
            assert_eq!(lent.len, 64);
        }
        assert!(
            link.tx_lend(1, Priority::Data).is_none(),
            "none past them while they are out"
        );
        for lent in held {
            link.tx_slot_abort(lent.grant.slot);
        }
        assert_eq!(link.link_mtu(), 64, "the bound is the slot");
        assert_eq!(
            link.link_rx_capacity(),
            64,
            "the advertised batch is held to the receive buffer, lent storage or not"
        );
    }

    /// A link whose storage is longer than UDP's link MTU sends frames of that MTU at most and
    /// still receives, and advertises, the whole datagram: a link of the largest datagram, one
    /// lent slots of a 65,535-byte batch, and one with no slots of its own. A slot shorter than
    /// the MTU stays the bound (the control). Turned red by a `link_mtu` without its
    /// `min(UDP_LINK_MTU)`, which answers 65,535 for the first three.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_with_storage_past_the_udp_mtu_sends_frames_of_that_mtu() {
        let whole = DatagramFlow::initiator(Loop::default(), PEER);
        assert_eq!(whole.link_mtu(), UDP_LINK_MTU);
        assert_eq!(
            whole.link_rx_capacity(),
            UDP_RX_CAPACITY,
            "it receives the largest datagram"
        );
        let accepting = DatagramFlow::acceptor(Loop::default());
        assert_eq!(accepting.link_mtu(), UDP_LINK_MTU);
        let batch = usize::from(u16::MAX);
        let lent = DatagramFlow::initiator_with_buffers(
            Loop::default(),
            PEER,
            batch,
            TxRegion::heap(wz_session_core::link::SESSION_TX_SLOTS, batch),
        );
        assert_eq!(lent.link_mtu(), UDP_LINK_MTU);
        assert_eq!(lent.link_rx_capacity(), batch);
        let short =
            DatagramFlow::initiator_with_buffers(Loop::default(), PEER, 64, TxRegion::heap(2, 32));
        assert_eq!(
            short.link_mtu(),
            32,
            "CONTROL: a shorter slot stays the bound"
        );
    }

    /// The test's socket, whose datagrams a layer of its own seals: a `dtls/` link's records of
    /// at most [`SEALED_MTU`] bytes of frame each.
    #[cfg(feature = "dtls")]
    #[derive(Default)]
    struct Sealing(Loop);

    /// The longest frame one of the sealing socket's datagrams carries.
    #[cfg(feature = "dtls")]
    const SEALED_MTU: usize = 987;

    #[cfg(feature = "dtls")]
    impl DatagramSocket for Sealing {
        type Error = Refused;

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;

        type Net = ();

        const LINK: super::DatagramLink = super::DatagramLink {
            kind: wz_session_core::link::LinkKind::Dtls,
            mtu: SEALED_MTU,
        };

        fn bind(net: &(), at: SocketAddr) -> Result<Self, Refused> {
            Loop::bind(net, at).map(Sealing)
        }

        fn local(&self) -> SocketAddr {
            self.0.local()
        }

        fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Refused> {
            self.0.send_to(to, bytes)
        }

        fn lost_datagram(error: &Refused) -> Option<DatagramLoss> {
            Loop::lost_datagram(error)
        }

        fn wait_readable(&self, timeout_ms: c_int) {
            self.0.wait_readable(timeout_ms);
        }

        fn times_out(&self) -> bool {
            self.0.times_out()
        }

        fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            self.0.recv_waiting(buf)
        }

        fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
            self.0.try_recv(buf)
        }
    }

    /// A link over a socket whose datagrams a layer seals is the kind that socket names, to its
    /// kind, its ends and what it reports, and sends frames of what one sealed datagram carries
    /// at most, a shorter slot staying the bound; a `udp/` link beside it stays `udp/` (the
    /// control). Turned red by `DatagramFlow::kind` or `link_subject` reading `LinkProto::Udp`
    /// whatever the socket, or by `link_mtu` held to `UDP_LINK_MTU` alone.
    #[cfg(feature = "dtls")]
    #[test]
    fn a_link_over_a_sealing_socket_is_its_kind_and_sends_what_a_record_carries() {
        use wz_session_core::link::LinkKind;
        let sealed = DatagramFlow::initiator(Sealing::default(), PEER);
        assert_eq!(sealed.link_kind(), Some(LinkKind::Dtls));
        assert_eq!(
            sealed.link_ends().map(|ends| ends.kind),
            Some(LinkKind::Dtls)
        );
        assert_eq!(
            sealed.link_subject().and_then(|subject| subject.kind),
            Some(LinkKind::Dtls)
        );
        assert_eq!(sealed.link_mtu(), SEALED_MTU);
        let short = DatagramFlow::initiator_with_buffers(
            Sealing::default(),
            PEER,
            64,
            TxRegion::heap(2, 32),
        );
        assert_eq!(short.link_mtu(), 32, "a shorter slot stays the bound");
        let plain = DatagramFlow::initiator(Loop::default(), PEER);
        assert_eq!(plain.link_kind(), Some(LinkKind::Udp), "CONTROL");
        assert_eq!(plain.link_ends().map(|ends| ends.kind), Some(LinkKind::Udp));
        assert_eq!(plain.link_mtu(), UDP_LINK_MTU);
    }

    #[test]
    fn a_socket_whose_reads_time_out_is_read_once_by_the_wait_and_not_again_by_the_receive() {
        let socket = Loop::from(LoopState {
            timeouts: true,
            ..LoopState::default()
        });
        let link = driver(socket);
        queued(link.looped(), b"one");
        link.service();
        assert_eq!(link.looped().waiting_reads.get(), 1);
        assert_eq!(link.looped().waits.get(), 0, "the read is the wait");

        let mut got = Vec::new();
        assert!(link.recv_with(&mut |bytes| got.extend_from_slice(bytes)));
        assert_eq!(got, b"one");
        assert!(
            link.looped().inbound.borrow().is_empty(),
            "one datagram, taken once"
        );

        // A held datagram is not read over by the next pass.
        queued(link.looped(), b"two");
        link.service();
        link.service();
        assert_eq!(link.looped().waiting_reads.get(), 2);
    }

    /// A datagram the session keeps lies where a wait would read the next one: the wait reads
    /// none while it is held, the next receive lends it again, and the one behind it follows.
    /// Turned red by a wait that reads into the buffer over a kept datagram, which then lends the
    /// later datagram's bytes as the kept one.
    #[test]
    fn a_wait_reads_nothing_over_a_datagram_the_session_kept() {
        let socket = Loop::from(LoopState {
            timeouts: true,
            ..LoopState::default()
        });
        let link = driver(socket);
        queued(link.looped(), b"one");
        assert!(link.recv_with(&mut |bytes| {
            assert_eq!(bytes, b"one");
            link.keep();
        }));
        assert!(link.holds_input(), "the kept datagram is input");
        queued(link.looped(), b"two");
        link.service();
        assert_eq!(
            link.looped().waiting_reads.get(),
            0,
            "no wait reads while a datagram is kept"
        );
        let mut got = Vec::new();
        assert!(link.recv_with(&mut |bytes| got.extend_from_slice(bytes)));
        assert_eq!(got, b"one", "lent again as it was kept");
        got.clear();
        assert!(link.recv_with(&mut |bytes| got.extend_from_slice(bytes)));
        assert_eq!(got, b"two");
        assert!(!link.holds_input());
    }

    #[test]
    fn a_socket_with_no_timeout_waits_and_the_receive_reads() {
        let link = driver(Loop::default());
        queued(link.looped(), b"one");
        link.service();
        assert_eq!(link.looped().waits.get(), 1);
        assert_eq!(link.looped().waiting_reads.get(), 0);
        let mut got = Vec::new();
        assert!(link.recv_with(&mut |bytes| got.extend_from_slice(bytes)));
        assert_eq!(got, b"one");
        assert!(!link.recv_with(&mut |_| unreachable!("nothing is queued")));
    }

    fn arming_socket() -> Loop {
        Loop::from(LoopState {
            timeouts: true,
            can_arm: true,
            ..LoopState::default()
        })
    }

    #[test]
    fn a_link_waits_in_the_largest_power_of_two_not_above_what_is_due_and_arms_once_per_step() {
        let link = driver(arming_socket()).with_idle_wait_ms(1000);
        for (due, armed) in [
            (5000u64, 512),
            (1000, 512),
            (700, 512),
            (511, 256),
            (100, 64),
            (3, 2),
        ] {
            link.service_within(due * 1000);
            assert_eq!(link.armed_wait_ms.get(), armed, "due in {due} ms");
        }
        // A deadline at the tick puts the tick back.
        link.service_within(1_000);
        assert_eq!(link.armed_wait_ms.get(), SERVICE_WAIT_MS);
        // Each power of two was asked of the socket once, in the order the deadline came in: 700
        // and 1000 found 512 already armed.
        assert_eq!(*link.looped().arms.borrow(), [512, 256, 64, 2, 1]);
        assert_eq!(
            link.looped().waiting_reads.get(),
            7,
            "every pass waited once, in the read"
        );
    }

    #[test]
    fn a_wait_never_ends_after_the_deadline_it_came_from_and_is_more_than_half_of_it() {
        for due in 2..=1000u64 {
            let link = driver(arming_socket()).with_idle_wait_ms(1000);
            link.service_within(due * 1000);
            let armed = link.armed_wait_ms.get() as u64;
            assert!(
                armed <= due,
                "armed {armed} ms for a deadline {due} ms away"
            );
            assert!(
                armed * 2 > due,
                "armed {armed} ms for a deadline {due} ms away"
            );
        }
    }

    /// The time due comes in microseconds and the socket's timeout is armed in milliseconds: the
    /// part of a millisecond is dropped, so a wait never ends after what is due, and what is due
    /// in less than two milliseconds is waited on for the tick. Turned red by a conversion that
    /// rounds up, which arms 4 ms for a deadline 3,999 us away.
    #[test]
    fn a_wait_due_in_microseconds_is_armed_at_the_milliseconds_below_it() {
        let link = driver(arming_socket()).with_idle_wait_ms(1000);
        link.service_within(3_999);
        assert_eq!(link.armed_wait_ms.get(), 2, "3,999 us is 3 whole ms, so 2");
        link.service_within(8_500);
        assert_eq!(link.armed_wait_ms.get(), 8, "8,500 us is 8 whole ms");
        link.service_within(1_999);
        assert_eq!(
            link.armed_wait_ms.get(),
            SERVICE_WAIT_MS,
            "under 2 ms: the tick"
        );
        link.service_within(999);
        assert_eq!(
            link.armed_wait_ms.get(),
            SERVICE_WAIT_MS,
            "under 1 ms: the tick"
        );
        assert_eq!(*link.looped().arms.borrow(), [2, 8, 1]);
    }

    #[test]
    fn the_image_caps_the_wait_and_without_its_leave_a_link_waits_the_tick() {
        let capped = driver(arming_socket()).with_idle_wait_ms(100);
        capped.service_within(60_000_000);
        assert_eq!(capped.armed_wait_ms.get(), 64, "capped at 100 ms, so 64");

        // The default is the tick: a deadline an hour away does not make this link wait.
        let default = driver(arming_socket());
        default.service_within(3_600_000_000);
        assert!(default.looped().arms.borrow().is_empty(), "no re-arming");
        assert_eq!(default.armed_wait_ms.get(), SERVICE_WAIT_MS);
        assert_eq!(default.looped().waiting_reads.get(), 1, "one tick's read");
    }

    #[test]
    fn a_budget_of_nothing_waits_for_nothing_and_the_receive_reads_what_is_queued() {
        let link = driver(arming_socket()).with_idle_wait_ms(1000);
        queued(link.looped(), b"queued");
        link.service_within(0);
        assert_eq!(link.looped().waiting_reads.get(), 0, "no read to wait on");
        assert_eq!(link.looped().waits.get(), 0, "no poll either");
        assert!(link.looped().arms.borrow().is_empty(), "and nothing armed");

        let mut got = Vec::new();
        assert!(link.recv_with(&mut |bytes| got.extend_from_slice(bytes)));
        assert_eq!(got, b"queued", "what was queued is still read");
        // The control: a budget of one tick or more does wait.
        link.service_within(5_000);
        assert_eq!(link.looped().waiting_reads.get(), 1);
    }

    #[test]
    fn a_service_asked_for_after_a_long_wait_puts_the_tick_back() {
        let link = driver(arming_socket()).with_idle_wait_ms(1000);
        link.service_within(1_000_000);
        assert_eq!(link.armed_wait_ms.get(), 512);
        link.service();
        assert_eq!(link.armed_wait_ms.get(), SERVICE_WAIT_MS);
        assert_eq!(*link.looped().arms.borrow(), [512, 1]);
    }

    #[test]
    fn a_socket_that_cannot_be_armed_is_waited_on_for_the_tick() {
        let socket = Loop::from(LoopState {
            timeouts: true,
            can_arm: false,
            ..LoopState::default()
        });
        let link = driver(socket).with_idle_wait_ms(1000);
        link.service_within(1_000_000);
        assert_eq!(
            link.armed_wait_ms.get(),
            SERVICE_WAIT_MS,
            "nothing was armed"
        );
        assert_eq!(
            link.looped().waiting_reads.get(),
            1,
            "the tick's read, once"
        );
    }

    #[test]
    fn a_socket_with_no_read_timeout_is_polled_for_the_tick_whatever_is_due() {
        let link = driver(Loop::default()).with_idle_wait_ms(1000);
        link.service_within(1_000_000);
        assert_eq!(link.looped().waits.get(), 1);
        assert!(link.looped().arms.borrow().is_empty());
    }

    #[test]
    fn a_link_asks_the_loop_for_the_deadline_only_when_its_image_let_it_wait_longer() {
        assert!(
            !driver(arming_socket()).uses_wake_budget(),
            "the default is the tick"
        );
        assert!(!driver(arming_socket())
            .with_idle_wait_ms(1)
            .uses_wake_budget());
        assert!(driver(arming_socket())
            .with_idle_wait_ms(1000)
            .uses_wake_budget());
    }

    /// A datagram link keeps the NICs its stack names for the address it answers its peer from
    /// (`DatagramSocket::local_toward`), or for the socket's own address while it has no peer; a
    /// stack that names none leaves a definite empty set. CONTROL: a socket whose stack cannot say
    /// leaves the set unread (`None`), and a link held to bounds that do not hold its set tells
    /// none. Turned red by a link that reports its kind's static subject
    /// (`DatagramFlow::link_subject` lending `LinkProto::subject`), that asks of the socket's own
    /// address for a link with a peer, or by `DatagramFlow::hold_interfaces_to` leaving the set.
    #[cfg(all(
        feature = "link-interfaces",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_datagram_link_keeps_the_nics_its_stack_names_for_the_end_it_answers_from() {
        use wz_session_core::link::{InterfaceNames, LinkKind};

        /// Where the test's stack answers the peer from: apart from the socket's own address.
        const TOWARD: SocketAddr = v4(10, 0, 0, 3, 4000);

        /// The test's queues, on a stack that names `eth1` the NIC of [`TOWARD`] and no NIC of
        /// any other address, keeping the address it was asked of. Boxed, so it fits the place of
        /// the test's sockets.
        struct OnNic(Box<(Loop, Cell<Option<IpAddr>>)>);

        impl DatagramSocket for OnNic {
            type Error = Refused;
            type Waits = crate::session_drive::NoWaits;
            const CAN_SET_RECEIVE_TIMEOUT: bool = true;
            type Net = ();

            fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Refused> {
                Ok(OnNic(Box::new((Loop::default(), Cell::new(None)))))
            }
            fn local(&self) -> SocketAddr {
                self.0 .0.local()
            }
            fn local_toward(&self, _peer: SocketAddr) -> SocketAddr {
                TOWARD
            }
            fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
                self.0 .1.set(Some(address));
                if address == TOWARD.ip() {
                    each("eth1");
                }
                true
            }
            fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Refused> {
                self.0 .0.send_to(to, bytes)
            }
            fn wait_readable(&self, timeout_ms: c_int) {
                self.0 .0.wait_readable(timeout_ms);
            }
            fn times_out(&self) -> bool {
                self.0 .0.times_out()
            }
            fn set_receive_timeout(&self, ms: c_int) -> bool {
                self.0 .0.set_receive_timeout(ms)
            }
            fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
                self.0 .0.recv_waiting(buf)
            }
            fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
                self.0 .0.try_recv(buf)
            }
        }

        let made = |socket, peer| -> DatagramFlow {
            DatagramFlow::with_peer(
                socket,
                peer,
                RxRegion::own(vec![0u8; 64]),
                TxRegion::heap(2, 32),
            )
        };

        let dialled = made(
            OnNic(Box::new((Loop::default(), Cell::new(None)))),
            Some(PEER),
        );
        let subject = dialled
            .link_subject()
            .expect("a datagram link reports itself");
        assert_eq!(subject.kind, Some(LinkKind::Udp));
        assert_eq!(dialled.link_kind(), subject.kind, "the kind asked alone");
        assert!(
            subject
                .interfaces
                .as_ref()
                .is_some_and(|names| names.iter().eq(["eth1"])),
            "the NIC of the address the link answers its peer from: {subject:?}"
        );
        assert_eq!(dialled.held::<OnNic>().0 .1.get(), Some(TOWARD.ip()));

        let accepting = made(OnNic(Box::new((Loop::default(), Cell::new(None)))), None);
        assert_eq!(
            accepting
                .link_subject()
                .and_then(|subject| subject.interfaces.clone()),
            Some(InterfaceNames::NONE),
            "no peer yet: the socket's own address, on no NIC the stack names"
        );
        assert_eq!(accepting.held::<OnNic>().0 .1.get(), Some(LOCAL.ip()));

        let mut held = made(
            OnNic(Box::new((Loop::default(), Cell::new(None)))),
            Some(PEER),
        );
        held.hold_interfaces_to(wz_session_core::link::InterfaceBounds {
            count: 0,
            ..wz_session_core::link::InterfaceBounds::BUILD
        });
        assert_eq!(
            held.link_subject()
                .and_then(|subject| subject.interfaces.clone()),
            None,
            "a NIC past the bounds the link's stack was lent is not told"
        );

        let control = DatagramFlow::with_peer(
            Loop::default(),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        );
        let subject = control
            .link_subject()
            .expect("a datagram link reports itself");
        assert_eq!(subject.kind, Some(LinkKind::Udp));
        assert_eq!(
            subject.interfaces, None,
            "CONTROL: a stack that cannot say leaves the set unread"
        );
    }

    /// A link its stack set to be waited on by its owner, over a socket that names its wait,
    /// waits in no loop of its own: its service and its service within a deadline leave the
    /// socket unasked, and it names its owner the socket's wait. The CONTROL is the same link left
    /// to its own loop, whose service waits the tick on its socket and which names its owner no
    /// wait. Turned red by a link that reads what it was set as a loop's (`owner_waits_input`
    /// answering `false` after `wait_by_owner`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_its_owner_waits_for_has_no_wait_of_its_own() {
        /// The test's queues, as a socket that names its wait for its link's owner.
        struct Named(Loop);

        impl DatagramSocket for Named {
            type Error = Refused;
            type Waits = crate::session_drive::NoWaits;
            const CAN_SET_RECEIVE_TIMEOUT: bool = true;
            type Net = ();

            fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Refused> {
                Ok(Named(Loop::default()))
            }
            fn local(&self) -> SocketAddr {
                self.0.local()
            }
            fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Refused> {
                self.0.send_to(to, bytes)
            }
            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }
            fn times_out(&self) -> bool {
                self.0.times_out()
            }
            fn set_receive_timeout(&self, ms: c_int) -> bool {
                self.0.set_receive_timeout(ms)
            }
            fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
                self.0.recv_waiting(buf)
            }
            fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Refused> {
                self.0.try_recv(buf)
            }
            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(5))
            }
        }

        let waiting = Loop::from(LoopState {
            timeouts: true,
            can_arm: true,
            ..LoopState::default()
        });
        let waited = DatagramFlow::with_peer(
            Named(waiting),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .with_idle_wait_ms(1000)
        .waited_by_owner();
        waited.service();
        waited.service_within(1_000_000);
        assert_eq!(
            waited.held::<Named>().0.waits.get(),
            0,
            "no wait on the socket"
        );
        assert_eq!(
            waited.held::<Named>().0.waiting_reads.get(),
            0,
            "no read that waits"
        );
        assert!(
            waited.held::<Named>().0.arms.borrow().is_empty(),
            "no timeout armed"
        );
        assert!(
            matches!(waited.input_wait(), Some(WaitOn::Socket(5))),
            "the owner waits on the socket"
        );

        let looped = DatagramFlow::with_peer(
            Named(Loop::default()),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        );
        looped.service();
        assert_eq!(
            looped.held::<Named>().0.waits.get(),
            1,
            "CONTROL: a link of a stack whose links wait in their loop waits the tick"
        );
        assert!(
            looped.input_wait().is_none(),
            "CONTROL: and names its owner no wait"
        );
    }

    /// A link written where it lies is the link a value of it is, at the place it was handed: its
    /// peer, the datagram it receives whole, its tick and its loop's wait are those of a link made
    /// by value. Turned red by a field `with_peer_in` writes otherwise than `with_peer` did, or a
    /// driver answered from elsewhere than its place.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_written_where_it_lies_is_the_link_a_value_is() {
        let mut place = core::mem::MaybeUninit::<DatagramFlow>::uninit();
        let at = place.as_ptr();
        let link = DatagramFlow::with_peer_in(
            &mut place,
            Loop::default(),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        );
        assert!(core::ptr::eq(link, at), "the link lies where it was handed");
        assert_eq!(link.peer(), Some(PEER));
        assert_eq!(link.link_rx_capacity(), 64);
        assert!(
            !link.uses_wake_budget(),
            "the tick, as a link made by value"
        );
        assert!(link.input_wait().is_none(), "its loop waits, not its owner");
        link.service();
        assert_eq!(link.looped().waits.get(), 1, "the loop's wait of the tick");
        // SAFETY: `with_peer_in` wrote the driver whole in `place`, dropped once, here.
        unsafe { place.assume_init_drop() };
    }

    /// A socket of a type with values is handed whole to what keeps it, the maker of every link
    /// over a socket. Turned red by a provided `kept_by` that does not hand `keep` the socket.
    #[test]
    fn a_socket_is_handed_whole_to_what_keeps_it() {
        let socket = Loop::from(LoopState {
            local: Some(PEER),
            ..LoopState::default()
        });
        assert_eq!(socket.kept_by(|kept| kept.local()), PEER);
    }

    #[test]
    fn a_wait_asked_for_from_inside_a_receive_falls_back_to_the_socket_wait() {
        let socket = Loop::from(LoopState {
            timeouts: true,
            ..LoopState::default()
        });
        let link = driver(socket);
        queued(link.looped(), b"one");
        assert!(link.recv_with(&mut |_| link.service()));
        assert_eq!(link.looped().waits.get(), 1);
        assert_eq!(link.looped().waiting_reads.get(), 0);
    }

    /// The slot profile's stack over datagram sockets alone: the one stack of every slot
    /// profile's links, named with no stream dial, whose links are the one body in the slot.
    #[cfg(feature = "session-slot")]
    mod stack {
        use super::*;
        use crate::ip_stack::IpStack;
        use crate::link_body::LinkBody;
        use crate::session_drive::Bind;
        use crate::stream_link::NoDial;
        use wz_session_core::byte_cells::ByteCells;
        use wz_session_core::link::BoxedLinkDriver;
        use wz_session_core::transport_refusal::LinkOpenError;

        static RX: ByteCells<64, 1> = ByteCells::new();
        static TX: ByteCells<32, 1> = ByteCells::new();

        const TO_PEER: SocketAddr = PEER;

        const NODE: IpAddr = LOCAL.ip();

        type Stack = IpStack<Loop, NoDial>;

        /// The datagram flow of a link the stack opened as one.
        fn datagram<P, X, K: crate::link_body::Flows>(
            link: &LinkBody<P, core::cell::Cell<bool>, X, K>,
        ) -> &super::super::DatagramFlow<P> {
            match link {
                LinkBody::Datagram(flow) => flow,
                _ => panic!("a `udp/` dial opens the datagram flow"),
            }
        }

        /// Turned red by a datagram dial that claims no buffer from the tables, or one that
        /// keeps its buffers past the link.
        #[test]
        fn a_dial_claims_both_buffers_and_a_table_with_none_free_refuses() {
            let mut stack = Stack::new(NODE, &RX, &TX, NoDial);
            let link = stack.bind(Locator::udp(TO_PEER)).expect("the first dial");
            assert_eq!(datagram(&link).peer(), Some(PEER));
            assert_eq!(link.link_mtu(), 32);
            assert_eq!(link.link_rx_capacity(), 64);
            assert!(matches!(
                stack.bind(Locator::udp(TO_PEER)),
                Err(LinkOpenError::Exhausted)
            ));
            drop(link);
            assert!(
                stack.bind(Locator::udp(TO_PEER)).is_ok(),
                "the buffers go back with the link"
            );
        }

        static TCP_RX: ByteCells<64, 1> = ByteCells::new();
        static TCP_TX: ByteCells<32, 1> = ByteCells::new();

        /// Turned red by a `tcp/` or `tls/` dial on a stack with no stream dial that claims a
        /// buffer before it is refused, or is not refused as unsupported.
        #[test]
        fn a_stack_of_datagram_sockets_refuses_a_stream_and_claims_nothing() {
            let mut stack = Stack::new(NODE, &TCP_RX, &TCP_TX, NoDial);
            assert!(matches!(
                stack.bind(Locator::tcp(TO_PEER)),
                Err(LinkOpenError::Unsupported)
            ));
            assert!(matches!(
                stack.bind(Locator::tls(TO_PEER)),
                Err(LinkOpenError::Unsupported)
            ));
            assert!(
                stack.bind(Locator::udp(TO_PEER)).is_ok(),
                "both buffers still free"
            );
        }

        static LEND_RX: ByteCells<64, 1> = ByteCells::new();
        static LEND_TX: ByteCells<32, 1> = ByteCells::new();

        #[test]
        fn the_fixed_driver_lends_its_one_slot_and_takes_it_back_at_the_send() {
            let mut stack = Stack::new(NODE, &LEND_RX, &LEND_TX, NoDial);
            let link = stack.bind(Locator::udp(TO_PEER)).expect("a dial");
            let lent = link.tx_lend(32, Priority::Data).expect("the one frame");
            assert!(
                link.tx_lend(1, Priority::Data).is_none(),
                "a byte buffer is one frame, and it is out"
            );
            assert_eq!(lent.len, 32);
            // SAFETY: the slot was lent to this test alone and is 32 bytes long.
            unsafe { core::slice::from_raw_parts_mut(lent.base, 3) }.copy_from_slice(b"abc");
            assert_eq!(
                link.tx_slot_send(lent.grant.slot, 0, 3, Reliability::Reliable, Priority::Data),
                LinkSendOutcome::Sent
            );
            assert_eq!(datagram(&link).looped().sent.borrow()[0].1, b"abc");

            let again = link
                .tx_lend(32, Priority::Data)
                .expect("the frame's room is back once it is sent")
                .grant;
            assert_eq!(
                link.tx_slot_send(again.slot, 30, 5, Reliability::Reliable, Priority::Data),
                LinkSendOutcome::Dropped(LinkDropCause::Oversize),
                "a frame past the slot is refused, not truncated"
            );
            assert_eq!(
                datagram(&link).looped().sent.borrow().len(),
                1,
                "and nothing was sent"
            );
            assert!(link.tx_lend(10, Priority::Data).is_some());
        }
    }
}
