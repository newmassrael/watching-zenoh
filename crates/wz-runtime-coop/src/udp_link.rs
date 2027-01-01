// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over UDP datagrams, written once for every stack that has BSD-style
//! sockets under a cooperative loop.
//!
//! A platform supplies a [`DatagramSocket`]: bind, send, and the three ways of taking a datagram
//! (wait for one, take one that is queued, wait and take in one call). Everything above the socket
//! is the same on every platform: the link over the socket is the one flow every link is
//! ([`StreamFlow`](crate::stream_link::StreamFlow), framed as a datagram socket's,
//! [`DatagramPeer`](crate::stream_link::DatagramPeer)), of the one link body every stack opens
//! (`crate::link_body::LinkBody`), which answers the session's outbound [`BoxedLinkDriver`] and
//! the drive loop's [`SessionDatagramLink`] through it. The socket, the port a listener shares
//! among its peers, and the helpers of both are here.
//!
//! Zephyr's sockets (`wz-runtime-zephyr`) and the host's (`wz-runtime-posix`) are the two sockets
//! that exist. They were one copy of this code each until the host needed it: a stack brings a
//! socket, not a link, because a second copy of a 400-line piece that decides is the shape the
//! session host rejects: it is written once, over the stack's driver and pump link.
//!
//! The flow holds its socket erased (`crate::erased_socket::ErasedSocket`), so it is one type
//! whatever the platform,
//! and its receive buffer and the buffer outbound frames are encoded into are an `RxRegion` and a
//! `TxRegion`, of the heap on the heap profile and of the image's byte tables on the slot one, where
//! a datagram costs no allocation either way.

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use core::cell::Cell;
use core::ffi::c_int;
use core::fmt::Debug;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

// A port and its peers' shares are the heap profile's alone, whose cells name them by counted
// handles.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use crate::link_cells::{CellRc, CountKind, OneTask};
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use core::sync::atomic::Ordering;

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use crate::atomic::AtomicU32;

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::bounded::{BoundedVec, Lent};
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::byte_cells::ByteBuf;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::byte_cells::CellFlag;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::byte_cells::LentByteCells;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::diag::Doublings;
use wz_session_core::link::LostCause;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::link::{LinkCause, LinkCauseKind};
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::link_step::Message;
use wz_session_core::policy::UdpInterfaceBind;
use wz_session_core::policy_binding::PolicyValue;
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use wz_session_core::runtime_cell::FlagCell;

use crate::datagram_loss::DatagramLoss;
use crate::erased_socket::{Absent, Carry};
use crate::read_right::ReadRight;
#[cfg(any(test, all(feature = "udp-listen", not(feature = "session-slot"))))]
use crate::session_drive::Locator;
use crate::session_drive::{
    IpLocator, LinkProto, PostedRead, LONGEST_IPV4_LOCATOR_LEN, LONGEST_IP_LOCATOR_LEN,
};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::{LinkWaits, NoWaits, WaitOn};
use crate::socket_place::SocketPlace;
// The traits the docs name: a flow answers them through the link body it is a variant of.
#[cfg(doc)]
use crate::session_drive::SessionDatagramLink;
#[cfg(doc)]
use wz_session_core::link::{BoxedLinkDriver, LinkDropCause};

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

/// How much a datagram socket's receive buffer holds, as its platform charges it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceiveRoom {
    /// The bytes the buffer is charged for at most.
    pub bytes: u32,
    /// What a datagram is charged at least beside its own bytes, 1 or more: an empty one counts.
    pub beside: u32,
}

impl ReceiveRoom {
    /// The buffer of a platform that does not say how much it holds: 224 KiB, past a Linux host's
    /// default (`net.core.rmem_default`, 212,992 bytes), with nothing charged beside the bytes.
    pub const UNTOLD: Self = Self {
        bytes: 224 * 1_024,
        beside: 1,
    };

    /// What a datagram of `len` bytes is charged at least.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn charge(self, len: usize) -> u32 {
        u32::try_from(len)
            .unwrap_or(u32::MAX)
            .saturating_add(self.beside)
    }

    /// What the buffer is charged for at most ahead of a datagram it took: its bound, and the
    /// largest datagram, which a host may take past its bound.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn most(self) -> u32 {
        const LARGEST: u32 = 1 << 16;
        self.bytes.saturating_add(LARGEST)
    }
}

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
    /// The address of the node it reached, from a socket asked to tell it
    /// ([`DatagramSocket::tell_destinations`]).
    pub to: Destination,
}

/// The address of the node a datagram reached, where its socket told one: what the link a port on
/// every address of a node opens for its sender names its own end by, and answers it from. Kept in the builds that have such a
/// port ([`Self::KEPT`]), and of no size in any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Destination {
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    address: Option<IpAddr>,
}

impl Destination {
    /// Whether this build keeps one, so a socket that is asked reads it.
    pub const KEPT: bool = cfg!(all(feature = "udp-listen", not(feature = "session-slot")));

    /// The destination of a datagram whose socket told none.
    pub const UNTOLD: Self = Self::told(None);

    /// The destination the socket told, if it did: the address the datagram was sent to, or, for one
    /// sent to many nodes at once, the node's own its stack names.
    pub const fn told(address: Option<IpAddr>) -> Self {
        #[cfg(not(all(feature = "udp-listen", not(feature = "session-slot"))))]
        let _ = address;
        Self {
            #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
            address,
        }
    }

    /// The address, `None` where none was told or this build keeps none.
    pub const fn address(self) -> Option<IpAddr> {
        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        return self.address;
        #[cfg(not(all(feature = "udp-listen", not(feature = "session-slot"))))]
        None
    }
}

impl Received {
    /// A datagram of `len` bytes from `from`, all of it in the buffer.
    pub const fn whole(len: usize, from: SocketAddr) -> Self {
        Self {
            len,
            from,
            cut: false,
            to: Destination::UNTOLD,
        }
    }

    /// A datagram from `from` longer than the buffer, of which the buffer's `len` bytes were
    /// written.
    pub const fn cut_to(len: usize, from: SocketAddr) -> Self {
        Self {
            len,
            from,
            cut: true,
            to: Destination::UNTOLD,
        }
    }

    /// This datagram, told as sent to `to`.
    pub const fn sent_to(self, to: Destination) -> Self {
        Self { to, ..self }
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

wz_session_core::thin_fn_mut! {
    /// What a socket lends a queued datagram and its source to ([`DatagramSocket::lend_recv`]):
    /// whether its reader is done with it.
    pub struct OnDatagram: FnMut(datagram: &[u8], from: SocketAddr) -> bool;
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

    /// [`Self::bind`] out of the NIC named `iface`: a socket of `at`'s family bound to that NIC's
    /// address of the family, at `at`'s port, as zenoh-pico's POSIX open binds a unicast UDP
    /// socket whose endpoint names an interface
    /// (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
    /// `static z_result_t _z_udp_posix_configure_interface(`). What a dial binds where its
    /// endpoint names one ([`dial_socket`]). `None` for a stack that binds no socket to a NIC,
    /// the provided answer: a dial that names one there is refused as a link the stack does not
    /// carry, where binding it anywhere would drop what the endpoint asked for.
    fn bind_on_interface(
        net: &Self::Net,
        at: SocketAddr,
        iface: &str,
    ) -> Option<Result<Self, Self::Error>> {
        let _ = (net, at, iface);
        None
    }

    /// Whether a dial over these sockets passes over the NIC its endpoint names and binds as one
    /// that names none ([`dial_socket`]), as zenoh-pico's open of a unicast UDP link on the
    /// platform's stack reads no interface (`vendor/zenoh-pico/src/link/transport/udp/udp_windows.c`
    /// @ `_ZP_UNUSED(iface);`). A constant, so a stack that passes it over links no reading of
    /// [`Self::bind_on_interface`]. The provided answer is no.
    const PASSES_OVER_INTERFACE: bool = false;

    /// Bind this socket, bound already, to the device `iface` names, so it sends and receives by
    /// that device alone: what zenoh's UDP link does to the socket of a dial and of a listener
    /// whose endpoint names an interface (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @
    /// `zenoh_util::net::set_bind_to_device_udp_socket(&socket, iface)?;`), under the
    /// `udp-interface-bind` policy's `device` ([`dial_socket`], [`listen_socket`]). The
    /// provided answer passes the name over, as zenoh does on a system that binds no socket to a
    /// device (`commons/zenoh-util/src/net/mod.rs` @
    /// `pub fn set_bind_to_device_udp_socket(socket: &UdpSocket, iface: &str) -> ZResult<()> {`).
    fn bind_to_device(&self, iface: &str) -> Result<(), Self::Error> {
        let _ = iface;
        Ok(())
    }

    /// Mark what this socket sends from now on with the traffic class `class`, as written: what
    /// zenoh's links do to the socket of a dial and of a listener whose endpoint states a `dscp`
    /// (`io/zenoh-link-commons/src/dscp.rs` @ `pub fn set_dscp<'a>(`). `Some(Ok(false))` where the
    /// platform's sockets of its family have no option for it, and nothing is set. `None`, the
    /// provided answer, for a stack that marks no socket: a link that states a mark there is
    /// refused, where its packets would leave without the one asked for.
    #[cfg(feature = "link-socket-place")]
    fn mark_packets(&self, class: u32) -> Option<Result<bool, Self::Error>> {
        let _ = class;
        None
    }

    /// Size this socket's two kernel buffers as `buffers` states, before it connects: what its
    /// endpoint's `so_sndbuf` and `so_rcvbuf` ask for, a size past the system's own maximum held to
    /// it as a stream's is. `None`, the provided answer, for a stack that sizes no socket: a link
    /// that states a size there is refused, where its datagrams would be lost past the buffer it
    /// asked to have widened.
    #[cfg(feature = "stream-socket-buffers")]
    fn size_buffers(
        &self,
        buffers: wz_session_core::locator_grammar::StreamBuffers,
    ) -> Option<Result<(), Self::Error>> {
        let _ = buffers;
        None
    }

    /// Whether a dial connects its socket to the peer it dials ([`Self::connect`]), as zenoh's
    /// UDP link does (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @
    /// `socket.connect(dst_addr).await.map_err(|e| {`): the stack then hands the link only its
    /// peer's datagrams, and a link over such a socket judges no source of its own. A socket of a
    /// type that connects reaches a link only through the dial ([`dial_socket`]); a listener's
    /// links share a socket that does not. A constant, so a link over a socket that connects
    /// compiles no judgement of a source. The provided answer is no.
    const CONNECTS: bool = false;

    /// Connect this socket, bound by a dial, to `peer`, so it sends to `peer` and takes
    /// datagrams from `peer` alone ([`Self::CONNECTS`]). Asked only of a socket whose type
    /// connects; the provided form connects nothing.
    fn connect(&self, peer: SocketAddr) -> Result<(), Self::Error> {
        let _ = peer;
        Ok(())
    }

    /// Learn, of a socket a dial to `peer` bound, the address its datagrams leave from, which
    /// [`Self::local_toward`] names from then on: asked once, as the dial binds a socket of a type
    /// that does not connect ([`Self::CONNECTS`]; the stack names a connected one's), and nothing
    /// is sent. The provided form learns none.
    fn learn_source(&mut self, peer: SocketAddr) {
        let _ = peer;
    }

    /// Send one datagram to `to` as [`Self::send_to`] does, from the node's address `own` where the
    /// stack takes one of a socket on every address: what a port's links answer their peers by, each
    /// from the address its peer reached, as a peer takes no datagram from another. The provided form
    /// has the stack pick the source by its routes, as a stack that takes none does; and a socket
    /// that keeps each peer's address itself (a sealed port's) needs no telling.
    fn send_from(&self, own: IpAddr, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        let _ = own;
        self.send_to(to, bytes)
    }

    /// Have the stack tell, with each datagram this socket reads from now on, the address it was
    /// sent to ([`Received::to`]): asked of a port bound on every address of its node, whose links'
    /// own ends only their datagrams name. A socket over another asks its own. The provided form
    /// asks nothing, and a stack that refuses tells none: a link's end is then the one
    /// [`Self::local_toward`] names as the link is taken.
    fn tell_destinations(&self) {}

    /// The address and port this socket is bound to.
    fn local(&self) -> SocketAddr;

    /// The address and port this socket's end is named by toward `peer`: [`Self::local`], unless
    /// the socket is bound on every address of a node of several, where a stack that routes can
    /// name the address it reaches `peer` from. A socket over another names its own's answer. Asked for the
    /// own end of every link that knows its peer, a dial's or a peer's of a listener's socket.
    fn local_toward(&self, peer: SocketAddr) -> SocketAddr;

    /// Name to `each` the NICs that hold `address`, the end a link over this socket is named
    /// by, as the stack the socket lives in knows them, and answer whether the stack could say:
    /// asked once, when the link is made, for the subject the link reports (`link-interfaces`).
    /// A stack that answers `true` and names none says no NIC holds the address; `false` is
    /// undetermined, which a rule narrowed by `interfaces` reads as matching. A socket over
    /// another names its own's answer.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool;

    /// Send one datagram to `to`, an address of the socket's family. A short or refused send is
    /// an error: UDP either takes the whole datagram or none of it.
    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Block until a datagram is queued or `timeout_ms` has passed, and return at once when one
    /// already is. A failed wait is the same as a quiet socket here: the receive that follows
    /// reads and reports the error.
    fn wait_readable(&self, timeout_ms: c_int);

    /// [`Self::wait_readable`] of the socket's reader, by its right: a receive it posted
    /// ([`Self::recv_posted_by`]) is settled first, since what that receive takes never ends the
    /// wait. The provided form is the wait of a socket that posts none.
    fn wait_readable_by(&self, right: ReadRight<'_>, timeout_ms: c_int) {
        let _ = right;
        self.wait_readable(timeout_ms);
    }

    /// Whether [`Self::recv_waiting_by`] can wait: a blocking read of this socket gives up after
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

    /// Whether a link over the socket asks [`Self::wait_to_send`] for the room of each message it
    /// sends, with the wait its sender may spend: a socket over a transport that refuses a
    /// datagram at once then knows, as it sends, whether its sender waits. A constant, so the link of
    /// a socket it asks after a send found no room, the provided answer, asks nothing before one.
    const ROOM_IS_ASKED: bool = false;

    /// Wait up to `timeout_us` microseconds for the socket to take another datagram, and answer
    /// whether it will, or would fail the send that follows, and how many microseconds the wait
    /// took, measured on the socket's platform, as a stream's wait for its room does
    /// (`StreamSocket::wait_writable`). Asked by a link after a send that found none, by a
    /// link that keeps a datagram the socket refused, before its sender's next
    /// (`fragment-pacing`), where [`Self::ROOM_IS_ASKED`], and, with no wait, before a link
    /// promises a sender room (`room-promises`). The provided answer is room at once.
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (true, 0)
    }

    /// What a thread with nothing of the session held waits on for the room
    /// [`Self::wait_to_send`] waits for; `None`, the provided answer, when the platform gives
    /// none.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn send_wait(&self) -> Option<WaitOn> {
        None
    }

    /// Whether what the calling thread sends waits for a step of the program's
    /// (`StreamSocket::left_to_step`): `None`, the provided answer, for a socket any thread sends on.
    #[cfg(feature = "app-link")]
    fn left_to_step(&self, stepped: bool) -> Option<bool> {
        let _ = stepped;
        None
    }

    /// Whether `error`, from a receive, says the link over the socket ended, and why: what
    /// [`SessionDatagramLink::lost`] tells the session. A socket of the platform's has no
    /// connection to lose, so it answers no and its peer's silence is the lease's to judge; a
    /// socket over a transport that ends its links (the program's) says so, as the stream twin
    /// does (`StreamSocket::lost_cause_of`). No answer is provided, as for [`Self::lost_datagram`].
    fn lost_cause_of(error: &Self::Error) -> Option<LostCause>;

    /// Whether `error`, from a send, lost that datagram alone, and why: the socket had no room
    /// for it now and takes the next once it has ([`LinkDropCause::NoRoom`]), or it was longer
    /// than the socket sends in one ([`LinkDropCause::Oversize`]). `None` is a send after which
    /// the socket sends no more, which ends the link's writer ([`LinkDropCause::WriterGone`]), and
    /// what a socket that cannot tell the two apart answers. No answer is provided: a socket over
    /// another that left it out would end its link at every datagram the one below refused.
    fn lost_datagram(error: &Self::Error) -> Option<DatagramLoss>;

    /// Wait up to the socket's receive timeout for a datagram and take it into `buf` in the same
    /// call: `Ok(None)` when the timeout ran out, else what it took ([`Received`], cut where it was
    /// longer than `buf`). Only for a socket whose [`Self::times_out`] is true: without the timeout
    /// the read would block for ever.
    fn recv_waiting_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error>;

    /// [`Self::recv_waiting_by`] of a socket its caller holds alone.
    fn recv_waiting(&mut self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        // SAFETY: the socket is borrowed alone for the receive, so no other right reads it.
        let right = unsafe { ReadRight::of_one_socket() };
        self.recv_waiting_by(right, buf)
    }

    /// Take one queued datagram into `buf` without blocking, by the socket's one right to be read:
    /// `Ok(None)` when nothing is queued, else what it took ([`Received`], cut where it was longer
    /// than `buf`).
    fn try_recv_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error>;

    /// [`Self::try_recv_by`] of a socket its caller holds alone, which nothing reads beside it.
    fn try_recv(&mut self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        // SAFETY: as in `Self::recv_waiting`.
        let right = unsafe { ReadRight::of_one_socket() };
        self.try_recv_by(right, buf)
    }

    /// Whether a receive of this socket by its link is posted into the buffer it is given and
    /// completes there after the call returns, as a socket on a completion port does
    /// (docs/size/win-budget/win-io-structure.md section 4.1): the link then receives through
    /// [`Self::recv_posted_by`], keeps its buffer where it is while a receive is posted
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
    unsafe fn recv_posted_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        self.try_recv_by(right, buf)
    }

    /// [`Self::recv_posted_by`] by the socket's one holder, whose exclusive borrow is the right.
    ///
    /// # Safety
    ///
    /// As for [`Self::recv_posted_by`].
    unsafe fn recv_posted(&mut self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        // SAFETY: as in [`Self::recv_waiting`]; the caller keeps the contract for `buf`.
        unsafe { self.recv_posted_by(ReadRight::of_one_socket(), buf) }
    }

    /// Where the receive the socket last posted ([`Self::recv_posted_by`]) stands. The provided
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
    /// answer, or one whose datagrams are not UDP's alone (a `dtls/` link's records, the Ethernet
    /// frames of a `reth/` group), which names its kind and the longest frame one of its datagrams
    /// carries.
    #[cfg(any(feature = "dtls", feature = "raweth"))]
    const LINK: DatagramLink = DatagramLink::UDP;

    /// Lend the oldest datagram queued to `f` where the socket holds it (a stack's own buffer,
    /// a frame the network interface wrote), with its source: `f` answers whether its reader is
    /// done with it, which takes it off the queue, or not, which leaves it at the head for the
    /// next lend, unchanged (a datagram its session kept). `Ok(false)` when nothing is queued.
    /// Asked only of a socket that lends ([`Self::LENT_CAPACITY`]); the provided form lends
    /// nothing. `f` may send through the socket while it reads.
    fn lend_recv(&self, f: OnDatagram<'_>) -> Result<bool, Self::Error> {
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
    #[cfg(feature = "dtls")]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Whether the socket ever names such a time: one that answers [`Self::step_due_ms`] with one
    /// says so here, or no wait on a link over it asks. The provided answer is a socket with no
    /// timer.
    #[cfg(feature = "dtls")]
    fn keeps_timer(&self) -> bool {
        false
    }

    /// Whether a read began a timer [`Self::step_due_ms`] names since this was last asked: a wait
    /// made before it knows none of it, so the port over the socket is asked again where a link's
    /// read began one (`UdpPort::pump`). The provided answer is a socket with no timer.
    #[cfg(feature = "dtls")]
    fn began_timer(&self) -> bool {
        false
    }

    /// Whether the socket carries the session's datagrams yet: a socket whose own layer makes the
    /// link first (a DTLS dial, whose handshake comes before the session's first message) steps
    /// that making here without waiting, `Ok(false)` while it is under way and the failure once
    /// it failed, so its session opens once it answers `Ok(true)`. A socket bound already is
    /// made from the start, the provided answer.
    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, Self::Error> {
        Ok(true)
    }

    /// Why the link is not made whose making failed with `error` ([`Self::sealed`]), or why one that
    /// stood ends whose send failed so ([`Self::lost_datagram`] naming no loss): a failure of the
    /// socket's own layer among them, which a receive ends no link for ([`Self::lost_cause_of`]).
    /// The provided answer is what a link that stands is lost for, and for an error that ends none
    /// a failure with no number.
    #[cfg(feature = "dtls")]
    fn unsealed_cause_of(error: &Self::Error) -> LostCause {
        Self::lost_cause_of(error).unwrap_or(LostCause::OsError(0))
    }

    /// The link over `peer` that this socket's port handed up is gone: a socket that keeps a
    /// session of each peer (a DTLS port) tells the peer the session's end and frees its place,
    /// so a peer whose link closed holds none. The provided answer keeps nothing to free.
    #[cfg(feature = "dtls")]
    fn forget_peer(&self, peer: SocketAddr) {
        let _ = peer;
    }

    /// Whether a datagram for this socket's link waits to be read, told without a wait and
    /// without a call of the system's: one taken off the stack already by another reader of a
    /// socket the link shares (a listener's, `PortPeer`), for which no wait on the stack would
    /// end, or one the program queued on a link of its own transport, which only the engine can
    /// tell the program of. The link's owner then steps it at once. The provided answer is no,
    /// for a system's socket that is its link's alone, which the wait asks.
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

    /// What the socket's receive buffer holds now, which a port reads once as it is made: by it a
    /// peer's silence is judged on a socket that is never read to its end. The provided form is that
    /// of a platform that does not say ([`ReceiveRoom::UNTOLD`]).
    fn receive_room(&self) -> ReceiveRoom {
        ReceiveRoom::UNTOLD
    }

    /// Whether a datagram of the link's peer may wait where the link's last read did not look, so
    /// the link does not know its peer silent: `starved` where the link had no buffer to read into.
    /// The provided form answers that, for a socket that is its link's alone; a socket the link
    /// shares with its port (a listener's, `PortPeer`) is read by the port, into buffers of its own.
    #[cfg(feature = "udp-listen")]
    fn may_hold_unread(&self, starved: bool) -> bool {
        starved
    }

    /// Whether the link's peer has another link at its address on the socket the link shares with its
    /// port (a listener's, `PortPeer`), which this one put an end to and which is not gone yet: this
    /// one is not up before. The provided answer is no, for a socket that is its link's alone.
    #[cfg(feature = "udp-listen")]
    fn behind_another(&self) -> bool {
        false
    }

    /// Whether the platform opens datagram sockets at all: `Present` for a socket that is one.
    /// A stack asks before it claims any buffer, so a `udp/` locator on a stack with none is
    /// `LinkOpenError::Unsupported` (permanent) and never `LinkOpenError::Exhausted` (retried),
    /// and a place of none lays out no datagram link's state: the stream twin is
    /// `StreamDial::CARRIED`.
    type Carried: Carry;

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

    /// The code the system left with `error`, for the log to tell of a port that was not bound
    /// ([`LinkOpenError::with_code`](wz_session_core::transport_refusal::LinkOpenError::with_code)).
    /// The provided answer is none, for a platform whose error holds none.
    fn error_code(error: &Self::Error) -> Option<i32> {
        let _ = error;
        None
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
    /// made through this (the datagram makers of `crate::stream_link::StreamFlow`). The provided
    /// form calls `keep`; a socket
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

/// [`bind_refused`] of the socket a dial binds and connects, told with the stack's own number: a
/// network with no way to the peer is met here, there being no answer of a peer to wait for.
pub fn dial_refused<S: DatagramSocket>(
    error: S::Error,
) -> wz_session_core::transport_refusal::LinkOpenError {
    use wz_session_core::link::LinkCause;
    let told = S::error_code(&error).map_or(LinkCause::UNSTATED, LinkCause::of_os_error);
    bind_refused::<S>(error).told_by(|| told)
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

    type Carried = Absent;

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

    fn recv_waiting_by(
        &self,
        _right: ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        match *self {}
    }

    fn try_recv_by(&self, _right: ReadRight<'_>, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match *self {}
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        match *self {}
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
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

    type Carried = Absent;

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

    fn recv_waiting_by(
        &self,
        _right: ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        match self.never {}
    }

    fn try_recv_by(&self, _right: ReadRight<'_>, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match self.never {}
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        match self.never {}
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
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

/// The NIC the socket of `endpoint` is bound by, the `iface` of its config, which the reader of
/// the text of a link to open reads on a `udp/` text alone (`crate::locator_text`): `None` for
/// an endpoint that names none, and for the empty text of a dial no endpoint names.
pub fn endpoint_interface(endpoint: &str) -> Option<&str> {
    use wz_session_core::locator_grammar::{config_value, endpoint_config};
    config_value(
        endpoint_config(endpoint),
        wz_session_core::group_locator::IFACE_KEY,
    )
}

/// The socket of a dial to `peer` from a node whose own address is `local`, of `endpoint`, the
/// text dialled: bound where [`dial_bind`] says. Where the endpoint names a NIC
/// ([`endpoint_interface`]), under `binding`'s `address`, as zenoh-pico's open, out of that NIC
/// ([`DatagramSocket::bind_on_interface`]), on a stack that binds no socket to one refused as a
/// link it does not carry, and on a stack whose zenoh-pico port passes the NIC over
/// ([`DatagramSocket::PASSES_OVER_INTERFACE`]) where it names none; under `device`, as zenoh's,
/// where it names none and then to the NIC itself ([`DatagramSocket::bind_to_device`]). A failed
/// bind is the stack's refusal ([`bind_refused`]). On a stack whose sockets connect
/// ([`DatagramSocket::CONNECTS`]) the socket is connected to `peer` then, and a failed connect
/// is refused as a failed bind is. Every `udp/` dial of a stack binds its socket here.
///
/// Where the endpoint names the address the socket is bound to (`link-socket-place`,
/// [`SocketPlace::dialled`]) it is bound there in place of [`dial_bind`]'s, and where it states a
/// mark the socket's packets carry it (`DatagramSocket::mark_packets`). Where it states a buffer
/// of the socket (`stream-socket-buffers`) the socket is sized before it connects
/// ([`DatagramSocket::size_buffers`]).
pub fn dial_socket<S: DatagramSocket>(
    net: &S::Net,
    local: IpAddr,
    peer: SocketAddr,
    endpoint: &str,
    binding: UdpInterfaceBind,
) -> Result<S, wz_session_core::transport_refusal::LinkOpenError> {
    let place = SocketPlace::dialled(endpoint, peer, S::resolve)?;
    let at = place.local().unwrap_or_else(|| dial_bind(local, peer));
    let iface = endpoint_interface(endpoint);
    let by_device = matches!(binding.in_build(), UdpInterfaceBind::Device);
    let mut socket = match iface {
        Some(iface) if !by_device && !S::PASSES_OVER_INTERFACE => {
            S::bind_on_interface(net, at, iface)
                .ok_or(wz_session_core::transport_refusal::LinkOpenError::Unsupported)?
        }
        _ => S::bind(net, at),
    }
    .map_err(dial_refused::<S>)?;
    if let (Some(iface), true) = (iface, by_device) {
        socket.bind_to_device(iface).map_err(dial_refused::<S>)?;
    }
    size_socket(&socket, endpoint)?;
    mark_socket(&socket, &place, peer)?;
    connect_dialled(&mut socket, peer)?;
    Ok(socket)
}

/// The socket of a dial to `peer` whose endpoint names no place for it, as a `dtls/` one: bound at
/// `local` ([`dial_bind`]) and connected as a `udp/` dial's is, so its end is named by the address
/// it sends from.
pub fn dialled_socket<S: DatagramSocket>(
    net: &S::Net,
    local: IpAddr,
    peer: SocketAddr,
) -> Result<S, wz_session_core::transport_refusal::LinkOpenError> {
    let mut socket = S::bind(net, dial_bind(local, peer)).map_err(dial_refused::<S>)?;
    connect_dialled(&mut socket, peer)?;
    Ok(socket)
}

/// Connect a dial's `socket` to `peer` where its type connects ([`DatagramSocket::CONNECTS`]); one
/// that does not learns the address it sends to `peer` from ([`DatagramSocket::learn_source`]).
#[inline(always)]
fn connect_dialled<S: DatagramSocket>(
    socket: &mut S,
    peer: SocketAddr,
) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
    if S::CONNECTS {
        socket.connect(peer).map_err(dial_refused::<S>)?;
    } else {
        socket.learn_source(peer);
    }
    Ok(())
}

/// The socket of a listener on `at`, of `endpoint`, the text listened on: bound to `at`, and,
/// where the endpoint names a NIC ([`endpoint_interface`]) under `binding`'s `device`, to the
/// NIC itself ([`DatagramSocket::bind_to_device`]), as zenoh's UDP listener is
/// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `async fn new_listener_inner(`). Under
/// `address` the NIC is passed over, as zenoh-pico's listen reads none
/// (`vendor/zenoh-pico/src/link/unicast/udp.c` @
/// `return _z_udp_unicast_listen(&self->_socket._udp._sock, self->_socket._udp._rep, tout);`). A
/// failed bind is the stack's refusal ([`bind_refused`]). A mark the endpoint states
/// (`link-socket-place`) is carried by every packet the port sends, and the buffers it states
/// (`stream-socket-buffers`) are the port's, which all its peers' datagrams share.
pub fn listen_socket<S: DatagramSocket>(
    net: &S::Net,
    at: SocketAddr,
    endpoint: &str,
    binding: UdpInterfaceBind,
) -> Result<S, wz_session_core::transport_refusal::LinkOpenError> {
    let refused = |error: S::Error| {
        let code = S::error_code(&error);
        bind_refused::<S>(error).with_code(code)
    };
    let place = SocketPlace::listened(endpoint, S::resolve)?;
    let socket = S::bind(net, at).map_err(refused)?;
    if let (Some(iface), UdpInterfaceBind::Device) =
        (endpoint_interface(endpoint), binding.in_build())
    {
        socket.bind_to_device(iface).map_err(refused)?;
    }
    size_socket(&socket, endpoint)?;
    mark_socket(&socket, &place, at)?;
    Ok(socket)
}

/// The socket a connection protocol of the host's own runs over (QUIC): bound to `at`, then to the
/// NIC `place` names and marked as it states, as zenoh's QUIC links place theirs
/// (`io/zenoh-link-commons/src/quic/socket.rs` @
/// `pub async fn new_listener(&self, addr: &SocketAddr) -> ZResult<UdpSocket> {`): by the device
/// itself whatever `udp-interface-bind` says, which is a `udp/` link's. A failed bind is the
/// stack's refusal ([`bind_refused`]).
pub fn placed_socket<S: DatagramSocket>(
    net: &S::Net,
    at: SocketAddr,
    place: &SocketPlace<'_>,
) -> Result<S, wz_session_core::transport_refusal::LinkOpenError> {
    let socket = S::bind(net, at).map_err(bind_refused::<S>)?;
    if let Some(iface) = place.iface() {
        socket.bind_to_device(iface).map_err(bind_refused::<S>)?;
    }
    mark_socket(&socket, place, at)?;
    Ok(socket)
}

/// Size `socket`'s buffers as `endpoint` states, for good refused on a stack that sizes no socket and
/// for a size the platform refuses, as a stream's dial refuses it
/// ([`crate::stream_link::refuse_stated_options`]): a key the endpoint states is never left unapplied.
#[cfg(feature = "stream-socket-buffers")]
fn size_socket<S: DatagramSocket>(
    socket: &S,
    endpoint: &str,
) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
    let buffers = crate::stream_link::endpoint_buffers(endpoint)?;
    if buffers == wz_session_core::locator_grammar::StreamBuffers::NONE {
        return Ok(());
    }
    match socket.size_buffers(buffers) {
        Some(Ok(())) => Ok(()),
        Some(Err(_)) | None => Err(wz_session_core::transport_refusal::LinkOpenError::Unsupported),
    }
}

/// See the form of this function with `stream-socket-buffers`: a build that sizes no socket reads no
/// endpoint's buffers.
#[cfg(not(feature = "stream-socket-buffers"))]
#[inline(always)]
fn size_socket<S: DatagramSocket>(
    _socket: &S,
    _endpoint: &str,
) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
    Ok(())
}

/// Mark the packets of `socket`, of `at`'s family, as `place` states: refused for good on a stack
/// that marks no socket and for a mark the platform refuses, and told where the platform's sockets
/// of the family have no option for one ([`crate::socket_place::tell_unmarked`]).
#[cfg(feature = "link-socket-place")]
fn mark_socket<S: DatagramSocket>(
    socket: &S,
    place: &SocketPlace<'_>,
    at: SocketAddr,
) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
    let Some(class) = place.mark() else {
        return Ok(());
    };
    match socket.mark_packets(class) {
        Some(Ok(true)) => Ok(()),
        Some(Ok(false)) => {
            crate::socket_place::tell_unmarked(at.is_ipv4());
            Ok(())
        }
        Some(Err(_)) | None => Err(wz_session_core::transport_refusal::LinkOpenError::Unsupported),
    }
}

/// See the form of this function with `link-socket-place`: a build that places no socket marks none.
#[cfg(not(feature = "link-socket-place"))]
#[inline(always)]
fn mark_socket<S: DatagramSocket>(
    _socket: &S,
    _place: &SocketPlace<'_>,
    _at: SocketAddr,
) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
    Ok(())
}

/// Whether a link of `proto` from `local` to `peer` names both its ends in the pair of locators a
/// reader of the build keeps them in, held to
/// [`LinkEndpoints::BOUND`](wz_session_core::link::LinkEndpoints::BOUND): this engine refuses a
/// link that does not where it admits it, so no link stands with an end its reports would refuse.
/// A face's row holds an IP end as its address, so a build whose pair is of `String`s admits
/// every IP link.
///
/// `local` is asked for only where a shorter bound has the ends measured: what names it may be a
/// call to the system.
pub fn ends_fit(proto: LinkProto, local: impl FnOnce() -> SocketAddr, peer: SocketAddr) -> bool {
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
    local: impl FnOnce() -> SocketAddr,
    peer: SocketAddr,
) -> bool {
    bound.is_none_or(|bound| {
        bound >= LONGEST_IP_LOCATOR_LEN
            || [local(), peer]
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
    #[cfg(any(feature = "dtls", feature = "raweth"))]
    if S::LINK.kind != wz_session_core::link::LinkKind::Udp {
        return peer
            .is_none_or(|peer| kind_ends_fit(S::LINK.kind, socket.local_toward(peer), peer));
    }
    datagram_fits(S::IPV6, |peer| socket.local_toward(peer), peer)
}

/// [`datagram_ends_fit`] of a `udp/` socket named toward a peer as `local` answers, whose stack has
/// IPv6 where `ipv6` says so: what a link opened over a socket held as no type of its own asks.
pub(crate) fn datagram_fits(
    ipv6: bool,
    local: impl FnOnce(SocketAddr) -> SocketAddr,
    peer: Option<SocketAddr>,
) -> bool {
    match peer {
        Some(peer) if !ipv6 => {
            peer.is_ipv4()
                && wz_session_core::link::LinkEndpoints::BOUND
                    .is_none_or(|bound| bound >= LONGEST_IPV4_LOCATOR_LEN)
                && local(peer).is_ipv4()
        }
        Some(peer) => ends_fit(LinkProto::Udp, || local(peer), peer),
        None => true,
    }
}

/// What a link over a datagram socket is ([`DatagramSocket::LINK`]): the kind it reports, which
/// names its locators' scheme, and the longest frame one of its datagrams carries.
#[cfg(any(feature = "dtls", feature = "raweth"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramLink {
    /// The kind of link.
    pub kind: wz_session_core::link::LinkKind,
    /// The longest frame one datagram carries.
    pub mtu: usize,
}

#[cfg(any(feature = "dtls", feature = "raweth"))]
impl DatagramLink {
    /// A `udp/` link: a frame is one datagram of UDP's link MTU.
    pub const UDP: Self = Self {
        kind: wz_session_core::link::LinkKind::Udp,
        mtu: wz_session_core::link::UDP_LINK_MTU,
    };
}

/// Whether a link of `kind` from `local` to `peer` names both its ends in the pair of locators a
/// reader of the build keeps them in, each end written under the kind's scheme and measured.
#[cfg(any(feature = "dtls", feature = "raweth"))]
pub(crate) fn kind_ends_fit(
    kind: wz_session_core::link::LinkKind,
    local: SocketAddr,
    peer: SocketAddr,
) -> bool {
    wz_session_core::link::LinkEndpoints::BOUND.is_none_or(|bound| {
        [local, peer].into_iter().all(|at| {
            let mut text = wz_session_core::text_out::FixedText::<
                { crate::session_drive::LONGEST_LOCATOR_LEN },
            >::new();
            wz_session_core::link::LinkEnds::ip(kind, at, at).write_src(&mut text);
            text.demanded() <= bound
        })
    })
}

/// How many datagrams one peer of a listener may have waiting for its link to read them: past it
/// a datagram is dropped and counted ([`UdpPort::overflows`]), so a peer that sends faster than
/// its session reads cannot take the listener's memory. Dropped, where a port with no slot free
/// leaves a datagram on the socket: the socket is one queue of every peer's datagrams, and one
/// left at its head holds back every peer's behind it, so a flood of one peer past its backlog
/// would stall the others. Only a port whose slots hold more datagrams than this reaches it.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub const PORT_PEER_BACKLOG: usize = 64;

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
const _: () = assert!(PORT_PEER_BACKLOG <= u8::MAX as usize);

/// The port a test hands its new sources to its links' reads on (`hand_new_sources_to_links`),
/// 0 for none.
#[cfg(all(
    feature = "model",
    feature = "udp-listen",
    not(feature = "session-slot"),
    any(unix, windows)
))]
static NEW_SOURCE_PORT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// How long, in milliseconds, a link's read of the port `NEW_SOURCE_PORT` pauses between taking
/// the `InitSyn` of a new source off the socket and telling the port of it (`UdpPort::sort`).
#[cfg(all(
    feature = "model",
    feature = "udp-listen",
    not(feature = "session-slot"),
    any(unix, windows)
))]
static NEW_SOURCE_PAUSE_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// How many reads paused (`NEW_SOURCE_PAUSE_MS`) since the last call of
/// [`hand_new_sources_to_links`].
#[cfg(all(
    feature = "model",
    feature = "udp-listen",
    not(feature = "session-slot"),
    any(unix, windows)
))]
static NEW_SOURCE_PAUSES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Have the port bound at `port` leave its socket to its links' reads, its own look taking only
/// what they sorted (`UdpPort::take_fresh`), and each such read pause `pause_ms` milliseconds
/// before it tells the port of a new source: the span in which the port names a wait on a socket
/// the datagram is no longer on. Port 0 for none. A door for a test of the reads of a session
/// across that span, in a build a test turns `model` on in; no other port is touched. Answers
/// how many reads paused since the last call.
#[cfg(all(
    feature = "model",
    feature = "udp-listen",
    not(feature = "session-slot"),
    any(unix, windows)
))]
#[doc(hidden)]
pub fn hand_new_sources_to_links(port: u16, pause_ms: u32) -> u32 {
    NEW_SOURCE_PAUSE_MS.store(pause_ms, Ordering::Relaxed);
    NEW_SOURCE_PORT.store(u32::from(port), Ordering::Relaxed);
    NEW_SOURCE_PAUSES.swap(0, Ordering::Relaxed)
}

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
/// them are kept in rows the stack's ports share ([`PortRows`]), which the session lent.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct UdpPort<S: DatagramSocket, N: CountKind = OneTask> {
    socket: S,
    /// What its peers' links send by, chosen as the port is made: a port on every address answers
    /// each peer from the address that peer reached, and one on one address sends as its socket does,
    /// with nothing looked at.
    sends: PortSend<S>,
    /// The number this port's rows carry in the book its stack's ports share.
    id: u32,
    /// Whether a source this port's reads sorted may wait in the book for the listener
    /// ([`Self::holds_fresh`]): what the port and its peers' links answer of it, with nothing of
    /// the book held.
    fresh: N::Flag,
    /// Whether the node takes nothing off the port now ([`Self::hold`]).
    held: N::Flag,
    /// Whether a row of the port is in its turn ([`PortRows::in_turn`]), written under the book's
    /// hold: what a send asks with nothing of the book held.
    in_turn: N::Flag,
    /// What the port's reads took off its socket, as the socket's buffer is charged for it
    /// ([`ReceiveRoom`]), wrapped: written under the reads' hold alone, and read past it.
    read: AtomicU32,
    /// The socket's receive buffer, as it stood when the port was made.
    room: ReceiveRoom,
    book: SharedBook<N>,
    /// What each datagram is read into, what the datagrams sorted for a peer are held in, and
    /// what the reads dropped: one reader at a time, whichever link reads.
    reads: N::Local<PortReads<N::Flag>>,
}

/// A send of a port's link: to the address, of the bytes, from the share's own end.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
type PortSend<S> =
    fn(&S, SocketAddr, &[u8], &Option<IpAddr>) -> Result<(), <S as DatagramSocket>::Error>;

/// What the reads of a [`UdpPort`] keep.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
struct PortReads<F: CellFlag> {
    rx: LentRx<F>,
    /// The right to read the port's socket: whoever sorts holds the reads, and so reads it alone.
    right: ReadRight<'static>,
    /// Datagrams from a source with no link that were not an `InitSyn`.
    strays: u32,
    /// Datagrams dropped for a full backlog, for no row of the queue, or for the links' last room.
    overflows: u32,
    /// Datagrams longer than the read, which the socket cut to it and no link reads.
    cut: u32,
}

/// One peer a stack's udp ports took, while its link lasts: the port it came in on, its address,
/// and whether the listener has handed its link out yet. One row for each link a session may hold.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Debug, Clone)]
pub struct PortPeerRow {
    /// The number the link's share of the port names its row by ([`PortPeer`]): two links may stand
    /// at one address while a peer that restarted there opens its new one.
    share: u32,
    port: u32,
    peer: SocketAddr,
    /// What wakes the reader of the peer's link ([`DatagramSocket::wake_on_input`]).
    waker: Option<core::task::Waker>,
    stage: PeerStage,
    /// How many datagrams wait in the queue for this peer, so the backlog and the reads ask the
    /// row and not the queue. At most [`PORT_PEER_BACKLOG`]; it lies in the row's padding.
    queued: u8,
    /// Whether the link answered its peer's Open, whose cookie it took: the peer reads at the address.
    /// It lies in the row's padding.
    open: bool,
    /// Whether the peer's Close was sorted for the link ([`Self::given_up`]). It lies in the row's
    /// padding.
    closed: bool,
    /// The mark of the `InitSyn` the link was opened by (`link_step::init_mark`), which another node's at
    /// the address is told by ([`PortRows::dialled_anew`]). It lies in the row's padding.
    init: u32,
    /// The tag that `InitSyn` said (`wz_session_core::link_tag`): a Close that says one is the link's of
    /// that tag alone ([`PortRows::route_close`]).
    #[cfg(feature = "datagram-close-tag")]
    tag: Option<core::num::NonZeroU32>,
    /// Where the datagram that opened the link was sent, where the socket told it: what the link's
    /// share takes as its own end ([`PortPeer::own`]).
    reached: Option<IpAddr>,
    /// What the port had read ([`UdpPort::read`]) as the lease of the peer's link was first put off
    /// ([`PeerStage::PutOff`]).
    put_off_at: u32,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl PortPeerRow {
    /// Whether the peer closed the link before it opened: nothing more of the peer's is the link's,
    /// nor does the link answer it. A source the listener has not taken holds what it says last alone
    /// ([`PortRows::queue_at`]), and is closed as its link reads so.
    fn given_up(&self) -> bool {
        self.closed && !self.open && self.stage != PeerStage::Fresh
    }
}

/// Where a port stands with one of its peers.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerStage {
    /// The listener has not handed its link out yet.
    Fresh,
    /// It has a link.
    Taken,
    /// It has a link whose lease ended with the port not read to its end, and nothing of the peer's
    /// was read since.
    PutOff,
    /// Its peer opened a link anew from the address, or, where the link was not open, dialled anew:
    /// the link reads what was sorted for it and ends ([`PortPeerError::Replaced`]).
    Replaced,
    /// The link that stood at its address before is gone, and its reader has not looked since: it
    /// stands now ([`PortRows::behind`]).
    Next,
}

/// A datagram one of a stack's udp ports sorted for a peer, held in `H` until the peer's link
/// reads it. One row for each datagram the ports may hold at once.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct QueuedDatagram<H = LentHeld> {
    /// The peer's row ([`PortPeerRow::share`]).
    share: u32,
    held: H,
}

/// The rows a stack's udp ports keep their peers and the datagrams sorted for them in, which every
/// port of the stack shares: rows a session lent from the memory it reserved when it opened
/// ([`LentPorts`]), each datagram held in `H`. A peer past the peers' rows is dropped and
/// counted; a datagram past the queue's rows is left on its socket by its port
/// (`UdpPort::pump`). A peer's datagrams are read in the order they were sorted, from the one
/// queue of all the ports.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct PortRows<H = LentHeld> {
    peers: BoundedVec<PortPeerRow, { usize::MAX }, Lent>,
    queue: BoundedVec<QueuedDatagram<H>, { usize::MAX }, Lent>,
    /// The number the next row looks from ([`PortPeerRow::share`]).
    next_share: u32,
    /// The datagrams the ports let go of with no link to read them, told in the log
    /// ([`UdpPort::tell_let_go`]).
    let_go: Doublings,
}

/// Why a port let go of a datagram, as the log says it ([`UdpPort::tell_let_go`]).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
const SOURCES_HOLD_ALL: &str =
    "sources that wait for the listener hold all the room its links are read into";
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
const LINK_HOLDS_ITS_MOST: &str = "its link has as many waiting as it may";
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
const NO_PEER_ROW: &str = "no place is left for one more peer";
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
const PAST_THE_READ: &str = "it is longer than the port reads";

/// Where a port hands a datagram it read ([`PortRows::route`]).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// To the peer of the row at this place, which stands until a row is let go of.
    Row(usize),
    /// To a new row: an `InitSyn` of a source that has none, or of one whose link is open.
    Opens,
    /// To none.
    Stray,
}

/// What becomes of a datagram a share sends while a row of its port is in its turn
/// ([`PortRows::goes`]).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goes {
    /// It goes.
    On,
    /// It is not sent, and the link is told nothing: its address is another link's still.
    Kept,
    /// The address is another link's now.
    Gone,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<H> PortRows<H> {
    /// The rows a session lent: `peers` for the peers its ports take, `queue` for the datagrams
    /// they sort.
    pub fn over(
        peers: BoundedVec<PortPeerRow, { usize::MAX }, Lent>,
        queue: BoundedVec<QueuedDatagram<H>, { usize::MAX }, Lent>,
    ) -> Self {
        Self {
            peers,
            queue,
            next_share: 0,
            let_go: Doublings::new(),
        }
    }

    fn row(&self, share: u32) -> Option<&PortPeerRow> {
        self.peers.iter().find(|row| row.share == share)
    }

    fn row_mut(&mut self, share: u32) -> Option<&mut PortPeerRow> {
        self.peers.iter_mut().find(|row| row.share == share)
    }

    /// Where a datagram of `peer`'s that begins with `got` goes on `port`.
    ///
    /// An `InitSyn` from the address of an open link says that its peer may have restarted there, or
    /// that anyone sent one under its address: it opens a link beside that one, which goes on, and
    /// each `InitSyn` and `OpenSyn` from the address is the new link's from then on, since an open
    /// link reads neither. The `OpenSyn` that carries the new link's cookie is what tells the two
    /// apart: the link answers it, and the old one is over ([`Self::opened`]). Everything else is the
    /// old link's until then. An `InitSyn` from the address of a link not open yet is that link's,
    /// as a network that carries a datagram twice hands the port one, another node's having ended the
    /// link before ([`Self::dialled_anew`]); but behind the peer's Close it
    /// opens another, since a dial given up and the next may come from one address, and the link that
    /// reads the Close ends with whatever waits behind it ([`PortPeerRow::given_up`]).
    fn route(&self, port: u32, peer: SocketAddr, got: Message) -> Route {
        let mut own = self.peers.iter().enumerate().filter(|(_, row)| {
            row.port == port
                && row.peer == peer
                && row.stage != PeerStage::Replaced
                && !row.given_up()
        });
        let stands = own.next();
        let row = match got {
            Message::InitSyn => own.next().or(stands.filter(|(_, row)| !row.open)),
            Message::OpenSyn => own.next().or(stands),
            _ => stands,
        };
        match row {
            Some((at, _)) => Route::Row(at),
            None if got == Message::InitSyn => Route::Opens,
            None => Route::Stray,
        }
    }

    /// Where a Close of `peer`'s that says `tag` goes on `port`: to the link whose `InitSyn` said it, and to
    /// none where that one is gone, however many links stand at the address. A link that answers no tag
    /// is sent none, so what says one is of a session that knew it.
    #[cfg(feature = "datagram-close-tag")]
    fn route_close(&self, port: u32, peer: SocketAddr, tag: core::num::NonZeroU32) -> Route {
        self.peers
            .iter()
            .position(|row| {
                row.port == port
                    && row.peer == peer
                    && row.tag == Some(tag)
                    && row.stage != PeerStage::Replaced
                    && !row.given_up()
            })
            .map_or(Route::Stray, Route::Row)
    }

    /// An `InitSyn` of the mark `init` came from `peer` on `port`: a link not open yet that another one
    /// opened there is over, as the node that dialled it is gone and a new one, or the same restarted,
    /// dials from its address. What wakes its reader, to find it so, where there was one. A source its
    /// listener has not taken reads the last `InitSyn` as its own ([`Self::queue_at`]).
    fn dialled_anew(
        &mut self,
        port: u32,
        peer: SocketAddr,
        init: u32,
    ) -> Option<core::task::Waker> {
        let half = self.peers.iter_mut().find(|row| {
            row.port == port
                && row.peer == peer
                && !row.open
                && row.init != init
                && matches!(row.stage, PeerStage::Taken | PeerStage::PutOff)
                && !row.given_up()
        })?;
        half.stage = PeerStage::Replaced;
        half.waker.take()
    }

    /// The link of the row `share` is opened by the `InitSyn` of the mark `init`.
    fn opened_by(&mut self, share: u32, init: u32) {
        if let Some(row) = self.row_mut(share) {
            row.init = init;
        }
    }

    /// The `InitSyn` the link of the row `share` is opened by said `tag`.
    #[cfg(feature = "datagram-close-tag")]
    fn tagged(&mut self, share: u32, tag: Option<core::num::NonZeroU32>) {
        if let Some(row) = self.row_mut(share) {
            row.tag = tag;
        }
    }

    /// Queue for the peer of the row at `at` the datagram `keep` holds, while fewer than
    /// [`PORT_PEER_BACKLOG`] wait for the peer: `false`, the datagram let go of, past the
    /// backlog (`keep` not called), when `keep` holds nothing, or when the queue is full. An
    /// `InitSyn` (`opens`) for a source its listener has not taken takes the place of the one that
    /// waits: its peer reads the answer to the last it sent.
    fn queue_at(&mut self, at: usize, opens: bool, keep: impl FnOnce() -> Option<H>) -> bool {
        let Self { peers, queue, .. } = self;
        let Some(row) = peers.get_mut(at) else {
            return false;
        };
        if opens && row.stage == PeerStage::Fresh {
            let share = row.share;
            let Some(held) = keep() else {
                return false;
            };
            queue.retain(|queued| queued.share != share);
            row.closed = false;
            row.queued = 0;
            let queued = queue.push(QueuedDatagram { share, held }).is_ok();
            row.queued = u8::from(queued);
            return queued;
        }
        usize::from(row.queued) < PORT_PEER_BACKLOG
            && keep().is_some_and(|held| {
                let share = row.share;
                let queued = queue.push(QueuedDatagram { share, held }).is_ok();
                if queued {
                    row.queued = row.queued.saturating_add(1);
                    if row.stage == PeerStage::PutOff {
                        row.stage = PeerStage::Taken;
                    }
                }
                queued
            })
    }

    /// The datagram just queued for the row at `at` is its peer's Close.
    fn closes(&mut self, at: usize) {
        if let Some(row) = self.peers.get_mut(at) {
            row.closed = true;
        }
    }

    /// What wakes the reader of the link of the row at `at`, where the datagram just queued for it
    /// is the one it has waiting: a link with more is told of the first, and reads on while it
    /// holds one.
    fn woken_by_first(&self, at: usize) -> Option<core::task::Waker> {
        self.peers
            .get(at)
            .filter(|row| row.queued == 1)?
            .waker
            .clone()
    }

    /// Take `peer` of `port`, whose `InitSyn`, sent to `reached`, opened a link, with `held` its first
    /// datagram: the number of its row, the last of the rows; `None`, nothing taken, when the peers'
    /// or the queue's rows are all held. Both tables' room is made before either is written, so a
    /// peer is never taken without its first datagram.
    fn take(
        &mut self,
        port: u32,
        peer: SocketAddr,
        reached: Option<IpAddr>,
        held: H,
    ) -> Option<u32> {
        if !(self.peers.make_room() && self.queue.make_room()) {
            return None;
        }
        // The count goes round, past rows that stand: each step passes one of them.
        let mut share = self.next_share;
        while self.row(share).is_some() {
            share = share.wrapping_add(1);
        }
        self.next_share = share.wrapping_add(1);
        // The row counts its first datagram as it is written: the room made, neither push fails.
        let row = PortPeerRow {
            share,
            port,
            peer,
            waker: None,
            stage: PeerStage::Fresh,
            queued: 1,
            open: false,
            closed: false,
            init: 0,
            #[cfg(feature = "datagram-close-tag")]
            tag: None,
            reached,
            put_off_at: 0,
        };
        (self.peers.push(row).is_ok() && self.queue.push(QueuedDatagram { share, held }).is_ok())
            .then_some(share)
    }

    /// The source of `port` that waits longest for its listener, left waiting: its row's number and
    /// its address.
    fn next_fresh(&self, port: u32) -> Option<(u32, SocketAddr)> {
        self.peers
            .iter()
            .find(|row| row.port == port && row.stage == PeerStage::Fresh)
            .map(|row| (row.share, row.peer))
    }

    /// Take the source of the row `share`, which waits for its listener, and what it reached where that
    /// was told ([`PortPeerRow::reached`]); `None` where it no longer waits.
    fn take_fresh(&mut self, share: u32) -> Option<Option<IpAddr>> {
        let row = self
            .row_mut(share)
            .filter(|row| row.stage == PeerStage::Fresh)?;
        row.stage = PeerStage::Taken;
        Some(row.reached)
    }

    /// Whether a row of `port` is in its turn: its link not open yet, or its address another's. What
    /// a share sends is read against the rows only then ([`UdpPort::send_in_turn`]).
    fn in_turn(&self, port: u32) -> bool {
        self.peers.iter().any(|row| {
            row.port == port
                && (!row.open || matches!(row.stage, PeerStage::Replaced | PeerStage::Next))
        })
    }

    /// Whether the link of the row `share` opened beside one its peer had at the address, which is
    /// over and not gone yet: it reads nothing and is up for nobody until then, so what the program
    /// is told of the peer's old link, and what that link declared, ends before the new one stands. One
    /// that never was open told the program nothing, and is waited for by none.
    fn behind(&self, share: u32) -> bool {
        self.row(share).is_some_and(|own| {
            self.peers.iter().any(|row| {
                row.share != share
                    && row.port == own.port
                    && row.peer == own.peer
                    && row.open
                    && row.stage == PeerStage::Replaced
            })
        })
    }

    /// The link of the row `share` was read with nothing for it: whether it is over, its address
    /// another's. Its reader has looked, where the one before it went.
    fn looked(&mut self, share: u32) -> bool {
        let Some(row) = self.row_mut(share) else {
            return false;
        };
        if row.stage == PeerStage::Next {
            row.stage = PeerStage::Taken;
        }
        row.stage == PeerStage::Replaced
    }

    /// What becomes of a datagram the link of the row `share` sends that begins with `got`. A link
    /// that opens beside another sends its two answers alone: a Close of its own would reach the
    /// peer of the other as that one's.
    fn goes(&self, share: u32, got: Message) -> Goes {
        let Some(own) = self.row(share) else {
            return Goes::Gone;
        };
        if own.stage == PeerStage::Replaced || own.given_up() {
            return Goes::Gone;
        }
        let beside = !own.open
            && !matches!(got, Message::InitAck | Message::OpenAck)
            && self.peers.iter().any(|row| {
                row.share != share
                    && row.port == own.port
                    && row.peer == own.peer
                    && row.stage != PeerStage::Replaced
            });
        if beside {
            Goes::Kept
        } else {
            Goes::On
        }
    }

    /// The link of the row `share` answers its peer's Open, whose cookie it took: its peer reads at
    /// the address, and a link that stood there before is over. Where one did, what wakes its reader,
    /// to find it so.
    fn opened(&mut self, share: u32) -> Option<Option<core::task::Waker>> {
        let row = self.row_mut(share)?;
        row.open = true;
        let (port, peer) = (row.port, row.peer);
        let old = self.peers.iter_mut().find(|row| {
            row.share != share
                && row.port == port
                && row.peer == peer
                && row.stage != PeerStage::Replaced
        })?;
        old.stage = PeerStage::Replaced;
        Some(old.waker.take())
    }

    /// What wakes the reader of the link of `port` that the answer to the Open of the one whose reader
    /// `opening` wakes puts an end to ([`Self::opened`]): another of that one's peer at the address,
    /// but none for one the peer closed before it opened, which never was up.
    fn beside(&self, port: u32, opening: &core::task::Waker) -> Option<core::task::Waker> {
        let own = self.peers.iter().find(|row| {
            row.port == port
                && row
                    .waker
                    .as_ref()
                    .is_some_and(|waker| waker.data() == opening.data())
        })?;
        self.peers
            .iter()
            .find(|row| {
                row.share != own.share
                    && row.port == port
                    && row.peer == own.peer
                    && row.stage != PeerStage::Replaced
                    && !row.given_up()
            })?
            .waker
            .clone()
    }

    // The queue is read only for a peer that has a datagram in it, which its row tells.
    fn take_for(&mut self, share: u32) -> Option<(SocketAddr, H)> {
        if self.behind(share) {
            return None;
        }
        let row = self.row_mut(share)?;
        row.queued = row.queued.checked_sub(1)?;
        let peer = row.peer;
        let at = self.queue.iter().position(|row| row.share == share)?;
        Some((peer, self.queue.remove(at).held))
    }

    /// Whether a datagram waits for the link of the row `share`, or its end does, or its turn.
    fn holds_for(&self, share: u32) -> bool {
        self.row(share).is_some_and(|row| {
            row.queued > 0 || matches!(row.stage, PeerStage::Replaced | PeerStage::Next)
        }) && !self.behind(share)
    }

    /// Let go of the datagram queued last for the row `share`, a source its port has not taken yet,
    /// and of the source with its first, where a link of the ports is taken: whether one was. For a
    /// datagram that took the last of the room at a held port ([`UdpPort::hold`]): a source waits for
    /// as long as its port is held, and the links read nothing of their peers' meanwhile if sources
    /// hold all of it, where a port that is not held has its source taken at the listener's next
    /// look. Room a link's own datagrams hold comes back as the link reads them, so a source stays
    /// beside them: its peer may say its `InitSyn` once. A source that has the ports to itself
    /// keeps it, as there is no link to read for.
    #[cold]
    #[inline(never)]
    fn give_way(&mut self, share: u32) -> bool {
        let mut taken = false;
        for row in self
            .peers
            .iter()
            .filter(|row| row.stage != PeerStage::Fresh)
        {
            if row.queued > 0 {
                return false;
            }
            taken = true;
        }
        if !taken {
            return false;
        }
        let Some(row) = self
            .row_mut(share)
            .filter(|row| row.stage == PeerStage::Fresh)
        else {
            return false;
        };
        row.queued = row.queued.saturating_sub(1);
        if row.queued == 0 {
            self.forget(share);
            return true;
        }
        let last = self.queue.iter().rposition(|row| row.share == share);
        if let Some(at) = last {
            self.queue.remove(at);
        }
        true
    }

    /// [`Self::give_way`] of the source of `port` taken off its socket last: the source, where it did.
    #[cold]
    #[inline(never)]
    fn shed_fresh(&mut self, port: u32) -> Option<SocketAddr> {
        let (share, peer) = self
            .peers
            .iter()
            .rfind(|row| row.port == port && row.stage == PeerStage::Fresh)
            .map(|row| (row.share, row.peer))?;
        self.give_way(share).then_some(peer)
    }

    /// Whether a datagram for the link of the row `share` may wait on the socket of its port, whose
    /// reads took `read` ([`UdpPort::read`]) off it and left some there or not (`unread`), the
    /// link's lease ended. A
    /// socket hands its datagrams out in the order they came, so once as much was read as it holds
    /// at most since the first such look, none of it the peer's, none came before that look.
    fn may_wait_for(&mut self, share: u32, unread: bool, (read, room): (u32, ReceiveRoom)) -> bool {
        let Some(row) = self.row_mut(share) else {
            return false;
        };
        if row.queued > 0 || row.stage == PeerStage::Next {
            return true;
        }
        if row.stage == PeerStage::Replaced {
            return false;
        }
        if !unread {
            row.stage = PeerStage::Taken;
            return false;
        }
        if row.stage != PeerStage::PutOff {
            row.stage = PeerStage::PutOff;
            row.put_off_at = read;
        }
        read.wrapping_sub(row.put_off_at) <= room.most()
    }

    /// Whether the queue has a row for one more datagram, of any peer.
    fn has_room(&self) -> bool {
        self.queue.free_slots() > 0
    }

    /// The datagram `take_for` would take, and who sent it.
    fn head_for(&self, share: u32) -> Option<(SocketAddr, &H)> {
        let row = self
            .row(share)
            .filter(|row| row.queued > 0 && !self.behind(share))?;
        self.queue
            .iter()
            .find(|queued| queued.share == share)
            .map(|queued| (row.peer, &queued.held))
    }

    /// Let go of the row `share` and of what waits for it: its address, where no other link of its
    /// port stands there. The link its peer opened anew there, if it did, stands from now on
    /// ([`Self::behind`]): what wakes that one's reader, to find it so.
    fn forget(&mut self, share: u32) -> (Option<SocketAddr>, Option<core::task::Waker>) {
        let Some((port, peer, over)) = self.row(share).map(|row| {
            let over = row.open && row.stage == PeerStage::Replaced;
            (row.port, row.peer, over)
        }) else {
            return (None, None);
        };
        self.peers.retain(|row| row.share != share);
        self.queue.retain(|row| row.share != share);
        let mut there = self
            .peers
            .iter_mut()
            .filter(|row| row.port == port && row.peer == peer)
            .peekable();
        if there.peek().is_none() {
            return (Some(peer), None);
        }
        let next = there.find(|row| over && row.open && row.stage != PeerStage::Replaced);
        let waker = next.and_then(|row| {
            row.stage = PeerStage::Next;
            row.waker.clone()
        });
        (None, waker)
    }

    fn forget_port(&mut self, port: u32) {
        let Self { peers, queue, .. } = self;
        queue.retain(|queued| {
            !peers
                .iter()
                .any(|row| row.share == queued.share && row.port == port)
        });
        peers.retain(|row| row.port != port);
    }
}

/// The first `len` bytes of a slot a session lent: a datagram a port over lent slots holds
/// (`LentRx`), which gives the slot back to its table as it is dropped.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct LentHeld<F: CellFlag = Cell<bool>>(ByteBuf<F>, usize);

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> AsRef<[u8]> for LentHeld<F> {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice().get(..self.1).unwrap_or_default()
    }
}

/// Where a [`UdpPort`] reads each datagram, over the table of slots its session lent: a slot read
/// into, which a datagram sorted for a peer keeps while the next read takes another. The port claims
/// that other one before it reads (`UdpPort::claims_room`) and reads no further with none free, so
/// no other port takes it between the read and the sort.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
struct LentRx<F: CellFlag = Cell<bool>> {
    table: LentByteCells<F>,
    read: ByteBuf<F>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> LentRx<F> {
    /// What the next datagram is read into.
    fn read_into(&mut self) -> &mut [u8] {
        self.read.as_mut_slice()
    }

    /// The `len` bytes the last read reported, cut to the slot.
    fn read(&self, len: usize) -> &[u8] {
        datagram_of(self.read.as_slice(), len)
    }

    /// The datagram of `len` bytes just read, held for a peer: it keeps the slot it was read into,
    /// and the next read has the slot claimed before this one (`next`), which is `Some` while a port
    /// reads.
    fn keep(&mut self, len: usize, next: &mut Option<ByteBuf<F>>) -> Option<LentHeld<F>> {
        let next = next.take()?;
        let slot = core::mem::replace(&mut self.read, next);
        let len = len.min(slot.as_slice().len());
        Some(LentHeld(slot, len))
    }

    /// Whether a slot is free beside the one read into.
    fn has_room(&self) -> bool {
        self.table.has_free()
    }
}

/// The rows and the slots a session lent its udp ports from the memory it reserved when it opened:
/// a row for each peer and for each datagram held at once, and a slot for each datagram read or
/// held, which the ports share (`SessionLinks::lend_ports`).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct LentPorts<F: CellFlag = Cell<bool>> {
    rows: PortRows<LentHeld<F>>,
    slots: LentByteCells<F>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> LentPorts<F> {
    /// The ports' `rows` and the `slots` each datagram is read into and held in.
    pub fn new(rows: PortRows<LentHeld<F>>, slots: LentByteCells<F>) -> Self {
        Self { rows, slots }
    }

    /// The slots the ports read their datagrams into.
    pub fn slots(&self) -> LentByteCells<F> {
        self.slots
    }
}

/// The rows a stack's udp ports share, the slots their reads claim, and the number the next port
/// takes.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) struct PortBook<F: CellFlag> {
    rows: PortRows<LentHeld<F>>,
    slots: LentByteCells<F>,
    next: u32,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<F: CellFlag> PortBook<F> {
    /// The reads of a port opened now, over a slot of its own to read into, and the number it
    /// carries; `None`, no number taken, when no slot is free.
    fn open_port(&mut self) -> Option<(u32, LentRx<F>)> {
        let table = self.slots;
        let read = table.claim()?;
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        Some((id, LentRx { table, read }))
    }
}

/// The book a stack's ports share, as the sessions of the stack count a link's handles (`N`).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) type SharedBook<N> =
    CellRc<<N as CountKind>::Local<PortBook<<N as CountKind>::Flag>>, N>;

/// The book of the ports of a stack whose sessions count a link's handles as `N` does, over what
/// its session lent: the bytes of the book's cell when the heap refuses it, what was lent let go
/// of.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) fn shared_book<N: CountKind>(lent: LentPorts<N::Flag>) -> Result<SharedBook<N>, usize> {
    let LentPorts { rows, slots } = lent;
    <SharedBook<N>>::in_cells_of(
        &crate::link_cells::HeapCells,
        N::new_local(PortBook {
            rows,
            slots,
            next: 0,
        }),
    )
    .map_err(|_| <SharedBook<N>>::cell_bytes_of())
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket> UdpPort<S, OneTask> {
    /// The port of `socket` over a book of its own, made of what `lent` holds: a program's one
    /// port, outside a stack. `None` when the heap has no room for the book, or `lent` no slot free
    /// for the port to read into.
    pub fn new(socket: S, lent: LentPorts) -> Option<Self> {
        let book = shared_book::<OneTask>(lent).ok()?;
        Self::in_book(socket, &book)
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind> UdpPort<S, N> {
    /// The port of `socket`, keeping its peers and their datagrams in `book`, which the stack's
    /// ports share, and reading into a slot of the book's: `None` when no slot is free.
    pub(crate) fn in_book(socket: S, book: &SharedBook<N>) -> Option<Self> {
        let (id, rx) = N::with_local::<PortBook<N::Flag>, _>(book, PortBook::open_port)?;
        let room = socket.receive_room();
        let sends: PortSend<S> = if socket.local().ip().is_unspecified() {
            socket.tell_destinations();
            |socket, to, bytes, own| match *own {
                Some(own) => socket.send_from(own, to, bytes),
                None => socket.send_to(to, bytes),
            }
        } else {
            |socket, to, bytes, _| socket.send_to(to, bytes)
        };
        Some(Self {
            socket,
            sends,
            id,
            fresh: <N::Flag as FlagCell>::new(false),
            held: <N::Flag as FlagCell>::new(false),
            in_turn: <N::Flag as FlagCell>::new(false),
            read: AtomicU32::new(0),
            room,
            book: book.clone(),
            reads: N::new_local(PortReads {
                rx,
                // SAFETY: the port's socket is the port's own, read by its reads alone.
                right: unsafe { ReadRight::of_one_socket() },
                strays: 0,
                overflows: 0,
                cut: 0,
            }),
        })
    }

    /// Run `f` on the book the stack's ports share, waiting for another thread's hold to end. A
    /// hold is a walk of the book's rows, and a send of a link in its turn ([`Self::send_in_turn`]):
    /// it takes no lock but the socket's own, which holds none of a port, calls neither the program
    /// nor a waker, and lets go of no link, so nothing waits on what waits here.
    fn with_book<U>(&self, f: impl FnOnce(&mut PortBook<N::Flag>) -> U) -> U {
        N::with_local::<PortBook<N::Flag>, U>(&self.book, f)
    }

    /// Run `f` on what the port's reads keep.
    fn with_reads<U>(&self, f: impl FnOnce(&mut PortReads<N::Flag>) -> U) -> U {
        N::with_local::<PortReads<N::Flag>, U>(&self.reads, f)
    }

    /// [`Self::with_reads`] unless a holder has them now: `None` then, and `f` has not run.
    fn try_with_reads<U>(&self, f: impl FnOnce(&mut PortReads<N::Flag>) -> U) -> Option<U> {
        N::try_with_local::<PortReads<N::Flag>, U>(&self.reads, f)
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

    /// Whether a test handed the port's new sources to its links' reads
    /// ([`hand_new_sources_to_links`]).
    #[cfg(all(feature = "model", any(unix, windows)))]
    fn handed_to_links(&self) -> bool {
        let port = NEW_SOURCE_PORT.load(Ordering::Relaxed);
        port != 0 && port == u32::from(self.local().port())
    }

    /// Whether a source whose `InitSyn` opened a link may wait for the listener to take it: told
    /// as a read sorts one, whichever read, and cleared by a take that finds none
    /// ([`Self::take_fresh`]). None while the port is held ([`Self::hold`]), as nobody takes one:
    /// the port's links read past it, and a link told of one is named by no wait
    /// (`SessionDatagramLink::waits_for_buffer`), its own peer's input found at a wait's end alone.
    pub(crate) fn holds_fresh(&self) -> bool {
        self.fresh.load(Ordering::Acquire) && !self.held.load(Ordering::Acquire)
    }

    /// The node takes no source off the port while `held` (`LinkListener::hold`); one that waits is
    /// told again once it does, but one that waits in the last room the ports' links are read into
    /// gives way (`PortRows::give_way`).
    pub(crate) fn hold(&self, held: bool) {
        self.held.store(held, Ordering::Release);
        if held {
            self.keep_links_room();
        }
    }

    /// What wakes the reader of the link the one whose reader `opening` wakes opens beside
    /// ([`crate::session_drive::LinkListener::link_beside`]).
    pub(crate) fn beside(&self, opening: &core::task::Waker) -> Option<core::task::Waker> {
        self.with_book(|book| book.rows.beside(self.id, opening))
    }

    /// Have the source that waits in the last room the ports' links are read into, if one does, give
    /// way: the listener takes none now, so it would wait there for as long as nothing changes
    /// (`PortRows::give_way`).
    pub(crate) fn keep_links_room(&self) {
        let shed = self.with_book(|book| {
            if book.slots.has_free() && book.rows.has_room() {
                None
            } else {
                book.rows.shed_fresh(self.id)
            }
        });
        if let Some(from) = shed {
            self.tell_let_go(from, SOURCES_HOLD_ALL);
        }
    }

    /// Say in the log that a datagram of `from`'s reached no link, for `why`: at the first the ports
    /// of the stack let go of and at each doubling. Called with the book let go of; nothing in a
    /// build with no log.
    #[cold]
    #[inline(never)]
    pub(crate) fn tell_let_go(&self, from: SocketAddr, why: &str) {
        if !Doublings::TELLS {
            return;
        }
        if let Some(so_far) = self.with_book(|book| book.rows.let_go.count()) {
            wz_session_core::diag_warn!(
                target: wz_session_core::diag::LINK_TARGET,
                "a port let go of a datagram from {}: {}; {} so far",
                Locator::udp(from),
                why,
                so_far
            );
        }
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
    /// row of the queue was free, or because a source not taken yet would have held the last room the
    /// links read into.
    pub fn overflows(&self) -> u32 {
        self.with_reads(|reads| reads.overflows)
    }

    /// The next source whose `InitSyn` opened a link, after the socket was read, left waiting: what
    /// a listener makes room for before it takes the source ([`Self::take_peer`]). `Ok(None)` when no
    /// new source waits; the socket's error when the read failed and no new source waits either.
    pub(crate) fn next_fresh(&self) -> Result<Option<(u32, SocketAddr)>, S::Error> {
        #[cfg(all(feature = "model", any(unix, windows)))]
        let pumped = if self.handed_to_links() {
            Ok(false)
        } else {
            self.pump(None)
        };
        #[cfg(not(all(feature = "model", any(unix, windows))))]
        let pumped = self.pump(None);
        let next = self.with_book(|book| {
            let next = book.rows.next_fresh(self.id);
            // Cleared under the book's hold, which a read that sorts a new source holds as it
            // tells it, so a source sorted after this look stays told.
            if next.is_none() {
                self.fresh.store(false, Ordering::Release);
            }
            next
        });
        match next {
            Some(source) => Ok(Some(source)),
            None => pumped.map(|_| None),
        }
    }

    /// The share of `port` of the source of the row `share`, which waited for the listener
    /// ([`Self::next_fresh`]); `None` where it gave way since.
    pub(crate) fn take_peer(port: &CellRc<Self, N>, share: u32) -> Option<PortPeer<S, N>> {
        let (reached, peer) = port.with_book(|book| {
            let peer = book.rows.row(share)?.peer;
            Some((book.rows.take_fresh(share)?, peer))
        })?;
        // The stack is asked with the book let go of.
        let own = port
            .local()
            .ip()
            .is_unspecified()
            .then(|| reached.unwrap_or_else(|| port.socket.local_toward(peer).ip()));
        Some(PortPeer {
            port: port.clone(),
            share,
            own: own.filter(|own| !own.is_unspecified()),
        })
    }

    /// The share of the port of the next source that waits (`Self::next_fresh`), taken with no room
    /// made for its link first.
    pub fn take_fresh(port: &CellRc<Self, N>) -> Result<Option<PortPeer<S, N>>, S::Error> {
        let next = port.next_fresh()?;
        Ok(next.and_then(|(share, _)| Self::take_peer(port, share)))
    }

    /// Take what the socket holds and sort it, in a read of the link of the row `reader` or, with
    /// `None`, the listener's look for a new source, while the port has room to hold one more datagram
    /// (`Self::claims_room`). What it has no room for stays on the socket, in the stack's receive
    /// buffer, until a link's read gives a slot back, as upstream's listener leaves the socket
    /// unread while the link of the datagram it read last has not taken it
    /// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `link.received(buff, n).await;`): a
    /// port that read past its room would drop what the stack still had room to hold. Nothing
    /// waits for the slot: the socket stays readable while it holds a datagram, so every wait on
    /// it ends at once, and the link whose datagrams hold the slots is stepped at once
    /// (`DatagramSocket::holds_datagram`). A read that is already sorting (a link read from
    /// inside another's receive, or one on another thread) leaves the socket to it. The answer is
    /// whether the read left what the socket may still hold: it stopped for no room, or the socket
    /// was another reader's.
    fn pump(&self, reader: Option<u32>) -> Result<bool, S::Error> {
        let pumped = self.try_with_reads(|reads| -> Result<bool, S::Error> {
            let mut next = None;
            if S::LENT_CAPACITY.is_some() {
                // A socket that lends each datagram where it queued it has no copying receive:
                // the port copies what it lends into its reads, to sort it as it sorts a read.
                while self.claims_room(reads, &mut next) {
                    if !self.socket.lend_recv(OnDatagram::new(
                        &mut |datagram: &[u8], from: SocketAddr| {
                            let room = reads.rx.read_into();
                            let got = Received::copied(datagram.len(), room.len(), from);
                            if let (Some(to), Some(bytes)) =
                                (room.get_mut(..got.len), datagram.get(..got.len))
                            {
                                to.copy_from_slice(bytes);
                            }
                            self.sort(got, reads, &mut next, reader);
                            true
                        },
                    ))? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
            while self.claims_room(reads, &mut next) {
                let Some(got) = self
                    .socket
                    .try_recv_by(reads.right.lend(), reads.rx.read_into())?
                else {
                    return Ok(false);
                };
                self.sort(got, reads, &mut next, reader);
            }
            Ok(true)
        });
        // A timer the socket's layer began in a link's read is in no wait the port was asked for,
        // and no wait on the socket finds what began it: the port is asked again, as for a source.
        #[cfg(feature = "dtls")]
        if self.socket.began_timer() && reader.is_some() {
            self.fresh.store(true, Ordering::Release);
        }
        pumped.unwrap_or(Ok(true))
    }

    /// Whether the port can hold one more datagram: a slot for its bytes, which `next` holds from
    /// here until the datagram takes it or the read ends, and a row of the queue. A queue of as many
    /// rows as there are slots, which is what a session lends, has a row wherever a slot was free:
    /// each row's datagram holds a slot, so no other port takes that row either.
    fn claims_room(&self, reads: &PortReads<N::Flag>, next: &mut Option<ByteBuf<N::Flag>>) -> bool {
        if next.is_none() {
            *next = reads.rx.table.claim();
        }
        next.is_some() && self.with_book(|book| book.rows.has_room())
    }

    /// Hand the datagram the reads just read (`got`) to the link of its peer, open a link for the
    /// source of an `InitSyn` that has none open yet ([`PortRows::route`]), and drop and count
    /// anything else: a datagram cut to
    /// the read is counted as cut and reaches no link, nor opens one. The reader of a link other
    /// than `reader`'s, whose read this is, is woken for the first datagram that waits for it: its
    /// wait is on the socket, which the datagram is no longer on. A datagram that is held takes the
    /// slot claimed for it (`next`, [`Self::claims_room`]).
    fn sort(
        &self,
        got: Received,
        reads: &mut PortReads<N::Flag>,
        next: &mut Option<ByteBuf<N::Flag>>,
        reader: Option<u32>,
    ) {
        let id = self.id;
        let read = self.read.load(Ordering::Relaxed);
        self.read.store(
            read.wrapping_add(self.room.charge(got.len)),
            Ordering::Relaxed,
        );
        let PortReads {
            rx,
            strays,
            overflows,
            cut,
            ..
        } = reads;
        let Received {
            len,
            from,
            cut: was_cut,
            to,
        } = got;
        if was_cut {
            *cut = cut.saturating_add(1);
            self.tell_let_go(from, PAST_THE_READ);
            return;
        }
        let mut woken = None;
        let mut over = None;
        let what = Message::of_header(rx.read(len).first().copied());
        let init =
            (what == Message::InitSyn).then(|| wz_session_core::link_step::init_mark(rx.read(len)));
        #[cfg(feature = "datagram-close-tag")]
        let tag = matches!(what, Message::InitSyn | Message::Close)
            .then(|| wz_session_core::link_tag::said(rx.read(len)))
            .flatten();
        // A test's widening of the span before the port is told (`hand_new_sources_to_links`).
        #[cfg(all(feature = "model", any(unix, windows)))]
        if reader.is_some() && self.handed_to_links() && what == Message::InitSyn {
            let pause_ms = NEW_SOURCE_PAUSE_MS.load(Ordering::Relaxed);
            if pause_ms != 0 {
                NEW_SOURCE_PAUSES.fetch_add(1, Ordering::Relaxed);
                wz_host_sync::sleep_ms(u64::from(pause_ms));
            }
        }
        let lost = self.with_book(|book| {
            let rows = &mut book.rows;
            // Read under the book's hold, which a hold of the port takes past its word
            // ([`Self::hold`]): a source is let go of by one of the two.
            let held = self.held.load(Ordering::Acquire);
            let mut opens = false;
            over = init.and_then(|init| rows.dialled_anew(id, from, init));
            #[cfg(not(feature = "datagram-close-tag"))]
            let route = rows.route(id, from, what);
            #[cfg(feature = "datagram-close-tag")]
            let route = match tag.filter(|_| what == Message::Close) {
                Some(tag) => rows.route_close(id, from, tag),
                None => rows.route(id, from, what),
            };
            let sorted = match route {
                Route::Row(at) => {
                    if !rows.queue_at(at, what == Message::InitSyn, || rx.keep(len, next)) {
                        return Some(LINK_HOLDS_ITS_MOST);
                    }
                    if what == Message::Close {
                        rows.closes(at);
                    }
                    let share = rows.peers.get(at).map(|row| row.share);
                    if reader == share {
                        return None;
                    }
                    woken = rows.woken_by_first(at);
                    share
                }
                Route::Opens => {
                    let taken = rx
                        .keep(len, next)
                        .and_then(|held| rows.take(id, from, to.address(), held));
                    if taken.is_none() {
                        return Some(NO_PEER_ROW);
                    }
                    self.in_turn.store(true, Ordering::Release);
                    opens = true;
                    taken
                }
                Route::Stray => {
                    *strays = strays.saturating_add(1);
                    return None;
                }
            };
            if let Some((share, init)) = sorted.zip(init) {
                rows.opened_by(share, init);
                #[cfg(feature = "datagram-close-tag")]
                rows.tagged(share, tag);
            }
            if held
                && !(rx.has_room() && rows.has_room())
                && sorted.is_some_and(|share| rows.give_way(share))
            {
                woken = None;
                self.in_turn.store(rows.in_turn(id), Ordering::Release);
                return Some(SOURCES_HOLD_ALL);
            }
            if opens {
                // No wait on the socket finds the source now: the port names none and is asked at
                // every step until a take finds none, and its links wait as for a buffer
                // (`PortPeer::holds_port_source`).
                self.fresh.store(true, Ordering::Release);
            }
            None
        });
        if let Some(why) = lost {
            *overflows = overflows.saturating_add(1);
            self.tell_let_go(from, why);
        }
        // With the book let go of: the link's reader asks it as it wakes.
        for waker in [over, woken].into_iter().flatten() {
            waker.wake();
        }
    }

    /// The next datagram taken for the link of the row `share`, and who sent it.
    fn take_for(&self, share: u32) -> Option<(SocketAddr, LentHeld<N::Flag>)> {
        self.with_book(|book| book.rows.take_for(share))
    }

    /// The bytes of the datagram [`Self::take_for`] would take, in the slot that holds them until it
    /// is taken or the link is gone ([`Self::forget`]), and who sent it.
    fn head_for(&self, share: u32) -> Option<(SocketAddr, core::ptr::NonNull<[u8]>)> {
        self.with_book(|book| {
            book.rows
                .head_for(share)
                .map(|(peer, held)| (peer, core::ptr::NonNull::from_ref(held.as_ref())))
        })
    }

    /// Whether a datagram taken for the link of the row `share` waits to be read, or the link's end
    /// ([`Self::drained`]).
    fn holds_for(&self, share: u32) -> bool {
        self.with_book(|book| book.rows.holds_for(share))
    }

    /// What a read of the link of the row `share` that found nothing sorted for it comes to, the
    /// port's read of the socket having come to `pumped`: the link's end, where its address is
    /// another's.
    fn drained(
        &self,
        share: u32,
        pumped: Result<bool, S::Error>,
    ) -> Result<(), PortPeerError<S::Error>> {
        let replaced = self.in_turn.load(Ordering::Acquire)
            && self.with_book(|book| {
                let over = book.rows.looked(share);
                self.in_turn
                    .store(book.rows.in_turn(self.id), Ordering::Release);
                over
            });
        if replaced {
            return Err(PortPeerError::Replaced);
        }
        pumped.map(|_| ()).map_err(PortPeerError::Socket)
    }

    /// Whether the link of the row `share` opened beside one that is not gone yet
    /// ([`PortRows::behind`]).
    fn behind(&self, share: u32) -> bool {
        self.in_turn.load(Ordering::Acquire) && self.with_book(|book| book.rows.behind(share))
    }

    /// Send `bytes` to `to` for the link of the row `share`, from its own end `own`
    /// ([`Self::sends`]).
    fn send_for(
        &self,
        share: u32,
        to: SocketAddr,
        bytes: &[u8],
        own: &Option<IpAddr>,
    ) -> Result<(), PortPeerError<S::Error>> {
        if self.in_turn.load(Ordering::Acquire) {
            return self.send_in_turn(share, to, bytes, own);
        }
        (self.sends)(&self.socket, to, bytes, own).map_err(PortPeerError::Socket)
    }

    /// [`Self::send_for`] while a row of the port is in its turn: a link that opens beside another at
    /// one address sends nothing the address's peer would read as the other's, and the other nothing
    /// once the new one answered its Open, which this send is where it is that answer
    /// ([`PortRows::goes`], [`PortRows::opened`]). The book is held over the send, so no datagram of
    /// the old link's follows that answer.
    #[cold]
    #[inline(never)]
    fn send_in_turn(
        &self,
        share: u32,
        to: SocketAddr,
        bytes: &[u8],
        own: &Option<IpAddr>,
    ) -> Result<(), PortPeerError<S::Error>> {
        let what = Message::of_header(bytes.first().copied());
        let (sent, over) = self.with_book(|book| {
            let rows = &mut book.rows;
            match rows.goes(share, what) {
                Goes::On => {}
                Goes::Kept => return (Ok(()), None),
                Goes::Gone => return (Err(PortPeerError::Replaced), None),
            }
            let over = if what == Message::OpenAck {
                let over = rows.opened(share);
                self.in_turn.store(rows.in_turn(self.id), Ordering::Release);
                over
            } else {
                None
            };
            let sent = (self.sends)(&self.socket, to, bytes, own);
            (sent.map_err(PortPeerError::Socket), over)
        });
        if let Some(waker) = over {
            wz_session_core::diag_info!(
                target: wz_session_core::diag::LINK_TARGET,
                "{} opened a link anew: it restarted at its address, and the link it had is over",
                Locator::udp(to)
            );
            if let Some(waker) = waker {
                waker.wake();
            }
        }
        sent
    }

    /// Whether a datagram for the link of the row `share` may wait to be read, the socket read here
    /// first, whether or not the link has a buffer to read into: one is sorted for it, or another reader sorts what
    /// the socket held or the reads stop for no room, with the rest on the socket, and the port has
    /// not read on past what the socket held then (`PortRows::may_wait_for`). A read that ends for
    /// want of a datagram read the socket to its end, so what it found of the link's is in the book;
    /// one that stopped for no room says so itself, as the room may be back by now. A socket that
    /// fails holds nothing the port reads.
    fn may_hold_for(&self, share: u32) -> bool {
        let unread = self.pump(Some(share)).unwrap_or(false);
        let read = self.read.load(Ordering::Relaxed);
        self.with_book(|book| book.rows.may_wait_for(share, unread, (read, self.room)))
    }

    /// Keep `waker`, what wakes the reader of the link of the row `share`
    /// ([`DatagramSocket::wake_on_input`]).
    fn wake_for(&self, share: u32, waker: &core::task::Waker) {
        let waits = self.with_book(|book| {
            if let Some(row) = book.rows.row_mut(share) {
                row.waker = Some(waker.clone());
            }
            book.rows.holds_for(share)
        });
        if waits {
            waker.wake_by_ref();
        }
    }

    /// The link of the row `share` is gone: what was taken for it goes, and its peer's next `InitSyn`
    /// opens a link. It waits for a read on another thread: a row left behind holds its peer out, and
    /// a new peer from every port of the stack once no row is free. The socket forgets the address
    /// only where no other link of the port stands there.
    fn forget(&self, share: u32) {
        let (left, next) = self.with_book(|book| {
            let left = book.rows.forget(share);
            self.in_turn
                .store(book.rows.in_turn(self.id), Ordering::Release);
            left
        });
        if let Some(waker) = next {
            waker.wake();
        }
        #[cfg(feature = "dtls")]
        if let Some(peer) = left {
            self.socket.forget_peer(peer);
        }
        #[cfg(not(feature = "dtls"))]
        let _ = left;
    }
}

/// A port that goes takes its peers' rows and their datagrams with it, so the rows it held serve
/// the stack's next port.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind> Drop for UdpPort<S, N> {
    fn drop(&mut self) {
        self.with_book(|book| book.rows.forget_port(self.id));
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
    /// The peer opened a link anew from the address of the share's: it restarted there, and the
    /// address is that link's now.
    Replaced,
}

/// One peer's share of a [`UdpPort`]: the socket of the link a listener took for that peer. It
/// reads the datagrams that peer sent, whoever took them off the socket, and sends through the
/// port's socket; dropping it frees the peer's source on the port.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct PortPeer<S: DatagramSocket, N: CountKind = OneTask> {
    port: CellRc<UdpPort<S, N>, N>,
    /// The peer's row in the port's book ([`PortPeerRow::share`]).
    share: u32,
    /// The address of the node the peer reached, at a port on every address of it: that of the
    /// datagram that opened the link, or, where the socket told none, the one its stack named as
    /// the link was taken ([`UdpPort::take_peer`]); `None` at a port on one address, and where the
    /// stack named none either. Never written again, so the link's own end is one for as long as it
    /// lasts, though the node's routes change.
    own: Option<IpAddr>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind> Drop for PortPeer<S, N> {
    fn drop(&mut self) {
        self.port.forget(self.share);
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind> DatagramSocket for PortPeer<S, N> {
    type Error = PortPeerError<S::Error>;

    type Waits = S::Waits;

    type Carried = S::Carried;

    const IPV6: bool = S::IPV6;

    // Over a socket that lends, the port reads by lending and its share lends what was sorted
    // for it (`Self::lend_recv`), so a link over the share holds no receive buffer either.
    const LENT_CAPACITY: Option<usize> = S::LENT_CAPACITY;

    // A share's link is the port's socket's kind of link.
    #[cfg(any(feature = "dtls", feature = "raweth"))]
    const LINK: DatagramLink = S::LINK;

    // A failure of the port's socket is the port's: read as that socket reads it.
    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        match error {
            PortPeerError::Socket(error) => S::lost_cause_of(error),
            // What a stream whose peer restarted at its address ends by.
            PortPeerError::Replaced => {
                Some(LostCause::Stated(LinkCause::new(LinkCauseKind::Reset, 0)))
            }
            PortPeerError::Unbound => None,
        }
    }

    #[cfg(feature = "dtls")]
    fn unsealed_cause_of(error: &Self::Error) -> LostCause {
        match error {
            PortPeerError::Socket(error) => S::unsealed_cause_of(error),
            // The cause the link's receive names for the same end ([`Self::lost_cause_of`]).
            PortPeerError::Replaced => LostCause::Stated(LinkCause::new(LinkCauseKind::Reset, 0)),
            PortPeerError::Unbound => LostCause::OsError(0),
        }
    }

    fn lost_datagram(error: &Self::Error) -> Option<DatagramLoss> {
        match error {
            PortPeerError::Socket(error) => S::lost_datagram(error),
            PortPeerError::Unbound | PortPeerError::Replaced => None,
        }
    }

    fn error_code(error: &Self::Error) -> Option<i32> {
        match error {
            PortPeerError::Socket(error) => S::error_code(error),
            PortPeerError::Unbound | PortPeerError::Replaced => None,
        }
    }

    type Net = S::Net;

    fn bind(_net: &S::Net, _at: SocketAddr) -> Result<Self, Self::Error> {
        Err(PortPeerError::Unbound)
    }

    // A share's socket is its port's, bound to its device, if at all, when the port was.
    fn bind_to_device(&self, _iface: &str) -> Result<(), Self::Error> {
        Err(PortPeerError::Unbound)
    }

    fn local(&self) -> SocketAddr {
        self.port.local()
    }

    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        match self.own {
            Some(own) => SocketAddr::new(own, self.port.local().port()),
            None => self.port.socket.local_toward(peer),
        }
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.port.socket.interfaces_of(address, each)
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        self.port.send_for(self.share, to, bytes, &self.own)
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

    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        self.port.socket.wait_to_send(timeout_us)
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn send_wait(&self) -> Option<WaitOn> {
        self.port.socket.send_wait()
    }

    fn recv_waiting_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(
        &self,
        _right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        let pumped = self.port.pump(Some(self.share));
        if let Some((peer, held)) = self.port.take_for(self.share) {
            let datagram = held.as_ref();
            // Cut to the buffer and told so, as the stack tells a datagram longer than the read.
            let got = Received::copied(datagram.len(), buf.len(), peer);
            if let (Some(to), Some(from)) = (buf.get_mut(..got.len), datagram.get(..got.len)) {
                to.copy_from_slice(from);
            }
            return Ok(Some(got));
        }
        self.port.drained(self.share, pumped).map(|()| None)
    }

    // The datagram is lent where the port holds it, at the head of the peer's queue until its reader
    // is done with it, so one the session holds or keeps lies where it was lent.
    fn lend_recv(&self, mut f: OnDatagram<'_>) -> Result<bool, Self::Error> {
        let pumped = self.port.pump(Some(self.share));
        if let Some((peer, head)) = self.port.head_for(self.share) {
            // SAFETY: the slot keeps the datagram, unwritten, until this peer's one share takes it,
            // below, or is dropped.
            if f.call(unsafe { head.as_ref() }, peer) {
                drop(self.port.take_for(self.share));
            }
            return Ok(true);
        }
        self.port.drained(self.share, pumped).map(|()| false)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.port.input_wait()
    }

    fn holds_datagram(&self) -> bool {
        self.port.holds_for(self.share)
    }

    fn wake_on_input(&self, waker: &core::task::Waker) {
        self.port.wake_for(self.share, waker);
    }

    // A source the port's book holds for its listener, whichever read took it off the socket.
    fn holds_port_source(&self) -> bool {
        self.port.holds_fresh()
    }

    fn may_hold_unread(&self, _starved: bool) -> bool {
        self.port.may_hold_for(self.share)
    }

    fn behind_another(&self) -> bool {
        self.port.behind(self.share)
    }
}

/// The socket of a datagram link of a stack that listens on `udp/`: a socket of the link's own (a
/// dial's, an acceptor's bound to its port) or its peer's share of a port ([`PortPeer`]). Every
/// datagram link of such a stack holds one, so a link of either kind holds one type of socket in
/// its words (its link holds its socket erased, by the table of that type); each call is a
/// match on the kind, and none adds a call.
///
/// The constants are the platform socket's: a share has no receive timeout of its own and says so
/// when asked (`set_receive_timeout`), and the link then waits the tick as it would over the share.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub enum LinkSocket<S: DatagramSocket, N: CountKind = OneTask> {
    /// A socket of the link's own.
    Own(S),
    /// The link's peer's share of a port.
    Port(PortPeer<S, N>),
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<S: DatagramSocket, N: CountKind> DatagramSocket for LinkSocket<S, N> {
    type Error = PortPeerError<S::Error>;

    type Waits = S::Waits;

    type Carried = S::Carried;

    const IPV6: bool = S::IPV6;

    const CAN_SET_RECEIVE_TIMEOUT: bool = S::CAN_SET_RECEIVE_TIMEOUT;

    const RESOLVES: bool = S::RESOLVES;

    // A socket of its own posts its receives as the platform's does; a share is lent what its
    // port read, in the call (`recv_posted`).
    const COMPLETES_INTO_BUFFER: bool = S::COMPLETES_INTO_BUFFER;

    // `CONNECTS` stays no: a share is never connected and one type holds either kind, so the link
    // judges its sources, an own socket a dial connected among them.

    const ROOM_IS_ASKED: bool = S::ROOM_IS_ASKED;

    // Both kinds lend over a socket that lends: the own socket its queue, a share what its port
    // sorted (`PortPeer`).
    const LENT_CAPACITY: Option<usize> = S::LENT_CAPACITY;

    // Either kind is a link of its socket's kind.
    #[cfg(any(feature = "dtls", feature = "raweth"))]
    const LINK: DatagramLink = S::LINK;

    type Net = S::Net;

    /// A socket of its own: a share is made by its port's listener and never bound.
    fn bind(net: &S::Net, at: SocketAddr) -> Result<Self, Self::Error> {
        S::bind(net, at)
            .map(Self::Own)
            .map_err(PortPeerError::Socket)
    }

    fn bind_on_interface(
        net: &S::Net,
        at: SocketAddr,
        iface: &str,
    ) -> Option<Result<Self, Self::Error>> {
        S::bind_on_interface(net, at, iface)
            .map(|bound| bound.map(Self::Own).map_err(PortPeerError::Socket))
    }

    const PASSES_OVER_INTERFACE: bool = S::PASSES_OVER_INTERFACE;

    fn bind_to_device(&self, iface: &str) -> Result<(), Self::Error> {
        match self {
            Self::Own(socket) => socket.bind_to_device(iface).map_err(PortPeerError::Socket),
            Self::Port(share) => share.bind_to_device(iface),
        }
    }

    #[cfg(feature = "stream-socket-buffers")]
    fn size_buffers(
        &self,
        buffers: wz_session_core::locator_grammar::StreamBuffers,
    ) -> Option<Result<(), Self::Error>> {
        match self {
            Self::Own(socket) => socket
                .size_buffers(buffers)
                .map(|sized| sized.map_err(PortPeerError::Socket)),
            Self::Port(share) => share.size_buffers(buffers),
        }
    }

    #[cfg(feature = "link-socket-place")]
    fn mark_packets(&self, class: u32) -> Option<Result<bool, Self::Error>> {
        match self {
            Self::Own(socket) => socket
                .mark_packets(class)
                .map(|marked| marked.map_err(PortPeerError::Socket)),
            Self::Port(share) => share.mark_packets(class),
        }
    }

    fn refuses_address(error: &Self::Error) -> bool {
        match error {
            PortPeerError::Socket(error) => S::refuses_address(error),
            PortPeerError::Unbound | PortPeerError::Replaced => false,
        }
    }

    fn address_in_use(error: &Self::Error) -> bool {
        match error {
            PortPeerError::Socket(error) => S::address_in_use(error),
            PortPeerError::Unbound | PortPeerError::Replaced => false,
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

    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        match self {
            Self::Own(socket) => socket.local_toward(peer),
            Self::Port(share) => share.local_toward(peer),
        }
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        match self {
            Self::Own(socket) => socket.interfaces_of(address, each),
            Self::Port(share) => share.interfaces_of(address, each),
        }
    }

    // The error is the share's type for either kind, so the share's reading is both's.
    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        PortPeer::<S, N>::lost_cause_of(error)
    }

    #[cfg(feature = "dtls")]
    fn unsealed_cause_of(error: &Self::Error) -> LostCause {
        PortPeer::<S, N>::unsealed_cause_of(error)
    }

    fn lost_datagram(error: &Self::Error) -> Option<DatagramLoss> {
        PortPeer::<S, N>::lost_datagram(error)
    }

    fn error_code(error: &Self::Error) -> Option<i32> {
        PortPeer::<S, N>::error_code(error)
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

    fn wait_readable_by(&self, right: ReadRight<'_>, timeout_ms: c_int) {
        match self {
            Self::Own(socket) => socket.wait_readable_by(right, timeout_ms),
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

    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        match self {
            Self::Own(socket) => socket.wait_to_send(timeout_us),
            Self::Port(share) => share.wait_to_send(timeout_us),
        }
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn send_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Own(socket) => socket.send_wait(),
            Self::Port(share) => share.send_wait(),
        }
    }

    fn set_receive_timeout(&self, ms: c_int) -> bool {
        match self {
            Self::Own(socket) => socket.set_receive_timeout(ms),
            Self::Port(share) => share.set_receive_timeout(ms),
        }
    }

    fn recv_waiting_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        match self {
            Self::Own(socket) => socket
                .recv_waiting_by(right, buf)
                .map_err(PortPeerError::Socket),
            Self::Port(share) => share.recv_waiting_by(right, buf),
        }
    }

    fn try_recv_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        match self {
            Self::Own(socket) => socket
                .try_recv_by(right, buf)
                .map_err(PortPeerError::Socket),
            Self::Port(share) => share.try_recv_by(right, buf),
        }
    }

    unsafe fn recv_posted_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        match self {
            // SAFETY: the caller's contract for this socket is the platform socket's, passed on.
            Self::Own(socket) => {
                unsafe { socket.recv_posted_by(right, buf) }.map_err(PortPeerError::Socket)
            }
            Self::Port(share) => share.try_recv_by(right, buf),
        }
    }

    fn posted_read(&self) -> PostedRead {
        match self {
            Self::Own(socket) => socket.posted_read(),
            Self::Port(_) => PostedRead::None,
        }
    }

    fn lend_recv(&self, f: OnDatagram<'_>) -> Result<bool, Self::Error> {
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

    fn may_hold_unread(&self, starved: bool) -> bool {
        match self {
            Self::Own(socket) => socket.may_hold_unread(starved),
            Self::Port(share) => share.may_hold_unread(starved),
        }
    }

    fn behind_another(&self) -> bool {
        match self {
            Self::Own(socket) => socket.behind_another(),
            Self::Port(share) => share.behind_another(),
        }
    }
}

/// The rows and the slots of a stack's ports over memory leaked for a test, as a session's arena
/// lends them: `peers` peer rows, `slots` slots of `bytes` and as many queue rows, and the table
/// of the slots, to read which are held.
#[cfg(all(test, feature = "udp-listen", not(feature = "session-slot")))]
pub(crate) fn leaked_ports(peers: usize, slots: usize, bytes: usize) -> (LentPorts, LentByteCells) {
    leaked_ports_of(peers, slots, bytes)
}

/// [`leaked_ports`] with the slots flagged as `F`.
#[cfg(all(test, feature = "udp-listen", not(feature = "session-slot")))]
fn leaked_ports_of<F: CellFlag>(
    peers: usize,
    slots: usize,
    bytes: usize,
) -> (LentPorts<F>, LentByteCells<F>) {
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    let size = Arena::byte_cells_bytes(bytes, slots)
        .and_then(|cells| Arena::table_bytes::<PortPeerRow>(peers).map(|rows| cells + rows))
        .and_then(|lent| {
            Arena::table_bytes::<QueuedDatagram<LentHeld<F>>>(slots).map(|queue| lent + queue)
        })
        .expect("within the address space");
    let region: &'static mut [Block] =
        alloc::vec![Block([0; ARENA_ALIGN]); size.div_ceil(ARENA_ALIGN)].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `size` bytes, and is leaked,
    // so nothing else uses it and it outlives every slot and row lent from it.
    let mut arena = unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), size) };
    let table = arena
        .lend_byte_cells_of::<F>(bytes, slots)
        .expect("the ports' slots");
    let rows = PortRows::over(
        arena.lend(peers).expect("the peers' rows"),
        arena.lend(slots).expect("the queue's rows"),
    );
    (LentPorts::new(rows, table), table)
}

/// The first `len` bytes of `buf`, as a socket reports a datagram it read into it: a length past
/// the buffer reads as the whole buffer, as the stack cuts a datagram longer than the read.
pub(crate) fn datagram_of(buf: &[u8], len: usize) -> &[u8] {
    buf.get(..len).unwrap_or(buf)
}

/// The largest power of two not above `want`, and `1` for `0`: a wait armed at it never ends
/// after the deadline it was computed from.
pub(crate) fn power_of_two_within(want: u64) -> u64 {
    want.checked_ilog2().map_or(1, |exp| 1 << exp)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::erased_socket::PlacedSockets;
    use crate::link_storage::{RxRegion, TxRegion};
    use crate::session_drive::AfterUnit;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use crate::session_drive::WalkedBy;
    use core::cell::Cell;
    use std::boxed::Box;
    use std::collections::VecDeque;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use std::vec;
    use std::vec::Vec;
    use wz_session_core::byte_cells::CellFlag;
    use wz_session_core::datagram_peer::ForeignCounts;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use wz_session_core::link::UDP_LINK_MTU;
    use wz_session_core::link::{
        LinkCause, LinkDropCause, LinkEndpoints, LinkEnds, LinkSendOutcome,
    };
    #[cfg(wz_sends_wait)]
    use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
    #[cfg(feature = "stream-socket-buffers")]
    use wz_session_core::locator_grammar::StreamBuffers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reliability::Reliability;

    /// The place of the tests' links: each socket they hold one in, as a composer states it.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    type Tested = crate::erased_socket::OneOf<
        crate::erased_socket::OneDatagram<Loop>,
        crate::erased_socket::OneOf<
            crate::erased_socket::OneDatagram<PostingUdp>,
            crate::erased_socket::OneDatagram<Lending>,
        >,
    >;
    /// See the heap profile's form with posted reads, which has a posting socket beside the loop
    /// and the lender.
    #[cfg(any(
        feature = "session-slot",
        all(feature = "alloc", not(feature = "posted-reads"))
    ))]
    type Tested = crate::erased_socket::OneOf<
        crate::erased_socket::OneDatagram<Loop>,
        crate::erased_socket::OneDatagram<Lending>,
    >;

    /// The link the tests make, over the sockets of [`Tested`].
    type DatagramLink = crate::stream_link::StreamFlow<Tested>;

    /// An `InitSyn` longer than the port's read (64 bytes here) arrives cut: the port counts it as
    /// cut and opens no link for it, nor counts it a stray; the whole one after it opens the link.
    /// A share whose link reads into a buffer shorter than a datagram sorted for it says the
    /// datagram is cut, so the link counts it in turn. Turned red by a port that sorts the head of
    /// a cut datagram, or a share that hands a datagram's head as all of it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_opens_no_link_for_a_cut_init_syn_and_a_share_tells_a_cut() {
        let port = shared(lent_port(1, 5));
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
        let mut peer = UdpPort::take_fresh(&port)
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

    /// A datagram that is no `InitSyn`, from a source the port holds no link to, opens no link and
    /// takes no row: with room for one peer, each is counted a stray, and the `InitSyn` behind
    /// them opens the one link. The first is what a peer whose session this listener lost goes on
    /// sending, and that peer is taken once it opens anew. Turned red by a port that gives a row
    /// to a source for a datagram that opens nothing, which the source's address alone, never
    /// proven, would fill the table with.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_gives_no_row_for_a_datagram_that_opens_no_session() {
        // A KeepAlive, an `InitAck`, which answers a dial and opens nothing, and no byte at all.
        const OPEN_NOTHING: [&[u8]; 3] = [&[0x04], &[0x21, 0x09], &[]];
        let port = shared(lent_port(1, 4));
        for (before, bytes) in (0..).zip(OPEN_NOTHING) {
            assert_eq!(port.strays(), before);
            queued_from(&port.socket, bytes, Sender::Stranger);
            assert!(
                UdpPort::take_fresh(&port)
                    .expect("the socket reads")
                    .is_none(),
                "{bytes:?} opens no link"
            );
        }
        assert_eq!(port.strays(), 3, "each is counted");
        queued_from(&port.socket, SYN, Sender::Stranger);
        let mut peer = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the row is free for the source that opens");
        let mut buf = [0u8; 64];
        assert_eq!(
            peer.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), STRANGER))),
            "its link reads its InitSyn first, and none of what came before"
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
        let mut own = LinkSocket::<PostingUdp>::Own(PostingUdp::default());
        let mut buf = [0u8; 16];
        // SAFETY: the same buffer at each call, untouched between them, outliving the socket.
        assert_eq!(unsafe { own.recv_posted(&mut buf) }, Ok(None), "CONTROL");
        assert_eq!(own.posted_read(), PostedRead::Pending);
        let LinkSocket::Own(platform) = &own else {
            unreachable!("made as its own");
        };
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

        let port = shared(lent_port(1, 5));
        queued(&port.socket, SYN);
        let mut share = LinkSocket::Port(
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

    /// A port of the test's socket over memory leaked for it: rows of `peers` peers, and `slots`
    /// slots of 64 bytes, one of which it reads into.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn lent_port(peers: usize, slots: usize) -> UdpPort<Loop> {
        let (ports, _slots) = leaked_ports(peers, slots, 64);
        UdpPort::new(Loop::default(), ports).expect("a slot to read into")
    }

    /// The rows of a stack's ports over memory leaked for a test: `peers` of peers and `datagrams`
    /// of datagrams, each held in an `H`.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn lent_rows<H>(peers: usize, datagrams: usize) -> PortRows<H> {
        use wz_session_core::bounded::Arena;

        let bytes = Arena::table_bytes::<PortPeerRow>(peers)
            .and_then(|rows| {
                Arena::table_bytes::<QueuedDatagram<H>>(datagrams).map(|queue| rows + queue)
            })
            .expect("within the address space");
        let region = vec![0_u128; bytes.div_ceil(size_of::<u128>())].leak();
        // SAFETY: the region is aligned as an arena's spans start, holds at least `bytes` bytes,
        // and is leaked, so nothing else uses it and it outlives every row lent from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        PortRows::over(
            arena.lend(peers).expect("the peers' rows"),
            arena.lend(datagrams).expect("the queue's rows"),
        )
    }

    /// A heap with no room for the book a port keeps its peers in is answered: the book is the
    /// bytes of its cell, and a port of its own is none, and the program goes on. Turned red by a
    /// book made over a cell the heap cannot refuse, which ends the process, or by a refusal
    /// that names other bytes than the book's cell.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_book_the_heap_has_no_room_for_is_refused_and_named() {
        let (ports, table) = leaked_ports(1, 1, 64);
        let refused = crate::table_tests::refused(|| shared_book::<OneTask>(ports).err());
        assert_eq!(refused, Some(<SharedBook<OneTask>>::cell_bytes_of()));
        assert_eq!(table.in_use(), 0, "a refused book holds no slot");
        let (ports, _slots) = leaked_ports(1, 1, 64);
        let socket = Loop::default();
        let port = crate::table_tests::refused(|| UdpPort::new(socket, ports).is_none());
        assert!(port, "a port with no book is no port");
        let (ports, _slots) = leaked_ports(1, 1, 64);
        assert!(
            shared_book::<OneTask>(ports).is_ok(),
            "CONTROL: a heap with room makes the book"
        );
    }

    /// `port` behind its first handle, as a listener holds it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn shared<S: DatagramSocket>(port: UdpPort<S>) -> CellRc<UdpPort<S>> {
        CellRc::try_on_heap(port).expect("the heap has room")
    }

    /// A port whose stack counts a link's handles across threads is shared, with the links of its
    /// peers, by handles another thread may hold, given a socket another thread may use. Turned red by a port whose book or reads are cells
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
        crosses::<SharedBook<Atomic>>();
    }

    /// A port over slots its session lent reads each datagram into one and holds it there for its
    /// peer's link, the next read taking another slot. With none free it reads no further: the
    /// datagram stays on the socket, and the first read after the link gave a slot back takes it,
    /// so a datagram past the slots is late and not lost. A slot the link read goes back to the
    /// table, and a port the table has no slot free for is not opened. Turned red by a port that reads past
    /// its slots (`UdpPort::has_room` left out of `UdpPort::pump`), which drops the second
    /// datagram and counts it, so the link never reads it.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_over_lent_slots_leaves_a_datagram_it_has_no_slot_for_on_the_socket() {
        let mut buf = [0u8; 64];

        let (ports, table) = leaked_ports(1, 2, 64);
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let lent = shared(UdpPort::in_book(Loop::default(), &book).expect("a slot to read into"));
        assert_eq!(table.in_use(), 1, "the slot read into");
        queued(&lent.socket, SYN);
        let mut peer = UdpPort::take_fresh(&lent)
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
            UdpPort::in_book(Loop::default(), &book).is_none(),
            "a table with no slot free gives no port"
        );
    }

    /// A link of a port on every address names its own end by where the datagram that opened it was
    /// sent, or, of a stack that tells none, by the address the stack named as the link was taken,
    /// and by that one for as long as it lasts: neither a later datagram sent elsewhere nor a route
    /// that changed moves it. What it sends leaves from there, as its peer takes no answer of another
    /// address. A port on one address is asked nothing, names that one and sends as its socket does.
    /// Turned red by a link that asks the port's socket each time, by a port that does not ask for its
    /// datagrams' destinations, or by one whose links leave their source to the stack's routes.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_link_of_a_port_on_every_address_keeps_the_end_it_was_opened_at() {
        let at = |last: u8| SocketAddr::from(([10, 0, 0, last], 7447));
        let everywhere = SocketAddr::from(([0, 0, 0, 0], 7447));
        let port_on = |local, reached: Option<IpAddr>| {
            let (ports, _slots) = leaked_ports(2, 4, 64);
            let socket = Loop::from(LoopState {
                local: Some(local),
                reached: Cell::new(reached),
                toward: Cell::new((local == everywhere).then(|| at(3))),
                ..LoopState::default()
            });
            shared(UdpPort::new(socket, ports).expect("a slot to read into"))
        };
        for (reached, own) in [(Some(at(2).ip()), at(2)), (None, at(3))] {
            let port = port_on(everywhere, reached);
            assert!(port.socket.asked.get(), "a port on every address asks");
            queued(&port.socket, SYN);
            let mut link = UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .expect("the peer's share");
            assert_eq!(link.local_toward(PEER), own, "{reached:?}");
            port.socket.toward.set(Some(at(4)));
            port.socket.reached.set(Some(at(5).ip()));
            queued(&port.socket, b"later");
            let mut buf = [0u8; 64];
            for _ in 0..2 {
                assert!(matches!(link.try_recv(&mut buf), Ok(Some(_))));
            }
            assert_eq!(link.local_toward(PEER), own, "{reached:?}: once it moved");
            assert_eq!(link.send_to(PEER, b"answer"), Ok(()));
            assert_eq!(*port.socket.sources.borrow(), [own.ip()], "{reached:?}");
            assert_eq!(*port.socket.sent.borrow(), [(PEER, b"answer".to_vec())]);
        }
        let port = port_on(at(9), Some(at(2).ip()));
        assert!(!port.socket.asked.get(), "CONTROL: a port on one address");
        queued(&port.socket, SYN);
        let link = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the peer's share");
        assert_eq!(link.local_toward(PEER), at(9));
        assert_eq!(link.send_to(PEER, b"answer"), Ok(()));
        assert!(port.socket.sources.borrow().is_empty(), "told no source");
        assert_eq!(*port.socket.sent.borrow(), [(PEER, b"answer".to_vec())]);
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
        let (_, table) = leaked_ports(2, 4, 64);
        let ports = LentPorts::new(lent_rows(2, 2), table);
        let port = shared(UdpPort::new(Loop::default(), ports).expect("a slot to read into"));
        queued(&port.socket, SYN);
        let mut first = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the first peer");
        assert_eq!(
            first.try_recv(&mut buf),
            Ok(Some(Received::whole(SYN.len(), PEER)))
        );
        queued_from(&port.socket, SYN, Sender::Stranger);
        let mut second = UdpPort::take_fresh(&port)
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
        let mut rows = lent_rows(2, 4);
        let queued = |rows: &PortRows<Vec<u8>>, share| rows.row(share).map(|row| row.queued);
        assert_eq!(
            rows.route(0, PEER, Message::Data),
            Route::Stray,
            "CONTROL: a peer the port did not take"
        );
        let peers = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
        let others = rows
            .take(0, other, None, b"theirs".to_vec())
            .expect("a row");
        assert_eq!(rows.route(0, PEER, Message::Data), Route::Row(0));
        assert!(rows.queue_at(0, false, || Some(b"two".to_vec())));
        assert_eq!(queued(&rows, peers), Some(2));
        assert_eq!(
            rows.route(1, PEER, Message::Data),
            Route::Stray,
            "the same peer on another port"
        );
        assert_eq!(rows.take_for(peers), Some((PEER, b"syn".to_vec())));
        assert_eq!(rows.take_for(peers), Some((PEER, b"two".to_vec())));
        assert_eq!(queued(&rows, peers), Some(0));
        assert!(!rows.holds_for(peers));
        assert_eq!(rows.take_for(peers), None);
        assert!(
            rows.holds_for(others),
            "the other peer's datagram waits still"
        );
        assert_eq!(rows.forget(others).0, Some(other));
        assert_eq!(queued(&rows, others), None);
        assert_eq!(rows.take_for(others), None);
    }

    /// An `InitSyn` from the address of a link not open yet is that link's, and from an open one's
    /// opens a link beside it, which takes each `InitSyn` and `OpenSyn` from there on and sends its two
    /// answers alone, the old link going on. Its answer to the Open ends the old one, and it reads
    /// nothing until that one is gone, whose end its reader is told of. Turned red by a
    /// `PortRows::forget` that names the address free with the new link standing there.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn an_open_links_peer_opens_another_beside_it_whose_answer_ends_it() {
        let mut rows = lent_rows(3, 8);
        let old = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Row(0));
        assert!(rows.take_fresh(old).is_some());
        assert!(rows.take_for(old).is_some());
        assert_eq!(
            rows.route(0, PEER, Message::InitSyn),
            Route::Row(0),
            "its link is not open"
        );
        assert!(rows.opened(old).is_none(), "CONTROL: it ends no other");
        assert!(!rows.in_turn(0));
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Opens);
        assert_eq!(rows.route(0, PEER, Message::OpenSyn), Route::Row(0));

        let new = rows.take(0, PEER, None, b"first".to_vec()).expect("a row");
        assert!(rows.in_turn(0));
        assert!(rows.queue_at(1, true, || Some(b"last".to_vec())));
        assert!(rows.take_fresh(new).is_some());
        assert_eq!(rows.take_for(new), Some((PEER, b"last".to_vec())));
        assert_eq!(rows.take_for(new), None, "the InitSyn before it went");
        for (got, to) in [
            (Message::InitSyn, 1),
            (Message::OpenSyn, 1),
            (Message::Data, 0),
            (Message::Close, 0),
        ] {
            assert_eq!(rows.route(0, PEER, got), Route::Row(to), "{got:?}");
        }
        for (got, goes) in [
            (Message::InitAck, Goes::On),
            (Message::OpenAck, Goes::On),
            (Message::Close, Goes::Kept),
        ] {
            assert_eq!(rows.goes(new, got), goes, "{got:?}");
        }
        assert_eq!(rows.goes(old, Message::Data), Goes::On);

        assert!(rows.opened(new).is_some(), "it ends the old one");
        assert_eq!(rows.goes(old, Message::Data), Goes::Gone);
        assert_eq!(rows.route(0, PEER, Message::Data), Route::Row(1));
        assert!(rows.queue_at(1, false, || Some(b"said".to_vec())));
        assert!(rows.behind(new) && !rows.holds_for(new));
        assert!(rows.head_for(new).is_none() && rows.take_for(new).is_none());
        assert!(rows.holds_for(old) && rows.looked(old));

        assert_eq!(rows.forget(old).0, None, "another link stands there");
        assert!(!rows.behind(new));
        assert_eq!(rows.take_for(new), Some((PEER, b"said".to_vec())));
        assert!(rows.holds_for(new), "its reader is told that it stands");
        assert!(!rows.looked(new) && !rows.holds_for(new));
        assert!(!rows.in_turn(0));
        assert_eq!(rows.forget(new).0, Some(PEER));
    }

    /// An `InitSyn` behind the Close of a dial its peer gave up is the next dial's, from the same
    /// address: it opens a link beside the one that has not read the Close, which gets nothing more of
    /// the peer's and answers it nothing. A source its listener has not taken holds the last alone.
    /// Turned red by a `PortRows::route` that hands it to the closed link.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn an_init_syn_behind_its_peers_close_opens_another_link() {
        let mut rows = lent_rows(3, 8);
        let old = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
        assert!(rows.queue_at(0, false, || Some(b"close".to_vec())));
        rows.closes(0);
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Row(0));
        assert!(rows.queue_at(0, true, || Some(b"again".to_vec())));
        assert!(rows.take_fresh(old).is_some());
        assert_eq!(rows.take_for(old), Some((PEER, b"again".to_vec())));
        assert_eq!(rows.take_for(old), None, "what it said before went");
        assert_eq!(rows.goes(old, Message::InitAck), Goes::On);

        assert!(rows.queue_at(0, false, || Some(b"close".to_vec())));
        rows.closes(0);
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Opens);
        assert_eq!(rows.goes(old, Message::InitAck), Goes::Gone);
        let new = rows.take(0, PEER, None, b"next".to_vec()).expect("a row");
        for got in [Message::InitSyn, Message::OpenSyn, Message::Data] {
            assert_eq!(rows.route(0, PEER, got), Route::Row(1), "{got:?}");
        }
        assert!(rows.holds_for(old), "it reads the Close");
        for share in [old, new] {
            let waker = core::task::Waker::from(std::sync::Arc::new(Wakes::default()));
            rows.row_mut(share).expect("its row").waker = Some(waker);
        }
        let opening = rows.row(new).and_then(|row| row.waker.clone());
        assert!(
            rows.beside(0, &opening.expect("its waker")).is_none(),
            "a link that never was up is ended by nobody's opening"
        );
        assert_eq!(rows.forget(old).0, None, "another link stands there");
        assert_eq!(rows.forget(new).0, Some(PEER));
    }

    /// The `InitSyn` of another node at the address of a half-open link ends that link: its reader is
    /// woken to find it so, it sends nothing more, and a new link opens which waits for no end of it.
    /// The same `InitSyn` again ends nothing, nor does any at an open link, whose link beside it alone
    /// gives way, nor at a source its listener has not taken.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn another_init_syn_ends_a_half_open_link_at_its_address() {
        let mut rows = lent_rows(4, 8);
        let open = |rows: &mut PortRows<Vec<u8>>, init| {
            let share = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
            rows.opened_by(share, init);
            let waker = core::task::Waker::from(std::sync::Arc::new(Wakes::default()));
            rows.row_mut(share).expect("its row").waker = Some(waker);
            share
        };
        let first = open(&mut rows, 1);
        assert!(
            rows.dialled_anew(0, PEER, 2).is_none(),
            "a source not taken"
        );
        assert!(rows.take_fresh(first).is_some());
        assert!(rows.dialled_anew(0, PEER, 1).is_none(), "its own again");
        assert!(rows.dialled_anew(0, STRANGER, 2).is_none());
        assert!(rows.dialled_anew(1, PEER, 2).is_none(), "another port");
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Row(0));

        assert!(rows.dialled_anew(0, PEER, 2).is_some(), "its reader wakes");
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Opens);
        assert_eq!(rows.goes(first, Message::Close), Goes::Gone);
        assert!(rows.holds_for(first) && rows.looked(first));
        let second = open(&mut rows, 2);
        assert!(rows.take_fresh(second).is_some());
        assert!(!rows.behind(second), "the first never was up");
        assert!(rows.take_for(second).is_some());
        assert_eq!(rows.forget(first).0, None, "another link stands there");

        assert!(rows.opened(second).is_none(), "it ended before");
        assert!(rows.dialled_anew(0, PEER, 3).is_none(), "an open link");
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Opens);
        let beside = open(&mut rows, 3);
        assert!(rows.take_fresh(beside).is_some());
        assert!(rows.dialled_anew(0, PEER, 4).is_some());
        assert!(rows.looked(beside) && !rows.looked(second));
        assert_eq!(rows.route(0, PEER, Message::InitSyn), Route::Opens);
        assert_eq!(rows.route(0, PEER, Message::Data), Route::Row(0));
    }

    /// A Close that says a tag is the link's whose `InitSyn` said it: of two at one address the one that
    /// opens, however the other stands, and none's once that one was closed or gone, nor another
    /// address's or port's. One that says none is the link's of the address, as before. Turned red by a
    /// `PortRows::route_close` that hands it to the link that stands.
    #[cfg(all(
        feature = "udp-listen",
        feature = "datagram-close-tag",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_close_that_says_a_tag_is_the_link_of_that_tag() {
        let tag = |tag| core::num::NonZeroU32::new(tag).expect("a tag");
        let mut rows = lent_rows(3, 8);
        let old = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
        rows.tagged(old, Some(tag(1)));
        assert_eq!(rows.route_close(0, PEER, tag(1)), Route::Row(0));
        assert_eq!(rows.route_close(0, PEER, tag(2)), Route::Stray);
        assert_eq!(rows.route_close(1, PEER, tag(1)), Route::Stray);
        assert_eq!(rows.route_close(0, STRANGER, tag(1)), Route::Stray);
        assert_eq!(rows.route(0, PEER, Message::Close), Route::Row(0));

        assert!(rows.take_fresh(old).is_some());
        assert!(rows.opened(old).is_none());
        let new = rows.take(0, PEER, None, b"next".to_vec()).expect("a row");
        rows.tagged(new, Some(tag(2)));
        assert!(rows.take_fresh(new).is_some());
        assert_eq!(rows.route_close(0, PEER, tag(1)), Route::Row(0));
        assert_eq!(rows.route_close(0, PEER, tag(2)), Route::Row(1));
        rows.closes(1);
        assert_eq!(
            rows.route_close(0, PEER, tag(2)),
            Route::Stray,
            "its peer gave it up"
        );
        let _ = rows.forget(old);
        assert_eq!(rows.route_close(0, PEER, tag(1)), Route::Stray);
    }

    /// The link another is opened beside is known by its reader's waker, asked by the reader's of the
    /// one that opens: the one of the same port and address, until it is over. Turned red by a
    /// `PortRows::beside` that names a link of another port, of another address, or its own.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn the_link_another_opens_beside_is_named_by_its_readers_waker() {
        let mut rows = lent_rows(5, 5);
        let mut link = |port, peer| {
            let share = rows.take(port, peer, None, b"syn".to_vec()).expect("a row");
            let waker = core::task::Waker::from(std::sync::Arc::new(Wakes::default()));
            rows.row_mut(share).expect("its row").waker = Some(waker.clone());
            (share, waker)
        };
        let (_, elsewhere) = link(1, PEER);
        let (_, stranger) = link(0, STRANGER);
        let (old, olds) = link(0, PEER);
        let (new, news) = link(0, PEER);
        let named = |rows: &PortRows<Vec<u8>>, port, by: &core::task::Waker| {
            rows.beside(port, by).map(|waker| waker.data())
        };
        assert_eq!(named(&rows, 0, &news), Some(olds.data()));
        assert_eq!(named(&rows, 0, &stranger), None, "alone at its address");
        assert_eq!(named(&rows, 1, &elsewhere), None, "alone on its port");
        assert_eq!(named(&rows, 1, &news), None, "no link of that port");
        rows.row_mut(old).expect("its row").open = true;
        assert!(rows.opened(new).is_some());
        assert_eq!(named(&rows, 0, &news), None, "the old one is over");
    }

    /// The number of a row passes over those that stand once the count came round. Turned red by two
    /// rows of one number.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_rows_number_is_no_standing_rows() {
        let mut rows = lent_rows(3, 3);
        let take = |rows: &mut PortRows<Vec<u8>>, port| {
            rows.take(
                0,
                SocketAddr::from(([192, 0, 2, 9], port)),
                None,
                Vec::new(),
            )
        };
        assert_eq!(take(&mut rows, 1), Some(0));
        rows.next_share = u32::MAX;
        assert_eq!(take(&mut rows, 2), Some(u32::MAX));
        assert_eq!(take(&mut rows, 3), Some(1), "0 stands");
    }

    /// A datagram for a peer the port took is queued while the peer's backlog has room, and kept
    /// only then: one whose backlog is full has nothing kept (`keep` not called), and a keep that
    /// holds nothing queues nothing. Turned red by a `PortRows::queue_at` that keeps past the
    /// backlog, or that counts a datagram it did not queue.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_is_kept_only_for_a_taken_peer_with_room_in_its_backlog() {
        let mut rows = lent_rows(1, PORT_PEER_BACKLOG + 1);
        let kept = core::cell::Cell::new(0);
        let keep = || {
            kept.set(kept.get() + 1);
            Some(b"d".to_vec())
        };
        let share = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
        let queued = |rows: &PortRows<Vec<u8>>| rows.row(share).map(|row| usize::from(row.queued));
        assert!(!rows.queue_at(0, false, || None));
        assert_eq!(
            queued(&rows),
            Some(1),
            "a keep that holds nothing queues nothing"
        );
        for _ in 1..PORT_PEER_BACKLOG {
            assert!(rows.queue_at(0, false, keep));
        }
        assert_eq!(queued(&rows), Some(PORT_PEER_BACKLOG));
        let before = kept.get();
        assert!(!rows.queue_at(0, false, keep), "the backlog is full");
        assert_eq!(kept.get(), before, "and nothing kept past it");
        assert_eq!(queued(&rows), Some(PORT_PEER_BACKLOG));
    }

    /// The rows of a stack's ports refuse a peer past those lent and a datagram past the queue's,
    /// and keep what they held. Turned red by a take or a queue that writes past the rows lent.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn lent_rows_refuse_a_peer_and_a_datagram_past_them() {
        let other = SocketAddr::from(([192, 0, 2, 9], 7447));
        let mut rows = lent_rows(1, 2);
        let share = rows.take(0, PEER, None, b"syn".to_vec()).expect("a row");
        assert_eq!(
            rows.take(0, other, None, b"theirs".to_vec()),
            None,
            "a peer past the rows"
        );
        assert!(rows.queue_at(0, false, || Some(b"two".to_vec())));
        assert!(
            !rows.queue_at(0, false, || Some(b"three".to_vec())),
            "a datagram past the rows"
        );
        assert_eq!(rows.row(share).map(|row| row.queued), Some(2));
    }

    /// The allocations each of three rounds makes in which a peer sends two datagrams that its
    /// port sorts and its link reads, after the peer's `InitSyn` was taken and read.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn rounds_made(port: &CellRc<UdpPort<Loop>>) -> [usize; 3] {
        use crate::table_tests::allocations;

        let mut buf = [0u8; 64];
        queued(&port.socket, SYN);
        let mut peer = UdpPort::take_fresh(port)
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
    /// slot goes back to the table as the link reads it. Turned red by a port that holds a datagram
    /// in memory of the heap.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_over_lent_memory_sorts_a_peers_datagrams_without_the_heap() {
        let (ports, table) = leaked_ports(1, 3, 64);
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let lent = shared(UdpPort::in_book(Loop::default(), &book).expect("a slot to read into"));
        assert_eq!(
            rounds_made(&lent),
            [0; 3],
            "a port over lent slots and rows costs the heap nothing"
        );
        assert_eq!(table.in_use(), 1, "only the slot the next read goes into");
    }

    /// The ports of one stack share the rows of its book and take no peer past them: a peer of the
    /// second port is not taken while the first port's peer holds the one row, its `InitSyn`
    /// counted as an overflow, and is taken once that peer's link goes. The CONTROL is a book of
    /// two peers, which takes the second.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn ports_share_their_rows_and_take_no_peer_past_them() {
        let (ports, _slots) = leaked_ports(1, 4, 64);
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let first = shared(UdpPort::in_book(Loop::default(), &book).expect("reads"));
        let second = shared(UdpPort::in_book(Loop::default(), &book).expect("reads"));
        let mut buf = [0u8; 64];

        queued(&first.socket, SYN);
        let mut peer = UdpPort::take_fresh(&first)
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

        let own = shared(lent_port(2, 5));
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
    /// it while it found a source or keeps it once it found none (`UdpPort::take_fresh`), by a
    /// held port that tells one or forgets it (`UdpPort::hold`), or by a share that answers another
    /// word than its port's.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_source_a_peers_read_took_is_held_fresh_until_the_listener_takes_it() {
        let port = shared(lent_port(2, 5));
        assert!(!port.holds_fresh(), "nothing sorted yet");
        queued(&port.socket, SYN);
        let mut peer = UdpPort::take_fresh(&port)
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
        port.hold(true);
        assert!(!port.holds_fresh(), "a held port asks for no take");
        assert!(!peer.holds_port_source(), "so its link waits for its own");
        port.hold(false);
        assert!(peer.holds_port_source(), "let go, the source is told again");
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_some());
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .is_none());
        assert!(!port.holds_fresh(), "the listener took it");
        assert!(!peer.holds_port_source(), "and the link tells of none");
    }

    /// Sources that wait for a held port leave its last room to the link already taken: that link
    /// reads its peer's datagram behind more `InitSyn`s than the port holds, and its share tells of
    /// a socket it may not have read to its end where its own backlog holds the room, and of none
    /// once it is read. A port let go of keeps a source in its last room for the listener, and sheds
    /// it as it is held again. CONTROL: sources alone hold all the room of a port with no link. Turned red
    /// by a source that keeps the last room of a held port (`PortRows::give_way`), one that gives way
    /// to no link or to a listener that takes it, a hold that sheds none (`UdpPort::hold`),
    /// and a share that takes a port with no room for one read to its end
    /// (`UdpPort::may_hold_for`).
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn waiting_sources_leave_a_taken_link_room_to_read() {
        const SLOTS: usize = 5;
        let source = |n: u8| SocketAddr::from(([192, 0, 2, 100 + n], 7447));
        let port = shared(lent_port(3 * SLOTS, SLOTS));
        queued(&port.socket, SYN);
        let mut peer = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the first peer");
        let mut buf = [0u8; 64];
        let syn = Ok(Some(Received::whole(SYN.len(), PEER)));
        assert_eq!(peer.try_recv(&mut buf), syn);
        assert!(
            !peer.may_hold_unread(false),
            "the socket is read to its end"
        );
        port.hold(true);
        for n in 0..2 * SLOTS as u8 {
            queued_at(&port.socket, SYN, source(n));
        }
        queued(&port.socket, SYN);
        assert_eq!(peer.try_recv(&mut buf), syn, "behind the sources");
        assert!(!peer.may_hold_unread(false));
        assert!(
            port.overflows() > 0,
            "CONTROL: more came than the port holds"
        );
        for _ in 0..SLOTS {
            queued(&port.socket, SYN);
        }
        port.pump(None).expect("the socket reads");
        assert_eq!(peer.try_recv(&mut buf), syn);
        port.pump(None).expect("the socket reads");
        assert!(peer.may_hold_unread(false), "the rest waits on the socket");
        for _ in 1..SLOTS {
            assert_eq!(peer.try_recv(&mut buf), syn);
        }
        assert_eq!(peer.try_recv(&mut buf), Ok(None));
        assert!(!peer.may_hold_unread(false));

        while UdpPort::take_fresh(&port)
            .expect("the port reads")
            .is_some()
        {}
        port.hold(false);
        let dropped = port.overflows();
        for n in 0..SLOTS as u8 {
            queued_at(&port.socket, SYN, source(n));
        }
        queued(&port.socket, SYN);
        assert_eq!(peer.try_recv(&mut buf), Ok(None), "the sources hold all");
        assert_eq!(port.overflows(), dropped, "none gives way to the listener");
        port.hold(true);
        assert_eq!(peer.try_recv(&mut buf), syn, "the last one gave way");

        let alone = shared(lent_port(3 * SLOTS, SLOTS));
        for n in 0..2 * SLOTS as u8 {
            queued_at(&alone.socket, SYN, source(n));
        }
        alone.pump(None).expect("the socket reads");
        assert_eq!(
            alone.overflows(),
            0,
            "CONTROL: the rest waits on the socket"
        );
        assert!(!alone.with_reads(|reads| alone.claims_room(reads, &mut None)));
    }

    /// A source that waits for a held port stays though the datagrams of a link taken before it fill
    /// the port beside it, whether they came before its `InitSyn` or after, and however often the
    /// port is held anew: the link reads them, which gives the room back, and the listener then takes
    /// the source with the one `InitSyn` it said. CONTROL: the port has no room left as it is held.
    /// Turned red by a source that gives way to a link with datagrams of its own to read
    /// (`PortRows::give_way`), as a source beside none does
    /// (`waiting_sources_leave_a_taken_link_room_to_read`).
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_source_stays_beside_the_datagrams_a_link_has_to_read() {
        const SLOTS: usize = 5;
        const DATA: usize = 2 * SLOTS;
        let source = SocketAddr::from(([192, 0, 2, 100], 7447));
        for before in [0, SLOTS - 2, DATA] {
            for held_first in [false, true] {
                let port = shared(lent_port(3, SLOTS));
                queued(&port.socket, SYN);
                let mut link = UdpPort::take_fresh(&port)
                    .expect("the socket reads")
                    .expect("the first peer");
                let mut buf = [0u8; 64];
                let syn = Ok(Some(Received::whole(SYN.len(), PEER)));
                assert_eq!(link.try_recv(&mut buf), syn);
                port.hold(held_first);
                for at in 0..=DATA {
                    if at == before {
                        queued_at(&port.socket, SYN, source);
                    } else {
                        queued(&port.socket, SYN);
                    }
                }
                port.pump(None).expect("the socket reads");
                assert!(
                    !port.with_reads(|reads| port.claims_room(reads, &mut None)),
                    "CONTROL: the port is full"
                );
                for _ in 0..3 {
                    port.hold(true);
                    port.hold(false);
                }
                port.hold(true);
                for read in 0..DATA {
                    assert_eq!(link.try_recv(&mut buf), syn, "datagram {read} of the link");
                }
                assert_eq!(link.try_recv(&mut buf), Ok(None));
                port.hold(false);
                let mut taken = UdpPort::take_fresh(&port)
                    .expect("the socket reads")
                    .unwrap_or_else(|| panic!("the source, {before} before it, {held_first}"));
                assert_eq!(
                    taken.try_recv(&mut buf),
                    Ok(Some(Received::whole(SYN.len(), source)))
                );
                assert_eq!(port.overflows(), 0, "nothing was let go of");
            }
        }
    }

    /// A silent peer's link is told silent though another's datagrams never leave the port room to
    /// read its socket to the end: once the port read on past what the socket held as it was first
    /// asked, by the buffer the socket says it has, and not before. Nobody reading, as while the busy
    /// link's program keeps it, nothing is known however often it is asked, and the first look at a
    /// socket read to its end tells it. A datagram of the peer's that came last into a full buffer is
    /// still told, one far past the default included, and begins the count anew. Turned red by a look
    /// that counts none of the reads, or takes the looks for them, or holds every socket to one
    /// buffer (`PortRows::may_wait_for`), and a count that goes on past the peer's datagram
    /// (`PortRows::queue_at`).
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_silent_peer_is_told_silent_beside_one_that_fills_the_port() {
        const SLOTS: usize = 5;
        const LARGE: [u8; 1_000] = [7; 1_000];
        for bytes in [16 * 1_024, ReceiveRoom::UNTOLD.bytes, 1_024 * 1_024] {
            let room = ReceiveRoom { bytes, beside: 576 };
            let (ports, _slots) = leaked_ports(3, SLOTS, LARGE.len());
            let port = shared(
                UdpPort::new(
                    Loop::from(LoopState {
                        room: Some(room),
                        ..LoopState::default()
                    }),
                    ports,
                )
                .expect("a slot to read into"),
            );
            let mut buf = [0u8; LARGE.len()];
            let mut taken = |from: Sender| {
                queued_from(&port.socket, SYN, from);
                let mut peer = UdpPort::take_fresh(&port)
                    .expect("the socket reads")
                    .expect("its share");
                assert!(peer.try_recv(&mut buf).expect("the socket reads").is_some());
                peer
            };
            let mut busy = taken(Sender::Stranger);
            let mut silent = taken(Sender::Peer);
            assert!(
                !silent.may_hold_unread(true),
                "CONTROL: no buffer is asked of the link"
            );
            let reads = usize::try_from(room.most() / room.charge(LARGE.len())).expect("a count");
            // The port full, and the host's buffer with it: the busy peer's, then the silent one's
            // last.
            for _ in 0..=SLOTS {
                queued_from(&port.socket, &LARGE, Sender::Stranger);
            }
            for _ in 0..2 * reads {
                assert!(silent.may_hold_unread(false), "nobody reads the port");
            }
            while port.socket.inbound.borrow().len() < reads {
                queued_from(&port.socket, &LARGE, Sender::Stranger);
            }
            queued(&port.socket, SYN);
            let mut read = |peer: &mut PortPeer<Loop>| {
                peer.try_recv(&mut buf).expect("the socket reads").is_some()
            };
            while !port.with_book(|book| match book.rows.route(port.id, PEER, Message::Data) {
                Route::Row(at) => book.rows.peers[at].queued > 0,
                _ => false,
            }) {
                assert!(silent.may_hold_unread(false), "its own waits, {bytes}");
                queued_from(&port.socket, &LARGE, Sender::Stranger);
                assert!(read(&mut busy));
            }
            assert!(silent.may_hold_unread(false), "its own is sorted");
            assert!(read(&mut silent));
            // Told anew from here, and nothing of the silent peer's comes.
            for past in 0..=reads + 1 {
                assert_eq!(
                    silent.may_hold_unread(false),
                    past <= reads,
                    "{past} read of {bytes}"
                );
                assert!(
                    !port.with_reads(|reads| port.claims_room(reads, &mut None)),
                    "CONTROL: full"
                );
                queued_from(&port.socket, &LARGE, Sender::Stranger);
                assert!(read(&mut busy));
            }
            while read(&mut busy) {}
            assert!(!silent.may_hold_unread(false), "read to its end");
            for _ in 0..=SLOTS {
                queued_from(&port.socket, &LARGE, Sender::Stranger);
            }
            assert!(
                silent.may_hold_unread(false),
                "asked anew, none was read since"
            );
        }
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
        let port = shared(lent_port(2, 5));
        let take = |from| {
            queued_at(&port.socket, SYN, from);
            UdpPort::take_fresh(&port)
                .expect("the socket reads")
                .expect("the share of the source")
        };
        let mut peer = take(PEER);
        let mut stranger = take(STRANGER);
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
        ) -> crate::stream_link::StreamFlow<crate::erased_socket::OneDatagram<LinkSocket<Loop>>>
        {
            crate::stream_link::StreamFlow::initiator_with_buffers(
                socket,
                PEER,
                64,
                TxRegion::heap(2, 32),
            )
            .expect("the place holds the socket's type")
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
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let port = shared(UdpPort::in_book(armable(), &book).expect("a slot to read into"));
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

    /// What the platform's socket says of a refused datagram is said through a link socket of
    /// either kind (`LinkSocket`): one with no room or too long is lost alone and the next goes,
    /// and only a failed send ends the writer, for why the socket's own layer says. Turned red by a
    /// `LinkSocket` whose `lost_datagram` or `unsealed_cause_of` is not its socket's.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_refused_datagram_is_lost_alone_through_a_link_socket_of_either_kind() {
        fn refused(
            link: &crate::stream_link::StreamFlow<
                crate::erased_socket::OneDatagram<LinkSocket<Loop>>,
            >,
            platform: &Loop,
        ) {
            let mut said = Vec::new();
            for why in [
                None,
                Some(Refused::Full),
                Some(Refused::TooLong),
                Some(Refused::Filtered),
            ] {
                platform.refusing.set(why);
                said.push(link.send_blocking(b"put", Reliability::Reliable));
            }
            platform.refusing.set(None);
            said.push(link.send_blocking(b"after", Reliability::Reliable));
            platform.refusing.set(Some(Refused::Failed));
            said.push(link.send_blocking(b"failed", Reliability::Reliable));
            assert_eq!(
                said,
                [
                    LinkSendOutcome::Sent,
                    LinkSendOutcome::Dropped(LinkDropCause::NoRoom),
                    LinkSendOutcome::Dropped(LinkDropCause::Oversize),
                    LinkSendOutcome::Dropped(LinkDropCause::Refused),
                    LinkSendOutcome::Sent,
                    LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
                ]
            );
            assert_eq!(link.lost(), Some(SEND_ENDED), "the link ended");
        }
        fn link(
            socket: LinkSocket<Loop>,
        ) -> crate::stream_link::StreamFlow<crate::erased_socket::OneDatagram<LinkSocket<Loop>>>
        {
            crate::stream_link::StreamFlow::initiator_with_buffers(
                socket,
                PEER,
                64,
                TxRegion::heap(2, 32),
            )
            .expect("the place holds the socket's type")
        }

        let own = link(LinkSocket::Own(Loop::default()));
        let LinkSocket::Own(platform) = own.held::<LinkSocket<Loop>>() else {
            panic!("an own socket");
        };
        refused(&own, platform);

        let (ports, _slots) = leaked_ports(1, 4, 64);
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let port = shared(UdpPort::in_book(Loop::default(), &book).expect("a slot to read into"));
        queued(&port.socket, SYN);
        let share = UdpPort::take_fresh(&port)
            .expect("the socket reads")
            .expect("the share of the peer whose InitSyn came");
        refused(&link(LinkSocket::Port(share)), &port.socket);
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
        let own = lending_link(LinkSocket::Own(socket));
        assert_eq!(own.link_rx_capacity(), LENT);
        let mut lent = None;
        assert!(own.recv_with(&mut |bytes| lent = Some((bytes.as_ptr(), bytes.to_vec()))));
        assert_eq!(
            lent,
            Some((queued_at, b"own".to_vec())),
            "a socket of its own lends the bytes where it queued them"
        );

        let (ports, _slots) = leaked_ports(1, 4, 64);
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let port = shared(
            UdpPort::<Lending, OneTask>::in_book(Lending::default(), &book)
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
        let shared_link = lending_link(LinkSocket::Port(share));
        assert_eq!(shared_link.link_rx_capacity(), LENT);
        assert!(shared_link.recv_after(|_| AfterUnit::Keep));
        assert_eq!(
            received(&shared_link).as_deref(),
            Some(SYN),
            "a kept datagram is lent again first"
        );
        assert_eq!(received(&shared_link).as_deref(), Some(&b"put"[..]));
        assert_eq!(received(&shared_link), None);
        assert!(shared_link.error().is_none());
        assert_eq!(port.overflows(), 0);
    }

    /// A link that dialled [`PEER`] over a link socket whose platform socket lends.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn lending_link(
        socket: LinkSocket<Lending>,
    ) -> crate::stream_link::StreamFlow<crate::erased_socket::OneDatagram<LinkSocket<Lending>>>
    {
        crate::stream_link::StreamFlow::initiator_in(
            socket,
            PEER,
            RxRegion::absent(),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type")
    }

    /// The datagram a share's session holds keeps its slot and its row of the port's queue, so a
    /// read of the port meanwhile takes no datagram into them: the next waits on the socket until
    /// the unit is over, and each is read in the order it came. Turned red by a share that takes a
    /// datagram off its queue as it hands it (`PortPeer::lend_recv`), whose slot the read then
    /// writes over.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_a_shares_session_holds_keeps_its_place_in_the_port() {
        let (ports, _slots) = leaked_ports(1, 3, 64);
        let book = shared_book::<OneTask>(ports).expect("the heap has room");
        let port = shared(
            UdpPort::<Lending, OneTask>::in_book(Lending::default(), &book)
                .expect("a slot to read into"),
        );
        let put = |bytes: &[u8]| {
            let mut queue = port.socket.inbound.borrow_mut();
            queue.push_back((bytes.to_vec(), PEER));
        };
        put(SYN);
        put(b"one");
        let share = UdpPort::take_fresh(&port)
            .expect("the socket lends")
            .expect("the share of the peer whose InitSyn came");
        let link = lending_link(LinkSocket::Port(share));
        let unit = link.next_unit().expect("the InitSyn");
        put(b"two");
        assert!(UdpPort::take_fresh(&port)
            .expect("the socket lends")
            .is_none());
        assert_eq!(
            port.socket.inbound.borrow().len(),
            1,
            "no slot is free while the unit is held"
        );
        // SAFETY: the link stands, and the unit is over below.
        assert_eq!(unsafe { unit.bytes() }, SYN);
        link.unit_over(unit, AfterUnit::Passed);
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(port.overflows(), 0, "nothing was dropped");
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
                ends_fit_within(None, proto, || widest_v6, widest_v6),
                "no bound"
            );
            let short = Some(LONGEST_IP_LOCATOR_LEN - 1);
            assert!(
                ends_fit_within(short, proto, || widest_v4, widest_v4),
                "every IPv4 link"
            );
            assert!(ends_fit_within(short, proto, || short_v6, short_v6));
            assert!(!ends_fit_within(short, proto, || widest_v4, widest_v6));
            assert!(!ends_fit_within(short, proto, || widest_v6, widest_v4));
            assert!(ends_fit_within(
                Some(LONGEST_IP_LOCATOR_LEN),
                proto,
                || unreachable!("a bound that holds every end measures none"),
                widest_v6
            ));
            let fits = wz_session_core::link::LinkEndpoints::BOUND
                .is_none_or(|bound| LONGEST_IP_LOCATOR_LEN <= bound);
            assert!(ends_fit(proto, || widest_v4, widest_v4), "every IPv4 link");
            assert_eq!(ends_fit(proto, || widest_v4, widest_v6), fits);
            assert_eq!(ends_fit(proto, || widest_v6, widest_v4), fits);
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

    /// A dial binds its socket out of the NIC its endpoint names, on a stack that binds one there,
    /// and where it names none as `dial_bind` says; a stack that binds no socket to a NIC refuses
    /// the dial as a link it does not carry, and a NIC the stack cannot bind out of is the stack's
    /// refusal of the bind, tried again as a socket it had none of. Turned red by a dial that binds
    /// anywhere for an endpoint that names a NIC, or reads a NIC of one that names none.
    #[test]
    fn a_dial_binds_out_of_the_nic_its_endpoint_names_or_is_refused() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let node = IpAddr::from([10, 0, 0, 2]);
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        assert_eq!(
            endpoint_interface("udp/10.0.0.1:7447#tout=5;iface=lo"),
            Some("lo")
        );
        assert_eq!(endpoint_interface("udp/10.0.0.1:7447#tout=5"), None);
        assert_eq!(endpoint_interface(""), None);
        let plain = dial_socket::<Loop>(
            &(),
            node,
            peer,
            "udp/10.0.0.1:7447",
            UdpInterfaceBind::Address,
        )
        .expect("CONTROL");
        assert_eq!(plain.local(), LOCAL, "CONTROL");
        let out_of_lo = dial_socket::<Loop>(
            &(),
            node,
            peer,
            "udp/10.0.0.1:7447#iface=lo",
            UdpInterfaceBind::Address,
        )
        .expect("lo");
        assert_eq!(out_of_lo.local(), SocketAddr::from(([127, 0, 0, 1], 0)));
        assert_eq!(
            dial_socket::<Loop>(
                &(),
                node,
                peer,
                "udp/10.0.0.1:7447#iface=eth9",
                UdpInterfaceBind::Address
            )
            .err(),
            Some(LinkOpenError::Exhausted.told_by(|| LinkCause::UNSTATED))
        );
        assert_eq!(
            dial_socket::<Lending>(
                &(),
                node,
                peer,
                "udp/10.0.0.1:7447#iface=lo",
                UdpInterfaceBind::Address
            )
            .err(),
            Some(LinkOpenError::Unsupported)
        );
        assert!(
            dial_socket::<Lending>(
                &(),
                node,
                peer,
                "udp/10.0.0.1:7447",
                UdpInterfaceBind::Address
            )
            .is_ok(),
            "CONTROL"
        );
    }

    /// Under `device`, as zenoh's UDP link, a dial whose endpoint names a NIC binds its socket
    /// where one that names none binds and then to the NIC itself, never out of the NIC's
    /// address; a NIC the stack cannot bind to is its refusal, tried again; a stack that binds no
    /// socket to a device passes the name over, as zenoh does on such a system. The CONTROL is
    /// the dial that names none, bound to no device. Turned red by a `device` dial bound out of
    /// the NIC's address, one bound to no device, or one refused over a stack that has none.
    #[test]
    fn a_device_dial_binds_its_socket_to_the_nic_itself() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let node = IpAddr::from([10, 0, 0, 2]);
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        let device = UdpInterfaceBind::Device;
        let plain =
            dial_socket::<Loop>(&(), node, peer, "udp/10.0.0.1:7447", device).expect("CONTROL");
        assert!(!plain.on_device.get(), "CONTROL");
        let on_lo =
            dial_socket::<Loop>(&(), node, peer, "udp/10.0.0.1:7447#iface=lo", device).expect("lo");
        assert!(on_lo.on_device.get());
        assert_eq!(on_lo.local(), LOCAL, "bound as a dial that names none");
        assert_eq!(
            dial_socket::<Loop>(&(), node, peer, "udp/10.0.0.1:7447#iface=eth9", device).err(),
            Some(LinkOpenError::Exhausted.told_by(|| LinkCause::UNSTATED))
        );
        assert!(
            dial_socket::<Lending>(&(), node, peer, "udp/10.0.0.1:7447#iface=lo", device).is_ok(),
            "a stack with no device passes the name over"
        );
    }

    /// A listener's socket is bound to the NIC its endpoint names under `device`, as zenoh's
    /// listener, and bound as one that names none under `address`, as zenoh-pico's listen reads no
    /// NIC; a NIC the stack cannot bind to is its refusal. Turned red by a listener bound to a
    /// device under `address`, or to none under `device`.
    #[test]
    fn a_listener_binds_to_the_nic_its_endpoint_names_under_device_alone() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let at = SocketAddr::from(([0, 0, 0, 0], 7447));
        let named = "udp/0.0.0.0:7447#iface=lo";
        let device = listen_socket::<Loop>(&(), at, named, UdpInterfaceBind::Device).expect("lo");
        assert!(device.on_device.get());
        let address =
            listen_socket::<Loop>(&(), at, named, UdpInterfaceBind::Address).expect("address");
        assert!(!address.on_device.get());
        let plain = listen_socket::<Loop>(&(), at, "udp/0.0.0.0:7447", UdpInterfaceBind::Device)
            .expect("CONTROL");
        assert!(!plain.on_device.get(), "CONTROL");
        assert_eq!(
            listen_socket::<Loop>(
                &(),
                at,
                "udp/0.0.0.0:7447#iface=eth9",
                UdpInterfaceBind::Device
            )
            .err(),
            Some(LinkOpenError::Exhausted)
        );
    }

    /// A socket of a stack whose zenoh-pico port passes over the NIC a dial names: bound where it
    /// is asked to be, and answering nothing.
    struct Passing(SocketAddr);

    impl DatagramSocket for Passing {
        type Error = Refused;
        type Carried = crate::erased_socket::Present;

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;

        type Net = ();

        const PASSES_OVER_INTERFACE: bool = true;

        fn bind(_net: &(), at: SocketAddr) -> Result<Self, Refused> {
            Ok(Self(at))
        }

        // Never asked: the stack passes the NIC over.
        fn bind_on_interface(
            _net: &(),
            _at: SocketAddr,
            _iface: &str,
        ) -> Option<Result<Self, Refused>> {
            Some(Err(Refused::Failed))
        }

        fn local(&self) -> SocketAddr {
            self.0
        }

        fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), Refused> {
            Ok(())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn times_out(&self) -> bool {
            false
        }

        fn recv_waiting_by(
            &self,
            _right: ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            Ok(None)
        }

        fn try_recv_by(
            &self,
            _right: ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            Ok(None)
        }

        fn lost_cause_of(_: &Refused) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &Refused) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    /// A dial over a stack whose zenoh-pico port passes over the NIC an endpoint names binds where
    /// a dial that names none binds, an absent NIC as well as a present one, as pico's open on
    /// that stack dials unbound. Turned red by a dial that asks such a stack to bind out of the NIC
    /// (refused here), or refuses the dial.
    #[test]
    fn a_dial_over_a_stack_that_passes_over_the_nic_binds_as_one_that_names_none() {
        let node = IpAddr::from([10, 0, 0, 2]);
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        let unnamed = dial_socket::<Passing>(
            &(),
            node,
            peer,
            "udp/10.0.0.1:7447",
            UdpInterfaceBind::Address,
        )
        .expect("CONTROL")
        .local();
        assert_eq!(unnamed, dial_bind(node, peer), "CONTROL");
        for endpoint in [
            "udp/10.0.0.1:7447#iface=lo",
            "udp/10.0.0.1:7447#iface=wz-no-such-if0;tout=5",
        ] {
            let bound =
                dial_socket::<Passing>(&(), node, peer, endpoint, UdpInterfaceBind::Address)
                    .expect(endpoint);
            assert_eq!(bound.local(), unnamed, "{endpoint}");
        }
    }

    /// A place a test's link over the loop socket is made in. Every test of such a link runs over
    /// each of four (`over_each_place!`): one that composes the loop with another socket and one
    /// that names the loop's type alone, each over a loop whose dial connects its socket and one
    /// whose dial does not, as a link reads whether its socket's dial connects only where its place
    /// names one datagram type (`PlacedSockets::DATAGRAM`).
    trait LoopPlace: PlacedSockets {
        /// The loop socket the place holds.
        type Socket: DatagramSocket<Error = Refused>
            + core::ops::Deref<Target = LoopState>
            + From<LoopState>
            + Default
            + 'static;

        /// Whether a dialled link over the place takes what its socket hands it unjudged: where
        /// the place names one datagram type, whose dial connects.
        const TRUSTS_A_DIAL: bool;
    }

    impl<const CONNECTS: bool, B: PlacedSockets> LoopPlace
        for crate::erased_socket::OneOf<crate::erased_socket::OneDatagram<LoopOf<CONNECTS>>, B>
    {
        type Socket = LoopOf<CONNECTS>;

        const TRUSTS_A_DIAL: bool = false;
    }

    impl<const CONNECTS: bool, S, T, Q> LoopPlace
        for crate::erased_socket::StackSockets<LoopOf<CONNECTS>, S, T, Q>
    where
        S: crate::stream_link::StreamSocket + 'static,
        T: crate::stream_link::StreamSocket + 'static,
        Q: DatagramSocket + 'static,
    {
        type Socket = LoopOf<CONNECTS>;

        // A place that carries a sealed datagram socket beside the loop names no one type.
        const TRUSTS_A_DIAL: bool = CONNECTS && !<Q::Carried as crate::erased_socket::Carry>::IS;
    }

    /// The link the tests make in the place `P`.
    type LinkIn<P> = crate::stream_link::StreamFlow<P>;

    /// The tests of the body `$body`, a function generic over a [`LoopPlace`], in a module of its
    /// name: one for each place a link over the loop socket is made in.
    macro_rules! over_each_place {
        ($body:ident) => {
            mod $body {
                #[test]
                fn composed() {
                    super::$body::<super::Tested>();
                }

                #[test]
                fn composed_connecting() {
                    super::$body::<
                        crate::erased_socket::OneOf<
                            crate::erased_socket::OneDatagram<super::ConnectingLoop>,
                            crate::erased_socket::OneDatagram<super::Lending>,
                        >,
                    >();
                }

                #[test]
                fn one_type() {
                    super::$body::<crate::erased_socket::OneDatagram<super::Loop>>();
                }

                #[test]
                fn one_type_connecting() {
                    super::$body::<crate::erased_socket::OneDatagram<super::ConnectingLoop>>();
                }
            }
        };
    }

    /// A dial over a stack whose sockets connect connects its socket to the peer it dials, and a
    /// connect the stack refuses refuses the dial as a failed bind is refused, tried again; a dial
    /// over a stack that does not connect (the CONTROL) asks no connect. Turned red by a dial that
    /// leaves the socket unconnected, connects it to another end, or hands up a socket whose
    /// connect failed.
    #[test]
    fn a_dial_over_a_stack_that_connects_connects_its_socket_to_the_peer() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let node = IpAddr::from([10, 0, 0, 2]);
        let address = UdpInterfaceBind::Address;
        let connected =
            dial_socket::<ConnectingLoop>(&(), node, PEER, "udp/10.0.0.1:7447", address)
                .expect("connected");
        assert_eq!(connected.connected.get(), Some(PEER));
        assert_eq!(connected.local(), LOCAL);
        let unconnected =
            dial_socket::<Loop>(&(), node, PEER, "udp/10.0.0.1:7447", address).expect("CONTROL");
        assert_eq!(unconnected.connected.get(), None, "CONTROL");
        let refused = ConnectingLoop::from(LoopState {
            refuses_connect: true,
            ..LoopState::default()
        });
        assert_eq!(
            refused.connect(PEER).err(),
            Some(Refused::Failed),
            "the refusal the dial meets"
        );
        assert_eq!(
            bind_refused::<ConnectingLoop>(Refused::Failed),
            LinkOpenError::Exhausted
        );
    }

    /// A dialled link takes what its socket hands it unjudged, whatever source it names, and counts
    /// no stray, where its place names one socket type whose dial connects, as the stack has
    /// dropped every other source; over any other place, a composed one whose loop connects among
    /// them, the link passes over the stranger's datagram and counts it. Each datagram is handed
    /// past the stack's own drop ([`handed`]). Turned red by a link over a connected socket of one
    /// type that still judges a source, or by one over any other place that does not.
    fn a_dialled_link_judges_no_source_where_its_one_socket_type_connects<P: LoopPlace>() {
        let link = driver::<P>(LoopState::default());
        handed(link.looped(), b"stray", STRANGER);
        handed(link.looped(), b"peer", PEER);
        let first: &[u8] = if P::TRUSTS_A_DIAL { b"stray" } else { b"peer" };
        assert_eq!(received(&link).as_deref(), Some(first));
        assert_eq!(link.foreign().strays, u32::from(!P::TRUSTS_A_DIAL));
    }
    over_each_place!(a_dialled_link_judges_no_source_where_its_one_socket_type_connects);

    /// A datagram the test queues for the driver to receive: its bytes and its source.
    type Datagram = (Vec<u8>, SocketAddr);
    /// A datagram the driver sent: where it went and its bytes.
    type Sent = (SocketAddr, Vec<u8>);

    /// A socket that is two queues: what the test queues for the driver to receive, and what the
    /// driver sent. The datagram a `recv_waiting` takes is the same one `try_recv` would, so the
    /// driver's two receive paths are told apart by which method was called. Of a stack whose dial
    /// connects its socket to the peer where `CONNECTS` says so ([`DatagramSocket::CONNECTS`]):
    /// once connected, it is handed that peer's datagrams alone ([`queued_at`]).
    #[derive(Default)]
    struct LoopOf<const CONNECTS: bool>(Box<LoopState>);

    /// The loop of a stack whose dial does not connect its socket.
    type Loop = LoopOf<false>;

    /// A `udp/` dial and a `udp/` port size their sockets as their endpoint states, the dial's before
    /// it connects; an endpoint that states no buffer (the CONTROL) sizes none, and a stack that sizes
    /// no socket, a size the platform refuses and one that is no number refuse the link for good.
    /// Turned red by a dial or a port that drops the buffers (`size_socket`), or opens a link whose
    /// buffers it could not give.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_udp_link_sizes_its_socket_as_its_endpoint_says() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let node = IpAddr::from([10, 0, 0, 2]);
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        let by = UdpInterfaceBind::Address;
        let dial = |config: &str| {
            let endpoint = alloc::format!("udp/10.0.0.1:7447{config}");
            dial_socket::<ConnectingLoop>(&(), node, peer, &endpoint, by)
        };
        assert_eq!(dial("").expect("CONTROL").sized.get(), None, "CONTROL");
        assert_eq!(dial("#tout=5").expect("CONTROL").sized.get(), None);
        let near = dial("#so_rcvbuf=65536").expect("a dial");
        let wide = StreamBuffers {
            send: None,
            receive: Some(65_536),
        };
        assert_eq!(near.sized.get(), Some((wide, false)), "before it connects");
        assert_eq!(near.connected.get(), Some(peer), "CONTROL: it did connect");
        for config in ["#so_rcvbuf=2097152", "#so_rcvbuf=big"] {
            assert_eq!(
                dial(config).err(),
                Some(LinkOpenError::Unsupported),
                "{config}"
            );
        }
        let at = SocketAddr::from(([0, 0, 0, 0], 7447));
        let text = "udp/0.0.0.0:7447#so_sndbuf=8192;so_rcvbuf=65536";
        let port = listen_socket::<Loop>(&(), at, text, by).expect("a listener");
        let both = StreamBuffers {
            send: Some(8_192),
            ..wide
        };
        assert_eq!(port.sized.get(), Some((both, false)));
        assert_eq!(
            listen_socket::<Lending>(&(), at, text, by).err(),
            Some(LinkOpenError::Unsupported),
            "a stack that sizes no socket"
        );
    }

    /// A `udp/` dial binds its socket to the address its endpoint names in place of the node's own,
    /// whatever `udp-interface-bind` says, and both ends mark their packets as theirs states; a
    /// family with no option for the mark goes on unmarked, and a mark the stack refuses, a stack
    /// that marks nothing, an address of the other family and a NIC beside an address refuse the
    /// link for good. A listener binds where it listens whatever address its endpoint names. Turned
    /// red by a dial bound at `dial_bind`'s address, a mark set at one end alone, or a refusal
    /// dropped.
    #[cfg(feature = "link-socket-place")]
    #[test]
    fn a_udp_link_is_placed_where_its_endpoint_says() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let node = IpAddr::from([10, 0, 0, 2]);
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        let dial = |config: &str| {
            let endpoint = alloc::format!("udp/10.0.0.1:7447{config}");
            dial_socket::<Loop>(&(), node, peer, &endpoint, UdpInterfaceBind::Device)
        };
        let plain = dial("").expect("CONTROL");
        assert_eq!(plain.bound, Some(SocketAddr::new(node, 0)), "CONTROL");
        assert_eq!(plain.marked.get(), None, "CONTROL");
        let placed = dial("#bind=10.0.0.9:7000;dscp=0x10|8").expect("a dial");
        assert_eq!(placed.bound, Some(SocketAddr::from(([10, 0, 0, 9], 7000))));
        assert_eq!(placed.marked.get(), Some(0x18));
        for config in [
            "#iface=lo;bind=10.0.0.9:0",
            "#bind=[::1]:0",
            "#bind=10.0.0.9",
            "#dscp=256",
        ] {
            assert_eq!(
                dial(config).err(),
                Some(LinkOpenError::Unsupported),
                "{config}"
            );
        }
        // The loop resolves no name.
        assert_eq!(
            dial("#bind=host.example:0").err(),
            Some(LinkOpenError::Refused)
        );
        assert_eq!(
            dial_socket::<Lending>(
                &(),
                node,
                peer,
                "udp/10.0.0.1:7447#dscp=8",
                UdpInterfaceBind::Device
            )
            .err(),
            Some(LinkOpenError::Unsupported),
            "a stack that marks no socket"
        );
        let v6 = SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 7447));
        let unmarked = dial_socket::<Loop>(
            &(),
            node,
            v6,
            "udp/[::1]:7447#dscp=8",
            UdpInterfaceBind::Device,
        )
        .expect("a family that is not marked");
        assert_eq!(unmarked.marked.get(), None);
        let at = SocketAddr::from(([0, 0, 0, 0], 7447));
        let port = listen_socket::<Loop>(
            &(),
            at,
            "udp/0.0.0.0:7447#iface=lo;bind=10.0.0.9:1;dscp=8",
            UdpInterfaceBind::Device,
        )
        .expect("a listener");
        assert_eq!(port.bound, Some(at));
        assert_eq!(port.marked.get(), Some(8));
        assert!(port.on_device.get());
    }

    /// The socket of a connection protocol of the host's own is bound where it is asked, to the
    /// device its place names and with its mark. Turned red by a key of the three passed over
    /// (`placed_socket`).
    #[cfg(feature = "link-socket-place")]
    #[test]
    fn a_placed_socket_is_on_its_device_with_its_mark() {
        use wz_session_core::transport_refusal::LinkOpenError;
        let at = SocketAddr::from(([0, 0, 0, 0], 7447));
        let none = placed_socket::<Loop>(&(), at, &SocketPlace::NONE).expect("CONTROL");
        assert_eq!((none.bound, none.marked.get()), (Some(at), None), "CONTROL");
        assert!(!none.on_device.get(), "CONTROL");
        let resolve = <Loop as DatagramSocket>::resolve;
        let placed = |endpoint| {
            SocketPlace::listened(endpoint, resolve)
                .and_then(|place| placed_socket::<Loop>(&(), at, &place))
        };
        let socket = placed("tcp/0.0.0.0:7447#iface=lo;dscp=8").expect("a socket");
        assert_eq!((socket.bound, socket.marked.get()), (Some(at), Some(8)));
        assert!(socket.on_device.get());
        assert_eq!(
            placed("tcp/0.0.0.0:7447#iface=eth9").err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(
            placed("tcp/0.0.0.0:7447#dscp=256").err(),
            Some(LinkOpenError::Unsupported)
        );
    }

    /// The loop of a stack whose dial connects its socket to the peer it dials.
    type ConnectingLoop = LoopOf<true>;

    /// What a [`Loop`] holds, boxed so the socket fits the words a link holds its socket in.
    #[derive(Default)]
    struct LoopState {
        inbound: core::cell::RefCell<VecDeque<Datagram>>,
        sent: core::cell::RefCell<Vec<Sent>>,
        waits: Cell<u32>,
        waiting_reads: Cell<u32>,
        /// The receives with no wait that found nothing.
        empty_reads: Cell<u32>,
        /// Whether the socket names what its link's owner waits on (`input_wait`).
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        named: bool,
        timeouts: bool,
        /// Whether `set_receive_timeout` takes a value, and the values it was asked to take.
        can_arm: bool,
        arms: core::cell::RefCell<Vec<c_int>>,
        /// The address the socket names as its own; `None` is [`LOCAL`].
        local: Option<SocketAddr>,
        /// The address its host reaches a peer from now (`local_toward`); `None` is its own.
        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        toward: Cell<Option<SocketAddr>>,
        /// The address the datagrams it is handed were sent to, and whether it was asked to tell it
        /// (`tell_destinations`).
        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        reached: Cell<Option<IpAddr>>,
        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        asked: Cell<bool>,
        /// The address each datagram was sent from, of those told one (`send_from`).
        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        sources: core::cell::RefCell<Vec<IpAddr>>,
        /// Whether the socket was bound to the loopback device (`bind_to_device`).
        on_device: Cell<bool>,
        /// What the socket says its receive buffer holds; `None` is a host that does not say.
        room: Option<ReceiveRoom>,
        /// The address the socket was bound to, and the mark its packets carry (`mark_packets`).
        #[cfg(feature = "link-socket-place")]
        bound: Option<SocketAddr>,
        #[cfg(feature = "link-socket-place")]
        marked: Cell<Option<u32>>,
        /// The buffers the socket was given (`size_buffers`), and whether it had a peer by then.
        #[cfg(feature = "stream-socket-buffers")]
        sized: Cell<Option<(StreamBuffers, bool)>>,
        /// The peer a dial connected the socket to (`ConnectingLoop`), and whether it refuses to.
        connected: Cell<Option<SocketAddr>>,
        refuses_connect: bool,
        /// The datagrams of another source than the peer the socket is connected to, which its
        /// stack dropped before any link could read them.
        dropped: Cell<u32>,
        /// What every send is refused with while set.
        refusing: Cell<Option<Refused>>,
        /// Whether the socket holds its caller (`hold_for`), and each hold it was asked for.
        #[cfg(feature = "fragment-pacing")]
        can_hold: bool,
        #[cfg(feature = "fragment-pacing")]
        holds: core::cell::RefCell<Vec<u64>>,
        /// How many microseconds into a wait for its room (`wait_to_send`) the socket has some
        /// again, `None` for never, and each wait it was asked for.
        #[cfg(any(wz_sends_wait, feature = "fragment-pacing"))]
        drains_after_us: Cell<Option<u64>>,
        #[cfg(any(wz_sends_wait, feature = "fragment-pacing"))]
        room_waits: core::cell::RefCell<Vec<u64>>,
        /// Whether the room a wait answers is none the send after it finds.
        #[cfg(wz_sends_wait)]
        room_is_gone: Cell<bool>,
    }

    impl<const CONNECTS: bool> From<LoopState> for LoopOf<CONNECTS> {
        fn from(state: LoopState) -> Self {
            Self(Box::new(state))
        }
    }

    impl<const CONNECTS: bool> core::ops::Deref for LoopOf<CONNECTS> {
        type Target = LoopState;

        fn deref(&self) -> &LoopState {
            &self.0
        }
    }

    /// Why a link over the test socket ends whose send failed: the number the socket's own layer
    /// gives, in a build that holds sockets with one.
    const SEND_ENDED: LostCause = if cfg!(feature = "dtls") {
        LostCause::Stated(wz_session_core::link::LinkCause::new(
            wz_session_core::link::LinkCauseKind::Secure,
            -7,
        ))
    } else {
        LostCause::OsError(0)
    };

    /// Why the test socket refused a call: a send it had no room for at that moment
    /// (`Full`), a datagram longer than it sends (`TooLong`), one its host lets through no more
    /// than that once (`Filtered`), or any other call it failed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Refused {
        Failed,
        Full,
        TooLong,
        Filtered,
    }

    /// The test's loop socket a link over it holds.
    trait Looped {
        fn looped(&self) -> &LoopState;
    }

    impl<P: LoopPlace> Looped for crate::stream_link::StreamFlow<P> {
        fn looped(&self) -> &LoopState {
            self.held::<P::Socket>()
        }
    }

    impl<const CONNECTS: bool> LoopOf<CONNECTS> {
        fn take(&self, buf: &mut [u8]) -> Option<Received> {
            let (bytes, from) = self.inbound.borrow_mut().pop_front()?;
            let got = Received::copied(bytes.len(), buf.len(), from);
            buf[..got.len].copy_from_slice(&bytes[..got.len]);
            #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
            let got = got.sent_to(Destination::told(
                self.reached.get().filter(|_| self.asked.get()),
            ));
            Some(got)
        }
    }

    impl<const CONNECTS: bool> DatagramSocket for LoopOf<CONNECTS> {
        type Error = Refused;
        type Carried = crate::erased_socket::Present;

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;

        type Net = ();

        const CONNECTS: bool = CONNECTS;

        fn bind(_net: &(), at: SocketAddr) -> Result<Self, Refused> {
            let _ = at;
            Ok(Self::from(LoopState {
                #[cfg(feature = "link-socket-place")]
                bound: Some(at),
                ..LoopState::default()
            }))
        }

        // The test's host has no buffer of more than a mebibyte, and refuses one.
        #[cfg(feature = "stream-socket-buffers")]
        fn size_buffers(&self, buffers: StreamBuffers) -> Option<Result<(), Refused>> {
            if buffers.receive.is_some_and(|bytes| bytes > 1 << 20) {
                return Some(Err(Refused::Failed));
            }
            self.sized
                .set(Some((buffers, self.connected.get().is_some())));
            Some(Ok(()))
        }

        // The test's host marks its IPv4 sockets, with a class of one octet, and no IPv6 one.
        #[cfg(feature = "link-socket-place")]
        fn mark_packets(&self, class: u32) -> Option<Result<bool, Refused>> {
            if self.bound.is_some_and(|at| at.is_ipv6()) {
                return Some(Ok(false));
            }
            if class > 0xff {
                return Some(Err(Refused::Failed));
            }
            self.marked.set(Some(class));
            Some(Ok(true))
        }

        fn connect(&self, peer: SocketAddr) -> Result<(), Refused> {
            if self.refuses_connect {
                return Err(Refused::Failed);
            }
            self.connected.set(Some(peer));
            Ok(())
        }

        // Out of the loopback NIC a socket is bound to its address; the test's host has no other.
        fn bind_on_interface(
            _net: &(),
            at: SocketAddr,
            iface: &str,
        ) -> Option<Result<Self, Refused>> {
            Some(match iface {
                "lo" => Ok(Self::from(LoopState {
                    local: Some(SocketAddr::from(([127, 0, 0, 1], at.port()))),
                    ..LoopState::default()
                })),
                _ => Err(Refused::Failed),
            })
        }

        fn receive_room(&self) -> ReceiveRoom {
            self.room.unwrap_or(ReceiveRoom::UNTOLD)
        }

        // The test's host has the loopback device alone.
        fn bind_to_device(&self, iface: &str) -> Result<(), Refused> {
            if iface != "lo" {
                return Err(Refused::Failed);
            }
            self.on_device.set(true);
            Ok(())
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
                Refused::Filtered => Some(DatagramLoss::Refused),
                Refused::Failed => None,
            }
        }

        fn wait_readable(&self, _timeout_ms: c_int) {
            self.waits.set(self.waits.get() + 1);
        }

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        fn input_wait(&self) -> Option<WaitOn> {
            self.named.then_some(WaitOn::Socket(5))
        }

        fn times_out(&self) -> bool {
            self.timeouts
        }

        const CAN_SET_RECEIVE_TIMEOUT: bool = true;

        fn set_receive_timeout(&self, ms: c_int) -> bool {
            self.arms.borrow_mut().push(ms);
            self.can_arm
        }

        fn recv_waiting_by(
            &self,
            _right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            self.waiting_reads.set(self.waiting_reads.get() + 1);
            Ok(self.take(buf))
        }

        fn try_recv_by(
            &self,
            _right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            let got = self.take(buf);
            if got.is_none() {
                self.empty_reads.set(self.empty_reads.get() + 1);
            }
            Ok(got)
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

        // As a hold's: a wait takes what the test said it would.
        #[cfg(any(wz_sends_wait, feature = "fragment-pacing"))]
        fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
            self.room_waits.borrow_mut().push(timeout_us);
            #[cfg(wz_sends_wait)]
            if self.room_is_gone.get() {
                return (true, 0);
            }
            if self.refusing.get().is_none() {
                return (true, 0);
            }
            match self.drains_after_us.get() {
                Some(after_us) if after_us <= timeout_us => {
                    self.refusing.set(None);
                    (true, after_us)
                }
                _ => (false, timeout_us),
            }
        }

        fn lost_cause_of(_: &Refused) -> Option<wz_session_core::link::LostCause> {
            None
        }

        #[cfg(feature = "dtls")]
        fn unsealed_cause_of(_: &Refused) -> wz_session_core::link::LostCause {
            SEND_ENDED
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
            if let Some(toward) = self.toward.get() {
                return toward;
            }
            DatagramSocket::local(self)
        }

        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        fn tell_destinations(&self) {
            self.asked.set(true);
        }

        #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
        fn send_from(&self, own: IpAddr, to: SocketAddr, bytes: &[u8]) -> Result<(), Refused> {
            self.sources.borrow_mut().push(own);
            self.send_to(to, bytes)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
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
        type Carried = crate::erased_socket::Present;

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

        fn recv_waiting_by(
            &self,
            _right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            self.waiting_reads.set(self.waiting_reads.get() + 1);
            Ok(self.take(buf))
        }

        fn try_recv_by(
            &self,
            _right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            self.in_call.set(self.in_call.get() + 1);
            Ok(self.take(buf))
        }

        unsafe fn recv_posted_by(
            &self,
            _right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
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

        fn lost_cause_of(_: &Refused) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &Refused) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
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
        let link: DatagramLink = DatagramLink::initiator_with_buffers(
            PostingUdp::default(),
            PEER,
            64,
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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
        link.wait_for_next_datagram();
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
        assert!(link.holds_input(), "nothing told of one behind it");
        assert_eq!(received(&link), None, "the next receive posts again");
        assert_eq!(link.held::<PostingUdp>().posts.get(), 2);
        assert!(!link.holds_input(), "CONTROL: a posted receive is no input");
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
        let own: DatagramLink = DatagramLink::initiator_with_buffers(
            PostingUdp::default(),
            PEER,
            64,
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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
        let quiet: DatagramLink = DatagramLink::initiator_in(
            PostingUdp::default(),
            PEER,
            RxRegion::pooled(pool),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
        let talking: DatagramLink = DatagramLink::initiator_in(
            PostingUdp::default(),
            PEER,
            RxRegion::pooled(pool),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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

    fn queued(socket: &LoopState, bytes: &[u8]) {
        queued_from(socket, bytes, Sender::Peer);
    }

    /// Who a datagram the test queues comes from.
    enum Sender {
        Peer,
        Stranger,
    }

    fn queued_from(socket: &LoopState, bytes: &[u8], from: Sender) {
        let from = match from {
            Sender::Peer => PEER,
            Sender::Stranger => STRANGER,
        };
        queued_at(socket, bytes, from);
    }

    /// Queue `bytes` from `from` as the socket's stack takes them: a socket connected to its peer
    /// is handed that peer's datagrams alone, as the stack drops every other source, which it
    /// counts ([`LoopState::dropped`]).
    fn queued_at(socket: &LoopState, bytes: &[u8], from: SocketAddr) {
        if socket.connected.get().is_some_and(|peer| peer != from) {
            socket.dropped.set(socket.dropped.get() + 1);
            return;
        }
        handed(socket, bytes, from);
    }

    /// Hand the link `bytes` from `from` past the stack's drop of a source its socket is not
    /// connected to: what a socket would hand a link only if its stack let every source through.
    fn handed(socket: &LoopState, bytes: &[u8], from: SocketAddr) {
        socket
            .inbound
            .borrow_mut()
            .push_back((bytes.to_vec(), from));
    }

    /// The loop socket of the place `P` over `state` as a dial to [`PEER`] hands it to its link:
    /// connected to the peer where its type connects, as [`dial_socket`] leaves it.
    fn dialled<P: LoopPlace>(state: LoopState) -> P::Socket {
        let socket = P::Socket::from(state);
        if <P::Socket as DatagramSocket>::CONNECTS {
            socket.connect(PEER).expect("the loop connects");
        }
        socket
    }

    /// The driver the tests of the wait and of the link's behaviour are made over, a link in the
    /// place `P` that dialled [`PEER`] over a loop of `state`: the heap profile's, with two
    /// outbound slots...
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn driver<P: LoopPlace>(state: LoopState) -> LinkIn<P> {
        LinkIn::initiator_with_buffers(dialled::<P>(state), PEER, 64, TxRegion::heap(2, 32))
            .expect("the place holds the socket's type")
    }

    /// ...or the slot profile's, whose two buffers are claimed from tables of the test's thread
    /// ([`slot_buffers`]) and go back when the driver is dropped.
    #[cfg(feature = "session-slot")]
    fn driver<P: LoopPlace>(state: LoopState) -> LinkIn<P> {
        let (rx, tx) = slot_buffers();
        LinkIn::initiator_in(
            dialled::<P>(state),
            PEER,
            RxRegion::table(rx),
            TxRegion::whole(tx),
        )
        .expect("the place holds the socket's type")
    }

    /// An accepting link in the place `P` over a loop of `state`, of the heap profile...
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn acceptor<P: LoopPlace>(state: LoopState) -> LinkIn<P> {
        LinkIn::acceptor_with_buffers(P::Socket::from(state), 64, TxRegion::heap(2, 32))
            .expect("the place holds the socket's type")
    }

    /// ...or of the slot profile.
    #[cfg(feature = "session-slot")]
    fn acceptor<P: LoopPlace>(state: LoopState) -> LinkIn<P> {
        let (rx, tx) = slot_buffers();
        LinkIn::acceptor_in(
            P::Socket::from(state),
            RxRegion::table(rx),
            TxRegion::whole(tx),
        )
        .expect("the place holds the socket's type")
    }

    /// A receive buffer and a frame buffer, claimed from tables of the calling thread's own. A
    /// table is one task's to claim from and release to (`ByteCells`), and the tests run on
    /// threads of their own at once, so tables two threads share would race; each thread's are
    /// made once and kept for the run, with more cells than one test holds at once.
    #[cfg(feature = "session-slot")]
    fn slot_buffers() -> (
        wz_session_core::byte_cells::ByteBuf,
        wz_session_core::byte_cells::ByteBuf,
    ) {
        use wz_session_core::byte_cells::{ByteCells, ByteSource};
        type Tables = (&'static ByteCells<64, 8>, &'static ByteCells<32, 8>);
        std::thread_local! {
            static TABLES: Tables = (
                Box::leak(Box::new(ByteCells::new())),
                Box::leak(Box::new(ByteCells::new())),
            );
        }
        TABLES.with(|&(rx, tx)| {
            (
                rx.claim().expect("a receive buffer"),
                tx.claim().expect("a frame buffer"),
            )
        })
    }

    /// The locator pair a reader of the link writes its ends as, `None` while it names none.
    fn endpoints<P: PlacedSockets, C: CellFlag>(
        link: &crate::stream_link::StreamFlow<P, C>,
    ) -> Option<LinkEndpoints> {
        link.link_ends()?.endpoints().ok()
    }

    /// What `recv_with` hands the session, or `None` when it hands nothing.
    fn received<P: PlacedSockets, C: CellFlag>(
        link: &crate::stream_link::StreamFlow<P, C>,
    ) -> Option<Vec<u8>> {
        let mut got = None;
        link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
        got
    }

    /// A datagram link read on while a datagram of it is handed out has each one that comes put in the
    /// store, one its binding does not admit passed over, and hands them over one a step in the order they
    /// came, one that came later last. One longer than the link reads whole is dropped as its own
    /// receive drops it. Turned red by datagrams kept as one, by a stranger's kept, or by a later one
    /// read before those kept.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_datagram_link_read_on_into_a_store_hands_over_each_datagram_in_order() {
        use crate::session_drive::{KeptInput, ReadBy};
        let link: DatagramLink = driver(LoopState::default());
        let queue = |bytes: &[u8], from| {
            let mut inbound = link.looped().inbound.borrow_mut();
            inbound.push_back((bytes.to_vec(), from));
        };
        let store = KeptInput::of(1 << 12);
        queue(b"lent", PEER);
        let unit = link.next_unit().expect("CONTROL: a datagram is handed out");
        queue(b"first", PEER);
        queue(b"stranger's", SocketAddr::from(([192, 0, 2, 77], 7)));
        queue(&[0x5a; 65], PEER);
        queue(b"second", PEER);
        assert_eq!(link.read_ahead(ReadBy::Reader(&store)), Some(true));
        assert!(link.looped().inbound.borrow().is_empty(), "all of it read");
        assert_eq!(store.units(), 2);
        queue(b"later", PEER);
        link.unit_over(unit, AfterUnit::Passed);
        for sent in [&b"first"[..], b"second", b"later"] {
            assert!(link.take_back(&store));
            assert_eq!(received(&link).as_deref(), Some(sent));
        }
        assert_eq!(received(&link), None);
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
        type Carried = crate::erased_socket::Present;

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

        fn recv_waiting_by(
            &self,
            _right: ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            Err(Refused::Failed)
        }

        fn try_recv_by(
            &self,
            _right: ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            Err(Refused::Failed)
        }

        fn lend_recv(&self, mut f: OnDatagram<'_>) -> Result<bool, Refused> {
            if self.failing.get() {
                return Err(Refused::Failed);
            }
            let done = {
                let queue = self.inbound.borrow();
                let Some((bytes, from)) = queue.front() else {
                    return Ok(false);
                };
                f.call(bytes, *from)
            };
            if done {
                self.inbound.borrow_mut().pop_front();
            }
            Ok(true)
        }

        fn holds_datagram(&self) -> bool {
            !self.inbound.borrow().is_empty()
        }

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(6))
        }

        fn lost_cause_of(_: &Refused) -> Option<wz_session_core::link::LostCause> {
            Some(LostCause::PeerClosed)
        }

        fn lost_datagram(_: &Refused) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    /// A link that dialled [`PEER`] over a [`Lending`] socket, handed no receive memory: the
    /// heap profile's...
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn lent_driver(socket: Lending) -> DatagramLink {
        DatagramLink::initiator_in(socket, PEER, RxRegion::absent(), TxRegion::heap(2, 32))
            .expect("the place holds the socket's type")
    }

    /// ...or the slot profile's.
    #[cfg(feature = "session-slot")]
    fn lent_driver(socket: Lending) -> DatagramLink {
        let (_, tx) = slot_buffers();
        DatagramLink::initiator_in(socket, PEER, RxRegion::absent(), TxRegion::whole(tx))
            .expect("the place holds the socket's type")
    }

    /// A link over a socket that lends each datagram where it queued it reads it there: the
    /// session is lent the socket's own bytes, a stranger's datagram is passed over and taken off
    /// the queue, a datagram the session keeps stays at the head and is lent again whole, a
    /// receive under a held unit reads nothing, and a failed lend is the link's receive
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
        assert!(link.recv_with(&mut |bytes| {
            lent = Some((bytes.as_ptr(), bytes.to_vec()));
        }));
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
        assert!(link.recv_after(|_| {
            inner = Some(received(&link));
            AfterUnit::Keep
        }));
        assert_eq!(
            inner,
            Some(None),
            "a receive under a held unit reads nothing"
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
        assert!(link.error().is_none());

        socket.failing.set(true);
        assert_eq!(received(&link), None);
        assert_eq!(
            link.lost(),
            Some(LostCause::PeerClosed),
            "a failed lend that ends the link is its receive failure"
        );
    }

    /// A datagram link whose socket queued two datagrams of its peer holds the second whole once
    /// it lent the first: a run of the face's walk takes it at the walk's reading with no read of
    /// the stack, as it takes a stream's batch that lies whole behind the first. No datagram tells of
    /// one behind it, so the link may hold more until a receive finds none, and holds none then. Turned
    /// red by a link that reads a queued datagram as no held input (`StreamFlow::holds_input`), which
    /// would leave it to the next walk, or by one that holds input for ever.
    #[test]
    fn a_datagram_link_holds_the_next_queued_datagram_whole() {
        let link = lent_driver(Lending::default());
        let socket = link.held::<Lending>();
        {
            let mut queue = socket.inbound.borrow_mut();
            queue.push_back((b"one".to_vec(), PEER));
            queue.push_back((b"two".to_vec(), PEER));
        }
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        assert!(link.holds_input(), "the second datagram lies queued, whole");
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert!(link.holds_input(), "nothing told of one behind the second");
        assert_eq!(received(&link), None);
        assert!(!link.holds_input(), "CONTROL: none queued after the second");
    }

    /// A loop whose link's owner may wait on it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn named() -> LoopState {
        LoopState {
            named: true,
            ..LoopState::default()
        }
    }

    /// The datagrams one walk of `link` by the reader `by` reads, from the receive its wait let go.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn walked<P: PlacedSockets, C: CellFlag>(
        link: &crate::stream_link::StreamFlow<P, C>,
        by: WalkedBy,
    ) -> Vec<Vec<u8>> {
        let mut read = Vec::new();
        let mut next = link.next_unit();
        while let Some(unit) = next {
            // SAFETY: the link stands, and the unit is over below.
            read.push(unsafe { unit.bytes() }.to_vec());
            next = link.unit_after(unit, by).ok();
        }
        assert!(!link.holds_input(), "the walk's end is not its bound's");
        read
    }

    /// A reader that waits on its link's socket next looks behind a datagram that came alone less and
    /// less, and what it left there the next receive finds: a burst that follows is read whole and in
    /// order with no more waits than the looks the lone ones were spared and a few, and the
    /// one after it with two. CONTROL: a reader that says nothing of what it does next looks behind each
    /// datagram and reads a burst in one walk, whatever the looks before found. Turned red by a link
    /// that looks behind each for a reader that waits (`StreamFlow::looks_behind`), by one whose looks
    /// stay rare though one found more, and by one that leaves a datagram for a reader that does not wait.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_leaves_what_lies_behind_a_lone_datagram_to_the_wait_that_follows() {
        const LONE: u8 = 64;
        const BURST: u8 = 100;
        let burst: Vec<Vec<u8>> = (0..BURST).map(|n| std::vec![n]).collect();
        for (by, looks, walks) in [
            (WalkedBy::WAITER, 6, [63, 2]),
            (WalkedBy::READER, 64, [1, 1]),
        ] {
            let link: DatagramLink = driver(named()).waited_by_owner();
            for n in 0..LONE {
                queued(link.looped(), &[n]);
                assert_eq!(walked(&link, by), [[n]]);
            }
            assert_eq!(link.looped().empty_reads.get(), looks, "{by:?}");
            for most in walks {
                burst.iter().for_each(|one| queued(link.looped(), one));
                let mut read = Vec::new();
                let mut made = 0;
                while read.len() < burst.len() {
                    let walk = walked(&link, by);
                    assert!(!walk.is_empty(), "a wait finds what is there: {by:?}");
                    read.extend(walk);
                    made += 1;
                }
                assert_eq!(read, burst, "{by:?}");
                assert!(made <= most, "{made} walks of {most}: {by:?}");
            }
        }
    }

    /// A link leaves nothing its reader's wait would not find: one that answered a dial reads on behind
    /// each datagram, as the socket may be its port's, whose waits end for every link's input; so does
    /// one that waits in its own loop, which no wait of its reader's names; and one
    /// whose socket says it holds a datagram reads it in the walk, though the look before found none.
    /// Turned red by a gate asked of an accepting link, of one its owner does not wait on, or ahead of
    /// what the socket says (`StreamFlow::looks_behind`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_leaves_a_wait_nothing_it_would_not_find() {
        let accepts: DatagramLink = acceptor(named()).waited_by_owner();
        let loops: DatagramLink = driver(named());
        for link in [&accepts, &loops] {
            for n in 1..=8 {
                queued(link.looped(), SYN);
                assert_eq!(walked(link, WalkedBy::WAITER), [SYN]);
                assert_eq!(link.looped().empty_reads.get(), n);
            }
        }

        let link = lent_driver(Lending::default()).waited_by_owner();
        let put = |bytes: &[u8]| {
            let mut queue = link.held::<Lending>().inbound.borrow_mut();
            queue.push_back((bytes.to_vec(), PEER));
        };
        put(b"lone");
        assert_eq!(walked(&link, WalkedBy::WAITER), [b"lone"]);
        put(b"one");
        put(b"two");
        assert_eq!(walked(&link, WalkedBy::WAITER), [b"one", b"two"]);
    }

    /// A send the socket had no room for, or refused as longer than it sends, loses that datagram
    /// alone: the driver answers it as `LinkDropCause::NoRoom` or `LinkDropCause::Oversize`,
    /// or `LinkDropCause::Refused` where the host refused it for a reason of its own, none of which
    /// closes the session's send gate, and the next datagram goes; a send the socket failed for
    /// good is the writer's end, and the link's, which its session then reads as lost. The
    /// CONTROLs are the send before the refusal and the link that stands past each loss. Turned red
    /// by a `send_datagram` that answers every refused send as `WriterGone`, by one that reads a
    /// failed send as a lost datagram, by one that reads a datagram too long as a full buffer, by
    /// one whose link stands with its writer gone, and by one that tells its sender nothing of it,
    /// whose reader then waits for input that never comes.
    fn a_datagram_the_socket_has_no_room_for_is_lost_and_the_link_goes_on<P: LoopPlace>() {
        let link = driver::<P>(LoopState::default());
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
        link.looped().refusing.set(Some(Refused::Filtered));
        assert_eq!(
            link.send_blocking(b"filtered", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Refused)
        );
        link.looped().refusing.set(None);
        assert_eq!(
            link.send_blocking(b"last", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "the link goes on after a datagram the host refused"
        );
        assert_eq!(link.lost(), None, "CONTROL: the link stands");
        assert!(!link.holds_input(), "CONTROL: nothing waits to be read");
        #[cfg(feature = "keeps-rest")]
        {
            // What a look at the socket with room again leaves owed of the datagram it had none for.
            assert_eq!(link.write_owed_now(), Ok(()));
            assert_eq!(
                link.owes_write_if_free(),
                Some(false),
                "CONTROL: a datagram lost alone leaves the reader nothing to end"
            );
        }
        link.looped().refusing.set(Some(Refused::Failed));
        assert_eq!(
            link.send_blocking(b"failed", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        #[cfg(feature = "keeps-rest")]
        assert_eq!(
            link.owes_write_if_free(),
            Some(true),
            "a sender tells the reader the link owes its end"
        );
        assert_eq!(
            link.lost(),
            Some(SEND_ENDED),
            "a link that writes nothing more has ended"
        );
        assert!(link.holds_input(), "its end is read without a wait");
        let sent: Vec<Vec<u8>> = link
            .looped()
            .sent
            .borrow()
            .iter()
            .map(|(_, bytes)| bytes.clone())
            .collect();
        assert_eq!(
            sent,
            [
                b"first".to_vec(),
                b"after".to_vec(),
                b"shorter".to_vec(),
                b"last".to_vec()
            ]
        );
    }
    over_each_place!(a_datagram_the_socket_has_no_room_for_is_lost_and_the_link_goes_on);

    /// `link`, new, waits for its socket's room where a send found none, as long as the datagram's
    /// sender said it may and for that datagram alone: the sender's question is answered at once
    /// with no wait, the refused datagram leaves once the socket has room, and one whose wait is
    /// spent is lost alone. One no sender asked room for, a JOIN's or a KeepAlive's, waits nothing,
    /// nor does one behind a datagram that did.
    #[cfg(wz_sends_wait)]
    fn waits_as_long_as_its_sender_may<P: LoopPlace>(link: LinkIn<P>) {
        const WAIT_US: u64 = 50_000;
        let no_room = LinkSendOutcome::Dropped(LinkDropCause::NoRoom);
        let put = |link: &LinkIn<P>| link.send_blocking(b"put", Reliability::Reliable);
        let ask = |link: &LinkIn<P>| {
            let answer = link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us: WAIT_US });
            assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Free));
        };
        let full = |link: &LinkIn<P>, drains_after_us| {
            link.looped().refusing.set(Some(Refused::Full));
            link.looped().drains_after_us.set(drains_after_us);
        };
        let waits = |link: &LinkIn<P>| link.looped().room_waits.borrow().clone();

        ask(&link);
        assert_eq!(put(&link), LinkSendOutcome::Sent);
        assert!(waits(&link).is_empty(), "CONTROL: room at once");

        full(&link, Some(20_000));
        ask(&link);
        assert!(waits(&link).is_empty(), "the question waits for nothing");
        assert_eq!(put(&link), LinkSendOutcome::Sent, "room within the wait");
        assert_eq!(waits(&link), [WAIT_US]);
        assert_eq!(link.looped().sent.borrow().len(), 2);

        full(&link, Some(20_000));
        assert_eq!(put(&link), no_room, "the wait was the last one's");
        assert_eq!(waits(&link), [WAIT_US]);

        full(&link, None);
        ask(&link);
        assert_eq!(put(&link), no_room, "no room within the wait");
        assert_eq!(waits(&link), [WAIT_US; 2]);
        assert_eq!(link.looped().sent.borrow().len(), 2);
        assert_eq!(link.lost(), None, "lost alone");
    }

    /// Turned red by a group's send that is lost where its socket has no room at once
    /// (`StreamFlow::sent_with_room` not reached), by one that waits with no sender's leave, by a
    /// wait left for the next datagram (`hand_datagram_frame`'s end of it), or by one that waits
    /// past what it was let.
    #[cfg(wz_group_links)]
    fn a_groups_send_waits_for_its_sockets_room_as_long_as_its_sender_may<P: LoopPlace>() {
        waits_as_long_as_its_sender_may::<P>(
            driver::<P>(LoopState::default()).sending_to_a_group(),
        );
    }
    #[cfg(wz_group_links)]
    over_each_place!(a_groups_send_waits_for_its_sockets_room_as_long_as_its_sender_may);

    /// As a group's: the socket itself never waits (`DatagramSocket::send_to`), so a send to one
    /// peer waits here, or a full socket would lose what a stream's sender waits for. Turned red by
    /// a wait of a group's link alone (`DatagramPeer::waits_in_send`).
    #[cfg(wz_sends_wait)]
    fn a_send_to_one_peer_waits_for_its_sockets_room_as_a_groups_does<P: LoopPlace>() {
        waits_as_long_as_its_sender_may::<P>(driver::<P>(LoopState::default()));
    }
    #[cfg(wz_sends_wait)]
    over_each_place!(a_send_to_one_peer_waits_for_its_sockets_room_as_a_groups_does);

    /// A socket that answers room its send does not bear out ends the wait of a send all the same:
    /// each answer spends a tick of it. Turned red by a wait that counts what the socket says it
    /// took alone, which here is nothing, so the send never returns.
    #[cfg(wz_sends_wait)]
    fn room_a_send_does_not_find_spends_its_wait<P: LoopPlace>() {
        let tick_us = u64::from(SERVICE_WAIT_MS.unsigned_abs()) * 1_000;
        let link = driver::<P>(LoopState::default());
        link.looped().refusing.set(Some(Refused::Full));
        link.looped().room_is_gone.set(true);
        let wait_us = 3 * tick_us;
        let answer = link.wait_for_room(Priority::Data, RoomWait::Block { wait_us });
        assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Free));
        assert_eq!(
            link.send_blocking(b"put", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
        );
        assert_eq!(
            *link.looped().room_waits.borrow(),
            [3 * tick_us, 2 * tick_us, tick_us]
        );
    }
    #[cfg(wz_sends_wait)]
    over_each_place!(room_a_send_does_not_find_spends_its_wait);

    /// A datagram that waits for its socket's room as a close of its session stands waits no longer
    /// than what is left of the close, which its wait is taken off, and is lost alone; the next one
    /// waits for nothing. CONTROL: with no close begun it waits as long as its sender may, a look at
    /// a time. Turned red by a wait made in one turn, or by one that is not taken off the close.
    #[cfg(all(wz_sends_wait, wz_close_time))]
    fn a_datagram_waits_no_longer_than_what_is_left_of_the_close<P: LoopPlace>() {
        use wz_session_core::close_time::{CloseTime, CloseTimeLend};
        const LOOK_US: u64 = CloseTime::LOOK_US;
        let word = CloseTime::new();
        let link = driver::<P>(LoopState::default());
        // SAFETY: the word is dropped after the link's last send.
        link.lend_close_time(unsafe { CloseTimeLend::new(&word) });
        link.looped().refusing.set(Some(Refused::Full));
        let put = || {
            let wait_us = 3 * LOOK_US;
            let answer = link.wait_for_room(Priority::Data, RoomWait::Block { wait_us });
            assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Free));
            assert_eq!(
                link.send_blocking(b"put", Reliability::Reliable),
                LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
            );
            core::mem::take(&mut *link.looped().room_waits.borrow_mut())
        };
        assert_eq!(put(), [LOOK_US; 3], "CONTROL: no close began");
        word.begin(LOOK_US + 5);
        assert_eq!(put(), [LOOK_US + 5]);
        assert_eq!(word.left_us(), Some(0));
        assert_eq!(put(), [0], "nothing is left for the next");
        assert_eq!(link.lost(), None, "lost alone");
    }
    #[cfg(all(wz_sends_wait, wz_close_time))]
    over_each_place!(a_datagram_waits_no_longer_than_what_is_left_of_the_close);

    /// A batch offered to a link whose socket has no room stays its session's: the slot stays lent, and
    /// the batch offered again leaves whole. The link owes its stack a write, for whoever waits for the
    /// room to wait on the socket, until the socket has room, or the session says it keeps none where
    /// the build's sessions keep one past the call (`SESSION_KEEPS_REFUSED`). A group's link leaves its
    /// batch its session's too and owes nothing. Turned red
    /// by a refused batch answered as let go, whose messages were answered
    /// as sent (`hand_datagram_frame`), by a link that owes nothing for one, or by one that owes it
    /// still once it left, whoever finds the room, a step of the link or a sender's wait
    /// (`StreamFlow::kept_none`, `StreamFlow::room_came`).
    #[cfg(all(wz_sends_wait, feature = "keeps-rest"))]
    fn a_batch_the_socket_has_no_room_for_stays_its_sessions<P: LoopPlace>() {
        use wz_session_core::link::{Carried, SESSION_KEEPS_REFUSED};
        let lend = |link: &LinkIn<P>| {
            let lent = link.tx_lend(32, Priority::Data).expect("a slot");
            // SAFETY: the slot was lent to this test alone and is 32 bytes long.
            unsafe { core::slice::from_raw_parts_mut(lent.base, 3) }.copy_from_slice(b"put");
            lent.grant.slot
        };
        let offer = |link: &LinkIn<P>, slot| {
            let (reliable, carried) = (Reliability::Reliable, Carried::NONE);
            link.tx_offer(slot, 0, 3, reliable, Priority::Data, carried)
        };
        let kept = SESSION_KEEPS_REFUSED;

        let link = driver::<P>(LoopState::default());
        link.looped().refusing.set(Some(Refused::Full));
        let slot = lend(&link);
        assert_eq!(offer(&link, slot), None);
        assert_eq!(link.owes_write_if_free(), Some(true));
        assert_eq!(link.write_owed_now(), Ok(()));
        assert!(link.owes_write(), "the socket is full still");
        assert_eq!(link.lost(), None, "CONTROL: the link stands");
        let tries = || link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us: 0 });
        assert_eq!(tries(), RoomAnswer::at_once(LinkRoom::Congested));
        link.looped().refusing.set(None);
        if !kept {
            link.service();
            assert_eq!(link.owes_write_if_free(), Some(false), "a step found it");
            link.looped().refusing.set(Some(Refused::Full));
            assert_eq!(offer(&link, slot), None);
            assert_eq!(link.owes_write_if_free(), Some(true));
            link.looped().refusing.set(None);
            assert_eq!(link.write_owed_now(), Ok(()));
        }
        assert_eq!(offer(&link, slot), Some(LinkSendOutcome::Sent));
        let (to, bytes) = link.looped().sent.borrow()[0].clone();
        assert_eq!((to, bytes.as_slice()), (PEER, b"put".as_slice()));
        if kept {
            link.kept_none();
        }
        assert_eq!(link.owes_write_if_free(), Some(false), "none is kept");
        assert_eq!(tries(), RoomAnswer::at_once(LinkRoom::Free));
        assert_eq!(offer(&link, lend(&link)), Some(LinkSendOutcome::Sent));

        #[cfg(wz_group_links)]
        {
            let group = driver::<P>(LoopState::default()).sending_to_a_group();
            group.looped().refusing.set(Some(Refused::Full));
            let slot = lend(&group);
            assert_eq!(offer(&group, slot), None, "a group's stays too");
            assert_eq!(group.owes_write_if_free(), Some(false));
            group.looped().refusing.set(None);
            assert_eq!(offer(&group, slot), Some(LinkSendOutcome::Sent));
        }
    }
    #[cfg(all(wz_sends_wait, feature = "keeps-rest"))]
    over_each_place!(a_batch_the_socket_has_no_room_for_stays_its_sessions);

    #[test]
    fn the_test_syn_is_an_init_syn() {
        assert!(wz_session_core::datagram_peer::is_init_syn(SYN));
    }

    fn an_acceptor_is_bound_by_the_first_init_syn_and_answers_its_source<P: LoopPlace>() {
        let link = acceptor::<P>(LoopState::default());
        assert_eq!(link.peer(), None);
        assert!(endpoints(&link).is_none());
        assert_eq!(
            link.send_blocking(b"early", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Refused),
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
    over_each_place!(an_acceptor_is_bound_by_the_first_init_syn_and_answers_its_source);

    /// The same binding over IPv6: an accepting link is bound by the first `InitSyn` from an IPv6
    /// end, names both ends in zenoh's bracketed text, answers that end, and passes over an IPv6
    /// stranger on the same port as it passes over an IPv4 one.
    fn an_ipv6_acceptor_is_bound_by_its_first_init_syn_and_names_its_ends_in_brackets<
        P: LoopPlace,
    >() {
        let peer = SocketAddr::from((Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1), 7447));
        let stranger = SocketAddr::from((Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 9), 7447));
        let link = acceptor::<P>(LoopState {
            local: Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 4000))),
            ..LoopState::default()
        });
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
    over_each_place!(
        an_ipv6_acceptor_is_bound_by_its_first_init_syn_and_names_its_ends_in_brackets
    );

    /// A receive asked while the session holds a unit reads nothing, and the next datagram waits for
    /// the next receive. Turned red by a link that hands a second unit over the one it handed.
    #[cfg(feature = "alloc")]
    fn a_receive_under_a_held_unit_reads_nothing<P: LoopPlace>() {
        let link = driver::<P>(LoopState::default());
        queued(link.looped(), b"first");
        queued(link.looped(), b"second");
        let mut inner = None;
        assert!(link.recv_with(&mut |_| inner = Some(received(&link))));
        assert_eq!(inner, Some(None), "the inner receive reads nothing");
        assert_eq!(received(&link).as_deref(), Some(&b"second"[..]));
    }
    #[cfg(feature = "alloc")]
    over_each_place!(a_receive_under_a_held_unit_reads_nothing);

    /// The defect this rule exists for: one datagram from another address used to point the
    /// session's replies and keep-alives at that address until the peer next spoke. Now the
    /// session never sees it, on either receive, and every send still goes to the peer.
    fn a_strangers_datagram_reaches_no_session_and_moves_no_reply<P: LoopPlace>() {
        for accepted in [false, true] {
            let link = if accepted {
                let link = acceptor::<P>(LoopState::default());
                queued(link.looped(), SYN);
                assert_eq!(received(&link).as_deref(), Some(SYN));
                link
            } else {
                driver::<P>(LoopState::default())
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
            // A socket the dial connected is handed nothing of the stranger's: its stack dropped
            // both, so the link judges and counts neither.
            let connected = !accepted && <P::Socket as DatagramSocket>::CONNECTS;
            let judged = u32::from(!connected);
            assert_eq!(
                link.foreign(),
                ForeignCounts {
                    strays: judged,
                    refused: judged,
                    cut: 0
                },
                "accepted={accepted}"
            );
            assert_eq!(
                link.looped().dropped.get(),
                2 - 2 * judged,
                "the stack's drop, accepted={accepted}"
            );
        }
    }
    over_each_place!(a_strangers_datagram_reaches_no_session_and_moves_no_reply);

    /// A datagram the wait already took into the buffer is judged as one the receive takes.
    fn a_strangers_datagram_the_wait_took_is_passed_over_too<P: LoopPlace>() {
        let socket = LoopState {
            timeouts: true,
            ..LoopState::default()
        };
        let link = driver::<P>(socket);
        queued_from(link.looped(), b"stray", Sender::Stranger);
        link.service();
        assert_eq!(link.looped().waiting_reads.get(), 1, "the wait read it");
        assert_eq!(received(&link), None);
        // A socket the dial connected is handed none of it: its stack dropped it.
        let connected = <P::Socket as DatagramSocket>::CONNECTS;
        assert_eq!(link.foreign().strays, u32::from(!connected));
        assert_eq!(link.looped().dropped.get(), u32::from(connected));
    }
    over_each_place!(a_strangers_datagram_the_wait_took_is_passed_over_too);

    /// An `InitSyn` longer than the link's receive buffer (64 bytes here) arrives cut: it is
    /// counted as cut, binds nothing and is handed to nobody, and the whole one after it binds the
    /// link. Turned red by a link that judges or lends the head of a cut datagram.
    fn a_cut_init_syn_binds_nothing_and_is_counted_as_cut<P: LoopPlace>() {
        let link = acceptor::<P>(LoopState::default());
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
    over_each_place!(a_cut_init_syn_binds_nothing_and_is_counted_as_cut);

    /// An `InitSyn` one byte past the zenoh preset's MTU, at an accepting link of that preset's
    /// buffer, is refused as cut and binds nothing, as zenoh's listener reads none of it past its
    /// MTU; the `InitSyn` after it binds the link (the CONTROL). Turned red by an acceptor whose
    /// buffer is not the MTU, or one that judges the head of a datagram cut to it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn a_handshake_past_the_zenoh_mtu_is_refused_as_zenoh_refuses_it<P: LoopPlace>() {
        let link =
            LinkIn::<P>::acceptor(P::Socket::default()).expect("the place holds the socket's type");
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
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(a_handshake_past_the_zenoh_mtu_is_refused_as_zenoh_refuses_it);

    /// The peer's datagram longer than the buffer is passed over in the receive that took it,
    /// counted as cut, and the receive reads on to the whole one behind it; one exactly as long as
    /// the buffer is whole. The same holds of one the wait took into the buffer. Turned red by a
    /// receive that lends a cut datagram or stops at it.
    fn the_peers_cut_datagram_is_passed_over_and_counted<P: LoopPlace>() {
        let link = driver::<P>(LoopState::default());
        queued(link.looped(), &[7; 65]);
        queued(link.looped(), &[8; 64]);
        assert_eq!(
            received(&link),
            Some([8u8; 64].to_vec()),
            "the whole one behind it"
        );
        assert_eq!(link.foreign().cut, 1);

        let waiting = driver::<P>(LoopState {
            timeouts: true,
            ..LoopState::default()
        });
        queued(waiting.looped(), &[7; 65]);
        waiting.service();
        assert_eq!(waiting.looped().waiting_reads.get(), 1, "the wait read it");
        assert_eq!(received(&waiting), None, "and kept none of it");
        assert_eq!(waiting.foreign().cut, 1);
    }
    over_each_place!(the_peers_cut_datagram_is_passed_over_and_counted);

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn an_initiator_sends_to_its_peer_before_it_has_heard_from_it<P: LoopPlace>() {
        let link =
            LinkIn::<P>::initiator_with_capacity(dialled::<P>(LoopState::default()), PEER, 64)
                .expect("the place holds the socket's type");
        assert_eq!(link.peer(), Some(PEER));
        assert_eq!(
            link.send_blocking(b"init", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
    }
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(an_initiator_sends_to_its_peer_before_it_has_heard_from_it);

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn the_session_encodes_into_a_lent_slot_and_the_slot_returns_at_the_send<P: LoopPlace>() {
        let link = LinkIn::<P>::initiator_with_buffers(
            dialled::<P>(LoopState::default()),
            PEER,
            64,
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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
    over_each_place!(the_session_encodes_into_a_lent_slot_and_the_slot_returns_at_the_send);

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn a_send_past_the_slot_is_dropped_oversize_and_gives_the_slot_back<P: LoopPlace>() {
        let link = LinkIn::<P>::initiator_with_buffers(
            dialled::<P>(LoopState::default()),
            PEER,
            64,
            TxRegion::heap(1, 8),
        )
        .expect("the place holds the socket's type");
        let grant = link.tx_lend(4, Priority::Data).expect("a slot").grant;
        assert_eq!(
            link.tx_slot_send(grant.slot, 4, 5, Reliability::Reliable, Priority::Data),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        assert!(link.looped().sent.borrow().is_empty());
        assert!(link.tx_lend(4, Priority::Data).is_some());
    }
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(a_send_past_the_slot_is_dropped_oversize_and_gives_the_slot_back);

    /// The pacing of a datagram link's fragments (`fragment-pacing`), on the time the test tells
    /// the link and the holds its socket is asked for.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "fragment-pacing"
    ))]
    mod paced {
        use super::*;
        use crate::stream_link::PACED_FRAMES;
        use wz_session_core::fragment_pacing::FragmentPacer;
        #[cfg(all(feature = "multicast-send-hold", feature = "link-loss-count"))]
        use wz_session_core::link::LostFrames;
        #[cfg(feature = "multicast-send-hold")]
        use wz_session_core::link::{Carried, CloseWait};
        use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait, TxLent};

        #[cfg(feature = "multicast-send-hold")]
        use crate::session_drive::CloseTurn;

        /// When a link told the time `told_us` offers what its socket refused again: as the socket has
        /// room, which its reader waits for, or at the tick in a build whose links say nothing of what
        /// they owe.
        fn refused_due(told_us: u64) -> Option<u64> {
            Some(if cfg!(feature = "keeps-rest") {
                wz_session_core::due_word::NO_DUE
            } else {
                told_us + u64::from(SERVICE_WAIT_MS.unsigned_abs()) * 1_000
            })
        }

        /// The header of a transport Fragment (its message id), and of a Frame.
        const FRAGMENT: u8 = 0x06;
        const FRAME: u8 = 0x05;

        /// A link over a socket of `state` whose ring holds `records` slots, pacing `burst`
        /// fragments then `gap_us`, told the time 10 000 us.
        fn paced<P: LoopPlace>(
            state: LoopState,
            records: usize,
            burst: u32,
            gap_us: u64,
        ) -> LinkIn<P> {
            let link = LinkIn::initiator_with_buffers(
                dialled::<P>(state),
                PEER,
                64,
                TxRegion::heap(records, 32),
            )
            .expect("the place holds the socket's type");
            assert!(link.pace_fragments(Some(FragmentPacer::new(burst, gap_us))));
            link.pace_to(10_000);
            link
        }

        /// The link's Close, and the byte of it the tests read as its tag.
        const CLOSE: [u8; 2] = [0x03, 0xC1];

        /// Hand the link its Close, as the session does.
        fn close_last<P: LoopPlace>(link: &LinkIn<P>) -> LinkSendOutcome {
            link.datagram_last(&CLOSE, || link.send_blocking(&CLOSE, Reliability::Reliable))
        }

        /// Write a datagram of `header` and `tag` into the slot `lent` and hand it back.
        fn hand_in<P: LoopPlace>(
            link: &LinkIn<P>,
            lent: TxLent,
            header: u8,
            tag: u8,
        ) -> LinkSendOutcome {
            // SAFETY: the slot was lent to this test alone and is 32 bytes long.
            unsafe { core::slice::from_raw_parts_mut(lent.base, 2) }
                .copy_from_slice(&[header, tag]);
            link.tx_slot_send(lent.grant.slot, 0, 2, Reliability::Reliable, Priority::Data)
        }

        /// Hand the link a datagram of `header` and `tag` in a slot it lends.
        fn hand<P: LoopPlace>(link: &LinkIn<P>, header: u8, tag: u8) -> LinkSendOutcome {
            let lent = link.tx_lend(32, Priority::Data).expect("a slot");
            hand_in(link, lent, header, tag)
        }

        /// The tags of the datagrams on the wire, in the order they were written.
        fn tags<P: LoopPlace>(link: &LinkIn<P>) -> Vec<u8> {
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
        fn a_burst_leaves_at_once_and_the_next_fragment_waits_for_the_gap<P: LoopPlace>() {
            let link = paced::<P>(LoopState::default(), 4, 2, 1_000);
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
        over_each_place!(a_burst_leaves_at_once_and_the_next_fragment_waits_for_the_gap);

        /// A frame handed behind a kept fragment waits for it, as a writer's queue keeps its order,
        /// and leaves with it at its due; a frame that is not a fragment, with nothing kept, leaves
        /// at once and ends the run of fragments before it. Turned red by a link that writes a
        /// frame past a kept one (`keep_paced`'s `front().is_none()`), or that holds a
        /// frame that is not a fragment.
        fn a_frame_behind_a_kept_fragment_leaves_after_it<P: LoopPlace>() {
            let link = paced::<P>(LoopState::default(), 4, 1, 1_000);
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
        over_each_place!(a_frame_behind_a_kept_fragment_leaves_after_it);

        /// A sender asks for room: answered at once while the ring has a slot beside the kept
        /// fragment, with no hold; held by the socket until the kept fragment's due once the ring
        /// is full, which writes it and frees its slot, the wait it took answered. Turned red by
        /// a link that holds its sender while it has room (`wait_paced`'s `room()` first), or
        /// that answers a full ring with room before its due.
        fn a_sender_waits_only_while_the_paced_ring_is_full<P: LoopPlace>() {
            let link = paced::<P>(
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
        over_each_place!(a_sender_waits_only_while_the_paced_ring_is_full);

        /// What a group's link that paces its fragments waits for its socket's room in the write of
        /// one it kept is of the wait the sender behind it asked: told in that sender's answer, and
        /// the rest alone left for its own send. Turned red by an answer that leaves the write's
        /// wait out (`wait_paced`), whose sender would wait past its own.
        #[cfg(wz_group_links)]
        fn a_kept_fragments_wait_for_room_is_of_the_senders_behind_it<P: LoopPlace>() {
            let tick_us = u64::from(SERVICE_WAIT_MS.unsigned_abs()) * 1_000;
            let (gap_us, wait_us) = (1_000, 1_000 + 4 * tick_us);
            let link = paced::<P>(
                LoopState {
                    can_hold: true,
                    ..LoopState::default()
                },
                2,
                1,
                gap_us,
            )
            .sending_to_a_group();
            for tag in 1..=3 {
                assert_eq!(hand(&link, FRAGMENT, tag), LinkSendOutcome::Sent);
            }
            assert_eq!(tags(&link), [1], "CONTROL: both slots hold a fragment");
            link.looped().refusing.set(Some(Refused::Full));
            link.looped().drains_after_us.set(Some(tick_us));
            let answer = link.wait_for_room(Priority::Data, RoomWait::Block { wait_us });
            assert_eq!(
                answer,
                RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us: gap_us + tick_us,
                }
            );
            assert_eq!(tags(&link), [1, 2]);
            assert_eq!(*link.looped().room_waits.borrow(), [4 * tick_us]);
        }
        #[cfg(wz_group_links)]
        over_each_place!(a_kept_fragments_wait_for_room_is_of_the_senders_behind_it);

        /// A ring full of frames its session holds lent has room for a message that may join one,
        /// and none for a frame that asks for bytes of its own, until one is back. Turned red by
        /// an answer of room with nothing lent (`datagram_room_lent` keeping the room's answer).
        fn a_datagram_ring_lent_whole_has_no_bytes_for_another_frame<P: LoopPlace>() {
            let link = paced::<P>(LoopState::default(), 2, 1, 1_000);
            let held = [0, 1].map(|_| link.tx_lend(32, Priority::Data).expect("a free slot"));
            let wait = RoomWait::Drop { wait_us: 5_000 };
            let free = RoomAnswer::at_once(LinkRoom::Free);
            assert_eq!(link.wait_for_room(Priority::Data, wait), free);
            let ask = || link.wait_for_room_lent(Reliability::Reliable, Priority::Data, wait);
            let (answer, lent) = ask();
            assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Congested));
            assert!(lent.is_none());
            for lent in held {
                link.tx_slot_abort(lent.grant.slot);
            }
            let (answer, lent) = ask();
            assert_eq!(answer, free);
            link.tx_slot_abort(lent.expect("lent once one is back").grant.slot);
        }
        over_each_place!(a_datagram_ring_lent_whole_has_no_bytes_for_another_frame);

        /// A full ring whose first kept frame is due past the sender's wait holds the sender for
        /// the wait and answers congestion, nothing written; over a socket that cannot hold, it
        /// answers congestion at once. Turned red by a wait past its budget (`wait_paced`'s
        /// `left_us`), or one that answers room on a socket that did not hold.
        fn a_full_ring_past_the_wait_or_over_a_socket_that_cannot_hold_is_congested<
            P: LoopPlace,
        >() {
            for can_hold in [true, false] {
                let link = paced::<P>(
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
        over_each_place!(a_full_ring_past_the_wait_or_over_a_socket_that_cannot_hold_is_congested);

        /// A paced link keeps a fragment not due yet in the record it was lent, so its ring is its
        /// writer's queue: once the kept fragments fill it no slot is lent; and its Close writes all
        /// it keeps, in order, the pacing set aside, which gives the records back. Turned red by a
        /// link that keeps a frame outside its record, or a Close that leaves kept frames behind it
        /// (`datagram_last`).
        fn a_paced_links_kept_fragments_fill_its_ring_and_its_close_writes_them_all<
            P: LoopPlace,
        >() {
            let link = paced::<P>(LoopState::default(), PACED_FRAMES, 1, 1_000);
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
            assert_eq!(close_last(&link), LinkSendOutcome::Sent);
            assert_eq!(
                tags(&link),
                (0..tag).chain([CLOSE[1]]).collect::<Vec<u8>>(),
                "all written ahead of the Close, in order"
            );
            assert!(
                link.tx_lend(32, Priority::Data).is_some(),
                "their records are given back"
            );
        }
        over_each_place!(a_paced_links_kept_fragments_fill_its_ring_and_its_close_writes_them_all);

        /// A kept fragment, whose sender was answered sent, stays where the socket has no room for it
        /// at its due: it is offered again at the next time told, the fragment behind it waiting, and a
        /// sender finds no room meanwhile, though the ring has some. Once the socket has room both
        /// leave in order, the gap between them. Turned red by a link that lets go of the refused
        /// fragment (`write_kept`), names no due for it (`paced_due_us`), or answers the ring's
        /// room behind it (`wait_paced`).
        fn a_kept_fragment_the_socket_refuses_at_its_due_leaves_once_it_has_room<P: LoopPlace>() {
            let tick_us = u64::from(SERVICE_WAIT_MS.unsigned_abs()) * 1_000;
            let link = paced::<P>(LoopState::default(), 4, 1, 1_000);
            for tag in 1..=3 {
                assert_eq!(hand(&link, FRAGMENT, tag), LinkSendOutcome::Sent);
            }
            link.looped().refusing.set(Some(Refused::Full));
            link.pace_to(11_000);
            assert_eq!(tags(&link), [1], "CONTROL: the socket is full at the due");
            assert_eq!(link.paced_due_us(), refused_due(11_000));
            assert_eq!(
                link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us: 0 }),
                RoomAnswer::at_once(LinkRoom::Congested)
            );
            link.pace_to(11_000 + tick_us);
            assert_eq!(tags(&link), [1], "the socket is full still");
            link.looped().refusing.set(None);
            let left_us = 11_000 + 2 * tick_us;
            link.pace_to(left_us);
            assert_eq!(tags(&link), [1, 2], "the refused fragment leaves first");
            assert_eq!(
                link.paced_due_us(),
                Some(left_us + 1_000),
                "the gap goes on"
            );
            link.pace_to(left_us + 1_000);
            assert_eq!(tags(&link), [1, 2, 3]);
            assert_eq!(link.paced_due_us(), None, "nothing kept");
        }
        over_each_place!(a_kept_fragment_the_socket_refuses_at_its_due_leaves_once_it_has_room);

        /// A sender behind a refused datagram, over a socket whose answer of room its send does not
        /// bear out, spends its wait in ticks and is answered congestion, as one whose send waits for
        /// the room is. Turned red by a wait that counts such an answer for no time (`wait_paced`).
        #[cfg(all(wz_sends_wait, feature = "multicast-send-hold"))]
        fn a_room_the_send_does_not_find_spends_a_tick_of_the_senders_wait<P: LoopPlace>() {
            let tick_us = u64::from(SERVICE_WAIT_MS.unsigned_abs()) * 1_000;
            let link = holding::<P>();
            assert_eq!(hand(&link, FRAME, 1), LinkSendOutcome::Sent);
            link.looped().room_is_gone.set(true);
            let wait_us = 3 * tick_us;
            assert_eq!(
                link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us }),
                RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us: wait_us,
                }
            );
            assert_eq!(
                *link.looped().room_waits.borrow(),
                [wait_us, 2 * tick_us, tick_us]
            );
        }
        #[cfg(all(wz_sends_wait, feature = "multicast-send-hold"))]
        over_each_place!(a_room_the_send_does_not_find_spends_a_tick_of_the_senders_wait);

        /// What a frame of one message carries.
        #[cfg(feature = "multicast-send-hold")]
        fn one_message() -> Carried {
            #[cfg(feature = "link-loss-count")]
            let one = Carried::messages(1);
            #[cfg(not(feature = "link-loss-count"))]
            let one = Carried::NONE;
            one
        }

        /// A link that keeps what its socket had no room for, pacing nothing, over a socket full
        /// from the start, told the time 10 000 us.
        #[cfg(feature = "multicast-send-hold")]
        fn holding<P: LoopPlace>() -> LinkIn<P> {
            let link = LinkIn::initiator_with_buffers(
                dialled::<P>(LoopState::default()),
                PEER,
                64,
                TxRegion::heap(4, 32),
            )
            .expect("the place holds the socket's type");
            assert!(
                !link.pace_fragments(None),
                "CONTROL: a link that keeps none"
            );
            link.hold_refused();
            assert!(
                link.pace_fragments(None),
                "a link that keeps what is refused"
            );
            link.pace_to(10_000);
            link.looped().refusing.set(Some(Refused::Full));
            link
        }

        /// A datagram the socket has no room for is answered sent and kept, and is offered again at
        /// the next time told: still refused it stays, and once the socket has room it leaves. Turned
        /// red by a link that drops the refused datagram (`keeps_refused`), or one that asks for
        /// another time than its reader waits for (`paced_due_us`).
        #[cfg(feature = "multicast-send-hold")]
        fn a_refused_datagram_is_kept_and_offered_again<P: LoopPlace>() {
            let tick_us = u64::from(SERVICE_WAIT_MS.unsigned_abs()) * 1_000;
            let link = holding::<P>();
            assert_eq!(hand(&link, FRAME, 1), LinkSendOutcome::Sent);
            assert!(tags(&link).is_empty());
            assert_eq!(link.paced_due_us(), refused_due(10_000));
            link.pace_to(10_000 + tick_us);
            assert!(tags(&link).is_empty(), "the socket is full still");
            assert_eq!(link.paced_due_us(), refused_due(10_000 + tick_us));
            link.looped().refusing.set(None);
            link.pace_to(10_000 + 2 * tick_us);
            assert_eq!(tags(&link), [1]);
            assert_eq!(link.paced_due_us(), None, "nothing kept");
            assert_eq!(hand(&link, FRAME, 2), LinkSendOutcome::Sent);
            assert_eq!(tags(&link), [1, 2], "the next leaves at once");
        }
        #[cfg(feature = "multicast-send-hold")]
        over_each_place!(a_refused_datagram_is_kept_and_offered_again);

        /// A sender behind a refused datagram waits on the socket for its whole wait, though the
        /// ring has room, and is answered congestion; one whose socket has room within its wait is
        /// answered room, the kept datagram written ahead of its own. With no wait it asks the
        /// socket for none. Turned red by a link that answers the ring's room (`wait_paced`'s test
        /// of `refused`).
        #[cfg(feature = "multicast-send-hold")]
        fn a_sender_behind_a_refused_datagram_waits_on_the_socket<P: LoopPlace>() {
            let link = holding::<P>();
            let free = link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us: 400 });
            assert_eq!(
                free,
                RoomAnswer::at_once(LinkRoom::Free),
                "nothing kept yet"
            );
            assert_eq!(hand(&link, FRAME, 1), LinkSendOutcome::Sent);
            for wait_us in [0, 400] {
                let answer = link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us });
                let congested = RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us: wait_us,
                };
                assert_eq!(answer, congested);
            }
            assert_eq!(*link.looped().room_waits.borrow(), [400]);
            link.looped().drains_after_us.set(Some(150));
            let answer = link.wait_for_room(Priority::Data, RoomWait::Drop { wait_us: 400 });
            let drained = RoomAnswer {
                room: LinkRoom::Free,
                waited_us: 150,
            };
            assert_eq!(answer, drained);
            assert_eq!(hand(&link, FRAME, 2), LinkSendOutcome::Sent);
            assert_eq!(tags(&link), [1, 2], "in the order they were handed");
        }
        #[cfg(feature = "multicast-send-hold")]
        over_each_place!(a_sender_behind_a_refused_datagram_waits_on_the_socket);

        /// A link that keeps frames in its ring promises the ring's records and holds them: a
        /// sender without a promise is answered and lent only what is past them, and the promise's
        /// own frame is lent its room. Turned red by a promise that holds nothing
        /// (`StreamFlow::promise_datagrams`'s permit), or by a frame lent past it
        /// (`has_room_past_promises`).
        #[cfg(wz_room_promises)]
        fn a_link_that_keeps_frames_holds_the_room_it_promised<P: LoopPlace>() {
            let word = wz_session_core::promise_word::PromiseWord::new();
            let (class, priority) = (Reliability::Reliable, Priority::Data);
            let now = RoomWait::Drop { wait_us: 0 };
            let link = paced::<P>(LoopState::default(), 2, 1, 1_000);
            // SAFETY: the word outlives the link and every permit of this test.
            link.lend_promises(unsafe { wz_session_core::promise_word::PromiseLend::new(&word) });
            assert!(
                link.try_reserve_rooms_for(class, priority, 3).is_none(),
                "three frames past a ring of two"
            );
            let one = link
                .try_reserve_rooms_for(class, priority, 1)
                .expect("a free ring");
            assert!(one.is_held());
            assert_eq!(link.wait_for_room(priority, now).room, LinkRoom::Free);
            let other = link.tx_lend(32, priority).expect("the ring's other record");
            assert_eq!(link.wait_for_room(priority, now).room, LinkRoom::Congested);
            assert!(link.tx_lend(32, priority).is_none(), "the rest is promised");
            let own = link
                .tx_lend_promised(32, priority)
                .expect("the promise's own frame");
            assert_eq!(hand_in(&link, own, FRAME, 1), LinkSendOutcome::Sent);
            drop(one);
            link.tx_slot_abort(other.grant.slot);
            assert!(link.tx_lend(32, priority).is_some(), "nothing is promised");
        }
        #[cfg(wz_room_promises)]
        over_each_place!(a_link_that_keeps_frames_holds_the_room_it_promised);

        /// A link that keeps a datagram its socket had no room for promises none until that one
        /// left. Turned red by a promise that reads the ring alone.
        #[cfg(all(wz_room_promises, feature = "multicast-send-hold"))]
        fn a_link_behind_a_refused_datagram_promises_no_room<P: LoopPlace>() {
            let link = holding::<P>();
            let promise = || link.try_reserve_rooms_for(Reliability::Reliable, Priority::Data, 1);
            assert!(promise().is_some(), "CONTROL: nothing kept yet");
            assert_eq!(hand(&link, FRAME, 1), LinkSendOutcome::Sent);
            assert!(promise().is_none());
        }
        #[cfg(all(wz_room_promises, feature = "multicast-send-hold"))]
        over_each_place!(a_link_behind_a_refused_datagram_promises_no_room);

        /// A Close handed to a link that keeps what its socket had no room for waits behind it, and the
        /// turns of the link's close write both once there is room, in order. So does a Close that finds
        /// the socket full itself. Turned red by a Close sent ahead of what is kept or let go of
        /// (`datagram_last`), or by a turn that ends the close while something waits
        /// (`close_datagram_turn`).
        #[cfg(feature = "multicast-send-hold")]
        fn a_close_waits_for_the_sockets_room_behind_what_is_kept<P: LoopPlace>() {
            for kept in [0, 2] {
                let link = holding::<P>();
                for tag in 0..kept {
                    assert_eq!(hand(&link, FRAME, tag), LinkSendOutcome::Sent);
                }
                assert_eq!(close_last(&link), LinkSendOutcome::Sent, "{kept}");
                let first = link.close_turn(5);
                let CloseTurn::OwesUnheard { due_us } = first else {
                    panic!("{kept} kept: {first:?}");
                };
                assert!(due_us > 6, "{kept}");
                assert_eq!(link.close_turn(6), first, "the due stands ({kept})");
                assert!(tags(&link).is_empty(), "{kept}");
                link.looped().refusing.set(None);
                assert_eq!(link.close_turn(7), CloseTurn::Ended, "{kept}");
                let all = (0..kept).chain([CLOSE[1]]).collect::<Vec<u8>>();
                assert_eq!(tags(&link), all, "{kept}");
                assert_eq!(link.close_turn(8), CloseTurn::Ended, "{kept}");
                assert_eq!(tags(&link), all, "each once ({kept})");
            }
        }
        #[cfg(feature = "multicast-send-hold")]
        over_each_place!(a_close_waits_for_the_sockets_room_behind_what_is_kept);

        /// A close made in one call waits for the socket's room between its turns, and one whose socket
        /// has none ends at its bound with nothing written. Turned red by a close that asks once
        /// (`close_datagrams`), or waits for ever.
        #[cfg(feature = "multicast-send-hold")]
        fn a_close_in_one_call_waits_for_the_sockets_room<P: LoopPlace>() {
            for drains in [true, false] {
                let link = holding::<P>();
                assert_eq!(hand(&link, FRAME, 1), LinkSendOutcome::Sent);
                assert_eq!(close_last(&link), LinkSendOutcome::Sent);
                link.looped().drains_after_us.set(drains.then_some(150));
                link.close(CloseWait::Room);
                let written: &[u8] = if drains { &[1, CLOSE[1]] } else { &[] };
                assert_eq!(tags(&link), written, "{drains}");
                assert!(!link.looped().room_waits.borrow().is_empty(), "{drains}");
                assert_eq!(link.close_turn(1), CloseTurn::Ended, "{drains}");
            }
        }
        #[cfg(feature = "multicast-send-hold")]
        over_each_place!(a_close_in_one_call_waits_for_the_sockets_room);

        /// Past its due a close lets go of what the socket still has no room for, its record given
        /// back, and what it carried is counted lost, once. Turned red by a close that goes on
        /// offering it, leaves the record lent, or lets go of it uncounted (`end_kept`).
        #[cfg(feature = "multicast-send-hold")]
        fn a_close_lets_go_of_what_the_socket_still_refuses<P: LoopPlace>() {
            let link = holding::<P>();
            for tag in [1, 2] {
                let lent = link.tx_lend(32, Priority::Data).expect("a slot");
                // SAFETY: the slot was lent to this test alone and is 32 bytes long.
                unsafe { core::slice::from_raw_parts_mut(lent.base, 2) }
                    .copy_from_slice(&[FRAME, tag]);
                let sent = link.tx_slot_send_carrying(
                    lent.grant.slot,
                    0,
                    2,
                    Reliability::Reliable,
                    Priority::Data,
                    one_message(),
                );
                assert_eq!(sent, LinkSendOutcome::Sent);
            }
            assert_eq!(close_last(&link), LinkSendOutcome::Sent);
            let CloseTurn::OwesUnheard { due_us } = link.close_turn(5) else {
                panic!("CONTROL: the close waits");
            };
            #[cfg(feature = "link-loss-count")]
            assert_eq!(link.take_unwritten(false), LostFrames::NONE, "CONTROL");
            assert_eq!(link.close_turn(due_us), CloseTurn::Ended);
            #[cfg(feature = "link-loss-count")]
            {
                let lost = link.take_unwritten(false);
                assert_eq!((lost.frames, lost.messages, lost.bytes), (2, 2, 4));
                assert_eq!(link.take_unwritten(false), LostFrames::NONE, "each once");
            }
            link.looped().refusing.set(None);
            link.pace_to(1_000_000);
            assert!(tags(&link).is_empty());
            let slots =
                |of: &LinkIn<P>| core::iter::from_fn(|| of.tx_lend(32, Priority::Data)).count();
            assert!(slots(&holding::<P>()) > 1, "CONTROL: a link holds more");
            assert_eq!(slots(&link), slots(&holding::<P>()), "every record is free");
        }
        #[cfg(feature = "multicast-send-hold")]
        over_each_place!(a_close_lets_go_of_what_the_socket_still_refuses);
    }

    /// A datagram handed over as bytes is copied into a slot the link lends and sent from there:
    /// refused as one the link lends no slot for while the session holds every slot, refused as
    /// oversize past a slot with the slot given back, and sent once a slot is free. Turned red by a
    /// byte send that writes to the socket without a slot, or keeps the slot of an oversize one.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn a_datagram_of_bytes_is_sent_from_a_slot_the_link_lends<P: LoopPlace>() {
        let link = LinkIn::<P>::initiator_with_buffers(
            dialled::<P>(LoopState::default()),
            PEER,
            64,
            TxRegion::heap(1, 8),
        )
        .expect("the place holds the socket's type");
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
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(a_datagram_of_bytes_is_sent_from_a_slot_the_link_lends);

    /// A driver given no storage lends its session the slots it needs, each as long as what its
    /// buffer receives, and none past them while they are out. Turned red by a driver that lends
    /// fewer (`TxRegion::for_link` without its `max`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn a_driver_given_no_storage_lends_its_sessions_slots_of_what_its_buffer_receives<
        P: LoopPlace,
    >() {
        let link = LinkIn::<P>::acceptor_with_capacity(P::Socket::default(), 64)
            .expect("the place holds the socket's type");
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
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(
        a_driver_given_no_storage_lends_its_sessions_slots_of_what_its_buffer_receives
    );

    /// A link whose storage is longer than UDP's link MTU sends frames of that MTU at most and
    /// still receives, and advertises, the whole datagram: a link of the largest datagram, one
    /// lent slots of a 65,535-byte batch, and one with no slots of its own. A slot shorter than
    /// the MTU stays the bound (the control). Turned red by a `link_mtu` without its
    /// `min(UDP_LINK_MTU)`, which answers 65,535 for the first three.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn a_link_with_storage_past_the_udp_mtu_sends_frames_of_that_mtu<P: LoopPlace>() {
        let whole = LinkIn::<P>::initiator(dialled::<P>(LoopState::default()), PEER)
            .expect("the place holds the socket's type");
        assert_eq!(whole.link_mtu(), UDP_LINK_MTU);
        assert_eq!(
            whole.link_rx_capacity(),
            UDP_RX_CAPACITY,
            "it receives the largest datagram"
        );
        let accepting =
            LinkIn::<P>::acceptor(P::Socket::default()).expect("the place holds the socket's type");
        assert_eq!(accepting.link_mtu(), UDP_LINK_MTU);
        let batch = usize::from(u16::MAX);
        let lent = LinkIn::<P>::initiator_with_buffers(
            dialled::<P>(LoopState::default()),
            PEER,
            batch,
            TxRegion::heap(wz_session_core::link::SESSION_TX_SLOTS, batch),
        )
        .expect("the place holds the socket's type");
        assert_eq!(lent.link_mtu(), UDP_LINK_MTU);
        assert_eq!(lent.link_rx_capacity(), batch);
        let short = LinkIn::<P>::initiator_with_buffers(
            dialled::<P>(LoopState::default()),
            PEER,
            64,
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
        assert_eq!(
            short.link_mtu(),
            32,
            "CONTROL: a shorter slot stays the bound"
        );
    }
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(a_link_with_storage_past_the_udp_mtu_sends_frames_of_that_mtu);

    /// The test's socket, whose datagrams a layer of its own seals: a `dtls/` link's records of
    /// at most [`SEALED_MTU`] bytes of frame each.
    #[cfg(all(feature = "dtls", feature = "alloc", not(feature = "session-slot")))]
    #[derive(Default)]
    struct Sealing(Loop);

    /// The longest frame one of the sealing socket's datagrams carries.
    #[cfg(all(feature = "dtls", feature = "alloc", not(feature = "session-slot")))]
    const SEALED_MTU: usize = 987;

    #[cfg(all(feature = "dtls", feature = "alloc", not(feature = "session-slot")))]
    impl DatagramSocket for Sealing {
        type Error = Refused;

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;

        type Carried = crate::erased_socket::Present;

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

        fn recv_waiting_by(
            &self,
            right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            self.0.recv_waiting_by(right, buf)
        }

        fn try_recv_by(
            &self,
            right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Refused> {
            self.0.try_recv_by(right, buf)
        }

        fn lost_cause_of(error: &Refused) -> Option<wz_session_core::link::LostCause> {
            Loop::lost_cause_of(error)
        }

        fn local_toward(&self, peer: core::net::SocketAddr) -> core::net::SocketAddr {
            self.0.local_toward(peer)
        }

        fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
            self.0.interfaces_of(address, each)
        }
    }

    /// A link over a socket whose datagrams a layer seals is the kind that socket names, to its
    /// kind, its ends and what it reports, and sends frames of what one sealed datagram carries
    /// at most, a shorter slot staying the bound; a `udp/` link beside it stays `udp/` (the
    /// control). Turned red by `StreamFlow::datagram_kind` or `link_subject` reading `LinkProto::Udp`
    /// whatever the socket, or by `link_mtu` held to `UDP_LINK_MTU` alone.
    #[cfg(all(feature = "dtls", feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_over_a_sealing_socket_is_its_kind_and_sends_what_a_record_carries() {
        use wz_session_core::link::LinkKind;
        let sealed =
            crate::stream_link::StreamFlow::<crate::erased_socket::OneDatagram<Sealing>>::initiator(
                Sealing::default(),
                PEER,
            )
.expect("the place holds the socket's type");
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
        let short = crate::stream_link::StreamFlow::<
            crate::erased_socket::OneDatagram<Sealing>,
        >::initiator_with_buffers(
            Sealing::default(),
            PEER,
            64,
            TxRegion::heap(2, 32),
        )
.expect("the place holds the socket's type");
        assert_eq!(short.link_mtu(), 32, "a shorter slot stays the bound");
        let plain =
            crate::stream_link::StreamFlow::<crate::erased_socket::OneDatagram<Loop>>::initiator(
                Loop::default(),
                PEER,
            )
            .expect("the place holds the socket's type");
        assert_eq!(plain.link_kind(), Some(LinkKind::Udp), "CONTROL");
        assert_eq!(plain.link_ends().map(|ends| ends.kind), Some(LinkKind::Udp));
        assert_eq!(plain.link_mtu(), UDP_LINK_MTU);
    }

    fn a_socket_whose_reads_time_out_is_read_once_by_the_wait_and_not_again_by_the_receive<
        P: LoopPlace,
    >() {
        let socket = LoopState {
            timeouts: true,
            ..LoopState::default()
        };
        let link = driver::<P>(socket);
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
    over_each_place!(
        a_socket_whose_reads_time_out_is_read_once_by_the_wait_and_not_again_by_the_receive
    );

    /// A datagram the session keeps lies where a wait would read the next one: the wait reads
    /// none while it is held, the next receive lends it again, and the one behind it follows.
    /// Turned red by a wait that reads into the buffer over a kept datagram, which then lends the
    /// later datagram's bytes as the kept one.
    fn a_wait_reads_nothing_over_a_datagram_the_session_kept<P: LoopPlace>() {
        let socket = LoopState {
            timeouts: true,
            ..LoopState::default()
        };
        let link = driver::<P>(socket);
        queued(link.looped(), b"one");
        assert!(link.recv_after(|bytes| {
            assert_eq!(bytes, b"one");
            AfterUnit::Keep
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
        assert!(!link.recv_with(&mut |_| unreachable!("nothing is queued")));
        assert!(!link.holds_input());
    }
    over_each_place!(a_wait_reads_nothing_over_a_datagram_the_session_kept);

    fn a_socket_with_no_timeout_waits_and_the_receive_reads<P: LoopPlace>() {
        let link = driver::<P>(LoopState::default());
        queued(link.looped(), b"one");
        link.service();
        assert_eq!(link.looped().waits.get(), 1);
        assert_eq!(link.looped().waiting_reads.get(), 0);
        let mut got = Vec::new();
        assert!(link.recv_with(&mut |bytes| got.extend_from_slice(bytes)));
        assert_eq!(got, b"one");
        assert!(!link.recv_with(&mut |_| unreachable!("nothing is queued")));
    }
    over_each_place!(a_socket_with_no_timeout_waits_and_the_receive_reads);

    fn arming_socket() -> LoopState {
        LoopState {
            timeouts: true,
            can_arm: true,
            ..LoopState::default()
        }
    }

    fn a_link_waits_in_the_largest_power_of_two_not_above_what_is_due_and_arms_once_per_step<
        P: LoopPlace,
    >() {
        let link = driver::<P>(arming_socket()).with_idle_wait_ms(1000);
        for (due, armed) in [
            (5000u64, 512),
            (1000, 512),
            (700, 512),
            (511, 256),
            (100, 64),
            (3, 2),
        ] {
            link.service_within(due * 1000);
            assert_eq!(link.armed_wait_ms(), armed, "due in {due} ms");
        }
        // A deadline at the tick puts the tick back.
        link.service_within(1_000);
        assert_eq!(link.armed_wait_ms(), SERVICE_WAIT_MS);
        // Each power of two was asked of the socket once, in the order the deadline came in: 700
        // and 1000 found 512 already armed.
        assert_eq!(*link.looped().arms.borrow(), [512, 256, 64, 2, 1]);
        assert_eq!(
            link.looped().waiting_reads.get(),
            7,
            "every pass waited once, in the read"
        );
    }
    over_each_place!(
        a_link_waits_in_the_largest_power_of_two_not_above_what_is_due_and_arms_once_per_step
    );

    fn a_wait_never_ends_after_the_deadline_it_came_from_and_is_more_than_half_of_it<
        P: LoopPlace,
    >() {
        for due in 2..=1000u64 {
            let link = driver::<P>(arming_socket()).with_idle_wait_ms(1000);
            link.service_within(due * 1000);
            let armed = link.armed_wait_ms() as u64;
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
    over_each_place!(a_wait_never_ends_after_the_deadline_it_came_from_and_is_more_than_half_of_it);

    /// The time due comes in microseconds and the socket's timeout is armed in milliseconds: the
    /// part of a millisecond is dropped, so a wait never ends after what is due, and what is due
    /// in less than two milliseconds is waited on for the tick. Turned red by a conversion that
    /// rounds up, which arms 4 ms for a deadline 3,999 us away.
    fn a_wait_due_in_microseconds_is_armed_at_the_milliseconds_below_it<P: LoopPlace>() {
        let link = driver::<P>(arming_socket()).with_idle_wait_ms(1000);
        link.service_within(3_999);
        assert_eq!(link.armed_wait_ms(), 2, "3,999 us is 3 whole ms, so 2");
        link.service_within(8_500);
        assert_eq!(link.armed_wait_ms(), 8, "8,500 us is 8 whole ms");
        link.service_within(1_999);
        assert_eq!(
            link.armed_wait_ms(),
            SERVICE_WAIT_MS,
            "under 2 ms: the tick"
        );
        link.service_within(999);
        assert_eq!(
            link.armed_wait_ms(),
            SERVICE_WAIT_MS,
            "under 1 ms: the tick"
        );
        assert_eq!(*link.looped().arms.borrow(), [2, 8, 1]);
    }
    over_each_place!(a_wait_due_in_microseconds_is_armed_at_the_milliseconds_below_it);

    fn the_image_caps_the_wait_and_without_its_leave_a_link_waits_the_tick<P: LoopPlace>() {
        let capped = driver::<P>(arming_socket()).with_idle_wait_ms(100);
        capped.service_within(60_000_000);
        assert_eq!(capped.armed_wait_ms(), 64, "capped at 100 ms, so 64");

        // The default is the tick: a deadline an hour away does not make this link wait.
        let default = driver::<P>(arming_socket());
        default.service_within(3_600_000_000);
        assert!(default.looped().arms.borrow().is_empty(), "no re-arming");
        assert_eq!(default.armed_wait_ms(), SERVICE_WAIT_MS);
        assert_eq!(default.looped().waiting_reads.get(), 1, "one tick's read");
    }
    over_each_place!(the_image_caps_the_wait_and_without_its_leave_a_link_waits_the_tick);

    fn a_budget_of_nothing_waits_for_nothing_and_the_receive_reads_what_is_queued<P: LoopPlace>() {
        let link = driver::<P>(arming_socket()).with_idle_wait_ms(1000);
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
    over_each_place!(a_budget_of_nothing_waits_for_nothing_and_the_receive_reads_what_is_queued);

    fn a_service_asked_for_after_a_long_wait_puts_the_tick_back<P: LoopPlace>() {
        let link = driver::<P>(arming_socket()).with_idle_wait_ms(1000);
        link.service_within(1_000_000);
        assert_eq!(link.armed_wait_ms(), 512);
        link.service();
        assert_eq!(link.armed_wait_ms(), SERVICE_WAIT_MS);
        assert_eq!(*link.looped().arms.borrow(), [512, 1]);
    }
    over_each_place!(a_service_asked_for_after_a_long_wait_puts_the_tick_back);

    fn a_socket_that_cannot_be_armed_is_waited_on_for_the_tick<P: LoopPlace>() {
        let socket = LoopState {
            timeouts: true,
            can_arm: false,
            ..LoopState::default()
        };
        let link = driver::<P>(socket).with_idle_wait_ms(1000);
        link.service_within(1_000_000);
        assert_eq!(link.armed_wait_ms(), SERVICE_WAIT_MS, "nothing was armed");
        assert_eq!(
            link.looped().waiting_reads.get(),
            1,
            "the tick's read, once"
        );
    }
    over_each_place!(a_socket_that_cannot_be_armed_is_waited_on_for_the_tick);

    fn a_socket_with_no_read_timeout_is_polled_for_the_tick_whatever_is_due<P: LoopPlace>() {
        let link = driver::<P>(LoopState::default()).with_idle_wait_ms(1000);
        link.service_within(1_000_000);
        assert_eq!(link.looped().waits.get(), 1);
        assert!(link.looped().arms.borrow().is_empty());
    }
    over_each_place!(a_socket_with_no_read_timeout_is_polled_for_the_tick_whatever_is_due);

    fn a_link_asks_the_loop_for_the_deadline_only_when_its_image_let_it_wait_longer<
        P: LoopPlace,
    >() {
        assert!(
            !driver::<P>(arming_socket()).uses_wake_budget(),
            "the default is the tick"
        );
        assert!(!driver::<P>(arming_socket())
            .with_idle_wait_ms(1)
            .uses_wake_budget());
        assert!(driver::<P>(arming_socket())
            .with_idle_wait_ms(1000)
            .uses_wake_budget());
    }
    over_each_place!(a_link_asks_the_loop_for_the_deadline_only_when_its_image_let_it_wait_longer);

    /// A datagram link keeps the NICs its stack names for the address it answers its peer from
    /// (`DatagramSocket::local_toward`), or for the socket's own address while it has no peer; a
    /// stack that names none leaves a definite empty set. CONTROL: a socket whose stack cannot say
    /// leaves the set unread (`None`), and a link held to bounds that do not hold its set tells
    /// none. Turned red by a link that reports its kind's static subject
    /// (`StreamFlow::link_subject` lending `LinkProto::subject`), that asks of the socket's own
    /// address for a link with a peer, by `StreamFlow::hold_interfaces_to` leaving the set, or by a
    /// link that names its own end by the socket's address (`StreamFlow::datagram_ends`).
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
        /// The link over it: the test's own socket, held in a place that names it.
        type DatagramLink = crate::stream_link::StreamFlow<
            crate::erased_socket::OneOf<Tested, crate::erased_socket::OneDatagram<OnNic>>,
        >;

        impl DatagramSocket for OnNic {
            type Error = Refused;
            type Carried = crate::erased_socket::Present;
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
            fn recv_waiting_by(
                &self,
                right: ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, Refused> {
                self.0 .0.recv_waiting_by(right, buf)
            }
            fn try_recv_by(
                &self,
                right: ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, Refused> {
                self.0 .0.try_recv_by(right, buf)
            }

            fn lost_cause_of(error: &Refused) -> Option<wz_session_core::link::LostCause> {
                Loop::lost_cause_of(error)
            }

            fn lost_datagram(error: &Refused) -> Option<crate::datagram_loss::DatagramLoss> {
                Loop::lost_datagram(error)
            }
        }

        let made = |socket, peer| -> DatagramLink {
            DatagramLink::with_peer(
                socket,
                peer,
                RxRegion::own(vec![0u8; 64]),
                TxRegion::heap(2, 32),
            )
            .expect("the place holds the socket's type")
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
        let ends = dialled.link_ends().expect("a dialled link has both ends");
        assert_eq!(
            ends,
            wz_session_core::link::LinkEnds::ip(LinkKind::Udp, TOWARD, PEER),
            "its own end is the one it answers its peer from"
        );

        #[cfg(feature = "udp-listen")]
        {
            let own = LinkSocket::<OnNic>::Own(OnNic(Box::new((Loop::default(), Cell::new(None)))));
            assert_eq!(own.local_toward(PEER), TOWARD, "through a link socket");
            let mut named = Vec::new();
            assert!(own.interfaces_of(TOWARD.ip(), &mut |name| named
                .push(alloc::string::String::from(name))));
            assert_eq!(named, ["eth1"], "through a link socket");
        }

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

        let control = DatagramLink::with_peer(
            Loop::default(),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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
        /// The link over it: the test's own socket, held in a place that names it.
        type DatagramLink = crate::stream_link::StreamFlow<
            crate::erased_socket::OneOf<Tested, crate::erased_socket::OneDatagram<Named>>,
        >;

        impl DatagramSocket for Named {
            type Error = Refused;
            type Carried = crate::erased_socket::Present;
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
            fn recv_waiting_by(
                &self,
                right: ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, Refused> {
                self.0.recv_waiting_by(right, buf)
            }
            fn try_recv_by(
                &self,
                right: ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, Refused> {
                self.0.try_recv_by(right, buf)
            }
            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(5))
            }

            fn lost_cause_of(error: &Refused) -> Option<wz_session_core::link::LostCause> {
                Loop::lost_cause_of(error)
            }

            fn lost_datagram(error: &Refused) -> Option<crate::datagram_loss::DatagramLoss> {
                Loop::lost_datagram(error)
            }

            fn local_toward(&self, peer: core::net::SocketAddr) -> core::net::SocketAddr {
                self.0.local_toward(peer)
            }

            fn interfaces_of(
                &self,
                address: core::net::IpAddr,
                each: &mut dyn FnMut(&str),
            ) -> bool {
                self.0.interfaces_of(address, each)
            }
        }

        let waiting = Loop::from(LoopState {
            timeouts: true,
            can_arm: true,
            ..LoopState::default()
        });
        let waited = DatagramLink::with_peer(
            Named(waiting),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type")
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

        let looped = DatagramLink::with_peer(
            Named(Loop::default()),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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
    fn a_link_written_where_it_lies_is_the_link_a_value_is<P: LoopPlace>() {
        let mut place = core::mem::MaybeUninit::<LinkIn<P>>::uninit();
        let at = place.as_ptr();
        let link = LinkIn::<P>::with_peer_in(
            &mut place,
            dialled::<P>(LoopState::default()),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type");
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
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    over_each_place!(a_link_written_where_it_lies_is_the_link_a_value_is);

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

    fn a_wait_asked_for_from_inside_a_receive_falls_back_to_the_socket_wait<P: LoopPlace>() {
        let socket = LoopState {
            timeouts: true,
            ..LoopState::default()
        };
        let link = driver::<P>(socket);
        queued(link.looped(), b"one");
        assert!(link.recv_with(&mut |_| link.service()));
        assert_eq!(link.looped().waits.get(), 1);
        assert_eq!(link.looped().waiting_reads.get(), 0);
    }
    over_each_place!(a_wait_asked_for_from_inside_a_receive_falls_back_to_the_socket_wait);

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

        /// The stack over a loop whose dial connects its socket where `CONNECTS` says so. Each test
        /// runs over both, one after the other, as each of its tables holds one buffer.
        type Stack<const CONNECTS: bool> = IpStack<LoopOf<CONNECTS>, NoDial>;

        /// The datagram flow of a link the stack opened as one.
        fn datagram<P: crate::erased_socket::PlacedSockets, X>(
            link: &LinkBody<P, core::cell::Cell<bool>, X>,
        ) -> &crate::stream_link::StreamFlow<P> {
            match link {
                LinkBody::Flow(flow) if flow.is_datagram() => flow,
                _ => panic!("a `udp/` dial opens a flow over its datagram socket"),
            }
        }

        /// Turned red by a datagram dial that claims no buffer from the tables, or one that
        /// keeps its buffers past the link.
        #[test]
        fn a_dial_claims_both_buffers_and_a_table_with_none_free_refuses() {
            fn over<const CONNECTS: bool>() {
                let mut stack = Stack::<CONNECTS>::new(NODE, &RX, &TX, NoDial);
                let link = stack.bind(Locator::udp(TO_PEER)).expect("the first dial");
                assert_eq!(datagram(&link).peer(), Some(PEER));
                assert_eq!(
                    datagram(&link).looped().connected.get(),
                    CONNECTS.then_some(PEER),
                    "the dial connects the socket of a stack that connects"
                );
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
            over::<false>();
            over::<true>();
        }

        static TCP_RX: ByteCells<64, 1> = ByteCells::new();
        static TCP_TX: ByteCells<32, 1> = ByteCells::new();

        /// Turned red by a `tcp/` or `tls/` dial on a stack with no stream dial that claims a
        /// buffer before it is refused, or is not refused as unsupported.
        #[test]
        fn a_stack_of_datagram_sockets_refuses_a_stream_and_claims_nothing() {
            fn over<const CONNECTS: bool>() {
                let mut stack = Stack::<CONNECTS>::new(NODE, &TCP_RX, &TCP_TX, NoDial);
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
            over::<false>();
            over::<true>();
        }

        static LEND_RX: ByteCells<64, 1> = ByteCells::new();
        static LEND_TX: ByteCells<32, 1> = ByteCells::new();

        #[test]
        fn the_fixed_driver_lends_its_one_slot_and_takes_it_back_at_the_send() {
            fn over<const CONNECTS: bool>() {
                let mut stack = Stack::<CONNECTS>::new(NODE, &LEND_RX, &LEND_TX, NoDial);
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
            over::<false>();
            over::<true>();
        }
    }

    /// A port and its links on several threads, every schedule of them run by the model checker.
    #[cfg(all(
        feature = "model",
        feature = "udp-listen",
        not(feature = "session-slot"),
        target_has_atomic = "8"
    ))]
    mod searches {
        use super::*;
        use crate::link_cells::Atomic;
        use wz_host_sync::in_place::Mutex;
        use wz_host_sync::model::{check, scope};

        /// A socket several threads read, handed its datagrams by the test ([`Told::from`]).
        struct Told(Mutex<VecDeque<Datagram>>);

        impl Default for Told {
            fn default() -> Self {
                Self(Mutex::new(VecDeque::new()))
            }
        }

        impl Told {
            fn from(&self, peer: SocketAddr, bytes: &[u8]) {
                self.0.lock().push_back((bytes.to_vec(), peer));
            }
        }

        impl DatagramSocket for Told {
            type Error = ();
            type Waits = crate::session_drive::NoWaits;
            type Carried = crate::erased_socket::Present;
            type Net = ();

            fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
                Ok(Self::default())
            }

            fn local(&self) -> SocketAddr {
                LOCAL
            }

            fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
                Ok(())
            }

            fn wait_readable(&self, _timeout_ms: c_int) {}

            fn times_out(&self) -> bool {
                false
            }

            fn recv_waiting_by(
                &self,
                right: ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, ()> {
                self.try_recv_by(right, buf)
            }

            fn try_recv_by(
                &self,
                _right: ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, ()> {
                let next = self.0.lock().pop_front();
                Ok(next.map(|(bytes, from)| {
                    let got = Received::copied(bytes.len(), buf.len(), from);
                    buf[..got.len].copy_from_slice(&bytes[..got.len]);
                    got
                }))
            }

            fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
                None
            }

            fn lost_datagram(_: &()) -> Option<DatagramLoss> {
                None
            }

            fn local_toward(&self, _: SocketAddr) -> SocketAddr {
                LOCAL
            }

            fn interfaces_of(&self, _: IpAddr, _: &mut dyn FnMut(&str)) -> bool {
                false
            }
        }

        type Port = CellRc<UdpPort<Told, Atomic>, Atomic>;

        /// A book of `peers` peers whose ports threads share.
        fn book_of(peers: usize) -> SharedBook<Atomic> {
            let (ports, _slots) =
                leaked_ports_of::<<Atomic as CountKind>::Flag>(peers, peers + 3, 64);
            shared_book::<Atomic>(ports).expect("the heap has room")
        }

        fn port_in(book: &SharedBook<Atomic>) -> Port {
            let port = UdpPort::in_book(Told::default(), book).expect("a slot to read into");
            CellRc::try_on_heap(port).expect("the heap has room")
        }

        /// The link `peer`'s `InitSyn` opens on `port`, its `InitSyn` read; `None` where it opens
        /// none.
        fn opened(port: &Port, peer: SocketAddr) -> Option<PortPeer<Told, Atomic>> {
            port.socket.from(peer, SYN);
            let mut link = UdpPort::take_fresh(port).expect("the socket reads")?;
            let mut buf = [0u8; 64];
            assert_eq!(
                link.try_recv(&mut buf),
                Ok(Some(Received::whole(SYN.len(), peer)))
            );
            Some(link)
        }

        /// A link let go of while another thread reads the port for another peer frees its peer's
        /// source whatever the read holds, so the peer's next `InitSyn`, from the address it had,
        /// opens a link. Turned red by a link that lets go of its peer only where no other thread
        /// has the book.
        #[test]
        fn a_link_that_goes_beside_a_read_lets_its_peer_come_back() {
            check(|| {
                let port = port_in(&book_of(2));
                let mut stays = opened(&port, STRANGER).expect("a row");
                let goes = opened(&port, PEER).expect("a row");
                scope(|threads| {
                    threads.spawn(move || drop(goes));
                    let mut buf = [0u8; 64];
                    assert_eq!(stays.try_recv(&mut buf), Ok(None));
                });
                assert!(
                    opened(&port, PEER).is_some(),
                    "the peer that came back opens a link"
                );
            });
        }

        /// A peer that comes back from a new port each time its link went beside another link's
        /// look at the port finds a row every time, for as many times as the book has rows.
        /// Turned red as above: each row left behind is a peer fewer the port ever takes.
        #[test]
        fn a_peer_that_comes_back_as_often_as_there_are_rows_opens_each_time() {
            const ROWS: usize = 3;
            check(|| {
                let port = port_in(&book_of(ROWS));
                let stays = opened(&port, STRANGER).expect("a row");
                for back in 0..=ROWS as u16 {
                    let from = SocketAddr::new(PEER.ip(), PEER.port() + back);
                    let goes = opened(&port, from).expect("a row for the peer that came back");
                    scope(|threads| {
                        threads.spawn(move || drop(goes));
                        assert!(!stays.holds_datagram());
                    });
                }
                let others = (0..ROWS as u16 - 1)
                    .map(|n| opened(&port, SocketAddr::new(LOCAL.ip(), 9000 + n)))
                    .collect::<Vec<_>>();
                assert!(
                    others.iter().all(Option::is_some),
                    "every row but the standing link's is free"
                );
            });
        }

        /// Two ports of one book, with a link of a peer on each, over slots of which one is left
        /// once each port has the one it reads into.
        fn two_ports_over_one_spare_slot() -> [(Port, PortPeer<Told, Atomic>); 2] {
            let (ports, _slots) = leaked_ports_of::<<Atomic as CountKind>::Flag>(2, 3, 64);
            let book = shared_book::<Atomic>(ports).expect("the heap has room");
            [PEER, STRANGER].map(|peer| {
                let port = port_in(&book);
                let link = opened(&port, peer).expect("a row");
                (port, link)
            })
        }

        /// Two ports read at once with one slot left between them lose no datagram: the port that
        /// finds none leaves its datagram on its socket, and reads it once the slot is back. Turned
        /// red by a port that only looks whether a slot is free before it reads, which another port
        /// may take before the datagram is sorted.
        #[test]
        fn ports_read_at_once_lose_no_datagram_to_the_last_slot() {
            check(|| {
                let [(one, mut its), (other, mut others)] = two_ports_over_one_spare_slot();
                one.socket.from(PEER, b"one");
                other.socket.from(STRANGER, b"two");
                let mut first = [0u8; 64];
                let mut second = [0u8; 64];
                let mut got = [None, None];
                scope(|threads| {
                    let [mine, theirs] = &mut got;
                    let (others, second) = (&mut others, &mut second);
                    threads.spawn(move || *theirs = others.try_recv(second).expect("read"));
                    *mine = its.try_recv(&mut first).expect("read");
                });
                let [mine, theirs] = got;
                let mine = mine.or_else(|| its.try_recv(&mut first).expect("read"));
                let theirs = theirs.or_else(|| others.try_recv(&mut second).expect("read"));
                assert_eq!(mine, Some(Received::whole(3, PEER)));
                assert_eq!(theirs, Some(Received::whole(3, STRANGER)));
                assert_eq!((one.overflows(), other.overflows()), (0, 0));
            });
        }

        /// A link whose peer's datagram is on its port's socket hears that one may wait, whatever
        /// another port does with the last slot meanwhile, so its lease is not ended over it.
        /// Turned red by a port that answers by the room there is after its read stopped for none.
        #[test]
        fn a_datagram_left_for_no_slot_is_told_when_the_slot_is_back() {
            check(|| {
                let [(one, mut its), (other, others)] = two_ports_over_one_spare_slot();
                one.socket.from(PEER, b"one");
                other.socket.from(STRANGER, b"two");
                scope(|threads| {
                    threads.spawn(move || {
                        let mut buf = [0u8; 64];
                        let _ = its.try_recv(&mut buf);
                    });
                    assert!(others.may_hold_unread(false), "its datagram is not read");
                });
            });
        }

        /// A port closed while another port of the stack is read takes its sources' rows with it,
        /// so the stack's next port has them. Turned red by a port that gives its rows back only
        /// where no other thread has the book.
        #[test]
        fn a_port_closed_beside_a_read_gives_its_rows_back() {
            check(|| {
                let book = book_of(2);
                let read = port_in(&book);
                let mut stays = opened(&read, STRANGER).expect("a row");
                let closed = port_in(&book);
                closed.socket.from(PEER, SYN);
                // Sorted by a read and taken by no listener: the row is the port's alone.
                assert_eq!(closed.pump(None), Ok(false));
                scope(|threads| {
                    threads.spawn(move || drop(closed));
                    let mut buf = [0u8; 64];
                    assert_eq!(stays.try_recv(&mut buf), Ok(None));
                });
                assert!(
                    opened(&port_in(&book), PEER).is_some(),
                    "the row the closed port held"
                );
            });
        }
    }
}
